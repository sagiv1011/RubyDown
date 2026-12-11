import os
import sys

# Ensure WebView2 locates msedgewebview2.exe on modern Windows (EdgeCore / Edge paths)
if os.name == 'nt' and 'WEBVIEW2_BROWSER_EXECUTABLE_FOLDER' not in os.environ:
    search_dirs = [
        r"C:\Program Files (x86)\Microsoft\EdgeCore",
        r"C:\Program Files\Microsoft\EdgeCore",
        r"C:\Program Files (x86)\Microsoft\EdgeWebView\Application",
        r"C:\Program Files\Microsoft\EdgeWebView\Application",
        r"C:\Program Files (x86)\Microsoft\Edge\Application",
        r"C:\Program Files\Microsoft\Edge\Application",
        os.path.expandvars(r"%LOCALAPPDATA%\Microsoft\EdgeWebView\Application"),
        os.path.expandvars(r"%LOCALAPPDATA%\Microsoft\EdgeCore")
    ]
    for base in search_dirs:
        if os.path.isdir(base):
            for sub in sorted(os.listdir(base), reverse=True):
                cand = os.path.join(base, sub)
                if os.path.isfile(os.path.join(cand, "msedgewebview2.exe")):
                    os.environ["WEBVIEW2_BROWSER_EXECUTABLE_FOLDER"] = cand
                    break
            if 'WEBVIEW2_BROWSER_EXECUTABLE_FOLDER' in os.environ:
                break

import threading
import time
import webview
from app import app, init_app, APP_NAME, UPDATE_LISTENERS, watch_for_updates

def start_flask():
    app.run(host='127.0.0.1', port=5000, debug=False, use_reloader=False)

def wait_for_server(url='http://127.0.0.1:5000', timeout=6.0):
    start = time.time()
    while time.time() - start < timeout:
        try:
            import urllib.request
            req = urllib.request.Request(url, headers={'User-Agent': 'RubyDown-Check'})
            with urllib.request.urlopen(req, timeout=0.4) as resp:
                if resp.status == 200:
                    return True
        except Exception:
            time.sleep(0.08)
    return False

def check_already_running():
    """If RubyDown is already running (e.g. in background), wake it up and exit."""
    try:
        import urllib.request
        req = urllib.request.Request('http://127.0.0.1:5000/api/show-window', data=b'{}', headers={'Content-Type': 'application/json'})
        with urllib.request.urlopen(req, timeout=0.8) as resp:
            if resp.status == 200:
                return True
    except Exception:
        pass
    return False

def main():
    # If already running, just bring existing window to front and exit
    if '--browser' not in sys.argv and check_already_running():
        sys.exit(0)

    init_app()
    
    # CLI check: if user passed --browser or --server, run in browser/headless mode
    if '--browser' in sys.argv:
        import webbrowser
        def open_browser():
            time.sleep(0.8)
            webbrowser.open('http://127.0.0.1:5000')
        threading.Thread(target=open_browser, daemon=True).start()
        app.run(host='127.0.0.1', port=5000, debug=False)
        return

    # Start Flask server in background thread
    server_thread = threading.Thread(target=start_flask, daemon=True)
    server_thread.start()
    
    # Wait until Flask server is confirmed ready and accepting connections
    wait_for_server('http://127.0.0.1:5000', timeout=6.0)
    
    # Base directory for assets (supports PyInstaller bundle mode)
    if getattr(sys, 'frozen', False):
        base_dir = sys._MEIPASS
    else:
        base_dir = os.path.dirname(os.path.abspath(__file__))
        
    icon_path = os.path.join(base_dir, 'app_icon.ico')
    is_background = '--background' in sys.argv
    
    # Try starting native desktop window; fallback to default browser if WebView2 runtime is missing/broken
    try:
        # Create native standalone desktop window
        window = webview.create_window(
            title='RubyDown',
            url='http://127.0.0.1:5000',
            width=1060,
            height=840,
            min_size=(780, 600),
            hidden=is_background,
            text_select=True,
            zoomable=True
        )
        
        # Intercept close ('X') button: if hotkey is active, hide window so shortcut stays active!
        def on_closing():
            from app import CURRENT_CONFIG
            # Linux has no tray icon or hotkey yet, so a hidden window could not be reached
            if os.name == 'nt' and CURRENT_CONFIG.get('hotkey_enabled', True):
                window.hide()
                # Hidden settings must not keep accepting new phones. In a thread: calling the
                # page from inside this event would hang the window
                threading.Thread(target=window.evaluate_js, daemon=True, args=(
                    "document.getElementById('settingsModal').style.display = 'none'",)).start()
                release_memory_later()
                return False  # Prevents destroying window and keeps background listener alive
            return True  # Allows full exit if hotkey is disabled
            
        window.events.closing += on_closing
        
        # Register window and start global hotkey listener
        from hotkey import set_global_window, hotkey_manager, release_memory_later
        from app import CURRENT_CONFIG
        set_global_window(window)
        if is_background:
            release_memory_later(20.0)  # hidden from the start; give the page time to load

        hotkey_enabled = CURRENT_CONFIG.get('hotkey_enabled', True)
        hotkey_str = CURRENT_CONFIG.get('hotkey', 'Ctrl+Alt+R')
        hotkey_manager.start(enabled=hotkey_enabled, hotkey_str=hotkey_str)
        
        # Start system tray icon
        tray_manager = None
        if os.name == 'nt':
            from tray import tray_manager
            tray_manager.start(icon_path)
            UPDATE_LISTENERS.append(tray_manager.set_update)
            watch_for_updates()
        
        # Start webview GUI event loop
        if os.name == 'nt':
            webview.start(gui='edgechromium', icon=icon_path if os.path.exists(icon_path) else None)
        else:
            webview.start()
        
        # Clean exit on window close
        if tray_manager:
            tray_manager.stop()
        hotkey_manager.stop()
        os._exit(0)
    except Exception as e:
        print(f"Native desktop window initialization error: {e}")
        print("Switching seamlessly to default browser mode...")
        import webbrowser
        webbrowser.open('http://127.0.0.1:5000')
        # Keep Flask server running
        try:
            while True:
                time.sleep(1)
        except (KeyboardInterrupt, SystemExit):
            os._exit(0)

if __name__ == '__main__':
    main()
