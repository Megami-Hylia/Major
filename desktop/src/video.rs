//! Phone video: FFmpeg decodes to YUV, the graphics card turns it into the picture on screen.
//! The decoded planes go straight from FFmpeg to the card, without a copy or a conversion on the CPU.
use glow::{HasContext, PixelUnpackData};
use libloading::os::windows::{Library, Symbol, LOAD_WITH_ALTERED_SEARCH_PATH};
use major_stream::{invalid, receiver::VideoSink};
use std::ffi::{c_char, c_int, c_void};
use std::io;
use std::num::NonZeroU32;
use std::path::Path;
use std::ptr::null_mut;
use std::sync::{Arc, Mutex, OnceLock};

type Pointer = *mut c_void;

/// The functions of avcodec 63 and avutil 61, the versions shipped with scrcpy.
struct Ffmpeg {
    find_decoder: Symbol<unsafe extern "C" fn(c_int) -> Pointer>,
    alloc_context: Symbol<unsafe extern "C" fn(Pointer) -> Pointer>,
    open: Symbol<unsafe extern "C" fn(Pointer, Pointer, Pointer) -> c_int>,
    send: Symbol<unsafe extern "C" fn(Pointer, Pointer) -> c_int>,
    receive: Symbol<unsafe extern "C" fn(Pointer, Pointer) -> c_int>,
    free_context: Symbol<unsafe extern "C" fn(*mut Pointer)>,
    packet_alloc: Symbol<unsafe extern "C" fn() -> Pointer>,
    new_packet: Symbol<unsafe extern "C" fn(Pointer, c_int) -> c_int>,
    packet_unref: Symbol<unsafe extern "C" fn(Pointer)>,
    packet_free: Symbol<unsafe extern "C" fn(*mut Pointer)>,
    frame_alloc: Symbol<unsafe extern "C" fn() -> Pointer>,
    frame_free: Symbol<unsafe extern "C" fn(*mut Pointer)>,
    set_option: Symbol<unsafe extern "C" fn(Pointer, *const c_char, i64, c_int) -> c_int>,
    _libraries: [Library; 2],
}

fn ffmpeg(folder: &Path) -> io::Result<&'static Ffmpeg> {
    static LOADED: OnceLock<Ffmpeg> = OnceLock::new();
    if let Some(loaded) = LOADED.get() {
        return Ok(loaded);
    }
    let load = || -> Result<Ffmpeg, libloading::Error> {
        unsafe {
            // avutil first: avcodec needs it.
            let util = Library::load_with_flags(folder.join("avutil-61.dll"), LOAD_WITH_ALTERED_SEARCH_PATH)?;
            let codec = Library::load_with_flags(folder.join("avcodec-63.dll"), LOAD_WITH_ALTERED_SEARCH_PATH)?;
            Ok(Ffmpeg {
                find_decoder: codec.get(b"avcodec_find_decoder\0")?,
                alloc_context: codec.get(b"avcodec_alloc_context3\0")?,
                open: codec.get(b"avcodec_open2\0")?,
                send: codec.get(b"avcodec_send_packet\0")?,
                receive: codec.get(b"avcodec_receive_frame\0")?,
                free_context: codec.get(b"avcodec_free_context\0")?,
                packet_alloc: codec.get(b"av_packet_alloc\0")?,
                new_packet: codec.get(b"av_new_packet\0")?,
                packet_unref: codec.get(b"av_packet_unref\0")?,
                packet_free: codec.get(b"av_packet_free\0")?,
                frame_alloc: util.get(b"av_frame_alloc\0")?,
                frame_free: util.get(b"av_frame_free\0")?,
                set_option: util.get(b"av_opt_set_int\0")?,
                _libraries: [util, codec],
            })
        }
    };
    let loaded = load().map_err(|e| io::Error::other(format!("Decoder video mancante: ripristina la cartella tools/scrcpy ({e}).")))?;
    Ok(LOADED.get_or_init(|| loaded))
}

pub fn check(folder: &Path) -> io::Result<()> {
    ffmpeg(folder).map(|_| ())
}

/// The start of AVFrame, stable within one major version of avutil.
#[repr(C)]
struct FrameHeader {
    data: [*const u8; 8],
    stride: [c_int; 8],
    extended: Pointer,
    width: c_int,
    height: c_int,
    samples: c_int,
    format: c_int,
}

/// A decoded picture, owned until the graphics card has it.
pub struct Frame {
    frame: Pointer,
    ffmpeg: &'static Ffmpeg,
}
unsafe impl Send for Frame {}

