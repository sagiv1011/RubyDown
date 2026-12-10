"""Automated tests for RubyDown.

Run from the project root:  python -m unittest discover -s tests -v

Everything runs headless in a temporary profile: no window, no tray icon, no global
hotkey and no registry writes. Download tests use media generated locally with FFmpeg
and served from 127.0.0.1, and are skipped when yt-dlp or FFmpeg are not installed.
"""
import ctypes
import functools
import hashlib
import http.server
import json
import os
import shutil
import subprocess
import sys
import tempfile
import threading
import time
import unittest
from pathlib import Path
from unittest import mock

NO_WINDOW = subprocess.CREATE_NO_WINDOW if os.name == 'nt' else 0
if os.name == 'nt':
    # Below-normal priority, inherited by yt-dlp and FFmpeg, so tests stay out of the way
    ctypes.windll.kernel32.SetPriorityClass(ctypes.c_void_p(-1), 0x4000)

PROFILE = Path(tempfile.mkdtemp(prefix='rubydown-test-'))
for var in ('APPDATA', 'LOCALAPPDATA', 'USERPROFILE', 'HOME'):
    os.environ[var] = str(PROFILE / var.lower())
    Path(os.environ[var]).mkdir()

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'src'))
import app as rd  # noqa: E402

HAS_TOOLS = bool(shutil.which('yt-dlp') and shutil.which('ffmpeg') and shutil.which('ffprobe'))


def tearDownModule():
    shutil.rmtree(PROFILE, ignore_errors=True)


class UrlTests(unittest.TestCase):
    def test_accepts_web_addresses(self):
        self.assertEqual(rd.normalize_url(' https://youtu.be/abc '), 'https://youtu.be/abc')
        self.assertEqual(rd.normalize_url('www.youtube.com/watch?v=1'), 'https://www.youtube.com/watch?v=1')
        self.assertEqual(rd.normalize_url('youtube.com/watch?v=1'), 'https://youtube.com/watch?v=1')

    def test_rejects_options_and_other_schemes(self):
        for bad in ('--exec=calc.exe', '-U', '--config-location=x.y', 'file:///C:/Windows/win.ini',
                    'ftp://example.com/a', 'javascript:alert(1)', 'https://a b', '', None, 'hello'):
            self.assertIsNone(rd.normalize_url(bad), bad)


class HelperTests(unittest.TestCase):
    def test_time_parsing(self):
        self.assertEqual(rd.parse_time_to_seconds('00:01:30:50'), 90.5)
        self.assertEqual(rd.parse_time_to_seconds('12.5'), 12.5)
        self.assertIsNone(rd.parse_time_to_seconds(''))

    def test_time_formatting(self):
        self.assertEqual(rd.format_seconds_to_hhmmssms(3661.25), '01:01:01:25')

    def test_version_comparison(self):
        self.assertGreater(rd.parse_version('1.0.10'), rd.parse_version('1.0.9'))
        self.assertFalse(rd.parse_version('1.0.0') > rd.parse_version('1.0.1'))

    def test_unique_name_does_not_overwrite(self):
        with tempfile.TemporaryDirectory() as d:
            (Path(d) / 'clip.mp4').write_bytes(b'x')
            self.assertEqual(rd.get_unique_base_name(Path(d), 'clip'), 'clip (1)')
            self.assertEqual(rd.get_unique_base_name(Path(d), 'a<b>:c?'), 'abc')


class FolderTests(unittest.TestCase):
    def test_user_folders_are_never_renamed(self):
        with tempfile.TemporaryDirectory() as d:
            home = Path(d) / 'someone'
            (home / 'Music').mkdir(parents=True)
            (home / 'Music' / 'song.mp3').write_bytes(b'x')
            (home / 'Images').mkdir()
            rd.ensure_default_subfolders(home, 'he')
            self.assertTrue((home / 'Music' / 'song.mp3').exists())
            self.assertTrue((home / 'Images').exists())
            self.assertTrue((home / 'מוזיקה').exists())

    def test_own_folder_follows_the_language(self):
        with tempfile.TemporaryDirectory() as d:
            base = Path(d) / 'RubyDown'
            (base / 'Music').mkdir(parents=True)
            (base / 'Music' / 'song.mp3').write_bytes(b'x')
            rd.ensure_default_subfolders(base, 'he')
            self.assertTrue((base / 'מוזיקה' / 'song.mp3').exists())
            self.assertFalse((base / 'Music').exists())


