//! The HTTP API the phone talks to (a port of the Flask app in phone.py).

use super::crypto::ct_eq;
use super::urlcheck;
use super::{
    AUDIO_QUALITIES, DEVICE_HEADER, MAX_ACTIVE_JOBS, MAX_PARALLEL_CHECKS, MAX_TRIM_SECONDS,
    MEDIA_TYPES, PHONE_PAGE_ORIGIN, PhoneService, device_secret_ok, now,
};
use axum::body::{Body, Bytes};
use axum::extract::{DefaultBodyLimit, Path, Request, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, header};
use axum::middleware::{Next, from_fn_with_state};
use axum::response::{IntoResponse, Json, Response};
use axum::routing::{get, post};
use axum::Router;
use regex::Regex;
use serde_json::{Map, Value, json};
use std::io::SeekFrom;
use std::sync::atomic::Ordering;
use std::sync::{Arc, OnceLock};
use tokio::io::{AsyncReadExt, AsyncSeekExt};

type Svc = Arc<PhoneService>;

#[derive(Clone)]
struct DeviceId(String);

fn local_path_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"[A-Za-z]:[\\/]|\\").expect("static regex"))
}

fn quality_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[1-9][0-9]{2,3}$").expect("static regex"))
}

fn reply(status: StatusCode, value: Value) -> Response {
    (status, Json(value)).into_response()
}

fn fail(status: StatusCode, code: &str) -> Response {
    reply(status, json!({"success": false, "code": code}))
}

async fn blocking<F: FnOnce() -> Response + Send + 'static>(f: F) -> Response {
    tokio::task::spawn_blocking(f)
        .await
        .unwrap_or_else(|_| reply(StatusCode::INTERNAL_SERVER_ERROR, json!({"success": false})))
}

pub(super) fn router(svc: Svc) -> Router {
    Router::new()
        .route("/api/ping", get(ping))
        .route("/api/pair", post(pair))
        .route("/api/inspect", post(inspect))
        .route("/api/search", post(search))
        .route("/api/image-size", post(image_size))
        .route("/api/download", post(download))
        .route("/api/jobs/{job_id}", get(progress))
        .route("/api/jobs/{job_id}/cancel", post(cancel))
        .route("/file/{job_id}/{token}", get(save_file))
        .layer(DefaultBodyLimit::max(8 * 1024))
        .layer(from_fn_with_state(svc.clone(), gate))
        .with_state(svc)
}

fn add_headers(headers: &mut HeaderMap) {
    let set = |headers: &mut HeaderMap, name: HeaderName, value: String| {
        if let Ok(v) = HeaderValue::from_str(&value) {
            headers.insert(name, v);
        }
    };
    set(headers, header::ACCESS_CONTROL_ALLOW_ORIGIN, PHONE_PAGE_ORIGIN.into());
    set(
        headers,
        header::ACCESS_CONTROL_ALLOW_HEADERS,
        format!("Authorization, Content-Type, {DEVICE_HEADER}"),
    );
    set(headers, header::ACCESS_CONTROL_ALLOW_METHODS, "GET, POST".into());
    set(headers, header::CACHE_CONTROL, "no-store".into());
    set(headers, header::X_CONTENT_TYPE_OPTIONS, "nosniff".into());
}

fn device_header(headers: &HeaderMap) -> Option<String> {
    headers.get(DEVICE_HEADER).and_then(|v| v.to_str().ok()).map(str::to_string)
}

/// Pairing and authorisation, before any handler runs (Flask's before_request).
async fn gate(State(svc): State<Svc>, mut req: Request, next: Next) -> Response {
    let mut response = if req.method() == Method::OPTIONS {
        StatusCode::NO_CONTENT.into_response()
    } else if req.uri().path().starts_with("/api/") {
        let path = req.uri().path().to_string();
        let headers = req.headers().clone();
        let checked = {
            let svc = svc.clone();
            tokio::task::spawn_blocking(move || authorize(&svc, &path, &headers)).await
        };
        match checked {
            Ok(Ok(device)) => {
                if let Some(id) = device {
                    req.extensions_mut().insert(DeviceId(id));
                }
                next.run(req).await
            }
            Ok(Err(response)) => response,
            Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
        }
    } else {
        next.run(req).await
    };
    add_headers(response.headers_mut());
    response
}

