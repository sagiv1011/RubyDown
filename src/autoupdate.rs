//! Quiet background updates of the helper programs the app downloaded itself (yt-dlp, and FFmpeg on
//! Windows). Websites change often and an old yt-dlp is the usual reason downloads stop working.
//! Nothing is shown and nothing runs while a download is active. A copy that the user installed
//! some other way (PATH, WinGet, apt) is left to its own updater.

use crate::app::App;
use crate::config::bin_dir;
use crate::engines::{command, download_quiet, http_client, run_with_timeout, tool_path};
use crate::util::parse_version;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const YTDLP_EVERY: f64 = 24.0 * 3600.0;
const FFMPEG_EVERY: f64 = 7.0 * 24.0 * 3600.0;
const FFMPEG_VERSION_URL: &str = "https://www.gyan.dev/ffmpeg/builds/release-version";
const FFMPEG_ZIP_URL: &str = "https://www.gyan.dev/ffmpeg/builds/ffmpeg-release-essentials.zip";

fn now() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

/// True when a check is due: never done, long ago, or the clock went backwards.
pub fn due(last: f64, now: f64, every: f64) -> bool {
    last <= 0.0 || now < last || now - last >= every
}

/// Only a program inside the app's own folder is updated here.
pub fn is_managed(program: &str, bin: &Path) -> bool {
    Path::new(program).starts_with(bin)
}

/// "ffmpeg version 7.1.1-essentials_build-www.gyan.dev ..." -> "7.1.1"
pub fn ffmpeg_version_of(output: &str) -> Option<String> {
    let word = output.lines().next()?.split_whitespace().skip_while(|w| *w != "version").nth(1)?;
    let digits: String = word.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
    (!digits.is_empty()).then_some(digits)
}

/// True when `latest` is a higher version than the installed one. An unreadable installed version
/// counts as older, so a build of another kind is replaced once.
pub fn is_newer(latest: &str, installed: Option<&str>) -> bool {
    let latest = parse_version(latest);
    !latest.is_empty() && installed.map(parse_version).is_none_or(|v| latest > v)
}

fn state_file() -> PathBuf {
    bin_dir().join("auto-update.json")
}

fn last_check(tool: &str) -> f64 {
    std::fs::read_to_string(state_file())
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|v| v.get(tool).and_then(Value::as_f64))
        .unwrap_or(0.0)
}

fn remember_check(tool: &str) {
    let mut state = std::fs::read_to_string(state_file())
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}));
    state[tool] = json!(now());
    let _ = std::fs::write(state_file(), state.to_string());
}

fn update_ytdlp() {
    let program = tool_path("yt-dlp");
    if !is_managed(&program, &bin_dir()) {
        return;
    }
    let mut cmd = command(&program);
    cmd.arg("-U");
    match run_with_timeout(cmd, Duration::from_secs(180)) {
        Ok(o) if o.status_ok => {
            remember_check("yt_dlp");
            let text = format!("{} {}", o.stdout, o.stderr);
            if text.contains("Updated") {
                eprintln!("yt-dlp updated in the background");
            }
        }
        Ok(o) => eprintln!("yt-dlp update failed: {}", o.stderr.trim()),
        Err(e) => eprintln!("yt-dlp update failed: {e}"),
    }
}

/// Puts the ffmpeg and ffprobe of a downloaded zip next to the old ones, then swaps them in.
/// A file that is in use stays as it was and the whole update is tried again later.
pub fn replace_ffmpeg_from_zip(zip_path: &Path, bin: &Path) -> Result<(), String> {
    let file = std::fs::File::open(zip_path).map_err(|e| e.to_string())?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
    let mut staged: Vec<(PathBuf, PathBuf)> = Vec::new();
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| e.to_string())?;
        let name = entry.name().map(|n| n.to_string()).unwrap_or_default();
        let base = name.rsplit('/').next().unwrap_or("").to_lowercase();
        if base == "ffmpeg.exe" || base == "ffprobe.exe" {
            let new = bin.join(format!("{base}.new"));
            let mut out = std::fs::File::create(&new).map_err(|e| e.to_string())?;
            std::io::copy(&mut entry, &mut out).map_err(|e| e.to_string())?;
            staged.push((new, bin.join(&base)));
        }
    }
    if !staged.iter().any(|(_, target)| target.ends_with("ffmpeg.exe")) {
        for (new, _) in &staged {
            let _ = std::fs::remove_file(new);
        }
        return Err("the zip has no ffmpeg".into());
    }
    let mut failed = None;
    for (new, target) in &staged {
        if let Err(e) = std::fs::rename(new, target) {
            failed = Some(e.to_string());
            break;
        }
    }
    for (new, _) in &staged {
        let _ = std::fs::remove_file(new);
    }
    failed.map_or(Ok(()), Err)
}

