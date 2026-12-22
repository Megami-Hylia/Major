//! PC side: listens for phones, pairs them and hands out the video packets.
use crate::protocol::*;
use crate::sender::provider;
use ring::digest::{digest, SHA256};
use ring::rand::{SecureRandom, SystemRandom};
use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer};
use rustls::{ServerConfig, ServerConnection, StreamOwned};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io;
use std::net::{IpAddr, Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const CODE_LIFE: Duration = Duration::from_secs(120);
const AUTH_LIMIT: Duration = Duration::from_secs(10);
const IDLE_LIMIT: Duration = Duration::from_secs(15);

/// The PC identity and the phones it knows. The caller stores it encrypted.
#[derive(Serialize, Deserialize, Clone)]
pub struct Identity {
    certificate: Vec<u8>,
    key: Vec<u8>,
    phones: Vec<Phone>,
}

#[derive(Serialize, Deserialize, Clone)]
struct Phone {
    hash: String,
    device: String,
}

impl Identity {
    pub fn generate() -> io::Result<Self> {
        let made = rcgen::generate_simple_self_signed(vec!["major".into()]).map_err(io::Error::other)?;
        Ok(Identity {
            certificate: made.cert.der().to_vec(),
            key: made.signing_key.serialize_der(),
            phones: Vec::new(),
        })
    }
}

/// Everything the window needs to know. Called from the network threads.
pub trait Events: Send + Sync + 'static {
    fn status(&self, message: &str);
    fn pairing_changed(&self);
    fn stream_stopped(&self);
    /// One per connection; decodes on that connection's thread.
    fn open_video(&self) -> io::Result<Box<dyn VideoSink>>;
    fn save(&self, identity: &Identity) -> io::Result<()>;
}

pub trait VideoSink {
    fn configure(&mut self, width: i32, height: i32) -> io::Result<()>;
    fn packet(&mut self, data: &[u8]) -> io::Result<()>;
}

struct Pairing {
    code: String,
    /// The phone's proof and ours.
    proofs: (String, String),
    until: Instant,
}

struct Shared {
    events: Box<dyn Events>,
    config: Arc<ServerConfig>,
    pc_name: String,
    fingerprint: Vec<u8>,
    identity: Mutex<Identity>,
    pairing: Mutex<Pairing>,
    failures: Mutex<HashMap<IpAddr, Vec<Instant>>>,
    connections: Mutex<HashMap<u64, TcpStream>>,
    streaming: AtomicBool,
    stopping: AtomicBool,
    random: SystemRandom,
}

pub struct Receiver {
    shared: Arc<Shared>,
    port: u16,
    accepting: Option<JoinHandle<()>>,
}

impl Receiver {
    pub fn start(port: u16, pc_name: String, identity: Identity, events: Box<dyn Events>) -> io::Result<Self> {
        let certificate = CertificateDer::from(identity.certificate.clone());
        let key = PrivatePkcs8KeyDer::from(identity.key.clone());
        let config = ServerConfig::builder_with_provider(Arc::new(provider()))
            .with_safe_default_protocol_versions()
            .map_err(io::Error::other)?
            .with_no_client_auth()
            .with_single_cert(vec![certificate], key.into())
            .map_err(io::Error::other)?;
        let listener = TcpListener::bind(("0.0.0.0", port))?;
        let port = listener.local_addr()?.port();
        let shared = Arc::new(Shared {
            events,
            config: Arc::new(config),
            pc_name,
            fingerprint: digest(&SHA256, &identity.certificate).as_ref().to_vec(),
            identity: Mutex::new(identity),
            pairing: Mutex::new(Pairing { code: String::new(), proofs: Default::default(), until: Instant::now() }),
            failures: Mutex::default(),
            connections: Mutex::default(),
            streaming: AtomicBool::new(false),
            stopping: AtomicBool::new(false),
            random: SystemRandom::new(),
        });
        shared.new_code()?;
        let accepting = {
            let shared = shared.clone();
            thread::Builder::new().name("receiver".into()).spawn(move || accept(shared, listener))?
        };
        shared.events.status("In attesa del telefono. Associa con il codice temporaneo.");
        Ok(Receiver { shared, port, accepting: Some(accepting) })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// The code in 2 groups and the seconds it is still valid for (0: expired or used).
    pub fn pairing(&self) -> (String, u64) {
        let pairing = self.shared.pairing.lock().unwrap();
        (pairing.code.clone(), pairing.until.saturating_duration_since(Instant::now()).as_secs())
    }

    pub fn new_code(&self) -> io::Result<()> {
        self.shared.new_code()?;
        self.shared.events.pairing_changed();
        Ok(())
    }

    pub fn revoke_all(&self) -> io::Result<()> {
        {
            let mut identity = self.shared.identity.lock().unwrap();
            identity.phones.clear();
            self.shared.events.save(&identity)?;
        }
        self.shared.disconnect_all();
        self.new_code()
    }

    pub fn stop(&mut self) {
        let Some(accepting) = self.accepting.take() else { return };
        self.shared.stopping.store(true, Ordering::SeqCst);
        // Wakes the blocked accept().
        let _ = TcpStream::connect_timeout(&([127, 0, 0, 1], self.port).into(), Duration::from_secs(1));
        self.shared.disconnect_all();
        let _ = accepting.join();
    }
}

impl Drop for Receiver {
    fn drop(&mut self) {
        self.stop();
    }
}

fn accept(shared: Arc<Shared>, listener: TcpListener) {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let mut workers: Vec<JoinHandle<()>> = Vec::new();
    for socket in listener.incoming() {
        if shared.stopping.load(Ordering::SeqCst) {
            break;
        }
        let Ok(socket) = socket else {
            thread::sleep(Duration::from_millis(100));
            continue;
        };
        workers.retain(|worker| !worker.is_finished());
        let Ok(peer) = socket.peer_addr() else { continue };
        if workers.len() >= 4 || shared.is_limited(peer.ip()) {
            continue;
        }
        let (Ok(copy), Ok(())) = (socket.try_clone(), socket.set_nodelay(true)) else { continue };
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        shared.connections.lock().unwrap().insert(id, copy);
        let state = shared.clone();
        workers.push(thread::spawn(move || {
            serve(&state, socket, peer.ip());
            state.connections.lock().unwrap().remove(&id);
        }));
    }
    drop(listener);
    shared.disconnect_all();
    for worker in workers {
        let _ = worker.join();
    }
}

/// Frees the single video slot however the connection ends.
struct Slot<'a>(&'a AtomicBool);
impl Drop for Slot<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

