import os
import sys

# Ensure stdout/stderr exist when running headless under pythonw.exe or PyInstaller
if sys.stdout is None:
    sys.stdout = open(os.devnull, 'w')
if sys.stderr is None:
    sys.stderr = open(os.devnull, 'w')

import json
import shutil
import zipfile
import subprocess
import threading
import time
import re
import uuid
import hashlib
import tempfile
from pathlib import Path
from urllib.parse import parse_qs, urlsplit
from flask import Flask, render_template, request, jsonify, send_from_directory, abort
import requests
import phone

APP_NAME = "RubyDown"
APP_VERSION = "1.5.3"
GITHUB_REPO = "sagiv1011/RubyDown"

# Directories
def user_dir(windows_var, xdg_var, xdg_default):
    """The per-user base folder: the Windows one, or the XDG one on Linux."""
    if os.name == 'nt':
        return Path(os.environ.get(windows_var, os.path.expanduser('~')))
    return Path(os.environ.get(xdg_var) or Path(os.path.expanduser('~')) / xdg_default)

APPDATA_DIR = user_dir('APPDATA', 'XDG_CONFIG_HOME', '.config') / APP_NAME
APPDATA_DIR.mkdir(parents=True, exist_ok=True)

LOCALAPPDATA_DIR = user_dir('LOCALAPPDATA', 'XDG_DATA_HOME', '.local/share') / APP_NAME / "bin"
LOCALAPPDATA_DIR.mkdir(parents=True, exist_ok=True)

CONFIG_FILE = APPDATA_DIR / "config.json"

# Subprocess creation flag: hide console windows completely on Windows
NO_WINDOW_FLAG = subprocess.CREATE_NO_WINDOW if os.name == 'nt' else 0

SUBFOLDERS = {
    'he': {'video': 'וידאו', 'audio': 'מוזיקה', 'image': 'תמונות'},
    'en': {'video': 'Video', 'audio': 'Music', 'image': 'Images'},
    'ru': {'video': 'Видео', 'audio': 'Музыка', 'image': 'Изображения'},
}

def get_subfolder_name(media_type, lang='he'):
    lang_map = SUBFOLDERS.get(lang, SUBFOLDERS['he'])
    return lang_map.get(media_type, lang_map['video'])

def ensure_default_subfolders(base_path, lang='he'):
    try:
        base = Path(base_path)
        base.mkdir(parents=True, exist_ok=True)
        target_names = SUBFOLDERS.get(lang, SUBFOLDERS['he'])
        
        # A user may pick any folder (even the home folder, which already holds "Music").
        # Renaming or removing folders is only safe inside a folder that RubyDown owns.
        if base.name.lower() != APP_NAME.lower():
            for name in target_names.values():
                (base / name).mkdir(parents=True, exist_ok=True)
            return

        # 1. Rename existing folders from other languages to target language
        for m_type in ('video', 'audio', 'image'):
            desired_name = target_names[m_type]
            desired_path = base / desired_name
            
            for other_lang, other_map in SUBFOLDERS.items():
                if other_lang == lang:
                    continue
                other_name = other_map[m_type]
                other_path = base / other_name
                if other_path.exists() and other_path.is_dir() and other_name != desired_name:
                    if not desired_path.exists():
                        try:
                            other_path.rename(desired_path)
                        except Exception:
                            pass
                    else:
                        try:
                            for item in other_path.iterdir():
                                dest_item = desired_path / item.name
                                if not dest_item.exists():
                                    shutil.move(str(item), str(dest_item))
                            if not any(other_path.iterdir()):
                                other_path.rmdir()
                        except Exception:
                            pass
            desired_path.mkdir(parents=True, exist_ok=True)
            
        # 2. Clean up any remaining empty folders from other languages
        for other_lang, other_map in SUBFOLDERS.items():
            if other_lang == lang:
                continue
            for other_name in other_map.values():
                p = base / other_name
                if p.exists() and p.is_dir() and p.name not in target_names.values():
                    try:
                        if not any(p.iterdir()):
                            p.rmdir()
                    except Exception:
                        pass
    except Exception as e:
        print(f"Error syncing subfolders: {e}")

def get_initial_language():
    """Detects initial language from Inno Setup registry entry or Windows UI language."""
    if os.name == 'nt':
        # 1. Check Registry set by Inno Setup installer
        try:
            import winreg
            with winreg.OpenKey(winreg.HKEY_CURRENT_USER, r"Software\RubyDown") as key:
                val, _ = winreg.QueryValueEx(key, "Language")
                val_lower = str(val).lower()
                if "heb" in val_lower:
                    return "he"
                elif "rus" in val_lower:
                    return "ru"
                elif "eng" in val_lower:
                    return "en"
        except Exception:
            pass

        # 2. Check Windows System UI Language
        try:
            import ctypes
            lang_id = ctypes.windll.kernel32.GetUserDefaultUILanguage() & 0xFF
            if lang_id == 0x0D:
                return "he"
            elif lang_id == 0x19:
                return "ru"
            else:
                return "en"
        except Exception:
            pass

    return "he"

def set_windows_autostart(enable=True):
    """Adds or removes RubyDown from Windows startup (Run registry key)."""
    if os.name != 'nt':
        return
    try:
        import winreg
        key_path = r"Software\Microsoft\Windows\CurrentVersion\Run"
        app_name = "RubyDown"
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, key_path, 0, winreg.KEY_SET_VALUE) as key:
            if enable:
                if getattr(sys, 'frozen', False):
                    cmd = f'"{sys.executable}" --background'
                else:
                    pythonw = sys.executable.replace('python.exe', 'pythonw.exe')
                    main_py = os.path.join(os.path.dirname(os.path.abspath(__file__)), 'main.py')
                    cmd = f'"{pythonw}" "{main_py}" --background'
                winreg.SetValueEx(key, app_name, 0, winreg.REG_SZ, cmd)
            else:
                try:
                    winreg.DeleteValue(key, app_name)
                except FileNotFoundError:
                    pass
    except Exception as e:
        print(f"Error updating autostart: {e}")

def load_config():
    """Loads config.json from APPDATA, or creates default."""
    default_dir = str(Path(os.path.expanduser("~")) / "Downloads" / APP_NAME)
    initial_lang = get_initial_language()
    default_config = {
        "default_download_dir": default_dir,
        "version": APP_VERSION,
        "first_run_completed": True,
        "language": initial_lang,
        "hotkey_enabled": True,
        "hotkey": "Ctrl+Alt+R",
        "autostart_enabled": True
    }
    
    if not CONFIG_FILE.exists():
        save_config(default_config)
        return default_config
        
    try:
        with open(CONFIG_FILE, 'r', encoding='utf-8') as f:
            cfg = json.load(f)
            if "default_download_dir" not in cfg:
                cfg["default_download_dir"] = default_dir
            if "language" not in cfg:
                cfg["language"] = initial_lang
            if "hotkey_enabled" not in cfg:
                cfg["hotkey_enabled"] = True
            if "hotkey" not in cfg:
                cfg["hotkey"] = "Ctrl+Alt+R"
            if "autostart_enabled" not in cfg:
                cfg["autostart_enabled"] = True
            return cfg
    except Exception:
        return default_config

def save_config(cfg):
    try:
        with open(CONFIG_FILE, 'w', encoding='utf-8') as f:
            json.dump(cfg, f, ensure_ascii=False, indent=2)
    except Exception as e:
        print(f"Error saving config: {e}")

# Load initial config
CURRENT_CONFIG = load_config()
ensure_default_subfolders(CURRENT_CONFIG.get("default_download_dir"), CURRENT_CONFIG.get("language", "he"))

def get_tool_path(tool_name):
    r"""
    Finds the tool (yt-dlp or ffmpeg).
    1. Checks System PATH (User's already installed tools).
    2. Checks Isolated AppData bin directory (%LOCALAPPDATA%\RubyDown\bin).
    3. Checks local application bin directory.
    """
    exe_name = f"{tool_name}.exe" if os.name == 'nt' else tool_name
    
    # 1. System PATH
    system_path = shutil.which(tool_name)
    if system_path:
        return system_path
        
    # 2. Isolated LocalAppData
    isolated_path = LOCALAPPDATA_DIR / exe_name
    if isolated_path.exists():
        return str(isolated_path)
        
    # 3. Application bundle bin
    app_base = Path(sys.executable).parent if getattr(sys, 'frozen', False) else Path(__file__).parent
    bundle_bin = app_base / "bin" / exe_name
    if bundle_bin.exists():
        return str(bundle_bin)
        
    return tool_name

def get_engine_status():
    """Checks whether tools are detected and where they originate."""
    yt_path = get_tool_path('yt-dlp')
    ffmpeg_path = get_tool_path('ffmpeg')

    yt_system = shutil.which('yt-dlp')
    ffmpeg_system = shutil.which('ffmpeg')

    # get_tool_path returns the bare name only when the tool was not found anywhere
    yt_found = yt_path != 'yt-dlp'
    ffmpeg_found = ffmpeg_path != 'ffmpeg'

    yt_source = "מערכתי (System)" if yt_system else ("מבודד (RubyDown)" if yt_found else "לא נמצא")
    ffmpeg_source = "מערכתי (System)" if ffmpeg_system else ("מבודד (RubyDown)" if ffmpeg_found else "לא נמצא")

    return {
        "yt_dlp": {"found": yt_found, "path": yt_path, "source": yt_source},
        "ffmpeg": {"found": ffmpeg_found, "path": ffmpeg_path, "source": ffmpeg_source}
    }

DEPENDENCY_STATE = {
    'is_downloading': False,
    'step': '',
    'percent': 0,
    'error': None
}
DEPENDENCY_LOCK = threading.Lock()

