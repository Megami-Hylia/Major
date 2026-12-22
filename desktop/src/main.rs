#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod adb;
mod airplay;
mod mirror;
mod phone;
mod settings;
mod video;
mod win;

slint::include_modules!();

use adb::Device as Phone_;
use airplay::{AirPlay, Event, State};
use major_stream::receiver::Receiver;
use mirror::Mirrors;
use settings::{data_folder, write_safely, Settings as Preferences};
use slint::{CloseRequestResponse, ComponentHandle, Global, ModelRc, SharedString, Timer, TimerMode, VecModel};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};
use video::{Painter, Slot};
use win::VideoHost;

const SIZES: [i32; 5] = [0, 960, 1280, 1920, 2560];
const BITRATES: [i32; 5] = [2, 4, 8, 16, 32];
const RATES: [i32; 4] = [30, 60, 90, 120];
const THEMES: [&str; 3] = ["System", "Light", "Dark"];
const PAGES: [&str; 3] = ["Usb", "AirPlay", "Android"];

thread_local! {
    static APP: RefCell<Option<Rc<App>>> = const { RefCell::new(None) };
}

/// Runs on the window's thread, from any thread.
pub fn ui(action: impl FnOnce(&Rc<App>) + Send + 'static) {
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(app) = APP.with(|app| app.borrow().clone()) {
            action(&app);
        }
    });
}

/// Work off the window's thread, then its result back on it.
fn background<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static, then: impl FnOnce(&Rc<App>, T) + Send + 'static) {
    thread::spawn(move || {
        let result = work();
        ui(move |app| then(app, result));
    });
}

pub struct App {
    window: MainWindow,
    settings: RefCell<Preferences>,
    devices: RefCell<Vec<Phone_>>,
    selected: RefCell<Option<String>>,
    /// Phones with a session, still listed while they are unplugged.
    mirrored: RefCell<HashMap<String, Phone_>>,
    mirrors: Arc<Mirrors>,
    busy: Cell<bool>,
    log: RefCell<VecDeque<String>>,
    receiver: RefCell<Option<Receiver>>,
    receiver_starting: Cell<bool>,
    slot: Slot,
    frames: Arc<AtomicU64>,
    last_info: Cell<Option<Instant>>,
    code_timer: Timer,
    airplay: RefCell<Option<AirPlay>>,
    airplay_shown: Cell<bool>,
    airplay_log: RefCell<VecDeque<String>>,
    airplay_log_queued: Cell<bool>,
    video_host: RefCell<Option<VideoHost>>,
    wifi: RefCell<Option<WifiDialog>>,
    help: RefCell<Option<HelpDialog>>,
    closing: Cell<bool>,
}

struct MirrorEvents;
impl mirror::Events for MirrorEvents {
    fn log(&self, serial: &str, message: &str) {
        let line = format!("{serial} · {message}");
        ui(move |app| app.add_log(&line));
    }
    fn exited(&self, serial: &str, code: i32) {
        let serial = serial.to_string();
        ui(move |app| {
            app.mirrored.borrow_mut().remove(&serial);
            if code == 0 {
                app.status("Sessione terminata.");
            } else {
                app.error(&format!("La sessione si è interrotta (codice {code}). Consulta il registro e riprova."));
            }
            app.show_devices();
        });
    }
}

fn main() {
    std::panic::set_hook(Box::new(|info| {
        let place = info.location().map(|l| l.to_string()).unwrap_or_default();
        record_crash(&format!("{} {place} {}", win::clock(), info));
    }));
    let loaded = Preferences::load();
    let (settings, problem) = match loaded {
        Ok(settings) => (settings, None),
        Err(error) => (Preferences::default(), Some(error)),
    };
    let window = match MainWindow::new() {
        Ok(window) => window,
        Err(error) => {
            record_crash(&format!("Finestra non creata: {error}"));
            return;
        }
    };
    let app = Rc::new(App {
        window,
        settings: RefCell::new(settings),
        devices: RefCell::default(),
        selected: RefCell::default(),
        mirrored: RefCell::default(),
        mirrors: Mirrors::new(Box::new(MirrorEvents)),
        busy: Cell::new(false),
        log: RefCell::default(),
        receiver: RefCell::default(),
        receiver_starting: Cell::new(false),
        slot: Slot::default(),
        frames: Arc::default(),
        last_info: Cell::new(None),
        code_timer: Timer::default(),
        airplay: RefCell::default(),
        airplay_shown: Cell::new(false),
        airplay_log: RefCell::default(),
        airplay_log_queued: Cell::new(false),
        video_host: RefCell::default(),
        wifi: RefCell::default(),
        help: RefCell::default(),
        closing: Cell::new(false),
    });
    APP.with(|slot| *slot.borrow_mut() = Some(app.clone()));
    app.load_controls();
    app.connect_callbacks();
    app.prepare_video();
    if let Some(error) = problem {
        app.add_log(&format!("Impostazioni non leggibili, uso i valori predefiniti: {error}"));
    }
    app.window.window().set_position(win::centered(1424.0, 781.0));
    app.window.window().set_maximized(app.settings.borrow().start_maximized);
    if let Err(error) = app.window.show() {
        record_crash(&format!("Finestra non mostrata: {error}"));
        return;
    }
    app.when_ready();
    adb::watch(|result| ui(move |app| app.devices_changed(result, false)));
    let _ = slint::run_event_loop_until_quit();
    // Drops what is left here, before the thread's own storage goes away.
    APP.with(|slot| slot.borrow_mut().take());
}

