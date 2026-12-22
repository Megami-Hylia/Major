//! Runs the bundled UxPlay receiver, which draws into a window of ours and reports on stdout.
use crate::adb;
use crate::settings::data_folder;
use crate::win::{self, Job};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, Stdio};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// Marks the lines that really come from UxPlay's event code: a device name cannot forge them.
fn nonce() -> String {
    use std::hash::{BuildHasher, Hasher};
    let random = || std::collections::hash_map::RandomState::new().build_hasher().finish();
    format!("{:016x}{:016x}", random(), random())
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum State {
    Stopped,
    Starting,
    Ready,
    Authenticating,
    Connected,
    Streaming,
    Stopping,
    Faulted,
}

pub enum Event {
    Status(State, String),
    Pin(Option<String>),
    Log(String),
}

enum Message {
    Line(String, bool),
    Closed,
    Stop,
}

pub struct AirPlay {
    sender: Sender<Message>,
    thread: Option<JoinHandle<()>>,
}

pub fn valid_name(name: &str) -> bool {
    !name.trim().is_empty() && name.trim() == name && name.len() <= 50 && !name.starts_with('-') && !name.chars().any(char::is_control)
}

impl AirPlay {
    pub fn start(window: usize, name: String, events: impl Fn(Event) + Send + 'static) -> Self {
        let (sender, receiver) = channel();
        let lines = sender.clone();
        let thread = thread::spawn(move || {
            events(Event::Status(State::Starting, "Avvio del ricevitore AirPlay…".into()));
            let (state, message) = match run(window, &name, lines, receiver, &events) {
                Ok(()) => (State::Stopped, "Ricevitore AirPlay spento.".into()),
                Err(message) => (State::Faulted, message),
            };
            events(Event::Pin(None));
            events(Event::Status(state, message));
        });
        AirPlay { sender, thread: Some(thread) }
    }

    pub fn running(&self) -> bool {
        self.thread.as_ref().is_some_and(|thread| !thread.is_finished())
    }

    pub fn ask_stop(&self) {
        let _ = self.sender.send(Message::Stop);
    }
}

impl Drop for AirPlay {
    fn drop(&mut self) {
        self.ask_stop();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn spawn(window: usize, name: &str, nonce: &str) -> Result<Child, String> {
    let tools = adb::tools().join("airplay");
    let program = tools.join("uxplay.exe");
    if !program.exists() {
        return Err("Il componente AirPlay manca. Ripristina la cartella tools/airplay di Major.".into());
    }
    let session = data_folder().join("airplay-session");
    let config = session.join("major-empty.uxplayrc");
    fs::create_dir_all(&session)
        .and_then(|_| fs::write(&config, "# Configurazione intenzionalmente vuota, gestita da Major.\n"))
        .map_err(|e| format!("Avvio AirPlay non riuscito: {e}"))?;
    let plugins = tools.join("lib").join("gstreamer-1.0");
    let scanner = tools.join("libexec").join("gstreamer-1.0").join("gst-plugin-scanner.exe");
    let registry = session.join("gstreamer-registry.bin");
    let path = std::env::var("PATH").unwrap_or_default();
    let mut command = adb::command(&program);
    command
        .current_dir(&session)
        .stdin(Stdio::piped())
        .arg("-rc").arg(&config)
        .args(["-n", name, "-nh", "-wid", &window.to_string()])
        // Code only on a device's first connection: the register remembers it, the key keeps this PC's identity.
        .arg("-pin")
        .arg("-reg").arg(session.join("uxplay.register"))
        .arg("-key").arg(session.join("uxplay.pem"))
        // -nohold: a device coming back after a network drop takes over instead of finding the PC busy.
        .args(["-fps", "60", "-nohold", "-p", "tcp", "7000", "-p", "udp", "6000"])
        .args(["-vs", "d3d11videosink", "-as", "wasapisink", "-nofreeze"])
        .env("PATH", format!("{};{};{path}", tools.join("bin").display(), tools.display()))
        .env("GST_DEBUG", "0")
        .env_remove("GST_DEBUG_FILE")
        .env("MAJOR_EVENT_NONCE", nonce);
    for suffix in ["", "_1_0"] {
        command
            .env(format!("GST_PLUGIN_PATH{suffix}"), &plugins)
            .env(format!("GST_PLUGIN_SYSTEM_PATH{suffix}"), &plugins)
            .env(format!("GST_PLUGIN_SCANNER{suffix}"), &scanner)
            .env(format!("GST_REGISTRY{suffix}"), &registry);
    }
    command.spawn().map_err(|e| format!("Avvio AirPlay non riuscito: {e}"))
}

fn run(window: usize, name: &str, lines: Sender<Message>, messages: Receiver<Message>, events: &impl Fn(Event)) -> Result<(), String> {
    let nonce = nonce();
    let job = Job::new().map_err(|e| format!("Avvio AirPlay non riuscito: {e}"))?;
    let mut child = spawn(window, name, &nonce)?;
    let mut stdin = child.stdin.take().unwrap();
    pump(child.stdout.take().unwrap(), lines.clone(), true);
    pump(child.stderr.take().unwrap(), lines, false);
    let result = (|| {
        // It waits for START, so nothing runs outside the job.
        job.add(&child).and_then(|_| stdin.write_all(b"START\n")).map_err(|e| format!("Avvio AirPlay non riuscito: {e}"))?;
        converse(&nonce, &messages, events)
    })();
    if result != Ok(false) {
        events(Event::Status(State::Stopping, "Interruzione della ricezione AirPlay…".into()));
        if stdin.write_all(b"STOP\n").is_ok() {
            win::wait(&child, 2000);
        }
    }
    let _ = child.kill();
    let code = child.wait().ok().and_then(|status| status.code()).unwrap_or(-1);
    match result {
        Ok(true) => Ok(()),
        Ok(false) => Err(format!("Il ricevitore AirPlay si è chiuso (codice {code}). Riavvialo o consulta la diagnostica.")),
        Err(message) => Err(message),
    }
}

/// Ok(true): the user stopped it. Ok(false): UxPlay ended by itself.
fn converse(nonce: &str, messages: &Receiver<Message>, events: &impl Fn(Event)) -> Result<bool, String> {
    let prefix = format!("MAJOR_AIRPLAY\t{nonce}\t");
    let started = Instant::now();
    let (mut ready, mut pin) = (false, None::<String>);
    let (mut second, mut count) = (Instant::now(), 0);
    let status = |state, text: &str| events(Event::Status(state, text.into()));
    loop {
        let wait = if ready { Duration::from_secs(3600) } else { Duration::from_secs(20).saturating_sub(started.elapsed()) };
        let (line, trusted) = match messages.recv_timeout(wait) {
            Ok(Message::Line(line, trusted)) => (line, trusted),
            Ok(Message::Stop) => return Ok(true),
            Ok(Message::Closed) | Err(RecvTimeoutError::Disconnected) => return Ok(false),
            Err(RecvTimeoutError::Timeout) if ready => continue,
            Err(RecvTimeoutError::Timeout) => {
                return Err("Avvio AirPlay non riuscito: il componente non ha confermato l'avvio entro 20 secondi.".into())
            }
        };
        let event = line.strip_prefix(&prefix).filter(|_| trusted);
        let mut clear_pin = || {
            pin = None;
            events(Event::Pin(None));
        };
        match event {
            Some("ready") => {
                ready = true;
                status(State::Ready, "Ricevitore AirPlay pronto sulla rete locale.");
            }
            Some("connected") => {
                clear_pin();
                status(State::Connected, "Dispositivo Apple collegato, in attesa del video.");
            }
            Some("streaming") => {
                clear_pin();
                status(State::Streaming, "Video AirPlay in ricezione.");
            }
            Some("disconnected") if pin.is_some() => {
                status(State::Authenticating, "Inserisci sull'iPad o iPhone il codice ancora mostrato sul PC.")
            }
            Some("disconnected") => status(State::Ready, "Trasmissione terminata. Il ricevitore resta disponibile."),
            Some(other) => match other.strip_prefix("pin\t").filter(|p| p.len() == 4 && p.bytes().all(|b| b.is_ascii_digit())) {
                Some(code) => {
                    pin = Some(code.into());
                    events(Event::Pin(pin.clone()));
                    status(State::Authenticating, "Inserisci sul dispositivo il codice mostrato sul PC.");
                }
                None => events(Event::Log("[Evento del componente AirPlay non valido]".into())),
            },
            None if !line.trim().is_empty() => {
                // A broken network can print hundreds of lines a second.
                if second.elapsed() > Duration::from_secs(1) {
                    (second, count) = (Instant::now(), 0);
                }
                count += 1;
                if count <= 40 {
                    events(Event::Log(sanitize(&line)));
                }
            }
            None => {}
        }
    }
}

fn pump(stream: impl Read + Send + 'static, lines: Sender<Message>, trusted: bool) {
    thread::spawn(move || {
        let mut reader = BufReader::new(stream);
        let mut line = Vec::new();
        while matches!((&mut reader).take(4096).read_until(b'\n', &mut line), Ok(n) if n > 0) {
            let _ = lines.send(Message::Line(String::from_utf8_lossy(&line).trim_end().into(), trusted));
            line.clear();
        }
        if trusted {
            let _ = lines.send(Message::Closed);
        }
    });
}

/// The log can be shared: codes must not end up in it.
fn sanitize(line: &str) -> String {
    let lower = line.to_lowercase();
    let mentions_pin = lower.split(|c: char| !c.is_alphanumeric()).any(|word| word == "pin");
    if mentions_pin || line.contains("MAJOR_AIRPLAY") || lower.contains("password") || lower.contains("passphrase") {
        return "[Messaggio di autenticazione omesso]".into();
    }
    let (mut out, mut digits) = (String::new(), String::new());
    for c in line.chars().filter(|c| !c.is_control()).take(1200).chain(['\n']) {
        if c.is_ascii_digit() {
            digits.push(c);
            continue;
        }
        out.push_str(if digits.len() == 4 { "[numero]" } else { &digits });
        digits.clear();
        out.push(c);
    }
    out.pop();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_stay_out_of_the_log() {
        assert_eq!(sanitize("client 1234 port 7000, id 12345 x9"), "client [numero] port [numero], id 12345 x9");
        assert_eq!(sanitize("CLIENT PIN = 55"), "[Messaggio di autenticazione omesso]");
        assert_eq!(sanitize("spinning up"), "spinning up");
    }

    #[test]
    fn events_need_the_nonce() {
        let (sender, receiver) = channel();
        for (text, trusted) in [("MAJOR_AIRPLAY\tn\tready", true), ("MAJOR_AIRPLAY\tn\tpin\t0042", true), ("MAJOR_AIRPLAY\tn\tpin\t1111", false), ("MAJOR_AIRPLAY\tx\tpin\t2222", true), ("MAJOR_AIRPLAY\tn\tstreaming", true)] {
            sender.send(Message::Line(text.into(), trusted)).unwrap();
        }
        sender.send(Message::Stop).unwrap();
        let seen = std::cell::RefCell::new(Vec::new());
        let result = converse("n", &receiver, &|event| {
            seen.borrow_mut().push(match event {
                Event::Status(state, _) => format!("{state:?}"),
                Event::Pin(pin) => format!("pin {pin:?}"),
                Event::Log(_) => "log".into(),
            })
        });
        assert_eq!(result, Ok(true));
        assert_eq!(*seen.borrow(), ["Ready", "pin Some(\"0042\")", "Authenticating", "log", "log", "pin None", "Streaming"]);
    }
}
