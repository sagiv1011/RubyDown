//! Phone access (port of src/phone.py): lets a paired phone run downloads on this computer.
//!
//! The desktop app is never exposed. A second, much smaller server with only the phone API
//! listens on a random local port, and a Cloudflare Quick Tunnel makes that port reachable
//! from outside. The tunnel address changes on every run, so it is sent, signed and
//! encrypted, to a public relay (ntfy.sh) where the phone page looks it up.
//!
//! The QR code carries one random key. From it come the relay channel name, the encryption
//! key and an API password. That password alone only lets a phone try to connect: every
//! phone also makes a secret of its own, and works only after the code shown on the computer
//! was typed into it. Codes are accepted only while the phone settings are open there.
#![allow(dead_code)]

mod api;
mod crypto;
mod tunnel;
mod urlcheck;

#[cfg(test)]
mod tests;

pub use urlcheck::is_public_url;

use crate::host::PhoneHost;
use crypto::{
    api_token as _api_token, b64url, b64url_decode, ct_eq, device_hash, load_signing_key,
    new_signing_key, public_key_text, random_bytes, signing_key_text,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Weak};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub(crate) const PHONE_PAGE_URL: &str = "https://rubydown-app.github.io/";
pub(crate) const PHONE_PAGE_ORIGIN: &str = "https://rubydown-app.github.io";
pub(crate) const RELAY_URL: &str = "https://ntfy.sh/";
pub(crate) const CLOUDFLARED_API: &str =
    "https://api.github.com/repos/cloudflare/cloudflared/releases/latest";
pub(crate) const CLOUDFLARED_PREFIX: &str =
    "https://github.com/cloudflare/cloudflared/releases/download/";
pub(crate) const REPUBLISH_SECONDS: f64 = 3.0 * 3600.0; // the relay forgets messages after 12 hours
pub(crate) const PUBLISH_RETRY_SECONDS: f64 = 60.0;
pub(crate) const KEEP_FILES_SECONDS: f64 = 6.0 * 3600.0;
pub(crate) const JOB_TIME_LIMIT_SECONDS: f64 = 2.0 * 3600.0;
pub(crate) const HOUSEKEEPING_SECONDS: f64 = 60.0;
pub(crate) const MAX_ACTIVE_JOBS: usize = 2;
pub(crate) const MEDIA_TYPES: [&str; 3] = ["video", "audio", "image"];
pub(crate) const AUDIO_QUALITIES: [&str; 3] = ["mp3_320", "mp3_192", "m4a"];
pub(crate) const MAX_PARALLEL_CHECKS: usize = 2;
pub(crate) const MAX_TRIM_SECONDS: f64 = 24.0 * 3600.0;
pub(crate) const DEVICE_HEADER: &str = "X-RubyDown-Device";
pub(crate) const MAX_DEVICES: usize = 10;
pub(crate) const CODE_DIGITS: usize = 6;
pub(crate) const MAX_CODE_TRIES: u64 = 5; // then a new code and a pause, so it cannot be guessed
pub(crate) const CODE_PAUSE_SECONDS: f64 = 60.0;
pub(crate) const PAIRING_WINDOW_SECONDS: f64 = 90.0; // how long after the settings were last on screen
pub(crate) const PHONE_WAITING_SECONDS: f64 = 15.0; // the code is shown this long after a phone asked
pub(crate) const SAVE_SEEN_SECONDS: i64 = 10 * 60;

pub(crate) fn now() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

pub(crate) fn device_secret_ok(secret: &str) -> bool {
    secret.len() == 43 && secret.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
}

fn new_pair_code() -> String {
    format!("{:0width$}", rand::random_range(0..10u32.pow(CODE_DIGITS as u32)), width = CODE_DIGITS)
}

