import os
import sys
import threading
import time
import re
import json

# Win32 APIs for Windows
user32 = None
kernel32 = None

if os.name == 'nt':
    try:
        import ctypes
        from ctypes import wintypes
        user32 = ctypes.windll.user32
        kernel32 = ctypes.windll.kernel32

        user32.OpenClipboard.argtypes = [ctypes.c_void_p]
        user32.OpenClipboard.restype = ctypes.c_bool
        user32.CloseClipboard.argtypes = []
        user32.CloseClipboard.restype = ctypes.c_bool
        user32.GetClipboardData.argtypes = [ctypes.c_uint]
        user32.GetClipboardData.restype = ctypes.c_void_p
        kernel32.GlobalLock.argtypes = [ctypes.c_void_p]
        kernel32.GlobalLock.restype = ctypes.c_void_p
        kernel32.GlobalUnlock.argtypes = [ctypes.c_void_p]
        kernel32.GlobalUnlock.restype = ctypes.c_bool
    except Exception as e:
        print(f"Warning: Could not initialize Win32 ctypes in hotkey: {e}")

GLOBAL_WINDOW = None

def set_global_window(win):
    """Saves the pywebview Window instance for direct JS evaluation and focus."""
    global GLOBAL_WINDOW
    GLOBAL_WINDOW = win

def get_clipboard_text():
    """Reads Unicode text from the Windows system clipboard without external dependencies."""
    if not user32 or not kernel32:
        return None
    CF_UNICODETEXT = 13
    if not user32.OpenClipboard(None):
        return None
    try:
        handle = user32.GetClipboardData(CF_UNICODETEXT)
        if not handle:
            return None
        pointer = kernel32.GlobalLock(handle)
        if not pointer:
            return None
        import ctypes
        text = ctypes.c_wchar_p(pointer).value
        kernel32.GlobalUnlock(handle)
        return text
    except Exception:
        return None
    finally:
        user32.CloseClipboard()

def is_valid_url(text):
    if not text:
        return False
    t = text.strip()
    return bool(re.match(r'^(https?://|www\.)\S+', t, re.IGNORECASE))

_memory_timer = None
_memory_lock = threading.Lock()

def release_memory_later(delay=3.0):
    """Call when the window is hidden: after a moment, hands unused memory back to Windows."""
    global _memory_timer
    if os.name != 'nt':
        return
    if _memory_timer:
        _memory_timer.cancel()
    _memory_timer = threading.Timer(delay, _release_memory)
    _memory_timer.daemon = True
    _memory_timer.start()

def _release_memory():
    with _memory_lock:
        # The window may have been opened while this call was waiting
        if _memory_timer is not threading.current_thread():
            return
        _set_webview_memory(low=True)
        try:
            import ctypes
            kernel = ctypes.WinDLL('kernel32')
            kernel.GetCurrentProcess.restype = ctypes.c_void_p
            kernel.K32EmptyWorkingSet.argtypes = [ctypes.c_void_p]
            kernel.K32EmptyWorkingSet(kernel.GetCurrentProcess())
        except Exception as e:
            print(f"Error releasing memory: {e}")

def _restore_memory():
    global _memory_timer
    if not _memory_timer:
        return
    _memory_timer.cancel()
    _memory_timer = None
    with _memory_lock:
        _set_webview_memory(low=False)

def _set_webview_memory(low):
    """Asks WebView2 (the browser that draws the window) to use less memory while hidden."""
    if not GLOBAL_WINDOW:
        return
    try:
        from webview.platforms.winforms import BrowserView
        from Microsoft.Web.WebView2.Core import CoreWebView2MemoryUsageTargetLevel as Level
        from System import Func, Type
        form = BrowserView.instances[GLOBAL_WINDOW.uid]

        def apply():
            core = form.browser.webview.CoreWebView2
            if core:
                core.MemoryUsageTargetLevel = Level.Low if low else Level.Normal

        form.Invoke(Func[Type](apply))  # WebView2 may only be touched from the window's thread
    except Exception as e:
        print(f"Error setting WebView2 memory level: {e}")

def bring_window_to_front():
    """Restores, unhides and focuses the RubyDown application window."""
    _restore_memory()
    if GLOBAL_WINDOW:
        try:
            GLOBAL_WINDOW.show()
            GLOBAL_WINDOW.restore()
        except Exception as e:
            print(f"Error unhiding window via webview: {e}")

    if user32:
        try:
            hwnd = user32.FindWindowW(None, "RubyDown")
            if hwnd:
                user32.ShowWindow(hwnd, 5)  # 5 = SW_SHOW
                user32.ShowWindow(hwnd, 9)  # 9 = SW_RESTORE
                user32.SetForegroundWindow(hwnd)
                user32.SwitchToThisWindow(hwnd, True)
        except Exception:
            pass

    if GLOBAL_WINDOW:
        # Offer a waiting update on every opening. In a thread: evaluate_js can block the caller
        threading.Thread(target=_offer_update, daemon=True).start()