impl Frame {
    fn header(&self) -> &FrameHeader {
        unsafe { &*(self.frame as *const FrameHeader) }
    }
    pub fn size(&self) -> (i32, i32) {
        (self.header().width, self.header().height)
    }
}

impl Drop for Frame {
    fn drop(&mut self) {
        unsafe { (self.ffmpeg.frame_free)(&mut self.frame) };
    }
}

/// Only the newest frame matters: an old one still waiting is replaced.
pub type Slot = Arc<Mutex<Option<Frame>>>;

pub struct Decoder<F: Fn(i32, i32)> {
    ffmpeg: &'static Ffmpeg,
    context: Pointer,
    packet: Pointer,
    /// SPS and PPS, sent together with the next picture.
    parameters: Vec<u8>,
    size: (i32, i32),
    slot: Slot,
    shown: F,
}

impl<F: Fn(i32, i32)> Decoder<F> {
    pub fn new(folder: &Path, slot: Slot, shown: F) -> io::Result<Self> {
        Ok(Decoder { ffmpeg: ffmpeg(folder)?, context: null_mut(), packet: null_mut(), parameters: Vec::new(), size: (0, 0), slot, shown })
    }

    fn release(&mut self) {
        unsafe {
            (self.ffmpeg.packet_free)(&mut self.packet);
            (self.ffmpeg.free_context)(&mut self.context);
        }
    }

    fn drain(&mut self) -> io::Result<()> {
        loop {
            let frame = Frame { frame: unsafe { (self.ffmpeg.frame_alloc)() }, ffmpeg: self.ffmpeg };
            if frame.frame.is_null() {
                return Err(io::ErrorKind::OutOfMemory.into());
            }
            match unsafe { (self.ffmpeg.receive)(self.context, frame.frame) } {
                // EAGAIN and end of stream: nothing more for now.
                -11 | -541478725 => return Ok(()),
                error if error < 0 => return Err(invalid("Lettura del video non riuscita.")),
                _ => {}
            }
            let header = frame.header();
            let half = (header.width + 1) / 2;
            // 0 is YUV420P, 12 the same with full range.
            if ![0, 12].contains(&header.format)
                || (header.width, header.height) != self.size
                || header.data[..3].iter().any(|plane| plane.is_null())
                || header.stride[0] < header.width
                || header.stride[1] < half
                || header.stride[2] < half
            {
                return Err(invalid("Formato video non supportato. Usa H.264 SDR 8 bit."));
            }
            let (width, height) = frame.size();
            *self.slot.lock().unwrap() = Some(frame);
            (self.shown)(width, height);
        }
    }
}

impl<F: Fn(i32, i32)> Drop for Decoder<F> {
    fn drop(&mut self) {
        self.release();
    }
}

impl<F: Fn(i32, i32)> VideoSink for Decoder<F> {
    fn configure(&mut self, width: i32, height: i32) -> io::Result<()> {
        self.release();
        self.parameters.clear();
        self.size = (width, height);
        unsafe {
            let codec = (self.ffmpeg.find_decoder)(27); // AV_CODEC_ID_H264
            self.context = (self.ffmpeg.alloc_context)(codec);
            self.packet = (self.ffmpeg.packet_alloc)();
            if codec.is_null() || self.context.is_null() || self.packet.is_null() {
                return Err(io::Error::other("Decoder H.264 non disponibile."));
            }
            // One thread and LOW_DELAY: every packet gives its picture at once.
            for (name, value) in [(c"threads", 1), (c"flags", 1 << 19), (c"max_pixels", major_stream::MAX_PIXELS)] {
                (self.ffmpeg.set_option)(self.context, name.as_ptr(), value, 0);
            }
            if (self.ffmpeg.open)(self.context, codec, null_mut()) < 0 {
                return Err(io::Error::other("Il decoder H.264 non si avvia."));
            }
        }
        Ok(())
    }

    fn packet(&mut self, data: &[u8]) -> io::Result<()> {
        if !data.starts_with(&[0, 0, 1]) && !data.starts_with(&[0, 0, 0, 1]) {
            return Err(invalid("Il video deve essere H.264 Annex B."));
        }
        if self.context.is_null() {
            return Err(invalid("Video senza configurazione valida."));
        }
        if !has_picture(data) {
            if self.parameters.len() + data.len() > 256 << 10 {
                return Err(invalid("Configurazione H.264 troppo grande."));
            }
            self.parameters.extend_from_slice(data);
            return Ok(());
        }
        let length = self.parameters.len() + data.len();
        unsafe {
            (self.ffmpeg.packet_unref)(self.packet);
            // Allocates the zeroed padding FFmpeg requires after the data.
            if (self.ffmpeg.new_packet)(self.packet, length as c_int) < 0 {
                return Err(io::ErrorKind::OutOfMemory.into());
            }
            let target = *((self.packet as *const u8).add(24) as *const *mut u8);
            target.copy_from_nonoverlapping(self.parameters.as_ptr(), self.parameters.len());
            target.add(self.parameters.len()).copy_from_nonoverlapping(data.as_ptr(), data.len());
        }
        self.parameters.clear();
        if unsafe { (self.ffmpeg.send)(self.context, self.packet) } < 0 {
            return Err(invalid("Decodifica H.264 non riuscita."));
        }
        self.drain()
    }
}

