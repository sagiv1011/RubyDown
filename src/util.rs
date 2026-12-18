//! Small pure helpers (ported from app.py). Everything here is testable without a window or network.

use regex::Regex;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::SystemTime;

pub const INVALID_URL_MSG: &str =
    "כתובת הקישור אינה תקינה. יש להזין כתובת שמתחילה ב-http או https.";

pub const PARTIAL_SUFFIXES: [&str; 3] = [".part", ".ytdl", ".tmp"];

fn re(cell: &'static OnceLock<Regex>, pattern: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(pattern).expect("valid regex"))
}

/// Returns a safe http(s) URL, or None. Anything else could reach yt-dlp as an option.
pub fn normalize_url(raw: &str) -> Option<String> {
    static BARE: OnceLock<Regex> = OnceLock::new();
    let mut url = raw.trim().to_string();
    if url.is_empty() || url.chars().any(char::is_whitespace) {
        return None;
    }
    if !url.contains("://") && re(&BARE, r"^[^\W_][\w-]*(\.[\w-]+)+(:\d+)?([/?#]|$)").is_match(&url) {
        url = format!("https://{url}");
    }
    let parsed = url::Url::parse(&url).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
        return None;
    }
    Some(url)
}

/// "1.5.3" -> [1, 5, 3]
pub fn parse_version(text: &str) -> Vec<u64> {
    static NUM: OnceLock<Regex> = OnceLock::new();
    re(&NUM, r"\d+")
        .find_iter(text)
        .filter_map(|m| m.as_str().parse().ok())
        .collect()
}

pub fn is_direct_image_url(url: &str) -> bool {
    let clean = url.split('?').next().unwrap_or("").to_lowercase();
    [".jpg", ".jpeg", ".png", ".webp", ".gif", ".bmp", ".svg", ".tiff", ".avif"]
        .iter()
        .any(|e| clean.ends_with(e))
}

fn frac(text: &str) -> Option<f64> {
    // "5" -> 0.05 (hundredths) and "500" -> 0.5 (milliseconds), like the Python version
    let value: f64 = text.parse().ok()?;
    Some(value / if text.len() >= 3 { 1000.0 } else { 100.0 })
}

/// Parses "90", "1:30" (minutes:seconds), "1:02:03" (hours:minutes:seconds), "1:30.5" or the
/// screen's own "HH:MM:SS:MS" into seconds. Err for text that is not a time.
pub fn parse_time_to_seconds(input: &str) -> Result<Option<f64>, ()> {
    let clean = input.trim();
    if clean.is_empty() {
        return Ok(None);
    }
    if let Ok(v) = clean.parse::<f64>() {
        if v.is_finite() {
            return Ok(Some(v.max(0.0)));
        }
    }
    // With colons a dot is a decimal point of the seconds; with dots only ("00.01.30.50") they separate
    let replaced = if clean.contains(':') { clean.to_string() } else { clean.replace('.', ":") };
    let parts: Vec<&str> = replaced.split(':').map(str::trim).filter(|p| !p.is_empty()).collect();
    let int = |s: &str| s.parse::<u64>().map_err(|_| ());
    let float = |s: &str| s.parse::<f64>().map_err(|_| ());
    let seconds = match parts.as_slice() {
        [h, m, s, ms] => int(h)? as f64 * 3600.0 + int(m)? as f64 * 60.0 + int(s)? as f64 + frac(ms).ok_or(())?,
        [h, m, s] => int(h)? as f64 * 3600.0 + int(m)? as f64 * 60.0 + float(s)?,
        [m, s] => int(m)? as f64 * 60.0 + float(s)?,
        [p0] => float(p0)?,
        _ => return Ok(None),
    };
    Ok(Some(seconds.max(0.0)))
}

pub fn format_seconds(total: f64) -> String {
    let total = if total.is_finite() && total > 0.0 { total } else { 0.0 };
    let hundredths_total = (total * 100.0).round() as u64;
    let hundredths = hundredths_total % 100;
    let secs = hundredths_total / 100;
    format!("{:02}:{:02}:{:02}:{:02}", secs / 3600, (secs / 60) % 60, secs % 60, hundredths)
}