fn serve(shared: &Shared, socket: TcpStream, peer: IpAddr) {
    let mut authenticated = false;
    let result = converse(shared, socket, peer, &mut authenticated);
    if shared.stopping.load(Ordering::SeqCst) {
        if authenticated {
            shared.events.stream_stopped();
        }
        return;
    }
    let message = match result {
        Ok(()) => "In attesa del telefono. La condivisione è terminata.",
        Err(error) if !authenticated => {
            if error.kind() == io::ErrorKind::UnexpectedEof {
                return;
            }
            "Connessione non autorizzata o messaggio non valido."
        }
        Err(error) if error.kind() == io::ErrorKind::InvalidData => {
            "Video non supportato o non valido. Prova una qualità inferiore e riavvia la condivisione."
        }
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => {
            "In attesa del telefono. La condivisione è terminata."
        }
        Err(_) => "Trasmissione interrotta. Controlla rete e condivisione sul telefono.",
    };
    if authenticated {
        shared.events.stream_stopped();
    }
    shared.events.status(message);
}

fn converse(shared: &Shared, socket: TcpStream, peer: IpAddr, authenticated: &mut bool) -> io::Result<()> {
    let session = ServerConnection::new(shared.config.clone()).map_err(io::Error::other)?;
    let mut link = StreamOwned::new(session, Deadline::new(socket, AUTH_LIMIT));
    let request: AuthRequest = read_json(&mut link)?;
    let refuse = |link: &mut _, message: &str| {
        write_json(link, &AuthResponse { ok: false, pc_name: None, token: None, proof: None, error: Some(message.into()) })
    };
    if shared.streaming.swap(true, Ordering::SeqCst) {
        refuse(&mut link, "Ricevitore occupato da un'altra connessione.")?;
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    let _slot = Slot(&shared.streaming);
    let Some((token, proof)) = shared.authenticate(&request)? else {
        shared.register_failure(peer);
        refuse(&mut link, "Associazione non valida o scaduta. Richiedi un nuovo codice al PC.")?;
        return Err(io::ErrorKind::PermissionDenied.into());
    };
    *authenticated = true;
    write_json(&mut link, &AuthResponse { ok: true, pc_name: Some(shared.pc_name.clone()), token: Some(token), proof, error: None })?;
    shared.events.status("Telefono autenticato. In attesa della condivisione esplicita.");

    let mut video: Option<Box<dyn VideoSink>> = None;
    loop {
        link.sock.extend(IDLE_LIMIT);
        let message = read_message(&mut link, MAX_MESSAGE)?;
        match (message[0], message.len()) {
            (CONFIGURE, 13) => {
                let int = |at: usize| i32::from_be_bytes(message[at..at + 4].try_into().unwrap());
                let (width, height, fps) = (int(1), int(5), int(9));
                if !valid_configuration(width, height, fps) {
                    return Err(invalid("Dimensioni o frame rate video fuori limite."));
                }
                if video.is_none() {
                    video = Some(shared.events.open_video()?);
                }
                video.as_mut().unwrap().configure(width, height)?;
                shared.events.status(&format!("Ricezione {width} × {height} · massimo {fps} fps."));
            }
            (VIDEO, 17..) => {
                let time = i64::from_be_bytes(message[1..9].try_into().unwrap());
                let flags = i32::from_be_bytes(message[9..13].try_into().unwrap());
                if time < 0 || flags & !3 != 0 {
                    return Err(invalid("Metadati video non validi."));
                }
                video.as_mut().ok_or_else(|| invalid("Video senza configurazione valida."))?.packet(&message[13..])?;
            }
            (STOP, 1) => return Ok(()),
            (PING, 1) => write_message(&mut link, &[&[PING]])?,
            _ => return Err(invalid("Messaggio sconosciuto.")),
        }
    }
}

impl Shared {
    fn random<const N: usize>(&self) -> io::Result<[u8; N]> {
        let mut bytes = [0; N];
        self.random.fill(&mut bytes).map_err(|_| io::Error::other("Generatore casuale non disponibile."))?;
        Ok(bytes)
    }

    fn new_code(&self) -> io::Result<()> {
        let code = base32(&self.random::<{ CODE_LENGTH * 5 / 8 }>()?);
        let proofs = proofs(&code, &self.fingerprint);
        let (first, second) = code.split_at(CODE_LENGTH / 2);
        *self.pairing.lock().unwrap() =
            Pairing { code: format!("{first}-{second}"), proofs, until: Instant::now() + CODE_LIFE };
        Ok(())
    }

    /// The token to use from now on and, when pairing, our proof; or None when the phone is not entitled to connect.
    fn authenticate(&self, request: &AuthRequest) -> io::Result<Option<(String, Option<String>)>> {
        let Some(device) = &request.device else { return Ok(None) };
        if request.version != 1 || device.chars().count() > 100 || device.chars().any(char::is_control) {
            return Ok(None);
        }
        let hash = |token: &str| hex(digest(&SHA256, token.as_bytes()).as_ref());
        match (request.kind.as_deref(), &request.secret, &request.token) {
            // Tokens are compared by hash, so the time taken says nothing about them.
            (Some("resume"), _, Some(token)) => {
                let hash = hash(token);
                let known = self.identity.lock().unwrap().phones.iter().any(|phone| phone.hash == hash);
                Ok(known.then(|| (token.clone(), None)))
            }
            (Some("pair"), Some(secret), _) => {
                let ours = {
                    let mut pairing = self.pairing.lock().unwrap();
                    let matches = secret.len() == 64
                        && secret.bytes().zip(pairing.proofs.0.bytes()).fold(0, |all, (a, b)| all | (a ^ b)) == 0;
                    if Instant::now() >= pairing.until || !matches {
                        return Ok(None);
                    }
                    pairing.until = Instant::now();
                    pairing.proofs.1.clone()
                };
                let token = base32(&self.random::<32>()?);
                {
                    let mut identity = self.identity.lock().unwrap();
                    if identity.phones.len() >= 16 {
                        identity.phones.remove(0);
                    }
                    identity.phones.push(Phone { hash: hash(&token), device: device.clone() });
                    self.events.save(&identity)?;
                }
                self.events.pairing_changed();
                Ok(Some((token, Some(ours))))
            }
            _ => Ok(None),
        }
    }

    fn is_limited(&self, peer: IpAddr) -> bool {
        let mut failures = self.failures.lock().unwrap();
        let Some(times) = failures.get_mut(&peer) else { return false };
        times.retain(|time| time.elapsed() < Duration::from_secs(60));
        times.len() >= 5
    }

    fn register_failure(&self, peer: IpAddr) {
        let mut failures = self.failures.lock().unwrap();
        if failures.len() >= 256 && !failures.contains_key(&peer) {
            failures.clear();
        }
        failures.entry(peer).or_default().push(Instant::now());
    }

    fn disconnect_all(&self) {
        for socket in self.connections.lock().unwrap().values() {
            let _ = socket.shutdown(Shutdown::Both);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Quiet;
    impl Events for Quiet {
        fn status(&self, _: &str) {}
        fn pairing_changed(&self) {}
        fn stream_stopped(&self) {}
        fn open_video(&self) -> io::Result<Box<dyn VideoSink>> {
            Err(io::ErrorKind::Unsupported.into())
        }
        fn save(&self, _: &Identity) -> io::Result<()> {
            Ok(())
        }
    }

    /// A false PC on the network says yes to everyone: the phone must not believe it,
    /// and what it gets from the phone must be of no use with the real PC.
    #[test]
    fn a_false_pc_is_refused() {
        let start = || Receiver::start(0, "PC".into(), Identity::generate().unwrap(), Box::new(Quiet)).unwrap();
        let (real, fake) = (start(), start());
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let config = fake.shared.config.clone();
        let stolen = thread::spawn(move || {
            let socket = Deadline::new(listener.accept().unwrap().0, AUTH_LIMIT);
            let mut link = StreamOwned::new(ServerConnection::new(config).unwrap(), socket);
            let request: AuthRequest = read_json(&mut link).unwrap();
            let proof = request.secret.clone();
            write_json(&mut link, &AuthResponse { ok: true, pc_name: None, token: Some("x".into()), proof, error: None }).unwrap();
            request
        });
        let error = crate::sender::pair("127.0.0.1", port, &real.pairing().0, "x").err().unwrap();
        assert!(error.to_string().contains("Questo non è il PC"), "{error}");
        assert!(real.shared.authenticate(&stolen.join().unwrap()).unwrap().is_none());
    }
}