/// Whether there is a slice (NAL types 1 to 5) and not only parameters.
fn has_picture(data: &[u8]) -> bool {
    let mut at = 0;
    while at + 3 < data.len() {
        if data[at..at + 3] == [0, 0, 1] {
            if (1..=5).contains(&(data[at + 3] & 31)) {
                return true;
            }
            at += 3;
        } else {
            at += 1;
        }
    }
    false
}

/// Draws YUV planes into a texture Slint can show. Lives on the UI thread with its GL context.
pub struct Painter {
    gl: glow::Context,
    program: glow::Program,
    array: glow::VertexArray,
    planes: [glow::Texture; 3],
    target: Option<(glow::Texture, glow::Framebuffer, i32, i32)>,
    full_range: Option<glow::UniformLocation>,
}

const VERTEX: &str = "
out vec2 at;
void main() {
    at = vec2((gl_VertexID << 1) & 2, gl_VertexID & 2);
    gl_Position = vec4(at * 2.0 - 1.0, 0.0, 1.0);
}";

// BT.601, the colours the phone is asked to encode with.
const FRAGMENT: &str = "
in vec2 at;
out vec4 color;
uniform sampler2D luma;
uniform sampler2D blue;
uniform sampler2D red;
uniform bool full;
void main() {
    float y = texture(luma, at).r;
    float u = texture(blue, at).r - 128.0 / 255.0;
    float v = texture(red, at).r - 128.0 / 255.0;
    if (!full) {
        y = (y - 16.0 / 255.0) * 255.0 / 219.0;
        u *= 255.0 / 224.0;
        v *= 255.0 / 224.0;
    }
    color = vec4(y + 1.402 * v, y - 0.344136 * u - 0.714136 * v, y + 1.772 * u, 1.0);
}";

impl Painter {
    pub fn new(gl: glow::Context) -> Result<Self, String> {
        unsafe {
            let header = if gl.version().is_embedded { "#version 300 es\nprecision highp float;" } else { "#version 150" };
            let program = gl.create_program()?;
            for (kind, source) in [(glow::VERTEX_SHADER, VERTEX), (glow::FRAGMENT_SHADER, FRAGMENT)] {
                let shader = gl.create_shader(kind)?;
                gl.shader_source(shader, &format!("{header}{source}"));
                gl.compile_shader(shader);
                if !gl.get_shader_compile_status(shader) {
                    return Err(gl.get_shader_info_log(shader));
                }
                gl.attach_shader(program, shader);
            }
            gl.link_program(program);
            if !gl.get_program_link_status(program) {
                return Err(gl.get_program_info_log(program));
            }
            let previous = gl.get_parameter_i32(glow::CURRENT_PROGRAM);
            gl.use_program(Some(program));
            for (unit, name) in ["luma", "blue", "red"].iter().enumerate() {
                gl.uniform_1_i32(gl.get_uniform_location(program, name).as_ref(), unit as i32);
            }
            gl.use_program(NonZeroU32::new(previous as u32).map(glow::NativeProgram));
            Ok(Painter {
                program,
                array: gl.create_vertex_array()?,
                planes: [texture(&gl, glow::LINEAR)?, texture(&gl, glow::LINEAR)?, texture(&gl, glow::LINEAR)?],
                target: None,
                full_range: gl.get_uniform_location(program, "full"),
                gl,
            })
        }
    }