/// Removes characters Windows file names cannot hold; never empty.
pub fn sanitize_name(name: &str) -> String {
    let cleaned: String = name.chars().filter(|c| !"\\/*?:\"<>|".contains(*c)).collect();
    let mut clean = cleaned.trim().trim_end_matches(['.', ' ']).to_string();
    if clean.chars().count() > 180 {
        clean = clean.chars().take(180).collect::<String>().trim_end_matches(['.', ' ']).to_string();
    }
    if clean.is_empty() { "media".to_string() } else { clean }
}

/// A file name without the extension, unique inside the folder: "name", "name (1)", ...
pub fn unique_base_name(folder: &Path, base: &str) -> String {
    let clean = sanitize_name(base);
    if !folder.exists() {
        return clean;
    }
    let mut stems = std::collections::HashSet::new();
    let Ok(entries) = std::fs::read_dir(folder) else { return clean };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if path.is_file() && !PARTIAL_SUFFIXES.iter().any(|s| name.ends_with(s)) {
            if let Some(stem) = path.file_stem() {
                stems.insert(stem.to_string_lossy().to_lowercase());
            }
        }
    }
    if !stems.contains(&clean.to_lowercase()) {
        return clean;
    }
    let mut counter = 1;
    while stems.contains(&format!("{clean} ({counter})").to_lowercase()) {
        counter += 1;
    }
    format!("{clean} ({counter})")
}

fn modified(path: &Path) -> f64 {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

/// Newest finished file in `folder`, filtered by exact stem or by modification time.
pub fn find_output_file(folder: &Path, stem: Option<&str>, since: f64, suffixes: Option<&[&str]>) -> String {
    let Ok(entries) = std::fs::read_dir(folder) else { return String::new() };
    let mut best: Option<(f64, PathBuf)> = None;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let ext = path
            .extension()
            .map(|e| format!(".{}", e.to_string_lossy().to_lowercase()))
            .unwrap_or_default();
        if PARTIAL_SUFFIXES.contains(&ext.as_str()) {
            continue;
        }
        if let Some(allowed) = suffixes {
            if !allowed.contains(&ext.as_str()) {
                continue;
            }
        }
        let file_stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        let time = modified(&path);
        match stem {
            Some(wanted) if file_stem != wanted => continue,
            None if time < since => continue,
            _ => {}
        }
        if best.as_ref().map_or(true, |(t, _)| time > *t) {
            best = Some((time, path));
        }
    }
    best.and_then(|(_, p)| p.file_name().map(|n| n.to_string_lossy().to_string())).unwrap_or_default()
}

pub fn is_bot_check(text: &str) -> bool {
    let t = text.to_lowercase();
    ["not a bot", "confirm you", "sign in"].iter().any(|k| t.contains(k))
}