/// Ok(Some(device id)) for an approved phone, Ok(None) for the two open endpoints.
fn authorize(svc: &PhoneService, path: &str, headers: &HeaderMap) -> Result<Option<String>, Response> {
    let sent = headers.get(header::AUTHORIZATION).map(|v| v.as_bytes()).unwrap_or(b"");
    let expected = format!("Bearer {}", svc.api_token());
    if !ct_eq(sent, expected.as_bytes()) {
        return Err(StatusCode::UNAUTHORIZED.into_response());
    }
    // These two are all that a phone can reach before it is approved
    if path == "/api/ping" || path == "/api/pair" {
        return Ok(None);
    }
    match svc.device_for(device_header(headers).as_deref()) {
        Some(id) => Ok(Some(id)),
        None => Err(fail(StatusCode::FORBIDDEN, "not_approved")),
    }
}

/// The request body as a JSON object; anything else is an empty object (Flask's get_json(silent=True)).
fn json_body(headers: &HeaderMap, body: &Bytes) -> Map<String, Value> {
    let mime = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|v| v.split(';').next().unwrap_or("").trim().to_ascii_lowercase())
        .unwrap_or_default();
    let is_json = mime == "application/json" || (mime.starts_with("application/") && mime.ends_with("+json"));
    if !is_json {
        return Map::new();
    }
    match serde_json::from_slice::<Value>(body) {
        Ok(Value::Object(map)) => map,
        _ => Map::new(),
    }
}

fn falsy(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::Bool(b) => !b,
        Value::Number(n) => n.as_f64() == Some(0.0),
        Value::String(s) => s.is_empty(),
        Value::Array(a) => a.is_empty(),
        Value::Object(o) => o.is_empty(),
    }
}

fn text_of(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// The address a phone sent, if it may be used.
fn read_url(svc: &PhoneService, data: &Map<String, Value>) -> Option<String> {
    let raw = match data.get("url") {
        Some(v) if !falsy(v) => text_of(v),
        _ => String::new(),
    };
    let url: String = raw.trim().chars().take(2048).collect();
    let (scheme, _) = urlcheck::split(&url);
    if !matches!(scheme.as_str(), "http" | "https") || url.chars().any(char::is_whitespace) || !(svc.public_check)(&url) {
        return None;
    }
    Some(url)
}

/// Holds one of the parallel "check a link" places; fails fast when none is free.
struct CheckSlot<'a>(&'a PhoneService);

impl<'a> CheckSlot<'a> {
    fn acquire(svc: &'a PhoneService) -> Option<CheckSlot<'a>> {
        let before = svc.checks.fetch_add(1, Ordering::SeqCst);
        if before >= MAX_PARALLEL_CHECKS {
            svc.checks.fetch_sub(1, Ordering::SeqCst);
            return None;
        }
        Some(CheckSlot(svc))
    }
}

impl Drop for CheckSlot<'_> {
    fn drop(&mut self) {
        self.0.checks.fetch_sub(1, Ordering::SeqCst);
    }
}

pub(super) fn valid_quality(media_type: &str, quality: Option<&Value>) -> String {
    if media_type == "audio" {
        return match quality.and_then(Value::as_str) {
            Some(q) if AUDIO_QUALITIES.contains(&q) => q.to_string(),
            _ => AUDIO_QUALITIES[0].to_string(),
        };
    }
    if media_type == "video" {
        let text = match quality {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Number(n)) if n.is_i64() || n.is_u64() => n.to_string(),
            _ => String::new(),
        };
        if quality_re().is_match(&text) {
            return text;
        }
    }
    "best".to_string()
}

/// Download parameters for cutting a section. Seconds; either side may be missing.
pub(super) fn trim_settings(start: Option<&Value>, end: Option<&Value>) -> Result<Map<String, Value>, ()> {
    let missing = |v: Option<&Value>| v.is_none_or(Value::is_null);
    let mut out = Map::new();
    if missing(start) && missing(end) {
        return Ok(out);
    }
    let number = |v: Option<&Value>| -> Result<Option<f64>, ()> {
        match v {
            None | Some(Value::Null) => Ok(None),
            Some(Value::Number(n)) => match n.as_f64() {
                Some(f) if (0.0..=MAX_TRIM_SECONDS).contains(&f) => Ok(Some(f)),
                _ => Err(()),
            },
            Some(_) => Err(()),
        }
    };
    let (s, e) = (number(start)?, number(end)?);
    if let Some(e) = e {
        if e <= s.unwrap_or(0.0) {
            return Err(());
        }
    }
    out.insert("trim_enabled".into(), json!(true));
    out.insert("start_time".into(), json!(s.map_or(String::new(), |v| format!("{v:.2}"))));
    out.insert("end_time".into(), json!(e.map_or(String::new(), |v| format!("{v:.2}"))));
    Ok(out)
}