fn record_crash(text: &str) {
    use std::io::Write;
    let path = data_folder().join("crash.log");
    let _ = std::fs::create_dir_all(data_folder());
    if std::fs::metadata(&path).is_ok_and(|file| file.len() > 1_000_000) {
        let _ = std::fs::remove_file(&path);
    }
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(file, "{text}\n");
    }
}

fn index_of<T: PartialEq>(list: &[T], value: T, fallback: usize) -> i32 {
    list.iter().position(|item| *item == value).unwrap_or(fallback) as i32
}

fn strings(list: Vec<String>) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(list.into_iter().map(SharedString::from).collect::<Vec<_>>()))
}

fn push_line(log: &RefCell<VecDeque<String>>, limit: usize, text: &str) -> String {
    let mut log = log.borrow_mut();
    log.push_back(format!("{} {}", win::clock(), text.chars().take(1800).collect::<String>()));
    while log.len() > limit {
        log.pop_front();
    }
    log.iter().map(String::as_str).collect::<Vec<_>>().join("\n")
}

fn open_folder(path: &Path) -> Result<(), String> {
    std::fs::create_dir_all(path).map_err(|e| e.to_string())?;
    std::process::Command::new("explorer.exe").arg(path).spawn().map(|_| ()).map_err(|e| e.to_string())
}

impl App {
    fn global<'a, G: Global<'a, MainWindow>>(&'a self) -> G {
        self.window.global::<G>()
    }

    // ----- start -----

    fn connect_callbacks(self: &Rc<Self>) {
        // Every callback gets the app; a weak link, so closing really frees it.
        macro_rules! on {
            ($target:expr, $method:ident, |$app:ident $(, $argument:ident)*| $body:expr) => {{
                let weak = Rc::downgrade(self);
                $target.$method(move |$($argument),*| {
                    if let Some($app) = weak.upgrade() {
                        $body;
                    }
                });
            }};
        }
        let window = &self.window;
        on!(window, on_select_device, |app, index| app.select(index));
        on!(window, on_refresh, |app| app.refresh());
        on!(window, on_show_usb, |app| app.show(Page::Usb));
        on!(window, on_show_apple, |app| app.show_apple());
        on!(window, on_show_phone, |app| app.show_phone());
        on!(window, on_show_settings, |app| app.show(Page::Settings));
        on!(window, on_show_wifi, |app| app.show_wifi());
        on!(window, on_toggle_sidebar, |app| {
            let settings = app.global::<Settings>();
            settings.set_compact(!settings.get_compact());
            app.preferences_changed();
        });

        let usb = self.global::<Usb>();
        on!(usb, on_start, |app| app.start_mirror());
        on!(usb, on_stop, |app| app.stop_mirror());
        on!(usb, on_screenshot, |app| app.screenshot());
        on!(usb, on_help, |app| app.show_help());
        on!(usb, on_save, |app| match app.save() {
            Ok(()) => app.status("Impostazioni salvate. Si applicano alla prossima sessione."),
            Err(error) => app.error(&error),
        });

        let settings = self.global::<Settings>();
        on!(settings, on_changed_by_user, |app| app.preferences_changed());
        on!(settings, on_choose_folder, |app| app.choose_folder());
        on!(settings, on_open_folder, |app| {
            let folder = PathBuf::from(&app.settings.borrow().output_directory);
            if let Err(error) = open_folder(&folder) {
                app.error(&error);
            }
        });
        on!(settings, on_open_diagnostics, |app| {
            if let Err(error) = open_folder(&data_folder()) {
                app.global::<Settings>().set_status(error.into());
            }
        });

        let phone = self.global::<Phone>();
        on!(phone, on_new_code, |app| {
            let result = app.receiver.borrow().as_ref().map(|receiver| receiver.new_code());
            match result {
                Some(Err(error)) => app.phone_status(&error.to_string()),
                _ => app.update_code(),
            }
        });
        on!(phone, on_revoke, |app| {
            let result = app.receiver.borrow().as_ref().map(|receiver| receiver.revoke_all());
            app.update_code();
            match result {
                Some(Err(error)) => app.phone_status(&error.to_string()),
                _ => app.phone_status("Associazioni revocate. Usa un nuovo codice per collegare un telefono."),
            }
        });
        on!(phone, on_stop, |app| app.stop_phone());

        let apple = self.global::<Apple>();
        on!(apple, on_start, |app| app.start_airplay());
        on!(apple, on_stop, |app| {
            if let Some(airplay) = &*app.airplay.borrow() {
                airplay.ask_stop();
            }
            app.update_airplay_buttons(false);
        });
        on!(apple, on_toggle_fullscreen, |app| app.toggle_fullscreen());
        on!(apple, on_video_moved, |app| app.place_video());

        let weak = Rc::downgrade(self);
        window.window().on_close_requested(move || {
            if let Some(app) = weak.upgrade() {
                app.close();
            }
            CloseRequestResponse::KeepWindowShown
        });
    }

