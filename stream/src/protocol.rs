use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

pub const DEFAULT_PORT: u16 = 49977;
pub const MAX_MESSAGE: usize = 8 * 1024 * 1024;
pub const MAX_PIXELS: i64 = 8_500_000;
const MAX_JSON: usize = 16 * 1024;

pub const CONFIGURE: u8 = 1;
pub const VIDEO: u8 = 2;
pub const STOP: u8 = 3;
pub const PING: u8 = 4;

pub const FLAG_KEYFRAME: i32 = 1;
pub const FLAG_CODEC_CONFIG: i32 = 2;

pub(crate) const CODE_LENGTH: usize = 8;
const ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

#[derive(Serialize, Deserialize)]
pub struct AuthRequest {
    pub version: i32,
    pub kind: Option<String>,
    pub secret: Option<String>,
    pub token: Option<String>,
    pub device: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthResponse {
    pub ok: bool,
    pub pc_name: Option<String>,
    pub token: Option<String>,
    /// Pairing only: shows that the PC knows the code too.
    pub proof: Option<String>,
    pub error: Option<String>,
}

pub fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

/// RFC 4648 without padding.
pub fn base32(bytes: &[u8]) -> String {
    let (mut buffer, mut bits, mut out) = (0u32, 0, String::new());
    for &byte in bytes {
        buffer = buffer << 8 | byte as u32;
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            out.push(ALPHABET[(buffer >> bits & 31) as usize] as char);
        }
    }
    if bits > 0 {
        out.push(ALPHABET[(buffer << (5 - bits) & 31) as usize] as char);
    }
    out
}

/// Accepts lower case, spaces, dashes and the digits mistaken for letters; returns the 8 plain characters.
pub fn normalize_code(code: &str) -> Option<String> {
    let text: String = code
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .map(|c| match c {
            '0' => 'O',
            '1' => 'I',
            '8' => 'B',
            _ => c.to_ascii_uppercase(),
        })
        .collect();
    (text.len() == CODE_LENGTH && text.bytes().all(|b| ALPHABET.contains(&b))).then_some(text)
}

/// What the phone and the PC show each other instead of the code, for this certificate only.
/// The code is short, so a false PC could try them all on the phone's proof: the many rounds
/// make that take far longer than the two minutes the code lives.
pub(crate) fn proofs(code: &str, fingerprint: &[u8]) -> (String, String) {
    let mut out = [0; 64];
    let rounds = std::num::NonZeroU32::new(200_000).unwrap();
    ring::pbkdf2::derive(ring::pbkdf2::PBKDF2_HMAC_SHA256, rounds, fingerprint, code.as_bytes(), &mut out);
    (hex(&out[..32]), hex(&out[32..]))
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02X}")).collect()
}

pub fn valid_configuration(width: i32, height: i32, fps: i32) -> bool {
    (128..=4096).contains(&width)
        && (128..=4096).contains(&height)
        && width as i64 * height as i64 <= MAX_PIXELS
        && (1..=120).contains(&fps)
}

pub fn read_message(stream: &mut impl Read, limit: usize) -> io::Result<Vec<u8>> {
    let mut prefix = [0; 4];
    stream.read_exact(&mut prefix)?;
    let length = u32::from_be_bytes(prefix) as usize;
    if length == 0 || length > limit {
        return Err(invalid("Lunghezza messaggio non valida."));
    }
    let mut message = vec![0; length];
    stream.read_exact(&mut message)?;
    Ok(message)
}

pub fn write_message(stream: &mut impl Write, parts: &[&[u8]]) -> io::Result<()> {
    let length: usize = parts.iter().map(|p| p.len()).sum();
    if length == 0 || length > MAX_MESSAGE {
        return Err(invalid("Messaggio fuori limite."));
    }
    stream.write_all(&(length as u32).to_be_bytes())?;
    for part in parts {
        stream.write_all(part)?;
    }
    stream.flush()
}

pub fn read_json<T: DeserializeOwned>(stream: &mut impl Read) -> io::Result<T> {
    Ok(serde_json::from_slice(&read_message(stream, MAX_JSON)?)?)
}

pub fn write_json(stream: &mut impl Write, value: &impl Serialize) -> io::Result<()> {
    write_message(stream, &[&serde_json::to_vec(value)?])
}

/// A socket whose reads and writes all have to finish before one deadline,
/// so a peer sending a byte at a time cannot hold a connection open.
pub struct Deadline {
    pub socket: TcpStream,
    until: Instant,
}

impl Deadline {
    pub fn new(socket: TcpStream, limit: Duration) -> Self {
        Deadline { socket, until: Instant::now() + limit }
    }
    pub fn extend(&mut self, limit: Duration) {
        self.until = Instant::now() + limit;
    }
    fn left(&self) -> io::Result<Option<Duration>> {
        let left = self.until.saturating_duration_since(Instant::now());
        if left < Duration::from_millis(1) {
            return Err(io::ErrorKind::TimedOut.into());
        }
        Ok(Some(left))
    }
}

impl Read for Deadline {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.socket.set_read_timeout(self.left()?)?;
        self.socket.read(buffer)
    }
}

impl Write for Deadline {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        self.socket.set_write_timeout(self.left()?)?;
        self.socket.write(buffer)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.socket.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base32_matches_rfc4648() {
        assert_eq!(base32(b"foobar"), "MZXW6YTBOI");
        assert_eq!(base32(&[0xff; 10]), "7777777777777777");
    }

    #[test]
    fn codes_are_normalized_or_refused() {
        assert_eq!(normalize_code(" abcd-EF 27").unwrap(), "ABCDEF27");
        assert_eq!(normalize_code("0188-ABCD").unwrap(), "OIBBABCD");
        assert!(normalize_code("ABCD-EFG").is_none());
        assert!(normalize_code("ABCD-EFG9").is_none());
    }

    #[test]
    fn message_limits() {
        assert!(read_message(&mut &[0, 0, 0, 0][..], 10).is_err());
        assert!(read_message(&mut &[0, 0, 0, 11, 1][..], 10).is_err());
        let mut out = Vec::new();
        write_message(&mut out, &[&[PING], b"ab"]).unwrap();
        assert_eq!(read_message(&mut &out[..], 10).unwrap(), [PING, b'a', b'b']);
        assert!(valid_configuration(1080, 2400, 60) && !valid_configuration(4096, 4096, 30));
    }
}
