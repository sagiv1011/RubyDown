//! Paths, settings file, per-language download sub-folders, autostart.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const APP_NAME: &str = "RubyDown";
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const GITHUB_REPO: &str = "sagiv1011/RubyDown";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Config {
    #[serde(default)]
    pub default_download_dir: String,
    #[serde(default = "version")]
    pub version: String,
    #[serde(default = "yes")]
    pub first_run_completed: bool,
    #[serde(default = "lang")]
    pub language: String,
    #[serde(default = "yes")]
    pub hotkey_enabled: bool,
    #[serde(default = "hotkey")]
    pub hotkey: String,
    #[serde(default = "yes")]
    pub autostart_enabled: bool,
    /// Keys written by other versions are kept as they are.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

fn version() -> String {
    APP_VERSION.to_string()
}
fn yes() -> bool {
    true
}
fn lang() -> String {
    initial_language()
}
fn hotkey() -> String {
    "Ctrl+Alt+R".to_string()
}

/// The per-user base folder: the Windows one, or the XDG one on Linux.
fn user_dir(windows_var: &str, xdg_var: &str, xdg_default: &str) -> PathBuf {
    let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
    if cfg!(windows) {
        std::env::var_os(windows_var).map(PathBuf::from).unwrap_or(home)
    } else {
        std::env::var_os(xdg_var)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(xdg_default))
    }
}

/// %APPDATA%\RubyDown: settings.
pub fn appdata_dir() -> PathBuf {
    let dir = user_dir("APPDATA", "XDG_CONFIG_HOME", ".config").join(APP_NAME);
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// %LOCALAPPDATA%\RubyDown\bin: yt-dlp, ffmpeg and cloudflared that the app downloaded.
pub fn bin_dir() -> PathBuf {
    let dir = user_dir("LOCALAPPDATA", "XDG_DATA_HOME", ".local/share").join(APP_NAME).join("bin");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

pub fn config_file() -> PathBuf {
    appdata_dir().join("config.json")
}

pub fn subfolder_name(media_type: &str, lang: &str) -> &'static str {
    let (video, audio, image) = subfolders(lang);
    match media_type {
        "audio" => audio,
        "image" => image,
        _ => video,
    }
}

fn subfolders(lang: &str) -> (&'static str, &'static str, &'static str) {
    match lang {
        "en" => ("Video", "Music", "Images"),
        "ru" => ("Видео", "Музыка", "Изображения"),
        _ => ("וידאו", "מוזיקה", "תמונות"),
    }
}

const LANGS: [&str; 3] = ["he", "en", "ru"];

/// Creates the media sub-folders. Renaming or removing folders is only safe inside a
/// folder that RubyDown owns, because the user may pick any folder (even the home folder).
pub fn ensure_default_subfolders(base: &Path, lang: &str) {
    if std::fs::create_dir_all(base).is_err() {
        return;
    }
    let (v, a, i) = subfolders(lang);
    let wanted = [v, a, i];
    let owned = base
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase() == APP_NAME.to_lowercase())
        .unwrap_or(false);
    if !owned {
        for name in wanted {
            let _ = std::fs::create_dir_all(base.join(name));
        }
        return;
    }
    for kind in ["video", "audio", "image"] {
        let desired = base.join(subfolder_name(kind, lang));
        for other in LANGS.iter().filter(|l| **l != lang) {
            let other_name = subfolder_name(kind, other);
            let other_path = base.join(other_name);
            if other_path.is_dir() && other_name != subfolder_name(kind, lang) {
                if !desired.exists() {
                    let _ = std::fs::rename(&other_path, &desired);
                } else if let Ok(items) = std::fs::read_dir(&other_path) {
                    for item in items.flatten() {
                        let target = desired.join(item.file_name());
                        if !target.exists() {
                            let _ = std::fs::rename(item.path(), target);
                        }
                    }
                    let _ = std::fs::remove_dir(&other_path); // only succeeds when empty
                }
            }
        }
        let _ = std::fs::create_dir_all(&desired);
    }
    for other in LANGS.iter().filter(|l| **l != lang) {
        for kind in ["video", "audio", "image"] {
            let name = subfolder_name(kind, other);
            if !wanted.contains(&name) {
                let _ = std::fs::remove_dir(base.join(name)); // only when empty
            }
        }
    }
}