    /// The rest of the start, as soon as the native window exists.
    fn when_ready(self: &Rc<Self>) {
        let Some(handle) = win::handle(self.window.window()) else {
            let app = self.clone();
            Timer::single_shot(Duration::from_millis(1), move || app.when_ready());
            return;
        };
        win::watch_system(handle);
        self.apply_theme();
        let has = |name: &str| std::env::args().any(|argument| argument == name);
        let start_page = self.settings.borrow().start_page.clone();
        if has("--airplay") {
            self.show_apple();
        } else if has("--receive") {
            self.show_phone();
        } else if has("--settings") {
            self.show(Page::Settings);
        } else if start_page == "AirPlay" {
            self.show_apple();
        } else if start_page == "Android" {
            self.show_phone();
        }
    }

    fn prepare_video(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        let mut painter: Option<Painter> = None;
        let result = self.window.window().set_rendering_notifier(move |state, api| {
            let Some(app) = weak.upgrade() else { return };
            match state {
                slint::RenderingState::BeforeRendering => {
                    let Some(frame) = app.slot.lock().unwrap().take() else { return };
                    if painter.is_none() {
                        let slint::GraphicsAPI::NativeOpenGL { get_proc_address } = api else { return };
                        let gl = unsafe { glow::Context::from_loader_function_cstr(|name| get_proc_address(name)) };
                        match Painter::new(gl) {
                            Ok(ready) => painter = Some(ready),
                            Err(error) => return app.phone_status(&format!("La scheda grafica non può mostrare il video: {error}")),
                        }
                    }
                    match painter.as_mut().unwrap().paint(&frame) {
                        Ok(image) => app.global::<Phone>().set_video(image),
                        Err(error) => app.phone_status(&format!("Video non visualizzabile: {error}")),
                    }
                }
                slint::RenderingState::RenderingTeardown => painter = None,
                _ => {}
            }
        });
        if result.is_err() {
            self.add_log("Video dal telefono non disponibile: manca l'accelerazione OpenGL.");
        }
    }

    // ----- pages -----

    fn show(&self, page: Page) {
        self.window.set_page(page);
        if let Some(host) = &*self.video_host.borrow() {
            host.show(page == Page::Apple);
        }
    }

    fn dark(&self) -> bool {
        match self.settings.borrow().theme.as_str() {
            "Dark" => true,
            "Light" => false,
            _ => win::system_is_dark(),
        }
    }

    fn apply_theme(&self) {
        let dark = self.dark();
        self.global::<Theme>().set_dark(dark);
        let mut windows = vec![win::handle(self.window.window())];
        if let Some(dialog) = &*self.wifi.borrow() {
            dialog.set_dark(dark);
            windows.push(win::handle(dialog.window()));
        }
        if let Some(dialog) = &*self.help.borrow() {
            dialog.set_dark(dark);
            windows.push(win::handle(dialog.window()));
        }
        for window in windows.into_iter().flatten() {
            win::dark_title_bar(window, dark);
        }
    }

    pub fn system_theme_changed(&self) {
        if self.settings.borrow().theme == "System" {
            self.apply_theme();
        }
    }

    // ----- settings -----

    fn load_controls(&self) {
        let settings = self.settings.borrow();
        let options = &settings.options;
        let usb = self.global::<Usb>();
        usb.set_size(index_of(&SIZES, options.max_size, 3));
        usb.set_bitrate(index_of(&BITRATES, options.bit_rate_mbps, 2));
        usb.set_fps(index_of(&RATES, options.max_fps, 1));
        usb.set_awake(options.stay_awake);
        usb.set_screen_off(options.turn_screen_off);
        usb.set_fullscreen(options.fullscreen);
        usb.set_reconnect(options.reconnect);
        usb.set_uhid(options.use_uhid_keyboard);
        let page = self.global::<Settings>();
        page.set_theme(index_of(&THEMES, settings.theme.as_str(), 0));
        page.set_start_page(index_of(&PAGES, settings.start_page.as_str(), 0));
        page.set_compact(settings.sidebar_collapsed);
        page.set_maximized(settings.start_maximized);
        page.set_output(settings.output_directory.as_str().into());
        let phone = self.global::<Phone>();
        phone.set_pc_name(phone::pc_name().into());
        drop(settings);
        self.global::<Theme>().set_dark(self.dark());
        #[derive(serde::Deserialize)]
        #[serde(rename_all = "PascalCase")]
        struct Saved {
            name: String,
        }
        let saved = std::fs::read(data_folder().join("airplay-ui.json")).ok().and_then(|bytes| serde_json::from_slice::<Saved>(&bytes).ok());
        let name = saved.map(|saved| saved.name).filter(|name| airplay::valid_name(name)).unwrap_or(format!("Major - {}", phone::pc_name()));
        self.global::<Apple>().set_name(name.into());
    }

