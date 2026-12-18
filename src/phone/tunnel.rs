//! The Cloudflare Quick Tunnel: finding or downloading cloudflared, running it, and
//! announcing its address on the relay.

use super::crypto::{load_signing_key, relay_topic, seal_address};
use super::{
    CLOUDFLARED_API, CLOUDFLARED_PREFIX, HOUSEKEEPING_SECONDS, PUBLISH_RETRY_SECONDS, PhoneService,
    REPUBLISH_SECONDS, RELAY_URL, Stop, now,
};
use regex::Regex;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

/// Hands the idle memory of the tunnel program back to Windows (it is loaded again when used).
fn trim_child(child: &Child) {
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        // SAFETY: the handle belongs to a child we still own.
        unsafe {
            windows_sys::Win32::System::ProcessStatus::K32EmptyWorkingSet(child.as_raw_handle() as _);
        }
    }
    #[cfg(not(windows))]
    let _ = child;
}
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

#[cfg(windows)]
const CLOUDFLARED_ASSET: &str = "cloudflared-windows-amd64.exe";
#[cfg(windows)]
const CLOUDFLARED_NAME: &str = "cloudflared.exe";
#[cfg(all(not(windows), any(target_arch = "aarch64", target_arch = "arm")))]
const CLOUDFLARED_ASSET: &str = "cloudflared-linux-arm64";
#[cfg(all(not(windows), not(any(target_arch = "aarch64", target_arch = "arm"))))]
const CLOUDFLARED_ASSET: &str = "cloudflared-linux-amd64";
#[cfg(not(windows))]
const CLOUDFLARED_NAME: &str = "cloudflared";

fn tunnel_url_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"https://([a-z0-9-]+)\.trycloudflare\.com").expect("static regex"))
}

/// What the tunnel program said on its error output.
#[derive(Default)]
pub(super) struct Found {
    pub url: Option<String>,
    pub registered: bool,
    pub refused: Option<&'static str>,
}

pub(super) fn parse_line(line: &str, found: &mut Found) {
    // an address starting with "api." is Cloudflare's own service, not our tunnel
    for caps in tunnel_url_re().captures_iter(line) {
        if !caps[1].starts_with("api.") && &caps[1] != "api" {
            found.url = Some(caps[0].to_string());
        }
    }
    if line.contains("Registered tunnel connection") {
        found.registered = true;
    }
    if line.contains("failed to request quick Tunnel") {
        // "lookup" means the name did not resolve: usually an ad blocking DNS
        found.refused = Some(if line.contains("lookup ") { "blocked" } else { "refused" });
    }
}

fn which(name: &str) -> Option<PathBuf> {
    let paths = std::env::var_os("PATH")?;
    std::env::split_paths(&paths).map(|dir| dir.join(name)).find(|p| p.is_file())
}

/// Closing the handle kills the tunnel, even if the app is killed and cannot clean up (Windows).
#[cfg(windows)]
struct JobGuard(windows_sys::Win32::Foundation::HANDLE);

#[cfg(windows)]
unsafe impl Send for JobGuard {}

#[cfg(windows)]
impl JobGuard {
    fn attach(child: &Child) -> Option<JobGuard> {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
            SetInformationJobObject,
        };
        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job.is_null() {
                return None;
            }
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let ok = SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const _,
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            );
            if ok == 0 || AssignProcessToJobObject(job, child.as_raw_handle() as _) == 0 {
                CloseHandle(job);
                return None;
            }
            Some(JobGuard(job))
        }
    }
}

#[cfg(windows)]
impl Drop for JobGuard {
    fn drop(&mut self) {
        unsafe {
            windows_sys::Win32::Foundation::CloseHandle(self.0);
        }
    }
}

#[cfg(not(windows))]
struct JobGuard;

#[cfg(not(windows))]
impl JobGuard {
    fn attach(_child: &Child) -> Option<JobGuard> {
        None
    }
}

