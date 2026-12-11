"""Phone access: lets a paired phone run downloads on this computer.

The desktop app (port 5000) is never exposed. A second, much smaller server with only
the phone API listens on a random local port, and a Cloudflare Quick Tunnel makes that
port reachable from outside. The tunnel address changes on every run, so it is sent,
encrypted, to a public relay (ntfy.sh) where the phone page (docs/) looks it up.

The QR code carries one random key. From it come the relay channel name, the encryption
key and an API password. That password alone only lets a phone try to connect: every
phone also makes a secret of its own, and works only after the code shown on the computer
was typed into it. Codes are accepted only while the phone settings are open there.

Anyone holding the QR link can write to the relay, so the address is also signed with a
private key that never leaves this computer. The link carries only the public half, and the
phone sends nothing to an address without a valid signature.
"""
import base64
import hashlib
import hmac
import ipaddress
import json
import os
import platform
import re
import secrets
import shutil
import socket
import subprocess
import threading
import time
from pathlib import Path
from urllib.parse import urlsplit

import requests
import segno
from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric import ec
from cryptography.hazmat.primitives.asymmetric.utils import decode_dss_signature
from cryptography.hazmat.primitives.ciphers.aead import AESGCM
from flask import Flask, abort, g, jsonify, request, send_file
from werkzeug.serving import make_server

PHONE_PAGE_URL = 'https://rubydown-app.github.io/'
PHONE_PAGE_ORIGIN = 'https://rubydown-app.github.io'
RELAY_URL = 'https://ntfy.sh/'
CLOUDFLARED_API = 'https://api.github.com/repos/cloudflare/cloudflared/releases/latest'
CLOUDFLARED_PREFIX = 'https://github.com/cloudflare/cloudflared/releases/download/'
if os.name == 'nt':
    CLOUDFLARED_ASSET = 'cloudflared-windows-amd64.exe'
    CLOUDFLARED_NAME = 'cloudflared.exe'
else:
    arm = platform.machine().lower() in ('aarch64', 'arm64')
    CLOUDFLARED_ASSET = 'cloudflared-linux-arm64' if arm else 'cloudflared-linux-amd64'
    CLOUDFLARED_NAME = 'cloudflared'

TUNNEL_URL_RE = re.compile(r'https://(?!api\.)[a-z0-9-]+\.trycloudflare\.com')
REPUBLISH_SECONDS = 3 * 3600      # the relay forgets messages after 12 hours
PUBLISH_RETRY_SECONDS = 60
KEEP_FILES_SECONDS = 6 * 3600
JOB_TIME_LIMIT_SECONDS = 2 * 3600
HOUSEKEEPING_SECONDS = 60
LOCAL_PATH_RE = re.compile(r'[A-Za-z]:[\\/]|\\')
MAX_ACTIVE_JOBS = 2
MEDIA_TYPES = ('video', 'audio', 'image')
AUDIO_QUALITIES = ('mp3_320', 'mp3_192', 'm4a')
MAX_PARALLEL_CHECKS = 2
MAX_TRIM_SECONDS = 24 * 3600
ACTIVE_STATUSES = ('starting', 'downloading', 'processing')
DEVICE_HEADER = 'X-RubyDown-Device'
DEVICE_SECRET_RE = re.compile(r'[A-Za-z0-9_-]{43}')
MAX_DEVICES = 10
CODE_DIGITS = 6
MAX_CODE_TRIES = 5                # then a new code and a pause, so it cannot be guessed
CODE_PAUSE_SECONDS = 60
PAIRING_WINDOW_SECONDS = 90       # how long after the settings were last on screen
PHONE_WAITING_SECONDS = 15        # the code is shown this long after a phone last asked for it
SAVE_SEEN_SECONDS = 10 * 60

NO_WINDOW_FLAG = subprocess.CREATE_NO_WINDOW if os.name == 'nt' else 0


def b64url(data):
    return base64.urlsafe_b64encode(data).decode().rstrip('=')


def derive(key, label):
    return hmac.new(key, b'rubydown:' + label.encode(), hashlib.sha256).digest()


def relay_topic(key):
    return 'rd' + derive(key, 'topic').hex()[:40]


def api_token(key):
    return b64url(derive(key, 'api'))