/// Moves the downloads of the old download folder into the new one (the media sub-folders only,
/// in any language; nothing else in the old folder is touched, and nothing is overwritten).
/// Returns how many files were moved.
pub fn move_downloads(old: &Path, new: &Path, lang: &str) -> usize {
    if old == new || !old.is_dir() {
        return 0;
    }
    let mut moved = 0;
    for kind in ["video", "audio", "image"] {
        let target = new.join(subfolder_name(kind, lang));
        for other in LANGS {
            let source = old.join(subfolder_name(kind, other));
            if !source.is_dir() || source == target {
                continue;
            }
            let Ok(entries) = std::fs::read_dir(&source) else { continue };
            for entry in entries.flatten() {
                let from = entry.path();
                let to = target.join(entry.file_name());
                if !from.is_file() || to.exists() {
                    continue;
                }
                let _ = std::fs::create_dir_all(&target);
                let done = std::fs::rename(&from, &to).is_ok()
                    || (std::fs::copy(&from, &to).is_ok() && std::fs::remove_file(&from).is_ok());
                if done {
                    moved += 1;
                }
            }
            let _ = std::fs::remove_dir(&source); // only when it is empty now
        }
    }
    moved
}

/// Language from the installer's registry value, else the Windows UI language, else Hebrew.
pub fn initial_language() -> String {
    #[cfg(windows)]
    {
        use winreg::{RegKey, enums::HKEY_CURRENT_USER};
        if let Ok(key) = RegKey::predef(HKEY_CURRENT_USER).open_subkey(r"Software\RubyDown") {
            if let Ok(val) = key.get_value::<String, _>("Language") {
                let v = val.to_lowercase();
                if v.contains("heb") {
                    return "he".into();
                } else if v.contains("rus") {
                    return "ru".into();
                } else if v.contains("eng") {
                    return "en".into();
                }
            }
        }
        // SAFETY: a plain query with no arguments.
        let id = unsafe { windows_sys::Win32::Globalization::GetUserDefaultUILanguage() } & 0xFF;
        return match id {
            0x0D => "he",
            0x19 => "ru",
            _ => "en",
        }
        .into();
    }
    #[allow(unreachable_code)]
    "he".into()
}

pub fn default_download_dir() -> String {
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Downloads")
        .join(APP_NAME)
        .to_string_lossy()
        .to_string()
}

impl Default for Config {
    fn default() -> Self {
        Config {
            default_download_dir: default_download_dir(),
            version: version(),
            first_run_completed: true,
            language: initial_language(),
            hotkey_enabled: true,
            hotkey: hotkey(),
            autostart_enabled: true,
            extra: Default::default(),
        }
    }
}

impl Config {
    /// Reads config.json (or creates it), filling in what is missing.
    pub fn load() -> Config {
        let file = config_file();
        let Ok(text) = std::fs::read_to_string(&file) else {
            let cfg = Config::default();
            cfg.save();
            return cfg;
        };
        match serde_json::from_str::<Config>(&text) {
            Ok(mut cfg) => {
                if cfg.default_download_dir.is_empty() {
                    cfg.default_download_dir = default_download_dir();
                }
                cfg
            }
            Err(_) => Config::default(),
        }
    }

    pub fn save(&self) {
        match serde_json::to_string_pretty(self) {
            Ok(text) => {
                if let Err(e) = std::fs::write(config_file(), text) {
                    eprintln!("Error saving config: {e}");
                }
            }
            Err(e) => eprintln!("Error saving config: {e}"),
        }
    }

    pub fn download_dir(&self) -> PathBuf {
        PathBuf::from(&self.default_download_dir)
    }
}

/// The command the system runs at login: this program, started hidden in the tray.
pub fn autostart_command(exe: &std::path::Path) -> String {
    format!("\"{}\" --background", exe.display())
}

/// The Linux autostart entry (an XDG `.desktop` file).
#[cfg_attr(windows, allow(dead_code))]
pub fn desktop_entry(exe: &std::path::Path) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName={APP_NAME}\nExec={}\nX-GNOME-Autostart-enabled=true\n",
        autostart_command(exe)
    )
}

/// %LOCALAPPDATA%\RubyDown (Windows) or ~/.local/share/RubyDown: where the program installs itself.
pub fn local_dir() -> PathBuf {
    user_dir("LOCALAPPDATA", "XDG_DATA_HOME", ".local/share").join(APP_NAME)
}

/// Writes or removes one value of the Windows startup list (current user only).
#[cfg(windows)]
fn write_run_value(name: &str, enable: bool, exe: &std::path::Path) -> std::io::Result<()> {
    use winreg::{RegKey, enums::{HKEY_CURRENT_USER, KEY_SET_VALUE}};
    let key = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey_with_flags(r"Software\Microsoft\Windows\CurrentVersion\Run", KEY_SET_VALUE)?;
    if enable {
        key.set_value(name, &autostart_command(exe))
    } else {
        match key.delete_value(name) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            other => other,
        }
    }
}

