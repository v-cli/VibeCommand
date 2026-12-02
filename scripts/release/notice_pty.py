"""Linux terminal smoke. All user paths point to a disposable fixture; no installed VC touched."""
import argparse
import errno
import json
import os
from pathlib import Path
import pty
import statistics
import subprocess
import tempfile
import time


def terminal(command, env, pipe_out=False):
    # Give stderr a separate terminal so an accidental stdout notice cannot pass.
    om, os_ = pty.openpty()
    em, es = pty.openpty()
    try:
        run = subprocess.run(command, env=env, cwd=env['HOME'], stdin=os_, stdout=subprocess.PIPE if pipe_out else os_,
                             stderr=es, timeout=5)
        assert run.returncode == 0, command
    finally:
        os.close(os_)
        os.close(es)
    def read(fd):
        with os.fdopen(fd, 'rb', buffering=0) as f:
            buf = bytearray()
            while True:
                try:
                    block = f.read(8192)
                except OSError as e:
                    if e.errno == errno.EIO:
                        break
                    raise
                if not block:
                    break
                buf.extend(block)
            return bytes(buf)
    stdout, stderr = read(om), read(em)
    return run.stdout if pipe_out else stdout, stderr


def main():
    p = argparse.ArgumentParser()
    p.add_argument('bin', type=Path)
    p.add_argument('--offline-netns', action='store_true', help='also exercise cold launches; run in an isolated network namespace')
    args = p.parse_args()
    bins = args.bin.resolve()
    version = subprocess.check_output([bins/'vc', '--version'], text=True).split()[-1]
    with tempfile.TemporaryDirectory() as tmp:
        d = Path(tmp)
        env = dict(HOME=tmp, XDG_CACHE_HOME=str(d/'cache'), XDG_CONFIG_HOME=str(d/'config'), VIBE_LANG='en', PATH='/usr/bin:/bin')
        cache = d/'cache/vibecommand/update-notice-v1'/('preview' if '-' in version else 'stable')
        notice = cache/'verified-v1.json'
        # Machine invocations and an explicit '--help' never create a cache, even on a terminal.
        for cmd in [('vc','--version'), ('vc','--help'), ('va','--help'), ('vcli','--help'), ('vc','capabilities'), ('vc','--json'), ('vc','--non-interactive')]:
            _, err = terminal([bins/cmd[0], *cmd[1:]], env)
            assert not err and not cache.exists(), cmd
        for extra, pipeline in [({'CI':'true'}, False), ({'VCLI_NO_UPDATE_CHECK':'1'}, False), ({'VC_UPDATE_MANIFEST_URL':'http://127.0.0.1:1/private'}, False), ({}, True)]:
            _, err = terminal([bins/'vcli','vc'], env | extra, pipe_out=pipeline)
            assert not err and not cache.exists()
        off = subprocess.check_output([bins/'vc','update','--reminders','off','--json'], env=env)
        assert json.loads(off)['data']['remindersEnabled'] is False
        assert not terminal([bins/'vcli','vc'],env)[1] and not cache.exists()
        subprocess.check_call([bins/'vc','update','--reminders','on'],env=env,stdout=subprocess.DEVNULL)
        if args.offline_netns:
            durations = []
            for _ in range(25):
                start = time.monotonic()
                assert not terminal([bins/'vcli','vc'],env)[1]
                durations.append(time.monotonic()-start)
            assert (cache/'attempt').is_file() and not notice.exists()
            print(f'25 offline terminal launches: first={durations[0]*1000:.1f} ms, median={statistics.median(durations)*1000:.1f} ms, max={max(durations)*1000:.1f} ms')
        cache.mkdir(parents=True, exist_ok=True)
        notice.write_text(json.dumps(dict(checked=int(time.time()),current=version,latest='99.0.0')))
        previous = set(cache.iterdir())
        for name in ['vc','vibecommand','vcli','v-cli','vibecli']:
            out, err = terminal([bins/name],env)
            assert b'99.0.0' not in out and b'original installer' in err and err.count(b'99.0.0') == 1, (name,err)
        for cmd in [('vc','--json'), ('vcli','--version'), ('va','--version'), ('vc','--request-id','fixture')]:
            assert not terminal([bins/cmd[0],*cmd[1:]],env)[1]
        assert previous == set(cache.iterdir())
        print('terminal notice/suppression and persistent opt-out: OK')


if __name__ == '__main__':
    main()