    /// Takes the choices on screen and writes them.
    fn save(&self) -> Result<(), String> {
        let (usb, page) = (self.global::<Usb>(), self.global::<Settings>());
        let mut settings = self.settings.borrow_mut();
        settings.options = settings::Options {
            max_size: SIZES[usb.get_size() as usize],
            bit_rate_mbps: BITRATES[usb.get_bitrate() as usize],
            max_fps: RATES[usb.get_fps() as usize],
            stay_awake: usb.get_awake(),
            turn_screen_off: usb.get_screen_off(),
            fullscreen: usb.get_fullscreen(),
            reconnect: usb.get_reconnect(),
            use_uhid_keyboard: usb.get_uhid(),
        };
        settings.theme = THEMES[page.get_theme() as usize].into();
        settings.start_page = PAGES[page.get_start_page() as usize].into();
        settings.sidebar_collapsed = page.get_compact();
        settings.start_maximized = page.get_maximized();
        settings.save().map_err(|e| format!("Salvataggio non riuscito: {e}"))
    }

    fn preferences_changed(&self) {
        let result = self.save();
        let page = self.global::<Settings>();
        page.set_status_error(result.is_err());
        page.set_status(result.err().unwrap_or("Preferenze salvate.".into()).into());
        self.apply_theme();
    }

    fn choose_folder(&self) {
        let current = PathBuf::from(&self.settings.borrow().output_directory);
        let mut dialog = rfd::FileDialog::new().set_title("Cartella per screenshot e registrazioni").set_parent(&self.window.window().window_handle());
        if current.exists() {
            dialog = dialog.set_directory(current);
        }
        let Some(folder) = dialog.pick_folder() else { return };
        let folder = folder.display().to_string();
        self.global::<Settings>().set_output(folder.as_str().into());
        self.settings.borrow_mut().output_directory = folder;
        match self.save() {
            Ok(()) => self.status("Cartella acquisizioni aggiornata."),
            Err(error) => self.error(&error),
        }
    }

    // ----- USB / ADB -----

    fn status(&self, text: &str) {
        let usb = self.global::<Usb>();
        usb.set_status(text.into());
        usb.set_status_error(false);
    }

    fn error(&self, text: &str) {
        self.status(text);
        self.global::<Usb>().set_status_error(true);
        self.add_log(text);
    }

    fn add_log(&self, text: &str) {
        self.global::<Usb>().set_log(push_line(&self.log, 160, text).into());
    }

    fn refresh(&self) {
        self.window.set_refreshing(true);
        background(adb::devices, |app, result| {
            app.window.set_refreshing(false);
            app.devices_changed(result, true);
        });
    }

    fn devices_changed(&self, result: Result<Vec<Phone_>, String>, manual: bool) {
        match result {
            Ok(list) => {
                let first = self.window.get_device_count() == "Ricerca dispositivi…";
                if list.is_empty() && (manual || first) {
                    self.status("Nessun telefono rilevato. Collega un cavo dati o apri la procedura Wi-Fi.");
                } else if manual || first {
                    self.status("Elenco dispositivi aggiornato.");
                }
                *self.devices.borrow_mut() = list;
                self.show_devices();
            }
            Err(error) => {
                self.window.set_device_count("Rilevamento non disponibile".into());
                self.error(&error);
            }
        }
    }

    fn select(&self, index: i32) {
        *self.selected.borrow_mut() = self.devices.borrow().get(index as usize).map(|device| device.serial.clone());
        self.show_devices();
    }

    fn selected_device(&self) -> Option<Phone_> {
        let selected = self.selected.borrow();
        self.devices.borrow().iter().find(|device| Some(&device.serial) == selected.as_ref()).cloned()
    }

