//! Port of tests/test_phone.py: no network and no tunnel, only the phone API through the router.

use super::crypto::{self, b64url, b64url_decode};
use super::*;
use crate::host::JobView;
use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use axum::body::Body;
use axum::http::{Request, header};
use p256::ecdsa::signature::Verifier;
use p256::ecdsa::{Signature, VerifyingKey};
use sha2::Digest;
use tower::ServiceExt;

// ---------- fake host ----------

struct FakeHost {
    root: PathBuf,
    jobs: Mutex<HashMap<String, JobView>>,
    params: Mutex<HashMap<String, Value>>,
    cancelled: Mutex<Vec<String>>,
}

impl FakeHost {
    fn new(root: &Path) -> Arc<FakeHost> {
        std::fs::create_dir_all(root.join("data")).unwrap();
        Arc::new(FakeHost {
            root: root.to_path_buf(),
            jobs: Mutex::new(HashMap::new()),
            params: Mutex::new(HashMap::new()),
            cancelled: Mutex::new(Vec::new()),
        })
    }
    fn update(&self, id: &str, f: impl FnOnce(&mut JobView)) {
        f(self.jobs.lock().unwrap().get_mut(id).unwrap());
    }
    fn job_count(&self) -> usize {
        self.jobs.lock().unwrap().len()
    }
    fn cancelled(&self) -> Vec<String> {
        self.cancelled.lock().unwrap().clone()
    }
    fn params(&self, id: &str) -> Value {
        self.params.lock().unwrap()[id].clone()
    }
}

impl PhoneHost for FakeHost {
    fn start_job(&self, params: Value) -> String {
        let mut jobs = self.jobs.lock().unwrap();
        let id = format!("job{}", jobs.len());
        jobs.insert(
            id.clone(),
            JobView { status: "downloading".into(), progress: 10.0, ..JobView::default() },
        );
        self.params.lock().unwrap().insert(id.clone(), params);
        id
    }
    fn get_job(&self, job_id: &str) -> Option<JobView> {
        self.jobs.lock().unwrap().get(job_id).cloned()
    }
    fn cancel_job(&self, job_id: &str) {
        self.cancelled.lock().unwrap().push(job_id.to_string());
    }
    fn inspect(&self, url: &str) -> Result<Value, String> {
        if url.contains("broken") {
            return Err("No suitable extractor found for URL".into());
        }
        Ok(json!({"title": "Clip", "duration": 60, "heights": [2160, 1080], "has_video": true}))
    }
    fn image_size(&self, url: &str) -> Option<u64> {
        (url == "https://example.com/v").then_some(1234)
    }
    fn app_version(&self) -> String {
        "9.9.9".into()
    }
    fn data_dir(&self) -> PathBuf {
        self.root.join("data")
    }
    fn bin_dir(&self) -> PathBuf {
        self.root.join("bin")
    }
}

struct Resp {
    status: u16,
    json: Value,
    headers: axum::http::HeaderMap,
    bytes: Vec<u8>,
}

struct T {
    _dir: tempfile::TempDir,
    root: PathBuf,
    host: Arc<FakeHost>,
    svc: Arc<PhoneService>,
    rt: tokio::runtime::Runtime,
    phone: String,
}

impl T {
    fn new() -> T {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        let host = FakeHost::new(&root);
        let svc = PhoneService::with_checker(host.clone(), |_| true);
        let rt = tokio::runtime::Runtime::new().unwrap();
        let t = T { _dir: dir, root, host, svc, rt, phone: "a".repeat(43) };
        t.connect(&t.phone.clone(), "Android");
        t
    }

    fn connect(&self, secret: &str, name: &str) {
        self.svc.open_pairing();
        let code = self.svc.lock().pair_code.clone();
        assert_eq!(self.svc.connect_phone(secret, Some(&code), Some(name)), "approved");
    }

    fn auth(&self, secret: Option<&str>) -> Vec<(String, String)> {
        vec![
            ("Authorization".into(), format!("Bearer {}", self.svc.api_token())),
            (DEVICE_HEADER.into(), secret.unwrap_or(&self.phone).to_string()),
        ]
    }

    fn call(&self, method: &str, path: &str, headers: Vec<(String, String)>, body: Option<Value>) -> Resp {
        let mut builder = Request::builder().method(method).uri(path);
        for (k, v) in &headers {
            builder = builder.header(k.as_str(), v.as_str());
        }
        let request = match body {
            Some(b) => builder.header("Content-Type", "application/json").body(Body::from(b.to_string())),
            None => builder.body(Body::empty()),
        }
        .unwrap();
        let router = api::router(self.svc.clone());
        self.rt.block_on(async move {
            let response = router.oneshot(request).await.unwrap();
            let status = response.status().as_u16();
            let headers = response.headers().clone();
            let bytes = axum::body::to_bytes(response.into_body(), usize::MAX).await.unwrap().to_vec();
            let json = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
            Resp { status, json, headers, bytes: bytes.to_vec() }
        })
    }

    fn get(&self, path: &str, headers: Vec<(String, String)>) -> Resp {
        self.call("GET", path, headers, None)
    }

    fn post(&self, path: &str, headers: Vec<(String, String)>, body: Value) -> Resp {
        self.call("POST", path, headers, Some(body))
    }

    fn ask(&self, secret: &str, code: Option<&str>) -> String {
        let mut body = json!({"name": "iPhone"});
        if let Some(c) = code {
            body["code"] = json!(c);
        }
        let r = self.post("/api/pair", self.auth(Some(secret)), body);
        r.json["status"].as_str().unwrap_or("?").to_string()
    }

