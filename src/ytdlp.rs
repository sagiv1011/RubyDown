//! Asking yt-dlp about a link: what the PC screen and the phone show before a download.

use crate::engines::{command, engine_found, http_client, run_with_timeout, tool_path};
use crate::util::{
    format_seconds, friendly_error, is_bot_check, is_direct_image_url, normalize_url,
};
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// YouTube asks for a sign-in when it got too many requests from this connection.
/// These other players usually still answer, but only with a low quality.
pub const FALLBACK_PLAYER_ARGS: [&str; 2] = ["--extractor-args", "youtube:player_client=tv,mweb,web"];

/// Requests from a phone come from outside, so they are limited: known sites only (the generic
/// extractor fetches any address it is redirected to, including pages inside the home network)
/// and one video of a playlist.
pub const PHONE_SITE_ARGS: [&str; 4] = ["--use-extractors", "default,-generic", "--playlist-items", "1"];

/// The chosen resolution first; at the same resolution H.264 + AAC, which every phone can play.
pub const PHONE_YTDLP_ARGS: [&str; 10] = [
    "-S", "res,vcodec:h264,acodec:aac",
    "--use-extractors", "default,-generic", "--playlist-items", "1",
    "--match-filters", "!is_live",
    "--max-filesize", "4G",
];

/// How "image" is downloaded: the video's cover picture, saved as PNG.
pub const THUMBNAIL_ARGS: [&str; 4] = ["--write-thumbnail", "--skip-download", "--convert-thumbnails", "png"];

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn as_int(v: Option<&Value>) -> Option<i64> {
    v.and_then(Value::as_i64)
}

fn num(v: Option<&Value>) -> f64 {
    v.and_then(Value::as_f64).unwrap_or(0.0)
}

/// (available qualities from best to worst, whether there is any video at all).
pub fn video_heights(info: &Value) -> (Vec<i64>, bool) {
    let mut heights = std::collections::BTreeSet::new();
    let mut has_video = false;
    for f in info.get("formats").and_then(Value::as_array).into_iter().flatten() {
        let (h, w) = (as_int(f.get("height")), as_int(f.get("width")));
        if f.get("vcodec").and_then(Value::as_str).unwrap_or("none") != "none" {
            has_video = true;
        }
        let mut eff = h.filter(|h| *h >= 144);
        // a vertical video is named by its width: 1080x1920 is "1080p"
        if let (Some(w), Some(h)) = (w, h) {
            if w >= 144 && h > w {
                eff = Some(w);
            }
        }
        if let Some(e) = eff {
            heights.insert(e);
        }
    }
    (heights.into_iter().rev().collect(), has_video)
}

/// Typical bitrates (kbps) of the MP3 qualities the phone offers (VBR 0 and 2).
const PHONE_MP3_KBPS: [(&str, f64); 2] = [("mp3_320", 245.0), ("mp3_192", 190.0)];