/// Turns a raw yt-dlp error into a short message in the user's language.
pub fn friendly_error(raw: &str, lang: &str) -> String {
    let he = lang == "he";
    if raw.trim().is_empty() {
        return if he { "שגיאה בעיבוד הקישור. אנא נסה שוב." } else { "Error processing link. Please try again." }.into();
    }
    let err = raw.trim();
    let low = err.to_lowercase();
    let pick = |h: &str, r: &str, e: &str| -> String {
        match lang {
            "he" => h,
            "ru" => r,
            _ => e,
        }
        .to_string()
    };
    let has = |keys: &[&str]| keys.iter().any(|k| low.contains(k));

    if has(&["not a bot", "confirm you", "sign in", "captcha"]) {
        return pick(
            "יוטיוב חוסם זמנית את החיבור הזה בגלל יותר מדי בקשות. בדרך כלל זה עובר תוך כמה שעות.",
            "YouTube временно ограничил это подключение из-за большого числа запросов. Обычно это проходит за несколько часов.",
            "YouTube is temporarily blocking this connection after too many requests. It usually passes within a few hours.",
        );
    }
    if has(&["timed out", "timeout"]) {
        return pick(
            "החיבור לשרת ארך זמן רב מדי (פסק זמן). אנא בדוק את החיבור לרשת ונסה שוב.",
            "Превышено время ожидания ответа сервера. Проверьте подключение к сети.",
            "Connection timed out. Please check your network and try again.",
        );
    }
    if has(&["private video"]) {
        return pick(
            "סרטון זה מוגדר כפרטי ואינו פתוח להורדה.",
            "Это приватное видео, доступ к нему ограничен.",
            "This video is private and cannot be downloaded.",
        );
    }
    if has(&["unavailable", "not available", "removed"]) {
        return pick(
            "הסרטון אינו זמין (ייתכן שנמחק, הוגדר כפרטי, או חסום באזורך).",
            "Видео недоступно (удалено, скрыто или заблокировано в вашем регионе).",
            "This video is unavailable (deleted, private, or region-blocked).",
        );
    }
    if has(&["429", "too many requests"]) {
        return pick(
            "נשלחו יותר מדי בקשות בזמן קצר. אנא המתן כדקה ונסה שוב.",
            "Слишком много запросов. Пожалуйста, подождите минуту и повторите попытку.",
            "Too many requests. Please wait a minute and try again.",
        );
    }
    if has(&["members-only"]) {
        return pick(
            "סרטון זה מיועד לחברי מועדון הערוץ בלבד.",
            "Это видео доступно только для спонсоров канала.",
            "This video is available to channel members only.",
        );
    }
    if has(&["is not a valid url", "incomplete"]) {
        return pick(
            "כתובת הקישור שהוזנה אינה תקינה.",
            "Некорректная ссылка на медиа.",
            "The provided link is invalid.",
        );
    }

    static URLS: OnceLock<Regex> = OnceLock::new();
    static TAG: OnceLock<Regex> = OnceLock::new();
    static USE: OnceLock<Regex> = OnceLock::new();
    static WS: OnceLock<Regex> = OnceLock::new();
    let mut clean = re(&URLS, r"https?://\S+").replace_all(err, "").to_string();
    clean = re(&TAG, r"ERROR:\s*\[[^\]]+\]\s*").replace_all(&clean, "").to_string();
    clean = re(&USE, r"Use --\S+").replace_all(&clean, "").to_string();
    clean = re(&WS, r"\s+").replace_all(&clean, " ").to_string();
    let mut clean = clean.trim_matches(|c: char| " :.-".contains(c)).to_string();
    if clean.chars().count() > 120 {
        clean = format!("{}...", clean.chars().take(120).collect::<String>());
    }
    if clean.is_empty() {
        return if he { "שגיאה בשליפת פרטי הקישור" } else { "Error retrieving media details" }.into();
    }
    clean
}

/// A YouTube video id from an address, or None.
pub fn youtube_video_id(raw: &str) -> Option<String> {
    let parsed = url::Url::parse(raw).ok()?;
    let host = parsed.host_str()?.to_lowercase();
    let mut found = String::new();
    if host == "youtu.be" {
        found = parsed.path().trim_start_matches('/').split('/').next().unwrap_or("").to_string();
    } else if host == "youtube.com" || host.ends_with(".youtube.com") {
        static PATH: OnceLock<Regex> = OnceLock::new();
        if let Some(c) = re(&PATH, r"^/(?:shorts|live|embed)/([^/]+)").captures(parsed.path()) {
            found = c[1].to_string();
        } else if let Some((_, v)) = parsed.query_pairs().find(|(k, _)| k == "v") {
            found = v.to_string();
        }
    }
    static ID: OnceLock<Regex> = OnceLock::new();
    re(&ID, r"^[A-Za-z0-9_-]{11}$").is_match(&found).then_some(found)
}