    fn wrong_code(&self) -> String {
        let code: u32 = self.svc.lock().pair_code.parse().unwrap();
        format!("{:06}", (code + 1) % 1_000_000)
    }

    fn pair_code(&self) -> String {
        self.svc.lock().pair_code.clone()
    }

    fn download(&self, secret: Option<&str>, mut data: Value) -> Resp {
        if data.get("url").is_none() {
            data["url"] = json!("https://example.com/v");
        }
        self.post("/api/download", self.auth(secret), data)
    }

    fn job_id(&self, r: &Resp) -> String {
        r.json["job_id"].as_str().unwrap().to_string()
    }

    fn finish(&self, job_id: &str, name: &str, content: &[u8]) {
        let folder = PathBuf::from(self.host.params(job_id)["custom_dir"].as_str().unwrap());
        std::fs::write(folder.join(name), content).unwrap();
        self.host.update(job_id, |j| {
            j.status = "completed".into();
            j.filename = name.into();
            j.dest_folder = folder.to_string_lossy().into_owned();
        });
    }

    fn enable_flag(&self) {
        self.svc.lock().settings.enabled = true;
    }

    fn device_id(&self, index: usize) -> String {
        self.svc.lock().settings.devices[index].id.clone()
    }

    fn restart(&self) -> Arc<PhoneService> {
        PhoneService::with_checker(FakeHost::new(&self.root), |_| true)
    }
}

fn s(v: &str) -> String {
    v.to_string()
}

// ---------- pairing ----------

#[test]
fn the_link_alone_is_not_enough() {
    let t = T::new();
    let stranger = t.auth(Some(&"s".repeat(43)));
    let responses = [
        t.post("/api/download", stranger.clone(), json!({"url": "https://a.com"})),
        t.post("/api/inspect", stranger.clone(), json!({"url": "https://a.com"})),
        t.get("/api/jobs/job0", stranger.clone()),
        t.post("/api/jobs/job0/cancel", stranger.clone(), json!({})),
    ];
    for r in responses {
        assert_eq!((r.status, r.json["code"].as_str()), (403, Some("not_approved")));
    }
    assert_eq!(t.get("/api/ping", stranger).json["approved"], json!(false));
    assert_eq!(t.host.job_count(), 0);
}

#[test]
fn the_code_works_only_while_the_settings_are_open() {
    let t = T::new();
    t.svc.open_pairing();
    let code = t.pair_code();
    t.svc.lock().pairing_until = 0.0;
    assert_eq!(t.ask(&"b".repeat(43), Some(&code)), "closed");
    assert_eq!(t.download(Some(&"b".repeat(43)), json!({})).status, 403);
}