/// Estimated bytes for each quality the phone offers, keyed like its quality list.
/// Follows the choice yt-dlp makes with PHONE_YTDLP_ARGS. A quality whose size the site
/// does not tell is left out.
pub fn estimate_phone_sizes(info: &Value, heights: &[i64]) -> serde_json::Map<String, Value> {
    let duration = num(info.get("duration"));
    let formats: Vec<&Value> = info.get("formats").and_then(Value::as_array).into_iter().flatten().collect();

    // Python's `f.get(kind) != 'none'`: a missing key counts as present
    let has = |f: &Value, kind: &str| f.get(kind).and_then(Value::as_str) != Some("none");
    let size = |f: &Value| -> f64 {
        let known = num(f.get("filesize"));
        let known = if known != 0.0 { known } else { num(f.get("filesize_approx")) };
        if known != 0.0 { known } else { num(f.get("tbr")) * 125.0 * duration }
    };
    let resolution = |f: &Value| -> i64 {
        let (w, h) = (as_int(f.get("width")).unwrap_or(0), as_int(f.get("height")).unwrap_or(0));
        let a = if w != 0 { w } else { h };
        let b = if h != 0 { h } else { w };
        a.min(b)
    };
    let codec_starts = |f: &Value, key: &str, prefixes: &[&str]| {
        let s = match f.get(key) {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Null) | None => "None".into(),
            Some(other) => other.to_string(),
        };
        prefixes.iter().any(|p| s.starts_with(p))
    };

    let video: Vec<&Value> = formats.iter().copied().filter(|f| has(f, "vcodec") && resolution(f) != 0).collect();
    let video_only: Vec<&Value> = video.iter().copied().filter(|f| !has(f, "acodec")).collect();
    let audio_only: Vec<&Value> =
        formats.iter().copied().filter(|f| has(f, "acodec") && !has(f, "vcodec")).collect();

    // `max` that keeps the first of equal candidates, like Python
    fn first_max<'a>(items: &[&'a Value], rank: impl Fn(&Value) -> Vec<f64>) -> Option<&'a Value> {
        let mut best: Option<(&'a Value, Vec<f64>)> = None;
        for item in items {
            let r = rank(item);
            let better = match &best {
                None => true,
                Some((_, b)) => r.partial_cmp(b) == Some(std::cmp::Ordering::Greater),
            };
            if better {
                best = Some((item, r));
            }
        }
        best.map(|(v, _)| v)
    }

    let audio = first_max(&audio_only, |f| {
        let abr = num(f.get("abr"));
        vec![
            codec_starts(f, "acodec", &["mp4a", "aac"]) as u8 as f64,
            if abr != 0.0 { abr } else { num(f.get("tbr")) },
        ]
    });

    let best_video = |candidates: &[&Value], limit: Option<i64>| -> Option<Value> {
        // The order of -S res:<limit>: the largest up to the limit, else the smallest above it
        first_max(candidates, |f| {
            let res = resolution(f);
            let fits = limit.is_none_or(|l| res <= l);
            vec![
                fits as u8 as f64,
                if fits { res as f64 } else { -(res as f64) },
                // streaming (m3u8) copies state their peak bitrate and yt-dlp prefers the plain file
                codec_starts(f, "vcodec", &["avc", "h264"]) as u8 as f64,
                (!f.get("protocol").map(|p| p.to_string()).unwrap_or_default().contains("m3u8")) as u8 as f64,
                num(f.get("tbr")),
            ]
        })
        .cloned()
    };

    let mut sizes = serde_json::Map::new();
    let qualities: Vec<String> =
        if heights.is_empty() { vec!["best".into()] } else { heights.iter().map(i64::to_string).collect() };
    for quality in qualities {
        let limit = quality.parse::<i64>().ok();
        let picture = if audio.is_some() { best_video(&video_only, limit) } else { None };
        let parts: Vec<f64> = match (&picture, audio) {
            (Some(p), Some(a)) => vec![size(p), size(a)],
            _ => match best_video(&video, limit) {
                Some(whole) => vec![size(&whole)],
                None => vec![],
            },
        };
        if !parts.is_empty() && parts.iter().all(|p| *p != 0.0) {
            sizes.insert(quality, json!(parts.iter().sum::<f64>() as i64));
        }
    }
    if duration != 0.0 {
        for (quality, kbps) in PHONE_MP3_KBPS {
            sizes.insert(quality.into(), json!((kbps * 125.0 * duration) as i64));
        }
    }
    if let Some(a) = audio {
        if size(a) != 0.0 {
            sizes.insert("m4a".into(), json!(size(a) as i64));
        }
    }
    sizes
}

fn ffmpeg_location_args() -> Vec<String> {
    let ffmpeg = tool_path("ffmpeg");
    let p = Path::new(&ffmpeg);
    match (p.is_absolute(), p.parent()) {
        (true, Some(dir)) => vec!["--ffmpeg-location".into(), dir.to_string_lossy().to_string()],
        _ => vec![],
    }
}

/// Bytes of the picture the phone would get, or None. No site tells the size of the PNG, so it is
/// made once, from the details already fetched, and measured.
pub fn phone_image_size(info: &Value) -> Option<u64> {
    info.get("thumbnail").and_then(Value::as_str).filter(|t| !t.is_empty())?;
    let folder = tempfile::tempdir().ok()?;
    let details = folder.path().join("details.json");
    std::fs::write(&details, info.to_string()).ok()?;
    let template = format!("{}.%(ext)s", folder.path().join("image").to_string_lossy().replace('%', "%%"));
    let mut cmd = command(tool_path("yt-dlp"));
    cmd.arg("--load-info-json").arg(&details).args(THUMBNAIL_ARGS).args(PHONE_SITE_ARGS);
    cmd.arg("-o").arg(template).args(ffmpeg_location_args());
    run_with_timeout(cmd, Duration::from_secs(20)).ok()?;
    std::fs::metadata(folder.path().join("image.png")).ok().filter(|m| m.is_file()).map(|m| m.len())
}