    pub fn paint(&mut self, frame: &Frame) -> Result<slint::Image, String> {
        let gl = &self.gl;
        let header = frame.header();
        let (width, height) = frame.size();
        unsafe {
            // Slint keeps its own GL state between frames: put back everything touched here.
            let program = gl.get_parameter_i32(glow::CURRENT_PROGRAM);
            let array = gl.get_parameter_i32(glow::VERTEX_ARRAY_BINDING);
            let framebuffer = gl.get_parameter_i32(glow::DRAW_FRAMEBUFFER_BINDING);
            let unit = gl.get_parameter_i32(glow::ACTIVE_TEXTURE);
            let alignment = gl.get_parameter_i32(glow::UNPACK_ALIGNMENT);
            let mut viewport = [0; 4];
            gl.get_parameter_i32_slice(glow::VIEWPORT, &mut viewport);
            let switches = [glow::BLEND, glow::SCISSOR_TEST, glow::CULL_FACE, glow::STENCIL_TEST, glow::DEPTH_TEST].map(|s| (s, gl.is_enabled(s)));

            if self.target.is_none_or(|(_, _, w, h)| (w, h) != (width, height)) {
                if let Some((texture, framebuffer, _, _)) = self.target.take() {
                    gl.delete_framebuffer(framebuffer);
                    gl.delete_texture(texture);
                }
                // Mipmaps: a phone screen shown much smaller stays smooth and readable.
                let picture = texture(gl, glow::LINEAR_MIPMAP_LINEAR)?;
                gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA8 as i32, width, height, 0, glow::RGBA, glow::UNSIGNED_BYTE, PixelUnpackData::Slice(None));
                let buffer = gl.create_framebuffer()?;
                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(buffer));
                gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(picture), 0);
                self.target = Some((picture, buffer, width, height));
            }
            let (picture, buffer, ..) = self.target.unwrap();

            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
            for (index, plane) in self.planes.iter().enumerate() {
                let (w, h) = if index == 0 { (width, height) } else { ((width + 1) / 2, (height + 1) / 2) };
                gl.active_texture(glow::TEXTURE0 + index as u32);
                gl.bind_texture(glow::TEXTURE_2D, Some(*plane));
                gl.pixel_store_i32(glow::UNPACK_ROW_LENGTH, header.stride[index]);
                let length = header.stride[index] as usize * (h as usize - 1) + w as usize;
                let pixels = std::slice::from_raw_parts(header.data[index], length);
                gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::R8 as i32, w, h, 0, glow::RED, glow::UNSIGNED_BYTE, PixelUnpackData::Slice(Some(pixels)));
            }
            for (switch, _) in switches {
                gl.disable(switch);
            }
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(buffer));
            gl.viewport(0, 0, width, height);
            gl.use_program(Some(self.program));
            gl.uniform_1_i32(self.full_range.as_ref(), (header.format == 12) as i32);
            gl.bind_vertex_array(Some(self.array));
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(picture));
            gl.generate_mipmap(glow::TEXTURE_2D);

            for index in 0..3 {
                gl.active_texture(glow::TEXTURE0 + index);
                gl.bind_texture(glow::TEXTURE_2D, None);
            }
            gl.active_texture(unit as u32);
            gl.pixel_store_i32(glow::UNPACK_ROW_LENGTH, 0);
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, alignment);
            gl.bind_vertex_array(NonZeroU32::new(array as u32).map(glow::NativeVertexArray));
            gl.use_program(NonZeroU32::new(program as u32).map(glow::NativeProgram));
            gl.bind_framebuffer(glow::FRAMEBUFFER, NonZeroU32::new(framebuffer as u32).map(glow::NativeFramebuffer));
            gl.viewport(viewport[0], viewport[1], viewport[2], viewport[3]);
            for (switch, on) in switches {
                if on {
                    gl.enable(switch);
                }
            }
            Ok(slint::BorrowedOpenGLTextureBuilder::new_gl_2d_rgba_texture(picture.0, (width as u32, height as u32).into()).build())
        }
    }
}

unsafe fn texture(gl: &glow::Context, shrink: u32) -> Result<glow::Texture, String> {
    let texture = gl.create_texture()?;
    gl.bind_texture(glow::TEXTURE_2D, Some(texture));
    for (name, value) in [
        (glow::TEXTURE_MIN_FILTER, shrink),
        (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
        (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
        (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
    ] {
        gl.tex_parameter_i32(glow::TEXTURE_2D, name, value as i32);
    }
    Ok(texture)
}

const _: () = {
    // The offsets the shipped FFmpeg uses.
    assert!(std::mem::offset_of!(FrameHeader, stride) == 64 && std::mem::offset_of!(FrameHeader, width) == 104);
    assert!(std::mem::offset_of!(FrameHeader, format) == 116);
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_and_parameters() {
        assert!(!has_picture(&[0, 0, 0, 1, 0x67, 1, 2, 0, 0, 1, 0x68, 3]));
        assert!(has_picture(&[0, 0, 0, 1, 0x67, 1, 2, 0, 0, 1, 0x65, 3]));
        assert!(!has_picture(&[0, 0, 1]));
    }
}