class DependencyInstallTests(unittest.TestCase):
    def test_successful_winget_install_skips_manual_download(self):
        missing = {'yt_dlp': {'found': False}, 'ffmpeg': {'found': True}}
        present = {'yt_dlp': {'found': True}, 'ffmpeg': {'found': True}}
        with mock.patch.object(rd, 'get_engine_status', side_effect=[missing, present, present]), \
             mock.patch.object(rd.shutil, 'which', return_value='winget'), \
             mock.patch.object(rd, 'try_winget_install', return_value=True), \
             mock.patch.object(rd, 'download_file_with_progress') as download:
            rd.auto_install_missing_dependencies()
        download.assert_not_called()
        self.assertIsNone(rd.DEPENDENCY_STATE['error'])
        self.assertEqual(rd.DEPENDENCY_STATE['percent'], 100)


class ApiTests(unittest.TestCase):
    def setUp(self):
        self.client = rd.app.test_client()

    def test_page_and_assets_load(self):
        for path in ('/', '/static/js/app.js', '/static/js/i18n.js', '/static/css/style.css',
                     '/static/img/logo.png', '/app_icon.ico'):
            with self.client.get(path) as response:
                self.assertEqual(response.status_code, 200, path)

    def test_other_websites_are_blocked(self):
        evil = {'Origin': 'https://evil.example'}
        for path in ('/api/exit-app', '/api/select-folder', '/api/download', '/api/config'):
            self.assertEqual(self.client.post(path, headers=evil).status_code, 403, path)
        self.assertEqual(self.client.get('/api/config', headers={'Sec-Fetch-Site': 'cross-site'}).status_code, 403)
        self.assertEqual(self.client.get('/', headers={'Host': 'evil.example'}).status_code, 403)

    def test_same_origin_is_allowed(self):
        response = self.client.get('/api/config', headers={'Origin': 'http://localhost'})
        self.assertEqual(response.status_code, 200)

    def test_show_window_needs_post(self):
        self.assertEqual(self.client.get('/api/show-window').status_code, 405)

    def test_malicious_url_never_reaches_yt_dlp(self):
        with mock.patch.object(rd.subprocess, 'run') as run, mock.patch.object(rd.subprocess, 'Popen') as popen, \
             mock.patch.object(rd, 'get_engine_status', return_value={'yt_dlp': {'found': True}}):
            for path in ('/api/inspect', '/api/download', '/api/stream-preview'):
                response = self.client.post(path, json={'url': '--exec=calc.exe'})
                self.assertEqual(response.status_code, 400, path)
        run.assert_not_called()
        popen.assert_not_called()

    def test_stream_preview_route_exists(self):
        self.assertEqual(self.client.post('/api/stream-preview', json={}).status_code, 400)

    def test_bad_trim_range_is_refused(self):
        for start, end in (('00:00:10:00', '00:00:05:00'), ('abc:def', '00:00:05:00')):
            response = self.client.post('/api/download', json={
                'url': 'https://example.com/v', 'trim_enabled': True, 'start_time': start, 'end_time': end})
            self.assertEqual(response.status_code, 400, (start, end))

    def test_unknown_job(self):
        self.assertEqual(self.client.get('/api/progress/nope').status_code, 404)

    def test_settings_are_saved(self):
        target = PROFILE / 'chosen'
        with mock.patch.object(rd, 'set_windows_autostart'), mock.patch('hotkey.HotkeyManager.update'):
            response = self.client.post('/api/config', json={'language': 'en', 'default_download_dir': str(target)})
        self.assertEqual(response.status_code, 200)
        self.assertEqual(rd.load_config()['language'], 'en')
        self.assertTrue((target / 'Video').is_dir())

    def test_history_hides_partial_files(self):
        base = PROFILE / 'history'
        base.mkdir()
        (base / 'done.mp4').write_bytes(b'x')
        (base / 'half.mp4.part').write_bytes(b'x')
        with mock.patch.dict(rd.CURRENT_CONFIG, {'default_download_dir': str(base)}):
            names = [f['name'] for f in self.client.get('/api/downloads/history').get_json()['files']]
        self.assertEqual(names, ['done.mp4'])


