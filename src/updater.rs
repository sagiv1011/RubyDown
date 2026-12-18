//! Update check and self-update, from the GitHub releases of the project.

use crate::app::App;
use crate::config::{APP_NAME, APP_VERSION, GITHUB_REPO};
use crate::engines::{command, http_client, run_with_timeout, tool_path};
use crate::util::parse_version;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const WINDOWS_PACKAGE_NAME: &str = "RubyDown.exe";
const LINUX_PACKAGE_NAME: &str = "RubyDown-linux.zip";
/// GitHub allows few anonymous requests per hour, so the answer is kept for a while.
const UPDATE_CHECK_MAX_AGE: f64 = 15.0 * 60.0;

fn now() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

fn api_url() -> String {
    format!("https://api.github.com/repos/{GITHUB_REPO}/releases/latest")
}

fn download_prefix() -> String {
    format!("https://github.com/{GITHUB_REPO}/releases/download/")
}

pub fn release_version(release: &Value) -> String {
    release
        .get("tag_name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim_start_matches(['v', 'V'])
        .trim_matches('.')
        .to_string()
}

fn fetch_latest_release() -> Result<Value, String> {
    http_client()
        .get(api_url())
        .header("User-Agent", format!("{APP_NAME}/{APP_VERSION}"))
        .timeout(Duration::from_secs(10))
        .send()
        .and_then(|r| r.error_for_status())
        .and_then(|r| r.json::<Value>())
        .map_err(|e| e.to_string())
}

fn package_name() -> &'static str {
    if cfg!(windows) { WINDOWS_PACKAGE_NAME } else { LINUX_PACKAGE_NAME }
}

/// Only an installed copy updates itself, never one run from a build folder.
fn can_self_update() -> bool {
    match std::env::current_exe() {
        Ok(exe) => !crate::install::is_dev_build(&exe),
        Err(_) => false,
    }
}

/// The installer of a release, only if it comes from our repository and has a checksum.
pub fn find_installer_asset(release: &Value, name: &str) -> Option<Value> {
    release.get("assets")?.as_array()?.iter().find(|a| {
        a.get("name").and_then(Value::as_str) == Some(name)
            && a.get("browser_download_url").and_then(Value::as_str).is_some_and(|u| u.starts_with(&download_prefix()))
            && a.get("digest").and_then(Value::as_str).is_some_and(|d| d.starts_with("sha256:"))
    }).cloned()
}

fn can_auto_install(release: &Value) -> bool {
    can_self_update() && find_installer_asset(release, package_name()).is_some()
}

impl App {
    /// The newer release if there is one, else None. Offline keeps the last answer.
    pub fn check_for_update(&self, max_age: f64) -> Option<Value> {
        let release = {
            let Ok(mut cache) = self.update_check.lock() else { return None };
            if cache.0 == 0.0 || now() - cache.0 >= max_age {
                match fetch_latest_release() {
                    Ok(release) => {
                        let newer = parse_version(&release_version(&release)) > parse_version(APP_VERSION);
                        *cache = (now(), newer.then_some(release));
                    }
                    Err(e) => eprintln!("Update check failed: {e}"),
                }
            }
            cache.1.clone()
        };
        self.ui(crate::app::UiCommand::TrayUpdate(release.as_ref().map(release_version)));
        release
    }

    /// Keeps checking while RubyDown runs in the background.
    pub fn watch_for_updates(self: &Arc<Self>) {
        let app = self.clone();
        std::thread::spawn(move || loop {
            app.check_for_update(0.0);
            std::thread::sleep(Duration::from_secs(6 * 60 * 60));
        });
    }

    pub fn update_check_json(&self) -> Value {
        match self.check_for_update(UPDATE_CHECK_MAX_AGE) {
            None => json!({"has_update": false}),
            Some(r) => json!({
                "has_update": true,
                "latest": release_version(&r),
                "url": format!("https://github.com/{GITHUB_REPO}/releases/latest"),
                "can_auto_install": can_auto_install(&r),
            }),
        }
    }

