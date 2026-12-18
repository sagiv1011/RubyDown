#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod autoupdate;
mod config;
mod engines;
mod host;
mod install;
mod jobs;
mod phone;
mod server;
#[cfg(test)]
mod server_tests;
mod ui;
mod updater;
mod util;
mod ytdlp;

use std::sync::Arc;

/// The port of the local screen server. Another one than the Python version, so both can be tried
/// side by side; `RUBYDOWN_PORT` changes it.
const DEFAULT_PORT: u16 = 5001;

fn port() -> u16 {
    std::env::var("RUBYDOWN_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(DEFAULT_PORT)
}

/// Wakes the copy that is already running.
fn wake_running_copy(port: u16) -> bool {
    use std::io::{Read, Write};
    use std::net::TcpStream;
    let Ok(mut stream) = TcpStream::connect_timeout(
        &std::net::SocketAddr::from(([127, 0, 0, 1], port)),
        std::time::Duration::from_millis(800),
    ) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(std::time::Duration::from_millis(800)));
    let request = format!(
        "POST /api/show-window HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}"
    );
    if stream.write_all(request.as_bytes()).is_err() {
        return false;
    }
    let mut answer = String::new();
    let _ = stream.read_to_string(&mut answer);
    answer.starts_with("HTTP/1.1 200")
}

fn main() {
    // One crypto provider for every TLS connection (reqwest is built without a built-in one)
    engines::ensure_tls();
    let args: Vec<String> = std::env::args().collect();
    let browser_mode = args.iter().any(|a| a == "--browser");
    let background = args.iter().any(|a| a == "--background");
    let port = port();

    if args.iter().any(|a| a == "--uninstall") {
        install::uninstall();
        return;
    }
    // First run from another folder: install, and continue from the installed copy
    if !browser_mode && install::should_install_now() {
        if wake_running_copy(port) || install::install_and_relaunch(&args) {
            return;
        }
    }
    install::clean_leftovers();
    install::clean_old_python_install_later();

    let listener = match server::bind(port) {
        Ok(l) => l,
        Err(e) => {
            // Already running: bring that window to the front and leave
            if !browser_mode && wake_running_copy(port) {
                return;
            }
            eprintln!("Could not use port {port}: {e}");
            std::process::exit(1);
        }
    };

    let app = app::App::new();
    let _ = jobs::GLOBAL_APP.set(Arc::clone(&app));
    app.init();
    server::serve(Arc::clone(&app), listener);
    let url = format!("http://127.0.0.1:{port}");

    if browser_mode || args.iter().any(|a| a == "--serve-only") {
        if browser_mode {
            let _ = open_in_browser(&url);
        }
        loop {
            std::thread::sleep(std::time::Duration::from_secs(3600));
        }
    }

    app.watch_for_updates();
    app.watch_engines();
    ui::run(app, url, background);
}

fn open_in_browser(url: &str) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        engines::command("rundll32").args(["url.dll,FileProtocolHandler", url]).spawn().map(|_| ())
    }
    #[cfg(not(windows))]
    {
        std::process::Command::new("xdg-open").arg(url).spawn().map(|_| ())
    }
}