class YouTubeLimitTests(unittest.TestCase):
    """When YouTube asks for a sign-in after too many requests. No network."""
    BOT = "ERROR: [youtube] x: Sign in to confirm you're not a bot."

    def job(self, params):
        with mock.patch.object(rd.threading, 'Thread'):
            job_id = rd.create_job(params)
        rd.run_download_job(job_id, params)
        return rd.get_job(job_id)

    def test_reads_the_video_id(self):
        for url in ('https://www.youtube.com/watch?v=abcdefghijk&t=3', 'https://youtu.be/abcdefghijk?si=1',
                    'https://m.youtube.com/shorts/abcdefghijk'):
            self.assertEqual(rd.youtube_video_id(url), 'abcdefghijk', url)
        for url in ('https://example.com/watch?v=abcdefghijk', 'https://notyoutube.com/watch?v=abcdefghijk',
                    'https://www.youtube.com/watch?v=../../x', 'https://www.youtube.com/'):
            self.assertIsNone(rd.youtube_video_id(url), url)

    def test_a_refused_download_is_tried_once_with_other_players(self):
        commands = []

        def popen(cmd, **kwargs):
            commands.append(cmd)
            return mock.Mock(stdout=[self.BOT], returncode=1)

        with mock.patch.object(rd.subprocess, 'Popen', side_effect=popen):
            job = self.job({'url': 'https://youtu.be/abcdefghijk', 'media_type': 'video',
                            'custom_dir': str(PROFILE)})
        self.assertEqual(len(commands), 2)
        self.assertNotIn(rd.FALLBACK_PLAYER_ARGS[1], commands[0])
        self.assertIn(rd.FALLBACK_PLAYER_ARGS[1], commands[1])
        self.assertEqual(job['status'], 'error')
        self.assertNotIn('Sign in', job['error'])  # a readable message

    def test_saves_the_picture_even_when_yt_dlp_is_refused(self):
        folder = PROFILE / 'thumbs'
        folder.mkdir(exist_ok=True)
        refused = mock.Mock(returncode=1, stdout='', stderr=self.BOT)
        missing = mock.Mock(status_code=404)
        found = mock.Mock(status_code=200, content=b'jpeg-bytes')
        get_pictures = mock.patch.object(rd.requests, 'get', side_effect=[missing, found])
        with mock.patch.object(rd.subprocess, 'run', return_value=refused), get_pictures as get:
            job = self.job({'url': 'https://youtu.be/abcdefghijk', 'media_type': 'image',
                            'custom_dir': str(folder), 'phone_compatible': True})
        self.assertEqual(job['status'], 'completed', job['error'])
        self.assertEqual((folder / job['filename']).read_bytes(), b'jpeg-bytes')
        self.assertTrue(get.call_args[0][0].startswith('https://i.ytimg.com/vi/abcdefghijk/'))

    def test_tells_the_phone_when_only_a_low_quality_is_offered(self):
        info = {'title': 't', 'duration': 5, 'formats': [{'height': 360, 'width': 640, 'vcodec': 'avc1'}]}
        refused = mock.Mock(returncode=1, stdout='', stderr=self.BOT)
        answered = mock.Mock(returncode=0, stdout=json.dumps(info), stderr='')
        with mock.patch.object(rd.subprocess, 'run', side_effect=[refused, answered]):
            self.assertTrue(rd.inspect_for_phone('https://youtu.be/abcdefghijk')['limited'])
        with mock.patch.object(rd.subprocess, 'run', return_value=answered):
            self.assertFalse(rd.inspect_for_phone('https://youtu.be/abcdefghijk')['limited'])


