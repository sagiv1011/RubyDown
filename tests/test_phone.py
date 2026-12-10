"""Tests for phone access (src/phone.py). No network and no tunnel: only the phone API."""
import base64
import json
import shutil
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

from cryptography.hazmat.primitives import hashes
from cryptography.hazmat.primitives.asymmetric import ec
from cryptography.hazmat.primitives.asymmetric.utils import encode_dss_signature
from cryptography.hazmat.primitives.ciphers.aead import AESGCM

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'src'))
import phone  # noqa: E402


class PhoneApiTests(unittest.TestCase):
    def setUp(self):
        self.root = Path(tempfile.mkdtemp(prefix='rubydown-phone-test-'))
        self.addCleanup(shutil.rmtree, self.root, ignore_errors=True)
        (self.root / 'data').mkdir()
        self.jobs = {}
        self.cancelled = []
        self.service = phone.PhoneService(
            self.root / 'data', self.root / 'bin', self.start_job, self.jobs.get,
            self.cancelled.append, '9.9.9', self.inspect)
        self.client = self.service.api.test_client()
        self.phone = 'a' * 43
        self.connect(self.phone)
        patcher = mock.patch.object(phone, 'is_public_url', return_value=True)
        patcher.start()
        self.addCleanup(patcher.stop)

    def inspect(self, url):
        if 'broken' in url:
            raise ValueError('No suitable extractor found for URL')
        return {'title': 'Clip', 'duration': 60, 'heights': [2160, 1080], 'has_video': True}

    def start_job(self, params):
        job_id = f'job{len(self.jobs)}'
        self.jobs[job_id] = {'status': 'downloading', 'progress': 10, 'filename': '',
                             'error': None, 'dest_folder': '', 'params': params}
        return job_id

    def auth(self, secret=None):
        return {'Authorization': 'Bearer ' + phone.api_token(self.service.key),
                phone.DEVICE_HEADER: secret or self.phone}

    def connect(self, secret, name='Android'):
        self.service.open_pairing()
        self.assertEqual(self.service.connect_phone(secret, self.service.pair_code, name), 'approved')

    def ask(self, secret, code=None, name='iPhone'):
        body = {'name': name, **({'code': code} if code else {})}
        return self.client.post('/api/pair', json=body, headers=self.auth(secret)).get_json()['status']

    def wrong_code(self):
        return f'{(int(self.service.pair_code) + 1) % 1000000:06d}'

    def download(self, secret=None, **data):
        data.setdefault('url', 'https://example.com/v')
        return self.client.post('/api/download', json=data, headers=self.auth(secret))

    def finish(self, job_id, name='clip.mp4', content=b'video-bytes'):
        folder = Path(self.jobs[job_id]['params']['custom_dir'])
        (folder / name).write_bytes(content)
        self.jobs[job_id].update(status='completed', filename=name, dest_folder=str(folder))

    def test_the_link_alone_is_not_enough(self):
        stranger = self.auth('s' * 43)
        for response in (self.client.post('/api/download', json={'url': 'https://a.com'}, headers=stranger),
                         self.client.post('/api/inspect', json={'url': 'https://a.com'}, headers=stranger),
                         self.client.get('/api/jobs/job0', headers=stranger),
                         self.client.post('/api/jobs/job0/cancel', json={}, headers=stranger)):
            self.assertEqual((response.status_code, response.get_json()['code']), (403, 'not_approved'))
        self.assertFalse(self.client.get('/api/ping', headers=stranger).get_json()['approved'])
        self.assertEqual(self.jobs, {})

    def test_the_code_works_only_while_the_settings_are_open(self):
        self.service.open_pairing()
        code = self.service.pair_code
        self.service.pairing_until = 0
        self.assertEqual(self.ask('b' * 43, code), 'closed')
        self.assertEqual(self.download('b' * 43).status_code, 403)

    def test_typing_the_code_connects_the_phone(self):
        self.service.open_pairing()
        self.assertEqual(self.ask('b' * 43), 'code_needed')
        self.service._settings['enabled'] = True
        code = self.service.status()['pair_code']
        self.assertRegex(code, r'^\d{6}$')
        self.assertEqual(self.ask('b' * 43, self.wrong_code()), 'wrong')
        self.assertEqual(self.download('b' * 43).status_code, 403)
        self.assertEqual(self.ask('b' * 43, code), 'approved')
        self.assertEqual(self.download('b' * 43).status_code, 200)
        self.assertEqual([d['name'] for d in self.service.status()['devices']], ['Android', 'iPhone'])
        self.assertNotIn('hash', self.service.status()['devices'][0])

    def test_the_code_is_shown_only_after_a_phone_scanned(self):
        self.service._settings['enabled'] = True
        self.service.open_pairing()
        self.assertEqual(self.service.status()['pair_code'], '')
        self.assertEqual(self.ask('b' * 43), 'code_needed')
        self.assertEqual(self.service.status()['pair_code'], self.service.pair_code)
        self.service.phone_waiting_until = 0  # the phone was closed
        self.assertEqual(self.service.status()['pair_code'], '')

    def test_the_code_is_hidden_again_once_it_was_used(self):
        self.service._settings['enabled'] = True
        self.service.open_pairing()
        self.assertEqual(self.ask('b' * 43), 'code_needed')
        self.assertEqual(self.ask('b' * 43, self.service.pair_code), 'approved')
        self.assertEqual(self.service.status()['pair_code'], '')

    def test_a_code_works_only_once(self):
        self.service.open_pairing()
        code = self.service.pair_code
        self.assertEqual(self.ask('b' * 43, code), 'approved')
        self.assertEqual(self.ask('c' * 43, code), 'wrong')

    def test_guessing_the_code_is_stopped(self):
        self.service.open_pairing()
        first = self.service.pair_code
        results = [self.ask('b' * 43, self.wrong_code()) for _ in range(phone.MAX_CODE_TRIES)]
        self.assertEqual(results, ['wrong'] * (phone.MAX_CODE_TRIES - 1) + ['wait'])
        self.assertNotEqual(self.service.pair_code, first)
        # even the right code has to wait, whichever phone sends it
        self.assertEqual(self.ask('c' * 43, self.service.pair_code), 'wait')
        self.service.paused_until = 0
        self.assertEqual(self.ask('c' * 43, self.service.pair_code), 'approved')

    def test_renaming_a_phone(self):
        device_id = self.service._settings['devices'][0]['id']
        self.service.rename_device(device_id, '  הטלפון של דנה \u202e ')
        self.assertEqual(self.service._settings['devices'][0]['name'], 'הטלפון של דנה')
        self.service.rename_device(device_id, '   ')
        self.assertEqual(self.service._settings['devices'][0]['name'], 'הטלפון של דנה')

    def test_cleans_the_phone_name(self):
        self.service.open_pairing()
        self.ask('b' * 43, self.service.pair_code, name='x\u202e\n' + 'y' * 100)
        self.assertEqual(self.service._settings['devices'][1]['name'], 'x' + 'y' * 39)

    def test_rejects_a_bad_phone_secret(self):
        self.service.open_pairing()
        response = self.client.post('/api/pair', json={}, headers=self.auth('short'))
        self.assertEqual(response.status_code, 400)

    def test_disconnecting_one_phone(self):
        self.connect('b' * 43)
        job_id = self.download().get_json()['job_id']
        self.finish(job_id)
        link = self.client.get(f'/api/jobs/{job_id}', headers=self.auth()).get_json()['job']['file']
        self.service.remove_device(self.service._settings['devices'][0]['id'])
        self.assertEqual(self.download().status_code, 403)
        self.assertEqual(self.client.get(link).status_code, 404)
        self.assertEqual(self.download('b' * 43).status_code, 200)

    def test_a_phone_sees_only_its_own_downloads(self):
        self.connect('b' * 43)
        job_id = self.download().get_json()['job_id']
        other = self.auth('b' * 43)
        self.assertEqual(self.client.get(f'/api/jobs/{job_id}', headers=other).status_code, 404)
        self.assertEqual(self.client.post(f'/api/jobs/{job_id}/cancel', json={}, headers=other).status_code, 404)
        self.assertEqual(self.cancelled, [])

    def test_approved_phones_survive_restart(self):
        again = phone.PhoneService(self.root / 'data', self.root / 'bin', None, None, None, '1')
        self.assertTrue(again.device_for(self.phone))
        self.assertNotIn(self.phone, (self.root / 'data' / 'phone.json').read_text())

    def test_off_by_default_and_no_link(self):
        status = self.service.status()
        self.assertFalse(status['enabled'])
        self.assertNotIn('link', status)

    def test_api_needs_the_key(self):
        self.assertEqual(self.client.get('/api/ping').status_code, 401)
        self.assertEqual(self.client.get('/api/ping', headers={'Authorization': 'Bearer x'}).status_code, 401)
        self.assertEqual(self.client.post('/api/download', json={'url': 'https://a.com'}).status_code, 401)
        self.assertEqual(self.client.get('/api/ping', headers=self.auth()).status_code, 200)
        self.assertEqual(self.jobs, {})

    def test_desktop_routes_do_not_exist_here(self):
        for path in ('/', '/api/config', '/api/exit-app', '/api/open-folder', '/static/js/app.js'):
            self.assertEqual(self.client.get(path, headers=self.auth()).status_code, 404, path)

    def test_only_our_page_may_call_from_a_browser(self):
        response = self.client.options('/api/download', headers={'Origin': 'https://evil.example'})
        self.assertEqual(response.status_code, 204)
        self.assertEqual(response.headers['Access-Control-Allow-Origin'], phone.PHONE_PAGE_ORIGIN)

    def test_new_code_disconnects_the_old_phone(self):
        old = self.auth()
        job_id = self.download().get_json()['job_id']
        self.finish(job_id)
        link = self.client.get(f'/api/jobs/{job_id}', headers=old).get_json()['job']['file']
        self.service.new_code()
        self.assertEqual(self.client.get('/api/ping', headers=old).status_code, 401)
        self.assertEqual(self.client.get(link).status_code, 404)
        self.assertEqual(self.download().status_code, 403)  # even with the new link

    def test_download_only_passes_safe_settings(self):
        response = self.download(quality='--exec', media_type='program',
                                 custom_dir='C:\\Windows', custom_filename='x')
        self.assertEqual(response.status_code, 200)
        params = self.jobs['job0']['params']
        self.assertEqual((params['media_type'], params['quality']), ('video', 'best'))
        self.assertNotIn('trim_enabled', params)
        self.assertEqual(Path(params['custom_dir']).parent, self.service.files_dir)
        self.assertNotIn('custom_filename', params)

    def test_new_code_stops_downloads_and_deletes_files(self):
        job_id = self.download().get_json()['job_id']
        self.assertTrue(any(self.service.files_dir.iterdir()))
        self.service.new_code()
        self.assertEqual(self.cancelled, [job_id])
        self.assertFalse(self.service.files_dir.exists())

    def test_turning_off_stops_downloads(self):
        job_id = self.download().get_json()['job_id']
        self.service.set_enabled(False)
        self.assertEqual(self.cancelled, [job_id])

    def test_stops_downloads_that_run_too_long(self):
        job_id = self.download().get_json()['job_id']
        self.service.housekeeping()
        self.assertEqual(self.cancelled, [])
        folder = self.service.started[job_id][1]
        self.service.started[job_id] = (0, folder)
        self.service.housekeeping()
        self.assertEqual(self.cancelled, [job_id])

    def test_keeps_the_folder_of_a_running_download(self):
        job_id = self.download().get_json()['job_id']
        folder = self.service.started[job_id][1]
        with mock.patch.object(phone, 'KEEP_FILES_SECONDS', -1):
            self.service.remove_old_files()
            self.assertTrue(folder.exists())
            self.jobs[job_id]['status'] = 'completed'
            self.service.remove_old_files()
        self.assertFalse(folder.exists())

    def test_hides_computer_paths_in_errors(self):
        job_id = self.download().get_json()['job_id']
        self.jobs[job_id].update(status='error', error='cannot write C:\\Users\\someone\\file')
        job = self.client.get(f'/api/jobs/{job_id}', headers=self.auth()).get_json()['job']
        self.assertIsNone(job['error'])

    def test_explains_an_unsupported_site(self):
        job_id = self.download().get_json()['job_id']
        self.jobs[job_id].update(status='error', error='No suitable extractor found for URL')
        job = self.client.get(f'/api/jobs/{job_id}', headers=self.auth()).get_json()['job']
        self.assertEqual(job['code'], 'unsupported')

    def test_a_skipped_video_is_not_reported_as_ready(self):
        job_id = self.download().get_json()['job_id']
        self.jobs[job_id].update(status='completed', filename='')
        job = self.client.get(f'/api/jobs/{job_id}', headers=self.auth()).get_json()['job']
        self.assertEqual(job['status'], 'error')

    def test_checking_a_link(self):
        post = lambda url: self.client.post('/api/inspect', json={'url': url}, headers=self.auth())
        self.assertEqual(post('https://example.com/v').get_json()['info']['heights'], [2160, 1080])
        self.assertEqual(post('https://example.com/broken').get_json()['code'], 'unsupported')
        self.assertEqual(post('file:///c:/x').status_code, 400)
        self.assertEqual(self.client.post('/api/inspect', json={'url': 'https://a.com'}).status_code, 401)

    def test_passes_the_chosen_quality(self):
        self.download(quality='2160')
        self.download(media_type='image', quality='2160', start=1, end=5)
        self.assertEqual(self.jobs['job0']['params']['quality'], '2160')
        image = self.jobs['job1']['params']
        self.assertEqual((image['media_type'], image['quality']), ('image', 'best'))
        self.assertNotIn('trim_enabled', image)

    def test_cuts_a_section(self):
        self.assertEqual(self.download(start=90, end=95.5).status_code, 200)
        params = self.jobs['job0']['params']
        self.assertEqual((params['trim_enabled'], params['start_time'], params['end_time']),
                         (True, '90.00', '95.50'))

    def test_rejects_impossible_times(self):
        for times in ({'start': 5, 'end': 5}, {'start': -1}, {'end': '10'}, {'start': True}, {'end': 10 ** 9}):
            self.assertEqual(self.download(**times).status_code, 400, times)
        self.assertEqual(self.jobs, {})

    def test_rejects_bad_addresses(self):
        for url in ('', 'file:///c:/x', '--exec=calc', 'https://a.com/ x', 'ftp://a.com'):
            self.assertEqual(self.download(url=url).status_code, 400, url)
        self.assertEqual(self.jobs, {})

    def test_limits_parallel_downloads(self):
        self.assertEqual(self.download().status_code, 200)
        self.assertEqual(self.download().status_code, 200)
        self.assertEqual(self.download().status_code, 429)

    def test_saves_the_finished_file(self):
        job_id = self.download().get_json()['job_id']
        self.finish(job_id, name='שיר.mp3')
        job = self.client.get(f'/api/jobs/{job_id}', headers=self.auth()).get_json()['job']
        self.assertNotIn('dest_folder', job)  # no computer paths on the phone
        response = self.client.get(job['file'])
        self.assertEqual(response.data, b'video-bytes')
        self.assertIn('attachment', response.headers['Content-Disposition'])
        response.close()
        self.assertEqual(self.client.get(f'/file/{job_id}/wrong').status_code, 404)

    def test_never_serves_files_outside_the_phone_folder(self):
        job_id = self.download().get_json()['job_id']
        secret = self.root / 'secret.txt'
        secret.write_text('x')
        self.jobs[job_id].update(status='completed', filename='secret.txt', dest_folder=str(self.root))
        self.assertEqual(self.client.get(f'/file/{job_id}/{self.service.jobs[job_id]}').status_code, 404)

    def test_cannot_see_downloads_started_on_the_computer(self):
        self.jobs['desktop-job'] = {'status': 'completed'}
        self.assertEqual(self.client.get('/api/jobs/desktop-job', headers=self.auth()).status_code, 404)
        self.client.post('/api/jobs/desktop-job/cancel', json={}, headers=self.auth())
        self.assertEqual(self.cancelled, [])

    def test_key_survives_restart(self):
        self.service._save_settings()
        again = phone.PhoneService(self.root / 'data', self.root / 'bin', None, None, None, '1')
        self.assertEqual(again.key, self.service.key)

    def test_published_address_is_sealed(self):
        signing_key = phone.load_signing_key(self.service._settings['sign_key'])
        sealed = phone.seal_address(self.service.key, signing_key, 'https://abc.trycloudflare.com')
        raw = base64.urlsafe_b64decode(sealed + '=' * (-len(sealed) % 4))
        self.assertNotIn(b'trycloudflare', raw)
        plain = AESGCM(phone.derive(self.service.key, 'encrypt')).decrypt(raw[:12], raw[12:], None)
        self.assertEqual(json.loads(plain)['url'], 'https://abc.trycloudflare.com')

    def test_published_address_is_signed_by_this_computer(self):
        self.service._settings['enabled'] = True
        link_part = self.service.status()['link'].split('#')[1]
        key_text, public_text = link_part.split('.')
        self.assertEqual((len(key_text), len(public_text)), (43, 87))
        public = ec.EllipticCurvePublicKey.from_encoded_point(
            ec.SECP256R1(), base64.urlsafe_b64decode(public_text + '='))
        signing_key = phone.load_signing_key(self.service._settings['sign_key'])
        sealed = phone.seal_address(self.service.key, signing_key, 'https://abc.trycloudflare.com')
        raw = base64.urlsafe_b64decode(sealed + '=' * (-len(sealed) % 4))
        found = json.loads(AESGCM(phone.derive(self.service.key, 'encrypt')).decrypt(raw[:12], raw[12:], None))
        sig = base64.urlsafe_b64decode(found['sig'] + '==')
        der = encode_dss_signature(int.from_bytes(sig[:32], 'big'), int.from_bytes(sig[32:], 'big'))
        public.verify(der, f"rubydown:address:{found['url']}:{found['ts']}".encode(), ec.ECDSA(hashes.SHA256()))
        # the private half is nowhere in the link
        self.assertNotIn(self.service._settings['sign_key'], self.service.status()['link'])

    def test_new_code_changes_the_signing_key(self):
        before = self.service._settings['sign_key']
        self.service.new_code()
        self.assertNotEqual(self.service._settings['sign_key'], before)
        self.assertEqual(self.service._settings['devices'], [])

    def test_signing_key_is_added_to_old_settings(self):
        settings = self.root / 'data' / 'phone.json'
        data = json.loads(settings.read_text())
        del data['sign_key']
        settings.write_text(json.dumps(data))
        first = phone.PhoneService(self.root / 'data', self.root / 'bin', None, None, None, '1')
        again = phone.PhoneService(self.root / 'data', self.root / 'bin', None, None, None, '1')
        self.assertEqual(first._settings['sign_key'], again._settings['sign_key'])

    def test_a_removed_phone_needs_the_code_again(self):
        self.service.open_pairing()
        self.service.remove_device(self.service._settings['devices'][0]['id'])
        self.assertEqual(self.ask(self.phone), 'code_needed')

    def test_rejects_a_damaged_tunnel_download(self):
        asset = {'name': phone.CLOUDFLARED_ASSET, 'digest': 'sha256:' + '0' * 64,
                 'browser_download_url': phone.CLOUDFLARED_PREFIX + 'x/' + phone.CLOUDFLARED_ASSET}
        release = mock.Mock(json=lambda: {'assets': [asset]})
        body = mock.MagicMock()
        body.__enter__.return_value.iter_content.return_value = [b'bad']
        with mock.patch.object(phone.shutil, 'which', return_value=None), \
                mock.patch.object(phone.requests, 'get', side_effect=[release, body]):
            with self.assertRaises(RuntimeError):
                self.service.ensure_cloudflared()
        self.assertFalse((self.root / 'bin' / 'cloudflared.exe').exists())


class PublicAddressTests(unittest.TestCase):
    def test_blocks_the_home_network(self):
        for url in ('http://127.0.0.1:5000/', 'http://localhost/', 'http://192.168.1.1/',
                    'http://10.0.0.5/', 'http://[::1]/'):
            self.assertFalse(phone.is_public_url(url), url)

    def test_blocks_addresses_that_two_libraries_read_differently(self):
        self.assertFalse(phone.is_public_url('http://127.0.0.1:5000\\@8.8.8.8/api/phone/status'))
        self.assertFalse(phone.is_public_url('http://user@8.8.8.8/'))

    def test_allows_public_addresses(self):
        self.assertTrue(phone.is_public_url('https://8.8.8.8/'))


if __name__ == '__main__':
    unittest.main()
