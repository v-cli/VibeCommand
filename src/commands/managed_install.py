"""VC portable installer. Use a trusted copy, trusted Python 3.9+/gh, and a private local install root."""
import argparse
from contextlib import contextmanager
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import shutil
import stat
import subprocess
import sys
import tempfile
import time
from http.client import HTTPException
from urllib.parse import quote, urlsplit
from urllib.request import HTTPRedirectHandler, Request, build_opener
import zipfile

BINS = ('vc', 'vibecommand', 'va', 'vibeagent', 'vcli', 'vibecli', 'v-cli')
TARGETS = ('x86_64-unknown-linux-gnu', 'x86_64-pc-windows-msvc')
LIMIT = 192 * 1024 * 1024
REPO = 'v-cli/VibeCommand'


def need(ok, msg):
    if not ok:
        raise ValueError(msg)


def precedence(s):
    num = r'(0|[1-9][0-9]*)'
    ids = r'[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*'
    m = re.fullmatch(rf'{num}\.{num}\.{num}(?:-({ids}))?(?:\+{ids})?', s)
    need(m and len(s) <= 128, 'invalid SemVer')
    pre = m[4].split('.') if m[4] else []
    need(all(not (x.isdigit() and len(x) > 1 and x.startswith('0')) for x in pre), 'invalid prerelease')
    return (*map(int, m.groups()[:3]), not pre, tuple((0, int(x)) if x.isdigit() else (1, x) for x in pre))


def host():
    need(platform.machine().lower() in ('amd64', 'x86_64'), 'unsupported CPU')
    if sys.platform == 'win32':
        return TARGETS[1]
    need(sys.platform.startswith('linux') and platform.libc_ver()[0] == 'glibc', 'expected GNU/Linux or Windows x64')
    return TARGETS[0]


def bins(target):
    return [b + ('.exe' if target == TARGETS[1] else '') for b in BINS]


def launcher(target):
    return 'vc-launcher' + ('.exe' if target == TARGETS[1] else '')


def files(target):
    return [*bins(target), launcher(target), 'LICENSE', 'README.md']


def filename(v, target):
    return f'vc-{v}-{target}.zip'


def plain(path, directory=False):
    info = path.lstat()
    need(not (getattr(info, 'st_file_attributes', 0) & 0x400) and
         (stat.S_ISDIR if directory else stat.S_ISREG)(info.st_mode), f'unexpected file type: {path}')
    return path


def digest(path):
    h = hashlib.sha256()
    with plain(path).open('rb') as f:
        for chunk in iter(lambda: f.read(1024 * 1024), b''):
            h.update(chunk)
    return h.hexdigest()


def read_small(path, limit=65536):
    with plain(path).open('rb') as f:
        data = f.read(limit + 1)
    need(len(data) <= limit, 'oversized metadata')
    return data


def trusted_gh():
    # Never resolve a program from the archive, working directory or a relative PATH entry.
    name = 'gh.exe' if os.name == 'nt' else 'gh'
    for directory in os.get_exec_path():
        d = Path(directory)
        if d.is_absolute() and d.resolve() != Path.cwd().resolve():
            candidate = d / name
            if candidate.is_file() and os.access(candidate, os.X_OK):
                return str(candidate.resolve())
    raise ValueError('trusted gh not found on absolute PATH')


