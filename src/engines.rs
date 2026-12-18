//! yt-dlp and ffmpeg: finding them, installing them, running them without a console window.

use crate::config::bin_dir;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::Duration;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// A command that never opens a console window on Windows.
pub fn command(program: impl AsRef<std::ffi::OsStr>) -> Command {
    #[allow(unused_mut)]
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Result of a finished process.
pub struct Output {
    pub status_ok: bool,
    pub stdout: String,
    pub stderr: String,
}

/// Runs a command, waits at most `timeout`, and returns its text output (lossy UTF-8).
/// Err("timeout") on a timeout and Err(text) when it could not start.
pub fn run_with_timeout(mut cmd: Command, timeout: Duration) -> Result<Output, String> {
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    let pid = child.id();
    let (mut out, mut err) = (child.stdout.take(), child.stderr.take());
    let read = |pipe: Option<Box<dyn std::io::Read + Send>>| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            if let Some(mut p) = pipe {
                let _ = std::io::Read::read_to_end(&mut p, &mut buf);
            }
            String::from_utf8_lossy(&buf).to_string()
        })
    };
    let t_out = read(out.take().map(|p| Box::new(p) as Box<dyn std::io::Read + Send>));
    let t_err = read(err.take().map(|p| Box::new(p) as Box<dyn std::io::Read + Send>));
    let started = std::time::Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if started.elapsed() >= timeout {
                    kill_tree(pid);
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err("timeout".into());
                }
                std::thread::sleep(Duration::from_millis(40));
            }
            Err(e) => return Err(e.to_string()),
        }
    };
    Ok(Output {
        status_ok: status.success(),
        stdout: t_out.join().unwrap_or_default(),
        stderr: t_err.join().unwrap_or_default(),
    })
}

/// Kills a process and everything it started (yt-dlp starts ffmpeg).
pub fn kill_tree(pid: u32) {
    if cfg!(windows) {
        let _ = command("taskkill").args(["/F", "/T", "/PID", &pid.to_string()]).output();
    } else {
        let _ = Command::new("kill").args(["-9", &pid.to_string()]).output();
    }
}

fn exe_name(tool: &str) -> String {
    if cfg!(windows) { format!("{tool}.exe") } else { tool.to_string() }
}

/// First match of `tool` on the PATH.
pub fn which(tool: &str) -> Option<PathBuf> {
    let name = exe_name(tool);
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).map(|d| d.join(&name)).find(|p| p.is_file())
}

/// System PATH first, then the isolated bin folder, then the folder next to the program.
/// Returns the bare name when nothing is found.
pub fn tool_path(tool: &str) -> String {
    if let Some(p) = which(tool) {
        return p.to_string_lossy().to_string();
    }
    let name = exe_name(tool);
    let isolated = bin_dir().join(&name);
    if isolated.is_file() {
        return isolated.to_string_lossy().to_string();
    }
    if let Some(dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)) {
        let bundled = dir.join("bin").join(&name);
        if bundled.is_file() {
            return bundled.to_string_lossy().to_string();
        }
    }
    tool.to_string()
}

pub fn engine_status() -> Value {
    let describe = |tool: &str| {
        let path = tool_path(tool);
        let found = path != tool;
        let source = if which(tool).is_some() {
            "מערכתי (System)"
        } else if found {
            "מבודד (RubyDown)"
        } else {
            "לא נמצא"
        };
        json!({"found": found, "path": path, "source": source})
    };
    json!({"yt_dlp": describe("yt-dlp"), "ffmpeg": describe("ffmpeg")})
}

pub fn engine_found(tool: &str) -> bool {
    tool_path(tool) != tool
}

// ---------------------------------------------------------------------------------------------
// Installing the engines in the background

#[derive(Clone, Debug)]
pub struct DepState {
    pub is_downloading: bool,
    pub step: String,
    pub percent: u32,
    pub error: Option<String>,
}

static DEP_STATE: Mutex<DepState> =
    Mutex::new(DepState { is_downloading: false, step: String::new(), percent: 0, error: None });