/// Details of the last links a phone checked, so measuring the picture needs no second check.
static PHONE_CHECKED: Mutex<Vec<(String, Value)>> = Mutex::new(Vec::new());

fn remember_checked_link(url: &str, info: &Value) {
    if let Ok(mut list) = PHONE_CHECKED.lock() {
        list.retain(|(u, _)| u != url);
        list.push((url.to_string(), info.clone()));
        while list.len() > 5 {
            list.remove(0);
        }
    }
}

/// Asked only when "image" is chosen, because measuring takes a few seconds.
pub fn image_size_for_phone(url: &str) -> Option<u64> {
    let info = PHONE_CHECKED.lock().ok()?.iter().find(|(u, _)| u == url).map(|(_, i)| i.clone())?;
    phone_image_size(&info)
}

fn dump_json(url: &str, extra: &[&str], site_limits: bool) -> Result<crate::engines::Output, String> {
    let mut cmd = command(tool_path("yt-dlp"));
    cmd.args(["--dump-single-json", "--no-warnings", "--no-playlist"]);
    if site_limits {
        cmd.args(PHONE_SITE_ARGS);
    }
    cmd.args(extra).arg("--").arg(url);
    run_with_timeout(cmd, Duration::from_secs(45))
}

/// What the phone needs to know about a link. Err carries a readable message.
pub fn inspect_for_phone(url: &str, lang: &str) -> Result<Value, String> {
    let mut limited = false;
    let mut out = match dump_json(url, &[], true) {
        Ok(o) => o,
        Err(e) if e == "timeout" => return Err(friendly_error("timeout", lang)),
        Err(_) => return Err(friendly_error("", lang)),
    };
    if !out.status_ok && is_bot_check(&out.stderr) {
        limited = true;
        out = match dump_json(url, &FALLBACK_PLAYER_ARGS, true) {
            Ok(o) => o,
            Err(e) if e == "timeout" => return Err(friendly_error("timeout", lang)),
            Err(_) => return Err(friendly_error("", lang)),
        };
    }
    if !out.status_ok {
        return Err(friendly_error(out.stderr.trim(), lang));
    }
    let mut info: Value = serde_json::from_str(&out.stdout).map_err(|_| friendly_error("", lang))?;
    if let Some(first) = info.get("entries").and_then(Value::as_array).and_then(|e| e.first()).cloned() {
        info = if first.is_null() { json!({}) } else { first };
    }
    let (heights, has_video) = video_heights(&info);
    let is_youtube = info.get("extractor").and_then(Value::as_str).unwrap_or("").to_lowercase().contains("youtube");
    remember_checked_link(url, &info);
    let duration = num(info.get("duration"));
    Ok(json!({
        "title": info.get("title").and_then(Value::as_str).unwrap_or(""),
        "duration": info.get("duration").cloned().filter(|d| !d.is_null()).unwrap_or(json!(0)),
        "thumbnail": info.get("thumbnail").and_then(Value::as_str).and_then(normalize_url),
        "youtube_id": if is_youtube { info.get("id").cloned().unwrap_or(Value::Null) } else { Value::Null },
        "heights": heights,
        "sizes": estimate_phone_sizes(&info, &heights),
        "has_video": has_video || duration != 0.0,
        // Only a low quality because YouTube is limiting us: the phone says so
        "limited": limited && heights.iter().copied().max().unwrap_or(0) <= 480,
    }))
}

fn audio_formats() -> Value {
    json!([
        {"id": "mp3_320", "label": "MP3 - 320 kbps (איכות מקסימלית)", "ext": "mp3"},
        {"id": "mp3_256", "label": "MP3 - 256 kbps", "ext": "mp3"},
        {"id": "mp3_192", "label": "MP3 - 192 kbps", "ext": "mp3"},
        {"id": "mp3_128", "label": "MP3 - 128 kbps", "ext": "mp3"},
        {"id": "wav", "label": "WAV (Lossless ללא דחיסה)", "ext": "wav"},
        {"id": "flac", "label": "FLAC (Lossless Studio Quality)", "ext": "flac"},
        {"id": "m4a", "label": "M4A (AAC מקורי)", "ext": "m4a"},
    ])
}

fn direct_image_reply(title: String, thumbnail: &str) -> Value {
    json!({
        "success": true, "is_direct_image": true, "is_image": true, "title": title,
        "thumbnail": thumbnail, "is_youtube": false, "duration": 0,
        "duration_formatted": "00:00:00:00", "video_resolutions": [], "audio_formats": [],
        "extractor": "Direct Image",
    })
}

