//! The local web server the window talks to: same routes and answers as the Python (Flask) version.

use crate::app::{App, UiCommand};
use crate::config::{APP_VERSION, ensure_default_subfolders};
use crate::util::{INVALID_URL_MSG, PARTIAL_SUFFIXES, human_size, normalize_url, parse_time_to_seconds};
use axum::{
    Router,
    body::Bytes,
    extract::{Path as UrlPath, Request, State},
    http::{StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use rust_embed::RustEmbed;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;

#[derive(RustEmbed)]
#[folder = "assets/"]
struct Assets;

type Shared = Arc<App>;
type Reply = Response;

fn reply(status: u16, body: Value) -> Reply {
    (StatusCode::from_u16(status).unwrap_or(StatusCode::OK), axum::Json(body)).into_response()
}

fn ok(body: Value) -> Reply {
    reply(200, body)
}

fn fail(status: u16, message: impl Into<String>) -> Reply {
    reply(status, json!({"success": false, "error": message.into()}))
}

/// The request body as a JSON object, or {} for anything else (like Flask's silent get_json).
fn json_body(bytes: &Bytes) -> Value {
    match serde_json::from_slice::<Value>(bytes) {
        Ok(v) if v.is_object() => v,
        _ => json!({}),
    }
}

fn text(v: &Value, key: &str) -> String {
    v.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    tokio::task::spawn_blocking(f).await.ok()
}

fn content_type(path: &str) -> &'static str {
    match path.rsplit('.').next().unwrap_or("").to_lowercase().as_str() {
        "html" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "json" | "webmanifest" => "application/json",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "svg" => "image/svg+xml",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "ttf" => "font/ttf",
        _ => "application/octet-stream",
    }
}

fn asset(path: &str) -> Reply {
    match Assets::get(path) {
        Some(file) => (
            [(header::CONTENT_TYPE, content_type(path)), (header::CACHE_CONTROL, "no-cache")],
            file.data.into_owned(),
        )
            .into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

/// The server is for this app only: refuse requests that other websites send to it.
async fn block_foreign_requests(req: Request, next: Next) -> Response {
    let headers = req.headers();
    let host = headers.get(header::HOST).and_then(|h| h.to_str().ok()).unwrap_or("").to_string();
    let host_name = host.rsplit_once(':').map_or(host.as_str(), |(h, _)| h);
    if host_name != "127.0.0.1" && host_name != "localhost" {
        return StatusCode::FORBIDDEN.into_response();
    }
    if let Some(origin) = headers.get(header::ORIGIN).and_then(|h| h.to_str().ok()) {
        let netloc = origin.split_once("://").map_or(origin, |(_, rest)| rest).split('/').next().unwrap_or("");
        if netloc != host {
            return StatusCode::FORBIDDEN.into_response();
        }
    }
    if req.uri().path().starts_with("/api/")
        && headers.get("sec-fetch-site").and_then(|h| h.to_str().ok()) == Some("cross-site")
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    next.run(req).await
}

async fn index(State(app): State<Shared>) -> Reply {
    let cfg = app.cfg();
    let dir = if cfg.language == "he" { "rtl" } else { "ltr" };
    let Some(file) = Assets::get("templates/index.html") else { return StatusCode::NOT_FOUND.into_response() };
    let html = String::from_utf8_lossy(&file.data)
        .replace("{{ current_lang | default('he') }}", &cfg.language)
        .replace("{{ current_dir | default('rtl') }}", dir)
        .replace("{{ app_version | default('1.5.3') }}", APP_VERSION);
    ([(header::CONTENT_TYPE, "text/html; charset=utf-8"), (header::CACHE_CONTROL, "no-cache")], html).into_response()
}

async fn static_file(UrlPath(path): UrlPath<String>) -> Reply {
    if path.contains("..") {
        return StatusCode::NOT_FOUND.into_response();
    }
    asset(&format!("static/{path}"))
}

async fn app_icon() -> Reply {
    asset("app_icon.ico")
}

fn normpath(raw: &str) -> String {
    let mut p = raw.trim().to_string();
    if cfg!(windows) {
        p = p.replace('/', "\\");
    }
    while p.len() > 3 && (p.ends_with('\\') || p.ends_with('/')) {
        p.pop();
    }
    p
}

async fn config_get(State(app): State<Shared>) -> Reply {
    let fresh = crate::config::Config::load();
    if let Ok(mut c) = app.config.lock() {
        *c = fresh.clone();
    }
    ok(json!({"success": true, "config": fresh, "engines": crate::engines::engine_status()}))
}

async fn config_post(State(app): State<Shared>, body: Bytes) -> Reply {
    let data = json_body(&body);
    blocking(move || {
        let mut cfg = app.cfg();
        let mut moved = 0usize;
        let new_dir = text(&data, "default_download_dir");
        if !new_dir.trim().is_empty() {
            let norm = normpath(&new_dir);
            if let Err(e) = std::fs::create_dir_all(&norm) {
                return fail(400, format!("לא ניתן ליצור את התיקייה: {e}"));
            }
            let new_dir = PathBuf::from(&norm);
            ensure_default_subfolders(&new_dir, &cfg.language);
            let wants_move = data.get("move_old_downloads").and_then(Value::as_bool).unwrap_or(false);
            if wants_move {
                moved = crate::config::move_downloads(&cfg.download_dir(), &new_dir, &cfg.language);
            }
            cfg.default_download_dir = norm;
        }
        if let Some(lang) = data.get("language").and_then(Value::as_str) {
            let lang = lang.trim().to_lowercase();
            if ["he", "en", "ru"].contains(&lang.as_str()) {
                ensure_default_subfolders(&cfg.download_dir(), &lang);
                cfg.language = lang;
            }
        }
        if let Some(b) = data.get("hotkey_enabled") {
            cfg.hotkey_enabled = !matches!(b, Value::Null | Value::Bool(false)) && b != &json!(0) && b != &json!("");
        }
        if let Some(h) = data.get("hotkey").and_then(Value::as_str) {
            cfg.hotkey = h.trim().to_string();
        }
        if let Some(b) = data.get("autostart_enabled") {
            cfg.autostart_enabled = !matches!(b, Value::Null | Value::Bool(false)) && b != &json!(0) && b != &json!("");
        }
        cfg.save();
        crate::config::set_autostart(cfg.autostart_enabled && cfg.hotkey_enabled);
        app.ui(UiCommand::Hotkey { enabled: cfg.hotkey_enabled, text: cfg.hotkey.clone() });
        if let Ok(mut c) = app.config.lock() {
            *c = cfg.clone();
        }
        ok(json!({"success": true, "config": cfg, "moved": moved}))
    })
    .await
    .unwrap_or_else(|| fail(500, "internal error"))
}

async fn pending_url(State(app): State<Shared>) -> Reply {
    let url = app.pending_url.lock().ok().and_then(|mut u| u.take());
    ok(json!({"url": url}))
}

async fn show_window(State(app): State<Shared>) -> Reply {
    app.ui(UiCommand::Show);
    ok(json!({"success": true}))
}

async fn exit_app(State(app): State<Shared>) -> Reply {
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(200));
        if app.ui.get().is_some() {
            app.ui(UiCommand::Quit);
        } else {
            app.quit();
        }
    });
    ok(json!({"success": true}))
}

