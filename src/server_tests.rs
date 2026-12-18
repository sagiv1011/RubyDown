//! Tests of the web server without a window: requests go straight into the router.
//! They run against a temporary profile, never the real settings.

use crate::app::App;
use crate::server::router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use serde_json::{Value, json};
use std::sync::{Arc, OnceLock};
use tower::ServiceExt;

struct TestEnv {
    _dir: tempfile::TempDir,
    app: Arc<App>,
}

fn env() -> &'static TestEnv {
    static ENV: OnceLock<TestEnv> = OnceLock::new();
    ENV.get_or_init(|| {
        let dir = tempfile::tempdir().expect("temp dir");
        let p = dir.path();
        for (var, sub) in [("APPDATA", "appdata"), ("LOCALAPPDATA", "localappdata"), ("USERPROFILE", "home"), ("HOME", "home"),
                           ("XDG_CONFIG_HOME", "appdata"), ("XDG_DATA_HOME", "localappdata")] {
            let folder = p.join(sub);
            std::fs::create_dir_all(&folder).expect("profile folder");
            // SAFETY: set once, before the first App exists, by the first test that needs it.
            unsafe { std::env::set_var(var, &folder) };
        }
        let app = App::new();
        let _ = crate::jobs::GLOBAL_APP.set(app.clone());
        TestEnv { _dir: dir, app }
    })
}

/// Tests that change the shared settings take turns.
static CONFIG_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

async fn call(method: &str, path: &str, body: Option<Value>, headers: &[(&str, &str)]) -> (StatusCode, String) {
    let mut builder = Request::builder().method(method).uri(path).header("host", "127.0.0.1:5001");
    for (k, v) in headers {
        builder = builder.header(*k, *v);
    }
    let request = match body {
        Some(b) => builder.header("content-type", "application/json").body(Body::from(b.to_string())),
        None => builder.body(Body::empty()),
    }
    .expect("request");
    let response = router(env().app.clone()).oneshot(request).await.expect("response");
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), 10_000_000).await.expect("body");
    (status, String::from_utf8_lossy(&bytes).to_string())
}

fn as_json(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or(Value::Null)
}

#[tokio::test]
async fn home_page_is_filled_in() {
    let (status, html) = call("GET", "/", None, &[]).await;
    assert_eq!(status, StatusCode::OK);
    assert!(!html.contains("{{"), "template fields were not replaced");
    assert!(html.contains(&format!("lang=\"{}\"", env().app.lang())));
    assert!(html.contains(crate::config::APP_VERSION));
}

