//! MajorStream 1: the link between the phone (sender) and the PC (receiver).
//! TCP + TLS with a pinned self-signed certificate; every integer is big-endian.
mod protocol;
#[cfg(feature = "receiver")]
pub mod receiver;
pub mod sender;

pub use protocol::*;