def _offer_update():
    try:
        GLOBAL_WINDOW.evaluate_js("if (window.checkForUpdate) { window.checkForUpdate(); }")
    except Exception as e:
        print(f"Error showing the update screen: {e}")

def on_hotkey_triggered():
    """Called when user presses the global hotkey anywhere in the operating system."""
    bring_window_to_front()
    
    # Read clipboard text
    clip = get_clipboard_text()
    if clip:
        clip_clean = clip.strip()
        if is_valid_url(clip_clean):
            # Send URL to frontend to auto-paste and inspect
            if GLOBAL_WINDOW:
                try:
                    js_code = f"if (window.handleGlobalPasteUrl) {{ window.handleGlobalPasteUrl({json.dumps(clip_clean)}); }}"
                    GLOBAL_WINDOW.evaluate_js(js_code)
                except Exception as e:
                    print(f"Error evaluating JS on hotkey trigger: {e}")

# Key modifier constants
MOD_ALT = 0x0001
MOD_CONTROL = 0x0002
MOD_SHIFT = 0x0004
MOD_WIN = 0x0008
MOD_NOREPEAT = 0x4000

HOTKEY_ID = 1001
WM_HOTKEY = 0x0312
WM_QUIT = 0x0012

def parse_hotkey(hotkey_str):
    """Parses a hotkey string like 'Ctrl+Alt+R' into (modifiers, virtual_key_code)."""
    if not hotkey_str:
        return MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, ord('R')
    parts = [p.strip().upper() for p in hotkey_str.split('+')]
    mod = MOD_NOREPEAT
    if 'CTRL' in parts or 'CONTROL' in parts:
        mod |= MOD_CONTROL
    if 'ALT' in parts:
        mod |= MOD_ALT
    if 'SHIFT' in parts:
        mod |= MOD_SHIFT
    if 'WIN' in parts or 'WINDOWS' in parts:
        mod |= MOD_WIN

    key = parts[-1]
    if len(key) == 1 and 'A' <= key <= 'Z':
        vk = ord(key)
    elif len(key) == 1 and '0' <= key <= '9':
        vk = ord(key)
    elif key.startswith('F') and key[1:].isdigit():
        num = int(key[1:])
        vk = 0x70 + (num - 1)  # VK_F1 is 0x70
    else:
        vk = ord('R')
    return mod, vk

class HotkeyManager:
    def __init__(self):
        self.thread = None
        self.thread_id = None
        self.running = False
        self.enabled = True
        self.hotkey_str = "Ctrl+Alt+R"
        self._lock = threading.Lock()

    def start(self, enabled=True, hotkey_str="Ctrl+Alt+R"):
        if not user32 or not kernel32:
            return
        self.enabled = enabled
        self.hotkey_str = hotkey_str or "Ctrl+Alt+R"
        if not self.enabled:
            return

        with self._lock:
            if self.running:
                return
            self.running = True
            self.thread = threading.Thread(target=self._run_loop, daemon=True)
            self.thread.start()

    def _run_loop(self):
        self.thread_id = kernel32.GetCurrentThreadId()
        mod, vk = parse_hotkey(self.hotkey_str)

        registered = user32.RegisterHotKey(None, HOTKEY_ID, mod, vk)
        if not registered:
            print(f"[RubyDown] Warning: Could not register global hotkey {self.hotkey_str}")
            self.running = False
            return

        import ctypes
        from ctypes import wintypes
        msg = wintypes.MSG()

        while self.running:
            res = user32.GetMessageW(ctypes.byref(msg), None, 0, 0)
            if res == 0 or res == -1:
                break
            if msg.message == WM_HOTKEY and msg.wParam == HOTKEY_ID:
                try:
                    on_hotkey_triggered()
                except Exception as e:
                    print(f"Error handling hotkey: {e}")
            elif msg.message == WM_QUIT:
                break
            user32.TranslateMessage(ctypes.byref(msg))
            user32.DispatchMessageW(ctypes.byref(msg))

        user32.UnregisterHotKey(None, HOTKEY_ID)
        self.running = False

    def update(self, enabled, hotkey_str):
        if not user32 or not kernel32:
            return
        with self._lock:
            self.enabled = enabled
            self.hotkey_str = hotkey_str or "Ctrl+Alt+R"

            if self.running and self.thread_id:
                user32.PostThreadMessageW(self.thread_id, WM_QUIT, 0, 0)
                self.running = False

        time.sleep(0.08)
        if self.enabled:
            self.start(self.enabled, self.hotkey_str)

    def stop(self):
        if not user32 or not kernel32:
            return
        with self._lock:
            if self.running and self.thread_id:
                user32.PostThreadMessageW(self.thread_id, WM_QUIT, 0, 0)
                self.running = False

hotkey_manager = HotkeyManager()