def download_file_with_progress(url, dest_path, start_pct, end_pct, step_desc, headers=None):
    global DEPENDENCY_STATE
    dest_path = Path(dest_path)
    temp_path = dest_path.with_suffix('.tmp')
    
    req_headers = {'User-Agent': 'Mozilla/5.0 (Windows NT 10.0; Win64; x64)'}
    if headers:
        req_headers.update(headers)
        
    with requests.get(url, headers=req_headers, stream=True, timeout=(15, 60)) as r:
        r.raise_for_status()
        total_size = int(r.headers.get('content-length', 0))
        downloaded = 0
        with open(temp_path, 'wb') as f:
            for chunk in r.iter_content(chunk_size=131072):
                if chunk:
                    f.write(chunk)
                    downloaded += len(chunk)
                    if total_size > 0:
                        chunk_pct = downloaded / total_size
                        current_pct = int(start_pct + chunk_pct * (end_pct - start_pct))
                    else:
                        current_pct = start_pct
                    with DEPENDENCY_LOCK:
                        DEPENDENCY_STATE['percent'] = min(current_pct, end_pct)
                        DEPENDENCY_STATE['step'] = step_desc
                        
    if dest_path.exists():
        try:
            dest_path.unlink()
        except Exception:
            pass
    temp_path.replace(dest_path)

def try_winget_install(package_id):
    if os.name != 'nt':
        return False
    winget_path = shutil.which('winget')
    if not winget_path:
        return False
    try:
        cmd = [
            winget_path, 'install', '--id', package_id,
            '--silent', '--accept-package-agreements', '--accept-source-agreements',
            '--disable-interactivity'
        ]
        res = subprocess.run(cmd, capture_output=True, text=True, creationflags=NO_WINDOW_FLAG, timeout=120)
        return res.returncode == 0
    except Exception as err:
        print(f"winget error for {package_id}: {err}")
        return False

def auto_install_missing_dependencies():
    global DEPENDENCY_STATE
    with DEPENDENCY_LOCK:
        if DEPENDENCY_STATE['is_downloading']:
            return
        DEPENDENCY_STATE['is_downloading'] = True
        DEPENDENCY_STATE['percent'] = 0
        DEPENDENCY_STATE['error'] = None
        DEPENDENCY_STATE['step'] = 'בודק רכיבים...'

    try:
        LOCALAPPDATA_DIR.mkdir(parents=True, exist_ok=True)
        eng = get_engine_status()
        
        # 1. yt-dlp.exe
        if not eng['yt_dlp']['found']:
            installed = False
            if shutil.which('winget'):
                with DEPENDENCY_LOCK:
                    DEPENDENCY_STATE['step'] = 'מתקין yt-dlp (WinGet)...'
                    DEPENDENCY_STATE['percent'] = 5
                if try_winget_install('yt-dlp.yt-dlp'):
                    eng = get_engine_status()
                    if eng['yt_dlp']['found']:
                        installed = True
            if not installed:
                yt_dest = LOCALAPPDATA_DIR / ('yt-dlp.exe' if os.name == 'nt' else 'yt-dlp')
                yt_url = "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe" if os.name == 'nt' else "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp"
                with DEPENDENCY_LOCK:
                    DEPENDENCY_STATE['step'] = 'מוריד מנוע yt-dlp...'
                    DEPENDENCY_STATE['percent'] = 5
                download_file_with_progress(yt_url, yt_dest, 5, 30, 'מוריד מנוע yt-dlp...')
                if os.name != 'nt':
                    os.chmod(yt_dest, 0o755)

        # 2. FFmpeg
        eng = get_engine_status()
        if not eng['ffmpeg']['found']:
            installed = False
            if shutil.which('winget'):
                with DEPENDENCY_LOCK:
                    DEPENDENCY_STATE['step'] = 'מתקין FFmpeg (WinGet)...'
                    DEPENDENCY_STATE['percent'] = 35
                if try_winget_install('Gyan.FFmpeg'):
                    eng = get_engine_status()
                    if eng['ffmpeg']['found']:
                        installed = True
            if not installed and os.name == 'nt':
                ffmpeg_dest = LOCALAPPDATA_DIR / 'ffmpeg.exe'
                ffprobe_dest = LOCALAPPDATA_DIR / 'ffprobe.exe'
                temp_zip = LOCALAPPDATA_DIR / 'ffmpeg_pack.zip'
                
                ffmpeg_urls = [
                    "https://www.gyan.dev/ffmpeg/builds/ffmpeg-release-essentials.zip",
                    "https://github.com/yt-dlp/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-win64-gpl.zip"
                ]
                
                downloaded_zip = False
                for f_url in ffmpeg_urls:
                    try:
                        with DEPENDENCY_LOCK:
                            DEPENDENCY_STATE['step'] = 'מוריד מנוע FFmpeg...'
                            DEPENDENCY_STATE['percent'] = 35
                        download_file_with_progress(f_url, temp_zip, 35, 85, 'מוריד מנוע FFmpeg...')
                        downloaded_zip = True
                        break
                    except Exception as err:
                        print(f"Failed to download from {f_url}: {err}")
                        continue
                        
                if not downloaded_zip:
                    raise RuntimeError("נכשלה הורדת FFmpeg מכל המקורות הזמינים.")
                    
                with DEPENDENCY_LOCK:
                    DEPENDENCY_STATE['step'] = 'מחלץ רכיבי FFmpeg...'
                    DEPENDENCY_STATE['percent'] = 90
                    
                with zipfile.ZipFile(temp_zip, 'r') as z:
                    for name in z.namelist():
                        basename = os.path.basename(name).lower()
                        if basename == 'ffmpeg.exe':
                            with z.open(name) as src, open(ffmpeg_dest, 'wb') as dst:
                                shutil.copyfileobj(src, dst)
                        elif basename == 'ffprobe.exe':
                            with z.open(name) as src, open(ffprobe_dest, 'wb') as dst:
                                shutil.copyfileobj(src, dst)
                                
                try:
                    temp_zip.unlink()
                except Exception:
                    pass
            elif not installed:
                raise RuntimeError('FFmpeg חסר. התקינו אותו עם הפקודה: sudo apt install ffmpeg')

        with DEPENDENCY_LOCK:
            DEPENDENCY_STATE['percent'] = 100
            DEPENDENCY_STATE['step'] = 'ההתקנה הושלמה בהצלחה!'
            DEPENDENCY_STATE['is_downloading'] = False

    except Exception as e:
        with DEPENDENCY_LOCK:
            DEPENDENCY_STATE['error'] = str(e)
            DEPENDENCY_STATE['is_downloading'] = False
            DEPENDENCY_STATE['step'] = f'שגיאה: {e}'
        print(f"Error installing dependencies: {e}")


if getattr(sys, 'frozen', False):
    template_folder = os.path.join(sys._MEIPASS, 'templates')
    static_folder = os.path.join(sys._MEIPASS, 'static')
    app = Flask(__name__, template_folder=template_folder, static_folder=static_folder)
else:
    app = Flask(__name__)

# In-memory job tracker
JOBS = {}
JOBS_LOCK = threading.Lock()

LOCAL_HOSTNAMES = ('127.0.0.1', 'localhost')

@app.before_request
def block_foreign_requests():
    """The server is for this app only: refuse requests that other websites send to it."""
    if request.host.rsplit(':', 1)[0] not in LOCAL_HOSTNAMES:
        abort(403)
    origin = request.headers.get('Origin')
    if origin and urlsplit(origin).netloc != request.host:
        abort(403)
    if request.path.startswith('/api/') and request.headers.get('Sec-Fetch-Site') == 'cross-site':
        abort(403)

def normalize_url(raw_url):
    """Returns a safe http(s) URL, or None. Anything else could reach yt-dlp as an option."""
    url = str(raw_url or '').strip()
    if not url or any(c.isspace() for c in url):
        return None
    if '://' not in url and re.match(r'^[^\W_][\w-]*(\.[\w-]+)+(:\d+)?([/?#]|$)', url):
        url = 'https://' + url
    try:
        parts = urlsplit(url)
    except ValueError:
        return None
    if parts.scheme.lower() not in ('http', 'https') or not parts.netloc:
        return None
    return url

INVALID_URL_MSG = 'כתובת הקישור אינה תקינה. יש להזין כתובת שמתחילה ב-http או https.'

def parse_version(text):
    return tuple(int(n) for n in re.findall(r'\d+', str(text)))

def kill_process_tree(proc):
    if not proc or proc.poll() is not None:
        return
    try:
        if os.name == 'nt':
            subprocess.run(['taskkill', '/F', '/T', '/PID', str(proc.pid)],
                           capture_output=True, creationflags=NO_WINDOW_FLAG)
        else:
            proc.kill()
    except Exception:
        try:
            proc.kill()
        except Exception:
            pass

PARTIAL_SUFFIXES = ('.part', '.ytdl', '.tmp')

def find_output_file(folder, stem=None, since=0.0, suffixes=None):
    """Newest finished file in folder, filtered by exact name (without extension) or by age."""
    matches = []
    for p in folder.iterdir():
        if not p.is_file() or p.suffix.lower() in PARTIAL_SUFFIXES:
            continue
        if suffixes and p.suffix.lower() not in suffixes:
            continue
        if stem is not None and p.stem != stem:
            continue
        if stem is None and p.stat().st_mtime < since:
            continue
        matches.append(p)
    return max(matches, key=lambda f: f.stat().st_mtime).name if matches else ''

def parse_time_to_seconds(time_str):
    if not time_str or not str(time_str).strip():
        return None
    clean_str = str(time_str).strip()
    try:
        return max(0.0, float(clean_str))
    except ValueError:
        pass
    parts = clean_str.replace('.', ':').split(':')
    parts = [p.strip() for p in parts if p.strip() != '']
    if len(parts) == 4:
        h = int(parts[0])
        m = int(parts[1])
        s = int(parts[2])
        ms_str = parts[3]
        ms = float(ms_str) / (1000.0 if len(ms_str) >= 3 else 100.0)
        return max(0.0, h * 3600 + m * 60 + s + ms)
    elif len(parts) == 3:
        p0, p1, p2 = parts
        if len(p2) in (2, 3) and int(p0) < 60:
            m = int(p0)
            s = int(p1)
            ms = float(p2) / (1000.0 if len(p2) >= 3 else 100.0)
            return max(0.0, m * 60 + s + ms)
        else:
            h = int(p0)
            m = int(p1)
            s = float(p2)
            return max(0.0, h * 3600 + m * 60 + s)
    elif len(parts) == 2:
        p0, p1 = parts
        if len(p1) in (2, 3):
            s = int(p0)
            ms = float(p1) / (1000.0 if len(p1) >= 3 else 100.0)
            return max(0.0, s + ms)
        else:
            return max(0.0, int(p0) * 60 + float(p1))
    elif len(parts) == 1:
        return max(0.0, float(parts[0]))
    return None

