"""Exercise the online transaction without a public release or a test hook in the CLI."""
import hashlib
import io
import json
from pathlib import Path
import subprocess
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch
from urllib.request import Request
import zipfile

from package import vc


class Response(io.BytesIO):
    status = 200

    def __init__(self, body):
        super().__init__(body)
        self.headers = {'Content-Length': str(len(body))}


class OnlineTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.base = Path(tmp.name).resolve()
        self.target = vc.host()
        self.v = '1.0.1'
        self.sha = 'b' * 40
        self.name = vc.filename(self.v, self.target)
        self.manifest = 'vc-1.0.1.json'
        self.tag_obj = 'a' * 40
        self.args = SimpleNamespace(action='install', root=self.base / 'owned', bundle=self.base, version='1.0.0', commit='0'*40, rehearsal=False, running=None)
        initial = self.base / 'initial.zip'
        with zipfile.ZipFile(initial, 'w') as z:
            for name in vc.files(self.target):
                z.writestr(name, b'fixture')
        self.mock(vc, 'smoke')  # Native smoke and real Sigstore checks are covered by release.yml.
        with patch.object(vc, 'checked_archive', return_value=initial):
            vc.apply(self.args)
        self.args.action, self.args.version, self.args.bundle, self.args.commit = 'online', self.v, None, None
        self.args.running = self.args.root / 'versions' / '1.0.0' / vc.bins(self.target)[0]
        payload = initial.read_bytes()
        asset = dict(file=self.name, bytes=len(payload), bins=vc.bins(self.target), sha256=hashlib.sha256(payload).hexdigest())
        m = dict(schema=1, product='vibecommand', version=self.v, commit=self.sha, ref='refs/tags/v1.0.1', assets={t: asset for t in vc.TARGETS})
        self.release = dict(tag_name='v1.0.1', draft=False, prerelease=False, target_commitish='main',
                            assets=[dict(name=n, state='uploaded', browser_download_url='http://untrusted.invalid/') for n in (self.manifest, 'provenance.json', self.name)])
        api = f'https://api.github.com/repos/{vc.REPO}'
        self.prefix = f'https://github.com/{vc.REPO}/releases/download/v1.0.1/'
        self.ref = {'ref':'refs/tags/v1.0.1', 'object':{'type':'tag', 'sha':self.tag_obj}}
        self.urls = {api+'/releases/tags/v1.0.1': self.release, api+'/git/ref/tags/v1.0.1': self.ref,
                     api+'/git/tags/'+self.tag_obj: {'sha':self.tag_obj, 'object':{'type':'commit','sha':self.sha}},
                     self.prefix+self.manifest: m, self.prefix+'provenance.json': b'attestation', self.prefix+self.name: payload}
        self.calls = []
        self.mock(vc, 'build_opener').return_value.open.side_effect = self.get
        self.mock(vc, 'trusted_gh').return_value = 'gh'
        self.verifier = self.mock(vc.subprocess, 'run')

    def mock(self, obj, name):
        p = patch.object(obj, name)
        self.addCleanup(p.stop)
        return p.start()

    def get(self, req, timeout):
        self.assertFalse(req.has_header('Authorization'))
        self.calls.append(req.full_url)
        if req.full_url == self.prefix + self.name:
            self.assertEqual(self.verifier.call_count, 1, 'must verify manifest before fetching ZIP')
        body = self.urls[req.full_url]  # Any noncanonical URL fails the test.
        return Response(body if isinstance(body, bytes) else json.dumps(body).encode())

    def test_auto_upgrade_and_rollback(self):
        vc.apply(self.args)
        cmd = self.verifier.call_args.args[0]
        self.assertEqual(cmd[cmd.index('--source-ref')+1], 'refs/tags/v1.0.1')
        self.assertEqual(cmd[cmd.index('--source-digest')+1], self.sha)
        self.assertEqual(vc.active(self.args.root), ['1.0.1','1.0.0'])
        self.args.action, self.args.running = 'rollback', None
        vc.apply(self.args)
        self.assertEqual(vc.active(self.args.root), ['1.0.0'])

    def test_notice_verification_only_requests_signed_metadata(self):
        with tempfile.TemporaryDirectory() as tmp:
            vc.checked_manifest(None, Path(tmp), self.v, self.sha, False, self.target, self.prefix, verify_timeout=10)
            self.assertEqual(self.calls, [self.prefix+self.manifest, self.prefix+'provenance.json'])
            self.assertEqual(self.verifier.call_args.kwargs['timeout'], 10)
            self.assertIn('refs/tags/v1.0.1', self.verifier.call_args.args[0])
            self.assertEqual(vc.active(self.args.root), ['1.0.0'])

    def test_invalid_signature_never_fetches_archive(self):
        self.verifier.side_effect = subprocess.CalledProcessError(1, ['gh'])
        with self.assertRaises(subprocess.CalledProcessError):
            vc.apply(self.args)
        self.assertNotIn(self.prefix+self.name, self.calls)
        self.assertEqual(vc.active(self.args.root), ['1.0.0'])

    def test_tamper_and_stale_executable_leave_current_active(self):
        data = self.urls[self.prefix+self.name]
        self.urls[self.prefix+self.name] = b'X' + data[1:]
        with self.assertRaisesRegex(ValueError, 'digest mismatch'):
            vc.apply(self.args)
        self.calls.clear()
        self.args.running = self.base / 'vc'
        with self.assertRaisesRegex(ValueError, 'currently active'):
            vc.apply(self.args)
        self.assertFalse(self.calls)
        self.assertEqual(vc.active(self.args.root), ['1.0.0'])

    def test_rehearsal_and_release_eligibility(self):
        self.args.rehearsal = True
        with self.assertRaises(ValueError):
            vc.apply(self.args)
        self.assertFalse(self.calls)
        self.args.rehearsal = False
        for key in ['draft', 'prerelease']:
            self.release[key] = True
            with self.assertRaises(ValueError):
                vc.apply(self.args)
            self.release[key] = False
        self.release['assets'].pop()
        with self.assertRaisesRegex(ValueError, 'missing/ambiguous'):
            vc.apply(self.args)
        self.assertFalse(self.verifier.called)

    def test_lightweight_tag_and_wrong_ref(self):
        self.ref['object'] = {'type':'commit','sha':self.sha}
        self.assertEqual(vc.official_release(self.v, '1.0.0', self.target), (self.sha, self.prefix))
        self.ref['ref'] = 'refs/heads/main'
        with self.assertRaisesRegex(ValueError, 'incorrect tag ref'):
            vc.official_release(self.v, '1.0.0', self.target)

    def test_redirect_policy(self):
        handler = vc.AssetRedirect()
        for start, end in [(self.prefix, 'http://release-assets.githubusercontent.com/a'),
                           (self.prefix, 'https://github.com.example/a'),
                           (self.prefix, 'https://evil@objects.githubusercontent.com/a'),
                           ('https://api.github.com/x', 'https://release-assets.githubusercontent.com/x')]:
            with self.assertRaises(ValueError):
                handler.redirect_request(Request(start), None, 302, '', {}, end)
        dst = 'https://release-assets.githubusercontent.com/asset'
        self.assertEqual(handler.redirect_request(Request(self.prefix), None, 302, '', {}, dst).full_url, dst)


if __name__ == '__main__':
    unittest.main()