async fn select_folder(State(app): State<Shared>) -> Reply {
    blocking(move || {
        let initial = app.cfg().default_download_dir;
        let mut dialog = rfd::FileDialog::new().set_title("בחר תיקיית הורדות עבור RubyDown");
        if std::path::Path::new(&initial).is_dir() {
            dialog = dialog.set_directory(&initial);
        }
        match dialog.pick_folder() {
            Some(p) => ok(json!({"success": true, "selected_folder": normpath(&p.to_string_lossy())})),
            None => ok(json!({"success": false, "cancelled": true})),
        }
    })
    .await
    .unwrap_or_else(|| fail(500, "internal error"))
}

async fn update_check(State(app): State<Shared>) -> Reply {
    blocking(move || ok(app.update_check_json())).await.unwrap_or_else(|| fail(500, "internal error"))
}

async fn update_install(State(app): State<Shared>) -> Reply {
    match app.start_update() {
        Ok(()) => ok(json!({"success": true})),
        Err((status, msg)) => fail(status, msg),
    }
}

async fn update_status(State(app): State<Shared>) -> Reply {
    let s = app.update.lock().map(|s| s.clone()).unwrap_or_default();
    ok(json!({"status": s.status, "percent": s.percent, "error": s.error}))
}

async fn update_all(State(app): State<Shared>) -> Reply {
    blocking(move || ok(json!({"success": true, "results": app.update_all_json()})))
        .await
        .unwrap_or_else(|| fail(500, "internal error"))
}

