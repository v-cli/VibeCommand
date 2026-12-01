"""Native VC packages. Run from the repo root; no dependency on the family checkout."""
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import zipfile

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / 'src/commands'))
import managed_install as vc

DIST = Path('dist')


def package_info():
    m = json.loads(subprocess.check_output(['cargo', 'metadata', '--locked', '--no-deps', '--format-version', '1']))
    return next(p for p in m['packages'] if p['name'] == 'vibecommand')


def base_version():
    return re.search(r'(?m)^name = "vibecommand"\nversion = "([^"]+)"$', Path('Cargo.toml').read_text())[1]


def versions(base, ref):
    vc.precedence(base)
    if ref == 'refs/heads/main':
        prefix = base.split('+')[0]
        return [prefix + ('.' if '-' in prefix else '-') + f'pilot.{i}' for i in (1, 2)]
    vc.need(ref == 'refs/tags/v' + base, 'expected main rehearsal or tag matching Cargo version')
    return [base]


def fixture_versions(path, original, new):
    # Only substitute the CLI package version, never core or dependency versions.
    block = rb'(name = "vibecommand"\r?\nversion = ")' + re.escape(original.encode()) + rb'(")'
    result, count = re.subn(block, lambda m: m[1] + new.encode() + m[2], path.read_bytes())
    vc.need(count == 1, 'cannot identify VibeCommand version in ' + str(path))
    path.write_bytes(result)


def build(ref, target):
    info = package_info()
    vc.need(vc.host() == target and {x['name'] for x in info['targets'] if x['kind'] == ['bin']} == set(vc.BINS), 'wrong native target or entry points')
    base = info['version']
    DIST.mkdir(exist_ok=True)
    output = Path('target/release')
    output.mkdir(parents=True, exist_ok=True)
    subprocess.run(['rustc', '--edition=2021', '-O', '-C', 'strip=symbols', 'scripts/release/launcher.rs', '-o', str(output / vc.launcher(target))], check=True)
    for v in versions(base, ref):
        originals = {p: p.read_bytes() for p in map(Path, ('Cargo.toml', 'Cargo.lock'))}
        try:
            if v != base:
                for p in originals:
                    fixture_versions(p, base, v)
            subprocess.run(['cargo', 'build', '--locked', '--release', '--bins'], check=True)
            vc.smoke(output.resolve(), v, target)
            with zipfile.ZipFile(DIST / vc.filename(v, target), 'x', zipfile.ZIP_DEFLATED) as z:
                for name in vc.files(target):
                    source = Path(name) if name in ('README.md', 'LICENSE') else output / name
                    z.write(vc.plain(source), name)
        finally:
            if v != base:
                for p, data in originals.items():
                    p.write_bytes(data)


def inventory(ref, commit):
    vs = versions(base_version(), ref)
    vc.need(set(p.name for p in DIST.iterdir()) == {vc.filename(v, t) for v in vs for t in vc.TARGETS}, 'incomplete/unexpected release matrix')
    for v in vs:
        assets = {}
        for target in vc.TARGETS:
            name = vc.filename(v, target)
            path = DIST / name
            assets[target] = dict(file=name, bins=vc.bins(target), bytes=path.stat().st_size, sha256=vc.digest(path))
        m = dict(schema=1, product='vibecommand', version=v, ref=ref, commit=commit, assets=assets)
        (DIST / f'vc-{v}.json').write_bytes((json.dumps(m, indent=2) + '\n').encode())


if __name__ == '__main__':
    if sys.argv[1] == 'build':
        build(os.environ['GITHUB_REF'], sys.argv[2])
    elif sys.argv[1] == 'inventory':
        inventory(os.environ['GITHUB_REF'], subprocess.check_output(['git', 'rev-parse', 'HEAD'], text=True).strip())
    else:
        raise SystemExit('expected build TARGET or inventory')