#[test]
fn typing_the_code_connects_the_phone() {
    let t = T::new();
    let b = "b".repeat(43);
    t.svc.open_pairing();
    assert_eq!(t.ask(&b, None), "code_needed");
    t.enable_flag();
    let code = t.svc.status()["pair_code"].as_str().unwrap().to_string();
    assert!(code.len() == 6 && code.bytes().all(|c| c.is_ascii_digit()));
    assert_eq!(t.ask(&b, Some(&t.wrong_code())), "wrong");
    assert_eq!(t.download(Some(&b), json!({})).status, 403);
    assert_eq!(t.ask(&b, Some(&code)), "approved");
    assert_eq!(t.download(Some(&b), json!({})).status, 200);
    let status = t.svc.status();
    let names: Vec<&str> = status["devices"].as_array().unwrap().iter().map(|d| d["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["Android", "iPhone"]);
    assert!(status["devices"][0].get("hash").is_none());
}

#[test]
fn the_code_is_shown_only_after_a_phone_scanned() {
    let t = T::new();
    t.enable_flag();
    t.svc.open_pairing();
    assert_eq!(t.svc.status()["pair_code"], "");
    assert_eq!(t.ask(&"b".repeat(43), None), "code_needed");
    assert_eq!(t.svc.status()["pair_code"], json!(t.pair_code()));
    t.svc.lock().phone_waiting_until = 0.0; // the phone was closed
    assert_eq!(t.svc.status()["pair_code"], "");
}

#[test]
fn the_code_is_hidden_again_once_it_was_used() {
    let t = T::new();
    t.enable_flag();
    t.svc.open_pairing();
    let b = "b".repeat(43);
    assert_eq!(t.ask(&b, None), "code_needed");
    assert_eq!(t.ask(&b, Some(&t.pair_code())), "approved");
    assert_eq!(t.svc.status()["pair_code"], "");
}

#[test]
fn a_code_works_only_once() {
    let t = T::new();
    t.svc.open_pairing();
    let code = t.pair_code();
    assert_eq!(t.ask(&"b".repeat(43), Some(&code)), "approved");
    assert_eq!(t.ask(&"c".repeat(43), Some(&code)), "wrong");
}

#[test]
fn guessing_the_code_is_stopped() {
    let t = T::new();
    t.svc.open_pairing();
    let first = t.pair_code();
    let b = "b".repeat(43);
    let results: Vec<String> = (0..MAX_CODE_TRIES).map(|_| t.ask(&b, Some(&t.wrong_code()))).collect();
    let mut expected = vec![s("wrong"); MAX_CODE_TRIES as usize - 1];
    expected.push(s("wait"));
    assert_eq!(results, expected);
    assert_ne!(t.pair_code(), first);
    // even the right code has to wait, whichever phone sends it
    let c = "c".repeat(43);
    assert_eq!(t.ask(&c, Some(&t.pair_code())), "wait");
    t.svc.lock().paused_until = 0.0;
    assert_eq!(t.ask(&c, Some(&t.pair_code())), "approved");
}

#[test]
fn a_full_list_of_phones_refuses_more() {
    let t = T::new();
    for i in 0..MAX_DEVICES - 1 {
        t.connect(&format!("{:0>43}", i), "p");
    }
    t.svc.open_pairing();
    assert_eq!(t.ask(&"z".repeat(43), Some(&t.pair_code())), "full");
}

#[test]
fn renaming_a_phone() {
    let t = T::new();
    let id = t.device_id(0);
    t.svc.rename_device(&id, Some("  הטלפון של דנה \u{202e} "));
    assert_eq!(t.svc.lock().settings.devices[0].name, "הטלפון של דנה");
    t.svc.rename_device(&id, Some("   "));
    assert_eq!(t.svc.lock().settings.devices[0].name, "הטלפון של דנה");
}

#[test]
fn cleans_the_phone_name() {
    let t = T::new();
    t.svc.open_pairing();
    let name = format!("x\u{202e}\n{}", "y".repeat(100));
    t.svc.connect_phone(&"b".repeat(43), Some(&t.pair_code()), Some(&name));
    assert_eq!(t.svc.lock().settings.devices[1].name, format!("x{}", "y".repeat(39)));
}

#[test]
fn rejects_a_bad_phone_secret() {
    let t = T::new();
    t.svc.open_pairing();
    let r = t.post("/api/pair", t.auth(Some("short")), json!({}));
    assert_eq!(r.status, 400);
    assert_eq!(r.json["code"], "bad_device");
}

#[test]
fn disconnecting_one_phone() {
    let t = T::new();
    t.connect(&"b".repeat(43), "B");
    let job = t.job_id(&t.download(None, json!({})));
    t.finish(&job, "clip.mp4", b"video-bytes");
    let link = t.get(&format!("/api/jobs/{job}"), t.auth(None)).json["job"]["file"].as_str().unwrap().to_string();
    let id = t.device_id(0);
    t.svc.remove_device(&id);
    assert_eq!(t.download(None, json!({})).status, 403);
    assert_eq!(t.get(&link, vec![]).status, 404);
    assert_eq!(t.download(Some(&"b".repeat(43)), json!({})).status, 200);
}

#[test]
fn a_phone_sees_only_its_own_downloads() {
    let t = T::new();
    t.connect(&"b".repeat(43), "B");
    let job = t.job_id(&t.download(None, json!({})));
    let other = t.auth(Some(&"b".repeat(43)));
    assert_eq!(t.get(&format!("/api/jobs/{job}"), other.clone()).status, 404);
    assert_eq!(t.post(&format!("/api/jobs/{job}/cancel"), other, json!({})).status, 404);
    assert!(t.host.cancelled().is_empty());
}

#[test]
fn approved_phones_survive_restart() {
    let t = T::new();
    let again = t.restart();
    assert!(again.device_for(Some(&t.phone)).is_some());
    let text = std::fs::read_to_string(t.root.join("data").join("phone.json")).unwrap();
    assert!(!text.contains(&t.phone));
}

#[test]
fn off_by_default_and_no_link() {
    let t = T::new();
    let status = t.svc.status();
    assert_eq!(status["enabled"], json!(false));
    assert!(status.get("link").is_none());
}

#[test]
fn api_needs_the_key() {
    let t = T::new();
    assert_eq!(t.get("/api/ping", vec![]).status, 401);
    assert_eq!(t.get("/api/ping", vec![(s("Authorization"), s("Bearer x"))]).status, 401);
    assert_eq!(t.post("/api/download", vec![], json!({"url": "https://a.com"})).status, 401);
    assert_eq!(t.get("/api/ping", t.auth(None)).status, 200);
    let ping = t.get("/api/ping", t.auth(None)).json;
    assert_eq!((ping["version"].as_str(), ping["approved"].as_bool()), (Some("9.9.9"), Some(true)));
    assert_eq!(t.host.job_count(), 0);
}

#[test]
fn desktop_routes_do_not_exist_here() {
    let t = T::new();
    for path in ["/", "/api/config", "/api/exit-app", "/api/open-folder", "/api/open-file", "/static/js/app.js"] {
        assert_eq!(t.get(path, t.auth(None)).status, 404, "{path}");
    }
}

#[test]
fn only_our_page_may_call_from_a_browser() {
    let t = T::new();
    let r = t.call("OPTIONS", "/api/download", vec![(s("Origin"), s("https://evil.example"))], None);
    assert_eq!(r.status, 204);
    let h = |n: &str| r.headers[n].to_str().unwrap().to_string();
    assert_eq!(h("access-control-allow-origin"), PHONE_PAGE_ORIGIN);
    assert_eq!(h("access-control-allow-headers"), "Authorization, Content-Type, X-RubyDown-Device");
    assert_eq!(h("access-control-allow-methods"), "GET, POST");
    assert_eq!(h("cache-control"), "no-store");
    assert_eq!(h("x-content-type-options"), "nosniff");
    // also on errors and on paths that do not exist
    assert_eq!(t.call("OPTIONS", "/nothing", vec![], None).status, 204);
    let denied = t.get("/api/ping", vec![]);
    assert_eq!(denied.headers["access-control-allow-origin"], PHONE_PAGE_ORIGIN);
}

#[test]
fn the_body_is_limited_to_8_kib() {
    let t = T::new();
    let big = json!({"url": format!("https://example.com/{}", "a".repeat(9000))});
    assert_eq!(t.post("/api/download", t.auth(None), big).status, 413);
    assert_eq!(t.host.job_count(), 0);
}

#[test]
fn new_code_disconnects_the_old_phone() {
    let t = T::new();
    let old = t.auth(None);
    let job = t.job_id(&t.download(None, json!({})));
    t.finish(&job, "clip.mp4", b"x");
    let link = t.get(&format!("/api/jobs/{job}"), old.clone()).json["job"]["file"].as_str().unwrap().to_string();
    t.svc.new_code();
    assert_eq!(t.get("/api/ping", old).status, 401);
    assert_eq!(t.get(&link, vec![]).status, 404);
    assert_eq!(t.download(None, json!({})).status, 403); // even with the new link
}

// ---------- downloads ----------

#[test]
fn download_only_passes_safe_settings() {
    let t = T::new();
    let r = t.download(
        None,
        json!({"quality": "--exec", "media_type": "program", "custom_dir": "C:\\Windows", "custom_filename": "x"}),
    );
    assert_eq!(r.status, 200);
    let params = t.host.params("job0");
    assert_eq!((params["media_type"].as_str(), params["quality"].as_str()), (Some("video"), Some("best")));
    assert!(params.get("trim_enabled").is_none());
    assert!(params.get("custom_filename").is_none());
    assert_eq!(params["phone_compatible"], json!(true));
    assert_eq!(PathBuf::from(params["custom_dir"].as_str().unwrap()).parent().unwrap(), t.svc.files_dir);
}

#[test]
fn download_passes_the_chosen_file_name_only() {
    let t = T::new();
    let r = t.download(None, json!({"filename": "  My trip\u{7}  ", "custom_filename": "../../evil"}));
    assert_eq!(r.status, 200);
    assert_eq!(t.host.params("job0")["custom_filename"], json!("My trip"));
    let t = T::new();
    t.download(None, json!({"filename": "   "}));
    assert!(t.host.params("job0").get("custom_filename").is_none());
    let t = T::new();
    t.download(None, json!({"filename": "x".repeat(300)}));
    assert_eq!(t.host.params("job0")["custom_filename"].as_str().unwrap().chars().count(), 100);
}

#[test]
fn new_code_stops_downloads_and_deletes_files() {
    let t = T::new();
    let job = t.job_id(&t.download(None, json!({})));
    assert!(std::fs::read_dir(&t.svc.files_dir).unwrap().next().is_some());
    t.svc.new_code();
    assert_eq!(t.host.cancelled(), vec![job]);
    assert!(!t.svc.files_dir.exists());
}

#[test]
fn turning_off_stops_downloads() {
    let t = T::new();
    let job = t.job_id(&t.download(None, json!({})));
    t.svc.set_enabled(false);
    assert_eq!(t.host.cancelled(), vec![job]);
}

#[test]
fn stops_downloads_that_run_too_long() {
    let t = T::new();
    let job = t.job_id(&t.download(None, json!({})));
    t.svc.housekeeping();
    assert!(t.host.cancelled().is_empty());
    t.svc.lock().started.get_mut(&job).unwrap().0 = 0.0;
    t.svc.housekeeping();
    assert_eq!(t.host.cancelled(), vec![job]);
}

#[test]
fn keeps_the_folder_of_a_running_download() {
    let t = T::new();
    let job = t.job_id(&t.download(None, json!({})));
    let folder = t.svc.lock().started[&job].1.clone();
    t.svc.keep_files_seconds.store(-1, Ordering::Relaxed);
    t.svc.remove_old_files();
    assert!(folder.exists());
    t.host.update(&job, |j| j.status = "completed".into());
    t.svc.remove_old_files();
    assert!(!folder.exists());
}

#[test]
fn hides_computer_paths_in_errors() {
    let t = T::new();
    let job = t.job_id(&t.download(None, json!({})));
    t.host.update(&job, |j| {
        j.status = "error".into();
        j.error = Some("cannot write C:\\Users\\someone\\file".into());
    });
    let r = t.get(&format!("/api/jobs/{job}"), t.auth(None));
    assert_eq!(r.json["job"]["error"], Value::Null);
    t.host.update(&job, |j| j.error = Some("disk full".into()));
    assert_eq!(t.get(&format!("/api/jobs/{job}"), t.auth(None)).json["job"]["error"], "disk full");
}

#[test]
fn explains_an_unsupported_site() {
    let t = T::new();
    let job = t.job_id(&t.download(None, json!({})));
    t.host.update(&job, |j| {
        j.status = "error".into();
        j.error = Some("No suitable extractor found for URL".into());
    });
    let r = t.get(&format!("/api/jobs/{job}"), t.auth(None));
    assert_eq!(r.json["job"]["code"], "unsupported");
}

#[test]
fn a_skipped_video_is_not_reported_as_ready() {
    let t = T::new();
    let job = t.job_id(&t.download(None, json!({})));
    t.host.update(&job, |j| j.status = "completed".into());
    let r = t.get(&format!("/api/jobs/{job}"), t.auth(None));
    assert_eq!(r.json["job"]["status"], "error");
    assert!(r.json["job"].get("file").is_none());
}

#[test]
fn checking_a_link() {
    let t = T::new();
    let post = |url: &str| t.post("/api/inspect", t.auth(None), json!({"url": url}));
    assert_eq!(post("https://example.com/v").json["info"]["heights"], json!([2160, 1080]));
    assert_eq!(post("https://example.com/broken").json["code"], "unsupported");
    assert_eq!(post("file:///c:/x").status, 400);
    assert_eq!(t.post("/api/inspect", vec![], json!({"url": "https://a.com"})).status, 401);
}

#[test]
fn image_size() {
    let t = T::new();
    let post = |url: &str, h: Vec<(String, String)>| t.post("/api/image-size", h, json!({"url": url}));
    assert_eq!(post("https://example.com/v", t.auth(None)).json["size"], 1234);
    assert_eq!(post("https://example.com/other", t.auth(None)).json["size"], Value::Null);
    assert_eq!(post("https://example.com/v", t.auth(Some(&"s".repeat(43)))).status, 403);
}

#[test]
fn checks_run_at_most_two_at_a_time() {
    let t = T::new();
    t.svc.checks.store(MAX_PARALLEL_CHECKS, Ordering::SeqCst);
    let r = t.post("/api/inspect", t.auth(None), json!({"url": "https://example.com/v"}));
    assert_eq!((r.status, r.json["code"].as_str()), (429, Some("busy_check")));
    t.svc.checks.store(0, Ordering::SeqCst);
    assert_eq!(t.post("/api/inspect", t.auth(None), json!({"url": "https://example.com/v"})).status, 200);
    assert_eq!(t.svc.checks.load(Ordering::SeqCst), 0);
}

#[test]
fn passes_the_chosen_quality() {
    let t = T::new();
    t.download(None, json!({"quality": "2160"}));
    t.download(None, json!({"media_type": "image", "quality": "2160", "start": 1, "end": 5}));
    assert_eq!(t.host.params("job0")["quality"], "2160");
    let image = t.host.params("job1");
    assert_eq!((image["media_type"].as_str(), image["quality"].as_str()), (Some("image"), Some("best")));
    assert!(image.get("trim_enabled").is_none());
    assert_eq!(api::valid_quality("audio", Some(&json!("x"))), "mp3_320");
    assert_eq!(api::valid_quality("audio", Some(&json!("m4a"))), "m4a");
    assert_eq!(api::valid_quality("video", Some(&json!(1080))), "1080");
    assert_eq!(api::valid_quality("video", Some(&json!("99"))), "best");
}

#[test]
fn cuts_a_section() {
    let t = T::new();
    assert_eq!(t.download(None, json!({"start": 90, "end": 95.5})).status, 200);
    let p = t.host.params("job0");
    assert_eq!(
        (p["trim_enabled"].as_bool(), p["start_time"].as_str(), p["end_time"].as_str()),
        (Some(true), Some("90.00"), Some("95.50"))
    );
}

#[test]
fn rejects_impossible_times() {
    let t = T::new();
    for times in [
        json!({"start": 5, "end": 5}),
        json!({"start": -1}),
        json!({"end": "10"}),
        json!({"start": true}),
        json!({"end": 1_000_000_000}),
    ] {
        assert_eq!(t.download(None, times.clone()).status, 400, "{times}");
    }
    assert_eq!(t.host.job_count(), 0);
}

#[test]
fn rejects_bad_addresses() {
    let t = T::new();
    for url in ["", "file:///c:/x", "--exec=calc", "https://a.com/ x", "ftp://a.com"] {
        assert_eq!(t.download(None, json!({"url": url})).status, 400, "{url}");
    }
    assert_eq!(t.host.job_count(), 0);
}

#[test]
fn limits_parallel_downloads() {
    let t = T::new();
    assert_eq!(t.download(None, json!({})).status, 200);
    assert_eq!(t.download(None, json!({})).status, 200);
    assert_eq!(t.download(None, json!({})).json["code"], "busy");
}

#[test]
fn saves_the_finished_file() {
    let t = T::new();
    let job = t.job_id(&t.download(None, json!({})));
    t.finish(&job, "שיר.mp3", b"video-bytes");
    let r = t.get(&format!("/api/jobs/{job}"), t.auth(None));
    let info = &r.json["job"];
    assert!(info.get("dest_folder").is_none()); // no computer paths on the phone
    assert_eq!(info["status"], "completed");
    let file = t.get(info["file"].as_str().unwrap(), vec![]);
    assert_eq!(file.status, 200);
    assert_eq!(file.bytes, b"video-bytes");
    let disposition = file.headers[header::CONTENT_DISPOSITION].to_str().unwrap();
    assert!(disposition.starts_with("attachment"), "{disposition}");
    assert!(disposition.contains("filename*=UTF-8''%D7%A9%D7%99%D7%A8.mp3"), "{disposition}");
    assert_eq!(file.headers[header::CONTENT_TYPE], "audio/mpeg");
    assert_eq!(t.get(&format!("/file/{job}/wrong"), vec![]).status, 404);
    // a range
    let part = t.get(info["file"].as_str().unwrap(), vec![(s("Range"), s("bytes=6-10"))]);
    assert_eq!((part.status, part.bytes.as_slice()), (206, &b"bytes"[..]));
}

#[test]
fn never_serves_files_outside_the_phone_folder() {
    let t = T::new();
    let job = t.job_id(&t.download(None, json!({})));
    std::fs::write(t.root.join("secret.txt"), "x").unwrap();
    t.host.update(&job, |j| {
        j.status = "completed".into();
        j.filename = "secret.txt".into();
        j.dest_folder = t.root.to_string_lossy().into_owned();
    });
    let token = t.svc.lock().jobs[&job].clone();
    assert_eq!(t.get(&format!("/file/{job}/{token}"), vec![]).status, 404);
    // a name that tries to climb out is cut down to its last part
    t.host.update(&job, |j| j.filename = "../secret.txt".into());
    assert_eq!(t.get(&format!("/file/{job}/{token}"), vec![]).status, 404);
}

#[test]
fn cannot_see_downloads_started_on_the_computer() {
    let t = T::new();
    t.host.jobs.lock().unwrap().insert("desktop-job".into(), JobView { status: "completed".into(), ..JobView::default() });
    assert_eq!(t.get("/api/jobs/desktop-job", t.auth(None)).status, 404);
    t.post("/api/jobs/desktop-job/cancel", t.auth(None), json!({}));
    assert!(t.host.cancelled().is_empty());
}

// ---------- keys and the sealed address ----------

#[test]
fn key_survives_restart() {
    let t = T::new();
    {
        let st = t.svc.lock();
        t.svc.save_settings(&st);
    }
    let again = t.restart();
    assert_eq!(again.key(), t.svc.key());
    let (a, b) = (again.lock().settings.sign_key.clone(), t.svc.lock().settings.sign_key.clone());
    assert_eq!(a, b);
}

fn open_sealed(key: &[u8], sealed: &str) -> Value {
    let raw = b64url_decode(sealed).unwrap();
    let cipher = Aes256Gcm::new_from_slice(&crypto::derive(key, "encrypt")).unwrap();
    let plain = cipher.decrypt(&Nonce::try_from(&raw[..12]).unwrap(), &raw[12..]).unwrap();
    serde_json::from_slice(&plain).unwrap()
}

fn verify_sealed(found: &Value, public_text: &str) {
    let public = VerifyingKey::from_sec1_bytes(&b64url_decode(public_text).unwrap()).unwrap();
    let sig = b64url_decode(found["sig"].as_str().unwrap()).unwrap();
    assert_eq!(sig.len(), 64);
    let signature = Signature::from_slice(&sig).unwrap();
    let message = format!("rubydown:address:{}:{}", found["url"].as_str().unwrap(), found["ts"]);
    public.verify(message.as_bytes(), &signature).unwrap();
}

#[test]
fn published_address_is_sealed() {
    let t = T::new();
    let signing = crypto::load_signing_key(&t.svc.lock().settings.sign_key).unwrap();
    let sealed = crypto::seal_address(&t.svc.key(), &signing, "https://abc.trycloudflare.com").unwrap();
    let raw = b64url_decode(&sealed).unwrap();
    assert!(!raw.windows(12).any(|w| w == b"trycloudflare"));
    assert_eq!(open_sealed(&t.svc.key(), &sealed)["url"], "https://abc.trycloudflare.com");
}

#[test]
fn published_address_is_signed_by_this_computer() {
    let t = T::new();
    t.enable_flag();
    let link = t.svc.status()["link"].as_str().unwrap().to_string();
    let (key_text, public_text) = link.split('#').nth(1).unwrap().split_once('.').unwrap();
    assert_eq!((key_text.len(), public_text.len()), (43, 87));
    assert!(link.starts_with("https://rubydown-app.github.io/#"));
    let sign_key_text = t.svc.lock().settings.sign_key.clone();
    let signing = crypto::load_signing_key(&sign_key_text).unwrap();
    let sealed = crypto::seal_address(&t.svc.key(), &signing, "https://abc.trycloudflare.com").unwrap();
    let found = open_sealed(&t.svc.key(), &sealed);
    verify_sealed(&found, public_text);
    // the private half is nowhere in the link
    assert!(!link.contains(&sign_key_text));
}

/// Values made by the Python version (src/phone.py), to prove the wire format is the same.
#[test]
fn compatible_with_the_python_version() {
    let key = b64url_decode("AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8").unwrap();
    assert_eq!(key, (0u8..32).collect::<Vec<_>>());
    assert_eq!(crypto::relay_topic(&key), "rd62b5c86e38bd881d7f02e85453e4e465a5a94d98");
    assert_eq!(crypto::api_token(&key), "adAL0V1GrTSqdkrmx3JgD3VLT_6-4KTMhNf7DPPmSpk");
    let sign_key = "MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQgRJ3SpXo7iNFwMKjn2O115LDp6Hiod3s3EX0QK2-WgAShRANCAATFnHh1YPQ0rXy1hIHx_M6smsIo2rmRXHqzywSiagV6f4dA88dow7Sj2JjAtgrLnXdDeC-HS0cMCNvrwZee3Vy4";
    let public = "BMWceHVg9DStfLWEgfH8zqyawijauZFcerPLBKJqBXp_h0Dzx2jDtKPYmMC2Csudd0N4L4dLRwwI2-vBl57dXLg";
    let signing = crypto::load_signing_key(sign_key).unwrap();
    assert_eq!(crypto::public_key_text(&signing), public);
    let sealed = "eHspQs75C0kZrCMlnkz1RWi5ltADUmCPOYDsHxJujZ0YV1OC2qMVD9BRxugbX6pOef3B9SKFwxVwBxP0iDU4cG1HUJavoL1pYEbZ-KqB9ZTzW3Sxe6o_3ffWkxo4cJg2kpuMqXY-WuKcaEz7J3DRE-SsZiWq5N0u3GQqONnqKZWKLkj0YY-qxnA9X6r8Ol-0wNLKIUGxxahQgq5odJe1AKUFT06FN4yll0TkeTT_8PdSGNe1djkhszSOew";
    let found = open_sealed(&key, sealed);
    assert_eq!(found["url"], "https://abc-def.trycloudflare.com");
    verify_sealed(&found, public);
    // and the other way round: what this version seals has the same shape
    let ours = open_sealed(&key, &crypto::seal_address(&key, &signing, "https://x.trycloudflare.com").unwrap());
    verify_sealed(&ours, public);
    // the private key is written back in a format Python can read (PKCS8 DER)
    assert!(crypto::load_signing_key(&crypto::signing_key_text(&signing).unwrap()).is_some());
}

#[test]
fn reads_a_settings_file_written_by_python() {
    let dir = tempfile::tempdir().unwrap();
    let host = FakeHost::new(dir.path());
    let key = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8";
    let sign_key = "MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQgRJ3SpXo7iNFwMKjn2O115LDp6Hiod3s3EX0QK2-WgAShRANCAATFnHh1YPQ0rXy1hIHx_M6smsIo2rmRXHqzywSiagV6f4dA88dow7Sj2JjAtgrLnXdDeC-HS0cMCNvrwZee3Vy4";
    let file = json!({"enabled": true, "key": key, "sign_key": sign_key, "devices": [
        {"id": "0011223344556677", "hash": device_hash(&"a".repeat(43)), "name": "Pixel", "added": 1700000000, "seen": 1700000100},
        {"id": "broken"}]});
    std::fs::write(dir.path().join("data").join("phone.json"), file.to_string()).unwrap();
    let svc = PhoneService::with_checker(host, |_| true);
    let status = svc.status();
    assert_eq!(status["enabled"], json!(true));
    assert_eq!(status["devices"].as_array().unwrap().len(), 1);
    assert_eq!(status["devices"][0]["name"], "Pixel");
    assert!(status["link"].as_str().unwrap().contains(key));
    assert!(svc.device_for(Some(&"a".repeat(43))).is_some());
    assert_eq!(svc.lock().settings.sign_key, sign_key);
}

#[test]
fn the_settings_file_has_the_python_layout() {
    let t = T::new();
    {
        let st = t.svc.lock();
        t.svc.save_settings(&st);
    }
    let data: Value = serde_json::from_str(&std::fs::read_to_string(t.root.join("data").join("phone.json")).unwrap()).unwrap();
    let mut keys: Vec<&String> = data.as_object().unwrap().keys().collect();
    keys.sort();
    assert_eq!(keys, ["devices", "enabled", "key", "sign_key"]);
    let device = &data["devices"][0];
    for k in ["id", "hash", "name", "added", "seen"] {
        assert!(device.get(k).is_some(), "{k}");
    }
    assert_eq!(device["hash"].as_str().unwrap().len(), 64);
    assert_eq!(b64url_decode(data["key"].as_str().unwrap()).unwrap().len(), 32);
}

#[test]
fn new_code_changes_the_signing_key() {
    let t = T::new();
    let before = t.svc.lock().settings.sign_key.clone();
    t.svc.new_code();
    assert_ne!(t.svc.lock().settings.sign_key, before);
    assert!(t.svc.lock().settings.devices.is_empty());
}

#[test]
fn signing_key_is_added_to_old_settings() {
    let t = T::new();
    let path = t.root.join("data").join("phone.json");
    {
        let st = t.svc.lock();
        t.svc.save_settings(&st);
    }
    let mut data: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    data.as_object_mut().unwrap().remove("sign_key");
    std::fs::write(&path, data.to_string()).unwrap();
    let first = t.restart();
    let again = t.restart();
    let (a, b) = (first.lock().settings.sign_key.clone(), again.lock().settings.sign_key.clone());
    assert!(!a.is_empty());
    assert_eq!(a, b);
}

#[test]
fn a_removed_phone_needs_the_code_again() {
    let t = T::new();
    t.svc.open_pairing();
    let id = t.device_id(0);
    t.svc.remove_device(&id);
    assert_eq!(t.ask(&t.phone.clone(), None), "code_needed");
}

#[test]
fn status_has_an_inline_qr() {
    let t = T::new();
    t.enable_flag();
    let status = t.svc.status();
    let svg = status["qr_svg"].as_str().unwrap();
    assert!(svg.starts_with("<svg ") && svg.contains("viewBox=\"0 0 "));
    assert!(!svg.contains("width=") && !svg.contains("height=") && !svg.contains("<?xml"));
    assert!(svg.contains("fill=\"#fff\"") && svg.contains("fill=\"#000\""));
    assert!(status["wrong_codes"].is_number());
}

// ---------- the tunnel helpers ----------

#[test]
fn rejects_a_damaged_tunnel_download() {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten().take(2) {
            let mut stream = stream;
            let mut buf = [0u8; 2048];
            let _ = stream.read(&mut buf);
            let _ = stream.write_all(b"HTTP/1.0 200 OK\r\nContent-Length: 3\r\n\r\nbad");
        }
    });
    let t = T::new();
    let url = format!("http://127.0.0.1:{port}/x");
    let temp = t.root.join("download.tmp");
    let wrong = "0".repeat(64);
    assert!(t.svc.download_checked(&url, &temp, &wrong).is_err());
    let right = hex::encode(sha2::Sha256::digest(b"bad"));
    assert!(t.svc.download_checked(&url, &temp, &right).is_ok());
    assert_eq!(std::fs::read(&temp).unwrap(), b"bad");
}