    fn show_devices(&self) {
        let running = |device: &Phone_| self.mirrors.running(&device.serial);
        {
            let mut devices = self.devices.borrow_mut();
            for device in self.mirrored.borrow().values().filter(|device| running(device)) {
                if devices.iter().all(|other| other.serial != device.serial) {
                    devices.push(Phone_ { state: "offline".into(), ..device.clone() });
                }
            }
            let mut selected = self.selected.borrow_mut();
            if !devices.iter().any(|device| Some(&device.serial) == selected.as_ref()) {
                *selected = devices.iter().find(|device| device.authorized()).or(devices.first()).map(|device| device.serial.clone());
            }
            let rows: Vec<Device> = devices
                .iter()
                .map(|device| {
                    let status = match (running(device), device.state.as_str()) {
                        (true, "device") => format!("Sessione avviata · {}", device.connection),
                        (true, _) => format!("Riconnessione · {}", device.connection),
                        (_, "device") => format!("Pronto · {}", device.connection),
                        (_, "unauthorized") => "Autorizzazione richiesta".into(),
                        (_, "offline") => "Non in linea".into(),
                        (_, other) => other.into(),
                    };
                    Device { model: device.model.as_str().into(), status: status.into(), serial: device.serial.as_str().into() }
                })
                .collect();
            let index = devices.iter().position(|device| Some(&device.serial) == selected.as_ref());
            self.window.set_device_count(format!("{} dispositivi · {} sessioni", rows.len(), self.mirrors.count()).into());
            self.window.set_devices(ModelRc::new(VecModel::from(rows)));
            self.window.set_selected_device(index.map_or(-1, |index| index as i32));
        }

        let usb = self.global::<Usb>();
        let device = self.selected_device();
        let active = device.as_ref().is_some_and(running);
        let ready = device.as_ref().is_some_and(Phone_::authorized);
        let free = !self.busy.get() && !self.closing.get();
        usb.set_can_start(free && ready && !active);
        usb.set_can_stop(active && !self.closing.get());
        usb.set_can_screenshot(free && ready);
        usb.set_can_record(free && !active);
        let (title, text) = match &device {
            None => ("In attesa del telefono", "Abilita Debug USB nelle opzioni sviluppatore di Android, collega un cavo dati e autorizza questo computer sul telefono.".to_string()),
            Some(device) if device.state == "unauthorized" => ("Autorizza questo computer", "Sblocca il telefono e accetta la richiesta di debug USB con l'impronta RSA. Il rilevamento si aggiorna automaticamente.".into()),
            Some(_) if active && ready => ("Sessione avviata", "Usa la finestra del telefono per vedere e controllare Android. Il registro riporta avvio, errori e riconnessioni.".into()),
            Some(_) if active => ("In attesa di riconnessione", "Ricollega lo stesso telefono. Il motore prova a riconnettersi fino a 10 volte; premi Termina sessione per interrompere.".into()),
            Some(device) if !ready => ("Dispositivo non pronto", format!("ADB segnala: {}. Sblocca il telefono, controlla il cavo dati e riprova. Su Windows può essere necessario il driver USB del produttore.", device.state)),
            Some(_) => ("Pronto per il mirroring", "Il telefono è autorizzato. Scegli la qualità e avvia la sessione; puoi aprire più dispositivi in finestre separate.".into()),
        };
        usb.set_state_title(title.into());
        usb.set_state_text(text.into());
        match device {
            Some(device) => {
                usb.set_title(device.model.into());
                usb.set_subtitle(format!("{} · {}", device.connection, device.serial).into());
            }
            None => {
                usb.set_title("Connessione Android".into());
                usb.set_subtitle("Collega un telefono per iniziare.".into());
            }
        }
    }

    fn capture_path(&self, extension: &str) -> Result<PathBuf, String> {
        let folder = PathBuf::from(&self.settings.borrow().output_directory);
        std::fs::create_dir_all(&folder).map_err(|e| format!("Cartella acquisizioni non disponibile: {e}"))?;
        let t = win::now();
        let name = format!("Major-{:04}{:02}{:02}-{:02}{:02}{:02}-{:03}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds);
        // Two phones started in the same millisecond still get two files.
        Ok((0..).map(|n| folder.join(if n == 0 { format!("{name}.{extension}") } else { format!("{name}-{n}.{extension}") })).find(|path| !path.exists()).unwrap())
    }

    fn start_mirror(&self) {
        let Some(device) = self.selected_device() else { return };
        let begin = || -> Result<Option<PathBuf>, String> {
            self.save()?;
            let record = if self.global::<Usb>().get_record() { Some(self.capture_path("mp4")?) } else { None };
            self.mirrors.start(device.clone(), self.settings.borrow().options.clone(), record.clone())?;
            Ok(record)
        };
        match begin() {
            Ok(record) => {
                self.mirrored.borrow_mut().insert(device.serial.clone(), device);
                match record {
                    Some(path) => self.status(&format!("Registrazione richiesta: {}", path.display())),
                    None => self.status("Avvio richiesto. Attendi la finestra del telefono."),
                }
            }
            Err(error) => self.error(&error),
        }
        self.show_devices();
    }

    fn stop_mirror(&self) {
        let Some(device) = self.selected_device() else { return };
        let mirrors = self.mirrors.clone();
        self.status("Chiusura della sessione…");
        background(move || mirrors.stop(&device.serial, Duration::from_secs(6)), |app, ()| {
            app.status("Sessione terminata. Controlla le eventuali acquisizioni nella cartella scelta.");
            app.show_devices();
        });
    }

    fn screenshot(&self) {
        let Some(device) = self.selected_device() else { return };
        let path = match self.capture_path("png") {
            Ok(path) => path,
            Err(error) => return self.error(&error),
        };
        self.busy.set(true);
        self.show_devices();
        background(move || adb::screenshot(&device.serial, &path).map(|()| path), |app, result| {
            app.busy.set(false);
            match result {
                Ok(path) => app.status(&format!("Screenshot salvato: {}", path.display())),
                Err(error) => app.error(&error),
            }
            app.show_devices();
        });
    }

    // ----- dialogs -----

    fn show_dialog<D: ComponentHandle + 'static>(self: &Rc<Self>, dialog: &D, slot: fn(&App) -> &RefCell<Option<D>>) {
        let weak = Rc::downgrade(self);
        dialog.window().on_close_requested(move || {
            if let Some(app) = weak.upgrade() {
                app.close_dialog(slot);
            }
            CloseRequestResponse::HideWindow
        });
        *slot(self).borrow_mut() = Some(dialog.clone_strong());
        let _ = dialog.show();
        self.finish_dialog(slot);
    }