    fn set_update(&self, change: impl FnOnce(&mut crate::app::UpdateState)) {
        if let Ok(mut s) = self.update.lock() {
            change(&mut s);
        }
    }

    /// POST /api/update/install. Err(status, message) when it cannot start.
    pub fn start_update(self: &Arc<Self>) -> Result<(), (u16, String)> {
        if !can_self_update() {
            return Err((400, "עדכון אוטומטי זמין רק בגרסה המותקנת".into()));
        }
        if self.any_job_active() {
            return Err((409, "יש הורדה פעילה. אפשר לעדכן כשהיא תסתיים.".into()));
        }
        {
            let Ok(mut s) = self.update.lock() else { return Ok(()) };
            if s.status == "downloading" || s.status == "installing" {
                return Ok(());
            }
            *s = crate::app::UpdateState { status: "downloading".into(), percent: 0, error: None };
        }
        let app = self.clone();
        std::thread::spawn(move || app.install_update());
        Ok(())
    }

    /// Downloads the newest package, verifies it, runs it and closes the app.
    fn install_update(self: &Arc<Self>) {
        let temp = std::env::temp_dir().join(format!("RubyDown-update-{}", uuid::Uuid::new_v4().simple()));
        let result = self.download_and_apply(&temp);
        if let Err(e) = result {
            eprintln!("Update failed: {e}");
            let _ = std::fs::remove_dir_all(&temp);
            self.set_update(|s| {
                s.status = "error".into();
                s.error = Some(e);
            });
        }
    }

    fn download_and_apply(self: &Arc<Self>, folder: &Path) -> Result<(), String> {
        use std::io::{Read, Write};
        let release = fetch_latest_release()?;
        let name = package_name();
        let asset = find_installer_asset(&release, name);
        let newer = parse_version(&release_version(&release)) > parse_version(APP_VERSION);
        let (true, Some(asset)) = (newer, asset) else { return Err("לא נמצא קובץ התקנה לגרסה חדשה".into()) };

        std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
        let package = folder.join(name);
        let url = asset["browser_download_url"].as_str().unwrap_or_default().to_string();
        let mut resp = http_client()
            .get(&url)
            .timeout(Duration::from_secs(60 * 30))
            .send()
            .and_then(|r| r.error_for_status())
            .map_err(|e| e.to_string())?;
        let total = asset.get("size").and_then(Value::as_u64).filter(|s| *s > 0).or(resp.content_length()).unwrap_or(0);
        let mut file = std::fs::File::create(&package).map_err(|e| e.to_string())?;
        let (mut hasher, mut done, mut buf) = (Sha256::new(), 0u64, vec![0u8; 128 * 1024]);
        loop {
            let n = resp.read(&mut buf).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            file.write_all(&buf[..n]).map_err(|e| e.to_string())?;
            hasher.update(&buf[..n]);
            done += n as u64;
            if total > 0 {
                let pct = (done * 100 / total).min(99) as u32;
                self.set_update(|s| s.percent = pct);
            }
        }
        drop(file);
        let expected = asset["digest"].as_str().unwrap_or_default().split_once(':').map(|x| x.1.to_lowercase()).unwrap_or_default();
        if hex::encode(hasher.finalize()) != expected {
            return Err("הקובץ שהורד פגום ולא יותקן".into());
        }

        self.set_update(|s| {
            s.status = "installing".into();
            s.percent = 100;
        });
        if cfg!(windows) {
            // No installer: the new program replaces this file and is started again
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            let staged = exe.with_extension("new");
            std::fs::copy(&package, &staged).map_err(|e| e.to_string())?;
            replace_exe(&staged, &exe).inspect_err(|_| {
                let _ = std::fs::remove_file(&staged);
            })?;
            let _ = std::fs::remove_dir_all(folder);
            restart_windows(&exe);
        } else {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            apply_linux_update(&package, &exe)?;
            let _ = std::fs::remove_dir_all(folder);
            restart_linux(&exe);
        }
        std::thread::sleep(Duration::from_millis(1500)); // let the screen show the "installing" message
        self.quit();
    }

