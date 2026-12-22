//! Finding phones, pairing over Wi-Fi and screenshots, through the bundled adb.
use std::io::{self, Read, Write};
use std::net::{Ipv6Addr, TcpStream};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Clone, PartialEq, Debug)]
pub struct Device {
    pub serial: String,
    pub state: String,
    pub model: String,
    pub connection: &'static str,
}

impl Device {
    pub fn authorized(&self) -> bool {
        self.state == "device"
    }
}

pub fn tools() -> PathBuf {
    let exe = std::env::current_exe().unwrap_or_default();
    exe.parent().unwrap_or(Path::new(".")).join("tools")
}

pub fn command(program: &Path) -> Command {
    let mut command = Command::new(program);
    command.creation_flags(CREATE_NO_WINDOW).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    if let Some(folder) = program.parent() {
        command.current_dir(folder);
    }
    command
}

struct Output {
    ok: bool,
    out: Vec<u8>,
    err: String,
}

impl Output {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.out).trim().to_string()
    }
    fn describe(&self, fallback: &str) -> String {
        let all = format!("{}\n{}", self.err.trim(), self.text());
        match all.trim() {
            "" => fallback.into(),
            text => text.chars().take(2000).collect(),
        }
    }
}

fn run(arguments: &[&str], limit: Duration, input: Option<&str>) -> Result<Output, String> {
    let adb = tools().join("scrcpy").join("adb.exe");
    let mut command = command(&adb);
    command.args(arguments);
    if input.is_some() {
        command.stdin(Stdio::piped());
    }
    let mut child = command.spawn().map_err(|e| format!("ADB non si avvia: {e}. Estrai l'intero pacchetto di Major."))?;
    let (mut out, mut err) = (child.stdout.take().unwrap(), child.stderr.take().unwrap());
    let out = thread::spawn(move || {
        let mut bytes = Vec::new();
        // 128 MiB is far above any screenshot.
        let _ = (&mut out).take(128 << 20).read_to_end(&mut bytes);
        bytes
    });
    let err = thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = (&mut err).take(64 << 10).read_to_end(&mut bytes);
        String::from_utf8_lossy(&bytes).into_owned()
    });
    if let (Some(text), Some(mut stdin)) = (input, child.stdin.take()) {
        let _ = stdin.write_all(text.as_bytes());
    }
    if !crate::win::wait(&child, limit.as_millis() as u32) {
        let _ = child.kill();
        let _ = child.wait();
        return Err("ADB non ha risposto entro il tempo previsto. Controlla il telefono e riprova.".into());
    }
    let ok = child.wait().map(|status| status.success()).unwrap_or(false);
    Ok(Output { ok, out: out.join().unwrap_or_default(), err: err.join().unwrap_or_default() })
}

fn checked(output: Output) -> Result<Output, String> {
    if output.ok { Ok(output) } else { Err(output.describe("ADB ha restituito un errore.")) }
}

pub fn devices() -> Result<Vec<Device>, String> {
    let output = checked(run(&["devices", "-l"], Duration::from_secs(12), None)?)?;
    Ok(parse_devices(&output.text()))
}

pub fn parse_devices(text: &str) -> Vec<Device> {
    let mut found: Vec<Device> = Vec::new();
    for line in text.lines().map(str::trim) {
        if line.starts_with("List of devices") || line.starts_with('*') {
            continue;
        }
        let mut words = line.split_whitespace();
        let (Some(serial), Some(state)) = (words.next(), words.next()) else { continue };
        if !["device", "unauthorized", "offline", "recovery", "sideload", "bootloader", "no", "authorizing", "connecting"].contains(&state) {
            continue;
        }
        let model = words.find_map(|word| word.strip_prefix("model:")).unwrap_or("").replace('_', " ");
        let connection = if serial.starts_with("emulator-") {
            "Emulatore"
        } else if serial.contains(':') || serial.contains("_adb-tls-") {
            "Wi-Fi"
        } else {
            "USB"
        };
        if found.iter().all(|device| device.serial != serial) {
            found.push(Device {
                serial: serial.into(),
                state: if state == "no" { "no permissions".into() } else { state.into() },
                model: if model.trim().is_empty() { "Android".into() } else { model },
                connection,
            });
        }
    }
    found
}

/// Calls back at once whenever a phone is plugged in, authorized or removed.
/// The adb server pushes the list, so no process is started again and again.
pub fn watch(changed: impl Fn(Result<Vec<Device>, String>) + Send + 'static) {
    thread::spawn(move || loop {
        if let Err(error) = follow(&changed) {
            if error.kind() == io::ErrorKind::ConnectionRefused {
                if let Err(message) = run(&["start-server"], Duration::from_secs(15), None).and_then(checked) {
                    changed(Err(message));
                    thread::sleep(Duration::from_secs(5));
                }
            }
        }
        thread::sleep(Duration::from_millis(300));
    });
}