impl PhoneService {
    pub(crate) fn ensure_cloudflared(&self) -> Result<PathBuf, String> {
        let target = self.bin_dir.join(CLOUDFLARED_NAME);
        if target.exists() {
            return Ok(target);
        }
        if let Some(found) = which(CLOUDFLARED_NAME) {
            return Ok(found);
        }
        crate::engines::ensure_tls();
        let client = reqwest::blocking::Client::builder()
            .user_agent("RubyDown")
            .timeout(Duration::from_secs(15))
            .build()
            .map_err(|e| e.to_string())?;
        let release: Value = client
            .get(CLOUDFLARED_API)
            .send()
            .and_then(|r| r.error_for_status())
            .and_then(|r| r.json())
            .map_err(|e| e.to_string())?;
        let missing = || "לא נמצא רכיב החיבור להורדה".to_string();
        let asset = release
            .get("assets")
            .and_then(Value::as_array)
            .and_then(|list| {
                list.iter().find(|a| {
                    a.get("name").and_then(Value::as_str) == Some(CLOUDFLARED_ASSET)
                        && a.get("browser_download_url")
                            .and_then(Value::as_str)
                            .is_some_and(|u| u.starts_with(CLOUDFLARED_PREFIX))
                        && a.get("digest")
                            .and_then(Value::as_str)
                            .is_some_and(|d| d.starts_with("sha256:"))
                })
            })
            .ok_or_else(missing)?;
        let download_url = asset["browser_download_url"].as_str().ok_or_else(missing)?.to_string();
        let digest = asset["digest"].as_str().ok_or_else(missing)?;
        let wanted = digest.split_once(':').map_or("", |(_, h)| h).to_ascii_lowercase();

        std::fs::create_dir_all(&self.bin_dir).map_err(|e| e.to_string())?;
        let temp = target.with_extension("tmp");
        let result = self.download_checked(&download_url, &temp, &wanted);
        if let Err(e) = result {
            let _ = std::fs::remove_file(&temp);
            return Err(e);
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&temp, std::fs::Permissions::from_mode(0o755));
        }
        std::fs::rename(&temp, &target).map_err(|e| e.to_string())?;
        Ok(target)
    }

    pub(super) fn download_checked(&self, url: &str, temp: &Path, wanted_sha256: &str) -> Result<(), String> {
        crate::engines::ensure_tls();
        let client = reqwest::blocking::Client::builder()
            .user_agent("RubyDown")
            .connect_timeout(Duration::from_secs(15))
            .timeout(Duration::from_secs(900))
            .build()
            .map_err(|e| e.to_string())?;
        let mut response = client
            .get(url)
            .send()
            .and_then(|r| r.error_for_status())
            .map_err(|e| e.to_string())?;
        let mut file = std::fs::File::create(temp).map_err(|e| e.to_string())?;
        let mut hasher = Sha256::new();
        let mut buf = vec![0u8; 131072];
        loop {
            let n = response.read(&mut buf).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
            file.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        }
        drop(file);
        if hex::encode(hasher.finalize()) != wanted_sha256 {
            return Err("רכיב החיבור שהורד פגום".into());
        }
        Ok(())
    }

    /// Runs the tunnel until it exits or phone access is turned off. Ok(true) if it connected.
    pub(crate) fn run_tunnel(&self, stop: &Stop, exe: &Path, port: u16) -> Result<bool, String> {
        // Our own config file: a user's own cloudflared settings would break a quick tunnel
        let config = self.settings_file.with_file_name("cloudflared.yml");
        std::fs::write(&config, "no-autoupdate: true\n").map_err(|e| e.to_string())?;
        let mut command = Command::new(exe);
        command
            .arg("tunnel")
            .arg("--config")
            .arg(&config)
            .arg("--no-autoupdate")
            .arg("--url")
            .arg(format!("http://127.0.0.1:{port}"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        let mut child = command.spawn().map_err(|e| e.to_string())?;
        let _job = JobGuard::attach(&child);
        let found = Arc::new(Mutex::new(Found::default()));
        let reader = child.stderr.take().map(|stderr| {
            let found = found.clone();
            std::thread::spawn(move || {
                // must be drained, or the tunnel blocks
                let mut lines = BufReader::new(stderr);
                let mut raw = Vec::new();
                loop {
                    raw.clear();
                    match lines.read_until(b'\n', &mut raw) {
                        Ok(0) | Err(_) => break,
                        Ok(_) => {
                            let line = String::from_utf8_lossy(&raw);
                            parse_line(&line, &mut found.lock().unwrap_or_else(|e| e.into_inner()));
                        }
                    }
                }
            })
        });

        let mut connected = false;
        let started = now();
        let mut clean_at = started + HOUSEKEEPING_SECONDS;
        let mut trim_at = started + 10.0;
        while !stop.is_set() && matches!(child.try_wait(), Ok(None)) {
            if now() >= clean_at {
                self.housekeeping();
                clean_at = now() + HOUSEKEEPING_SECONDS;
            }
            if !connected {
                let f = found.lock().unwrap_or_else(|e| e.into_inner());
                if let (Some(url), true) = (&f.url, f.registered) {
                    connected = true;
                    let mut st = self.lock();
                    st.public_url = Some(url.clone());
                    st.publish_at = 0.0;
                }
            }
            if connected && now() >= self.lock().publish_at {
                self.publish(stop);
            }
            if !connected && now() - started > 60.0 {
                break;
            }
            if now() >= trim_at {
                trim_child(&child);
                trim_at = now() + 5.0;
            }
            stop.wait(1.0);
        }
        if matches!(child.try_wait(), Ok(None)) {
            let _ = child.kill();
        }
        let _ = child.wait();
        drop(_job);
        if let Some(reader) = reader {
            // ends when the pipe closes with the process; never wait for it more than 2 seconds
            for _ in 0..20 {
                if reader.is_finished() {
                    let _ = reader.join();
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
        let refused = found.lock().unwrap_or_else(|e| e.into_inner()).refused;
        if let (false, Some(reason), false) = (connected, refused, stop.is_set()) {
            return Err(reason.to_string());
        }
        Ok(connected)
    }

    pub(crate) fn publish(&self, stop: &Stop) {
        let (key, url, signing_key) = {
            let st = self.lock();
            (st.key(), st.public_url.clone(), load_signing_key(&st.settings.sign_key))
        };
        let (Some(url), Some(signing_key)) = (url, signing_key) else { return };
        let Some(sealed) = seal_address(&key, &signing_key, &url) else { return };
        crate::engines::ensure_tls();
        let sent = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(15))
            .build()
            .and_then(|c| c.post(format!("{RELAY_URL}{}", relay_topic(&key))).body(sealed).send())
            .and_then(|r| r.error_for_status());
        match sent {
            Ok(_) => {
                {
                    let mut st = self.lock();
                    if key == st.key() {
                        // not replaced by "new code" meanwhile
                        st.publish_at = now() + REPUBLISH_SECONDS;
                    }
                }
                self.set_state(stop, "ready", None);
            }
            Err(e) => {
                eprintln!("Could not publish the phone address: {}", e.without_url());
                self.lock().publish_at = now() + PUBLISH_RETRY_SECONDS;
                self.set_state(stop, "error", Some("relay".into()));
            }
        }
    }
}