// ----- handlers -----

async fn ping(State(svc): State<Svc>, headers: HeaderMap) -> Response {
    blocking(move || {
        let approved = svc.device_for(device_header(&headers).as_deref()).is_some();
        reply(
            StatusCode::OK,
            json!({"success": true, "version": svc.host.app_version(), "approved": approved}),
        )
    })
    .await
}

async fn pair(State(svc): State<Svc>, headers: HeaderMap, body: Bytes) -> Response {
    blocking(move || {
        let secret = device_header(&headers).unwrap_or_default();
        if !device_secret_ok(&secret) {
            return fail(StatusCode::BAD_REQUEST, "bad_device");
        }
        let data = json_body(&headers, &body);
        let code = data.get("code").filter(|v| !falsy(v)).map(text_of);
        let name = data.get("name").filter(|v| !falsy(v)).map(text_of);
        let status = svc.connect_phone(&secret, code.as_deref(), name.as_deref());
        reply(StatusCode::OK, json!({"success": true, "status": status}))
    })
    .await
}

async fn inspect(State(svc): State<Svc>, headers: HeaderMap, body: Bytes) -> Response {
    blocking(move || {
        let Some(url) = read_url(&svc, &json_body(&headers, &body)) else {
            return fail(StatusCode::BAD_REQUEST, "bad_url");
        };
        let Some(_slot) = CheckSlot::acquire(&svc) else {
            return fail(StatusCode::TOO_MANY_REQUESTS, "busy_check");
        };
        match svc.host.inspect(&url) {
            Ok(info) => reply(StatusCode::OK, json!({"success": true, "info": info})),
            Err(message) => {
                if message.contains("suitable extractor") {
                    return fail(StatusCode::BAD_REQUEST, "unsupported");
                }
                let error = if local_path_re().is_match(&message) { None } else { Some(message) };
                reply(StatusCode::BAD_REQUEST, json!({"success": false, "code": "failed", "error": error}))
            }
        }
    })
    .await
}

async fn search(State(svc): State<Svc>, headers: HeaderMap, body: Bytes) -> Response {
    blocking(move || {
        let data = json_body(&headers, &body);
        let query: String = data.get("query").map(text_of).unwrap_or_default().trim().chars().take(100).collect();
        if query.is_empty() {
            return fail(StatusCode::BAD_REQUEST, "no_url");
        }
        let Some(_slot) = CheckSlot::acquire(&svc) else {
            return fail(StatusCode::TOO_MANY_REQUESTS, "busy_check");
        };
        let offset = (data.get("offset").and_then(Value::as_u64).unwrap_or(0) as usize).min(SEARCH_MAX_OFFSET);
        match svc.host.search(&query, offset) {
            Ok(results) => {
                let more = results.len() >= SEARCH_PAGE && offset < SEARCH_MAX_OFFSET;
                reply(StatusCode::OK, json!({"success": true, "results": results, "more": more}))
            }
            Err(message) => reply(StatusCode::BAD_GATEWAY, json!({"success": false, "code": "failed", "error": message})),
        }
    })
    .await
}

const SEARCH_PAGE: usize = crate::ytdlp::SEARCH_PAGE;
const SEARCH_MAX_OFFSET: usize = crate::ytdlp::SEARCH_MAX_OFFSET;

async fn image_size(State(svc): State<Svc>, headers: HeaderMap, body: Bytes) -> Response {
    blocking(move || {
        let Some(url) = read_url(&svc, &json_body(&headers, &body)) else {
            return fail(StatusCode::BAD_REQUEST, "bad_url");
        };
        let Some(_slot) = CheckSlot::acquire(&svc) else {
            return fail(StatusCode::TOO_MANY_REQUESTS, "busy_check");
        };
        reply(StatusCode::OK, json!({"success": true, "size": svc.host.image_size(&url)}))
    })
    .await
}