async fn dependencies_status() -> Reply {
    ok(crate::engines::dependencies_json())
}

async fn dependencies_install() -> Reply {
    std::thread::spawn(crate::engines::auto_install_missing);
    ok(json!({"success": true, "message": "התקנת רכיבים החלה ברקע"}))
}

async fn inspect(State(app): State<Shared>, body: Bytes) -> Reply {
    let data = json_body(&body);
    let url = text(&data, "url");
    blocking(move || {
        let (status, body) = crate::ytdlp::inspect_pc(&url, &app.lang());
        reply(status, body)
    })
    .await
    .unwrap_or_else(|| fail(500, "internal error"))
}

async fn search(State(app): State<Shared>, body: Bytes) -> Reply {
    let data = json_body(&body);
    let query = text(&data, "query");
    let offset = data.get("offset").and_then(Value::as_u64).unwrap_or(0);
    blocking(move || {
        let (status, body) = crate::ytdlp::search_pc(&query, offset, &app.lang());
        reply(status, body)
    })
    .await
    .unwrap_or_else(|| fail(500, "internal error"))
}

async fn stream_preview(body: Bytes) -> Reply {
    let url = text(&json_body(&body), "url");
    blocking(move || {
        let (status, body) = crate::ytdlp::stream_preview(&url);
        reply(status, body)
    })
    .await
    .unwrap_or_else(|| fail(500, "internal error"))
}

async fn download(State(app): State<Shared>, body: Bytes) -> Reply {
    let mut params = json_body(&body);
    let url = text(&params, "url").trim().to_string();
    if url.is_empty() {
        return fail(400, "חסר קישור");
    }
    let Some(url) = normalize_url(&url) else { return fail(400, INVALID_URL_MSG) };
    params["url"] = json!(url);

    let trim = params.get("trim_enabled").is_some_and(|v| !matches!(v, Value::Null | Value::Bool(false)) && v != &json!(0) && v != &json!(""));
    if trim {
        let start = parse_time_to_seconds(&text(&params, "start_time"));
        let end = parse_time_to_seconds(&text(&params, "end_time"));
        let (Ok(start), Ok(end)) = (start, end) else {
            return fail(400, "זמן החיתוך אינו תקין. הפורמט: HH:MM:SS:MS");
        };
        if end.is_some_and(|e| e <= start.unwrap_or(0.0)) {
            return fail(400, "זמן הסיום חייב להיות אחרי זמן ההתחלה.");
        }
    }
    let id = app.create_job(params);
    ok(json!({"success": true, "job_id": id}))
}

async fn progress(State(app): State<Shared>, UrlPath(id): UrlPath<String>) -> Reply {
    match app.job_view(&id) {
        Some(job) => ok(json!({"success": true, "job": job})),
        None => fail(404, "Job not found"),
    }
}

async fn cancel_download(State(app): State<Shared>, body: Bytes) -> Reply {
    let id = text(&json_body(&body), "job_id");
    if app.cancel(&id) { ok(json!({"success": true})) } else { fail(404, "Job not found") }
}

