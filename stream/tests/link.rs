//! Phone and PC talking over a real local socket.
use major_stream::receiver::{Events, Identity, Receiver, VideoSink};
use major_stream::{sender, write_message, read_message, CONFIGURE, PING, STOP, VIDEO};
use std::io;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Default, Clone)]
struct Log(Arc<Mutex<Vec<String>>>, Arc<Mutex<Option<Identity>>>);
impl Log {
    fn add(&self, text: String) {
        self.0.lock().unwrap().push(text);
    }
    fn wait(&self, text: &str) {
        let start = Instant::now();
        while !self.0.lock().unwrap().iter().any(|line| line.contains(text)) {
            assert!(start.elapsed() < Duration::from_secs(5), "missing {text}: {:?}", self.0.lock().unwrap());
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}
impl Events for Log {
    fn status(&self, message: &str) {
        self.add(message.into());
    }
    fn pairing_changed(&self) {
        self.add("pairing".into());
    }
    fn stream_stopped(&self) {
        self.add("stopped".into());
    }
    fn open_video(&self) -> io::Result<Box<dyn VideoSink>> {
        Ok(Box::new(self.clone()))
    }
    fn save(&self, identity: &Identity) -> io::Result<()> {
        *self.1.lock().unwrap() = Some(identity.clone());
        Ok(())
    }
}
impl VideoSink for Log {
    fn configure(&mut self, width: i32, height: i32) -> io::Result<()> {
        self.add(format!("configure {width}x{height}"));
        Ok(())
    }
    fn packet(&mut self, data: &[u8]) -> io::Result<()> {
        self.add(format!("packet {}", data.len()));
        Ok(())
    }
}

#[test]
fn pair_then_stream_then_revoke() {
    let log = Log::default();
    let mut receiver = Receiver::start(0, "PC".into(), Identity::generate().unwrap(), Box::new(log.clone())).unwrap();
    let (port, code) = (receiver.port(), receiver.pairing().0);

    let wrong_pc = format!("AAAA{}", &code[4..]);
    let error = sender::pair("127.0.0.1", port, &wrong_pc, "Telefono").err().unwrap();
    assert!(error.to_string().contains("Questo non è il PC"), "{error}");
    let wrong_secret = format!("{}{}", &code[..35], if code.ends_with("AAAA") { "BBBB" } else { "AAAA" });
    assert!(sender::pair("127.0.0.1", port, &wrong_secret, "Telefono").is_err());

    let paired = sender::pair("127.0.0.1", port, &code.to_lowercase(), "Telefono").unwrap();
    assert_eq!(paired.pc_name, "PC");
    assert!(sender::pair("127.0.0.1", port, &code, "Altro").is_err(), "a code works once");
    log.wait("stopped");

    let connect = || {
        // The slot of the previous connection is freed a moment after it closes.
        let start = Instant::now();
        loop {
            match sender::resume("127.0.0.1", port, &paired.pin, &paired.token, "Telefono") {
                Err(error) if error.to_string().contains("occupato") && start.elapsed().as_secs() < 3 => continue,
                other => return other,
            }
        }
    };
    let mut link = connect().unwrap();
    let int = |value: i32| value.to_be_bytes();
    write_message(&mut link, &[&[CONFIGURE], &int(1080), &int(2400), &int(60)]).unwrap();
    write_message(&mut link, &[&[VIDEO], &0i64.to_be_bytes(), &int(1), &[7; 500_000]]).unwrap();
    write_message(&mut link, &[&[PING]]).unwrap();
    assert_eq!(read_message(&mut link, 16).unwrap(), [PING]);
    log.wait("configure 1080x2400");
    log.wait("packet 500000");
    assert!(sender::resume("127.0.0.1", port, &paired.pin, &paired.token, "Due").is_err(), "one phone at a time");
    write_message(&mut link, &[&[STOP]]).unwrap();
    log.wait("terminata");

    // A restarted PC still knows the phone.
    receiver.stop();
    let saved = log.1.lock().unwrap().clone().unwrap();
    let receiver = Receiver::start(port, "PC".into(), saved, Box::new(log.clone())).unwrap();
    drop(connect().unwrap());
    receiver.revoke_all().unwrap();
    std::thread::sleep(Duration::from_millis(200));
    assert!(connect().is_err(), "revoked phones are refused");
}

#[test]
fn repeated_guesses_are_blocked() {
    let log = Log::default();
    let receiver = Receiver::start(0, "PC".into(), Identity::generate().unwrap(), Box::new(log)).unwrap();
    let code = receiver.pairing().0;
    let wrong = format!("{}{}", &code[..35], if code.ends_with("AAAA") { "BBBB" } else { "AAAA" });
    for _ in 0..5 {
        assert_eq!(sender::pair("127.0.0.1", receiver.port(), &wrong, "x").err().unwrap().kind(), io::ErrorKind::PermissionDenied);
        std::thread::sleep(Duration::from_millis(30));
    }
    assert!(sender::pair("127.0.0.1", receiver.port(), &code, "x").is_err(), "blocked after 5 failures");
}