def device_hash(secret):
    """Only the hash is kept, so the settings file cannot be used to act as a phone."""
    return hashlib.sha256(secret.encode()).hexdigest()


def new_signing_key():
    key = ec.generate_private_key(ec.SECP256R1())
    return b64url(key.private_bytes(serialization.Encoding.DER, serialization.PrivateFormat.PKCS8,
                                    serialization.NoEncryption()))


def load_signing_key(text):
    return serialization.load_der_private_key(base64.urlsafe_b64decode(text + '=' * (-len(text) % 4)), None)


def public_key_text(signing_key):
    """The public half, as it appears in the QR link."""
    return b64url(signing_key.public_key().public_bytes(serialization.Encoding.X962,
                                                        serialization.PublicFormat.UncompressedPoint))


def new_pair_code():
    return f'{secrets.randbelow(10 ** CODE_DIGITS):0{CODE_DIGITS}d}'


def clean_name(text):
    return ''.join(c for c in str(text or '') if c.isprintable()).strip()[:40]


def seal_address(key, signing_key, url):
    """Signs the tunnel address and encrypts it, so the relay cannot read it and nobody
    but this computer can announce one."""
    nonce = os.urandom(12)
    ts = int(time.time())
    der = signing_key.sign(f'rubydown:address:{url}:{ts}'.encode(), ec.ECDSA(hashes.SHA256()))
    signature = b''.join(part.to_bytes(32, 'big') for part in decode_dss_signature(der))  # the browser's format
    payload = json.dumps({'url': url, 'ts': ts, 'sig': b64url(signature)}).encode()
    return b64url(nonce + AESGCM(derive(key, 'encrypt')).encrypt(nonce, payload, None))


def is_public_url(url):
    """False for addresses inside the home network, which a phone has no reason to fetch."""
    # "\\" and "@" make different libraries disagree about which host an address names
    if '\\' in url or '@' in urlsplit(url).netloc:
        return False
    host = urlsplit(url).hostname
    if not host:
        return False
    try:
        addresses = {info[4][0] for info in socket.getaddrinfo(host, None)}
        return all(ipaddress.ip_address(a.split('%')[0]).is_global for a in addresses)
    except (OSError, ValueError):
        return False


def kill_with_parent(proc):
    """Windows closes the tunnel even if RubyDown is killed and cannot clean up."""
    if os.name != 'nt':
        return None
    import ctypes
    from ctypes import wintypes

    class BasicLimits(ctypes.Structure):
        _fields_ = [('PerProcessUserTimeLimit', ctypes.c_int64), ('PerJobUserTimeLimit', ctypes.c_int64),
                    ('LimitFlags', wintypes.DWORD), ('MinimumWorkingSetSize', ctypes.c_size_t),
                    ('MaximumWorkingSetSize', ctypes.c_size_t), ('ActiveProcessLimit', wintypes.DWORD),
                    ('Affinity', ctypes.c_size_t), ('PriorityClass', wintypes.DWORD),
                    ('SchedulingClass', wintypes.DWORD)]

    class ExtendedLimits(ctypes.Structure):
        _fields_ = [('BasicLimitInformation', BasicLimits), ('IoInfo', ctypes.c_uint64 * 6),
                    ('ProcessMemoryLimit', ctypes.c_size_t), ('JobMemoryLimit', ctypes.c_size_t),
                    ('PeakProcessMemoryUsed', ctypes.c_size_t), ('PeakJobMemoryUsed', ctypes.c_size_t)]

    kernel32 = ctypes.WinDLL('kernel32', use_last_error=True)
    kernel32.CreateJobObjectW.restype = wintypes.HANDLE
    kernel32.CreateJobObjectW.argtypes = [ctypes.c_void_p, wintypes.LPCWSTR]
    kernel32.SetInformationJobObject.argtypes = [wintypes.HANDLE, ctypes.c_int, ctypes.c_void_p, wintypes.DWORD]
    kernel32.AssignProcessToJobObject.argtypes = [wintypes.HANDLE, wintypes.HANDLE]
    job = kernel32.CreateJobObjectW(None, None)
    limits = ExtendedLimits()
    limits.BasicLimitInformation.LimitFlags = 0x2000  # JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
    kernel32.SetInformationJobObject(job, 9, ctypes.byref(limits), ctypes.sizeof(limits))
    kernel32.AssignProcessToJobObject(job, int(proc._handle))
    return job  # the handle must stay open as long as the tunnel should live