/// Python's `str.isprintable` for one character, as far as std can tell.
fn is_printable(c: char) -> bool {
    if c == ' ' {
        return true;
    }
    let u = c as u32;
    !(c.is_control()
        || c.is_whitespace()
        || matches!(u, 0xAD | 0x600..=0x605 | 0x61C | 0x6DD | 0x70F | 0x8E2 | 0x180E | 0x200B..=0x200F
            | 0x2028..=0x202F | 0x205F..=0x2064 | 0x2066..=0x206F | 0xFEFF | 0xFFF9..=0xFFFB
            | 0xD800..=0xDFFF | 0xE000..=0xF8FF | 0xE0001 | 0xE0020..=0xE007F | 0xF0000..)
        || u == 0x3000)
}

pub(crate) fn clean_name(text: &str) -> String {
    let filtered: String = text.chars().filter(|c| is_printable(*c)).collect();
    filtered.trim().chars().take(40).collect()
}

/// Sleeps that can be cut short, and a flag that says "stop".
pub(crate) struct Stop {
    flag: Mutex<bool>,
    cv: Condvar,
}

impl Stop {
    fn new() -> Arc<Stop> {
        Arc::new(Stop { flag: Mutex::new(false), cv: Condvar::new() })
    }
    pub(crate) fn is_set(&self) -> bool {
        *self.flag.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn set(&self) {
        *self.flag.lock().unwrap_or_else(|e| e.into_inner()) = true;
        self.cv.notify_all();
    }
    /// Waits up to `seconds`; true if stop was set.
    pub(crate) fn wait(&self, seconds: f64) -> bool {
        let guard = self.flag.lock().unwrap_or_else(|e| e.into_inner());
        let (guard, _) = self
            .cv
            .wait_timeout_while(guard, Duration::from_secs_f64(seconds.max(0.0)), |set| !*set)
            .unwrap_or_else(|e| e.into_inner());
        *guard
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Device {
    pub id: String,
    pub hash: String,
    pub name: String,
    pub added: i64,
    pub seen: i64,
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct Settings {
    pub enabled: bool,
    pub key: String,
    pub devices: Vec<Device>,
    pub sign_key: String,
}

pub(crate) struct State {
    pub settings: Settings,
    pub jobs: HashMap<String, String>,   // job_id -> token that allows saving its file
    pub owners: HashMap<String, String>, // job_id -> id of the phone that started it
    pub started: HashMap<String, (f64, PathBuf)>, // job_id -> (start time, its folder)
    pub pair_code: String,
    pub wrong_codes: u64, // since the last phone connected
    pub paused_until: f64,
    pub pairing_until: f64,
    pub phone_waiting_until: f64,
    pub state: String, // off, preparing, connecting, ready, error
    pub error: Option<String>,
    pub public_url: Option<String>,
    pub publish_at: f64,
    pub stop: Option<Arc<Stop>>,
}

impl State {
    pub(crate) fn key(&self) -> Vec<u8> {
        b64url_decode(&self.settings.key).unwrap_or_default()
    }
    fn forget_attempts(&mut self) {
        self.pair_code = new_pair_code();
        self.wrong_codes = 0;
        self.paused_until = 0.0;
        self.phone_waiting_until = 0.0;
    }
    fn approved(&self, hashed: &str) -> Option<usize> {
        self.settings.devices.iter().position(|d| ct_eq(d.hash.as_bytes(), hashed.as_bytes()))
    }
}

pub struct PhoneService {
    pub(crate) host: Arc<dyn PhoneHost>,
    pub(crate) settings_file: PathBuf,
    pub(crate) bin_dir: PathBuf,
    pub(crate) files_dir: PathBuf,
    pub(crate) st: Mutex<State>,
    pub(crate) checks: AtomicUsize,
    pub(crate) public_check: fn(&str) -> bool,
    pub(crate) keep_files_seconds: AtomicI64,
    me: Weak<PhoneService>,
    thread: Mutex<Option<std::thread::JoinHandle<()>>>,
}

fn load_settings(path: &Path) -> (Settings, bool) {
    let parsed = (|| -> Option<(bool, String, Vec<Device>, Option<String>)> {
        let data: Value = serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()?;
        let key = data.get("key")?.as_str()?.to_string();
        if b64url_decode(&key)?.len() != 32 {
            return None;
        }
        let devices = data
            .get("devices")
            .and_then(Value::as_array)
            .map(|list| list.iter().filter_map(parse_device).collect())
            .unwrap_or_default();
        let enabled = data.get("enabled").is_some_and(|v| match v {
            Value::Bool(b) => *b,
            Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0),
            Value::String(s) => !s.is_empty(),
            Value::Null => false,
            _ => true,
        });
        let sign = data.get("sign_key").and_then(Value::as_str).map(str::to_string);
        Some((enabled, key, devices, sign))
    })();
    match parsed {
        Some((enabled, key, devices, sign)) => {
            let valid = sign.as_deref().filter(|s| load_signing_key(s).is_some());
            let fresh = valid.is_none();
            let sign_key = valid.map(str::to_string).unwrap_or_else(fresh_sign_key);
            (Settings { enabled, key, devices, sign_key }, fresh)
        }
        None => (
            Settings {
                enabled: false,
                key: b64url(&random_bytes::<32>()),
                devices: Vec::new(),
                sign_key: fresh_sign_key(),
            },
            true,
        ),
    }
}

fn fresh_sign_key() -> String {
    signing_key_text(&new_signing_key()).unwrap_or_default()
}

fn parse_device(v: &Value) -> Option<Device> {
    let num = |k: &str| v.get(k).and_then(|n| n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)));
    let text = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
    Some(Device {
        id: text("id")?,
        hash: text("hash")?,
        name: text("name")?,
        added: num("added")?,
        seen: num("seen")?,
    })
}

impl PhoneService {
    pub fn new(host: Arc<dyn PhoneHost>) -> Arc<PhoneService> {
        Self::with_checker(host, is_public_url)
    }