/// Human size used by the history list.
pub fn human_size(bytes: u64) -> String {
    let mb = bytes as f64 / (1024.0 * 1024.0);
    if mb >= 1.0 { format!("{mb:.2} MB") } else { format!("{:.1} KB", bytes as f64 / 1024.0) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_are_checked() {
        assert_eq!(normalize_url(" https://a.com/x ").as_deref(), Some("https://a.com/x"));
        assert_eq!(normalize_url("youtube.com/watch?v=1").as_deref(), Some("https://youtube.com/watch?v=1"));
        assert_eq!(normalize_url("--exec=calc"), None);
        assert_eq!(normalize_url("file:///c:/x"), None);
        assert_eq!(normalize_url("a b"), None);
        assert_eq!(normalize_url(""), None);
        assert_eq!(normalize_url("ftp://a.com"), None);
    }

    #[test]
    fn times_parse_like_python() {
        assert_eq!(parse_time_to_seconds("").unwrap(), None);
        assert_eq!(parse_time_to_seconds("90").unwrap(), Some(90.0));
        // the Python version reads MM:SS:CC when the first part is under 60 (kept for parity)
        assert_eq!(parse_time_to_seconds("01:30:00").unwrap(), Some(5400.0));
        assert_eq!(parse_time_to_seconds("2:00:00:00").unwrap(), Some(7200.0));
        assert_eq!(parse_time_to_seconds("00:01:30:50").unwrap(), Some(90.5));
        assert_eq!(parse_time_to_seconds("1:30").unwrap(), Some(90.0));
        assert_eq!(parse_time_to_seconds("01:30").unwrap(), Some(90.0));
        assert_eq!(parse_time_to_seconds("0:05").unwrap(), Some(5.0));
        assert_eq!(parse_time_to_seconds("1:30.5").unwrap(), Some(90.5));
        assert_eq!(parse_time_to_seconds("1:02:03").unwrap(), Some(3723.0));
        assert_eq!(parse_time_to_seconds("00.01.30.50").unwrap(), Some(90.5));
        assert_eq!(parse_time_to_seconds("00:00:10:500").unwrap(), Some(10.5));
        assert!(parse_time_to_seconds("abc").is_err());
        assert_eq!(parse_time_to_seconds("-5").unwrap(), Some(0.0));
    }

    #[test]
    fn seconds_are_formatted() {
        assert_eq!(format_seconds(3725.25), "01:02:05:25");
        assert_eq!(format_seconds(0.0), "00:00:00:00");
        assert_eq!(format_seconds(-3.0), "00:00:00:00");
    }

    #[test]
    fn names_are_clean_and_unique() {
        assert_eq!(sanitize_name("a/b:c*?.. "), "abc");
        assert_eq!(sanitize_name("///"), "media");
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("clip.mp4"), b"x").unwrap();
        std::fs::write(dir.path().join("clip (1).mp4"), b"x").unwrap();
        std::fs::write(dir.path().join("half.mp4.part"), b"x").unwrap();
        assert_eq!(unique_base_name(dir.path(), "clip"), "clip (2)");
        assert_eq!(unique_base_name(dir.path(), "other"), "other");
        assert_eq!(unique_base_name(dir.path(), "half.mp4"), "half.mp4");
    }

    #[test]
    fn output_file_is_found_by_stem_or_age() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.mp4"), b"x").unwrap();
        std::fs::write(dir.path().join("a.mp4.part"), b"x").unwrap();
        assert_eq!(find_output_file(dir.path(), Some("a"), 0.0, None), "a.mp4");
        assert_eq!(find_output_file(dir.path(), None, 0.0, Some(&[".png"])), "");
        assert_eq!(find_output_file(dir.path(), None, 0.0, None), "a.mp4");
    }

    #[test]
    fn versions_compare() {
        assert!(parse_version("1.10.0") > parse_version("1.9.9"));
        assert!(parse_version("2.0.0") > parse_version("1.5.3"));
    }

    #[test]
    fn errors_are_friendly() {
        assert!(friendly_error("Sign in to confirm you're not a bot", "en").contains("temporarily blocking"));
        assert!(friendly_error("Private video", "he").contains("פרטי"));
        assert_eq!(friendly_error("ERROR: [youtube] abc: boom https://x.y/z", "en"), "abc: boom");
        assert!(is_bot_check("Sign in to confirm"));
    }

    #[test]
    fn youtube_ids() {
        assert_eq!(youtube_video_id("https://youtu.be/dQw4w9WgXcQ").as_deref(), Some("dQw4w9WgXcQ"));
        assert_eq!(youtube_video_id("https://www.youtube.com/watch?v=dQw4w9WgXcQ").as_deref(), Some("dQw4w9WgXcQ"));
        assert_eq!(youtube_video_id("https://www.youtube.com/shorts/dQw4w9WgXcQ").as_deref(), Some("dQw4w9WgXcQ"));
        assert_eq!(youtube_video_id("https://example.com/watch?v=dQw4w9WgXcQ"), None);
    }

    #[test]
    fn image_urls() {
        assert!(is_direct_image_url("https://a.com/x.PNG?w=1"));
        assert!(!is_direct_image_url("https://a.com/watch"));
    }
}