def valid_quality(media_type, quality):
    """The quality to pass on: only values we know, never text from the phone as it is."""
    if media_type == 'audio':
        return quality if quality in AUDIO_QUALITIES else AUDIO_QUALITIES[0]
    if media_type == 'video' and re.fullmatch(r'[1-9][0-9]{2,3}', str(quality)):
        return str(quality)
    return 'best'


def trim_settings(start, end):
    """Download parameters for cutting a section. Seconds; either side may be missing."""
    if start is None and end is None:
        return {}
    for value in (start, end):
        if value is not None and (type(value) not in (int, float) or not 0 <= value <= MAX_TRIM_SECONDS):
            raise ValueError('bad time')
    if end is not None and end <= (start or 0):
        raise ValueError('end before start')
    return {'trim_enabled': True,
            'start_time': '' if start is None else f'{start:.2f}',
            'end_time': '' if end is None else f'{end:.2f}'}


class PhoneService:
    """Owns the pairing key, the phone API server and the tunnel."""

    def __init__(self, data_dir, bin_dir, start_job, get_job, cancel_job, app_version, inspect=None,
                 image_size=None):
        self.settings_file = Path(data_dir) / 'phone.json'
        self.bin_dir = Path(bin_dir)
        self.files_dir = Path(bin_dir).parent / 'phone-downloads'
        self.start_job = start_job
        self.get_job = get_job
        self.cancel_job = cancel_job
        self.app_version = app_version
        self.inspect = inspect
        self.image_size = image_size
        self.checks = threading.BoundedSemaphore(MAX_PARALLEL_CHECKS)

        self.lock = threading.Lock()
        self.jobs = {}  # job_id -> token that allows saving its file
        self.owners = {}  # job_id -> id of the phone that started it
        self.pair_code = new_pair_code()
        self.wrong_codes = 0  # since the last phone connected
        self.paused_until = 0.0
        self.pairing_until = 0.0
        self.phone_waiting_until = 0.0
        self.started = {}  # job_id -> (start time, its folder)
        self.state = 'off'  # off, preparing, connecting, ready, error
        self.error = None
        self.public_url = None
        self.publish_at = 0.0
        self._stop = None
        self._settings = self._load_settings()
        try:
            load_signing_key(self._settings['sign_key'])
        except (KeyError, ValueError, TypeError):
            self._settings['sign_key'] = new_signing_key()
            if self.settings_file.exists():
                self._save_settings()
        self.api = self._build_api()

    # ----- settings -----

    def _load_settings(self):
        try:
            data = json.loads(self.settings_file.read_text(encoding='utf-8'))
            if len(self._decode_key(data['key'])) == 32:
                devices = [d for d in data.get('devices') or []
                           if isinstance(d, dict) and {'id', 'hash', 'name', 'added', 'seen'} <= d.keys()]
                return {'enabled': bool(data.get('enabled')), 'key': data['key'], 'devices': devices,
                        'sign_key': data.get('sign_key')}
        except (OSError, ValueError, KeyError, TypeError):
            pass
        return {'enabled': False, 'key': b64url(secrets.token_bytes(32)), 'devices': []}

    def _save_settings(self):
        self.settings_file.write_text(json.dumps(self._settings), encoding='utf-8')

    @staticmethod
    def _decode_key(text):
        return base64.urlsafe_b64decode(text + '=' * (-len(text) % 4))

    @property
    def key(self):
        return self._decode_key(self._settings['key'])

    @property
    def enabled(self):
        return self._settings['enabled']

    def new_code(self):
        """Disconnects every paired phone, stops its downloads and deletes their files."""
        with self.lock:
            self._settings['key'] = b64url(secrets.token_bytes(32))
            self._settings['sign_key'] = new_signing_key()
            self._settings['devices'] = []
            self._save_settings()
            self._forget_attempts()
            self.publish_at = 0.0
        self.cancel_all()
        with self.lock:
            self.jobs.clear()
            self.owners.clear()
            self.started.clear()
        shutil.rmtree(self.files_dir, ignore_errors=True)

    # ----- which phones may use this computer -----

    def _forget_attempts(self):
        self.pair_code = new_pair_code()
        self.wrong_codes = 0
        self.paused_until = 0.0
        self.phone_waiting_until = 0.0

    def open_pairing(self):
        """Called while the phone settings are on screen: a phone may connect with the code."""
        with self.lock:
            if time.time() > self.pairing_until:
                self.pair_code = new_pair_code()  # each opening of the settings shows a new one
            self.pairing_until = time.time() + PAIRING_WINDOW_SECONDS

    def device_for(self, secret):
        """The approved phone that holds this secret, or None."""
        if not DEVICE_SECRET_RE.fullmatch(secret or ''):
            return None
        wanted = device_hash(secret)
        with self.lock:
            device = self._approved(wanted)
            if device and int(time.time()) - device['seen'] > SAVE_SEEN_SECONDS:
                device['seen'] = int(time.time())
                self._save_settings()
        return device

    def _approved(self, hashed):
        return next((d for d in self._settings['devices'] if hmac.compare_digest(d['hash'], hashed)), None)

    def connect_phone(self, secret, code, name):
        """Adds the phone if it sends the code that is on the computer's screen."""
        hashed = device_hash(secret)
        with self.lock:
            if self._approved(hashed):
                return 'approved'
            now = time.time()
            if now > self.pairing_until:
                return 'closed'
            if len(self._settings['devices']) >= MAX_DEVICES:
                return 'full'
            self.phone_waiting_until = now + PHONE_WAITING_SECONDS  # show the code on screen
            if now < self.paused_until:
                return 'wait'
            if not code:
                return 'code_needed'
            if not hmac.compare_digest(str(code).encode(), self.pair_code.encode()):
                self.wrong_codes += 1
                if self.wrong_codes % MAX_CODE_TRIES:
                    return 'wrong'
                self.pair_code = new_pair_code()
                self.paused_until = now + CODE_PAUSE_SECONDS
                return 'wait'
            self._settings['devices'].append({'id': secrets.token_hex(8), 'hash': hashed,
                                              'name': clean_name(name) or 'Phone',
                                              'added': int(now), 'seen': int(now)})
            self._save_settings()
            self._forget_attempts()  # a code works once
        return 'approved'

    def rename_device(self, device_id, name):
        name = clean_name(name)
        with self.lock:
            for device in self._settings['devices']:
                if name and device['id'] == device_id:
                    device['name'] = name
                    self._save_settings()

    def remove_device(self, device_id):
        """Disconnects one phone, stops its downloads and cuts the links to its files."""
        with self.lock:
            self._settings['devices'] = [d for d in self._settings['devices'] if d['id'] != device_id]
            self._save_settings()
            theirs = [job_id for job_id, owner in self.owners.items() if owner == device_id]
        for job_id in theirs:
            if self._is_active(job_id):
                self.cancel_job(job_id)
        with self.lock:
            for job_id in theirs:
                self.jobs.pop(job_id, None)
                self.owners.pop(job_id, None)

    def _is_active(self, job_id):
        return (self.get_job(job_id) or {}).get('status') in ACTIVE_STATUSES

    def cancel_all(self):
        for job_id in list(self.jobs):
            if self._is_active(job_id):
                self.cancel_job(job_id)

    def housekeeping(self):
        """Stops downloads that run too long and deletes old files."""
        for job_id, (started, _) in list(self.started.items()):
            if time.time() - started > JOB_TIME_LIMIT_SECONDS and self._is_active(job_id):
                self.cancel_job(job_id)
        self.remove_old_files()

    def status(self):
        with self.lock:
            result = {'enabled': self.enabled, 'state': self.state, 'error': self.error}
            if self.enabled:
                public = public_key_text(load_signing_key(self._settings['sign_key']))
                link = f"{PHONE_PAGE_URL}#{self._settings['key']}.{public}"
                result['link'] = link
                result['qr_svg'] = segno.make(link, error='m').svg_inline(
                    omitsize=True, border=3, dark='#000', light='#fff')
                result['pair_code'] = self.pair_code if time.time() < self.phone_waiting_until else ''
                result['wrong_codes'] = self.wrong_codes
                result['devices'] = [{k: d[k] for k in ('id', 'name', 'added', 'seen')}
                                     for d in self._settings['devices']]
        return result

    # ----- start / stop -----

    def set_enabled(self, enabled):
        with self.lock:
            self._settings['enabled'] = bool(enabled)
            self._save_settings()
        if enabled:
            self.start()
        else:
            self.stop()

    def start_if_enabled(self):
        if self.enabled:
            self.start()

    def start(self):
        with self.lock:
            if self._stop and not self._stop.is_set():
                return
            self._stop = threading.Event()
            self.state, self.error = 'preparing', None
            stop = self._stop
        threading.Thread(target=self._run, args=(stop,), daemon=True).start()

    def stop(self):
        with self.lock:
            if self._stop:
                self._stop.set()
            self.state, self.error, self.public_url = 'off', None, None
            self.pairing_until = 0.0
        self.cancel_all()

    def _set_state(self, stop, state, error=None):
        with self.lock:
            if not stop.is_set():
                self.state, self.error = state, error

    def _run(self, stop):
        server = None
        delay = 5
        try:
            server = make_server('127.0.0.1', 0, self.api, threaded=True)
            threading.Thread(target=server.serve_forever, daemon=True).start()
            while not stop.is_set():
                try:
                    self._set_state(stop, 'preparing')
                    self.remove_old_files()
                    exe = self.ensure_cloudflared()
                    if stop.is_set():
                        break
                    self._set_state(stop, 'connecting')
                    if self._run_tunnel(stop, exe, server.server_port):
                        delay = 5
                    if not stop.is_set():
                        self._set_state(stop, 'error', 'disconnected')
                except Exception as e:
                    print(f"Phone access error: {e}")
                    self._set_state(stop, 'error', str(e))
                stop.wait(delay)
                delay = min(delay * 2, 300)
        except Exception as e:
            print(f"Phone access could not start: {e}")
            self._set_state(stop, 'error', str(e))
        finally:
            if server:
                server.shutdown()
                server.server_close()

    def ensure_cloudflared(self):
        target = self.bin_dir / CLOUDFLARED_NAME
        if target.exists():
            return str(target)
        found = shutil.which('cloudflared')
        if found:
            return found

        release = requests.get(CLOUDFLARED_API, timeout=15, headers={'User-Agent': 'RubyDown'})
        release.raise_for_status()
        asset = next((a for a in release.json().get('assets', [])
                      if a.get('name') == CLOUDFLARED_ASSET
                      and str(a.get('browser_download_url', '')).startswith(CLOUDFLARED_PREFIX)
                      and str(a.get('digest', '')).startswith('sha256:')), None)
        if not asset:
            raise RuntimeError('לא נמצא רכיב החיבור להורדה')

        self.bin_dir.mkdir(parents=True, exist_ok=True)
        temp = target.with_suffix('.tmp')
        checksum = hashlib.sha256()
        with requests.get(asset['browser_download_url'], stream=True, timeout=(15, 60)) as r:
            r.raise_for_status()
            with open(temp, 'wb') as f:
                for chunk in r.iter_content(chunk_size=131072):
                    f.write(chunk)
                    checksum.update(chunk)
        if checksum.hexdigest() != asset['digest'].split(':', 1)[1].lower():
            temp.unlink()
            raise RuntimeError('רכיב החיבור שהורד פגום')
        if os.name != 'nt':
            temp.chmod(0o755)
        temp.replace(target)
        return str(target)

    def _run_tunnel(self, stop, exe, port):
        """Runs the tunnel until it exits or phone access is turned off. True if it connected."""
        # Our own config file: a user's own cloudflared settings would break a quick tunnel
        config = self.settings_file.with_name('cloudflared.yml')
        config.write_text('no-autoupdate: true\n', encoding='utf-8')
        proc = subprocess.Popen(
            [exe, 'tunnel', '--config', str(config), '--no-autoupdate',
             '--url', f'http://127.0.0.1:{port}'],
            stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True,
            encoding='utf-8', errors='replace', creationflags=NO_WINDOW_FLAG)
        job = kill_with_parent(proc)
        found = {'url': None, 'registered': False, 'refused': False}

        def read_output():
            for line in proc.stderr:  # must be drained, or the tunnel blocks
                match = TUNNEL_URL_RE.search(line)
                if match:
                    found['url'] = match.group(0)
                if 'Registered tunnel connection' in line:
                    found['registered'] = True
                if 'failed to request quick Tunnel' in line:
                    # "lookup" means the name did not resolve: usually an ad blocking DNS
                    found['refused'] = 'blocked' if 'lookup ' in line else 'refused'

        reader = threading.Thread(target=read_output, daemon=True)
        reader.start()
        connected = False
        started = time.time()
        clean_at = started + HOUSEKEEPING_SECONDS
        try:
            while not stop.is_set() and proc.poll() is None:
                if time.time() >= clean_at:
                    self.housekeeping()
                    clean_at = time.time() + HOUSEKEEPING_SECONDS
                if not connected and found['url'] and found['registered']:
                    connected = True
                    with self.lock:
                        self.public_url = found['url']
                        self.publish_at = 0.0
                if connected and time.time() >= self.publish_at:
                    self._publish(stop)
                if not connected and time.time() - started > 60:
                    break
                stop.wait(1)
        finally:
            if proc.poll() is None:
                proc.kill()
                proc.wait(timeout=10)
            if job:
                import ctypes
                ctypes.windll.kernel32.CloseHandle(ctypes.c_void_p(job))
        reader.join(timeout=2)
        if not connected and found['refused'] and not stop.is_set():
            raise RuntimeError(found['refused'])
        return connected

    def _publish(self, stop):
        with self.lock:
            key, url = self.key, self.public_url
            signing_key = load_signing_key(self._settings['sign_key'])
        try:
            r = requests.post(RELAY_URL + relay_topic(key), data=seal_address(key, signing_key, url), timeout=15)
            r.raise_for_status()
            with self.lock:
                if key == self.key:  # not replaced by "new code" meanwhile
                    self.publish_at = time.time() + REPUBLISH_SECONDS
            self._set_state(stop, 'ready')
        except requests.RequestException as e:
            print(f"Could not publish the phone address: {e}")
            with self.lock:
                self.publish_at = time.time() + PUBLISH_RETRY_SECONDS
            self._set_state(stop, 'error', 'relay')

    def remove_old_files(self):
        """Files made for the phone are temporary copies."""
        if not self.files_dir.exists():
            return
        in_use = {folder for job_id, (_, folder) in list(self.started.items()) if self._is_active(job_id)}
        for folder in self.files_dir.iterdir():
            if folder in in_use:
                continue
            try:
                if time.time() - folder.stat().st_mtime > KEEP_FILES_SECONDS:
                    shutil.rmtree(folder, ignore_errors=True)
            except OSError:
                pass

    # ----- the API the phone talks to -----

    def _build_api(self):
        api = Flask('rubydown_phone', static_folder=None)
        api.config['MAX_CONTENT_LENGTH'] = 8 * 1024

        @api.before_request
        def require_pairing():
            if request.method == 'OPTIONS':
                return '', 204
            if request.path.startswith('/api/'):
                sent = request.headers.get('Authorization', '')
                expected = 'Bearer ' + api_token(self.key)
                if not hmac.compare_digest(sent.encode(), expected.encode()):
                    abort(401)
                # These two are all that a phone can reach before it is approved
                if request.path not in ('/api/ping', '/api/pair'):
                    device = self.device_for(request.headers.get(DEVICE_HEADER))
                    if not device:
                        return jsonify(success=False, code='not_approved'), 403
                    g.device_id = device['id']

        @api.after_request
        def add_headers(response):
            response.headers['Access-Control-Allow-Origin'] = PHONE_PAGE_ORIGIN
            response.headers['Access-Control-Allow-Headers'] = f'Authorization, Content-Type, {DEVICE_HEADER}'
            response.headers['Access-Control-Allow-Methods'] = 'GET, POST'
            response.headers['Cache-Control'] = 'no-store'
            response.headers['X-Content-Type-Options'] = 'nosniff'
            return response

        @api.get('/api/ping')
        def ping():
            approved = bool(self.device_for(request.headers.get(DEVICE_HEADER)))
            return jsonify(success=True, version=self.app_version, approved=approved)

        @api.post('/api/pair')
        def pair():
            secret = request.headers.get(DEVICE_HEADER, '')
            if not DEVICE_SECRET_RE.fullmatch(secret):
                return jsonify(success=False, code='bad_device'), 400
            data = request.get_json(silent=True)
            data = data if isinstance(data, dict) else {}
            return jsonify(success=True, status=self.connect_phone(secret, data.get('code'), data.get('name')))

        def read_request():
            data = request.get_json(silent=True)
            if not isinstance(data, dict):
                return {}, None
            url = str(data.get('url') or '').strip()[:2048]
            if urlsplit(url).scheme not in ('http', 'https') or any(c.isspace() for c in url) \
                    or not is_public_url(url):
                return data, None
            return data, url

        @api.post('/api/inspect')
        def inspect():
            _, url = read_request()
            if not url:
                return jsonify(success=False, code='bad_url'), 400
            if not self.checks.acquire(blocking=False):
                return jsonify(success=False, code='busy_check'), 429
            try:
                info = self.inspect(url)
            except ValueError as e:
                message = str(e)
                if 'suitable extractor' in message:
                    return jsonify(success=False, code='unsupported'), 400
                if LOCAL_PATH_RE.search(message):
                    message = None
                return jsonify(success=False, code='failed', error=message), 400
            finally:
                self.checks.release()
            return jsonify(success=True, info=info)

        @api.post('/api/image-size')
        def image_size():
            _, url = read_request()
            if not url:
                return jsonify(success=False, code='bad_url'), 400
            if not self.checks.acquire(blocking=False):
                return jsonify(success=False, code='busy_check'), 429
            try:
                size = self.image_size(url)
            finally:
                self.checks.release()
            return jsonify(success=True, size=size)

        @api.post('/api/download')
        def download():
            data, url = read_request()
            if not url:
                return jsonify(success=False, code='bad_url'), 400
            media_type = data.get('media_type')
            if media_type not in MEDIA_TYPES:
                media_type = 'video'
            quality = valid_quality(media_type, data.get('quality'))
            try:
                trim = {} if media_type == 'image' else trim_settings(data.get('start'), data.get('end'))
            except ValueError:
                return jsonify(success=False, code='bad_time'), 400

            with self.lock:
                active = sum(1 for j in self.jobs if self._is_active(j))
                if active >= MAX_ACTIVE_JOBS:
                    return jsonify(success=False, code='busy'), 429
                folder = self.files_dir / secrets.token_hex(8)
                folder.mkdir(parents=True, exist_ok=True)
                job_id = self.start_job({
                    'url': url, 'media_type': media_type, 'quality': quality,
                    'custom_dir': str(folder), 'phone_compatible': True, **trim,
                })
                self.jobs[job_id] = secrets.token_urlsafe(24)
                self.owners[job_id] = g.device_id
                self.started[job_id] = (time.time(), folder)
            return jsonify(success=True, job_id=job_id)

        @api.get('/api/jobs/<job_id>')
        def progress(job_id):
            job = self.get_job(job_id) if self.owners.get(job_id) == g.device_id else None
            if not job:
                return jsonify(success=False, code='unknown_job'), 404
            result = {k: job.get(k) for k in ('status', 'progress', 'filename', 'error')}
            if result['error'] and 'suitable extractor' in result['error']:
                result['code'] = 'unsupported'
            # Error texts can quote folders of the computer, including the Windows user name
            if result['error'] and LOCAL_PATH_RE.search(result['error']):
                result['error'] = None
            # yt-dlp reports success when a limit made it skip the video
            if result['status'] == 'completed' and not result['filename']:
                result['status'] = 'error'
            if result['status'] == 'completed':
                result['file'] = f'/file/{job_id}/{self.jobs[job_id]}'
            return jsonify(success=True, job=result)

        @api.post('/api/jobs/<job_id>/cancel')
        def cancel(job_id):
            if self.owners.get(job_id) != g.device_id:
                return jsonify(success=False, code='unknown_job'), 404
            self.cancel_job(job_id)
            return jsonify(success=True)

        @api.get('/file/<job_id>/<token>')
        def save_file(job_id, token):
            # A plain link, so no Authorization header: the unguessable token is the permission
            expected = self.jobs.get(job_id)
            if not expected or not hmac.compare_digest(token.encode(), expected.encode()):
                abort(404)
            job = self.get_job(job_id) or {}
            if job.get('status') != 'completed' or not job.get('filename'):
                abort(404)
            path = Path(job.get('dest_folder', '')) / Path(job['filename']).name
            if not path.is_file() or self.files_dir.resolve() not in path.resolve().parents:
                abort(404)
            return send_file(path, as_attachment=True, download_name=path.name)

        return api