    /// POST /api/update-all: yt-dlp, RubyDown itself and FFmpeg in one answer.
    pub fn update_all_json(&self) -> Value {
        let mut r = json!({
            "yt_dlp_status": "up_to_date", "yt_dlp_msg": "מעודכן לגרסה האחרונה",
            "rubydown_status": "up_to_date", "rubydown_version": APP_VERSION,
            "rubydown_latest": APP_VERSION, "rubydown_url": "", "ffmpeg_status": "ok",
            "all_up_to_date": true,
        });
        let mut cmd = command(tool_path("yt-dlp"));
        cmd.arg("-U");
        match run_with_timeout(cmd, Duration::from_secs(25)) {
            Ok(o) => {
                let raw = format!("{} {}", o.stdout.trim(), o.stderr.trim());
                if raw.contains("is up to date") || (!raw.contains("Updated") && o.status_ok) {
                    r["yt_dlp_status"] = json!("up_to_date");
                    r["yt_dlp_msg"] = json!("מנוע ההורדות מעודכן");
                } else if raw.contains("Updated") {
                    r["yt_dlp_status"] = json!("updated");
                    r["yt_dlp_msg"] = json!("מנוע ההורדות עודכן בהצלחה!");
                } else {
                    r["yt_dlp_status"] = json!("error");
                    r["yt_dlp_msg"] = json!("שגיאה בבדיקת עדכון yt-dlp");
                    r["all_up_to_date"] = json!(false);
                }
            }
            Err(e) => {
                r["yt_dlp_status"] = json!("error");
                r["yt_dlp_msg"] = json!(format!("שגיאה בעדכון yt-dlp: {e}"));
                r["all_up_to_date"] = json!(false);
            }
        }
        if let Ok(release) = fetch_latest_release() {
            let tag = release_version(&release);
            if parse_version(&tag) > parse_version(APP_VERSION) {
                r["rubydown_status"] = json!("has_update");
                r["rubydown_latest"] = json!(tag);
                r["rubydown_url"] = release
                    .get("html_url")
                    .cloned()
                    .unwrap_or_else(|| json!(format!("https://github.com/{GITHUB_REPO}/releases")));
                r["can_auto_install"] = json!(can_auto_install(&release));
                r["all_up_to_date"] = json!(false);
            }
        }
        if !crate::engines::engine_found("ffmpeg") {
            r["ffmpeg_status"] = json!("missing");
            r["all_up_to_date"] = json!(false);
        }
        r
    }
}

/// Replaces the installed program with the one inside the downloaded zip (Linux).
fn apply_linux_update(package: &Path, exe: &Path) -> Result<(), String> {
    let file = std::fs::File::open(package).map_err(|e| e.to_string())?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
    let mut entry = (0..archive.len())
        .find(|i| archive.name_for_index(*i).and_then(Result::ok).is_some_and(|n| n == "rubydown" || n.ends_with("/rubydown")))
        .and_then(|i| archive.by_index(i).ok())
        .ok_or_else(|| "קובץ העדכון אינו תקין".to_string())?;
    let new_exe: PathBuf = exe.with_extension("new");
    let mut out = std::fs::File::create(&new_exe).map_err(|e| e.to_string())?;
    std::io::copy(&mut entry, &mut out).map_err(|e| e.to_string())?;
    drop(out);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&new_exe, std::fs::Permissions::from_mode(0o755));
    }
    std::fs::rename(&new_exe, exe).map_err(|e| e.to_string())
}

/// Puts the new program in place of the running one. Windows lets a running program be renamed
/// but not overwritten, so the old file is moved aside (and removed at the next start).
pub fn replace_exe(new: &Path, exe: &Path) -> Result<(), String> {
    let old = exe.with_extension("old");
    let _ = std::fs::remove_file(&old);
    std::fs::rename(exe, &old).map_err(|e| e.to_string())?;
    if let Err(e) = std::fs::rename(new, exe) {
        let _ = std::fs::rename(&old, exe);
        return Err(e.to_string());
    }
    Ok(())
}