async fn download(
    State(svc): State<Svc>,
    axum::Extension(DeviceId(device_id)): axum::Extension<DeviceId>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    blocking(move || {
        let data = json_body(&headers, &body);
        let Some(url) = read_url(&svc, &data) else {
            return fail(StatusCode::BAD_REQUEST, "bad_url");
        };
        let media_type = match data.get("media_type").and_then(Value::as_str) {
            Some(m) if MEDIA_TYPES.contains(&m) => m,
            _ => "video",
        };
        let quality = valid_quality(media_type, data.get("quality"));
        let trim = if media_type == "image" {
            Map::new()
        } else {
            match trim_settings(data.get("start"), data.get("end")) {
                Ok(t) => t,
                Err(()) => return fail(StatusCode::BAD_REQUEST, "bad_time"),
            }
        };

        let mut st = svc.lock();
        let active = st.jobs.keys().filter(|j| svc.is_active(j)).count();
        if active >= MAX_ACTIVE_JOBS {
            return fail(StatusCode::TOO_MANY_REQUESTS, "busy");
        }
        let folder = svc.files_dir.join(hex::encode(super::random_bytes::<8>()));
        if std::fs::create_dir_all(&folder).is_err() {
            return fail(StatusCode::INTERNAL_SERVER_ERROR, "failed");
        }
        let mut params = Map::new();
        params.insert("url".into(), json!(url));
        params.insert("media_type".into(), json!(media_type));
        params.insert("quality".into(), json!(quality));
        params.insert("custom_dir".into(), json!(folder.to_string_lossy()));
        params.insert("phone_compatible".into(), json!(true));
        params.extend(trim);
        // The name the phone chose for the file (the app removes characters Windows cannot hold)
        if let Some(name) = data.get("filename").and_then(Value::as_str) {
            let name: String = name.chars().filter(|c| !c.is_control()).collect::<String>().trim().chars().take(100).collect();
            if !name.is_empty() {
                params.insert("custom_filename".into(), json!(name));
            }
        }
        let job_id = svc.host.start_job(Value::Object(params));
        let token = super::b64url(&super::random_bytes::<24>());
        st.jobs.insert(job_id.clone(), token);
        st.owners.insert(job_id.clone(), device_id);
        st.started.insert(job_id.clone(), (now(), folder));
        reply(StatusCode::OK, json!({"success": true, "job_id": job_id}))
    })
    .await
}

async fn progress(
    State(svc): State<Svc>,
    axum::Extension(DeviceId(device_id)): axum::Extension<DeviceId>,
    Path(job_id): Path<String>,
) -> Response {
    blocking(move || {
        let (mine, token) = {
            let st = svc.lock();
            (st.owners.get(&job_id) == Some(&device_id), st.jobs.get(&job_id).cloned())
        };
        let job = if mine { svc.host.get_job(&job_id) } else { None };
        let Some(job) = job else { return fail(StatusCode::NOT_FOUND, "unknown_job") };
        let mut error = job.error.clone();
        let mut result = Map::new();
        if error.as_deref().is_some_and(|e| e.contains("suitable extractor")) {
            result.insert("code".into(), json!("unsupported"));
        }
        // Error texts can quote folders of the computer, including the Windows user name
        if error.as_deref().is_some_and(|e| local_path_re().is_match(e)) {
            error = None;
        }
        let mut status = job.status.clone();
        // yt-dlp reports success when a limit made it skip the video
        if status == "completed" && job.filename.is_empty() {
            status = "error".into();
        }
        result.insert("status".into(), json!(status));
        result.insert("progress".into(), json!(job.progress));
        result.insert("filename".into(), json!(job.filename));
        result.insert("error".into(), json!(error));
        if status == "completed" {
            if let Some(token) = token {
                result.insert("file".into(), json!(format!("/file/{job_id}/{token}")));
            }
        }
        reply(StatusCode::OK, json!({"success": true, "job": result}))
    })
    .await
}

async fn cancel(
    State(svc): State<Svc>,
    axum::Extension(DeviceId(device_id)): axum::Extension<DeviceId>,
    Path(job_id): Path<String>,
) -> Response {
    blocking(move || {
        if svc.lock().owners.get(&job_id) != Some(&device_id) {
            return fail(StatusCode::NOT_FOUND, "unknown_job");
        }
        svc.host.cancel_job(&job_id);
        reply(StatusCode::OK, json!({"success": true}))
    })
    .await
}

fn not_found() -> Response {
    StatusCode::NOT_FOUND.into_response()
}

fn content_type_for(name: &str) -> &'static str {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "mkv" => "video/x-matroska",
        "mov" => "video/quicktime",
        "mp3" => "audio/mpeg",
        "m4a" => "audio/mp4",
        "ogg" | "opus" => "audio/ogg",
        "wav" => "audio/x-wav",
        "flac" => "audio/flac",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        _ => "application/octet-stream",
    }
}