fn follow(changed: &impl Fn(Result<Vec<Device>, String>)) -> io::Result<()> {
    let mut server = TcpStream::connect_timeout(&([127, 0, 0, 1], 5037).into(), Duration::from_secs(2))?;
    server.write_all(b"0014host:track-devices-l")?;
    let mut reply = [0; 4];
    server.read_exact(&mut reply)?;
    if &reply != b"OKAY" {
        // An unexpected answer: ask adb the slow way, every few seconds.
        thread::sleep(Duration::from_secs(3));
        changed(devices());
        return Ok(());
    }
    loop {
        server.read_exact(&mut reply)?;
        let length = std::str::from_utf8(&reply).ok().and_then(|hex| usize::from_str_radix(hex, 16).ok());
        let mut list = vec![0; length.ok_or(io::ErrorKind::InvalidData)?];
        server.read_exact(&mut list)?;
        changed(Ok(parse_devices(&String::from_utf8_lossy(&list))));
    }
}

pub fn pair(address: &str, code: &str) -> Result<(), String> {
    let address = endpoint(address)?;
    if code.len() != 6 || !code.bytes().all(|b| b.is_ascii_digit()) {
        return Err("Inserisci il codice di associazione di 6 cifre visualizzato sul telefono.".into());
    }
    // Through standard input, so the code is not visible in the process list.
    let mut output = run(&["pair", &address], Duration::from_secs(45), Some(&format!("{code}\n")))?;
    output.out = output.text().replace(code, "******").into_bytes();
    output.err = output.err.replace(code, "******");
    let output = checked(output)?;
    if !output.text().to_lowercase().contains("successfully paired") {
        return Err(output.describe("Associazione non riuscita. Verifica porta e codice sul telefono."));
    }
    Ok(())
}

pub fn connect(address: &str) -> Result<(), String> {
    let output = checked(run(&["connect", &endpoint(address)?], Duration::from_secs(20), None)?)?;
    // "failed to connect to" must not pass for "connected to".
    if !output.text().to_lowercase().contains("connected to") {
        return Err(output.describe("Connessione non riuscita. Usa la porta di connessione, diversa da quella di associazione."));
    }
    Ok(())
}

pub fn screenshot(serial: &str, path: &Path) -> Result<(), String> {
    let output = run(&["-s", serial, "exec-out", "screencap", "-p"], Duration::from_secs(25), None)?;
    if !output.ok {
        return Err(format!("Screenshot non riuscito: {}", output.err.trim()));
    }
    if !output.out.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err("ADB non ha restituito un'immagine PNG valida.".into());
    }
    std::fs::write(path, &output.out).map_err(|e| format!("Screenshot non salvato: {e}"))
}

/// IP:port, name:port or [IPv6]:port.
fn endpoint(text: &str) -> Result<String, String> {
    let text = text.trim();
    let valid = text.rsplit_once(':').is_some_and(|(host, port)| {
        let host_ok = match host.strip_prefix('[').and_then(|h| h.strip_suffix(']')) {
            Some(address) => address.parse::<Ipv6Addr>().is_ok(),
            None => {
                let edge = |b: Option<u8>| b.is_some_and(|b| b.is_ascii_alphanumeric());
                host.len() <= 253
                    && edge(host.bytes().next())
                    && edge(host.bytes().last())
                    && host.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
            }
        };
        host_ok && port.bytes().all(|b| b.is_ascii_digit()) && port.parse::<u16>().is_ok_and(|port| port > 0)
    });
    if valid { Ok(text.into()) } else { Err("Indirizzo non valido. Usa IP:porta, nome:porta oppure [IPv6]:porta.".into()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_list() {
        let list = parse_devices("List of devices attached\n* daemon started\nR58N device usb:1-1 product:x model:SM_G991B device:o1s\n192.168.1.5:5555\toffline\nABC unauthorized usb:2\nABC unauthorized\nemulator-5554 device model:\n");
        let brief: Vec<_> = list.iter().map(|d| (d.model.as_str(), d.connection, d.authorized())).collect();
        assert_eq!(brief, [("SM G991B", "USB", true), ("Android", "Wi-Fi", false), ("Android", "USB", false), ("Android", "Emulatore", true)]);
    }

    #[test]
    fn endpoints() {
        for good in ["192.168.1.42:37123", " telefono.lan:5555 ", "[fe80::1]:5555"] {
            assert!(endpoint(good).is_ok(), "{good}");
        }
        for bad in ["192.168.1.42", "a:0", "a:70000", "-x:1", "fe80::1:5555", "[x]:1", "a:+1", ":1", "a b:1"] {
            assert!(endpoint(bad).is_err(), "{bad}");
        }
    }
}
