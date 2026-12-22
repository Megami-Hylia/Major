//! The phone's engine: encodes the screen and sends it to the PC.
//! Java keeps only what Android wants in Java: windows, consent and the service.
#![cfg(target_os = "android")]
mod encoder;

use encoder::Encoder;
use jni::objects::{JClass, JIntArray, JObject, JString, JValue};
use jni::sys::{jint, jstring};
use jni::JNIEnv;
use major_stream::{sender, write_message, CONFIGURE, PING, STOP, VIDEO};
use std::io::{self, ErrorKind, Read};
use std::net::{Shutdown, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const CONNECTING: i32 = 1;
const LIVE: i32 = 2;
const RECONNECTING: i32 = 3;
const ENDED: i32 = 4;
const FAILED: i32 = 5;

/// How long a lost network may take to come back.
const PATIENCE: Duration = Duration::from_secs(90);
const WRITE_LIMIT: Duration = Duration::from_secs(8);

/// Sessions are numbered by Java from 1; every session up to this one has to end.
static STOPPED: AtomicI32 = AtomicI32::new(0);
static RESIZED: AtomicBool = AtomicBool::new(false);
static SOCKET: Mutex<Option<(i32, TcpStream)>> = Mutex::new(None);
/// One session at a time: a new one waits for the old one to let go.
static RUNNING: Mutex<()> = Mutex::new(());

fn text(env: &mut JNIEnv, value: &JString) -> String {
    env.get_string(value).map(Into::into).unwrap_or_default()
}

/// What went wrong, in words for the person holding the phone.
fn explain(error: &io::Error) -> String {
    let text = error.to_string();
    if text.contains(sender::NOT_THIS_PC) {
        return sender::NOT_THIS_PC.into();
    }
    match error.kind() {
        ErrorKind::ConnectionRefused => "Major sul PC non è in ascolto. Apri «Ricevi da Android» e riprova.".into(),
        ErrorKind::TimedOut | ErrorKind::WouldBlock | ErrorKind::HostUnreachable | ErrorKind::NetworkUnreachable => {
            "Il PC non risponde. Controlla l'indirizzo, che i due dispositivi siano sulla stessa rete e che il firewall di Windows consenta Major.".into()
        }
        ErrorKind::PermissionDenied | ErrorKind::InvalidData | ErrorKind::NotFound | ErrorKind::Unsupported => text,
        ErrorKind::UnexpectedEof | ErrorKind::ConnectionReset | ErrorKind::ConnectionAborted | ErrorKind::BrokenPipe => {
            "Il PC ha chiuso il collegamento. Controlla che Major sia aperto su «Ricevi da Android».".into()
        }
        _ => format!("Collegamento non riuscito: {text}"),
    }
}

/// Returns "pin\ntoken\nPC name", or throws an IOException with the reason.
#[no_mangle]
pub extern "system" fn Java_com_major_android_Native_pair(
    mut env: JNIEnv, _: JClass, host: JString, port: jint, code: JString, device: JString,
) -> jstring {
    let (host, code, device) = (text(&mut env, &host), text(&mut env, &code), text(&mut env, &device));
    let result = sender::pair(&host, port as u16, &code, &device)
        .map_err(|error| explain(&error))
        .and_then(|paired| {
            let name = paired.pc_name.replace('\n', " ");
            env.new_string(format!("{}\n{}\n{name}", paired.pin, paired.token)).map_err(|error| error.to_string())
        });
    match result {
        Ok(value) => value.into_raw(),
        Err(message) => {
            let _ = env.throw_new("java/io/IOException", message);
            std::ptr::null_mut()
        }
    }
}

/// Runs a whole session on the calling thread: returns when it is over.
#[no_mangle]
pub extern "system" fn Java_com_major_android_Native_run(
    mut env: JNIEnv, _: JClass, session: JObject, id: jint, host: JString, port: jint, pin: JString, token: JString,
    device: JString, bitrate: jint, fps: jint,
) {
    let _alone = RUNNING.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let target = Target {
        host: text(&mut env, &host),
        port: port as u16,
        pin: text(&mut env, &pin),
        token: text(&mut env, &token),
        device: text(&mut env, &device),
    };
    let mut run = Run { env, session: &session, id, bitrate, fps, frames: 0 };
    // A panic must not take the whole app down with it.
    let end = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run.session(&target)))
        .unwrap_or_else(|_| Err(io::Error::other("errore interno")));
    *SOCKET.lock().unwrap() = None;
    match end {
        Ok(()) => run.state(ENDED, ""),
        Err(error) => run.state(FAILED, &explain(&error)),
    }
}

/// Never waits: a session stuck on a dead network is cut off after a moment.
#[no_mangle]
pub extern "system" fn Java_com_major_android_Native_stop(_: JNIEnv, _: JClass, id: jint) {
    STOPPED.fetch_max(id, Ordering::SeqCst);
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(700));
        if let Some((of, socket)) = &*SOCKET.lock().unwrap() {
            if *of <= id {
                let _ = socket.shutdown(Shutdown::Both);
            }
        }
    });
}

/// The screen may have turned.
#[no_mangle]
pub extern "system" fn Java_com_major_android_Native_resized(_: JNIEnv, _: JClass) {
    RESIZED.store(true, Ordering::SeqCst);
}