def format_seconds_to_hhmmssms(total_seconds):
    if total_seconds is None or total_seconds < 0:
        total_seconds = 0.0
    total_hundredths = int(round(total_seconds * 100))
    hundredths = total_hundredths % 100
    total_secs = total_hundredths // 100
    seconds = total_secs % 60
    minutes = (total_secs // 60) % 60
    hours = total_secs // 3600
    return f"{hours:02d}:{minutes:02d}:{seconds:02d}:{hundredths:02d}"

def is_direct_image_url(url):
    clean_url = url.split('?')[0].lower()
    return clean_url.endswith(('.jpg', '.jpeg', '.png', '.webp', '.gif', '.bmp', '.svg', '.tiff', '.avif'))

@app.route('/')
def index():
    cfg = load_config()
    current_lang = cfg.get("language", "he")
    current_dir = "rtl" if current_lang == "he" else "ltr"
    return render_template(
        'index.html',
        app_name=APP_NAME,
        app_version=APP_VERSION,
        download_dir=cfg.get("default_download_dir"),
        current_lang=current_lang,
        current_dir=current_dir
    )

@app.route('/app_icon.ico')
def app_icon():
    base_dir = sys._MEIPASS if getattr(sys, 'frozen', False) else os.path.dirname(os.path.abspath(__file__))
    return send_from_directory(base_dir, 'app_icon.ico')

@app.route('/api/config', methods=['GET', 'POST'])
def handle_config():
    global CURRENT_CONFIG
    if request.method == 'POST':
        data = request.get_json(silent=True) or {}
        new_dir = data.get('default_download_dir', '').strip()
        if new_dir:
            norm_dir = os.path.normpath(new_dir)
            try:
                Path(norm_dir).mkdir(parents=True, exist_ok=True)
            except OSError as e:
                return jsonify({'success': False, 'error': f'לא ניתן ליצור את התיקייה: {e}'}), 400
            ensure_default_subfolders(norm_dir, CURRENT_CONFIG.get("language", "he"))
            CURRENT_CONFIG['default_download_dir'] = norm_dir
        if 'language' in data:
            lang_val = str(data['language']).strip().lower()
            if lang_val in ('he', 'en', 'ru'):
                CURRENT_CONFIG['language'] = lang_val
                ensure_default_subfolders(CURRENT_CONFIG.get("default_download_dir"), lang_val)
        if 'hotkey_enabled' in data:
            CURRENT_CONFIG['hotkey_enabled'] = bool(data['hotkey_enabled'])
        if 'hotkey' in data:
            CURRENT_CONFIG['hotkey'] = str(data['hotkey']).strip()
        if 'autostart_enabled' in data:
            CURRENT_CONFIG['autostart_enabled'] = bool(data['autostart_enabled'])
            
        save_config(CURRENT_CONFIG)
        
        # Sync Windows Autostart Registry entry
        autostart_active = CURRENT_CONFIG.get('autostart_enabled', True) and CURRENT_CONFIG.get('hotkey_enabled', True)
        set_windows_autostart(autostart_active)
        
        try:
            from hotkey import hotkey_manager
            hotkey_manager.update(CURRENT_CONFIG.get('hotkey_enabled', True), CURRENT_CONFIG.get('hotkey', 'Ctrl+Alt+R'))
        except Exception as e:
            print(f"Error updating hotkey: {e}")
            
        return jsonify({'success': True, 'config': CURRENT_CONFIG})
    else:
        CURRENT_CONFIG = load_config()
        engines = get_engine_status()
        return jsonify({
            'success': True,
            'config': CURRENT_CONFIG,
            'engines': engines
        })

@app.route('/api/show-window', methods=['POST'])
def show_window_endpoint():
    try:
        from hotkey import bring_window_to_front
        bring_window_to_front()
        return jsonify({'success': True})
    except Exception as e:
        return jsonify({'success': False, 'error': str(e)}), 500

@app.route('/api/exit-app', methods=['POST'])
def exit_app_endpoint():
    def do_exit():
        time.sleep(0.2)
        quit_app()
    threading.Thread(target=do_exit, daemon=True).start()
    return jsonify({'success': True})

@app.route('/api/select-folder', methods=['POST'])
def select_folder():
    """Opens native Windows folder selection dialog."""
    try:
        import tkinter as tk
        from tkinter import filedialog
        
        root = tk.Tk()
        root.withdraw()
        root.attributes('-topmost', True)
        
        initial = CURRENT_CONFIG.get("default_download_dir", "")
        chosen = filedialog.askdirectory(
            initialdir=initial,
            title="בחר תיקיית הורדות עבור RubyDown"
        )
        root.destroy()
        
        if chosen:
            clean_chosen = os.path.normpath(chosen)
            return jsonify({'success': True, 'selected_folder': clean_chosen})
        return jsonify({'success': False, 'cancelled': True})
    except Exception as e:
        return jsonify({'success': False, 'error': str(e)}), 500

UPDATE_API_URL = f"https://api.github.com/repos/{GITHUB_REPO}/releases/latest"
UPDATE_DOWNLOAD_PREFIX = f"https://github.com/{GITHUB_REPO}/releases/download/"
INSTALLER_NAME = "RubyDown-Setup.exe"
LINUX_PACKAGE_NAME = "RubyDown-linux.zip"
INSTALLER_ARGS = ['/SILENT', '/SUPPRESSMSGBOXES', '/NORESTART', '/RELAUNCH=1']

UPDATE_STATE = {'status': 'idle', 'percent': 0, 'error': None}
UPDATE_LOCK = threading.Lock()

def fetch_latest_release():
    r = requests.get(UPDATE_API_URL, timeout=10, headers={'User-Agent': f'{APP_NAME}/{APP_VERSION}'})
    r.raise_for_status()
    return r.json()

def release_version(release):
    return str(release.get('tag_name', '')).lstrip('vV').strip('.')

# GitHub allows few anonymous requests per hour, so the answer is kept for a while
UPDATE_CHECK_MAX_AGE = 15 * 60
UPDATE_CHECK = {'time': 0.0, 'release': None}
UPDATE_CHECK_LOCK = threading.Lock()
UPDATE_LISTENERS = []  # called with the new version, or None (the tray icon uses this)

def check_for_update(max_age=UPDATE_CHECK_MAX_AGE):
    """The newer release if there is one, else None. Offline keeps the last answer."""
    with UPDATE_CHECK_LOCK:
        if not UPDATE_CHECK['time'] or time.time() - UPDATE_CHECK['time'] >= max_age:
            try:
                release = fetch_latest_release()
                newer = parse_version(release_version(release)) > parse_version(APP_VERSION)
                UPDATE_CHECK.update(time=time.time(), release=release if newer else None)
            except Exception as e:
                print(f"Update check failed: {ascii(e)}")
        release = UPDATE_CHECK['release']
    for listener in UPDATE_LISTENERS:
        try:
            listener(release_version(release) if release else None)
        except Exception as e:
            print(f"Update listener failed: {ascii(e)}")
    return release

def watch_for_updates(interval=6 * 60 * 60):
    """Keeps checking while RubyDown runs in the background."""
    def loop():
        while True:
            check_for_update(max_age=0)
            time.sleep(interval)
    threading.Thread(target=loop, daemon=True).start()

def linux_app_dir():
    """The folder linux/install.sh installed into, or None when not running from there."""
    if os.name == 'nt':
        return None
    folder = Path(__file__).resolve().parent
    return folder if folder.name == 'app' and (folder.parent / 'venv').is_dir() else None

def can_self_update():
    """Only an installed copy updates itself, never a source checkout."""
    if os.name == 'nt':
        return bool(getattr(sys, 'frozen', False))
    return linux_app_dir() is not None

def package_name():
    return INSTALLER_NAME if os.name == 'nt' else LINUX_PACKAGE_NAME

def can_auto_install(release):
    return bool(can_self_update() and find_installer_asset(release, package_name()))

@app.route('/api/update/check', methods=['GET'])
def update_check():
    release = check_for_update()
    if not release:
        return jsonify({'has_update': False})
    return jsonify({
        'has_update': True,
        'latest': release_version(release),
        'url': f'https://github.com/{GITHUB_REPO}/releases/latest',
        'can_auto_install': can_auto_install(release),
    })

def find_installer_asset(release, name=INSTALLER_NAME):
    """The installer of a release, only if it comes from our repository and has a checksum."""
    for asset in release.get('assets', []):
        if (asset.get('name') == name
                and str(asset.get('browser_download_url', '')).startswith(UPDATE_DOWNLOAD_PREFIX)
                and str(asset.get('digest', '')).startswith('sha256:')):
            return asset
    return None

def launch_installer(path):
    # The installer starts RubyDown again, which must not inherit this process's PyInstaller state
    env = dict(os.environ, PYINSTALLER_RESET_ENVIRONMENT='1')
    subprocess.Popen([str(path), *INSTALLER_ARGS], env=env, close_fds=True)

def apply_linux_update(package, app_dir):
    """Replaces the installed files with the ones in the downloaded zip.
    System packages stay as linux/install.sh left them, so no password is needed."""
    unpacked = package.parent / 'unpacked'
    with zipfile.ZipFile(package) as z:
        z.extractall(unpacked)
    root = unpacked / 'RubyDown'
    if not (root / 'src' / 'main.py').is_file():
        raise RuntimeError('קובץ העדכון אינו תקין')
    subprocess.run([sys.executable, '-m', 'pip', 'install', '-r', str(root / 'requirements.txt')],
                   check=True, capture_output=True, timeout=600)

    new_dir = app_dir.with_name('app.new')
    old_dir = app_dir.with_name('app.old')
    shutil.rmtree(new_dir, ignore_errors=True)
    shutil.rmtree(old_dir, ignore_errors=True)
    shutil.copytree(root / 'src', new_dir)
    for name in ('LICENSE', 'requirements.txt'):
        shutil.copy(root / name, new_dir / name)
    app_dir.rename(old_dir)
    try:
        new_dir.rename(app_dir)
    except OSError:
        old_dir.rename(app_dir)
        raise
    shutil.rmtree(old_dir, ignore_errors=True)

def restart_linux(app_dir):
    # Waits until this process has quit, otherwise the new one only wakes the old window
    subprocess.Popen(['/bin/sh', '-c', 'sleep 3; exec "$0" "$1"', sys.executable, str(app_dir / 'main.py')],
                     cwd=str(app_dir.parent), start_new_session=True, close_fds=True)

def quit_app():
    try:
        from tray import tray_manager
        tray_manager.stop()
    except Exception:
        pass
    try:
        from hotkey import hotkey_manager
        hotkey_manager.stop()
    except Exception:
        pass
    os._exit(0)

def install_update():
    """Downloads the newest installer, verifies it, runs it and closes the app."""
    folder = None
    try:
        release = fetch_latest_release()
        name = package_name()
        asset = find_installer_asset(release, name)
        if parse_version(release_version(release)) <= parse_version(APP_VERSION) or not asset:
            raise RuntimeError('לא נמצא קובץ התקנה לגרסה חדשה')

        folder = Path(tempfile.mkdtemp(prefix='RubyDown-update-'))
        installer = folder / name
        checksum = hashlib.sha256()
        with requests.get(asset['browser_download_url'], stream=True, timeout=(15, 60)) as r:
            r.raise_for_status()
            total = int(asset.get('size') or r.headers.get('content-length') or 0)
            done = 0
            with open(installer, 'wb') as f:
                for chunk in r.iter_content(chunk_size=131072):
                    f.write(chunk)
                    checksum.update(chunk)
                    done += len(chunk)
                    if total:
                        with UPDATE_LOCK:
                            UPDATE_STATE['percent'] = min(99, done * 100 // total)

        if checksum.hexdigest() != asset['digest'].split(':', 1)[1].lower():
            raise RuntimeError('הקובץ שהורד פגום ולא יותקן')

        with UPDATE_LOCK:
            UPDATE_STATE.update(status='installing', percent=100)
        if name == LINUX_PACKAGE_NAME:
            app_dir = linux_app_dir()
            apply_linux_update(installer, app_dir)
            shutil.rmtree(folder, ignore_errors=True)
            restart_linux(app_dir)
        else:
            launch_installer(installer)
        time.sleep(1.5)  # let the screen show the "installing" message
        quit_app()
    except Exception as e:
        print(f"Update failed: {e}")
        if folder:
            shutil.rmtree(folder, ignore_errors=True)
        with UPDATE_LOCK:
            UPDATE_STATE.update(status='error', error=str(e))

@app.route('/api/update/install', methods=['POST'])
def start_update():
    if not can_self_update():
        return jsonify({'success': False, 'error': 'עדכון אוטומטי זמין רק בגרסה המותקנת'}), 400
    with JOBS_LOCK:
        busy = any(j['status'] in ('starting', 'downloading', 'processing') for j in JOBS.values())
    if busy:
        return jsonify({'success': False, 'error': 'יש הורדה פעילה. אפשר לעדכן כשהיא תסתיים.'}), 409
    with UPDATE_LOCK:
        if UPDATE_STATE['status'] in ('downloading', 'installing'):
            return jsonify({'success': True})
        UPDATE_STATE.update(status='downloading', percent=0, error=None)
    threading.Thread(target=install_update, daemon=True).start()
    return jsonify({'success': True})

@app.route('/api/update/status', methods=['GET'])
def update_status():
    with UPDATE_LOCK:
        return jsonify(dict(UPDATE_STATE))

@app.route('/api/update-all', methods=['POST'])
def update_all():
    """Unified update: checks and updates yt-dlp and checks GitHub repo for RubyDown releases."""
    results = {
        'yt_dlp_status': 'up_to_date',
        'yt_dlp_msg': 'מעודכן לגרסה האחרונה',
        'rubydown_status': 'up_to_date',
        'rubydown_version': APP_VERSION,
        'rubydown_latest': APP_VERSION,
        'rubydown_url': '',
        'ffmpeg_status': 'ok',
        'all_up_to_date': True
    }
    
    # 1. Update yt-dlp
    yt_tool = get_tool_path('yt-dlp')
    try:
        cmd = [yt_tool, '-U']
        res = subprocess.run(cmd, capture_output=True, text=True, errors='replace', creationflags=NO_WINDOW_FLAG, timeout=25)
        raw_out = (res.stdout.strip() + " " + res.stderr.strip()).strip()
        if 'is up to date' in raw_out:
            results['yt_dlp_status'] = 'up_to_date'
            results['yt_dlp_msg'] = 'מנוע ההורדות מעודכן'
        elif 'Updated' in raw_out:
            results['yt_dlp_status'] = 'updated'
            results['yt_dlp_msg'] = 'מנוע ההורדות עודכן בהצלחה!'
        elif res.returncode == 0:
            results['yt_dlp_status'] = 'up_to_date'
            results['yt_dlp_msg'] = 'מנוע ההורדות מעודכן'
        else:
            results['yt_dlp_status'] = 'error'
            results['yt_dlp_msg'] = 'שגיאה בבדיקת עדכון yt-dlp'
            results['all_up_to_date'] = False
    except Exception as e:
        results['yt_dlp_status'] = 'error'
        results['yt_dlp_msg'] = f"שגיאה בעדכון yt-dlp: {str(e)}"
        results['all_up_to_date'] = False

    # 2. Check GitHub Release for RubyDown
    try:
        release = fetch_latest_release()
        tag = release_version(release)
        if parse_version(tag) > parse_version(APP_VERSION):
            results['rubydown_status'] = 'has_update'
            results['rubydown_latest'] = tag
            results['rubydown_url'] = release.get('html_url', f'https://github.com/{GITHUB_REPO}/releases')
            results['can_auto_install'] = can_auto_install(release)
            results['all_up_to_date'] = False
    except Exception:
        pass  # offline: keep "up_to_date"

    # 3. Check FFmpeg status
    eng = get_engine_status()
    if not eng['ffmpeg']['found']:
        results['ffmpeg_status'] = 'missing'
        results['all_up_to_date'] = False
    else:
        results['ffmpeg_status'] = 'ok'
        
    return jsonify({'success': True, 'results': results})


@app.route('/api/dependencies/status', methods=['GET'])
def get_dependency_status():
    eng = get_engine_status()
    with DEPENDENCY_LOCK:
        state = dict(DEPENDENCY_STATE)
    state['engines'] = eng
    return jsonify(state)

@app.route('/api/dependencies/install', methods=['POST'])
def trigger_dependency_install():
    threading.Thread(target=auto_install_missing_dependencies, daemon=True).start()
    return jsonify({'success': True, 'message': 'התקנת רכיבים החלה ברקע'})


# YouTube asks for a sign-in when it got too many requests from this connection.
# These other players usually still answer, but only with a low quality.
FALLBACK_PLAYER_ARGS = ['--extractor-args', 'youtube:player_client=tv,mweb,web']

def is_bot_check(text):
    return any(k in str(text).lower() for k in ('not a bot', 'confirm you', 'sign in'))

def youtube_video_id(url):
    """The video id of a YouTube address, or None."""
    parts = urlsplit(url)
    host = (parts.hostname or '').lower()
    found = ''
    if host == 'youtu.be':
        found = parts.path[1:].split('/')[0]
    elif host == 'youtube.com' or host.endswith('.youtube.com'):
        match = re.match(r'/(?:shorts|live|embed)/([^/]+)', parts.path)
        found = match.group(1) if match else parse_qs(parts.query).get('v', [''])[0]
    return found if re.fullmatch(r'[A-Za-z0-9_-]{11}', found) else None

def save_youtube_thumbnail(video_id, dest_folder, name):
    """Takes the picture straight from YouTube's image server, which works even when
    yt-dlp is refused. Returns the file name, or None."""
    for size in ('maxresdefault', 'hqdefault'):  # not every video has the large one
        r = requests.get(f'https://i.ytimg.com/vi/{video_id}/{size}.jpg', timeout=15, allow_redirects=False)
        if r.status_code == 200:
            filename = f"{get_unique_base_name(dest_folder, name)}.jpg"
            (dest_folder / filename).write_bytes(r.content)
            return filename
    return None

def format_friendly_error(raw_error, lang='he'):
    if not raw_error:
        return 'שגיאה בעיבוד הקישור. אנא נסה שוב.' if lang == 'he' else 'Error processing link. Please try again.'
        
    err = str(raw_error).strip()
    
    # 1. Bot detection / Sign in
    if any(k in err.lower() for k in ('not a bot', 'confirm you', 'sign in', 'captcha')):
        if lang == 'he':
            return 'יוטיוב חוסם זמנית את החיבור הזה בגלל יותר מדי בקשות. בדרך כלל זה עובר תוך כמה שעות.'
        elif lang == 'ru':
            return 'YouTube временно ограничил это подключение из-за большого числа запросов. Обычно это проходит за несколько часов.'
        else:
            return 'YouTube is temporarily blocking this connection after too many requests. It usually passes within a few hours.'

    # 2. Timeout
    if any(k in err.lower() for k in ('timed out', 'timeout')):
        if lang == 'he':
            return 'החיבור לשרת ארך זמן רב מדי (פסק זמן). אנא בדוק את החיבור לרשת ונסה שוב.'
        elif lang == 'ru':
            return 'Превышено время ожидания ответа сервера. Проверьте подключение к сети.'
        else:
            return 'Connection timed out. Please check your network and try again.'

    # 3. Video unavailable / deleted / private
    if 'private video' in err.lower():
        if lang == 'he':
            return 'סרטון זה מוגדר כפרטי ואינו פתוח להורדה.'
        elif lang == 'ru':
            return 'Это приватное видео, доступ к нему ограничен.'
        else:
            return 'This video is private and cannot be downloaded.'

    if any(k in err.lower() for k in ('unavailable', 'not available', 'removed')):
        if lang == 'he':
            return 'הסרטון אינו זמין (ייתכן שנמחק, הוגדר כפרטי, או חסום באזורך).'
        elif lang == 'ru':
            return 'Видео недоступно (удалено, скрыто или заблокировано в вашем регионе).'
        else:
            return 'This video is unavailable (deleted, private, or region-blocked).'

    # 4. Rate limit / 429
    if any(k in err.lower() for k in ('429', 'too many requests')):
        if lang == 'he':
            return 'נשלחו יותר מדי בקשות בזמן קצר. אנא המתן כדקה ונסה שוב.'
        elif lang == 'ru':
            return 'Слишком много запросов. Пожалуйста, подождите минуту и повторите попытку.'
        else:
            return 'Too many requests. Please wait a minute and try again.'

    # 5. Members only
    if 'members-only' in err.lower():
        if lang == 'he':
            return 'סרטון זה מיועד לחברי מועדון הערוץ בלבד.'
        elif lang == 'ru':
            return 'Это видео доступно только для спонсоров канала.'
        else:
            return 'This video is available to channel members only.'

    # 6. Invalid URL / format
    if any(k in err.lower() for k in ('is not a valid url', 'incomplete')):
        if lang == 'he':
            return 'כתובת הקישור שהוזנה אינה תקינה.'
        elif lang == 'ru':
            return 'Некорректная ссылка на медиа.'
        else:
            return 'The provided link is invalid.'

    # Clean generic error: remove URLs, flags, and [youtube] tags
    clean = re.sub(r'https?://\S+', '', err)
    clean = re.sub(r'ERROR:\s*\[[^\]]+\]\s*', '', clean)
    clean = re.sub(r'Use --\S+', '', clean)
    clean = re.sub(r'\s+', ' ', clean).strip(' :.-')
    
    if len(clean) > 120:
        clean = clean[:120] + '...'
        
    return clean or ('שגיאה בשליפת פרטי הקישור' if lang == 'he' else 'Error retrieving media details')

@app.route('/api/inspect', methods=['POST'])
def inspect_url():
    data = request.get_json(silent=True) or {}
    url = data.get('url', '').strip()
    
    if not url:
        return jsonify({'success': False, 'error': 'אנא הזן כתובת URL תקינה'}), 400
    url = normalize_url(url)
    if not url:
        return jsonify({'success': False, 'error': INVALID_URL_MSG}), 400

    # Guard: check if yt-dlp is available
    eng = get_engine_status()
    if not eng['yt_dlp']['found']:
        with DEPENDENCY_LOCK:
            is_dl = DEPENDENCY_STATE['is_downloading']
            pct = DEPENDENCY_STATE['percent']
        if is_dl:
            return jsonify({'success': False, 'error': f'מנועי ההורדה מותקנים ברקע כעת ({pct}%). אנא המתן מספר שניות ונסה שוב.'}), 503
        else:
            threading.Thread(target=auto_install_missing_dependencies, daemon=True).start()
            return jsonify({'success': False, 'error': 'מנוע yt-dlp חסר במערכת. החלה הורדה מבודדת אוטומטית, נסה שוב בעוד רגע.'}), 503

    # Direct image check
    if is_direct_image_url(url):
        filename = url.split('/')[-1].split('?')[0]
        return jsonify({
            'success': True,
            'is_direct_image': True,
            'is_image': True,
            'title': filename or 'תמונה מהרשת',
            'thumbnail': url,
            'is_youtube': False,
            'duration': 0,
            'duration_formatted': '00:00:00:00',
            'video_resolutions': [],
            'audio_formats': [],
            'extractor': 'Direct Image'
        })
        
    try:
        head = requests.head(url, timeout=3, allow_redirects=True, headers={'User-Agent': 'Mozilla/5.0'})
        ct = head.headers.get('Content-Type', '').lower()
        if ct.startswith('image/'):
            filename = url.split('/')[-1].split('?')[0]
            if not filename or '.' not in filename:
                ext = ct.split('/')[-1].split(';')[0]
                filename = f"image_{int(time.time())}.{ext}"
            return jsonify({
                'success': True,
                'is_direct_image': True,
                'is_image': True,
                'title': filename,
                'thumbnail': url,
                'is_youtube': False,
                'duration': 0,
                'duration_formatted': '00:00:00:00',
                'video_resolutions': [],
                'audio_formats': [],
                'extractor': 'Direct Image'
            })
    except Exception:
        pass

    # yt-dlp check
    user_lang = CURRENT_CONFIG.get('language', 'he')
    try:
        yt_tool = get_tool_path('yt-dlp')
        cmd = [
            yt_tool,
            '--dump-single-json',
            '--no-warnings',
            '--no-playlist',
            '--', url
        ]

        try:
            proc = subprocess.run(
                cmd,
                capture_output=True,
                text=True,
                encoding='utf-8',
                errors='replace',
                timeout=45,
                creationflags=NO_WINDOW_FLAG
            )
        except subprocess.TimeoutExpired:
            return jsonify({'success': False, 'error': format_friendly_error('timeout', user_lang)}), 408
        
        # If bot check detected, attempt automatic fallback with mweb client
        if proc.returncode != 0:
            err_raw = proc.stderr.strip()
            if any(k in err_raw.lower() for k in ('not a bot', 'confirm you', 'sign in')):
                fallback_cmd = [
                    yt_tool,
                    '--dump-single-json',
                    '--no-warnings',
                    '--no-playlist',
                    '--extractor-args', 'youtube:player_client=tv,mweb,web',
                    '--', url
                ]
                try:
                    proc = subprocess.run(
                        fallback_cmd,
                        capture_output=True,
                        text=True,
                        encoding='utf-8',
                        errors='replace',
                        timeout=45,
                        creationflags=NO_WINDOW_FLAG
                    )
                except subprocess.TimeoutExpired:
                    return jsonify({'success': False, 'error': format_friendly_error('timeout', user_lang)}), 408
        
        if proc.returncode != 0:
            err_msg = format_friendly_error(proc.stderr, user_lang)
            return jsonify({'success': False, 'error': err_msg}), 400
        
        info = json.loads(proc.stdout)
        
        title = info.get('title', 'Unknown Title')
        duration = info.get('duration', 0) or 0
        video_id = info.get('id', '')
        extractor = info.get('extractor', '').lower()
        
        is_youtube = 'youtube' in extractor or 'youtu.be' in url or 'youtube.com' in url
        
        thumbnail = info.get('thumbnail')
        thumbnails = info.get('thumbnails', [])
        if thumbnails:
            best_thumb = max(thumbnails, key=lambda t: (t.get('width') or 0, t.get('height') or 0))
            if best_thumb.get('url'):
                thumbnail = best_thumb.get('url')
        
        if is_youtube and video_id and (not thumbnail or 'hqdefault' in thumbnail):
            thumbnail = f"https://i.ytimg.com/vi/{video_id}/maxresdefault.jpg"
            
        sorted_heights, has_video_stream = video_heights(info)
        video_resolutions = []
        for h in sorted_heights:
            if h >= 2160:
                label = f"4K ({h}p)"
            elif h >= 1440:
                label = f"2K ({h}p)"
            elif h >= 1080:
                label = f"1080p Full HD"
            elif h >= 720:
                label = f"720p HD"
            else:
                label = f"{h}p"
            video_resolutions.append({'height': h, 'label': label})
            
        audio_formats = [
            {'id': 'mp3_320', 'label': 'MP3 - 320 kbps (איכות מקסימלית)', 'ext': 'mp3'},
            {'id': 'mp3_256', 'label': 'MP3 - 256 kbps', 'ext': 'mp3'},
            {'id': 'mp3_192', 'label': 'MP3 - 192 kbps', 'ext': 'mp3'},
            {'id': 'mp3_128', 'label': 'MP3 - 128 kbps', 'ext': 'mp3'},
            {'id': 'wav', 'label': 'WAV (Lossless ללא דחיסה)', 'ext': 'wav'},
            {'id': 'flac', 'label': 'FLAC (Lossless Studio Quality)', 'ext': 'flac'},
            {'id': 'm4a', 'label': 'M4A (AAC מקורי)', 'ext': 'm4a'}
        ]
        
        is_image_only = bool((not has_video_stream and not video_resolutions and thumbnail) or ('photo' in extractor) or (info.get('_type') == 'image'))
        
        return jsonify({
            'success': True,
            'title': title,
            'duration': duration,
            'duration_formatted': format_seconds_to_hhmmssms(duration),
            'thumbnail': thumbnail,
            'video_id': video_id,
            'is_youtube': is_youtube,
            'is_direct_image': is_image_only,
            'is_image': is_image_only,
            'video_resolutions': video_resolutions,
            'audio_formats': audio_formats,
            'extractor': extractor.capitalize() if extractor else 'Web'
        })
        
    except subprocess.TimeoutExpired:
        return jsonify({'success': False, 'error': 'הבקשה חרגה ממגבלת הזמן (Timeout)'}), 504
    except Exception as e:
        return jsonify({'success': False, 'error': f'שגיאה לא צפויה: {str(e)}'}), 500

def video_heights(info):
    """(available qualities from best to worst, whether there is any video at all)."""
    heights = set()
    has_video_stream = False
    for f in info.get('formats') or []:
        h = f.get('height')
        w = f.get('width')
        if f.get('vcodec', 'none') != 'none':
            has_video_stream = True
        eff = None
        if h and isinstance(h, int) and h >= 144:
            eff = h
        # a vertical video is named by its width: 1080x1920 is "1080p"
        if w and isinstance(w, int) and w >= 144:
            if h and h > w:
                eff = w
        if eff:
            heights.add(eff)
    return sorted(heights, reverse=True), has_video_stream

# Typical bitrates (kbps) of the MP3 qualities the phone offers (VBR 0 and 2)
PHONE_MP3_KBPS = {'mp3_320': 245, 'mp3_192': 190}

def estimate_phone_sizes(info, heights):
    """Estimated bytes for each quality the phone offers, keyed like its quality list.

    Follows the choice yt-dlp makes with PHONE_YTDLP_ARGS. A quality whose size
    the site does not tell is left out.
    """
    duration = info.get('duration') or 0
    formats = info.get('formats') or []

    def has(f, kind):
        return f.get(kind) != 'none'

    def size(f):
        known = f.get('filesize') or f.get('filesize_approx')
        return known or (f.get('tbr') or 0) * 125 * duration

    def resolution(f):
        return min(f.get('width') or f.get('height') or 0, f.get('height') or f.get('width') or 0)

    video = [f for f in formats if has(f, 'vcodec') and resolution(f)]
    video_only = [f for f in video if not has(f, 'acodec')]
    audio_only = [f for f in formats if has(f, 'acodec') and not has(f, 'vcodec')]
    audio = max(audio_only, default=None, key=lambda f: (
        str(f.get('acodec')).startswith(('mp4a', 'aac')), f.get('abr') or f.get('tbr') or 0))

    def best_video(candidates, limit):
        # The order of -S res:<limit>: the largest up to the limit, else the smallest above it
        def rank(f):
            fits = limit is None or resolution(f) <= limit
            # A streaming (m3u8) copy states its peak bitrate, and yt-dlp prefers the plain file
            return (fits, resolution(f) if fits else -resolution(f),
                    str(f.get('vcodec')).startswith(('avc', 'h264')),
                    'm3u8' not in str(f.get('protocol')), f.get('tbr') or 0)
        return max(candidates, default=None, key=rank)

    sizes = {}
    for quality in [str(h) for h in heights] or ['best']:
        limit = int(quality) if quality.isdigit() else None
        picture = best_video(video_only, limit) if audio else None
        if picture:
            parts = [size(picture), size(audio)]
        else:
            whole = best_video(video, limit)
            parts = [size(whole)] if whole else []
        if parts and all(parts):
            sizes[quality] = int(sum(parts))

    for quality, kbps in PHONE_MP3_KBPS.items():
        if duration:
            sizes[quality] = int(kbps * 125 * duration)
    if audio and size(audio):
        sizes['m4a'] = int(size(audio))
    return sizes

# How "image" is downloaded: the video's cover picture, saved as PNG
THUMBNAIL_ARGS = ['--write-thumbnail', '--skip-download', '--convert-thumbnails', 'png']

def phone_image_size(info):
    """Bytes of the picture the phone would get, or None.

    No site tells the size of the PNG, so it is made once, from the details already fetched,
    and measured.
    """
    if not info.get('thumbnail'):
        return None
    ffmpeg_tool = get_tool_path('ffmpeg')
    try:
        with tempfile.TemporaryDirectory() as folder:
            details = Path(folder) / 'details.json'
            details.write_text(json.dumps(info), encoding='utf-8')
            cmd = [get_tool_path('yt-dlp'), '--load-info-json', str(details), *THUMBNAIL_ARGS,
                   *PHONE_SITE_ARGS, '-o', str(Path(folder) / 'image').replace('%', '%%') + '.%(ext)s']
            if os.path.isabs(ffmpeg_tool):
                cmd.extend(['--ffmpeg-location', os.path.dirname(ffmpeg_tool)])
            subprocess.run(cmd, capture_output=True, timeout=20, creationflags=NO_WINDOW_FLAG)
            picture = Path(folder) / 'image.png'
            return picture.stat().st_size if picture.is_file() else None
    except (OSError, subprocess.SubprocessError):
        return None

# Details of the last links a phone checked, so measuring the picture needs no second check
PHONE_CHECKED = {}  # url -> details, newest last
PHONE_CHECKED_LOCK = threading.Lock()

def remember_checked_link(url, info):
    with PHONE_CHECKED_LOCK:
        PHONE_CHECKED.pop(url, None)
        PHONE_CHECKED[url] = info
        while len(PHONE_CHECKED) > 5:
            del PHONE_CHECKED[next(iter(PHONE_CHECKED))]

def image_size_for_phone(url):
    """Asked only when "image" is chosen, because measuring takes a few seconds."""
    with PHONE_CHECKED_LOCK:
        info = PHONE_CHECKED.get(url)
    return phone_image_size(info) if info else None

def inspect_for_phone(url):
    """What the phone needs to know about a link. Raises ValueError with a readable message."""
    lang = CURRENT_CONFIG.get('language', 'he')
    base = [get_tool_path('yt-dlp'), '--dump-single-json', '--no-warnings', '--no-playlist', *PHONE_SITE_ARGS]

    def run(extra=()):
        return subprocess.run([*base, *extra, '--', url], capture_output=True, text=True, encoding='utf-8',
                              errors='replace', timeout=45, creationflags=NO_WINDOW_FLAG)
    limited = False
    try:
        proc = run()
        if proc.returncode != 0 and is_bot_check(proc.stderr):
            limited = True
            proc = run(FALLBACK_PLAYER_ARGS)
        if proc.returncode != 0:
            raise ValueError(format_friendly_error(proc.stderr.strip(), lang))
        info = json.loads(proc.stdout)
    except subprocess.TimeoutExpired:
        raise ValueError(format_friendly_error('timeout', lang))
    except OSError:
        raise ValueError(format_friendly_error('', lang))
    if info.get('entries'):
        info = info['entries'][0] or {}

    heights, has_video = video_heights(info)
    is_youtube = 'youtube' in str(info.get('extractor', '')).lower()
    remember_checked_link(url, info)
    return {
        'title': str(info.get('title') or ''),
        'duration': info.get('duration') or 0,
        'thumbnail': normalize_url(info.get('thumbnail')),
        'youtube_id': info.get('id') if is_youtube else None,
        'heights': heights,
        'sizes': estimate_phone_sizes(info, heights),
        'has_video': bool(has_video or info.get('duration')),
        # Only a low quality because YouTube is limiting us: the phone says so
        'limited': limited and max(heights, default=0) <= 480,
    }

def get_unique_base_name(dest_folder: Path, base_name: str) -> str:
    clean_base = re.sub(r'[\\/*?:"<>|]', '', base_name).strip().rstrip('. ')
    if len(clean_base) > 180:
        clean_base = clean_base[:180].rstrip('. ')
    if not clean_base:
        clean_base = 'media'
        
    if not dest_folder.exists():
        return clean_base
        
    existing_stems = set()
    try:
        for p in dest_folder.iterdir():
            if p.is_file() and not p.name.endswith(('.part', '.ytdl', '.tmp')):
                existing_stems.add(p.stem.lower())
    except Exception:
        return clean_base
        
    if clean_base.lower() not in existing_stems:
        return clean_base
        
    counter = 1
    while f"{clean_base} ({counter})".lower() in existing_stems:
        counter += 1
    return f"{clean_base} ({counter})"

# Requests from a phone come from outside, so they are limited:
PHONE_SITE_ARGS = [
    # Known sites only. The generic extractor fetches any address it is redirected to,
    # including pages inside the home network, and would hand them to the phone
    '--use-extractors', 'default,-generic',
    # One video of a playlist
    '--playlist-items', '1',
]
PHONE_YTDLP_ARGS = [
    # The chosen resolution first; at the same resolution H.264 + AAC, which every phone
    # can play and an iPhone can add to its gallery
    '-S', 'res,vcodec:h264,acodec:aac',
    *PHONE_SITE_ARGS,
    # No endless live streams, no huge files
    '--match-filters', '!is_live',
    '--max-filesize', '4G',
]

def run_download_job(job_id, params):
    """Background worker. Any unexpected failure is reported on the job instead of leaving it stuck."""
    try:
        _download_media(job_id, params)
    except Exception as e:
        friendly = format_friendly_error(str(e), CURRENT_CONFIG.get('language', 'he'))
        with JOBS_LOCK:
            JOBS[job_id].update(status='error', error=friendly, message=friendly)

def _download_media(job_id, params):
    """Downloads media via yt-dlp or direct request."""
    url = params.get('url')
    media_type = params.get('media_type', 'video')
    quality = params.get('quality', 'best')
    trim_enabled = params.get('trim_enabled', False)
    start_time_str = params.get('start_time', '')
    end_time_str = params.get('end_time', '')
    custom_dir = params.get('custom_dir', '').strip() or params.get('target_dir', '').strip()
    custom_filename = params.get('custom_filename', '').strip()
    
    # Determine destination folder (custom per-file or default with media subfolder)
    if custom_dir and os.path.isdir(custom_dir):
        dest_folder = Path(custom_dir)
    else:
        base_dir = Path(CURRENT_CONFIG.get("default_download_dir"))
        user_lang = CURRENT_CONFIG.get("language", "he")
        subfolder_name = get_subfolder_name(media_type, user_lang)
        dest_folder = base_dir / subfolder_name
        
    dest_folder.mkdir(parents=True, exist_ok=True)

    # Sanitize custom filename if provided
    safe_custom_filename = ""
    if custom_filename:
        safe_custom_filename = re.sub(r'[\\/*?:"<>|]', "", custom_filename).strip().rstrip('. ')
        for ext in ('.mp4', '.mkv', '.webm', '.avi', '.mp3', '.m4a', '.wav', '.flac', '.jpg', '.jpeg', '.png', '.webp'):
            if safe_custom_filename.lower().endswith(ext):
                safe_custom_filename = safe_custom_filename[:-len(ext)].rstrip('. ')
                break

    with JOBS_LOCK:
        if JOBS[job_id]['status'] == 'cancelled':
            return
        JOBS[job_id]['status'] = 'downloading'
        JOBS[job_id]['message'] = 'מתחיל בהורדה...'

    media_title = params.get('title', '').strip()
    base_name = safe_custom_filename or media_title
    unique_name = None
    # A literal % in a folder or file name must be doubled, or yt-dlp reads it as a template field
    if base_name:
        unique_name = get_unique_base_name(dest_folder, base_name)
        output_template = str(dest_folder / unique_name).replace('%', '%%') + ".%(ext)s"
    else:
        output_template = os.path.join(str(dest_folder).replace('%', '%%'), "%(title).200B.%(ext)s")
    started_at = time.time() - 2
    yt_tool = get_tool_path('yt-dlp')
    ffmpeg_tool = get_tool_path('ffmpeg')
    
    # Handle Image Download
    if media_type == 'image':
        try:
            with JOBS_LOCK:
                JOBS[job_id]['message'] = 'מוריד תמונה באיכות מקסימלית...'
                JOBS[job_id]['progress'] = 30
                
            from_phone = params.get('phone_compatible')
            # A direct address could redirect into the home network, so not for the phone
            if is_direct_image_url(url) and not from_phone:
                resp = requests.get(url, stream=True, timeout=20)
                if resp.status_code == 200:
                    orig_filename = url.split('/')[-1].split('?')[0] or f"image_{int(time.time())}.jpg"
                    ext = orig_filename.split('.')[-1] if '.' in orig_filename else 'jpg'
                    base_img = safe_custom_filename or orig_filename.rsplit('.', 1)[0]
                    unique_img = get_unique_base_name(dest_folder, base_img)
                    filename = f"{unique_img}.{ext}" 
                    file_path = dest_folder / filename
                    with open(file_path, 'wb') as f:
                        for chunk in resp.iter_content(chunk_size=8192):
                            f.write(chunk)
                    with JOBS_LOCK:
                        JOBS[job_id]['status'] = 'completed'
                        JOBS[job_id]['progress'] = 100
                        JOBS[job_id]['message'] = 'התמונה ירדה בהצלחה!'
                        JOBS[job_id]['filename'] = filename
                        JOBS[job_id]['dest_folder'] = str(dest_folder)
                    return
            
            cmd = [yt_tool]
            if os.path.isabs(ffmpeg_tool):
                cmd.extend(['--ffmpeg-location', os.path.dirname(ffmpeg_tool)])
            cmd.extend([
                *THUMBNAIL_ARGS,
                '-o', output_template,
                '--no-playlist',
                *(PHONE_SITE_ARGS if from_phone else []),
                '--', url
            ])

            res = subprocess.run(cmd, capture_output=True, text=True, errors='replace', creationflags=NO_WINDOW_FLAG, timeout=120)
            created_file = ""
            if res.returncode == 0:
                created_file = find_output_file(dest_folder, unique_name, started_at, ('.png', '.jpg', '.jpeg', '.webp'))

            if created_file:
                with JOBS_LOCK:
                    JOBS[job_id]['status'] = 'completed'
                    JOBS[job_id]['progress'] = 100
                    JOBS[job_id]['message'] = 'תמונת המקור באיכות מקסימלית הורדה בהצלחה!'
                    JOBS[job_id]['filename'] = created_file
                    JOBS[job_id]['dest_folder'] = str(dest_folder)
            else:
                insp_cmd = [yt_tool, '--dump-single-json', '--no-playlist',
                            *(PHONE_SITE_ARGS if from_phone else []), '--', url]
                insp_res = subprocess.run(insp_cmd, capture_output=True, text=True, encoding='utf-8', errors='replace', creationflags=NO_WINDOW_FLAG, timeout=60)
                if insp_res.returncode == 0:
                    info = json.loads(insp_res.stdout)
                    t_url = normalize_url(info.get('thumbnail'))
                    if t_url and (not from_phone or phone.is_public_url(t_url)):
                        r = requests.get(t_url, timeout=15)
                        r.raise_for_status()
                        safe_title = get_unique_base_name(dest_folder, safe_custom_filename or info.get('title', 'image')[:100])
                        fpath = dest_folder / f"{safe_title}.jpg"
                        with open(fpath, 'wb') as f:
                            f.write(r.content)
                        with JOBS_LOCK:
                            JOBS[job_id]['status'] = 'completed'
                            JOBS[job_id]['progress'] = 100
                            JOBS[job_id]['message'] = 'תמונת המקור הורדה בהצלחה!'
                            JOBS[job_id]['filename'] = fpath.name
                            JOBS[job_id]['dest_folder'] = str(dest_folder)
                        return
                video_id = youtube_video_id(url)
                if video_id:
                    filename = save_youtube_thumbnail(
                        video_id, dest_folder, safe_custom_filename or media_title or f'youtube-{video_id}')
                    if filename:
                        with JOBS_LOCK:
                            JOBS[job_id].update(status='completed', progress=100, filename=filename,
                                                dest_folder=str(dest_folder), message='התמונה ירדה בהצלחה!')
                        return
                raise Exception(res.stderr or 'שגיאה בשמירת התמונה')

        except Exception as e:
            friendly = format_friendly_error(str(e), CURRENT_CONFIG.get('language', 'he'))
            with JOBS_LOCK:
                JOBS[job_id]['status'] = 'error'
                JOBS[job_id]['error'] = friendly
                JOBS[job_id]['message'] = friendly
        return

    # Handle Video or Audio Download
    start_sec = parse_time_to_seconds(start_time_str) if trim_enabled else None
    end_sec = parse_time_to_seconds(end_time_str) if trim_enabled else None
    
    cmd = [yt_tool, '--newline', '--no-playlist']
    if params.get('phone_compatible'):
        cmd.extend(PHONE_YTDLP_ARGS)
    if params.get('fallback_player'):
        cmd.extend(FALLBACK_PLAYER_ARGS)
    
    if os.path.isabs(ffmpeg_tool):
        cmd.extend(['--ffmpeg-location', os.path.dirname(ffmpeg_tool)])
    
    if trim_enabled and (start_sec is not None or end_sec is not None):
        s_val = f"{start_sec:.2f}" if start_sec is not None else "0"
        e_val = f"{end_sec:.2f}" if end_sec is not None else "inf"
        cmd.extend([
            '--download-sections', f"*{s_val}-{e_val}",
            '--force-keyframes-at-cuts'
        ])

    if media_type == 'audio':
        cmd.extend(['-x'])
        if quality == 'mp3_320':
            cmd.extend(['--audio-format', 'mp3', '--audio-quality', '0'])
        elif quality == 'mp3_256':
            cmd.extend(['--audio-format', 'mp3', '--audio-quality', '1'])
        elif quality == 'mp3_192':
            cmd.extend(['--audio-format', 'mp3', '--audio-quality', '2'])
        elif quality == 'mp3_128':
            cmd.extend(['--audio-format', 'mp3', '--audio-quality', '5'])
        elif quality in ('wav', 'flac', 'm4a'):
            cmd.extend(['--audio-format', quality])
        else:
            cmd.extend(['--audio-format', 'mp3', '--audio-quality', '0'])
    else:
        if quality and quality.isdigit():
            # "res" is the shorter side, so 1080 means the same for a vertical video. A filter on
            # height would give a 1080x1920 video only its 480x854 copy. A later -S wins.
            cmd.extend(['-S', f'res:{int(quality)}'])
        cmd.extend(['-f', 'bestvideo+bestaudio/best', '--merge-output-format', 'mp4'])

    cmd.extend(['-o', output_template, '--', url])

    try:
        proc = subprocess.Popen(
            cmd,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
            encoding='utf-8',
            errors='replace',
            bufsize=1,
            creationflags=NO_WINDOW_FLAG
        )
        
        with JOBS_LOCK:
            JOBS[job_id]['proc'] = proc
            cancelled_already = JOBS[job_id]['status'] == 'cancelled'
        if cancelled_already:
            kill_process_tree(proc)
            
        last_filename = ""
        last_error_line = ""
        user_lang = CURRENT_CONFIG.get('language', 'he')
        for line in proc.stdout:
            with JOBS_LOCK:
                cancelled = JOBS.get(job_id, {}).get('status') == 'cancelled'
            if cancelled:
                kill_process_tree(proc)
                break

            line_str = line.strip()
            if not line_str:
                continue
            if 'error' in line_str.lower() or 'exception' in line_str.lower():
                last_error_line = line_str
                
            if '[download]' in line_str:
                match_pct = re.search(r'(\d+(?:\.\d+)?)%', line_str)
                match_speed = re.search(r'at\s+([~0-9\.]+\s*(?:[KMG]iB/s|B/s))', line_str)
                match_eta = re.search(r'ETA\s+([0-9:]+)', line_str)
                match_dest = re.search(r'Destination:\s+(.+)', line_str)
                
                with JOBS_LOCK:
                    if match_pct:
                        JOBS[job_id]['progress'] = min(99.0, float(match_pct.group(1)))
                    if match_speed:
                        JOBS[job_id]['speed'] = match_speed.group(1)
                    if match_eta:
                        JOBS[job_id]['eta'] = match_eta.group(1)
                    if match_dest:
                        last_filename = Path(match_dest.group(1).strip()).name
                        JOBS[job_id]['filename'] = last_filename
                    JOBS[job_id]['message'] = 'מוריד נתונים...'
                    
            elif any(k in line_str for k in ('[ffmpeg]', '[ExtractAudio]', '[Merger]', '[FixupM3u8]')):
                with JOBS_LOCK:
                    JOBS[job_id]['status'] = 'processing'
                    JOBS[job_id]['progress'] = 98.0
                    JOBS[job_id]['message'] = 'מעבד ומשלב מדיה (FFmpeg)...'
            elif 'Merging formats into' in line_str:
                match_merge = re.search(r'Merging formats into "(.+?)"', line_str)
                if match_merge:
                    last_filename = Path(match_merge.group(1)).name
                    with JOBS_LOCK:
                        JOBS[job_id]['filename'] = last_filename

        proc.wait()
        
        with JOBS_LOCK:
            if JOBS.get(job_id, {}).get('status') == 'cancelled':
                return
                
        if proc.returncode == 0:
            # The last "Destination:" line is often a temporary file that was merged or converted
            final_name = find_output_file(dest_folder, unique_name, started_at)
            last_filename = final_name or last_filename

            with JOBS_LOCK:
                JOBS[job_id]['status'] = 'completed'
                JOBS[job_id]['progress'] = 100.0
                JOBS[job_id]['filename'] = last_filename
                JOBS[job_id]['dest_folder'] = str(dest_folder)
                JOBS[job_id]['message'] = 'ההורדה הושלמה בהצלחה!'
        elif is_bot_check(last_error_line) and not params.get('fallback_player'):
            # Once more with the other players (see FALLBACK_PLAYER_ARGS)
            _download_media(job_id, {**params, 'fallback_player': True})
        else:
            with JOBS_LOCK:
                if JOBS.get(job_id, {}).get('status') != 'cancelled':
                    friendly = format_friendly_error(last_error_line or 'שגיאה במהלך ההורדה.', user_lang)
                    JOBS[job_id]['status'] = 'error'
                    JOBS[job_id]['error'] = friendly
                    JOBS[job_id]['message'] = friendly
                
    except Exception as e:
        with JOBS_LOCK:
            friendly = format_friendly_error(str(e), CURRENT_CONFIG.get('language', 'he'))
            JOBS[job_id]['status'] = 'error'
            JOBS[job_id]['error'] = friendly
            JOBS[job_id]['message'] = friendly

def create_job(params):
    """Registers a download and starts it in the background."""
    job_id = str(uuid.uuid4())
    with JOBS_LOCK:
        JOBS[job_id] = {
            'status': 'starting',
            'progress': 0.0,
            'speed': '',
            'eta': '',
            'message': 'מאתחל הורדה...',
            'filename': '',
            'dest_folder': '',
            'error': None
        }
    threading.Thread(target=run_download_job, args=(job_id, params), daemon=True).start()
    return job_id

def get_job(job_id):
    """A copy of the job without its process handle, or None."""
    with JOBS_LOCK:
        job = JOBS.get(job_id)
        return {k: v for k, v in job.items() if k != 'proc'} if job else None

def cancel_job(job_id):
    with JOBS_LOCK:
        job = JOBS.get(job_id)
        if not job:
            return False
        proc = job.get('proc')
        job['status'] = 'cancelled'
        job['message'] = 'ההורדה בוטלה על ידי המשתמש'
    kill_process_tree(proc)
    return True

@app.route('/api/download', methods=['POST'])
def start_download():
    params = request.get_json(silent=True) or {}
    url = params.get('url', '').strip()
    if not url:
        return jsonify({'success': False, 'error': 'חסר קישור'}), 400
    url = normalize_url(url)
    if not url:
        return jsonify({'success': False, 'error': INVALID_URL_MSG}), 400
    params['url'] = url

    if params.get('trim_enabled'):
        try:
            start_sec = parse_time_to_seconds(params.get('start_time'))
            end_sec = parse_time_to_seconds(params.get('end_time'))
        except ValueError:
            return jsonify({'success': False, 'error': 'זמן החיתוך אינו תקין. הפורמט: HH:MM:SS:MS'}), 400
        if end_sec is not None and end_sec <= (start_sec or 0):
            return jsonify({'success': False, 'error': 'זמן הסיום חייב להיות אחרי זמן ההתחלה.'}), 400

    return jsonify({'success': True, 'job_id': create_job(params)})

@app.route('/api/progress/<job_id>', methods=['GET'])
def get_progress(job_id):
    job = get_job(job_id)
    if not job:
        return jsonify({'success': False, 'error': 'Job not found'}), 404
    return jsonify({'success': True, 'job': job})

@app.route('/api/cancel-download', methods=['POST'])
def cancel_download():
    data = request.get_json(silent=True) or {}
    if not cancel_job(data.get('job_id')):
        return jsonify({'success': False, 'error': 'Job not found'}), 404
    return jsonify({'success': True})

@app.route('/api/open-folder', methods=['POST'])
def open_download_folder():
    """Opens target folder, and if filename provided, highlights/selects it."""
    data = request.get_json(silent=True) or {}
    filename = data.get('filename', '')
    dest_dir = data.get('folder', '')
    
    target_folder = os.path.normpath(dest_dir if dest_dir and os.path.isdir(dest_dir) else CURRENT_CONFIG.get("default_download_dir"))
    
    try:
        if os.name == 'nt':
            if filename:
                clean_filename = os.path.basename(filename.strip().strip('"').strip("'"))
                target_file = os.path.join(target_folder, clean_filename)
                if os.path.exists(target_file):
                    cmd = f'explorer.exe /select,"{os.path.normpath(target_file)}"'
                    subprocess.Popen(cmd, shell=False, creationflags=NO_WINDOW_FLAG)
                    return jsonify({'success': True, 'selected': target_file})
            cmd = f'explorer.exe "{target_folder}"'
            subprocess.Popen(cmd, shell=False, creationflags=NO_WINDOW_FLAG)
            return jsonify({'success': True, 'opened_folder': target_folder})
        else:
            # Linux / macOS
            opener = 'xdg-open' if sys.platform.startswith('linux') else 'open'
            subprocess.Popen([opener, target_folder])
            return jsonify({'success': True, 'opened_folder': target_folder})
    except Exception as e:
        return jsonify({'success': False, 'error': str(e)}), 500

@app.route('/api/downloads/history', methods=['GET'])
def get_history():
    try:
        files = []
        target_dir = Path(CURRENT_CONFIG.get("default_download_dir"))
        if target_dir.exists():
            # Scan files directly in target_dir and in subfolders (וידאו, מוזיקה, תמונות)
            all_files = [p for p in target_dir.rglob('*') if p.is_file() and p.suffix.lower() not in PARTIAL_SUFFIXES]
            for p in sorted(all_files, key=lambda f: f.stat().st_mtime, reverse=True):
                stat = p.stat()
                size_mb = stat.st_size / (1024 * 1024)
                files.append({
                    'name': p.name,
                    'folder': str(p.parent),
                    'size': f"{size_mb:.2f} MB" if size_mb >= 1 else f"{stat.st_size / 1024:.1f} KB",
                    'modified': time.strftime('%d/%m/%Y %H:%M', time.localtime(stat.st_mtime))
                })
        return jsonify({'success': True, 'files': files[:15]})
    except Exception as e:
        return jsonify({'success': False, 'error': str(e)}), 500

@app.route('/api/stream-preview', methods=['POST'])
def stream_preview():
    data = request.get_json(silent=True) or {}
    url = data.get('url', '').strip()
    if not url:
        return jsonify({'success': False, 'error': 'נא להזין כתובת'}), 400
    url = normalize_url(url)
    if not url:
        return jsonify({'success': False, 'error': INVALID_URL_MSG}), 400
    try:
        yt_tool = get_tool_path('yt-dlp')
        cmd = [
            yt_tool,
            '-g',
            '-f', '18/bestvideo[height<=720]+bestaudio/best[height<=720]/worst',
            '--no-playlist',
            '--', url
        ]
        res = subprocess.run(cmd, capture_output=True, text=True, errors='replace', creationflags=NO_WINDOW_FLAG, timeout=25)
        if res.returncode == 0 and res.stdout.strip():
            stream_url = res.stdout.strip().splitlines()[0]
            return jsonify({'success': True, 'stream_url': stream_url})
        return jsonify({'success': False, 'error': 'לא ניתן לשלוף זרם תצוגה ישיר'}), 404
    except Exception as e:
        return jsonify({'success': False, 'error': str(e)}), 500

phone_service = phone.PhoneService(APPDATA_DIR, LOCALAPPDATA_DIR, create_job, get_job,
                                   cancel_job, APP_VERSION, inspect_for_phone,
                                   image_size_for_phone)

@app.route('/api/phone/status', methods=['GET'])
def phone_status():
    # Asked only while the phone settings are on screen, which is when new phones may connect
    phone_service.open_pairing()
    return jsonify({'success': True, **phone_service.status()})

@app.route('/api/phone/devices/<action>', methods=['POST'])
def phone_devices(action):
    data = request.get_json(silent=True) or {}
    device_id = str(data.get('id') or '')
    if action == 'remove':
        phone_service.remove_device(device_id)
    elif action == 'rename':
        phone_service.rename_device(device_id, data.get('name'))
    else:
        abort(404)
    return jsonify({'success': True, **phone_service.status()})

@app.route('/api/phone/enable', methods=['POST'])
def phone_enable():
    data = request.get_json(silent=True) or {}
    phone_service.set_enabled(bool(data.get('enabled')))
    return jsonify({'success': True, **phone_service.status()})

@app.route('/api/phone/new-code', methods=['POST'])
def phone_new_code():
    phone_service.new_code()
    return jsonify({'success': True, **phone_service.status()})

def init_app():
    global CURRENT_CONFIG
    CURRENT_CONFIG = load_config()
    base_dir = Path(CURRENT_CONFIG.get("default_download_dir"))
    user_lang = CURRENT_CONFIG.get("language", "he")
    ensure_default_subfolders(base_dir, user_lang)
    if CURRENT_CONFIG.get('hotkey_enabled', True) and CURRENT_CONFIG.get('autostart_enabled', True):
        set_windows_autostart(True)

    phone_service.remove_old_files()
    phone_service.start_if_enabled()

    # Check if engines are missing; if so, trigger silent auto-download in background
    try:
        eng = get_engine_status()
        if not eng['yt_dlp']['found'] or not eng['ffmpeg']['found']:
            print("Missing dependencies detected on startup, starting background auto-downloader...")
            threading.Thread(target=auto_install_missing_dependencies, daemon=True).start()
    except Exception as e:
        print(f"Startup dependency check error: {e}")

if __name__ == '__main__':
    init_app()
    app.run(host='127.0.0.1', port=5000, debug=False)
