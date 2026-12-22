//! Same file and same names as Major 0.5 and 0.6, so going back loses nothing.
use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "PascalCase", default)]
pub struct Options {
    pub max_size: i32,
    pub bit_rate_mbps: i32,
    pub max_fps: i32,
    pub stay_awake: bool,
    pub turn_screen_off: bool,
    pub fullscreen: bool,
    pub reconnect: bool,
    pub use_uhid_keyboard: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            max_size: 1920,
            bit_rate_mbps: 8,
            max_fps: 60,
            stay_awake: true,
            turn_screen_off: false,
            fullscreen: false,
            reconnect: true,
            use_uhid_keyboard: false,
        }
    }
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "PascalCase", default)]
pub struct Settings {
    pub options: Options,
    pub sidebar_collapsed: bool,
    pub theme: String,
    pub start_page: String,
    pub start_maximized: bool,
    pub output_directory: String,
}

impl Default for Settings {
    fn default() -> Self {
        let home = std::env::var("USERPROFILE").unwrap_or_default();
        Settings {
            options: Options::default(),
            sidebar_collapsed: false,
            theme: "System".into(),
            start_page: "Usb".into(),
            start_maximized: false,
            output_directory: format!("{home}\\Videos\\Major"),
        }
    }
}

/// %LOCALAPPDATA%\Major, or MAJOR_DATA when testing without touching the real settings.
pub fn data_folder() -> PathBuf {
    std::env::var_os("MAJOR_DATA").map(PathBuf::from).unwrap_or_else(|| {
        PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("Major")
    })
}

/// Through a temporary file: a crash halfway never leaves a truncated one.
pub fn write_safely(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let temporary = path.with_extension("tmp");
    fs::write(&temporary, bytes)?;
    fs::rename(temporary, path)
}

impl Settings {
    pub fn load() -> Result<Self, String> {
        match fs::read(data_folder().join("settings.json")) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Settings::default()),
            Err(error) => Err(error.to_string()),
        }
    }
    pub fn save(&self) -> Result<(), String> {
        let text = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        write_safely(&data_folder().join("settings.json"), &text).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_previous_version() {
        let old = r#"{"Options":{"MaxSize":1280,"BitRateMbps":4,"MaxFps":30,"StayAwake":false,"RecordPath":null},"Theme":"Dark","StartPage":"AirPlay","OutputDirectory":"D:\\x"}"#;
        let settings: Settings = serde_json::from_str(old).unwrap();
        assert_eq!((settings.options.max_size, settings.options.stay_awake, settings.options.reconnect), (1280, false, true));
        assert_eq!((settings.theme.as_str(), settings.start_page.as_str(), settings.output_directory.as_str()), ("Dark", "AirPlay", "D:\\x"));
        assert!(serde_json::to_string(&settings).unwrap().contains("\"UseUhidKeyboard\":false"));
    }
}