    pub(crate) fn with_checker(
        host: Arc<dyn PhoneHost>,
        public_check: fn(&str) -> bool,
    ) -> Arc<PhoneService> {
        let settings_file = host.data_dir().join("phone.json");
        let bin_dir = host.bin_dir();
        let files_dir = bin_dir.parent().map(Path::to_path_buf).unwrap_or_default().join("phone-downloads");
        let (settings, fresh_sign) = load_settings(&settings_file);
        let service = Arc::new_cyclic(|me| PhoneService {
            host,
            settings_file,
            bin_dir,
            files_dir,
            st: Mutex::new(State {
                settings,
                jobs: HashMap::new(),
                owners: HashMap::new(),
                started: HashMap::new(),
                pair_code: new_pair_code(),
                wrong_codes: 0,
                paused_until: 0.0,
                pairing_until: 0.0,
                phone_waiting_until: 0.0,
                state: "off".into(),
                error: None,
                public_url: None,
                publish_at: 0.0,
                stop: None,
            }),
            checks: AtomicUsize::new(0),
            public_check,
            keep_files_seconds: AtomicI64::new(KEEP_FILES_SECONDS as i64),
            me: me.clone(),
            thread: Mutex::new(None),
        });
        if fresh_sign && service.settings_file.exists() {
            let st = service.lock();
            service.save_settings(&st);
        }
        service
    }

    pub(crate) fn lock(&self) -> MutexGuard<'_, State> {
        self.st.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn save_settings(&self, st: &State) {
        let Ok(text) = serde_json::to_string(&st.settings) else { return };
        let tmp = self.settings_file.with_extension("json.tmp");
        let written = std::fs::write(&tmp, text).and_then(|_| std::fs::rename(&tmp, &self.settings_file));
        if let Err(e) = written {
            eprintln!("Phone access: could not save settings: {e}");
        }
    }

    pub(crate) fn key(&self) -> Vec<u8> {
        self.lock().key()
    }

    pub(crate) fn api_token(&self) -> String {
        _api_token(&self.key())
    }

    fn enabled(&self) -> bool {
        self.lock().settings.enabled
    }

