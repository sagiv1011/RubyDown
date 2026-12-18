//! Downloads: one background thread per job, driving yt-dlp and reading its progress.

use crate::app::{App, Job};
use crate::config::subfolder_name;
use crate::engines::{command, http_client, kill_tree, run_with_timeout, tool_path};
use crate::host::JobView;
use crate::util::{
    find_output_file, friendly_error, is_bot_check, is_direct_image_url, normalize_url,
    parse_time_to_seconds, unique_base_name, youtube_video_id,
};
use crate::ytdlp::{
    FALLBACK_PLAYER_ARGS, PHONE_SITE_ARGS, PHONE_YTDLP_ARGS, THUMBNAIL_ARGS,
};
use regex::Regex;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub static GLOBAL_APP: OnceLock<Arc<App>> = OnceLock::new();

fn now() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

pub fn spawn_job_global(params: Value) -> String {
    match GLOBAL_APP.get() {
        Some(app) => app.create_job(params),
        None => String::new(),
    }
}

fn str_param<'a>(params: &'a Value, key: &str) -> &'a str {
    params.get(key).and_then(Value::as_str).unwrap_or("")
}

fn bool_param(params: &Value, key: &str) -> bool {
    match params.get(key) {
        Some(Value::Bool(b)) => *b,
        Some(Value::Null) | None => false,
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Number(n)) => n.as_f64().is_some_and(|f| f != 0.0),
        Some(_) => true,
    }
}

/// A literal % in a folder or file name must be doubled, or yt-dlp reads it as a template field.
fn escape_template(text: &str) -> String {
    text.replace('%', "%%")
}

/// The yt-dlp sort order of a video download. "res" is the shorter side, so 1080 means the same
/// for a vertical video (a filter on height would give a 1080x1920 video only its 480x854 copy).
/// At the same resolution H.264 + AAC come first: AV1 + Opus is the best quality on paper, but many
/// players on Windows show no picture or play no sound for it.
pub fn video_sort(quality: &str) -> String {
    match quality.parse::<u64>() {
        Ok(q) if !quality.is_empty() => format!("res:{q},vcodec:h264,acodec:aac"),
        _ => "res,vcodec:h264,acodec:aac".to_string(),
    }
}

impl App {
    /// Registers a download and starts it in the background.
    pub fn create_job(self: &Arc<Self>, params: Value) -> String {
        let id = uuid::Uuid::new_v4().to_string();
        if let Ok(mut jobs) = self.jobs.lock() {
            jobs.insert(
                id.clone(),
                Job {
                    view: JobView {
                        status: "starting".into(),
                        message: "מאתחל הורדה...".into(),
                        ..Default::default()
                    },
                    pid: None,
                },
            );
        }
        let app = self.clone();
        let job_id = id.clone();
        std::thread::spawn(move || app.run_download_job(&job_id, params));
        id
    }

    pub fn job_view(&self, id: &str) -> Option<JobView> {
        self.jobs.lock().ok()?.get(id).map(|j| j.view.clone())
    }

    pub fn any_job_active(&self) -> bool {
        self.jobs.lock().map(|j| j.values().any(|j| j.view.is_active())).unwrap_or(false)
    }

    pub fn cancel(&self, id: &str) -> bool {
        let pid = {
            let Ok(mut jobs) = self.jobs.lock() else { return false };
            let Some(job) = jobs.get_mut(id) else { return false };
            job.view.status = "cancelled".into();
            job.view.message = "ההורדה בוטלה על ידי המשתמש".into();
            job.pid
        };
        if let Some(pid) = pid {
            kill_tree(pid);
        }
        true
    }

    fn update_job(&self, id: &str, change: impl FnOnce(&mut JobView)) {
        if let Ok(mut jobs) = self.jobs.lock() {
            if let Some(job) = jobs.get_mut(id) {
                change(&mut job.view);
            }
        }
    }

    fn is_cancelled(&self, id: &str) -> bool {
        self.job_view(id).is_some_and(|v| v.status == "cancelled")
    }

    fn fail(&self, id: &str, raw: &str) {
        let friendly = friendly_error(raw, &self.lang());
        self.update_job(id, |v| {
            if v.status != "cancelled" {
                v.status = "error".into();
                v.error = Some(friendly.clone());
                v.message = friendly;
            }
        });
    }