    fn finish_dialog<D: ComponentHandle + 'static>(self: &Rc<Self>, slot: fn(&App) -> &RefCell<Option<D>>) {
        let child = match &*slot(self).borrow() {
            Some(dialog) => win::handle(dialog.window()),
            None => return,
        };
        match (win::handle(self.window.window()), child) {
            (Some(owner), Some(child)) => {
                win::dark_title_bar(child, self.dark());
                win::make_modal(owner, child);
            }
            _ => {
                let app = self.clone();
                Timer::single_shot(Duration::from_millis(1), move || app.finish_dialog(slot));
            }
        }
    }

    fn close_dialog<D: ComponentHandle + 'static>(self: &Rc<Self>, slot: fn(&App) -> &RefCell<Option<D>>) {
        // Before hiding it, or Windows would bring another program to the front.
        if let Some(owner) = win::handle(self.window.window()) {
            win::release(owner);
        }
        let app = self.clone();
        // Not while one of its own callbacks is still running.
        Timer::single_shot(Duration::ZERO, move || {
            if let Some(dialog) = slot(&app).borrow_mut().take() {
                let _ = dialog.hide();
            }
        });
    }

    fn show_wifi(self: &Rc<Self>) {
        if self.wifi.borrow().is_some() {
            return;
        }
        let Ok(dialog) = WifiDialog::new() else { return };
        dialog.set_dark(self.dark());
        fn run(app: &Rc<App>, work: impl FnOnce() -> Result<&'static str, String> + Send + 'static) {
            if let Some(dialog) = &*app.wifi.borrow() {
                dialog.set_busy(true);
                dialog.set_result("Operazione in corso…".into());
            }
            background(work, |app, result| {
                if let Some(dialog) = &*app.wifi.borrow() {
                    dialog.set_busy(false);
                    dialog.set_result(match result {
                        Ok(text) => text.into(),
                        Err(error) => error.lines().next().unwrap_or_default().into(),
                    });
                }
            });
        }
        let (app, weak) = (Rc::downgrade(self), dialog.as_weak());
        dialog.on_pair(move || {
            let (Some(app), Some(dialog)) = (app.upgrade(), weak.upgrade()) else { return };
            let (address, code) = (dialog.get_pair_address(), dialog.get_pair_code());
            dialog.set_pair_code("".into());
            if !dialog.get_busy() {
                run(&app, move || adb::pair(&address, &code).map(|()| "Associazione riuscita. Ora usa l'indirizzo della schermata principale di Debug wireless per connetterti."));
            }
        });
        let (app, weak) = (Rc::downgrade(self), dialog.as_weak());
        dialog.on_connect(move || {
            let (Some(app), Some(dialog)) = (app.upgrade(), weak.upgrade()) else { return };
            let address = dialog.get_connect_address();
            if !dialog.get_busy() {
                run(&app, move || adb::connect(&address).map(|()| "Connessione riuscita. Chiudi questa finestra e seleziona il telefono nell'elenco dispositivi."));
            }
        });
        let app = Rc::downgrade(self);
        dialog.on_dismiss(move || {
            if let Some(app) = app.upgrade() {
                app.close_dialog(|app| &app.wifi);
            }
        });
        self.show_dialog(&dialog, |app| &app.wifi);
    }

    fn show_help(self: &Rc<Self>) {
        if self.help.borrow().is_some() {
            return;
        }
        let Ok(dialog) = HelpDialog::new() else { return };
        dialog.set_dark(self.dark());
        dialog.set_version(env!("CARGO_PKG_VERSION").into());
        let app = Rc::downgrade(self);
        dialog.on_dismiss(move || {
            if let Some(app) = app.upgrade() {
                app.close_dialog(|app| &app.help);
            }
        });
        self.show_dialog(&dialog, |app| &app.help);
    }

    // ----- phone over Wi-Fi -----

    fn show_phone(self: &Rc<Self>) {
        self.show(Page::Phone);
        if self.receiver.borrow().is_some() || self.receiver_starting.replace(true) {
            return;
        }
        let page = self.global::<Phone>();
        page.set_addresses(strings(phone::addresses()));
        page.set_running(true);
        page.set_info("Nessun video ricevuto".into());
        let (slot, frames) = (self.slot.clone(), self.frames.clone());
        background(move || phone::start(slot, frames), |app, result| {
            app.receiver_starting.set(false);
            match result {
                Ok(receiver) if !app.closing.get() => {
                    *app.receiver.borrow_mut() = Some(receiver);
                    app.update_code();
                    let weak = Rc::downgrade(app);
                    app.code_timer.start(TimerMode::Repeated, Duration::from_secs(1), move || {
                        if let Some(app) = weak.upgrade() {
                            app.update_code();
                        }
                    });
                }
                Ok(_) => {}
                Err(error) => {
                    app.global::<Phone>().set_running(false);
                    app.phone_status(&format!("Impossibile avviare il ricevitore: {error}"));
                }
            }
        });
    }

    pub fn phone_status(&self, text: &str) {
        // Late messages of a receiver already switched off.
        self.global::<Phone>().set_status(text.into());
    }

    pub fn update_code(&self) {
        let receiver = self.receiver.borrow();
        let Some(receiver) = &*receiver else { return };
        let (code, seconds) = receiver.pairing();
        let page = self.global::<Phone>();
        let (first, second) = code.split_at(20.min(code.len()));
        page.set_code(format!("{}\n{second}", first.trim_end_matches('-')).into());
        page.set_expiry(match seconds {
            0 => "Codice scaduto o già usato. Generane uno nuovo.".into(),
            left => format!("Scade tra {}:{:02}", left / 60, left % 60).into(),
        });
    }

    pub fn phone_frame(&self, width: i32, height: i32) {
        if self.receiver.borrow().is_none() || self.slot.lock().unwrap().is_none() {
            return;
        }
        let page = self.global::<Phone>();
        page.set_has_video(true);
        if self.last_info.get().is_none_or(|time| time.elapsed() >= Duration::from_millis(500)) {
            self.last_info.set(Some(Instant::now()));
            page.set_info(format!("{width} × {height} · {} fotogrammi ricevuti", self.frames.load(Ordering::Relaxed)).into());
        }
        self.window.window().request_redraw();
    }

    pub fn phone_video_ended(&self, info: &str) {
        let page = self.global::<Phone>();
        page.set_has_video(false);
        page.set_video(slint::Image::default());
        page.set_info(info.into());
        self.last_info.set(None);
    }

    fn stop_phone(&self) {
        let Some(mut receiver) = self.receiver.borrow_mut().take() else { return };
        self.code_timer.stop();
        let page = self.global::<Phone>();
        page.set_running(false);
        page.set_code("".into());
        page.set_expiry("Ricevitore spento".into());
        self.receiver_starting.set(true);
        background(move || receiver.stop(), |app, ()| {
            app.receiver_starting.set(false);
            app.phone_video_ended("Ricezione interrotta");
            app.phone_status("Ricezione interrotta. Seleziona di nuovo Ricevi da Android per riattivare la ricezione.");
        });
    }

    // ----- iPhone / iPad -----

    fn show_apple(self: &Rc<Self>) {
        self.show(Page::Apple);
        if !self.airplay_shown.replace(true) {
            self.start_airplay();
        }
    }

    fn start_airplay(self: &Rc<Self>) {
        if self.airplay.borrow().as_ref().is_some_and(AirPlay::running) {
            return;
        }
        let page = self.global::<Apple>();
        let name = page.get_name().trim().to_string();
        if !airplay::valid_name(&name) {
            page.set_status("Usa un nome da 1 a 50 caratteri, senza trattino iniziale.".into());
            return self.update_airplay_buttons(false);
        }
        if self.video_host.borrow().is_none() {
            let host = win::handle(self.window.window()).ok_or_else(|| std::io::Error::other("finestra non pronta")).and_then(VideoHost::new);
            match host {
                Ok(host) => *self.video_host.borrow_mut() = Some(host),
                Err(error) => {
                    page.set_status(format!("Ricevitore non disponibile: {error}").into());
                    return self.update_airplay_buttons(false);
                }
            }
            self.place_video();
            self.show(self.window.get_page());
        }
        let saved = serde_json::json!({ "Name": name });
        if let Err(error) = write_safely(&data_folder().join("airplay-ui.json"), saved.to_string().as_bytes()) {
            self.airplay_line(&format!("Nome non salvato: {error}"));
        }
        let window = self.video_host.borrow().as_ref().unwrap().0 as usize;
        *self.airplay.borrow_mut() = Some(AirPlay::start(window, name, |event| ui(move |app| app.airplay_event(event))));
        self.update_airplay_buttons(true);
    }

    fn update_airplay_buttons(&self, running: bool) {
        let page = self.global::<Apple>();
        page.set_can_start(!running && !self.closing.get() && !self.airplay.borrow().as_ref().is_some_and(AirPlay::running));
        page.set_can_stop(running);
    }

    fn airplay_event(&self, event: Event) {
        let page = self.global::<Apple>();
        match event {
            Event::Log(line) => self.airplay_line(&line),
            Event::Pin(pin) => page.set_pin(pin.unwrap_or_default().into()),
            Event::Status(state, message) => {
                page.set_status(message.as_str().into());
                page.set_caption(match state {
                    State::Ready => format!("Scegli «{}» in Duplica schermo", page.get_name().trim()).into(),
                    State::Authenticating => "Autorizza il dispositivo con il codice sul PC".into(),
                    State::Connected => "Dispositivo collegato · in attesa del video".into(),
                    State::Streaming => "Schermo Apple in ricezione · audio dagli altoparlanti del PC".into(),
                    State::Starting => "Avvio e annuncio sulla rete locale…".into(),
                    State::Stopping => "Interruzione della ricezione…".into(),
                    State::Faulted => "Ricezione non disponibile · apri la diagnostica".into(),
                    State::Stopped => "Ricevitore spento".into(),
                });
                let ended = matches!(state, State::Stopped | State::Faulted);
                if state == State::Faulted {
                    self.airplay_line(&message);
                    page.set_log_open(true);
                }
                if ended {
                    // Its last message: the thread is about to end, wait for it so a restart finds the ports free.
                    self.airplay.borrow_mut().take();
                    if let Some(host) = &*self.video_host.borrow() {
                        host.clear();
                    }
                }
                self.update_airplay_buttons(!ended && state != State::Stopping);
            }
        }
    }

    fn airplay_line(&self, text: &str) {
        let all = push_line(&self.airplay_log, 100, text);
        self.global::<Apple>().set_log(all.into());
        // The file at most 4 times a second, off this thread.
        if !self.airplay_log_queued.replace(true) {
            Timer::single_shot(Duration::from_millis(250), || {
                APP.with(|app| {
                    if let Some(app) = &*app.borrow() {
                        app.airplay_log_queued.set(false);
                        let text = app.global::<Apple>().get_log().to_string();
                        thread::spawn(move || write_safely(&data_folder().join("airplay-session").join("diagnostics.txt"), text.as_bytes()));
                    }
                });
            });
        }
    }

    fn place_video(&self) {
        let Some(host) = &*self.video_host.borrow() else { return };
        let page = self.global::<Apple>();
        let scale = self.window.window().scale_factor();
        let pixels = |length: f32| (length * scale).round() as i32;
        host.place(pixels(page.get_video_x()), pixels(page.get_video_y()), pixels(page.get_video_width()), pixels(page.get_video_height()));
    }

    pub fn toggle_fullscreen(&self) {
        let page = self.global::<Apple>();
        let fullscreen = !page.get_fullscreen();
        page.set_fullscreen(fullscreen);
        self.window.window().set_fullscreen(fullscreen);
    }

    pub fn leave_fullscreen(&self) {
        if self.global::<Apple>().get_fullscreen() {
            self.toggle_fullscreen();
        }
    }

    // ----- end -----

    fn close(self: &Rc<Self>) {
        if self.closing.replace(true) {
            return;
        }
        let _ = self.save();
        self.show_devices();
        if self.mirrors.count() > 0 {
            self.status("Chiusura delle sessioni e finalizzazione delle registrazioni…");
        } else {
            // Nothing to wait for that the user needs to see.
            let _ = self.window.hide();
        }
        let (mirrors, receiver, airplay) = (self.mirrors.clone(), self.receiver.borrow_mut().take(), self.airplay.borrow_mut().take());
        thread::spawn(move || {
            thread::scope(|scope| {
                scope.spawn(|| mirrors.stop_all(Duration::from_secs(6)));
                scope.spawn(move || drop(receiver));
                scope.spawn(move || drop(airplay));
            });
            let _ = slint::invoke_from_event_loop(|| {
                let _ = slint::quit_event_loop();
            });
        });
    }

    /// Windows is shutting down and waits only a moment: finish the recordings, the rest ends with us.
    pub fn session_ending() {
        APP.with(|app| {
            if let Ok(app) = app.try_borrow() {
                if let Some(app) = &*app {
                    if !app.closing.replace(true) {
                        let _ = app.save();
                        app.mirrors.stop_all(Duration::from_millis(1200));
                    }
                }
            }
        });
    }
}