    /// Disconnects every paired phone, stops its downloads and deletes their files.
    pub fn new_code(&self) {
        {
            let mut st = self.lock();
            st.settings.key = b64url(&random_bytes::<32>());
            st.settings.sign_key = fresh_sign_key();
            st.settings.devices.clear();
            self.save_settings(&st);
            st.forget_attempts();
            st.publish_at = 0.0;
        }
        self.cancel_all();
        {
            let mut st = self.lock();
            st.jobs.clear();
            st.owners.clear();
            st.started.clear();
        }
        let _ = std::fs::remove_dir_all(&self.files_dir);
    }

    // ----- which phones may use this computer -----

    /// Called while the phone settings are on screen: a phone may connect with the code.
    pub fn open_pairing(&self) {
        let mut st = self.lock();
        if now() > st.pairing_until {
            st.pair_code = new_pair_code(); // each opening of the settings shows a new one
        }
        st.pairing_until = now() + PAIRING_WINDOW_SECONDS;
    }

    /// The id of the approved phone that holds this secret, or None.
    pub(crate) fn device_for(&self, secret: Option<&str>) -> Option<String> {
        let secret = secret.filter(|s| device_secret_ok(s))?;
        let wanted = device_hash(secret);
        let mut st = self.lock();
        let index = st.approved(&wanted)?;
        let t = now() as i64;
        if t - st.settings.devices[index].seen > SAVE_SEEN_SECONDS {
            st.settings.devices[index].seen = t;
            self.save_settings(&st);
        }
        Some(st.settings.devices[index].id.clone())
    }

    /// Adds the phone if it sends the code that is on the computer's screen.
    pub(crate) fn connect_phone(&self, secret: &str, code: Option<&str>, name: Option<&str>) -> &'static str {
        let hashed = device_hash(secret);
        let mut st = self.lock();
        if st.approved(&hashed).is_some() {
            return "approved";
        }
        let t = now();
        if t > st.pairing_until {
            return "closed";
        }
        if st.settings.devices.len() >= MAX_DEVICES {
            return "full";
        }
        st.phone_waiting_until = t + PHONE_WAITING_SECONDS; // show the code on screen
        if t < st.paused_until {
            return "wait";
        }
        let Some(code) = code.filter(|c| !c.is_empty()) else { return "code_needed" };
        if !ct_eq(code.as_bytes(), st.pair_code.as_bytes()) {
            st.wrong_codes += 1;
            if st.wrong_codes % MAX_CODE_TRIES != 0 {
                return "wrong";
            }
            st.pair_code = new_pair_code();
            st.paused_until = t + CODE_PAUSE_SECONDS;
            return "wait";
        }
        let name = clean_name(name.unwrap_or(""));
        st.settings.devices.push(Device {
            id: hex::encode(random_bytes::<8>()),
            hash: hashed,
            name: if name.is_empty() { "Phone".into() } else { name },
            added: t as i64,
            seen: t as i64,
        });
        self.save_settings(&st);
        st.forget_attempts(); // a code works once
        "approved"
    }

    pub fn rename_device(&self, device_id: &str, name: Option<&str>) {
        let name = clean_name(name.unwrap_or(""));
        let mut st = self.lock();
        let mut changed = false;
        for device in st.settings.devices.iter_mut() {
            if !name.is_empty() && device.id == device_id {
                device.name = name.clone();
                changed = true;
            }
        }
        if changed {
            self.save_settings(&st);
        }
    }

    /// Disconnects one phone, stops its downloads and cuts the links to its files.
    pub fn remove_device(&self, device_id: &str) {
        let theirs: Vec<String> = {
            let mut st = self.lock();
            st.settings.devices.retain(|d| d.id != device_id);
            self.save_settings(&st);
            st.owners.iter().filter(|(_, o)| o.as_str() == device_id).map(|(j, _)| j.clone()).collect()
        };
        for job_id in &theirs {
            if self.is_active(job_id) {
                self.host.cancel_job(job_id);
            }
        }
        let mut st = self.lock();
        for job_id in &theirs {
            st.jobs.remove(job_id);
            st.owners.remove(job_id);
        }
    }