class UpdateTests(unittest.TestCase):
    """In-app update. The network, the installer and quitting are all faked."""

    PAYLOAD = b'fake installer'

    def release(self, tag='v99.0.0', url=None, digest=None):
        return {'tag_name': tag, 'html_url': 'https://example.invalid', 'assets': [{
            'name': rd.INSTALLER_NAME,
            'browser_download_url': url or rd.UPDATE_DOWNLOAD_PREFIX + f'{tag}/{rd.INSTALLER_NAME}',
            'digest': digest or 'sha256:' + hashlib.sha256(self.PAYLOAD).hexdigest(),
            'size': len(self.PAYLOAD)}]}

    def run_update(self, release):
        response = mock.MagicMock()
        response.__enter__.return_value = response
        response.iter_content.return_value = [self.PAYLOAD]
        rd.UPDATE_STATE.update(status='downloading', percent=0, error=None)
        with mock.patch.object(rd, 'fetch_latest_release', return_value=release), \
             mock.patch.object(rd.requests, 'get', return_value=response), \
             mock.patch.object(rd, 'launch_installer') as launch, \
             mock.patch.object(rd, 'quit_app') as quit_app, \
             mock.patch.object(rd.time, 'sleep'):
            rd.install_update()
        return launch, quit_app

    def tearDown(self):
        rd.UPDATE_STATE.update(status='idle', percent=0, error=None)

    def test_verified_installer_is_run_and_app_quits(self):
        launch, quit_app = self.run_update(self.release())
        launch.assert_called_once()
        installer = launch.call_args.args[0]
        self.assertEqual(installer.read_bytes(), self.PAYLOAD)
        quit_app.assert_called_once()
        shutil.rmtree(installer.parent)

    def test_damaged_download_is_never_run(self):
        launch, quit_app = self.run_update(self.release(digest='sha256:' + '0' * 64))
        launch.assert_not_called()
        quit_app.assert_not_called()
        self.assertEqual(rd.UPDATE_STATE['status'], 'error')

    def test_installer_from_elsewhere_is_ignored(self):
        launch, _ = self.run_update(self.release(url='https://evil.example/RubyDown-Setup.exe'))
        launch.assert_not_called()
        self.assertEqual(rd.UPDATE_STATE['status'], 'error')

    def test_same_or_older_version_is_not_installed(self):
        for tag in ('v' + rd.APP_VERSION, 'v0.9.0'):
            launch, _ = self.run_update(self.release(tag=tag))
            launch.assert_not_called()

    def test_source_checkout_does_not_self_update(self):
        self.assertEqual(rd.app.test_client().post('/api/update/install').status_code, 400)

    def test_no_update_while_a_download_is_running(self):
        with mock.patch.object(rd.sys, 'frozen', True, create=True), \
             mock.patch.dict(rd.JOBS, {'x': {'status': 'downloading'}}):
            self.assertEqual(rd.app.test_client().post('/api/update/install').status_code, 409)


class WhatsNewTests(unittest.TestCase):
    def setUp(self):
        self.client = rd.app.test_client()

    def shown(self):
        return self.client.get('/api/config').get_json()['show_whats_new']

    def test_shown_once_after_an_update(self):
        config = rd.load_config()
        config.pop('last_seen_version', None)  # settings written by an older version
        rd.save_config(config)
        self.assertTrue(self.shown())
        self.assertEqual(self.client.post('/api/whats-new/seen').status_code, 200)
        self.assertFalse(self.shown())

    def test_not_shown_on_a_fresh_install(self):
        rd.CONFIG_FILE.unlink(missing_ok=True)
        self.assertFalse(self.shown())


class SlowHandler(http.server.SimpleHTTPRequestHandler):
    def log_message(self, format, *args):
        pass

    def copyfile(self, source, outputfile):
        try:
            if 'slow' not in self.path:
                return super().copyfile(source, outputfile)
            while chunk := source.read(2048):
                outputfile.write(chunk)
                time.sleep(0.5)
        except OSError:
            pass  # the client hung up, which is what a cancelled download does


def ffmpeg(*args):
    subprocess.run(['ffmpeg', '-y', '-loglevel', 'error', *args], check=True, creationflags=NO_WINDOW)


def duration_of(path):
    out = subprocess.run(['ffprobe', '-v', 'error', '-show_entries', 'format=duration', '-of', 'csv=p=0', str(path)],
                         capture_output=True, text=True, check=True, creationflags=NO_WINDOW)
    return float(out.stdout)