pub fn dep_state() -> DepState {
    DEP_STATE.lock().map(|s| s.clone()).unwrap_or(DepState {
        is_downloading: false,
        step: String::new(),
        percent: 0,
        error: None,
    })
}

fn set_dep(f: impl FnOnce(&mut DepState)) {
    if let Ok(mut s) = DEP_STATE.lock() {
        f(&mut s);
    }
}

/// reqwest is built without a crypto provider of its own: install ring once, before any client.
pub fn ensure_tls() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    #[allow(deprecated)]
    ONCE.call_once(|| {
        let _ = rustls::crypto::ring::default_provider().install_default();
    });
}

pub fn http_client() -> reqwest::blocking::Client {
    ensure_tls();
    reqwest::blocking::Client::builder()
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64)")
        .connect_timeout(Duration::from_secs(15))
        .build()
        .unwrap_or_else(|_| reqwest::blocking::Client::new())
}

/// Downloads `url` to `dest`, reporting progress between `start` and `end` percent.
pub fn download_with_progress(url: &str, dest: &Path, start: u32, end: u32, step: &str) -> Result<(), String> {
    use std::io::{Read, Write};
    let mut resp = http_client()
        .get(url)
        .timeout(Duration::from_secs(60 * 30))
        .send()
        .and_then(|r| r.error_for_status())
        .map_err(|e| e.to_string())?;
    let total = resp.content_length().unwrap_or(0);
    let temp = dest.with_extension("tmp");
    let mut file = std::fs::File::create(&temp).map_err(|e| e.to_string())?;
    let (mut done, mut buf) = (0u64, vec![0u8; 128 * 1024]);
    loop {
        let n = resp.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        done += n as u64;
        let pct = if total > 0 { start + ((done as f64 / total as f64) * (end - start) as f64) as u32 } else { start };
        set_dep(|s| {
            s.percent = pct.min(end);
            s.step = step.to_string();
        });
    }
    drop(file);
    let _ = std::fs::remove_file(dest);
    std::fs::rename(&temp, dest).map_err(|e| e.to_string())
}

/// Downloads `url` to `dest` without touching the progress the screen shows (background updates).
pub fn download_quiet(url: &str, dest: &Path) -> Result<(), String> {
    let mut resp = http_client()
        .get(url)
        .timeout(Duration::from_secs(60 * 30))
        .send()
        .and_then(|r| r.error_for_status())
        .map_err(|e| e.to_string())?;
    let temp = dest.with_extension("tmp");
    let result = std::fs::File::create(&temp)
        .map_err(|e| e.to_string())
        .and_then(|mut f| resp.copy_to(&mut f).map(|_| ()).map_err(|e| e.to_string()));
    if let Err(e) = result {
        let _ = std::fs::remove_file(&temp);
        return Err(e);
    }
    let _ = std::fs::remove_file(dest);
    std::fs::rename(&temp, dest).map_err(|e| e.to_string())
}

fn winget_install(id: &str) -> bool {
    if !cfg!(windows) {
        return false;
    }
    let Some(winget) = which("winget") else { return false };
    let mut cmd = command(winget);
    cmd.args([
        "install", "--id", id, "--silent", "--accept-package-agreements",
        "--accept-source-agreements", "--disable-interactivity",
    ]);
    run_with_timeout(cmd, Duration::from_secs(120)).map(|o| o.status_ok).unwrap_or(false)
}

#[cfg(unix)]
fn make_executable(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755));
}
#[cfg(not(unix))]
fn make_executable(_path: &Path) {}

