"""Install a public VC release and exercise the real official online upgrade."""
import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

from package import vc


def smoke(base, base_commit, next_version, next_commit):
    target = vc.host()
    sha, url = vc.official_release(base, '0.0.0-0', target)
    assert sha == base_commit
    if next_version is not None:
        sha, _ = vc.official_release(next_version, base, target)
        assert sha == next_commit
    env = dict(os.environ, VCLI_NO_UPDATE_CHECK='1')
    env.pop('VC_UPDATE_MANIFEST_URL', None)
    with tempfile.TemporaryDirectory(prefix='vc official ') as tmp:
        tmp = Path(tmp).resolve()
        work, bundle, root = (tmp / p for p in ('project', 'bundle', 'installed'))
        work.mkdir()
        bundle.mkdir()
        marker = work / 'VERSION'
        marker.write_bytes(b'unchanged')
        vc.checked_archive(None, bundle, base, base_commit, False, target, url)

        def command(exe, *args, overrides=None):
            p = subprocess.run([str(exe), *map(str, args)], cwd=work, env=overrides or env,
                               capture_output=True, encoding='utf-8', timeout=300)
            assert p.returncode == 0 and not p.stderr, (p.returncode, p.stdout, p.stderr)
            return p.stdout

        subprocess.run([sys.executable, '-I', Path(vc.__file__).resolve(), 'install', '--root', root,
                        '--bundle', bundle, '--version', base, '--commit', base_commit],
                       cwd=work, env=env, timeout=300, check=True)
        bins = vc.bins(target)
        launchers = root / 'bin'
        tool = launchers / bins[0]
        alias = launchers / bins[1]
        original_hashes = vc.hashes(launchers, bins)
        start = (root / 'active').read_bytes()

        def update(exe, *flags, overrides=None):
            row = json.loads(command(exe, 'update', '--json', *flags, overrides=overrides))
            assert row['ok'], row
            return row['data']

        vc.smoke(launchers, base, target)
        if next_version is not None:
            result = update(tool, '--check')
            assert result['status'] == 'updateAvailable' and result['latest'] == next_version, result
            assert (root / 'active').read_bytes() == start
            result = update(tool, '--yes')
            assert result['status'] == 'upgraded' and result['installed'], result
            vc.smoke(launchers, next_version, target)
        active = (root / 'active').read_bytes()
        result = update(alias, '--yes')
        assert result['status'] == 'upToDate' and not result['installed'], result
        assert (root / 'active').read_bytes() == active
        if next_version is not None:
            python = Path(sys.executable).resolve()
            path = python.parent
            if os.name != 'nt':
                path = tmp / 'python-only'
                path.mkdir()
                (path / 'python3').symlink_to(python)
            offline = dict(env, PATH=str(path))
            offline.pop('GH_TOKEN', None)
            offline.pop('GITHUB_TOKEN', None)
            assert not shutil.which('gh', path=offline['PATH'])
            assert update(alias, '--rollback', '--yes', overrides=offline)['status'] == 'rolledBack'
            vc.smoke(launchers, base, target)
            assert (root / 'active').read_bytes() == start
        assert vc.hashes(launchers, bins) == original_hashes
        assert list(work.iterdir()) == [marker] and marker.read_bytes() == b'unchanged'
    print(f'{target}: {base}' + (f' -> {next_version} -> {base}' if next_version else ' baseline accepted'))


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--base', required=True)
    parser.add_argument('--base-commit', required=True)
    parser.add_argument('--next')
    parser.add_argument('--next-commit')
    args = parser.parse_args()
    if bool(args.next) != bool(args.next_commit):
        parser.error('--next and --next-commit must be supplied together')
    smoke(args.base, args.base_commit, args.next, args.next_commit)
