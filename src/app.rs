//! The shared state of the running program.

use crate::config::{APP_VERSION, Config};
use crate::host::{JobView, PhoneHost};
use crate::phone::PhoneService;
use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

/// Things the web server asks the native window / tray / hotkey side to do.
#[derive(Debug, Clone)]
pub enum UiCommand {
    Show,
    Quit,
    /// Mark the tray icon while a newer version exists (None removes the mark).
    TrayUpdate(Option<String>),
    /// Register (or drop) the global hotkey.
    Hotkey { enabled: bool, text: String },
}

pub struct Job {
    pub view: JobView,
    pub pid: Option<u32>,
}

#[derive(Clone, Debug, Default)]
pub struct UpdateState {
    pub status: String, // idle, downloading, installing, error
    pub percent: u32,
    pub error: Option<String>,
}

pub struct App {
    pub config: Mutex<Config>,
    pub jobs: Mutex<HashMap<String, Job>>,
    pub update: Mutex<UpdateState>,
    pub update_check: Mutex<(f64, Option<Value>)>,
    /// A link from the hotkey that the open page has not picked up yet.
    pub pending_url: Mutex<Option<String>>,
    pub phone: OnceLock<Arc<PhoneService>>,
    pub ui: OnceLock<Box<dyn Fn(UiCommand) + Send + Sync>>,
}

impl App {
    pub fn new() -> Arc<App> {
        let app = Arc::new(App {
            config: Mutex::new(Config::load()),
            jobs: Mutex::new(HashMap::new()),
            update: Mutex::new(UpdateState { status: "idle".into(), ..Default::default() }),
            update_check: Mutex::new((0.0, None)),
            pending_url: Mutex::new(None),
            phone: OnceLock::new(),
            ui: OnceLock::new(),
        });
        let phone = PhoneService::new(app.clone());
        let _ = app.phone.set(phone);
        app
    }

    pub fn cfg(&self) -> Config {
        self.config.lock().map(|c| c.clone()).unwrap_or_default()
    }

    pub fn lang(&self) -> String {
        self.cfg().language
    }

    pub fn ui(&self, command: UiCommand) {
        if let Some(send) = self.ui.get() {
            send(command);
        }
    }

    pub fn phone(&self) -> &Arc<PhoneService> {
        self.phone.get().expect("phone service is created in App::new")
    }

    /// Start-up work: folders, autostart, phone, missing engines.
    pub fn init(self: &Arc<Self>) {
        let cfg = self.cfg();
        crate::config::ensure_default_subfolders(&cfg.download_dir(), &cfg.language);
        if cfg.hotkey_enabled && cfg.autostart_enabled {
            crate::config::set_autostart(true);
        }
        let phone = self.phone().clone();
        phone.remove_old_files();
        phone.start_if_enabled();
        if !crate::engines::engine_found("yt-dlp") || !crate::engines::engine_found("ffmpeg") {
            println!("Missing dependencies detected on startup, starting background auto-downloader...");
            std::thread::spawn(crate::engines::auto_install_missing);
        }
    }

    /// Stops what runs in the background, then ends the process.
    pub fn quit(&self) -> ! {
        if let Some(p) = self.phone.get() {
            p.shutdown();
        }
        crate::ui::close_window();
        std::process::exit(0);
    }
}

impl PhoneHost for App {
    fn start_job(&self, params: Value) -> String {
        // The job needs an Arc<App>, which a phone request does not have: see jobs::spawn_job
        crate::jobs::spawn_job_global(params)
    }
    fn get_job(&self, job_id: &str) -> Option<JobView> {
        self.job_view(job_id)
    }
    fn cancel_job(&self, job_id: &str) {
        self.cancel(job_id);
    }
    fn inspect(&self, url: &str) -> Result<Value, String> {
        crate::ytdlp::inspect_for_phone(url, &self.lang())
    }
    fn search(&self, query: &str, offset: usize) -> Result<Vec<Value>, String> {
        crate::ytdlp::search_youtube(query, offset, &self.lang())
    }
    fn image_size(&self, url: &str) -> Option<u64> {
        crate::ytdlp::image_size_for_phone(url)
    }
    fn app_version(&self) -> String {
        APP_VERSION.to_string()
    }
    fn data_dir(&self) -> PathBuf {
        crate::config::appdata_dir()
    }
    fn bin_dir(&self) -> PathBuf {
        crate::config::bin_dir()
    }
}