/// Adds or removes RubyDown from the startup list of the system (Windows registry, Linux autostart file).
pub fn set_autostart(enable: bool) {
    #[cfg(windows)]
    {
        let result = std::env::current_exe().and_then(|exe| write_run_value(APP_NAME, enable, &exe));
        if let Err(e) = result {
            eprintln!("Error updating autostart: {e}");
        }
    }
    #[cfg(not(windows))]
    {
        let file = user_dir("", "XDG_CONFIG_HOME", ".config").join("autostart").join("rubydown.desktop");
        let result = if enable {
            std::env::current_exe().and_then(|exe| {
                std::fs::create_dir_all(file.parent().unwrap_or(&file))?;
                std::fs::write(&file, desktop_entry(&exe))
            })
        } else {
            match std::fs::remove_file(&file) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                other => other,
            }
        };
        if let Err(e) = result {
            eprintln!("Error updating autostart: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subfolder_names_follow_language() {
        assert_eq!(subfolder_name("video", "en"), "Video");
        assert_eq!(subfolder_name("audio", "he"), "מוזיקה");
        assert_eq!(subfolder_name("image", "ru"), "Изображения");
        assert_eq!(subfolder_name("anything", "xx"), "וידאו");
    }

    #[test]
    fn foreign_folders_are_never_renamed() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().join("Mine");
        std::fs::create_dir_all(base.join("Music")).unwrap();
        std::fs::write(base.join("Music").join("keep.txt"), b"x").unwrap();
        ensure_default_subfolders(&base, "he");
        assert!(base.join("Music").join("keep.txt").exists());
        assert!(base.join("וידאו").is_dir());
    }

    #[test]
    fn owned_folder_renames_other_languages() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().join("RubyDown");
        std::fs::create_dir_all(base.join("Video")).unwrap();
        std::fs::write(base.join("Video").join("a.mp4"), b"x").unwrap();
        ensure_default_subfolders(&base, "he");
        assert!(base.join("וידאו").join("a.mp4").exists());
        assert!(!base.join("Video").exists());
    }

    #[test]
    fn downloads_move_to_the_new_folder_without_overwriting() {
        let dir = tempfile::tempdir().unwrap();
        let (old, new) = (dir.path().join("old"), dir.path().join("new"));
        std::fs::create_dir_all(old.join("וידאו")).unwrap();
        std::fs::create_dir_all(old.join("Music")).unwrap();
        std::fs::create_dir_all(old.join("Other")).unwrap();
        std::fs::write(old.join("וידאו").join("a.mp4"), b"1").unwrap();
        std::fs::write(old.join("וידאו").join("b.mp4"), b"1").unwrap();
        std::fs::write(old.join("Music").join("c.mp3"), b"1").unwrap();
        std::fs::write(old.join("Other").join("keep.txt"), b"1").unwrap();
        std::fs::write(old.join("loose.txt"), b"1").unwrap();
        std::fs::create_dir_all(new.join("וידאו")).unwrap();
        std::fs::write(new.join("וידאו").join("b.mp4"), b"2").unwrap();
        assert_eq!(move_downloads(&old, &new, "he"), 2);
        assert!(new.join("וידאו").join("a.mp4").exists());
        assert_eq!(std::fs::read(new.join("וידאו").join("b.mp4")).unwrap(), b"2");
        assert!(old.join("וידאו").join("b.mp4").exists(), "a name clash stays where it was");
        assert!(new.join("מוזיקה").join("c.mp3").exists());
        assert!(!old.join("Music").exists(), "an emptied folder is removed");
        assert!(old.join("Other").join("keep.txt").exists() && old.join("loose.txt").exists());
        assert_eq!(move_downloads(&old, &old, "he"), 0);
    }

    #[test]
    fn old_config_files_load_with_defaults() {
        let cfg: Config = serde_json::from_str(r#"{"language":"en","other":5}"#).unwrap();
        assert_eq!(cfg.language, "en");
        assert_eq!(cfg.hotkey, "Ctrl+Alt+R");
        assert!(cfg.autostart_enabled);
        assert_eq!(cfg.extra["other"], 5);
    }

    #[test]
    fn autostart_entries_start_hidden() {
        let exe = std::path::Path::new("/x/RubyDown");
        assert_eq!(autostart_command(exe), "\"/x/RubyDown\" --background");
        assert!(desktop_entry(exe).contains("Exec=\"/x/RubyDown\" --background"));
    }

    /// Writes a value with another name into the real startup key and removes it again.
    #[cfg(windows)]
    #[test]
    fn windows_startup_value_is_written_and_removed() {
        use winreg::{RegKey, enums::HKEY_CURRENT_USER};
        let name = format!("RubyDownTest{}", std::process::id());
        let exe = std::path::Path::new(r"C:\Test Folder\RubyDown.exe");
        let run = || RegKey::predef(HKEY_CURRENT_USER).open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Run").unwrap();
        write_run_value(&name, true, exe).unwrap();
        let value: String = run().get_value(&name).unwrap();
        assert_eq!(value, "\"C:\\Test Folder\\RubyDown.exe\" --background");
        write_run_value(&name, false, exe).unwrap();
        assert!(run().get_value::<String, _>(&name).is_err());
        write_run_value(&name, false, exe).unwrap(); // removing twice is fine
    }
}