fn last_path_name(url: &str) -> String {
    url.rsplit('/').next().unwrap_or("").split('?').next().unwrap_or("").to_string()
}

fn error_reply(status: u16, msg: impl Into<String>) -> (u16, Value) {
    (status, json!({"success": false, "error": msg.into()}))
}

/// POST /api/inspect for the PC screen. Returns (HTTP status, JSON body).
pub fn inspect_pc(raw_url: &str, lang: &str) -> (u16, Value) {
    use crate::util::INVALID_URL_MSG;
    let raw = raw_url.trim();
    if raw.is_empty() {
        return error_reply(400, "אנא הזן כתובת URL תקינה");
    }
    let Some(url) = normalize_url(raw) else { return error_reply(400, INVALID_URL_MSG) };

    if !engine_found("yt-dlp") {
        let state = crate::engines::dep_state();
        if state.is_downloading {
            return error_reply(
                503,
                format!("מנועי ההורדה מותקנים ברקע כעת ({}%). אנא המתן מספר שניות ונסה שוב.", state.percent),
            );
        }
        std::thread::spawn(crate::engines::auto_install_missing);
        return error_reply(503, "מנוע yt-dlp חסר במערכת. החלה הורדה מבודדת אוטומטית, נסה שוב בעוד רגע.");
    }

    if is_direct_image_url(&url) {
        let name = last_path_name(&url);
        let title = if name.is_empty() { "תמונה מהרשת".to_string() } else { name };
        return (200, direct_image_reply(title, &url));
    }

    if let Ok(head) = http_client()
        .head(&url)
        .timeout(Duration::from_secs(3))
        .header("User-Agent", "Mozilla/5.0")
        .send()
    {
        let ct = head
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_lowercase();
        if ct.starts_with("image/") {
            let mut filename = last_path_name(&url);
            if filename.is_empty() || !filename.contains('.') {
                let ext = ct.rsplit('/').next().unwrap_or("jpg").split(';').next().unwrap_or("jpg");
                filename = format!("image_{}.{ext}", now());
            }
            return (200, direct_image_reply(filename, &url));
        }
    }

    let mut out = match dump_json(&url, &[], false) {
        Ok(o) => o,
        Err(e) if e == "timeout" => return error_reply(408, friendly_error("timeout", lang)),
        Err(e) => return error_reply(500, format!("שגיאה לא צפויה: {e}")),
    };
    if !out.status_ok && is_bot_check(&out.stderr) {
        out = match dump_json(&url, &FALLBACK_PLAYER_ARGS, false) {
            Ok(o) => o,
            Err(e) if e == "timeout" => return error_reply(408, friendly_error("timeout", lang)),
            Err(e) => return error_reply(500, format!("שגיאה לא צפויה: {e}")),
        };
    }
    if !out.status_ok {
        return error_reply(400, friendly_error(&out.stderr, lang));
    }
    let info: Value = match serde_json::from_str(&out.stdout) {
        Ok(v) => v,
        Err(e) => return error_reply(500, format!("שגיאה לא צפויה: {e}")),
    };

    let title = info.get("title").and_then(Value::as_str).unwrap_or("Unknown Title");
    let duration = num(info.get("duration"));
    let video_id = info.get("id").and_then(Value::as_str).unwrap_or("");
    let extractor = info.get("extractor").and_then(Value::as_str).unwrap_or("").to_lowercase();
    let is_youtube = extractor.contains("youtube") || url.contains("youtu.be") || url.contains("youtube.com");

    let mut thumbnail = info.get("thumbnail").and_then(Value::as_str).map(str::to_string);
    if let Some(best) = info
        .get("thumbnails")
        .and_then(Value::as_array)
        .and_then(|list| list.iter().max_by_key(|t| (as_int(t.get("width")).unwrap_or(0), as_int(t.get("height")).unwrap_or(0))))
    {
        if let Some(u) = best.get("url").and_then(Value::as_str).filter(|u| !u.is_empty()) {
            thumbnail = Some(u.to_string());
        }
    }
    if is_youtube && !video_id.is_empty() && thumbnail.as_deref().is_none_or(|t| t.is_empty() || t.contains("hqdefault")) {
        thumbnail = Some(format!("https://i.ytimg.com/vi/{video_id}/maxresdefault.jpg"));
    }

    let (heights, has_video) = video_heights(&info);
    let resolutions: Vec<Value> = heights
        .iter()
        .map(|h| {
            let label = match *h {
                h if h >= 2160 => format!("4K ({h}p)"),
                h if h >= 1440 => format!("2K ({h}p)"),
                h if h >= 1080 => "1080p Full HD".to_string(),
                h if h >= 720 => "720p HD".to_string(),
                h => format!("{h}p"),
            };
            json!({"height": h, "label": label})
        })
        .collect();

    let has_thumb = thumbnail.as_deref().is_some_and(|t| !t.is_empty());
    let image_only = (!has_video && resolutions.is_empty() && has_thumb)
        || extractor.contains("photo")
        || info.get("_type").and_then(Value::as_str) == Some("image");

    let mut capital = extractor.clone();
    if let Some(first) = capital.get(0..1) {
        capital = first.to_uppercase() + &capital[1..];
    }
    (
        200,
        json!({
            "success": true,
            "title": title,
            "duration": info.get("duration").cloned().filter(|d| !d.is_null()).unwrap_or(json!(0)),
            "duration_formatted": format_seconds(duration),
            "thumbnail": thumbnail,
            "video_id": video_id,
            "is_youtube": is_youtube,
            "is_direct_image": image_only,
            "is_image": image_only,
            "video_resolutions": resolutions,
            "audio_formats": audio_formats(),
            "extractor": if capital.is_empty() { "Web".to_string() } else { capital },
        }),
    )
}