async fn open_folder(State(app): State<Shared>, body: Bytes) -> Reply {
    let data = json_body(&body);
    blocking(move || {
        let filename = text(&data, "filename");
        let dir = text(&data, "folder");
        let default = app.cfg().default_download_dir;
        let target = normpath(if !dir.is_empty() && std::path::Path::new(&dir).is_dir() { &dir } else { &default });
        let spawn = |mut cmd: std::process::Command| cmd.spawn().map(|_| ()).map_err(|e| e.to_string());
        if cfg!(windows) {
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                let mut cmd = crate::engines::command("explorer.exe");
                if !filename.trim().is_empty() {
                    let clean = std::path::Path::new(filename.trim().trim_matches(|c| c == '"' || c == '\''))
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_default();
                    let file = PathBuf::from(&target).join(clean);
                    if file.exists() {
                        cmd.raw_arg(format!("/select,\"{}\"", file.display()));
                        return match spawn(cmd) {
                            Ok(()) => ok(json!({"success": true, "selected": file.to_string_lossy()})),
                            Err(e) => fail(500, e),
                        };
                    }
                }
                cmd.raw_arg(format!("\"{target}\""));
                return match spawn(cmd) {
                    Ok(()) => ok(json!({"success": true, "opened_folder": target})),
                    Err(e) => fail(500, e),
                };
            }
        }
        let mut cmd = std::process::Command::new(if cfg!(target_os = "macos") { "open" } else { "xdg-open" });
        cmd.arg(&target);
        match spawn(cmd) {
            Ok(()) => ok(json!({"success": true, "opened_folder": target})),
            Err(e) => fail(500, e),
        }
    })
    .await
    .unwrap_or_else(|| fail(500, "internal error"))
}

/// File types the "play" button may open. Anything else (programs, scripts) never is.
const PLAYABLE: [&str; 16] = [
    "mp4", "mkv", "webm", "mov", "avi", "mp3", "m4a", "wav", "flac", "ogg", "opus", "aac", "jpg", "jpeg", "png", "webp",
];

/// The downloaded file to open: only the bare file name counts, it must be a media file that exists
/// in the given download folder (or the default one).
pub fn playable_file(default_dir: &str, folder: &str, filename: &str) -> Option<PathBuf> {
    let name = std::path::Path::new(filename.trim().trim_matches(|c| c == '"' || c == '\''))
        .file_name()?
        .to_string_lossy()
        .to_string();
    let ext = std::path::Path::new(&name).extension()?.to_string_lossy().to_lowercase();
    if !PLAYABLE.contains(&ext.as_str()) {
        return None;
    }
    let dir = normpath(if !folder.is_empty() && std::path::Path::new(folder).is_dir() { folder } else { default_dir });
    let file = PathBuf::from(dir).join(name);
    file.is_file().then_some(file)
}

async fn open_file(State(app): State<Shared>, body: Bytes) -> Reply {
    let data = json_body(&body);
    blocking(move || {
        let default = app.cfg().default_download_dir;
        let Some(file) = playable_file(&default, &text(&data, "folder"), &text(&data, "filename")) else {
            return fail(404, "File not found");
        };
        #[cfg(windows)]
        let result = {
            use std::os::windows::process::CommandExt;
            let mut cmd = crate::engines::command("explorer.exe");
            cmd.raw_arg(format!("\"{}\"", file.display()));
            cmd.spawn().map(|_| ())
        };
        #[cfg(not(windows))]
        let result = std::process::Command::new(if cfg!(target_os = "macos") { "open" } else { "xdg-open" })
            .arg(&file)
            .spawn()
            .map(|_| ());
        match result {
            Ok(()) => ok(json!({"success": true})),
            Err(e) => fail(500, e.to_string()),
        }
    })
    .await
    .unwrap_or_else(|| fail(500, "internal error"))
}

fn walk(dir: &std::path::Path, out: &mut Vec<(std::time::SystemTime, PathBuf, u64)>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = entry.metadata() else { continue };
        if meta.is_dir() {
            walk(&path, out);
        } else if meta.is_file() {
            let ext = path.extension().map(|e| format!(".{}", e.to_string_lossy().to_lowercase())).unwrap_or_default();
            if !PARTIAL_SUFFIXES.contains(&ext.as_str()) {
                out.push((meta.modified().unwrap_or(std::time::UNIX_EPOCH), path, meta.len()));
            }
        }
    }
}

async fn history(State(app): State<Shared>) -> Reply {
    blocking(move || {
        let dir = app.cfg().download_dir();
        let mut files = Vec::new();
        if dir.exists() {
            walk(&dir, &mut files);
        }
        files.sort_by(|a, b| b.0.cmp(&a.0));
        let list: Vec<Value> = files
            .into_iter()
            .take(15)
            .map(|(time, path, size)| {
                let local: chrono::DateTime<chrono::Local> = time.into();
                json!({
                    "name": path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
                    "folder": path.parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_default(),
                    "size": human_size(size),
                    "modified": local.format("%d/%m/%Y %H:%M").to_string(),
                })
            })
            .collect();
        ok(json!({"success": true, "files": list}))
    })
    .await
    .unwrap_or_else(|| fail(500, "internal error"))
}

