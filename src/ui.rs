//! The native side. There is no embedded browser: the screen is a plain Edge (or Chrome) "app"
//! window, opened on demand and gone from memory when it is closed. This file owns the tray
//! icon, the global hotkey and that window's life.

use crate::app::App;
use std::sync::Arc;

pub fn is_valid_url(text: &str) -> bool {
    let t = text.trim().to_lowercase();
    (t.starts_with("http://") || t.starts_with("https://") || t.starts_with("www.")) && !t.contains(char::is_whitespace)
}

#[cfg(not(windows))]
pub fn close_window() {}

#[cfg(windows)]
pub use windows_ui::close_window;

#[cfg(not(windows))]
pub fn run(_app: Arc<App>, url: String, background: bool) -> ! {
    // No tray or hotkey here: open the default browser and keep serving until "exit" is pressed
    if !background {
        let _ = std::process::Command::new("xdg-open").arg(&url).spawn();
    }
    loop {
        std::thread::sleep(std::time::Duration::from_secs(3600));
    }
}

#[cfg(windows)]
pub use windows_ui::run;

#[cfg(windows)]
mod windows_ui {
    use super::*;
    use crate::app::UiCommand;
    use std::path::PathBuf;
    use std::sync::Mutex;
    use std::time::Duration;
    use tao::event::Event;
    use tao::event_loop::{ControlFlow, EventLoopBuilder};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FindWindowW, IsIconic, SW_RESTORE, SW_SHOW, SetForegroundWindow, ShowWindow,
    };

    const ICON: &[u8] = include_bytes!("../assets/app_icon.ico");
    const ICON_UPDATE: &[u8] = include_bytes!("../assets/app_icon_update.ico");
    /// The window class every Chromium based browser window has. With the title it tells our
    /// window from a folder that Explorer shows under the same name.
    const WINDOW_CLASS: &str = "Chrome_WidgetWin_1";

    #[derive(Debug)]
    enum UserEvent {
        Ui(UiCommand),
        Tray(tray_icon::TrayIconEvent),
        Menu(tray_icon::menu::MenuEvent),
        Hotkey(global_hotkey::GlobalHotKeyEvent),
        /// Another program (the old version while it closes) may hold the hotkey for a moment.
        HotkeyRetry,
        /// The window was open and now it is gone.
        WindowClosed,
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn find_window() -> isize {
        // SAFETY: both strings are NUL terminated and live for the call.
        unsafe { FindWindowW(wide(WINDOW_CLASS).as_ptr(), wide("RubyDown").as_ptr()) as isize }
    }

    /// Asks the screen window to close, so quitting from the tray does not leave it open.
    pub fn close_window() {
        let hwnd = find_window();
        if hwnd != 0 {
            // SAFETY: a window handle just returned by FindWindowW; the message carries no pointers.
            unsafe {
                windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW(
                    hwnd as *mut core::ffi::c_void,
                    windows_sys::Win32::UI::WindowsAndMessaging::WM_CLOSE,
                    0,
                    0,
                );
            }
            std::thread::sleep(Duration::from_millis(150));
        }
    }

    /// Hands the memory this program does not need right now back to Windows. The pages that are
    /// used again are simply loaded again, so this costs nothing noticeable.
    fn trim_memory() {
        // SAFETY: the pseudo handle of the current process needs no cleanup.
        unsafe {
            let process = windows_sys::Win32::System::Threading::GetCurrentProcess();
            windows_sys::Win32::System::ProcessStatus::K32EmptyWorkingSet(process);
        }
    }

    fn rgba(bytes: &[u8], size: u32) -> Option<(Vec<u8>, u32, u32)> {
        let img = image::load_from_memory(bytes).ok()?;
        let img = img.resize(size, size, image::imageops::FilterType::Lanczos3).to_rgba8();
        let (w, h) = img.dimensions();
        Some((img.into_raw(), w, h))
    }

    fn tray_icon_of(bytes: &[u8]) -> Option<tray_icon::Icon> {
        let (d, w, h) = rgba(bytes, 32)?;
        tray_icon::Icon::from_rgba(d, w, h).ok()
    }

    /// Edge ships with Windows 10/11; Chrome is the fallback.
    fn find_browser() -> Option<PathBuf> {
        let local = std::env::var("LOCALAPPDATA").unwrap_or_default();
        [
            r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe".to_string(),
            r"C:\Program Files\Microsoft\Edge\Application\msedge.exe".to_string(),
            r"C:\Program Files\Google\Chrome\Application\chrome.exe".to_string(),
            r"C:\Program Files (x86)\Google\Chrome\Application\chrome.exe".to_string(),
            format!(r"{local}\Google\Chrome\Application\chrome.exe"),
        ]
        .into_iter()
        .map(PathBuf::from)
        .find(|p| p.is_file())
    }

    /// Brings the window to the front, or opens it.
    pub fn open_window(url: &str) {
        let hwnd = find_window();
        if hwnd != 0 {
            // SAFETY: a window handle just returned by FindWindowW.
            unsafe {
                let handle = hwnd as *mut core::ffi::c_void;
                ShowWindow(handle, if IsIconic(handle) != 0 { SW_RESTORE } else { SW_SHOW });
                SetForegroundWindow(handle);
            }
            return;
        }
        let profile = crate::config::bin_dir().parent().map(|p| p.join("app-window")).unwrap_or_default();
        let opened = find_browser().is_some_and(|exe| {
            crate::engines::command(exe)
                .arg(format!("--app={url}"))
                .arg(format!("--user-data-dir={}", profile.display()))
                .args(["--window-size=1060,840", "--no-first-run", "--no-default-browser-check", "--disable-extensions"])
                .spawn()
                .is_ok()
        });
        if !opened {
            // No Edge or Chrome: the default browser, as a normal tab
            let _ = crate::engines::command("rundll32").args(["url.dll,FileProtocolHandler", url]).spawn();
        }
    }

    mod hotkeys {
        use global_hotkey::{
            GlobalHotKeyManager,
            hotkey::{Code, HotKey, Modifiers},
        };

        /// "Ctrl+Alt+R" -> hotkey. Unknown keys fall back to R, like the Python version.
        pub fn parse_hotkey(text: &str) -> HotKey {
            let default = HotKey::new(Some(Modifiers::CONTROL | Modifiers::ALT), Code::KeyR);
            if text.trim().is_empty() {
                return default;
            }
            let parts: Vec<String> = text.split('+').map(|p| p.trim().to_uppercase()).collect();
            let mut mods = Modifiers::empty();
            for p in &parts {
                match p.as_str() {
                    "CTRL" | "CONTROL" => mods |= Modifiers::CONTROL,
                    "ALT" => mods |= Modifiers::ALT,
                    "SHIFT" => mods |= Modifiers::SHIFT,
                    "WIN" | "WINDOWS" => mods |= Modifiers::META,
                    _ => {}
                }
            }
            let code = parts.last().and_then(|k| key_code(k)).unwrap_or(Code::KeyR);
            HotKey::new(if mods.is_empty() { None } else { Some(mods) }, code)
        }

        fn key_code(key: &str) -> Option<Code> {
            const LETTERS: [Code; 26] = [
                Code::KeyA, Code::KeyB, Code::KeyC, Code::KeyD, Code::KeyE, Code::KeyF, Code::KeyG,
                Code::KeyH, Code::KeyI, Code::KeyJ, Code::KeyK, Code::KeyL, Code::KeyM, Code::KeyN,
                Code::KeyO, Code::KeyP, Code::KeyQ, Code::KeyR, Code::KeyS, Code::KeyT, Code::KeyU,
                Code::KeyV, Code::KeyW, Code::KeyX, Code::KeyY, Code::KeyZ,
            ];
            const DIGITS: [Code; 10] = [
                Code::Digit0, Code::Digit1, Code::Digit2, Code::Digit3, Code::Digit4, Code::Digit5,
                Code::Digit6, Code::Digit7, Code::Digit8, Code::Digit9,
            ];
            const FUNCTION: [Code; 12] = [
                Code::F1, Code::F2, Code::F3, Code::F4, Code::F5, Code::F6, Code::F7, Code::F8,
                Code::F9, Code::F10, Code::F11, Code::F12,
            ];
            match key.as_bytes() {
                [c @ b'A'..=b'Z'] => Some(LETTERS[(c - b'A') as usize]),
                [c @ b'0'..=b'9'] => Some(DIGITS[(c - b'0') as usize]),
                [b'F', rest @ ..] => {
                    let n: usize = std::str::from_utf8(rest).ok()?.parse().ok()?;
                    (1..=12).contains(&n).then(|| FUNCTION[n - 1])
                }
                _ => None,
            }
        }

        /// Owns the registered hotkey. Registering happens on the main thread only.
        pub struct Hotkeys {
            manager: Option<GlobalHotKeyManager>,
            current: Option<HotKey>,
            wanted: Option<String>,
        }

        impl Hotkeys {
            pub fn new() -> Self {
                let manager = GlobalHotKeyManager::new().map_err(|e| eprintln!("Hotkeys unavailable: {e}")).ok();
                Hotkeys { manager, current: None, wanted: None }
            }

            pub fn update(&mut self, enabled: bool, text: &str) {
                let Some(manager) = &self.manager else { return };
                if let Some(old) = self.current.take() {
                    let _ = manager.unregister(old);
                }
                self.wanted = enabled.then(|| text.to_string());
                if enabled {
                    let hotkey = parse_hotkey(text);
                    match manager.register(hotkey) {
                        Ok(()) => self.current = Some(hotkey),
                        Err(e) => eprintln!("[RubyDown] Warning: Could not register global hotkey {text}: {e}"),
                    }
                }
            }

            /// Tries again when the hotkey is wanted but could not be taken yet.
            pub fn retry(&mut self) {
                if self.current.is_none() {
                    if let Some(text) = self.wanted.clone() {
                        self.update(true, &text);
                    }
                }
            }

            pub fn id(&self) -> Option<u32> {
                self.current.map(|h| h.id())
            }
        }

        #[cfg(test)]
        mod tests {
            use super::*;

            #[test]
            fn hotkeys_parse() {
                let expected = HotKey::new(Some(Modifiers::CONTROL | Modifiers::ALT), Code::KeyR);
                assert_eq!(parse_hotkey("Ctrl+Alt+R").id(), expected.id());
                assert_eq!(parse_hotkey("").id(), expected.id());
                assert_eq!(parse_hotkey("shift+f5").id(), HotKey::new(Some(Modifiers::SHIFT), Code::F5).id());
            }
        }
    }

    fn tray_labels(lang: &str) -> (&'static str, &'static str, &'static str) {
        match lang {
            "en" => ("Open RubyDown", "Quit RubyDown Completely", "Update available"),
            "ru" => ("Открыть RubyDown", "Закрыть RubyDown полностью", "Доступно обновление"),
            _ => ("פתח את RubyDown", "סגור את RubyDown לחלוטין", "יש עדכון חדש"),
        }
    }

    struct MenuIds {
        open: Option<tray_icon::menu::MenuId>,
        update: Option<tray_icon::menu::MenuId>,
        exit: Option<tray_icon::menu::MenuId>,
    }

    fn rebuild_menu(tray: &Option<tray_icon::TrayIcon>, version: &Option<String>, app: &App, ids: &mut MenuIds) {
        use tray_icon::menu::{Menu, MenuItem, PredefinedMenuItem};
        let Some(tray) = tray else { return };
        let (open_text, exit_text, update_text) = tray_labels(&app.lang());
        let menu = Menu::new();
        ids.update = None;
        if let Some(v) = version {
            let item = MenuItem::new(format!("{update_text} ({v})"), true, None);
            ids.update = Some(item.id().clone());
            let _ = menu.append(&item);
        }
        let open = MenuItem::new(open_text, true, None);
        let exit = MenuItem::new(exit_text, true, None);
        let _ = menu.append(&open);
        let _ = menu.append(&PredefinedMenuItem::separator());
        let _ = menu.append(&exit);
        ids.open = Some(open.id().clone());
        ids.exit = Some(exit.id().clone());
        tray.set_menu(Some(Box::new(menu)));
    }

    /// Runs the tray icon and hotkey until the program ends. Never returns.
    pub fn run(app: Arc<App>, url: String, background: bool) -> ! {
        let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
        let proxy = event_loop.create_proxy();
        {
            let proxy = Mutex::new(proxy.clone());
            let _ = app.ui.set(Box::new(move |cmd| {
                if let Ok(p) = proxy.lock() {
                    let _ = p.send_event(UserEvent::Ui(cmd));
                }
            }));
        }

        let p = proxy.clone();
        tray_icon::TrayIconEvent::set_event_handler(Some(move |e| {
            let _ = p.send_event(UserEvent::Tray(e));
        }));
        let p = proxy.clone();
        tray_icon::menu::MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |e| {
            let _ = p.send_event(UserEvent::Menu(e));
        })));
        let p = proxy.clone();
        global_hotkey::GlobalHotKeyEvent::set_event_handler(Some(move |e| {
            let _ = p.send_event(UserEvent::Hotkey(e));
        }));

        let mut builder = tray_icon::TrayIconBuilder::new().with_tooltip("RubyDown").with_menu_on_left_click(false);
        if let Some(icon) = tray_icon_of(ICON) {
            builder = builder.with_icon(icon);
        }
        let tray = builder.build().map_err(|e| eprintln!("Tray icon failed: {e}")).ok();

        let mut hotkeys = hotkeys::Hotkeys::new();
        let cfg = app.cfg();
        hotkeys.update(cfg.hotkey_enabled, &cfg.hotkey);

        let mut ids = MenuIds { open: None, update: None, exit: None };
        let mut update_version: Option<String> = None;
        rebuild_menu(&tray, &update_version, &app, &mut ids);

        // Tell the loop when the window that was open is gone
        let p = proxy.clone();
        std::thread::spawn(move || {
            let mut was_open = false;
            loop {
                std::thread::sleep(Duration::from_secs(2));
                let open = find_window() != 0;
                if was_open && !open {
                    let _ = p.send_event(UserEvent::WindowClosed);
                }
                was_open = open;
            }
        });

        // For a minute after start-up, take the hotkey again if it was busy
        let p = proxy.clone();
        std::thread::spawn(move || {
            for _ in 0..12 {
                std::thread::sleep(Duration::from_secs(5));
                let _ = p.send_event(UserEvent::HotkeyRetry);
            }
        });

        // Keep the resident memory small: after start-up, and then now and then while idle
        std::thread::spawn(|| {
            std::thread::sleep(Duration::from_secs(4));
            loop {
                trim_memory();
                std::thread::sleep(Duration::from_secs(5));
            }
        });

        if !background {
            open_window(&url);
        }

        event_loop.run(move |event, _target, control_flow| {
            *control_flow = ControlFlow::Wait;
            match event {
                Event::UserEvent(UserEvent::Ui(command)) => match command {
                    UiCommand::Show => open_window(&url),
                    UiCommand::Quit => app.quit(),
                    UiCommand::Hotkey { enabled, text } => hotkeys.update(enabled, &text),
                    UiCommand::TrayUpdate(version) => {
                        if version != update_version {
                            update_version = version;
                            if let Some(t) = &tray {
                                let (_, _, update_text) = tray_labels(&app.lang());
                                if let Some(i) = tray_icon_of(if update_version.is_some() { ICON_UPDATE } else { ICON }) {
                                    let _ = t.set_icon(Some(i));
                                }
                                let tip = match &update_version {
                                    Some(v) => format!("RubyDown - {update_text} ({v})"),
                                    None => "RubyDown".to_string(),
                                };
                                let _ = t.set_tooltip(Some(tip));
                            }
                            rebuild_menu(&tray, &update_version, &app, &mut ids);
                        }
                    }
                },
                Event::UserEvent(UserEvent::Tray(tray_icon::TrayIconEvent::Click {
                    button: tray_icon::MouseButton::Left,
                    button_state: tray_icon::MouseButtonState::Up,
                    ..
                })) => open_window(&url),
                Event::UserEvent(UserEvent::Menu(e)) => {
                    if Some(&e.id) == ids.open.as_ref() || Some(&e.id) == ids.update.as_ref() {
                        open_window(&url);
                    } else if Some(&e.id) == ids.exit.as_ref() {
                        app.quit();
                    }
                }
                Event::UserEvent(UserEvent::Hotkey(e)) => {
                    if e.state == global_hotkey::HotKeyState::Pressed && Some(e.id) == hotkeys.id() {
                        if let Ok(mut clipboard) = arboard::Clipboard::new() {
                            if let Ok(text) = clipboard.get_text() {
                                let clip = text.trim().to_string();
                                if is_valid_url(&clip) {
                                    if let Ok(mut pending) = app.pending_url.lock() {
                                        *pending = Some(clip);
                                    }
                                }
                            }
                        }
                        open_window(&url);
                    }
                }
                Event::UserEvent(UserEvent::HotkeyRetry) => hotkeys.retry(),
                Event::UserEvent(UserEvent::WindowClosed) => {
                    trim_memory();
                    // With the hotkey off nothing could bring the window back, so closing it ends the program
                    if !app.cfg().hotkey_enabled {
                        app.quit();
                    }
                }
                _ => {}
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipboard_urls_are_recognised() {
        assert!(is_valid_url("https://youtu.be/x"));
        assert!(is_valid_url("www.example.com/a"));
        assert!(!is_valid_url("hello world"));
        assert!(!is_valid_url("https://a.com b"));
    }
}