/// POST /api/stream-preview: a direct stream address for the in-page player.
pub fn stream_preview(raw_url: &str) -> (u16, Value) {
    use crate::util::INVALID_URL_MSG;
    if raw_url.trim().is_empty() {
        return error_reply(400, "נא להזין כתובת");
    }
    let Some(url) = normalize_url(raw_url.trim()) else { return error_reply(400, INVALID_URL_MSG) };
    let mut cmd = command(tool_path("yt-dlp"));
    cmd.args(["-g", "-f", "18/bestvideo[height<=720]+bestaudio/best[height<=720]/worst", "--no-playlist", "--"]);
    cmd.arg(&url);
    match run_with_timeout(cmd, Duration::from_secs(25)) {
        Ok(o) if o.status_ok && !o.stdout.trim().is_empty() => {
            let first = o.stdout.trim().lines().next().unwrap_or("").to_string();
            (200, json!({"success": true, "stream_url": first}))
        }
        Ok(_) => error_reply(404, "לא ניתן לשלוף זרם תצוגה ישיר"),
        Err(e) => error_reply(500, e),
    }
}

/// Results of a YouTube search, from yt-dlp's list output. Entries without a real video id are dropped.
fn parse_search_results(stdout: &str) -> Vec<Value> {
    let Ok(info) = serde_json::from_str::<Value>(stdout) else { return Vec::new() };
    let entries = info.get("entries").and_then(Value::as_array).cloned().unwrap_or_default();
    entries
        .iter()
        .filter_map(|e| {
            let id = e.get("id").and_then(Value::as_str)?;
            if id.len() != 11 || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
                return None;
            }
            let text = |key: &str| e.get(key).and_then(Value::as_str).unwrap_or("").to_string();
            let channel = [text("channel"), text("uploader")].into_iter().find(|t| !t.is_empty()).unwrap_or_default();
            Some(json!({
                "id": id,
                "title": text("title"),
                "channel": channel,
                "duration": e.get("duration").and_then(Value::as_f64).unwrap_or(0.0),
                "thumbnail": format!("https://i.ytimg.com/vi/{id}/mqdefault.jpg"),
                "url": format!("https://www.youtube.com/watch?v={id}"),
            }))
        })
        .collect()
}

/// Results per page, and the furthest page that may be asked for.
pub const SEARCH_PAGE: usize = 8;
pub const SEARCH_MAX_OFFSET: usize = 40;