struct Target {
    host: String,
    port: u16,
    pin: String,
    token: String,
    device: String,
}

struct Run<'a> {
    env: JNIEnv<'a>,
    session: &'a JObject<'a>,
    id: i32,
    bitrate: i32,
    fps: i32,
    /// Frames sent on the current connection.
    frames: u64,
}

impl Run<'_> {
    fn stopped(&self) -> bool {
        STOPPED.load(Ordering::SeqCst) >= self.id
    }

    fn session(&mut self, target: &Target) -> io::Result<()> {
        self.state(CONNECTING, "");
        let mut lost: Option<Instant> = None;
        loop {
            self.frames = 0;
            let result = sender::resume(&target.host, target.port, &target.pin, &target.token, &target.device)
                .and_then(|link| self.stream(link));
            if self.stopped() {
                return Ok(());
            }
            let error = match result {
                Ok(()) => return Ok(()),
                Err(error) => error,
            };
            if self.frames > 0 {
                lost = Some(Instant::now());
            }
            // The PC may still believe in the connection that just died.
            let busy = error.kind() == ErrorKind::PermissionDenied && error.to_string().contains("occupato");
            let refused = matches!(error.kind(), ErrorKind::PermissionDenied | ErrorKind::InvalidData | ErrorKind::Unsupported);
            if lost.is_none_or(|since| since.elapsed() > PATIENCE) || refused && !busy {
                return Err(error);
            }
            self.state(RECONNECTING, "");
            for _ in 0..15 {
                if self.stopped() {
                    return Ok(());
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    }

    fn stream(&mut self, mut link: sender::Link) -> io::Result<()> {
        *SOCKET.lock().unwrap() = Some((self.id, link.sock.socket.try_clone()?));
        loop {
            RESIZED.store(false, Ordering::SeqCst);
            let size = self.size()?;
            // A new size needs a new encoder: its first frame is always a whole picture.
            let encoder = Encoder::new(size.0, size.1, self.bitrate, self.fps)?;
            let result = self.encode(&mut link, &encoder, size);
            // Before the encoder goes away, or Android would keep drawing into nothing.
            self.surface(&JObject::null(), size)?;
            if !result? {
                link.sock.extend(Duration::from_secs(1));
                let _ = write_message(&mut link, &[&[STOP]]);
                return Ok(());
            }
        }
    }

    /// Sends until the screen changes size (true) or the person stops (false).
    fn encode(&mut self, link: &mut sender::Link, encoder: &Encoder, size: (i32, i32)) -> io::Result<bool> {
        link.sock.extend(WRITE_LIMIT);
        write_message(link, &[&[CONFIGURE], &size.0.to_be_bytes(), &size.1.to_be_bytes(), &self.fps.to_be_bytes()])?;
        let surface = encoder.surface(&mut self.env)?;
        self.surface(&surface, size)?;
        let _ = self.env.delete_local_ref(surface);
        let mut last = Instant::now();
        loop {
            if self.stopped() {
                return Ok(false);
            }
            if RESIZED.swap(false, Ordering::SeqCst) && self.size()? != size {
                return Ok(true);
            }
            let sent = encoder.next(|time, flags, data| {
                link.sock.extend(WRITE_LIMIT);
                write_message(link, &[&[VIDEO], &time.to_be_bytes(), &flags.to_be_bytes(), data])
            })?;
            if sent {
                last = Instant::now();
                self.frames += 1;
                if self.frames == 1 {
                    self.state(LIVE, "");
                }
            } else if last.elapsed() > Duration::from_secs(3) {
                // A still screen sends nothing: check that the PC is there.
                link.sock.extend(WRITE_LIMIT);
                write_message(link, &[&[PING]])?;
                link.read_exact(&mut [0; 5])?;
                last = Instant::now();
            }
        }
    }

    // ----- calls to Java -----

    fn check<T>(&mut self, result: jni::errors::Result<T>) -> io::Result<T> {
        if self.env.exception_check().unwrap_or(false) {
            let _ = self.env.exception_describe();
            let _ = self.env.exception_clear();
        }
        result.map_err(|_| io::Error::new(ErrorKind::Unsupported, "Android ha interrotto la cattura dello schermo. Riavvia la condivisione."))
    }

    fn state(&mut self, state: i32, detail: &str) {
        let result = self.env.with_local_frame(4, |env| {
            let detail = env.new_string(detail)?;
            env.call_method(self.session, "state", "(ILjava/lang/String;)V", &[state.into(), JValue::Object(&detail)]).map(|_| ())
        });
        let _ = self.check(result);
    }

    fn size(&mut self) -> io::Result<(i32, i32)> {
        let result = self.env.with_local_frame(4, |env| {
            let array: JIntArray = env.call_method(self.session, "size", "()[I", &[])?.l()?.into();
            let mut size = [0; 2];
            env.get_int_array_region(array, 0, &mut size)?;
            Ok((size[0], size[1]))
        });
        self.check(result)
    }

    fn surface(&mut self, surface: &JObject, size: (i32, i32)) -> io::Result<()> {
        let arguments = [JValue::Object(surface), size.0.into(), size.1.into()];
        let result = self.env.call_method(self.session, "surface", "(Landroid/view/Surface;II)V", &arguments).map(|_| ());
        self.check(result)
    }
}
