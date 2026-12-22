//! Receives a phone running the Major app: the shared receiver plus storage, decoder and window.
use crate::settings::{data_folder, write_safely};
use crate::video::{self, Decoder, Slot};
use crate::{adb, win};
use major_stream::receiver::{Events, Identity, Receiver, VideoSink};
use std::io;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

struct Link {
    slot: Slot,
    queued: Arc<AtomicBool>,
    frames: Arc<AtomicU64>,
}

impl Events for Link {
    fn status(&self, message: &str) {
        let message = message.to_string();
        crate::ui(move |app| app.phone_status(&message));
    }
    fn pairing_changed(&self) {
        crate::ui(|app| app.update_code());
    }
    fn stream_stopped(&self) {
        *self.slot.lock().unwrap() = None;
        crate::ui(|app| app.phone_video_ended("Nessun video in trasmissione"));
    }
    fn open_video(&self) -> io::Result<Box<dyn VideoSink>> {
        let (queued, frames) = (self.queued.clone(), self.frames.clone());
        let shown = move |width, height| {
            frames.fetch_add(1, Ordering::Relaxed);
            // One repaint request at a time, however fast the frames come.
            if !queued.swap(true, Ordering::AcqRel) {
                let queued = queued.clone();
                crate::ui(move |app| {
                    queued.store(false, Ordering::Release);
                    app.phone_frame(width, height);
                });
            }
        };
        Ok(Box::new(Decoder::new(&adb::tools().join("scrcpy"), self.slot.clone(), shown)?))
    }
    fn save(&self, identity: &Identity) -> io::Result<()> {
        write_safely(&data_folder().join("receiver").join("identity.dpapi"), &win::protect(&serde_json::to_vec(identity)?)?)
    }
}

pub fn start(slot: Slot, frames: Arc<AtomicU64>) -> io::Result<Receiver> {
    video::check(&adb::tools().join("scrcpy"))?;
    let link = Link { slot, queued: Arc::default(), frames };
    let identity = match std::fs::read(data_folder().join("receiver").join("identity.dpapi")) {
        Ok(bytes) => serde_json::from_slice(&win::unprotect(&bytes)?)?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let identity = Identity::generate()?;
            link.save(&identity)?;
            identity
        }
        Err(error) => return Err(error),
    };
    Receiver::start(major_stream::DEFAULT_PORT, pc_name(), identity, Box::new(link)).map_err(|error| match error.kind() {
        io::ErrorKind::AddrInUse => io::Error::other("la porta 49977 è già in uso. Chiudi l'altra copia di Major."),
        _ => error,
    })
}

pub fn pc_name() -> String {
    std::env::var("COMPUTERNAME").unwrap_or_else(|_| "PC".into())
}

/// The addresses a phone could use, the one towards the router first.
pub fn addresses() -> Vec<String> {
    // Connecting a UDP socket sends nothing: it only asks Windows which way it would go.
    let main = std::net::UdpSocket::bind("0.0.0.0:0").and_then(|socket| {
        socket.connect("192.0.2.1:9")?;
        socket.local_addr()
    });
    let main = main.map(|address| address.ip()).ok();
    let mut found: Vec<_> = if_addrs::get_if_addrs()
        .unwrap_or_default()
        .iter()
        .filter(|interface| !interface.is_loopback() && !interface.is_link_local())
        .map(|interface| interface.ip())
        .filter(|address| address.is_ipv4())
        .collect();
    found.sort_by_key(|address| Some(*address) != main);
    found.dedup();
    if found.is_empty() {
        return vec!["Nessun indirizzo LAN".into()];
    }
    found.iter().map(|address| address.to_string()).collect()
}