/// Text that is not a link is searched on YouTube. Err carries a readable message.
/// `offset` results are skipped, so a second call fetches the next page.
pub fn search_youtube(query: &str, offset: usize, lang: &str) -> Result<Vec<Value>, String> {
    let query = query.split_whitespace().collect::<Vec<_>>().join(" ");
    if query.is_empty() {
        return Err(friendly_error("", lang));
    }
    if !engine_found("yt-dlp") {
        return Err(friendly_error("yt-dlp missing", lang));
    }
    let mut cmd = command(tool_path("yt-dlp"));
    let end = offset + SEARCH_PAGE;
    cmd.args(["--flat-playlist", "--dump-single-json", "--no-warnings", "--playlist-items"])
        .arg(format!("{}-{end}", offset + 1))
        .arg("--")
        .arg(format!("ytsearch{end}:{query}"));
    match run_with_timeout(cmd, Duration::from_secs(25)) {
        Ok(o) if o.status_ok => Ok(parse_search_results(&o.stdout)),
        Ok(o) => Err(friendly_error(o.stderr.trim(), lang)),
        Err(e) if e == "timeout" => Err(friendly_error("timeout", lang)),
        Err(_) => Err(friendly_error("", lang)),
    }
}

/// POST /api/search for the PC screen. Returns (HTTP status, JSON body).
pub fn search_pc(query: &str, offset: u64, lang: &str) -> (u16, Value) {
    let query: String = query.trim().chars().take(100).collect();
    if query.is_empty() {
        return error_reply(400, "אנא הזן כתובת URL תקינה");
    }
    let offset = (offset as usize).min(SEARCH_MAX_OFFSET);
    match search_youtube(&query, offset, lang) {
        Ok(results) => {
            let more = results.len() >= SEARCH_PAGE && offset < SEARCH_MAX_OFFSET;
            (200, json!({"success": true, "results": results, "more": more}))
        }
        Err(message) => error_reply(502, message),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_results_keep_only_real_videos() {
        let out = json!({"entries": [
            {"id": "dQw4w9WgXcQ", "title": "Song", "channel": "Artist", "duration": 213.0},
            {"id": "UCxxxxxxxxxxxxxxxxxxxxxx", "title": "A channel"},
            {"id": "abcdefghijk", "title": "No channel", "uploader": "Up", "duration": null},
            {"title": "No id"},
        ]})
        .to_string();
        let list = parse_search_results(&out);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0]["url"], "https://www.youtube.com/watch?v=dQw4w9WgXcQ");
        assert_eq!(list[0]["channel"], "Artist");
        assert_eq!(list[1]["channel"], "Up");
        assert_eq!(list[1]["duration"], 0.0);
        assert!(parse_search_results("not json").is_empty());
    }

    fn wide() -> Value {
        json!({"duration": 100, "formats": [
            {"format_id":"a","vcodec":"none","acodec":"mp4a.40.2","abr":128,"filesize":1_600_000},
            {"format_id":"v1","vcodec":"avc1","acodec":"none","width":1920,"height":1080,"filesize":50_000_000,"protocol":"https"},
            {"format_id":"v2","vcodec":"avc1","acodec":"none","width":1280,"height":720,"filesize":20_000_000,"protocol":"https"},
            {"format_id":"v3","vcodec":"avc1","acodec":"none","width":640,"height":360,"tbr":400,"protocol":"https"},
        ]})
    }

    #[test]
    fn heights_and_vertical_videos() {
        let (h, v) = video_heights(&wide());
        assert_eq!(h, vec![1080, 720, 360]);
        assert!(v);
        let vertical = json!({"formats": [{"vcodec":"avc1","width":1080,"height":1920}, {"vcodec":"avc1","width":480,"height":854}]});
        assert_eq!(video_heights(&vertical).0, vec![1080, 480]);
        assert_eq!(video_heights(&json!({"formats": [{"vcodec":"none","width":50,"height":50}]})), (vec![], false));
    }

    #[test]
    fn sizes_follow_the_chosen_formats() {
        let info = wide();
        let (heights, _) = video_heights(&info);
        let sizes = estimate_phone_sizes(&info, &heights);
        assert_eq!(sizes["1080"], 51_600_000);
        assert_eq!(sizes["720"], 21_600_000);
        // no filesize: bitrate * 125 * duration, plus the audio
        assert_eq!(sizes["360"], 400 * 125 * 100 + 1_600_000);
        assert_eq!(sizes["m4a"], 1_600_000);
        assert_eq!(sizes["mp3_320"], 245 * 125 * 100);
        assert_eq!(sizes["mp3_192"], 190 * 125 * 100);
    }

    #[test]
    fn quality_without_a_known_size_is_left_out() {
        let info = json!({"duration": 10, "formats": [{"vcodec":"avc1","acodec":"mp4a","width":640,"height":360}]});
        let sizes = estimate_phone_sizes(&info, &[360]);
        assert!(!sizes.contains_key("360"));
    }
}
