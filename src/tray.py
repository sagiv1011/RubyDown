import os
import sys
import threading
import time
import ctypes
from ctypes import wintypes

# Win32 definitions
user32 = ctypes.windll.user32
kernel32 = ctypes.windll.kernel32
shell32 = ctypes.windll.shell32

LRESULT = ctypes.c_ssize_t
WNDPROC = ctypes.WINFUNCTYPE(LRESULT, wintypes.HWND, wintypes.UINT, wintypes.WPARAM, wintypes.LPARAM)

user32.DefWindowProcW.argtypes = [wintypes.HWND, wintypes.UINT, wintypes.WPARAM, wintypes.LPARAM]
user32.DefWindowProcW.restype = LRESULT

WM_USER = 0x0400
WM_TRAYICON = WM_USER + 20
WM_DESTROY = 0x0002
WM_COMMAND = 0x0111
WM_LBUTTONUP = 0x0202
WM_LBUTTONDBLCLK = 0x0203
WM_RBUTTONUP = 0x0205

NIM_ADD = 0x00000000
NIM_MODIFY = 0x00000001
NIM_DELETE = 0x00000002

NIF_MESSAGE = 0x00000001
NIF_ICON = 0x00000002
NIF_TIP = 0x00000004

IMAGE_ICON = 1
LR_LOADFROMFILE = 0x00000010
LR_DEFAULTSIZE = 0x00000040

MF_STRING = 0x00000000
MF_SEPARATOR = 0x00000800
TPM_RIGHTALIGN = 0x0008
TPM_BOTTOMALIGN = 0x0020
TPM_RETURNCMD = 0x0100

ID_OPEN = 1001
ID_EXIT = 1002
ID_UPDATE = 1003

class WNDCLASSW(ctypes.Structure):
    _fields_ = [
        ('style', wintypes.UINT),
        ('lpfnWndProc', WNDPROC),
        ('cbClsExtra', ctypes.c_int),
        ('cbWndExtra', ctypes.c_int),
        ('hInstance', wintypes.HINSTANCE),
        ('hIcon', wintypes.HICON),
        ('hCursor', wintypes.HICON),
        ('hbrBackground', wintypes.HBRUSH),
        ('lpszMenuName', wintypes.LPCWSTR),
        ('lpszClassName', wintypes.LPCWSTR),
    ]

class NOTIFYICONDATAW(ctypes.Structure):
    _fields_ = [
        ('cbSize', wintypes.DWORD),
        ('hWnd', wintypes.HWND),
        ('uID', wintypes.UINT),
        ('uFlags', wintypes.UINT),
        ('uCallbackMessage', wintypes.UINT),
        ('hIcon', wintypes.HICON),
        ('szTip', wintypes.WCHAR * 128),
        ('dwState', wintypes.DWORD),
        ('dwStateMask', wintypes.DWORD),
        ('szInfo', wintypes.WCHAR * 256),
        ('uTimeoutOrVersion', wintypes.UINT),
        ('szInfoTitle', wintypes.WCHAR * 64),
        ('dwInfoFlags', wintypes.DWORD),
        ('guidItem', ctypes.c_byte * 16),
        ('hBalloonIcon', wintypes.HICON),
    ]