    fn complete(&self, id: &str, filename: &str, folder: &Path, message: &str) {
        self.update_job(id, |v| {
            v.status = "completed".into();
            v.progress = 100.0;
            v.filename = filename.to_string();
            v.dest_folder = folder.to_string_lossy().to_string();
            v.message = message.to_string();
        });
    }

    /// Background worker. Any unexpected failure is reported on the job instead of leaving it stuck.
    fn run_download_job(&self, id: &str, params: Value) {
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.download_media(id, params)));
        if let Err(_) = result {
            self.fail(id, "internal error");
        }
    }

    fn download_media(&self, id: &str, mut params: Value) {
        let url = str_param(&params, "url").to_string();
        let media_type = if str_param(&params, "media_type").is_empty() { "video" } else { str_param(&params, "media_type") }.to_string();
        let quality = if str_param(&params, "quality").is_empty() { "best" } else { str_param(&params, "quality") }.to_string();
        let trim_enabled = bool_param(&params, "trim_enabled");
        let custom_dir = {
            let c = str_param(&params, "custom_dir").trim();
            if c.is_empty() { str_param(&params, "target_dir").trim() } else { c }.to_string()
        };
        let custom_filename = str_param(&params, "custom_filename").trim().to_string();
        let from_phone = bool_param(&params, "phone_compatible");
        let cfg = self.cfg();

        // The destination: a folder chosen for this file, or the default one with a media sub-folder
        let dest_folder: PathBuf = if !custom_dir.is_empty() && Path::new(&custom_dir).is_dir() {
            PathBuf::from(&custom_dir)
        } else {
            cfg.download_dir().join(subfolder_name(&media_type, &cfg.language))
        };
        if let Err(e) = std::fs::create_dir_all(&dest_folder) {
            self.fail(id, &e.to_string());
            return;
        }

        let mut safe_custom = String::new();
        if !custom_filename.is_empty() {
            let cleaned: String = custom_filename.chars().filter(|c| !"\\/*?:\"<>|".contains(*c)).collect();
            safe_custom = cleaned.trim().trim_end_matches(['.', ' ']).to_string();
            for ext in [".mp4", ".mkv", ".webm", ".avi", ".mp3", ".m4a", ".wav", ".flac", ".jpg", ".jpeg", ".png", ".webp"] {
                if safe_custom.to_lowercase().ends_with(ext) {
                    safe_custom.truncate(safe_custom.len() - ext.len());
                    safe_custom = safe_custom.trim_end_matches(['.', ' ']).to_string();
                    break;
                }
            }
        }

        {
            let Ok(mut jobs) = self.jobs.lock() else { return };
            let Some(job) = jobs.get_mut(id) else { return };
            if job.view.status == "cancelled" {
                return;
            }
            job.view.status = "downloading".into();
            job.view.message = "מתחיל בהורדה...".into();
        }

        let media_title = str_param(&params, "title").trim().to_string();
        let base_name = if safe_custom.is_empty() { media_title.clone() } else { safe_custom.clone() };
        let unique_name: Option<String> =
            (!base_name.is_empty()).then(|| unique_base_name(&dest_folder, &base_name));
        let output_template = match &unique_name {
            Some(name) => format!("{}.%(ext)s", escape_template(&dest_folder.join(name).to_string_lossy())),
            None => format!("{}{}%(title).200B.%(ext)s", escape_template(&dest_folder.to_string_lossy()), std::path::MAIN_SEPARATOR),
        };
        let started_at = now() - 2.0;
        let yt_tool = tool_path("yt-dlp");
        let ffmpeg_tool = tool_path("ffmpeg");
        let ffmpeg_args: Vec<String> = match Path::new(&ffmpeg_tool).parent() {
            Some(dir) if Path::new(&ffmpeg_tool).is_absolute() => {
                vec!["--ffmpeg-location".into(), dir.to_string_lossy().to_string()]
            }
            _ => vec![],
        };

        if media_type == "image" {
            self.download_image(id, &url, from_phone, &dest_folder, &safe_custom, &media_title, unique_name.as_deref(),
                started_at, &yt_tool, &ffmpeg_args, &output_template);
            return;
        }

        let start_sec = if trim_enabled { parse_time_to_seconds(str_param(&params, "start_time")).ok().flatten() } else { None };
        let end_sec = if trim_enabled { parse_time_to_seconds(str_param(&params, "end_time")).ok().flatten() } else { None };

        loop {
            let mut cmd = command(&yt_tool);
            cmd.args(["--newline", "--no-playlist"]);
            if from_phone {
                cmd.args(PHONE_YTDLP_ARGS);
            }
            if bool_param(&params, "fallback_player") {
                cmd.args(FALLBACK_PLAYER_ARGS);
            }
            cmd.args(&ffmpeg_args);
            if trim_enabled && (start_sec.is_some() || end_sec.is_some()) {
                let s = start_sec.map_or("0".to_string(), |v| format!("{v:.2}"));
                let e = end_sec.map_or("inf".to_string(), |v| format!("{v:.2}"));
                cmd.args(["--download-sections", &format!("*{s}-{e}"), "--force-keyframes-at-cuts"]);
            }
            if media_type == "audio" {
                cmd.arg("-x");
                match quality.as_str() {
                    "mp3_320" => cmd.args(["--audio-format", "mp3", "--audio-quality", "0"]),
                    "mp3_256" => cmd.args(["--audio-format", "mp3", "--audio-quality", "1"]),
                    "mp3_192" => cmd.args(["--audio-format", "mp3", "--audio-quality", "2"]),
                    "mp3_128" => cmd.args(["--audio-format", "mp3", "--audio-quality", "5"]),
                    "wav" | "flac" | "m4a" => cmd.args(["--audio-format", quality.as_str()]),
                    _ => cmd.args(["--audio-format", "mp3", "--audio-quality", "0"]),
                };
            } else {
                if !from_phone {
                    // The phone already asks for this in PHONE_YTDLP_ARGS
                    cmd.args(["-S", &video_sort(&quality)]);
                }
                cmd.args(["-f", "bestvideo+bestaudio/best", "--merge-output-format", "mp4"]);
            }
            cmd.args(["-o", &output_template, "--", &url]);
            cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());

            let mut child = match cmd.spawn() {
                Ok(c) => c,
                Err(e) => {
                    self.fail(id, &e.to_string());
                    return;
                }
            };
            let cancelled_already = {
                let Ok(mut jobs) = self.jobs.lock() else { return };
                match jobs.get_mut(id) {
                    Some(job) => {
                        job.pid = Some(child.id());
                        job.view.status == "cancelled"
                    }
                    None => return,
                }
            };
            if cancelled_already {
                kill_tree(child.id());
            }

            // stdout and stderr are read together, like a shell's 2>&1
            let (tx, rx) = std::sync::mpsc::channel::<String>();
            let mut readers = Vec::new();
            for pipe in [
                child.stdout.take().map(|p| Box::new(p) as Box<dyn Read + Send>),
                child.stderr.take().map(|p| Box::new(p) as Box<dyn Read + Send>),
            ]
            .into_iter()
            .flatten()
            {
                let tx = tx.clone();
                readers.push(std::thread::spawn(move || {
                    let mut reader = BufReader::new(pipe);
                    let mut raw = Vec::new();
                    loop {
                        raw.clear();
                        match reader.read_until(b'\n', &mut raw) {
                            Ok(0) | Err(_) => break,
                            Ok(_) => {
                                if tx.send(String::from_utf8_lossy(&raw).to_string()).is_err() {
                                    break;
                                }
                            }
                        }
                    }
                }));
            }
            drop(tx);

            let (mut last_filename, mut last_error_line) = (String::new(), String::new());
            static PCT: OnceLock<Regex> = OnceLock::new();
            static SPEED: OnceLock<Regex> = OnceLock::new();
            static ETA: OnceLock<Regex> = OnceLock::new();
            static DEST: OnceLock<Regex> = OnceLock::new();
            static MERGE: OnceLock<Regex> = OnceLock::new();
            let pct_re = PCT.get_or_init(|| Regex::new(r"(\d+(?:\.\d+)?)%").unwrap());
            let speed_re = SPEED.get_or_init(|| Regex::new(r"at\s+([~0-9\.]+\s*(?:[KMG]iB/s|B/s))").unwrap());
            let eta_re = ETA.get_or_init(|| Regex::new(r"ETA\s+([0-9:]+)").unwrap());
            let dest_re = DEST.get_or_init(|| Regex::new(r"Destination:\s+(.+)").unwrap());
            let merge_re = MERGE.get_or_init(|| Regex::new(r#"Merging formats into "(.+?)""#).unwrap());
            let file_name_of = |p: &str| Path::new(p.trim()).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();

            for line in rx {
                if self.is_cancelled(id) {
                    kill_tree(child.id());
                    break;
                }
                let text = line.trim();
                if text.is_empty() {
                    continue;
                }
                let low = text.to_lowercase();
                if low.contains("error") || low.contains("exception") {
                    last_error_line = text.to_string();
                }
                if text.contains("[download]") {
                    let pct = pct_re.captures(text).and_then(|c| c[1].parse::<f64>().ok());
                    let speed = speed_re.captures(text).map(|c| c[1].to_string());
                    let eta = eta_re.captures(text).map(|c| c[1].to_string());
                    let dest = dest_re.captures(text).map(|c| file_name_of(&c[1]));
                    if let Some(d) = &dest {
                        last_filename = d.clone();
                    }
                    self.update_job(id, |v| {
                        if let Some(p) = pct {
                            v.progress = p.min(99.0);
                        }
                        if let Some(s) = speed {
                            v.speed = s;
                        }
                        if let Some(e) = eta {
                            v.eta = e;
                        }
                        if let Some(d) = dest {
                            v.filename = d;
                        }
                        v.message = "מוריד נתונים...".into();
                    });
                } else if ["[ffmpeg]", "[ExtractAudio]", "[Merger]", "[FixupM3u8]"].iter().any(|k| text.contains(k)) {
                    self.update_job(id, |v| {
                        v.status = "processing".into();
                        v.progress = 98.0;
                        v.message = "מעבד ומשלב מדיה (FFmpeg)...".into();
                    });
                } else if text.contains("Merging formats into") {
                    if let Some(c) = merge_re.captures(text) {
                        last_filename = file_name_of(&c[1]);
                        let name = last_filename.clone();
                        self.update_job(id, |v| v.filename = name);
                    }
                }
            }
            let status = child.wait();
            for r in readers {
                let _ = r.join();
            }
            if let Ok(mut jobs) = self.jobs.lock() {
                if let Some(job) = jobs.get_mut(id) {
                    job.pid = None;
                }
            }
            if self.is_cancelled(id) {
                return;
            }
            if status.as_ref().is_ok_and(|s| s.success()) {
                // The last "Destination:" line is often a temporary file that was merged or converted
                let final_name = find_output_file(&dest_folder, unique_name.as_deref(), started_at, None);
                let name = if final_name.is_empty() { last_filename } else { final_name };
                self.complete(id, &name, &dest_folder, "ההורדה הושלמה בהצלחה!");
                return;
            }
            if is_bot_check(&last_error_line) && !bool_param(&params, "fallback_player") {
                // Once more with the other players (see FALLBACK_PLAYER_ARGS)
                params["fallback_player"] = json!(true);
                continue;
            }
            let raw = if last_error_line.is_empty() { "שגיאה במהלך ההורדה.".to_string() } else { last_error_line };
            self.fail(id, &raw);
            return;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn download_image(
        &self, id: &str, url: &str, from_phone: bool, dest_folder: &Path, safe_custom: &str,
        media_title: &str, unique_name: Option<&str>, started_at: f64, yt_tool: &str,
        ffmpeg_args: &[String], output_template: &str,
    ) {
        self.update_job(id, |v| {
            v.message = "מוריד תמונה באיכות מקסימלית...".into();
            v.progress = 30.0;
        });
        let result: Result<(), String> = (|| {
            // A direct address could redirect into the home network, so not for the phone
            if is_direct_image_url(url) && !from_phone {
                let resp = http_client().get(url).timeout(Duration::from_secs(20)).send();
                if let Ok(resp) = resp {
                    if resp.status().as_u16() == 200 {
                        let orig = url.rsplit('/').next().unwrap_or("").split('?').next().unwrap_or("");
                        let orig = if orig.is_empty() { format!("image_{}.jpg", now() as u64) } else { orig.to_string() };
                        let ext = if orig.contains('.') { orig.rsplit('.').next().unwrap_or("jpg").to_string() } else { "jpg".into() };
                        let stem = orig.rsplit_once('.').map_or(orig.as_str(), |(s, _)| s);
                        let base = if safe_custom.is_empty() { stem } else { safe_custom };
                        let filename = format!("{}.{ext}", unique_base_name(dest_folder, base));
                        let bytes = resp.bytes().map_err(|e| e.to_string())?;
                        std::fs::write(dest_folder.join(&filename), &bytes).map_err(|e| e.to_string())?;
                        self.complete(id, &filename, dest_folder, "התמונה ירדה בהצלחה!");
                        return Ok(());
                    }
                }
            }

            let mut cmd = command(yt_tool);
            cmd.args(ffmpeg_args).args(THUMBNAIL_ARGS).args(["-o", output_template, "--no-playlist"]);
            if from_phone {
                cmd.args(PHONE_SITE_ARGS);
            }
            cmd.args(["--", url]);
            let res = run_with_timeout(cmd, Duration::from_secs(120));
            let (ok, stderr) = match &res {
                Ok(o) => (o.status_ok, o.stderr.clone()),
                Err(e) => (false, e.clone()),
            };
            let mut created = String::new();
            if ok {
                created = find_output_file(dest_folder, unique_name, started_at, Some(&[".png", ".jpg", ".jpeg", ".webp"]));
            }
            if !created.is_empty() {
                self.complete(id, &created, dest_folder, "תמונת המקור באיכות מקסימלית הורדה בהצלחה!");
                return Ok(());
            }

            let mut insp = command(yt_tool);
            insp.args(["--dump-single-json", "--no-playlist"]);
            if from_phone {
                insp.args(PHONE_SITE_ARGS);
            }
            insp.args(["--", url]);
            if let Ok(o) = run_with_timeout(insp, Duration::from_secs(60)) {
                if o.status_ok {
                    if let Ok(info) = serde_json::from_str::<Value>(&o.stdout) {
                        let thumb = info.get("thumbnail").and_then(Value::as_str).and_then(normalize_url);
                        if let Some(t) = thumb.filter(|t| !from_phone || crate::phone::is_public_url(t)) {
                            let resp = http_client().get(&t).timeout(Duration::from_secs(15)).send()
                                .and_then(|r| r.error_for_status()).map_err(|e| e.to_string())?;
                            let title: String = info.get("title").and_then(Value::as_str).unwrap_or("image").chars().take(100).collect();
                            let base = if safe_custom.is_empty() { title } else { safe_custom.to_string() };
                            let name = format!("{}.jpg", unique_base_name(dest_folder, &base));
                            let bytes = resp.bytes().map_err(|e| e.to_string())?;
                            std::fs::write(dest_folder.join(&name), &bytes).map_err(|e| e.to_string())?;
                            self.complete(id, &name, dest_folder, "תמונת המקור הורדה בהצלחה!");
                            return Ok(());
                        }
                    }
                }
            }
            if let Some(video_id) = youtube_video_id(url) {
                let name = if !safe_custom.is_empty() { safe_custom.to_string() }
                    else if !media_title.is_empty() { media_title.to_string() }
                    else { format!("youtube-{video_id}") };
                if let Some(filename) = save_youtube_thumbnail(&video_id, dest_folder, &name) {
                    self.complete(id, &filename, dest_folder, "התמונה ירדה בהצלחה!");
                    return Ok(());
                }
            }
            Err(if stderr.is_empty() { "שגיאה בשמירת התמונה".into() } else { stderr })
        })();
        if let Err(e) = result {
            self.fail(id, &e);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::video_sort;

    #[test]
    fn video_prefers_players_friendly_codecs() {
        assert_eq!(video_sort("1080"), "res:1080,vcodec:h264,acodec:aac");
        assert_eq!(video_sort("best"), "res,vcodec:h264,acodec:aac");
        assert_eq!(video_sort(""), "res,vcodec:h264,acodec:aac");
    }
}

/// Takes the picture straight from YouTube's image server, which works even when yt-dlp is refused.
fn save_youtube_thumbnail(video_id: &str, dest_folder: &Path, name: &str) -> Option<String> {
    crate::engines::ensure_tls();
    let client = reqwest::blocking::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(15))
        .build()
        .ok()?;
    for size in ["maxresdefault", "hqdefault"] {
        let resp = client.get(format!("https://i.ytimg.com/vi/{video_id}/{size}.jpg")).send().ok()?;
        if resp.status().as_u16() == 200 {
            let filename = format!("{}.jpg", unique_base_name(dest_folder, name));
            std::fs::write(dest_folder.join(&filename), resp.bytes().ok()?).ok()?;
            return Some(filename);
        }
    }
    None
}
