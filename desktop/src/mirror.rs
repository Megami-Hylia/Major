//! USB / ADB mirroring sessions: one scrcpy process per phone, reconnected when the cable comes back.
use crate::adb::{self, Device};
use crate::settings::Options;
use crate::win;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read};
use std::os::windows::io::{AsHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::process::Child;
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::Duration;

pub trait Events: Send + Sync + 'static {
    fn log(&self, serial: &str, message: &str);
    fn exited(&self, serial: &str, code: i32);
}

#[derive(Default)]
struct State {
    stop: bool,
    done: bool,
    process: Option<(u32, OwnedHandle)>,
}

struct Session {
    record: bool,
    state: Mutex<State>,
    changed: Condvar,
}

impl Session {
    /// True when the user ended the session before the time was up.
    fn stopped_within(&self, time: Duration) -> bool {
        self.changed.wait_timeout_while(self.state.lock().unwrap(), time, |state| !state.stop).unwrap().0.stop
    }
    fn wait_done(&self, time: Duration) -> bool {
        self.changed.wait_timeout_while(self.state.lock().unwrap(), time, |state| !state.done).unwrap().0.done
    }
}

pub struct Mirrors {
    sessions: Mutex<HashMap<String, Arc<Session>>>,
    events: Box<dyn Events>,
}

impl Mirrors {
    pub fn new(events: Box<dyn Events>) -> Arc<Self> {
        Arc::new(Mirrors { sessions: Mutex::default(), events })
    }

    pub fn running(&self, serial: &str) -> bool {
        self.sessions.lock().unwrap().contains_key(serial)
    }

    pub fn count(&self) -> usize {
        self.sessions.lock().unwrap().len()
    }

    pub fn start(self: &Arc<Self>, device: Device, options: Options, record: Option<PathBuf>) -> Result<(), String> {
        let folder = adb::tools().join("scrcpy");
        if ["adb.exe", "scrcpy.exe", "scrcpy-server"].iter().any(|file| !folder.join(file).exists()) {
            return Err("Mancano ADB o scrcpy. Estrai l'intero pacchetto di Major.".into());
        }
        let mut sessions = self.sessions.lock().unwrap();
        if sessions.contains_key(&device.serial) {
            return Err("Questo dispositivo ha già una sessione attiva.".into());
        }
        let child = spawn(&device, &options, record.as_deref())?;
        let session = Arc::new(Session { record: record.is_some(), state: Mutex::default(), changed: Condvar::new() });
        sessions.insert(device.serial.clone(), session.clone());
        drop(sessions);
        let this = self.clone();
        thread::spawn(move || {
            let code = this.supervise(&session, child, &device, &options, record);
            this.sessions.lock().unwrap().remove(&device.serial);
            session.state.lock().unwrap().done = true;
            session.changed.notify_all();
            this.events.exited(&device.serial, code);
        });
        Ok(())
    }

    /// Blocks until the session is over; closing the window first lets scrcpy finalize a recording.
    pub fn stop(&self, serial: &str, grace: Duration) {
        let Some(session) = self.sessions.lock().unwrap().get(serial).cloned() else { return };
        let asked = {
            let mut state = session.state.lock().unwrap();
            state.stop = true;
            state.process.as_ref().is_some_and(|(id, _)| win::close_windows(*id))
        };
        session.changed.notify_all();
        if asked && session.wait_done(grace) {
            return;
        }
        if let Some((_, process)) = &session.state.lock().unwrap().process {
            if session.record {
                self.events.log(serial, "Chiusura forzata: verifica la registrazione, che potrebbe non essere stata finalizzata.");
            }
            win::terminate(process);
        }
        session.wait_done(Duration::from_secs(3));
    }

    pub fn stop_all(&self, grace: Duration) {
        let serials: Vec<String> = self.sessions.lock().unwrap().keys().cloned().collect();
        thread::scope(|scope| {
            for serial in &serials {
                scope.spawn(move || self.stop(serial, grace));
            }
        });
    }