async fn phone_status(State(app): State<Shared>) -> Reply {
    blocking(move || {
        // Asked only while the phone settings are on screen, which is when new phones may connect
        app.phone().open_pairing();
        phone_reply(&app)
    })
    .await
    .unwrap_or_else(|| fail(500, "internal error"))
}

fn phone_reply(app: &App) -> Reply {
    let mut status = app.phone().status();
    if let Some(obj) = status.as_object_mut() {
        obj.insert("success".into(), json!(true));
    }
    ok(status)
}

async fn phone_devices(State(app): State<Shared>, UrlPath(action): UrlPath<String>, body: Bytes) -> Reply {
    let data = json_body(&body);
    blocking(move || {
        let id = text(&data, "id");
        match action.as_str() {
            "remove" => app.phone().remove_device(&id),
            "rename" => app.phone().rename_device(&id, data.get("name").and_then(Value::as_str)),
            _ => return StatusCode::NOT_FOUND.into_response(),
        }
        phone_reply(&app)
    })
    .await
    .unwrap_or_else(|| fail(500, "internal error"))
}

async fn phone_enable(State(app): State<Shared>, body: Bytes) -> Reply {
    let enabled = json_body(&body).get("enabled").is_some_and(|v| !matches!(v, Value::Null | Value::Bool(false)) && v != &json!(0) && v != &json!(""));
    blocking(move || {
        app.phone().set_enabled(enabled);
        phone_reply(&app)
    })
    .await
    .unwrap_or_else(|| fail(500, "internal error"))
}

async fn phone_new_code(State(app): State<Shared>) -> Reply {
    blocking(move || {
        app.phone().new_code();
        phone_reply(&app)
    })
    .await
    .unwrap_or_else(|| fail(500, "internal error"))
}

pub fn router(app: Shared) -> Router {
    Router::new()
        .route("/", get(index))
        .route("/app_icon.ico", get(app_icon))
        .route("/static/{*path}", get(static_file))
        .route("/api/config", get(config_get).post(config_post))
        .route("/api/show-window", post(show_window))
        .route("/api/pending-url", get(pending_url))
        .route("/api/exit-app", post(exit_app))
        .route("/api/select-folder", post(select_folder))
        .route("/api/update/check", get(update_check))
        .route("/api/update/install", post(update_install))
        .route("/api/update/status", get(update_status))
        .route("/api/update-all", post(update_all))
        .route("/api/dependencies/status", get(dependencies_status))
        .route("/api/dependencies/install", post(dependencies_install))
        .route("/api/inspect", post(inspect))
        .route("/api/search", post(search))
        .route("/api/stream-preview", post(stream_preview))
        .route("/api/download", post(download))
        .route("/api/progress/{id}", get(progress))
        .route("/api/cancel-download", post(cancel_download))
        .route("/api/open-folder", post(open_folder))
        .route("/api/open-file", post(open_file))
        .route("/api/downloads/history", get(history))
        .route("/api/phone/status", get(phone_status))
        .route("/api/phone/devices/{action}", post(phone_devices))
        .route("/api/phone/enable", post(phone_enable))
        .route("/api/phone/new-code", post(phone_new_code))
        .layer(middleware::from_fn(block_foreign_requests))
        .with_state(app)
}

/// Binds the port first, so a second copy of the program finds out at once that one is running.
pub fn bind(port: u16) -> std::io::Result<std::net::TcpListener> {
    let listener = std::net::TcpListener::bind(("127.0.0.1", port))?;
    listener.set_nonblocking(true)?;
    Ok(listener)
}

/// Runs the server on its own thread for the rest of the program's life.
pub fn serve(app: Shared, listener: std::net::TcpListener) {
    std::thread::spawn(move || {
        let runtime = match tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build() {
            Ok(r) => r,
            Err(e) => {
                eprintln!("Could not start the server: {e}");
                return;
            }
        };
        runtime.block_on(async move {
            let Ok(listener) = tokio::net::TcpListener::from_std(listener) else { return };
            if let Err(e) = axum::serve(listener, router(app)).await {
                eprintln!("Server stopped: {e}");
            }
        });
    });
}