class AssetRedirect(HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        dest = urlsplit(newurl)
        need(urlsplit(req.full_url).hostname == 'github.com' and dest.scheme == 'https'
             and dest.netloc in ('release-assets.githubusercontent.com', 'objects.githubusercontent.com'),
             'unexpected release redirect')
        return super().redirect_request(req, fp, code, msg, headers, newurl)


# Set only in the short-lived, metadata-only notice subprocess.
NOTICE_DEADLINE = None


def remaining(seconds):
    if NOTICE_DEADLINE is None:
        return seconds
    left = NOTICE_DEADLINE - time.monotonic()
    need(left > 0, 'notice verification timed out')
    return min(left, seconds)


def receive(url, limit, dest=None, exact=False):
    # Only callers constructing fixed GitHub URLs use this transport. No PAT, cookies,
    # GH_HOST, credential helpers, custom source URLs or redirects from the API.
    req = Request(url, headers={'User-Agent': 'vibecommand-updater', 'Accept-Encoding': 'identity'})
    deadline = time.monotonic() + remaining(120)
    with build_opener(AssetRedirect()).open(req, timeout=remaining(10)) as resp:
        need(resp.status == 200, 'unexpected HTTP response')
        length = resp.headers.get('Content-Length')
        if length is not None:
            need(0 <= int(length) <= limit and (not exact or int(length) == limit), 'wrong response size')
        def blocks():
            total = 0
            while True:
                need(time.monotonic() < deadline, 'release download timed out')
                block = resp.read1(min(128 * 1024, limit - total + 1))
                if not block:
                    need(not exact or total == limit, 'incomplete release asset')
                    break
                total += len(block)
                need(total <= limit, 'oversized release asset')
                yield block
        if dest is None:
            return json.loads(b''.join(blocks()))
        with dest.open('xb') as out:
            for block in blocks():
                out.write(block)


def official_release(v, current, target):
    need(precedence(v) > precedence(current), 'not a newer version')
    api = f'https://api.github.com/repos/{REPO}'
    tag = 'v' + v
    encoded = quote(tag, safe='')
    release = receive(f'{api}/releases/tags/{encoded}', 2 * 1024 * 1024)
    need(release['tag_name'] == tag and release['draft'] is False and type(release['prerelease']) is bool,
         'not a published official release')
    need('-' in current.split('+')[0] or (not release['prerelease'] and '-' not in v.split('+')[0]),
         'stable install refuses prerelease upgrade')
    wanted = [f'vc-{v}.json', 'provenance.json', filename(v, target)]
    for name in wanted:
        matches = [a for a in release['assets'] if a['name'] == name]
        need(len(matches) == 1 and matches[0]['state'] == 'uploaded', f'missing/ambiguous official asset: {name}')
    # target_commitish may be a mutable branch name. Resolve the actual Git ref and
    # peel annotated tags by object SHA. Do not follow URLs supplied by the release.
    ref = receive(f'{api}/git/ref/tags/{encoded}', 65536)
    need(ref['ref'] == 'refs/tags/' + tag, 'incorrect tag ref')
    obj = ref['object']
    for _ in range(8):
        sha = obj['sha']
        need(isinstance(sha, str) and re.fullmatch('[0-9a-f]{40}', sha), 'invalid Git object id')
        if obj['type'] == 'commit':
            return sha, f'https://github.com/{REPO}/releases/download/{encoded}/'
        need(obj['type'] == 'tag', 'tag does not point to a commit')
        tagged = receive(f'{api}/git/tags/{sha}', 65536)
        need(tagged['sha'] == sha, 'wrong tag object')
        obj = tagged['object']
    raise ValueError('too many nested annotated tags')


def checked_manifest(src, tmp, v, sha, rehearsal, target, online_base=None, verify_timeout=90):
    precedence(v)
    need(re.fullmatch('[0-9a-f]{40}', sha), 'expected independent full commit SHA')
    ref = 'refs/heads/main' if rehearsal else 'refs/tags/v' + v
    manifest = tmp / f'vc-{v}.json'
    bundle = tmp / 'provenance.json'
    for path, limit in ((manifest, 65536), (bundle, 1024 * 1024)):
        if online_base:
            need(not rehearsal, 'online install cannot use a rehearsal signature')
            receive(online_base + quote(path.name, safe=''), limit, path)
        else:
            path.write_bytes(read_small(src / path.name, limit))
    subprocess.run([trusted_gh(), 'attestation', 'verify', str(manifest), '--bundle', str(bundle),
                    '--hostname', 'github.com', '--repo', REPO, '--cert-identity',
                    f'https://github.com/{REPO}/.github/workflows/release.yml@{ref}', '--source-ref', ref,
                    '--source-digest', sha, '--deny-self-hosted-runners', '--cert-oidc-issuer',
                    'https://token.actions.githubusercontent.com', '--predicate-type', 'https://slsa.dev/provenance/v1'],
                   cwd=tmp, check=True, timeout=remaining(verify_timeout))
    m = json.loads(manifest.read_bytes())
    need(m['schema'] == 1 and m['product'] == 'vibecommand' and m['commit'] == sha and m['version'] == v
         and m['ref'] == ref and set(m['assets']) == set(TARGETS), 'wrong signed manifest')
    entry = m['assets'][target]
    name = filename(v, target)
    need(entry['file'] == name and entry['bins'] == bins(target) and type(entry['bytes']) is int
         and 0 < entry['bytes'] <= LIMIT and re.fullmatch('[0-9a-f]{64}', entry['sha256']), 'wrong asset')
    return entry


def checked_archive(src, tmp, v, sha, rehearsal, target, online_base=None):
    entry = checked_manifest(src, tmp, v, sha, rehearsal, target, online_base)
    name = entry['file']
    # Snapshot the input: hash and extract the same private copy.
    archive = tmp / name
    if online_base:
        receive(online_base + quote(name, safe=''), entry['bytes'], archive, exact=True)
    else:
        with plain(src / name).open('rb') as source, archive.open('xb') as out:
            remaining = entry['bytes']
            while remaining:
                block = source.read(min(remaining, 1024 * 1024))
                need(block, 'truncated archive')
                out.write(block)
                remaining -= len(block)
            need(not source.read(1), 'oversized archive')
    need(digest(archive) == entry['sha256'], 'archive digest mismatch')
    return archive


def extract(archive, dest, target):
    with zipfile.ZipFile(archive) as z:
        need(sorted(z.namelist()) == sorted(files(target)), 'unexpected or duplicate archive entries')
        need(sum(item.file_size for item in z.infolist()) <= LIMIT, 'expanded archive too large')
        for item in z.infolist():
            need(stat.S_IFMT(item.external_attr >> 16) in (0, stat.S_IFREG), 'links are not allowed')
            path = dest / item.filename
            with z.open(item) as source, path.open('xb') as out:
                shutil.copyfileobj(source, out)
            if item.filename not in ('README.md', 'LICENSE'):
                path.chmod(0o755)


def smoke(directory, v, target):
    for name in bins(target):
        result = subprocess.check_output([str(directory / name), '--version'], cwd=directory, timeout=15, text=True)
        need(result.split()[-1:] == [v], f'version check failed: {name}')


def hashes(directory, names):
    return {name: digest(directory / name) for name in names}


def receipt(root, target, rehearsal):
    r = json.loads(read_small(root / 'receipt.json'))
    need(r == dict(schema=1, product='vibecommand', root=str(root), target=target, rehearsal=rehearsal,
                   launchers=hashes(plain(root / 'bin', True), bins(target))), 'not this managed VC installation')
    plain(root / 'versions', True)


def generation(root, v, target):
    precedence(v)
    directory = plain(root / 'versions' / v, True)
    h = hashes(directory, files(target))
    need(h == json.loads(read_small(directory / 'hashes.json')), 'installed generation has changed')
    return h


def active(root):
    lines = read_small(root / 'active', 512).decode('ascii').splitlines()
    need(1 <= len(lines) <= 2, 'invalid active generation record')
    for v in lines:
        precedence(v)
    return lines


def switch(root, versions):
    # A single rename commits all seven entries; a busy Windows file fails closed.
    with tempfile.NamedTemporaryFile(dir=root, delete=False) as f:
        path = Path(f.name)
        try:
            f.write(('\n'.join(versions) + '\n').encode('ascii'))
            f.flush()
            os.fsync(f.fileno())
        finally:
            f.close()
    try:
        os.replace(path, root / 'active')
    finally:
        path.unlink(missing_ok=True)


@contextmanager
def locked(root):
    with plain(root / 'update.lock').open('r+b') as f:
        if os.name == 'nt':
            import msvcrt
            msvcrt.locking(f.fileno(), msvcrt.LK_NBLCK, 1)
        else:
            import fcntl
            fcntl.flock(f, fcntl.LOCK_EX | fcntl.LOCK_NB)
        yield  # close releases lock, including after process exit


def apply(args):
    root = args.root
    target = host()
    need(root.is_absolute() and root.resolve() == root and root.parent.is_dir(), 'choose an absolute physical root under an existing private directory')
    new = args.action == 'install'
    if new:
        need(not root.exists(), 'install requires a NEW directory; refusing to overwrite')
    else:
        plain(root, True)
        if os.name != 'nt':
            info = root.stat()
            need(info.st_uid == os.geteuid() and info.st_mode & 0o077 == 0, 'managed root must be private and owned by this user')
        receipt(root, target, args.rehearsal)  # No writes before checking ownership.
    with tempfile.TemporaryDirectory() as tmp:
        base = None
        sha = args.commit
        if args.action == 'online':
            need(not args.rehearsal and args.running, 'online upgrade requires an active release installation')
            current = active(root)[0]
            need(args.running.parent == root / 'versions' / current and args.running.name in bins(target)[:2],
                 'not the currently active managed VC executable')
            sha, base = official_release(args.version, current, target)
        archive = None if args.action == 'rollback' else checked_archive(args.bundle, Path(tmp), args.version, sha, args.rehearsal, target, base)
        if new:
            root.mkdir(mode=0o700)  # exclusive, no existing install takeover
            (root / 'update.lock').write_bytes(b'0')
            (root / 'versions').mkdir()
        with locked(root):
            old = [] if new else active(root)
            if old:
                receipt(root, target, args.rehearsal)
                generation(root, old[0], target)
                if args.running:
                    need(args.running.parent == root / 'versions' / old[0] and args.running.name in bins(target)[:2], 'not the currently active managed VC executable')
            if args.action == 'rollback':
                need(len(old) == 2, 'no previous generation')
                generation(root, old[1], target)
                smoke(root / 'versions' / old[1], old[1], target)
                switch(root, [old[1]])
                return
            v = args.version
            if old:
                need(precedence(v) > precedence(old[0]), 'upgrade requires a strictly newer version')
                need('-' in old[0].split('+')[0] or '-' not in v.split('+')[0], 'stable install refuses prerelease upgrade')
            versions = root / 'versions'
            dest = versions / v
            with tempfile.TemporaryDirectory(dir=versions) as staging:
                # Rename only the payload subdirectory so TemporaryDirectory can clean up safely.
                stage = Path(staging) / 'payload'
                stage.mkdir()
                extract(archive, stage, target)
                h = hashes(stage, files(target))
                smoke(stage, v, target)
                if dest.exists():
                    need(generation(root, v, target) == h, 'different files already exist for this version')
                else:
                    (stage / 'hashes.json').write_text(json.dumps(h))
                    stage.rename(dest)
            if new:
                directory = root / 'bin'
                directory.mkdir()
                for name in bins(target):
                    shutil.copy2(dest / launcher(target), directory / name)
                r = dict(schema=1, product='vibecommand', root=str(root), target=target, rehearsal=args.rehearsal,
                         launchers=hashes(directory, bins(target)))
                (root / 'receipt.json').write_text(json.dumps(r))
            switch(root, [v] + old[:1])


def main():
    global NOTICE_DEADLINE
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('action', choices=('install', 'upgrade', 'rollback', 'online', 'verify-notice'))
    p.add_argument('--root', required=True, type=Path)
    p.add_argument('--current', help=argparse.SUPPRESS)
    p.add_argument('--bundle', type=Path)
    p.add_argument('--version')
    p.add_argument('--commit')
    p.add_argument('--rehearsal', action='store_true')
    p.add_argument('--running', type=Path, help=argparse.SUPPRESS)
    p.add_argument('--yes', action='store_true', help=argparse.SUPPRESS)
    args = p.parse_args()
    if args.action == 'online' and (not args.yes or not args.version or not args.running or args.rehearsal or args.bundle or args.commit):
        p.error('online requires --yes, version and running executable; custom bundles/commits and rehearsals are forbidden')
    if args.action in ('install', 'upgrade') and not (args.version and args.commit and args.bundle):
        p.error('install/upgrade require --bundle, --version and --commit')
    try:
        if args.action == 'verify-notice':
            # The caller supplies a private disposable metadata directory, never an install root.
            NOTICE_DEADLINE = time.monotonic() + 20
            target = host()
            sha, base = official_release(args.version, args.current, target)
            checked_manifest(None, args.root, args.version, sha, False, target, base, verify_timeout=10)
            return
        apply(args)
    except (OSError, ValueError, KeyError, TypeError, HTTPException, zipfile.BadZipFile, subprocess.SubprocessError) as err:
        p.exit(1, f'VC {args.action} refused: {err}\n')
    print(f'VC {args.action} complete: {args.root}')


if __name__ == '__main__':
    main()
