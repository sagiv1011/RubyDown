//! The interface between the core app and the phone service.
//! The phone module knows nothing about downloads or yt-dlp: it only uses this trait.

use serde_json::Value;

/// A snapshot of a download job (what `/api/progress` returns, without the process handle).
#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct JobView {
    pub status: String, // starting, downloading, processing, completed, error, cancelled
    pub progress: f64,
    pub speed: String,
    pub eta: String,
    pub message: String,
    pub filename: String,
    pub dest_folder: String,
    pub error: Option<String>,
}

impl JobView {
    pub fn is_active(&self) -> bool {
        matches!(self.status.as_str(), "starting" | "downloading" | "processing")
    }
}

/// What the phone service needs from the rest of the app.
pub trait PhoneHost: Send + Sync + 'static {
    /// Starts a download in the background. `params` has the same keys as POST /api/download
    /// (url, media_type, quality, custom_dir, phone_compatible, trim_enabled, start_time, end_time).
    fn start_job(&self, params: Value) -> String;
    fn get_job(&self, job_id: &str) -> Option<JobView>;
    fn cancel_job(&self, job_id: &str);
    /// Details of a link for the phone. `Err` carries a message that is safe to show.
    /// Ok value: {title, duration, thumbnail, youtube_id, heights, sizes, has_video, limited}.
    fn inspect(&self, url: &str) -> Result<Value, String>;
    /// YouTube results for text that is not a link: [{id, title, channel, duration, thumbnail, url}].
    fn search(&self, _query: &str, _offset: usize) -> Result<Vec<Value>, String> {
        Err("search is not available".into())
    }
    /// Bytes of the PNG the phone would get for "image", measured on demand.
    fn image_size(&self, url: &str) -> Option<u64>;
    fn app_version(&self) -> String;
    /// Folder for the app's own data (phone.json, cloudflared.yml): %APPDATA%\RubyDown.
    fn data_dir(&self) -> std::path::PathBuf;
    /// Folder for downloaded helper programs (cloudflared): %LOCALAPPDATA%\RubyDown\bin.
    fn bin_dir(&self) -> std::path::PathBuf;
}