fn percent_encode(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn content_disposition(name: &str) -> String {
    let fallback: String = name
        .chars()
        .map(|c| if c.is_ascii() && !c.is_ascii_control() && c != '"' && c != '\\' { c } else { '_' })
        .collect();
    format!("attachment; filename=\"{fallback}\"; filename*=UTF-8''{}", percent_encode(name))
}

/// A single `bytes=a-b` range: Some(Some((start, end))) when valid, Some(None) when not satisfiable.
fn parse_range(value: &str, len: u64) -> Option<Option<(u64, u64)>> {
    let spec = value.trim().strip_prefix("bytes=")?;
    if spec.contains(',') {
        return None; // several ranges: serve the whole file
    }
    let (a, b) = spec.split_once('-')?;
    let (start, end) = if a.is_empty() {
        let suffix: u64 = b.parse().ok()?;
        if suffix == 0 {
            return Some(None);
        }
        (len.saturating_sub(suffix), len.saturating_sub(1))
    } else {
        let start: u64 = a.parse().ok()?;
        let end = if b.is_empty() { len.saturating_sub(1) } else { b.parse::<u64>().ok()?.min(len.saturating_sub(1)) };
        (start, end)
    };
    if len == 0 || start >= len || start > end {
        return Some(None);
    }
    Some(Some((start, end)))
}

async fn save_file(State(svc): State<Svc>, Path((job_id, token)): Path<(String, String)>, headers: HeaderMap) -> Response {
    // A plain link, so no Authorization header: the unguessable token is the permission
    let found = {
        let svc = svc.clone();
        tokio::task::spawn_blocking(move || locate_file(&svc, &job_id, &token)).await.ok().flatten()
    };
    let Some(path) = found else { return not_found() };
    let Ok(mut file) = tokio::fs::File::open(&path).await else { return not_found() };
    let Ok(meta) = file.metadata().await else { return not_found() };
    let len = meta.len();
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();

    let range = headers.get(header::RANGE).and_then(|v| v.to_str().ok()).and_then(|v| parse_range(v, len));
    let (status, start, count) = match range {
        Some(Some((start, end))) => (StatusCode::PARTIAL_CONTENT, start, end - start + 1),
        Some(None) => {
            let mut response = StatusCode::RANGE_NOT_SATISFIABLE.into_response();
            if let Ok(v) = HeaderValue::from_str(&format!("bytes */{len}")) {
                response.headers_mut().insert(header::CONTENT_RANGE, v);
            }
            return response;
        }
        None => (StatusCode::OK, 0, len),
    };
    if start > 0 && file.seek(SeekFrom::Start(start)).await.is_err() {
        return not_found();
    }
    let stream = tokio_util::io::ReaderStream::new(file.take(count));
    let mut response = Response::new(Body::from_stream(stream));
    *response.status_mut() = status;
    let h = response.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type_for(&name)));
    h.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    if let Ok(v) = HeaderValue::from_str(&count.to_string()) {
        h.insert(header::CONTENT_LENGTH, v);
    }
    if let Ok(v) = HeaderValue::from_str(&content_disposition(&name)) {
        h.insert(header::CONTENT_DISPOSITION, v);
    }
    if status == StatusCode::PARTIAL_CONTENT {
        if let Ok(v) = HeaderValue::from_str(&format!("bytes {}-{}/{len}", start, start + count - 1)) {
            h.insert(header::CONTENT_RANGE, v);
        }
    }
    response
}

/// The file behind a download link, only if the token fits and it lies inside the phone folder.
fn locate_file(svc: &PhoneService, job_id: &str, token: &str) -> Option<std::path::PathBuf> {
    let expected = svc.lock().jobs.get(job_id).cloned()?;
    if !ct_eq(token.as_bytes(), expected.as_bytes()) {
        return None;
    }
    let job = svc.host.get_job(job_id)?;
    if job.status != "completed" || job.filename.is_empty() {
        return None;
    }
    let name = std::path::Path::new(&job.filename).file_name()?.to_owned();
    let path = std::path::Path::new(&job.dest_folder).join(name);
    if !path.is_file() {
        return None;
    }
    let root = svc.files_dir.canonicalize().ok()?;
    let resolved = path.canonicalize().ok()?;
    if resolved.ancestors().skip(1).any(|a| a == root) { Some(resolved) } else { None }
}