#[test]
fn reads_the_tunnel_output() {
    let mut f = tunnel_found();
    tunnel::parse_line("INF Requesting new quick Tunnel on https://api.trycloudflare.com ...", &mut f);
    assert!(f.url.is_none());
    tunnel::parse_line("INF |  https://some-words-here.trycloudflare.com  |", &mut f);
    assert_eq!(f.url.as_deref(), Some("https://some-words-here.trycloudflare.com"));
    assert!(!f.registered);
    tunnel::parse_line("INF Registered tunnel connection connIndex=0", &mut f);
    assert!(f.registered);
    tunnel::parse_line("ERR failed to request quick Tunnel: Post \"https://api.trycloudflare.com\": dial tcp: lookup api.trycloudflare.com", &mut f);
    assert_eq!(f.refused, Some("blocked"));
    tunnel::parse_line("ERR failed to request quick Tunnel: 429", &mut f);
    assert_eq!(f.refused, Some("refused"));
}

fn tunnel_found() -> tunnel::Found {
    tunnel::Found::default()
}

// ---------- addresses ----------

#[test]
fn blocks_the_home_network() {
    for url in [
        "http://127.0.0.1:5000/",
        "http://localhost/",
        "http://192.168.1.1/",
        "http://10.0.0.5/",
        "http://[::1]/",
        "http://100.64.0.1/",
        "http://169.254.169.254/",
        "http://0.0.0.0/",
        "http://[fe80::1]/",
        "http://[fd00::1]/",
        "http://[::ffff:127.0.0.1]/",
        "http://224.0.0.1/",
        "http://2130706433/",
        "https:///nohost",
        "http://",
    ] {
        assert!(!is_public_url(url), "{url}");
    }
}