/// Installs whatever is missing. Safe to call twice: the second call returns at once.
pub fn auto_install_missing() {
    {
        let Ok(mut s) = DEP_STATE.lock() else { return };
        if s.is_downloading {
            return;
        }
        *s = DepState { is_downloading: true, step: "בודק רכיבים...".into(), percent: 0, error: None };
    }
    let result = install_missing();
    set_dep(|s| {
        s.is_downloading = false;
        match &result {
            Ok(()) => {
                s.percent = 100;
                s.step = "ההתקנה הושלמה בהצלחה!".into();
            }
            Err(e) => {
                s.error = Some(e.clone());
                s.step = format!("שגיאה: {e}");
            }
        }
    });
    if let Err(e) = result {
        eprintln!("Error installing dependencies: {e}");
    }
}

fn install_missing() -> Result<(), String> {
    let bin = bin_dir();
    std::fs::create_dir_all(&bin).map_err(|e| e.to_string())?;

    if !engine_found("yt-dlp") {
        let mut installed = false;
        if which("winget").is_some() {
            set_dep(|s| {
                s.step = "מתקין yt-dlp (WinGet)...".into();
                s.percent = 5;
            });
            installed = winget_install("yt-dlp.yt-dlp") && engine_found("yt-dlp");
        }
        if !installed {
            let (file, asset) = if cfg!(windows) { ("yt-dlp.exe", "yt-dlp.exe") } else { ("yt-dlp", "yt-dlp") };
            set_dep(|s| {
                s.step = "מוריד מנוע yt-dlp...".into();
                s.percent = 5;
            });
            let dest = bin.join(file);
            download_with_progress(
                &format!("https://github.com/yt-dlp/yt-dlp/releases/latest/download/{asset}"),
                &dest, 5, 30, "מוריד מנוע yt-dlp...",
            )?;
            make_executable(&dest);
        }
    }

    if !engine_found("ffmpeg") {
        let mut installed = false;
        if which("winget").is_some() {
            set_dep(|s| {
                s.step = "מתקין FFmpeg (WinGet)...".into();
                s.percent = 35;
            });
            installed = winget_install("Gyan.FFmpeg") && engine_found("ffmpeg");
        }
        if !installed {
            if !cfg!(windows) {
                return Err("FFmpeg חסר. התקינו אותו עם הפקודה: sudo apt install ffmpeg".into());
            }
            install_ffmpeg_zip(&bin)?;
        }
    }
    Ok(())
}

fn install_ffmpeg_zip(bin: &Path) -> Result<(), String> {
    let temp_zip = bin.join("ffmpeg_pack.zip");
    let urls = [
        "https://www.gyan.dev/ffmpeg/builds/ffmpeg-release-essentials.zip",
        "https://github.com/yt-dlp/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-win64-gpl.zip",
    ];
    let mut downloaded = false;
    for url in urls {
        set_dep(|s| {
            s.step = "מוריד מנוע FFmpeg...".into();
            s.percent = 35;
        });
        match download_with_progress(url, &temp_zip, 35, 85, "מוריד מנוע FFmpeg...") {
            Ok(()) => {
                downloaded = true;
                break;
            }
            Err(e) => eprintln!("Failed to download from {url}: {e}"),
        }
    }
    if !downloaded {
        return Err("נכשלה הורדת FFmpeg מכל המקורות הזמינים.".into());
    }
    set_dep(|s| {
        s.step = "מחלץ רכיבי FFmpeg...".into();
        s.percent = 90;
    });
    let file = std::fs::File::open(&temp_zip).map_err(|e| e.to_string())?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| e.to_string())?;
        let name = entry.name().map(|n| n.to_string()).unwrap_or_default();
        let base = name.rsplit('/').next().unwrap_or("").to_lowercase();
        if base == "ffmpeg.exe" || base == "ffprobe.exe" {
            let mut out = std::fs::File::create(bin.join(&base)).map_err(|e| e.to_string())?;
            std::io::copy(&mut entry, &mut out).map_err(|e| e.to_string())?;
        }
    }
    let _ = std::fs::remove_file(&temp_zip);
    Ok(())
}

pub fn dependencies_json() -> Value {
    let s = dep_state();
    json!({
        "is_downloading": s.is_downloading,
        "step": s.step,
        "percent": s.percent,
        "error": s.error,
        "engines": engine_status(),
    })
}