class TrayIconManager:
    def __init__(self):
        self.hwnd = None
        self.hicon = None
        self.nid = None
        self.thread = None
        self._running = False
        self._wnd_proc_ref = None
        self.update_version = None
        self.update_hicon = None

    def start(self, icon_path=None):
        if self._running or os.name != 'nt':
            return
        self._running = True
        self.thread = threading.Thread(target=self._run, args=(icon_path,), daemon=True)
        self.thread.start()

    def _run(self, icon_path):
        hinst = kernel32.GetModuleHandleW(None)
        class_name = f"RubyDownTrayClass_{os.getpid()}"

        def wnd_proc(hwnd, msg, wparam, lparam):
            if msg == WM_TRAYICON:
                event = lparam & 0xFFFF
                if event in (WM_LBUTTONUP, WM_LBUTTONDBLCLK):
                    self.open_app()
                elif event == WM_RBUTTONUP:
                    self.show_context_menu(hwnd)
                return 0
            elif msg in (WM_DESTROY, 0x0010, 0x0011, 0x0016):
                self._remove_icon()
                user32.PostQuitMessage(0)
                threading.Thread(target=self.exit_app, daemon=True).start()
                return 0
            return user32.DefWindowProcW(hwnd, msg, wparam, lparam)

        self._wnd_proc_ref = WNDPROC(wnd_proc)

        wc = WNDCLASSW()
        wc.lpfnWndProc = self._wnd_proc_ref
        wc.hInstance = hinst
        wc.lpszClassName = class_name
        user32.RegisterClassW(ctypes.byref(wc))

        self.hwnd = user32.CreateWindowExW(
            0, class_name, "RubyDownTrayWindow", 0,
            0, 0, 0, 0, None, None, hinst, None
        )

        # Load Icon
        if icon_path and os.path.exists(icon_path):
            self.hicon = user32.LoadImageW(None, icon_path, IMAGE_ICON, 16, 16, LR_LOADFROMFILE)
        if not self.hicon:
            self.hicon = user32.LoadIconW(None, wintypes.LPCWSTR(32512))

        self.nid = NOTIFYICONDATAW()
        self.nid.cbSize = ctypes.sizeof(NOTIFYICONDATAW)
        self.nid.hWnd = self.hwnd
        self.nid.uID = 1
        self.nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP
        self.nid.uCallbackMessage = WM_TRAYICON
        # The same icon with a dot, used while a newer version waits
        if icon_path:
            badge_path = os.path.join(os.path.dirname(icon_path), 'app_icon_update.ico')
            if os.path.exists(badge_path):
                self.update_hicon = user32.LoadImageW(None, badge_path, IMAGE_ICON, 16, 16, LR_LOADFROMFILE)

        self._apply_update_state()
        shell32.Shell_NotifyIconW(NIM_ADD, ctypes.byref(self.nid))

        msg = wintypes.MSG()
        while self._running and user32.GetMessageW(ctypes.byref(msg), None, 0, 0) > 0:
            user32.TranslateMessage(ctypes.byref(msg))
            user32.DispatchMessageW(ctypes.byref(msg))

        self._remove_icon()
        if self.hwnd:
            user32.DestroyWindow(self.hwnd)
        user32.UnregisterClassW(class_name, hinst)

    def set_update(self, version):
        """Marks the tray icon while a newer version exists (version=None removes the mark)."""
        if version == self.update_version:
            return
        self.update_version = version
        if self.nid:
            self._apply_update_state()
            shell32.Shell_NotifyIconW(NIM_MODIFY, ctypes.byref(self.nid))

    def _apply_update_state(self):
        marked = bool(self.update_version)
        self.nid.hIcon = (self.update_hicon or self.hicon) if marked else self.hicon
        self.nid.szTip = f"RubyDown - {self._labels()['update']} ({self.update_version})" if marked else "RubyDown"

    def _labels(self):
        try:
            from app import CURRENT_CONFIG
            lang = CURRENT_CONFIG.get("language", "he")
        except Exception:
            lang = "he"
        labels = {
            'he': {'open': 'פתח את RubyDown', 'exit': 'סגור את RubyDown לחלוטין', 'update': 'יש עדכון חדש'},
            'en': {'open': 'Open RubyDown', 'exit': 'Quit RubyDown Completely', 'update': 'Update available'},
            'ru': {'open': 'Открыть RubyDown', 'exit': 'Закрыть RubyDown полностью', 'update': 'Доступно обновление'},
        }
        return labels.get(lang, labels['en'])

    def show_context_menu(self, hwnd):
        l = self._labels()

        hmenu = user32.CreatePopupMenu()
        if self.update_version:
            user32.AppendMenuW(hmenu, MF_STRING, ID_UPDATE, f"{l['update']} ({self.update_version})")
        user32.AppendMenuW(hmenu, MF_STRING, ID_OPEN, l['open'])
        user32.AppendMenuW(hmenu, MF_SEPARATOR, 0, None)
        user32.AppendMenuW(hmenu, MF_STRING, ID_EXIT, l['exit'])

        pos = wintypes.POINT()
        user32.GetCursorPos(ctypes.byref(pos))

        user32.SetForegroundWindow(hwnd)
        cmd = user32.TrackPopupMenu(
            hmenu,
            TPM_RIGHTALIGN | TPM_BOTTOMALIGN | TPM_RETURNCMD,
            pos.x, pos.y, 0, hwnd, None
        )
        user32.DestroyMenu(hmenu)

        if cmd in (ID_OPEN, ID_UPDATE):  # opening the window shows the update screen
            self.open_app()
        elif cmd == ID_EXIT:
            self.exit_app()

    def open_app(self):
        try:
            from hotkey import bring_window_to_front
            bring_window_to_front()
        except Exception as e:
            print("Error bringing window to front:", e)

    def exit_app(self):
        self.stop()
        try:
            from hotkey import hotkey_manager
            hotkey_manager.stop()
        except Exception:
            pass
        os._exit(0)

    def _remove_icon(self):
        if self.nid:
            try:
                shell32.Shell_NotifyIconW(NIM_DELETE, ctypes.byref(self.nid))
            except Exception:
                pass
            self.nid = None

    def stop(self):
        self._running = False
        self._remove_icon()
        if self.hwnd:
            user32.PostMessageW(self.hwnd, WM_DESTROY, 0, 0)

tray_manager = TrayIconManager()