#[test]
fn blocks_addresses_that_two_libraries_read_differently() {
    assert!(!is_public_url("http://127.0.0.1:5000\\@8.8.8.8/api/phone/status"));
    assert!(!is_public_url("http://user@8.8.8.8/"));
}

#[test]
fn allows_public_addresses() {
    assert!(is_public_url("https://8.8.8.8/"));
    assert!(is_public_url("https://[2606:4700:4700::1111]/x"));
}

#[test]
fn global_address_ranges() {
    use std::net::{Ipv4Addr, Ipv6Addr};
    let v4 = |a: &str| urlcheck::is_global_v4(a.parse::<Ipv4Addr>().unwrap());
    let v6 = |a: &str| urlcheck::is_global_v6(a.parse::<Ipv6Addr>().unwrap());
    for a in ["0.1.2.3", "10.1.1.1", "100.127.255.255", "127.0.0.2", "169.254.1.1", "172.16.0.1", "172.31.255.255",
        "192.0.0.8", "192.0.2.1", "192.168.0.1", "198.18.0.1", "198.19.255.255", "198.51.100.7", "203.0.113.9",
        "224.0.0.1", "239.255.255.255", "240.0.0.1", "255.255.255.255"] {
        assert!(!v4(a), "{a}");
    }
    for a in ["8.8.8.8", "1.1.1.1", "100.63.255.255", "100.128.0.1", "172.15.0.1", "172.32.0.1", "198.17.0.1", "198.20.0.1"] {
        assert!(v4(a), "{a}");
    }
    for a in ["::", "::1", "::ffff:10.0.0.1", "64:ff9b:1::1", "100::1", "2001:db8::1", "2002::1", "2001::1", "fc00::1",
        "fdff::1", "fe80::1", "febf::1", "ff02::1"] {
        assert!(!v6(a), "{a}");
    }
    for a in ["2606:4700::1", "2001:4860:4860::8888", "::ffff:8.8.8.8", "2a00:1450::1"] {
        assert!(v6(a), "{a}");
    }
}

