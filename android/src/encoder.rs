//! The phone's hardware H.264 encoder, tuned for delay.
use jni::objects::JObject;
use jni::JNIEnv;
use ndk::media::media_codec::{DequeuedOutputBufferInfoResult, MediaCodec, MediaCodecDirection};
use ndk::media::media_format::MediaFormat;
use ndk::native_window::NativeWindow;
use std::io::{self, ErrorKind};
use std::time::Duration;

const COLOR_FORMAT_SURFACE: i32 = 0x7F00_0789;

pub struct Encoder {
    // In this order: the window goes before the codec it belongs to.
    window: NativeWindow,
    codec: MediaCodec,
}

fn failed(_: impl std::fmt::Debug) -> io::Error {
    io::Error::new(ErrorKind::Unsupported, "Il codificatore video del telefono non accetta questa qualità. Riduci lato massimo o frame rate.")
}

impl Encoder {
    pub fn new(width: i32, height: i32, bitrate: i32, fps: i32) -> io::Result<Self> {
        // Some phones refuse the hints: then only what every encoder must accept.
        Self::open(width, height, bitrate, fps, true).or_else(|_| Self::open(width, height, bitrate, fps, false))
    }

    fn open(width: i32, height: i32, bitrate: i32, fps: i32, tuned: bool) -> io::Result<Self> {
        let codec = MediaCodec::from_encoder_type("video/avc").ok_or_else(|| failed("no encoder"))?;
        let mut format = MediaFormat::new();
        format.set_str("mime", "video/avc");
        format.set_i32("width", width);
        format.set_i32("height", height);
        format.set_i32("color-format", COLOR_FORMAT_SURFACE);
        format.set_i32("bitrate", bitrate);
        format.set_i32("frame-rate", fps);
        format.set_i32("i-frame-interval", 10);
        // A still screen gets its last frame again, sharper.
        format.set_i64("repeat-previous-frame-after", 100_000);
        if tuned {
            format.set_i32("bitrate-mode", 2); // constant
            format.set_i32("priority", 0); // real time
            format.set_i32("latency", 1);
            format.set_i32("low-latency", 1);
            format.set_i32("max-bframes", 0);
            format.set_i32("operating-rate", fps);
            format.set_f32("max-fps-to-encoder", fps as f32);
            format.set_i32("color-standard", 4); // BT.601
            format.set_i32("color-range", 2); // limited
            format.set_i32("color-transfer", 3); // SDR
        }
        codec.configure(&format, None, MediaCodecDirection::Encoder).map_err(failed)?;
        let window = codec.create_input_surface().map_err(failed)?;
        codec.start().map_err(failed)?;
        Ok(Encoder { window, codec })
    }

    /// The Java view of the surface the screen is drawn into.
    pub fn surface<'a>(&self, env: &mut JNIEnv<'a>) -> io::Result<JObject<'a>> {
        // Both pointers belong to live objects, and the result is a local reference of this env.
        let surface = unsafe { JObject::from_raw(self.window.to_surface(env.get_raw()).cast()) };
        if surface.is_null() {
            return Err(failed("no surface"));
        }
        Ok(surface)
    }

    /// Hands the next packet (time, flags, bytes) to `send`; false when there is none yet.
    pub fn next(&self, send: impl FnOnce(i64, i32, &[u8]) -> io::Result<()>) -> io::Result<bool> {
        match self.codec.dequeue_output_buffer(Duration::from_millis(100)).map_err(io::Error::other)? {
            DequeuedOutputBufferInfoResult::Buffer(buffer) => {
                let info = *buffer.info();
                // Key frame and codec configuration have the same values as in the protocol.
                let place = info.offset().max(0) as usize..(info.offset() + info.size()).max(0) as usize;
                let result = match buffer.buffer().get(place) {
                    None | Some([]) => Ok(()),
                    Some(data) => send(info.presentation_time_us(), (info.flags() & 3) as i32, data),
                };
                self.codec.release_output_buffer(buffer, false).map_err(io::Error::other)?;
                result.map(|()| true)
            }
            _ => Ok(false),
        }
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        let _ = self.codec.stop();
    }
}
