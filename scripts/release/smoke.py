"""Exercise the signed bundle on its native runner; do not trust a verifier from the download."""
import os
import shutil
from pathlib import Path
import subprocess
import sys
import tempfile
from unittest.mock import patch
from urllib.parse import urlsplit

import package
from package import vc


def run(cmd, ok=True):
    result = subprocess.run(list(map(str, cmd)), capture_output=True, text=True, timeout=150)
    if (result.returncode == 0) != ok:
        raise RuntimeError(f'{cmd[:4]}: unexpected status {result.returncode}\n{result.stdout}\n{result.stderr}')
    return result


def exercise(src, ref, sha):
    target = vc.host()
    old, *rest = package.versions(package.base_version(), ref)
    pilot = ['--rehearsal'] if rest else []
    manager = Path(vc.__file__).resolve()
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp).resolve() / 'owned VC'
        cmd = [sys.executable, '-I', manager, 'install', '--root', root, '--bundle', src, '--commit', sha, '--version', old]
        if pilot:
            run(cmd, ok=False)  # a genuine main signature is not a release tag identity
            vc.need(not root.exists(), 'refused install created the root')
        run(cmd + pilot)
        run(cmd + pilot, ok=False)  # cannot overwrite any existing root
        bin_dir = root / 'bin'
        tool = bin_dir / vc.bins(target)[0]
        vc.smoke(bin_dir, old, target)
        if not rest:
            return
        new, = rest
        # Replay only the metadata transport against real signed main artifacts. The
        # production online verifier must reject main and never request the archive.
        metadata = []
        def replay(url, limit, dest, exact=False):
            name = urlsplit(url).path.rsplit('/', 1)[-1]
            metadata.append(name)
            dest.write_bytes(vc.read_small(src / name, limit))
        with tempfile.TemporaryDirectory() as verification, patch.object(vc, 'receive', replay):
            try:
                vc.checked_archive(None, Path(verification), new, sha, False, target,
                                   f'https://github.com/{vc.REPO}/releases/download/v{new}/')
            except subprocess.CalledProcessError:
                pass
            else:
                raise AssertionError('online verifier accepted rehearsal signature')
        vc.need(metadata == [f'vc-{new}.json', 'provenance.json'], 'ZIP requested before verification')
        upgrade = [tool, 'update', '--from', src, '--commit', sha, '--to', new, '--yes', *pilot]
        rollback = [tool, 'update', '--rollback', '--yes', *pilot]
        run(rollback, ok=False)
        run(upgrade[:-1], ok=False)  # rehearsal receipt refuses release policy
        # Change one byte without changing size. Preserve the workflow's input artifact.
        with tempfile.TemporaryDirectory() as bad:
            bad = Path(bad)
            for name in ('provenance.json', f'vc-{new}.json', vc.filename(new, target)):
                shutil.copyfile(src / name, bad / name)
            with (bad / vc.filename(new, target)).open('r+b') as f:
                f.write(b'X')
            attempt = list(upgrade)
            attempt[attempt.index('--from') + 1] = bad
            err = run(attempt, ok=False)
            vc.need('archive digest mismatch' in err.stderr, 'bad candidate failed for unexpected reason: ' + err.stderr)
        vc.smoke(bin_dir, old, target)
        run(upgrade)
        vc.smoke(bin_dir, new, target)
        run(upgrade, ok=False)  # same version
        run(rollback)
        vc.smoke(bin_dir, old, target)
        vc.need(vc.active(root) == [old], 'rollback did not restore old generation')
        # A manually copied vc must not modify any managed installation or the copy itself.
        unmanaged = Path(tmp) / vc.bins(target)[0]
        shutil.copy2(root / 'versions' / old / unmanaged.name, unmanaged)
        before = vc.digest(unmanaged)
        output = run([unmanaged, *upgrade[1:]], ok=False)
        vc.need('not a managed VC installation' in output.stderr and vc.digest(unmanaged) == before, 'unknown install not refused')
    print('Verified all seven installed entry points for ' + target)


if __name__ == '__main__':
    exercise(Path('dist').resolve(), os.environ['GITHUB_REF'], subprocess.check_output(['git', 'rev-parse', 'HEAD'], text=True).strip())