    pub(crate) fn is_active(&self, job_id: &str) -> bool {
        self.host.get_job(job_id).is_some_and(|j| j.is_active())
    }

    fn cancel_all(&self) {
        let ids: Vec<String> = self.lock().jobs.keys().cloned().collect();
        for job_id in ids {
            if self.is_active(&job_id) {
                self.host.cancel_job(&job_id);
            }
        }
    }

    /// Stops downloads that run too long and deletes old files.
    pub(crate) fn housekeeping(&self) {
        let started: Vec<(String, f64)> =
            self.lock().started.iter().map(|(j, (t, _))| (j.clone(), *t)).collect();
        for (job_id, t) in started {
            if now() - t > JOB_TIME_LIMIT_SECONDS && self.is_active(&job_id) {
                self.host.cancel_job(&job_id);
            }
        }
        self.remove_old_files();
    }

    /// Files made for the phone are temporary copies.
    pub fn remove_old_files(&self) {
        let Ok(entries) = std::fs::read_dir(&self.files_dir) else { return };
        let started: Vec<(String, PathBuf)> =
            self.lock().started.iter().map(|(j, (_, f))| (j.clone(), f.clone())).collect();
        let in_use: Vec<PathBuf> =
            started.into_iter().filter(|(j, _)| self.is_active(j)).map(|(_, f)| f).collect();
        for entry in entries.flatten() {
            let folder = entry.path();
            if in_use.contains(&folder) {
                continue;
            }
            let age = entry
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|m| SystemTime::now().duration_since(m).ok().map(|d| d.as_secs_f64()));
            if age.is_some_and(|a| a > self.keep_files_seconds.load(Ordering::Relaxed) as f64) {
                let _ = std::fs::remove_dir_all(&folder);
            }
        }
    }

    /// The same object Python's status() returned (without 'success').
    pub fn status(&self) -> Value {
        let st = self.lock();
        let mut result = json!({
            "enabled": st.settings.enabled,
            "state": st.state,
            "error": st.error,
        });
        if st.settings.enabled {
            if let Some(signing) = load_signing_key(&st.settings.sign_key) {
                let link = format!("{PHONE_PAGE_URL}#{}.{}", st.settings.key, public_key_text(&signing));
                result["qr_svg"] = Value::String(qr_svg(&link).unwrap_or_default());
                result["link"] = Value::String(link);
            }
            result["pair_code"] =
                Value::String(if now() < st.phone_waiting_until { st.pair_code.clone() } else { String::new() });
            result["wrong_codes"] = json!(st.wrong_codes);
            result["devices"] = Value::Array(
                st.settings
                    .devices
                    .iter()
                    .map(|d| json!({"id": d.id, "name": d.name, "added": d.added, "seen": d.seen}))
                    .collect(),
            );
        }
        result
    }

    // ----- start / stop -----

    pub fn set_enabled(&self, enabled: bool) {
        {
            let mut st = self.lock();
            st.settings.enabled = enabled;
            self.save_settings(&st);
        }
        if enabled {
            self.start();
        } else {
            self.stop();
        }
    }

    pub fn start_if_enabled(&self) {
        if self.enabled() {
            self.start();
        }
    }

    fn start(&self) {
        let Some(me) = self.me.upgrade() else { return };
        let stop = {
            let mut st = self.lock();
            if st.stop.as_ref().is_some_and(|s| !s.is_set()) {
                return;
            }
            let stop = Stop::new();
            st.stop = Some(stop.clone());
            st.state = "preparing".into();
            st.error = None;
            stop
        };
        let handle = std::thread::Builder::new()
            .name("phone-access".into())
            .spawn(move || me.run(stop));
        match handle {
            Ok(h) => *self.thread.lock().unwrap_or_else(|e| e.into_inner()) = Some(h),
            Err(e) => {
                let mut st = self.lock();
                st.state = "error".into();
                st.error = Some(e.to_string());
            }
        }
    }

    fn stop(&self) {
        {
            let mut st = self.lock();
            if let Some(stop) = &st.stop {
                stop.set();
            }
            st.state = "off".into();
            st.error = None;
            st.public_url = None;
            st.pairing_until = 0.0;
        }
        self.cancel_all();
    }

    /// Stops the tunnel and the server (the app is closing). Does not change the saved setting.
    pub fn shutdown(&self) {
        self.stop();
        let handle = self.thread.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(handle) = handle {
            for _ in 0..100 {
                if handle.is_finished() {
                    let _ = handle.join();
                    return;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }

    pub(crate) fn set_state(&self, stop: &Stop, state: &str, error: Option<String>) {
        let mut st = self.lock();
        if !stop.is_set() {
            st.state = state.into();
            st.error = error;
        }
    }

    fn run(self: Arc<Self>, stop: Arc<Stop>) {
        let runtime = match tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
        {
            Ok(rt) => rt,
            Err(e) => return self.start_failed(&stop, e.to_string()),
        };
        let listener = match std::net::TcpListener::bind(("127.0.0.1", 0))
            .and_then(|l| l.set_nonblocking(true).map(|_| l))
        {
            Ok(l) => l,
            Err(e) => return self.start_failed(&stop, e.to_string()),
        };
        let port = match listener.local_addr() {
            Ok(a) => a.port(),
            Err(e) => return self.start_failed(&stop, e.to_string()),
        };
        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        let router = api::router(self.clone());
        runtime.spawn(async move {
            if let Ok(listener) = tokio::net::TcpListener::from_std(listener) {
                let _ = axum::serve(listener, router)
                    .with_graceful_shutdown(async {
                        let _ = shutdown_rx.await;
                    })
                    .await;
            }
        });

        let mut delay = 5.0_f64;
        while !stop.is_set() {
            self.set_state(&stop, "preparing", None);
            self.remove_old_files();
            let outcome = match self.ensure_cloudflared() {
                Ok(exe) => {
                    if stop.is_set() {
                        break;
                    }
                    self.set_state(&stop, "connecting", None);
                    match self.run_tunnel(&stop, &exe, port) {
                        Ok(connected) => {
                            if connected {
                                delay = 5.0;
                            }
                            if !stop.is_set() {
                                self.set_state(&stop, "error", Some("disconnected".into()));
                            }
                            Ok(())
                        }
                        Err(e) => Err(e),
                    }
                }
                Err(e) => Err(e),
            };
            if let Err(e) = outcome {
                eprintln!("Phone access error: {e}");
                self.set_state(&stop, "error", Some(e));
            }
            stop.wait(delay);
            delay = (delay * 2.0).min(300.0);
        }
        let _ = shutdown_tx.send(());
        runtime.shutdown_timeout(Duration::from_secs(2));
    }

    fn start_failed(&self, stop: &Stop, error: String) {
        eprintln!("Phone access could not start: {error}");
        self.set_state(stop, "error", Some(error));
    }
}

/// An inline SVG of the QR code (error correction M, quiet zone of 3 modules, black on white),
/// without width and height so the page can size it.
fn qr_svg(text: &str) -> Option<String> {
    use qrcode::{Color, EcLevel, QrCode};
    use std::fmt::Write;
    let code = QrCode::with_error_correction_level(text.as_bytes(), EcLevel::M).ok()?;
    let n = code.width();
    let border = 3;
    let size = n + 2 * border;
    let colors = code.to_colors();
    let mut path = String::new();
    for y in 0..n {
        let mut x = 0;
        while x < n {
            if colors[y * n + x] == Color::Dark {
                let start = x;
                while x < n && colors[y * n + x] == Color::Dark {
                    x += 1;
                }
                let _ = write!(path, "M{} {}h{}v1h-{}z", start + border, y + border, x - start, x - start);
            } else {
                x += 1;
            }
        }
    }
    Some(format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {size} {size}\" shape-rendering=\"crispEdges\">\
         <path fill=\"#fff\" d=\"M0 0h{size}v{size}H0z\"/><path fill=\"#000\" d=\"{path}\"/></svg>"
    ))
}