#[cfg(windows)]
fn restart_windows(exe: &Path) {
    use std::os::windows::process::CommandExt;
    // Waits until this process has quit, otherwise the new one only wakes the old window
    let mut cmd = command("cmd");
    cmd.raw_arg(format!("/C ping -n 4 127.0.0.1 >nul & start \"\" \"{}\"", exe.display()));
    let _ = cmd.spawn();
}

#[cfg(not(windows))]
fn restart_windows(_exe: &Path) {}

fn restart_linux(exe: &Path) {
    // Waits until this process has quit, otherwise the new one only wakes the old window
    let _ = std::process::Command::new("/bin/sh")
        .args(["-c", "sleep 3; exec \"$0\""])
        .arg(exe)
        .spawn();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_versions_are_read() {
        assert_eq!(release_version(&json!({"tag_name": "v2.1.0"})), "2.1.0");
        assert_eq!(release_version(&json!({})), "");
    }

    #[test]
    fn the_new_program_replaces_the_old_one() {
        let dir = tempfile::tempdir().unwrap();
        let (exe, new) = (dir.path().join("RubyDown.exe"), dir.path().join("RubyDown.new"));
        std::fs::write(&exe, "old").unwrap();
        std::fs::write(&new, "new").unwrap();
        replace_exe(&new, &exe).unwrap();
        assert_eq!(std::fs::read_to_string(&exe).unwrap(), "new");
        assert_eq!(std::fs::read_to_string(exe.with_extension("old")).unwrap(), "old");
        // a missing new file leaves the current program as it was
        assert!(replace_exe(&dir.path().join("none"), &exe).is_err());
        assert_eq!(std::fs::read_to_string(&exe).unwrap(), "new");
    }

    /// The Linux package is shared with the old Python updater (RubyDown/src/main.py ...),
    /// and this updater must find the program inside it.
    #[test]
    fn the_shared_linux_package_updates_the_rust_program() {
        use std::io::Write;
        let dir = tempfile::tempdir().unwrap();
        let package = dir.path().join("RubyDown-linux.zip");
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&package).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        for (name, body) in [("RubyDown/src/main.py", "launcher"), ("RubyDown/src/rubydown", "new program"), ("RubyDown/install.sh", "x")] {
            zip.start_file(name, options).unwrap();
            zip.write_all(body.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
        let exe = dir.path().join("rubydown");
        std::fs::write(&exe, "old program").unwrap();
        apply_linux_update(&package, &exe).unwrap();
        assert_eq!(std::fs::read_to_string(&exe).unwrap(), "new program");
        let broken = dir.path().join("broken.zip");
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&broken).unwrap());
        zip.start_file("RubyDown/src/main.py", options).unwrap();
        zip.finish().unwrap();
        assert!(apply_linux_update(&broken, &exe).is_err());
    }

    #[test]
    fn only_our_checksummed_asset_is_trusted() {
        let good = json!({"assets": [{"name": "RubyDown-Setup.exe", "digest": "sha256:ab",
            "browser_download_url": format!("{}v9/RubyDown-Setup.exe", download_prefix())}]});
        assert!(find_installer_asset(&good, "RubyDown-Setup.exe").is_some());
        let foreign = json!({"assets": [{"name": "RubyDown-Setup.exe", "digest": "sha256:ab",
            "browser_download_url": "https://evil.example/RubyDown-Setup.exe"}]});
        assert!(find_installer_asset(&foreign, "RubyDown-Setup.exe").is_none());
        let unsigned = json!({"assets": [{"name": "RubyDown-Setup.exe",
            "browser_download_url": format!("{}v9/RubyDown-Setup.exe", download_prefix())}]});
        assert!(find_installer_asset(&unsigned, "RubyDown-Setup.exe").is_none());
    }
}