    fn supervise(&self, session: &Session, mut child: Child, device: &Device, options: &Options, record: Option<PathBuf>) -> i32 {
        let serial = &device.serial;
        let mut current = record.clone();
        let mut reconnects = 0;
        loop {
            self.events.log(serial, &match &current {
                Some(path) => format!("Avvio mirroring con registrazione: {}", path.display()),
                None => "Avvio mirroring.".into(),
            });
            {
                let mut state = session.state.lock().unwrap();
                state.process = child.as_handle().try_clone_to_owned().ok().map(|handle| (child.id(), handle));
                // Ended while this process was starting.
                if state.stop {
                    let _ = child.kill();
                }
            }
            let (out, err) = (child.stdout.take(), child.stderr.take());
            thread::scope(|scope| {
                scope.spawn(|| self.forward(serial, out));
                scope.spawn(|| self.forward(serial, err));
            });
            let code = child.wait().ok().and_then(|status| status.code()).unwrap_or(-1);
            session.state.lock().unwrap().process = None;
            // 2 is scrcpy's "device disconnected".
            if code != 2 || !options.reconnect || session.stopped_within(Duration::ZERO) {
                return code;
            }
            let mut again = None;
            for attempt in 1..=10 {
                self.events.log(serial, &format!("Dispositivo scollegato. Tentativo di riconnessione {attempt}/10…"));
                if session.stopped_within(Duration::from_secs(3)) {
                    return 0;
                }
                let back = || adb::devices().is_ok_and(|list| list.iter().any(|d| d.serial == *serial && d.authorized()));
                if !back() {
                    if device.connection != "Wi-Fi" {
                        continue;
                    }
                    if let Err(error) = adb::connect(serial) {
                        self.events.log(serial, &format!("Riconnessione: {error}"));
                    }
                    if !back() {
                        continue;
                    }
                }
                current = record.as_ref().map(|path| {
                    reconnects += 1;
                    segment(path, reconnects)
                });
                match spawn(device, options, current.as_deref()) {
                    Ok(child) => {
                        again = Some(child);
                        break;
                    }
                    Err(error) => self.events.log(serial, &format!("Riconnessione: {error}")),
                }
            }
            match again {
                Some(next) => child = next,
                None => {
                    self.events.log(serial, "Riconnessione terminata. Collega il dispositivo e premi Avvia mirroring per riprovare.");
                    return code;
                }
            }
        }
    }

    fn forward(&self, serial: &str, stream: Option<impl Read>) {
        let Some(stream) = stream else { return };
        for line in BufReader::new(stream).split(b'\n').map_while(Result::ok) {
            let line = String::from_utf8_lossy(&line);
            if !line.trim().is_empty() {
                self.events.log(serial, line.trim());
            }
        }
    }
}

fn segment(path: &Path, number: usize) -> PathBuf {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    path.with_file_name(format!("{stem}-reconnect-{number}.mp4"))
}

fn arguments(device: &Device, options: &Options, record: Option<&Path>) -> Vec<String> {
    let mut list = vec![
        format!("--serial={}", device.serial),
        format!("--window-title=Major · {}", device.model),
        format!("--max-size={}", options.max_size),
        format!("--video-bit-rate={}M", options.bit_rate_mbps),
        format!("--max-fps={}", options.max_fps),
        "--no-audio".into(),
    ];
    for (wanted, flag) in [
        (options.stay_awake, "--stay-awake"),
        (options.turn_screen_off, "--turn-screen-off"),
        (options.fullscreen, "--fullscreen"),
        (options.use_uhid_keyboard, "--keyboard=uhid"),
    ] {
        if wanted {
            list.push(flag.into());
        }
    }
    if let Some(path) = record {
        list.push(format!("--record={}", path.display()));
    }
    list
}

fn spawn(device: &Device, options: &Options, record: Option<&Path>) -> Result<Child, String> {
    let folder = adb::tools().join("scrcpy");
    adb::command(&folder.join("scrcpy.exe"))
        .args(arguments(device, options, record))
        .env("ADB", folder.join("adb.exe"))
        .env("SCRCPY_SERVER_PATH", folder.join("scrcpy-server"))
        .spawn()
        .map_err(|e| format!("Il mirroring non si avvia: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrcpy_arguments() {
        let device = Device { serial: "R58N".into(), state: "device".into(), model: "Pixel 8".into(), connection: "USB" };
        let options = Options { fullscreen: true, ..Options::default() };
        let list = arguments(&device, &options, Some(Path::new("C:\\a b\\x.mp4")));
        assert_eq!(list, ["--serial=R58N", "--window-title=Major · Pixel 8", "--max-size=1920", "--video-bit-rate=8M", "--max-fps=60", "--no-audio", "--stay-awake", "--fullscreen", "--record=C:\\a b\\x.mp4"]);
        assert_eq!(segment(Path::new("C:\\v\\x.mp4"), 2), Path::new("C:\\v\\x-reconnect-2.mp4"));
    }
}
