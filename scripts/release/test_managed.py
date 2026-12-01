import json
from pathlib import Path
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch
import zipfile

from package import vc, versions


class ManagedTests(unittest.TestCase):
    def test_semver_and_tag_policy(self):
        self.assertLess(vc.precedence('1.0.0-alpha.2'), vc.precedence('1.0.0-alpha.10'))
        self.assertLess(vc.precedence('1.0.0-rc'), vc.precedence('1.0.0'))
        self.assertEqual(vc.precedence('1.0.0+other'), vc.precedence('1.0.0'))
        for bad in ('../x', '01.0.0', '1.0.0-01', '1.0.0-'):
            with self.assertRaises(ValueError):
                vc.precedence(bad)
        self.assertEqual(versions('1.0.0', 'refs/tags/v1.0.0'), ['1.0.0'])
        with self.assertRaises(ValueError):
            versions('1.0.0', 'refs/tags/v1.0.1')

    def test_extract_refuses_unknown_entries_before_writing(self):
        with tempfile.TemporaryDirectory() as tmp:
            d = Path(tmp)
            archive = d / 'bad.zip'
            with zipfile.ZipFile(archive, 'w') as z:
                for name in [*vc.files(vc.host()), '../unknown']:
                    z.writestr(name, b'fixture')
            (d / 'stage').mkdir()
            with self.assertRaisesRegex(ValueError, 'entries'):
                vc.extract(archive, d / 'stage', vc.host())
            self.assertEqual(list((d / 'stage').iterdir()), [])

    def test_failed_switch_receipt_and_lock(self):
        # Isolate filesystem transactions here. Actual signatures and native binaries
        # are exercised (without mocks) by the release workflow on both platforms.
        with tempfile.TemporaryDirectory() as tmp:
            d = Path(tmp).resolve()
            root = d / 'owned'
            target = vc.host()
            archive = d / 'fixture.zip'
            with zipfile.ZipFile(archive, 'w') as z:
                for name in vc.files(target):
                    z.writestr(name, b'fixture')
            args = SimpleNamespace(action='install', version='1.0.0', root=root, bundle=d,
                                   commit='a'*40, rehearsal=True, running=None)
            with patch.object(vc, 'checked_archive', return_value=archive), patch.object(vc, 'smoke'):
                vc.apply(args)
                args.action, args.version = 'upgrade', '1.0.1'
                with patch.object(vc.os, 'replace', side_effect=OSError('busy')), self.assertRaises(OSError):
                    vc.apply(args)
                self.assertEqual(vc.active(root), ['1.0.0'])
                with vc.locked(root), self.assertRaises(OSError):
                    vc.apply(args)
                vc.apply(args)
                self.assertEqual(vc.active(root), ['1.0.1', '1.0.0'])
                args.action = 'rollback'
                (root / 'versions' / '1.0.0' / vc.bins(target)[0]).write_bytes(b'changed')
                with self.assertRaisesRegex(ValueError, 'generation has changed'):
                    vc.apply(args)
                self.assertEqual(vc.active(root)[0], '1.0.1')
                receipt = json.loads((root / 'receipt.json').read_text())
                receipt['root'] = str(d)
                (root / 'receipt.json').write_text(json.dumps(receipt))
                with self.assertRaisesRegex(ValueError, 'not this managed'):
                    vc.apply(args)


if __name__ == '__main__':
    unittest.main()