@unittest.skipUnless(HAS_TOOLS, 'yt-dlp and FFmpeg are required')
class DownloadTests(unittest.TestCase):
    """Real downloads through yt-dlp and FFmpeg, from a local web server."""

    @classmethod
    def setUpClass(cls):
        cls.site = PROFILE / 'site'
        cls.site.mkdir()
        ffmpeg('-f', 'lavfi', '-i', 'testsrc=size=320x240:rate=25', '-f', 'lavfi', '-i', 'sine=frequency=440',
               '-t', '6', '-c:v', 'libx264', '-preset', 'ultrafast', '-pix_fmt', 'yuv420p', '-c:a', 'aac',
               '-movflags', '+faststart', str(cls.site / 'sample.mp4'))
        ffmpeg('-f', 'lavfi', '-i', 'testsrc=size=64x64', '-frames:v', '1', str(cls.site / 'picture.png'))
        shutil.copy(cls.site / 'sample.mp4', cls.site / 'slow.mp4')
        handler = functools.partial(SlowHandler, directory=str(cls.site))
        cls.server = http.server.ThreadingHTTPServer(('127.0.0.1', 0), handler)
        threading.Thread(target=cls.server.serve_forever, daemon=True).start()
        cls.base = f'http://127.0.0.1:{cls.server.server_port}'

    @classmethod
    def tearDownClass(cls):
        cls.server.shutdown()
        cls.server.server_close()

    def setUp(self):
        self.client = rd.app.test_client()
        self.dest = Path(tempfile.mkdtemp(dir=PROFILE))

    def download(self, file, **params):
        body = {'url': f'{self.base}/{file}', 'custom_dir': str(self.dest), 'title': 'test', **params}
        response = self.client.post('/api/download', json=body)
        self.assertEqual(response.status_code, 200, response.get_json())
        return response.get_json()['job_id']

    def wait(self, job_id, timeout=90):
        end = time.time() + timeout
        while time.time() < end:
            job = self.client.get(f'/api/progress/{job_id}').get_json()['job']
            if job['status'] in ('completed', 'error', 'cancelled'):
                return job
            time.sleep(0.2)
        self.fail('download did not finish')

    def assert_saved(self, job, name):
        self.assertEqual(job['status'], 'completed', job.get('error'))
        self.assertEqual(job['filename'], name)
        self.assertTrue((self.dest / name).stat().st_size > 0)

    def test_inspect(self):
        data = self.client.post('/api/inspect', json={'url': f'{self.base}/sample.mp4'}).get_json()
        self.assertTrue(data['success'], data)
        self.assertEqual(data['title'], 'sample')

    def test_inspect_image(self):
        data = self.client.post('/api/inspect', json={'url': f'{self.base}/picture.png'}).get_json()
        self.assertTrue(data['is_image'], data)

    def test_video(self):
        self.assert_saved(self.wait(self.download('sample.mp4', media_type='video')), 'test.mp4')

    def test_second_download_gets_a_new_name(self):
        self.wait(self.download('sample.mp4'))
        self.assert_saved(self.wait(self.download('sample.mp4')), 'test (1).mp4')

    def test_audio_formats(self):
        for quality, name in (('mp3_320', 'a.mp3'), ('wav', 'b.wav'), ('flac', 'c.flac'), ('m4a', 'd.m4a')):
            job = self.wait(self.download('sample.mp4', media_type='audio', quality=quality,
                                          custom_filename=name[0]))
            self.assert_saved(job, name)

    def test_trim(self):
        job = self.wait(self.download('sample.mp4', trim_enabled=True,
                                      start_time='00:00:01:00', end_time='00:00:03:00'))
        self.assert_saved(job, 'test.mp4')
        self.assertAlmostEqual(duration_of(self.dest / 'test.mp4'), 2.0, delta=0.4)

    def test_hebrew_and_percent_in_name(self):
        job = self.wait(self.download('sample.mp4', custom_filename='שיר 100% %(id)s'))
        self.assert_saved(job, 'שיר 100% %(id)s.mp4')

    def test_image(self):
        # a direct image keeps the name from its link unless the user typed one
        self.assert_saved(self.wait(self.download('picture.png', media_type='image')), 'picture.png')
        self.assert_saved(self.wait(self.download('picture.png', media_type='image', custom_filename='mine')),
                          'mine.png')

    def test_missing_file_reports_an_error(self):
        job = self.wait(self.download('nothing.mp4'))
        self.assertEqual(job['status'], 'error')
        self.assertTrue(job['error'])

    def test_cancel(self):
        job_id = self.download('slow.mp4')
        end = time.time() + 30
        while time.time() < end and 'proc' not in rd.JOBS[job_id]:
            time.sleep(0.1)
        time.sleep(1)
        self.client.post('/api/cancel-download', json={'job_id': job_id})
        self.assertEqual(self.wait(job_id)['status'], 'cancelled')
        rd.JOBS[job_id]['proc'].wait(timeout=10)


if __name__ == '__main__':
    unittest.main()
