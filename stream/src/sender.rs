//! Phone side: pinned TLS, pairing, resuming.
use crate::protocol::*;
use ring::digest::{digest, SHA256};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, ClientConnection, DigitallySignedStruct, SignatureScheme, StreamOwned};
use std::io;
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// ring builds for Android with nothing but the NDK.
#[allow(deprecated)]
pub(crate) fn provider() -> rustls::crypto::CryptoProvider {
    rustls::crypto::ring::default_provider()
}

pub const NOT_THIS_PC: &str =
    "Questo non è il PC associato. Controlla l'indirizzo o associa di nuovo con un codice nuovo.";

#[derive(Debug)]
struct PinVerifier {
    /// The first 10 bytes when pairing, all 32 afterwards.
    pin: Vec<u8>,
    seen: Mutex<Vec<u8>>,
}

impl ServerCertVerifier for PinVerifier {
    fn verify_server_cert(
        &self,
        certificate: &CertificateDer,
        _: &[CertificateDer],
        _: &ServerName,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let hash = digest(&SHA256, certificate).as_ref().to_vec();
        if self.pin.len() < 10 || !hash.starts_with(&self.pin) {
            return Err(rustls::Error::General(NOT_THIS_PC.into()));
        }
        *self.seen.lock().unwrap() = hash;
        Ok(ServerCertVerified::assertion())
    }
    fn verify_tls12_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        let algorithms = provider().signature_verification_algorithms;
        rustls::crypto::verify_tls12_signature(message, certificate, signature, &algorithms)
    }
    fn verify_tls13_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        let algorithms = provider().signature_verification_algorithms;
        rustls::crypto::verify_tls13_signature(message, certificate, signature, &algorithms)
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        provider()
            .signature_verification_algorithms
            .supported_schemes()
    }
}

pub type Link = StreamOwned<ClientConnection, Deadline>;

pub struct Paired {
    pub pc_name: String,
    /// SHA-256 of the PC certificate, in hex.
    pub pin: String,
    pub token: String,
}

const AUTH_LIMIT: Duration = Duration::from_secs(10);

/// First association, with the 32 character code shown by the PC.
pub fn pair(host: &str, port: u16, code: &str, device: &str) -> io::Result<Paired> {
    let code = normalize_code(code)
        .ok_or_else(|| invalid("Inserisci il codice completo di 32 caratteri mostrato dal PC."))?;
    let (link, seen, response) = connect(host, port, unbase32(&code[..16]), "pair", &code[16..], "", device)?;
    let _ = link.sock.socket.shutdown(std::net::Shutdown::Both);
    let token = response.token.ok_or_else(|| invalid("Risposta del PC non valida."))?;
    Ok(Paired { pc_name: response.pc_name.unwrap_or_default(), pin: hex(&seen), token })
}

/// A link ready for video, authenticated with a saved association.
pub fn resume(host: &str, port: u16, pin: &str, token: &str, device: &str) -> io::Result<Link> {
    let pin = unhex(pin).ok_or_else(|| invalid("Associazione salvata non valida. Associa di nuovo il PC."))?;
    Ok(connect(host, port, pin, "resume", "", token, device)?.0)
}

fn connect(
    host: &str,
    port: u16,
    pin: Vec<u8>,
    kind: &str,
    secret: &str,
    token: &str,
    device: &str,
) -> io::Result<(Link, Vec<u8>, AuthResponse)> {
    let mut last = io::Error::new(io::ErrorKind::NotFound, "Indirizzo del PC non trovato.");
    let mut socket = None;
    for address in (host, port).to_socket_addrs().map_err(|_| io::Error::new(io::ErrorKind::NotFound, "Indirizzo del PC non trovato."))? {
        match TcpStream::connect_timeout(&address, Duration::from_secs(5)) {
            Ok(connected) => {
                socket = Some(connected);
                break;
            }
            Err(error) => last = error,
        }
    }
    let socket = socket.ok_or(last)?;
    socket.set_nodelay(true)?;
    let verifier = Arc::new(PinVerifier { pin, seen: Mutex::default() });
    let config = ClientConfig::builder_with_provider(Arc::new(provider()))
        .with_safe_default_protocol_versions()
        .map_err(io::Error::other)?
        .dangerous()
        .with_custom_certificate_verifier(verifier.clone())
        .with_no_client_auth();
    // The name is not used: the certificate is checked by its hash.
    let name = ServerName::try_from("major").map_err(io::Error::other)?;
    let session = ClientConnection::new(Arc::new(config), name).map_err(io::Error::other)?;
    let mut link = StreamOwned::new(session, Deadline::new(socket, AUTH_LIMIT));
    write_json(
        &mut link,
        &AuthRequest {
            version: 1,
            kind: Some(kind.into()),
            secret: Some(secret.into()),
            token: Some(token.into()),
            device: Some(device.chars().filter(|c| !c.is_control()).take(100).collect()),
        },
    )?;
    let response: AuthResponse = read_json(&mut link)?;
    if !response.ok {
        let message = response.error.unwrap_or_else(|| "Il PC ha rifiutato il collegamento.".into());
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, message));
    }
    let seen = verifier.seen.lock().unwrap().clone();
    Ok((link, seen, response))
}

fn unbase32(text: &str) -> Vec<u8> {
    let (mut buffer, mut bits, mut out) = (0u32, 0, Vec::new());
    for byte in text.bytes() {
        let value = if byte >= b'A' { byte - b'A' } else { byte - b'2' + 26 };
        buffer = buffer << 5 | value as u32;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
        }
    }
    out
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02X}")).collect()
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    if text.len() != 64 || !text.is_ascii() {
        return None;
    }
    (0..32).map(|i| u8::from_str_radix(&text[i * 2..i * 2 + 2], 16).ok()).collect()
}