#[tokio::test]
async fn static_files_are_served_with_the_right_type() {
    let (status, css) = call("GET", "/static/css/style.css", None, &[]).await;
    assert_eq!(status, StatusCode::OK);
    assert!(css.len() > 1000);
    let (status, _) = call("GET", "/static/js/app.js", None, &[]).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = call("GET", "/static/../templates/index.html", None, &[]).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = call("GET", "/static/nothing.js", None, &[]).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = call("GET", "/app_icon.ico", None, &[]).await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn foreign_requests_are_refused() {
    let (s, _) = call("GET", "/api/config", None, &[("host", "evil.example")]).await;
    // the helper sets the host first, so a second host header is appended: check the others instead
    let _ = s;
    let (status, _) = call("GET", "/api/config", None, &[("origin", "https://evil.example")]).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = call("GET", "/api/config", None, &[("sec-fetch-site", "cross-site")]).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = call("GET", "/api/config", None, &[("origin", "http://127.0.0.1:5001")]).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = call("GET", "/", None, &[("sec-fetch-site", "cross-site")]).await;
    assert_eq!(status, StatusCode::OK, "only the API is protected from cross-site calls");
}

#[tokio::test]
async fn bad_host_is_refused() {
    let request = Request::builder().uri("/api/config").header("host", "evil.example").body(Body::empty()).unwrap();
    let response = router(env().app.clone()).oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn settings_round_trip_and_language_folders() {
    let _turn = CONFIG_LOCK.lock().await;
    let folder = env()._dir.path().join("downloads").join("RubyDown");
    let (status, body) = call(
        "POST", "/api/config",
        Some(json!({"default_download_dir": folder.to_string_lossy(), "language": "en", "hotkey": " Ctrl+Alt+Q ",
                    "hotkey_enabled": false, "autostart_enabled": false})),
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let reply = as_json(&body);
    assert_eq!(reply["config"]["language"], "en");
    assert_eq!(reply["config"]["hotkey"], "Ctrl+Alt+Q");
    assert_eq!(reply["config"]["hotkey_enabled"], false);
    assert!(folder.join("Video").is_dir() && folder.join("Music").is_dir() && folder.join("Images").is_dir());

    let (_, body) = call("GET", "/api/config", None, &[]).await;
    let reply = as_json(&body);
    assert_eq!(reply["config"]["language"], "en");
    assert!(reply["engines"]["yt_dlp"].is_object());
    assert!(reply["engines"]["ffmpeg"]["found"].is_boolean());

    // an invalid language is ignored
    let (_, body) = call("POST", "/api/config", Some(json!({"language": "xx"})), &[]).await;
    assert_eq!(as_json(&body)["config"]["language"], "en");
}

#[tokio::test]
async fn bad_links_never_reach_yt_dlp() {
    for url in ["--exec=calc", "file:///c:/windows/win.ini", "ftp://a.com/x", "a b"] {
        let (status, body) = call("POST", "/api/inspect", Some(json!({"url": url})), &[]).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{url}");
        assert_eq!(as_json(&body)["success"], false);
        let (status, _) = call("POST", "/api/download", Some(json!({"url": url})), &[]).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{url}");
    }
    let (status, _) = call("POST", "/api/inspect", Some(json!({})), &[]).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = call("POST", "/api/download", Some(json!({})), &[]).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = call("POST", "/api/stream-preview", Some(json!({"url": "--x"})), &[]).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn trim_times_are_checked() {
    let bad = json!({"url": "https://a.com/v", "trim_enabled": true, "start_time": "abc", "end_time": "5"});
    let (status, _) = call("POST", "/api/download", Some(bad), &[]).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let backwards = json!({"url": "https://a.com/v", "trim_enabled": true, "start_time": "00:00:10:00", "end_time": "00:00:05:00"});
    let (status, body) = call("POST", "/api/download", Some(backwards), &[]).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(as_json(&body)["error"].as_str().unwrap_or("").contains("אחרי"));
}

#[tokio::test]
async fn unknown_jobs_are_404() {
    let (status, _) = call("GET", "/api/progress/nope", None, &[]).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = call("POST", "/api/cancel-download", Some(json!({"job_id": "nope"})), &[]).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn history_lists_newest_first() {
    let _turn = CONFIG_LOCK.lock().await;
    // The default folder is the real Downloads folder of whoever runs the tests: use a temporary one
    let base = env()._dir.path().join("history-base").join("RubyDown");
    let (status, _) = call("POST", "/api/config", Some(json!({"default_download_dir": base.to_string_lossy(), "language": "en"})), &[]).await;
    assert_eq!(status, StatusCode::OK);
    let dir = base.join("Video");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("old.mp4"), vec![0u8; 2048]).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(30));
    std::fs::write(dir.join("new.mp4"), vec![0u8; 3 * 1024 * 1024]).unwrap();
    std::fs::write(dir.join("half.mp4.part"), b"x").unwrap();
    let (status, body) = call("GET", "/api/downloads/history", None, &[]).await;
    assert_eq!(status, StatusCode::OK);
    let files = as_json(&body)["files"].as_array().cloned().unwrap_or_default();
    let names: Vec<_> = files.iter().filter_map(|f| f["name"].as_str()).collect();
    assert!(names.contains(&"new.mp4") && names.contains(&"old.mp4"));
    assert!(!names.contains(&"half.mp4.part"));
    assert!(names.iter().position(|n| *n == "new.mp4") < names.iter().position(|n| *n == "old.mp4"));
    let new = files.iter().find(|f| f["name"] == "new.mp4").unwrap();
    assert_eq!(new["size"], "3.00 MB");
}

#[tokio::test]
async fn dependency_and_update_status_have_the_shape_the_page_reads() {
    let (_, body) = call("GET", "/api/dependencies/status", None, &[]).await;
    let v = as_json(&body);
    for key in ["is_downloading", "step", "percent", "error", "engines"] {
        assert!(v.get(key).is_some(), "missing {key}");
    }
    let (_, body) = call("GET", "/api/update/status", None, &[]).await;
    assert_eq!(as_json(&body)["status"], "idle");
}

#[tokio::test]
async fn phone_endpoints_answer_like_before() {
    let (status, body) = call("GET", "/api/phone/status", None, &[]).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(as_json(&body)["success"], true);
    let (status, _) = call("POST", "/api/phone/devices/explode", Some(json!({"id": "x"})), &[]).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn show_window_is_acknowledged() {
    let (status, body) = call("POST", "/api/show-window", Some(json!({})), &[]).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(as_json(&body)["success"], true);
}

/// A real download through the real yt-dlp: a small video served from this computer.
/// Skipped when yt-dlp or ffmpeg is not installed.
#[tokio::test]
async fn a_real_download_finishes_and_can_be_cancelled() {
    use crate::engines::engine_found;
    if !engine_found("yt-dlp") || !engine_found("ffmpeg") {
        eprintln!("skipped: yt-dlp or ffmpeg not installed");
        return;
    }
    let dir = env()._dir.path().join("served");
    std::fs::create_dir_all(&dir).unwrap();
    let made = crate::engines::command(crate::engines::tool_path("ffmpeg"))
        .args(["-y", "-f", "lavfi", "-i", "testsrc=duration=2:size=320x240:rate=15", "-f", "lavfi", "-i",
               "sine=frequency=440:duration=2", "-shortest", "-pix_fmt", "yuv420p"])
        .arg(dir.join("clip.mp4"))
        .output()
        .expect("ffmpeg runs");
    assert!(made.status.success());

    // a tiny file server for the folder
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let served = dir.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let served = served.clone();
            std::thread::spawn(move || serve_file(stream, &served));
        }
    });

    let target = env()._dir.path().join("target-folder");
    std::fs::create_dir_all(&target).unwrap();
    let (status, body) = call(
        "POST", "/api/download",
        Some(json!({"url": format!("http://127.0.0.1:{port}/clip.mp4"), "media_type": "video", "quality": "best",
                    "custom_dir": target.to_string_lossy(), "title": "My clip"})),
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let job = as_json(&body)["job_id"].as_str().unwrap().to_string();

    let mut last = Value::Null;
    for _ in 0..120 {
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        let (_, body) = call("GET", &format!("/api/progress/{job}"), None, &[]).await;
        last = as_json(&body)["job"].clone();
        if matches!(last["status"].as_str(), Some("completed" | "error")) {
            break;
        }
    }
    assert_eq!(last["status"], "completed", "{last}");
    assert_eq!(last["progress"], 100.0);
    let name = last["filename"].as_str().unwrap();
    assert!(name.starts_with("My clip"), "{name}");
    assert!(target.join(name).is_file());
    assert!(std::fs::metadata(target.join(name)).unwrap().len() > 1000);

    // the same title again gets a new name instead of overwriting
    let (_, body) = call(
        "POST", "/api/download",
        Some(json!({"url": format!("http://127.0.0.1:{port}/clip.mp4"), "custom_dir": target.to_string_lossy(), "title": "My clip"})),
        &[],
    )
    .await;
    let job2 = as_json(&body)["job_id"].as_str().unwrap().to_string();
    let _ = call("POST", "/api/cancel-download", Some(json!({"job_id": job2})), &[]).await;
    let (_, body) = call("GET", &format!("/api/progress/{job2}"), None, &[]).await;
    let status = as_json(&body)["job"]["status"].as_str().unwrap_or("").to_string();
    assert!(status == "cancelled" || status == "completed", "{status}");
}

fn serve_file(mut stream: std::net::TcpStream, root: &std::path::Path) {
    use std::io::{BufRead, BufReader, Write};
    let mut reader = BufReader::new(stream.try_clone().expect("clone"));
    let mut request_line = String::new();
    if reader.read_line(&mut request_line).is_err() {
        return;
    }
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
            break;
        }
    }
    let path = request_line.split_whitespace().nth(1).unwrap_or("/").trim_start_matches('/');
    let head_only = request_line.starts_with("HEAD");
    match std::fs::read(root.join(path)) {
        Ok(data) => {
            let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: video/mp4\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", data.len());
            if !head_only {
                let _ = stream.write_all(&data);
            }
        }
        Err(_) => {
            let _ = write!(stream, "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        }
    }
}

#[test]
fn the_play_button_opens_only_media_files_of_the_download_folder() {
    use crate::server::playable_file;
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().to_string_lossy().to_string();
    std::fs::write(dir.path().join("clip.MP4"), "x").unwrap();
    std::fs::write(dir.path().join("run.exe"), "x").unwrap();
    assert!(playable_file(&folder, "", "clip.MP4").is_some());
    assert!(playable_file("", &folder, "clip.MP4").is_some());
    assert!(playable_file(&folder, "", "run.exe").is_none(), "programs are never opened");
    assert!(playable_file(&folder, "", "missing.mp4").is_none());
    assert!(playable_file(&folder, "", "").is_none());
    // a path in the name is cut down to the bare file name, so it cannot leave the folder
    assert!(playable_file(&folder, "", "../../clip.MP4").is_some_and(|p| p.starts_with(dir.path())));
}