fn update_ffmpeg() {
    if !cfg!(windows) {
        return;
    }
    let program = tool_path("ffmpeg");
    let bin = bin_dir();
    if !is_managed(&program, &bin) {
        return;
    }
    let latest = match http_client().get(FFMPEG_VERSION_URL).timeout(Duration::from_secs(20)).send().and_then(|r| r.error_for_status()).and_then(|r| r.text()) {
        Ok(t) => t.trim().to_string(),
        Err(e) => return eprintln!("FFmpeg version check failed: {e}"),
    };
    let mut cmd = command(&program);
    cmd.arg("-version");
    let installed = run_with_timeout(cmd, Duration::from_secs(20)).ok().and_then(|o| ffmpeg_version_of(&o.stdout));
    if !is_newer(&latest, installed.as_deref()) {
        return remember_check("ffmpeg");
    }
    let zip = bin.join("ffmpeg_update.zip");
    let result = download_quiet(FFMPEG_ZIP_URL, &zip).and_then(|()| replace_ffmpeg_from_zip(&zip, &bin));
    let _ = std::fs::remove_file(&zip);
    match result {
        Ok(()) => {
            remember_check("ffmpeg");
            eprintln!("FFmpeg updated in the background to {latest}");
        }
        Err(e) => eprintln!("FFmpeg update failed (will try again later): {e}"),
    }
}

impl App {
    /// Checks now and then, a minute after start-up at the earliest, and never during a download.
    pub fn watch_engines(self: &Arc<Self>) {
        let app = self.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(90));
            loop {
                if app.any_job_active() {
                    std::thread::sleep(Duration::from_secs(10 * 60));
                    continue;
                }
                if crate::engines::dep_state().is_downloading {
                    std::thread::sleep(Duration::from_secs(60));
                    continue;
                }
                if due(last_check("yt_dlp"), now(), YTDLP_EVERY) {
                    update_ytdlp();
                }
                if due(last_check("ffmpeg"), now(), FFMPEG_EVERY) {
                    update_ffmpeg();
                }
                std::thread::sleep(Duration::from_secs(3 * 3600));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn checks_are_due_after_their_interval() {
        assert!(due(0.0, 100.0, 50.0));
        assert!(!due(80.0, 100.0, 50.0));
        assert!(due(40.0, 100.0, 50.0));
        assert!(due(500.0, 100.0, 50.0), "a clock that went back");
    }

    #[test]
    fn only_the_apps_own_copy_is_managed() {
        let bin = Path::new("C:/Users/a/AppData/Local/RubyDown/bin");
        assert!(is_managed("C:/Users/a/AppData/Local/RubyDown/bin/yt-dlp.exe", bin));
        assert!(!is_managed("C:/Program Files/yt-dlp/yt-dlp.exe", bin));
        assert!(!is_managed("yt-dlp", bin));
    }

    #[test]
    fn ffmpeg_versions_are_read_and_compared() {
        assert_eq!(ffmpeg_version_of("ffmpeg version 7.1.1-essentials_build-www.gyan.dev Copyright (c)").as_deref(), Some("7.1.1"));
        assert_eq!(ffmpeg_version_of("ffmpeg version 6.1.1-3ubuntu5 Copyright").as_deref(), Some("6.1.1"));
        assert_eq!(ffmpeg_version_of("ffmpeg version N-117000-gabcdef Copyright"), None);
        assert_eq!(ffmpeg_version_of(""), None);
        assert!(is_newer("7.1.2", Some("7.1.1")));
        assert!(is_newer("8.0", Some("7.1.1")));
        assert!(!is_newer("7.1.1", Some("7.1.1")));
        assert!(!is_newer("7.0", Some("7.1.1")));
        assert!(is_newer("7.1.1", None), "unknown local build is replaced once");
        assert!(!is_newer("", Some("7.1.1")));
    }

    fn zip_with(path: &Path, files: &[(&str, &str)]) {
        let mut zip = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        for (name, body) in files {
            zip.start_file(*name, options).unwrap();
            zip.write_all(body.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
    }

    #[test]
    fn ffmpeg_is_swapped_from_a_zip_and_a_bad_zip_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path();
        std::fs::write(bin.join("ffmpeg.exe"), "old ffmpeg").unwrap();
        std::fs::write(bin.join("ffprobe.exe"), "old ffprobe").unwrap();
        let good = bin.join("good.zip");
        zip_with(&good, &[("ffmpeg-7.2-essentials/bin/ffmpeg.exe", "new ffmpeg"), ("ffmpeg-7.2-essentials/bin/ffprobe.exe", "new ffprobe"), ("ffmpeg-7.2-essentials/README.txt", "x")]);
        replace_ffmpeg_from_zip(&good, bin).unwrap();
        assert_eq!(std::fs::read_to_string(bin.join("ffmpeg.exe")).unwrap(), "new ffmpeg");
        assert_eq!(std::fs::read_to_string(bin.join("ffprobe.exe")).unwrap(), "new ffprobe");
        assert!(!bin.join("ffmpeg.exe.new").exists());

        let bad = bin.join("bad.zip");
        zip_with(&bad, &[("readme.txt", "nothing here")]);
        assert!(replace_ffmpeg_from_zip(&bad, bin).is_err());
        assert_eq!(std::fs::read_to_string(bin.join("ffmpeg.exe")).unwrap(), "new ffmpeg");
    }
}