#[test]
fn splits_addresses_like_urlsplit() {
    assert_eq!(urlcheck::split("HTTPS://Example.com/a?b#c"), (s("https"), s("Example.com")));
    assert_eq!(urlcheck::split("--exec=calc"), (s(""), s("")));
    assert_eq!(urlcheck::split("file:///c:/x"), (s("file"), s("")));
    assert_eq!(urlcheck::split("ftp://a.com"), (s("ftp"), s("a.com")));
    assert_eq!(urlcheck::split("//a.com/x"), (s(""), s("a.com")));
}

#[test]
fn derive_matches_the_definition() {
    // HMAC-SHA256(key, "rubydown:" + label)
    let key = [7u8; 32];
    assert_eq!(crypto::derive(&key, "api").len(), 32);
    assert_ne!(crypto::derive(&key, "api"), crypto::derive(&key, "topic"));
    assert_eq!(crypto::relay_topic(&key).len(), 42);
    assert!(crypto::relay_topic(&key).starts_with("rd"));
    assert_eq!(b64url(&[0xfb, 0xff]), "-_8");
}

#[test]
fn serves_over_a_real_socket() {
    let t = T::new();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let router = api::router(t.svc.clone());
    t.rt.spawn(async move {
        let listener = tokio::net::TcpListener::from_std(listener).unwrap();
        let _ = axum::serve(listener, router).await;
    });
    crate::engines::ensure_tls(); // the tests run in any order
    let client = reqwest::blocking::Client::new();
    let token = t.svc.api_token();
    let url = format!("http://127.0.0.1:{port}/api/ping");
    let ok = client
        .get(&url)
        .header("Authorization", format!("Bearer {token}"))
        .header(DEVICE_HEADER, &t.phone)
        .send()
        .unwrap();
    assert_eq!(ok.status(), 200);
    assert_eq!(ok.headers()["access-control-allow-origin"], PHONE_PAGE_ORIGIN);
    let body: Value = ok.json().unwrap();
    assert_eq!(body["approved"], json!(true));
    assert_eq!(client.get(&url).send().unwrap().status(), 401);
}
