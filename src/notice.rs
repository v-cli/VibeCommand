//! Advisory only. The foreground never creates an HTTP client, verifies attestations or waits.
use crate::{commands::update, i18n::tf, TOOL_VERSION};
use anyhow::{ensure, Context, Result};
use semver::Version;
use serde::{Deserialize, Serialize};
use std::{
    env,
    fs::{self, File},
    io::{self, IsTerminal, Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const WORKER: &str = "--vc-internal-refresh-notice-v1";
const DAY: u64 = 86400;
const RETRY: u64 = 3600;
const STATE: &str = "verified-v1.json";

fn current() -> Version {
    Version::parse(TOOL_VERSION).expect("Cargo package SemVer")
}
fn paths() -> Option<(PathBuf, PathBuf)> {
    let cache = dirs::cache_dir()?
        .join("vibecommand/update-notice-v1")
        .join(if current().pre.is_empty() {
            "stable"
        } else {
            "preview"
        });
    let off = dirs::config_dir()?.join("vibecommand/disable-update-notices");
    (cache.is_absolute() && off.is_absolute()).then_some((cache, off))
}
fn mkdir(p: &Path) -> io::Result<()> {
    let mut b = fs::DirBuilder::new();
    b.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        b.mode(0o700);
    }
    b.create(p)
}
pub(crate) fn set_enabled(enabled: bool) -> Result<()> {
    let (_, off) = paths().context("no user config directory")?;
    if enabled {
        match fs::remove_file(off) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
            result => result?,
        }
    } else {
        mkdir(off.parent().unwrap())?;
        match File::create_new(off) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => (),
            result => {
                result?;
            }
        }
    }
    Ok(())
}
fn allowed(off: &Path) -> bool {
    matches!(off.symlink_metadata(), Err(e) if e.kind()==io::ErrorKind::NotFound)
}
fn suppressed() -> bool {
    env::var_os("VCLI_NO_UPDATE_CHECK").is_some_and(|v| v != "0" && !v.is_empty())
        || env::var_os("CI").is_some()
        || env::var_os("VC_UPDATE_MANIFEST_URL").is_some_and(|v| !v.is_empty())
}
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
fn small(p: &Path, limit: u64) -> Option<Vec<u8>> {
    let meta = p.symlink_metadata().ok()?;
    if !meta.is_file() || meta.len() > limit {
        return None;
    }
    let mut data = Vec::new();
    File::open(p)
        .ok()?
        .take(limit + 1)
        .read_to_end(&mut data)
        .ok()?;
    (data.len() as u64 <= limit).then_some(data)
}
fn atomic(dir: &Path, name: &str, contents: &[u8]) -> Result<()> {
    let mut t = tempfile::NamedTempFile::new_in(dir)?;
    t.write_all(contents)?;
    t.persist(dir.join(name))?;
    Ok(())
}
#[derive(Serialize, Deserialize)]
struct Record {
    checked: u64,
    current: String,
    latest: Option<String>,
}
fn cached(dir: &Path, time: u64) -> Option<(u64, Option<Version>)> {
    let r: Record = serde_json::from_slice(&small(&dir.join(STATE), 1024)?).ok()?;
    let age = time.checked_sub(r.checked)?;
    if r.current != TOOL_VERSION {
        return None;
    }
    let v = match r.latest {
        Some(s) => {
            let v = Version::parse(&s).ok()?;
            if s.len() > 128
                || !v.cmp_precedence(&current()).is_gt()
                || (current().pre.is_empty() && !v.pre.is_empty())
            {
                return None;
            }
            Some(v)
        }
        None => None,
    };
    Some((age, v))
}
fn lock(dir: &Path) -> Result<File> {
    let f = File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(dir.join("refresh.lock"))?;
    f.try_lock()?;
    Ok(f)
}
fn backing_off(dir: &Path, time: u64) -> bool {
    let attempted = small(&dir.join("attempt"), 32)
        .and_then(|b| std::str::from_utf8(&b).ok()?.parse::<u64>().ok());
    attempted
        .and_then(|t| time.checked_sub(t))
        .is_some_and(|age| age < RETRY)
}
fn schedule(dir: &Path, time: u64, spawn: impl FnOnce() -> Result<()>) -> Result<()> {
    if backing_off(dir, time) {
        return Ok(());
    }
    mkdir(dir)?;
    let reservation = lock(dir)?;
    if backing_off(dir, time) || cached(dir, time).is_some_and(|(a, _)| a < DAY) {
        return Ok(());
    }
    atomic(dir, "attempt", time.to_string().as_bytes())?;
    // Release before spawning: the child takes the same kernel lock and holds it during I/O.
    drop(reservation);
    spawn()
}
fn isolated(cmd: &mut Command) {
    cmd.env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    for key in [
        "SystemRoot",
        "WINDIR",
        "SystemDrive",
        "LOCALAPPDATA",
        "APPDATA",
        "ProgramFiles",
        "ProgramW6432",
        "HOME",
        "XDG_CONFIG_HOME",
        "XDG_CACHE_HOME",
    ] {
        if let Some(v) = env::var_os(key) {
            cmd.env(key, v);
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
}
fn spawn(dir: &Path) -> Result<()> {
    let mut cmd = Command::new(env::current_exe()?);
    isolated(&mut cmd);
    cmd.current_dir(dir).arg(WORKER);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    let mut child = cmd.spawn()?;
    // Reap on a long-running TUI, but don't keep a short-lived foreground process alive.
    std::thread::Builder::new()
        .name("vc-notice-reap".into())
        .spawn(move || {
            let _ = child.wait();
        })?;
    Ok(())
}
pub(crate) fn startup() {
    if suppressed()
        || !(io::stdin().is_terminal() && io::stdout().is_terminal() && io::stderr().is_terminal())
    {
        return;
    }
    let Some((dir, off)) = paths() else { return };
    if !allowed(&off) {
        return;
    }
    let time = now();
    if let Some((age, latest)) = cached(&dir, time) {
        if let Some(v) = latest.filter(|_| age < 7 * DAY) {
            let managed = update::managed_location()
                .ok()
                .and_then(|(root, _)| {
                    serde_json::from_slice::<serde_json::Value>(&small(
                        &root.join("receipt.json"),
                        65536,
                    )?)
                    .ok()
                })
                .is_some_and(|r| r["rehearsal"] == false);
            let msg = tf(
                if managed {
                    "notice_managed"
                } else {
                    "notice_other"
                },
                &vibe_core::i18n::I18n::detect_locale(),
                &[("latest", &v.to_string()), ("current", TOOL_VERSION)],
            );
            let _ = writeln!(io::stderr().lock(), "{msg}");
        }
        if age < DAY {
            return;
        }
    }
    let _ = schedule(&dir, time, || spawn(&dir));
}

// No PATH from the invoking shell: an implicit check must not execute programs from a project.
fn verifier_dirs() -> Vec<PathBuf> {
    #[cfg(not(windows))]
    {
        vec![
            "/usr/bin".into(),
            "/usr/local/bin".into(),
            "/opt/homebrew/bin".into(),
        ]
    }
    #[cfg(windows)]
    {
        let mut paths = Vec::new();
        for root in [
            env::var_os("ProgramFiles"),
            env::var_os("ProgramW6432"),
            env::var_os("LOCALAPPDATA")
                .map(|v| PathBuf::from(v).join("Programs/Python").into_os_string()),
        ]
        .into_iter()
        .flatten()
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        {
            paths.push(root.join("GitHub CLI"));
            if let Ok(iter) = root.read_dir() {
                for e in iter.flatten() {
                    if e.file_name()
                        .to_str()
                        .and_then(|s| s.strip_prefix("Python"))
                        .is_some_and(|s| {
                            s.trim().starts_with('3')
                                && s.trim().chars().all(|c| c.is_ascii_digit() || c == '.')
                        })
                    {
                        paths.push(e.path());
                    }
                }
            }
        }
        paths
    }
}
async fn verify(dir: &Path, v: &Version) -> Result<()> {
    let dirs = verifier_dirs();
    let name = if cfg!(windows) {
        "python.exe"
    } else {
        "python3"
    };
    let py = dirs
        .iter()
        .map(|d| d.join(name))
        .find(|p| p.is_file())
        .context("no trusted notice Python")?;
    let tmp = tempfile::tempdir_in(dir)?;
    let mut cmd = Command::new(py);
    isolated(&mut cmd);
    for k in [
        "HOME",
        "USERPROFILE",
        "LOCALAPPDATA",
        "APPDATA",
        "XDG_CONFIG_HOME",
        "XDG_CACHE_HOME",
        "GH_CONFIG_DIR",
        "TMPDIR",
        "TEMP",
        "TMP",
    ] {
        cmd.env(k, tmp.path());
    }
    cmd.env("NO_PROXY", "*")
        .env("PATH", env::join_paths(dirs)?)
        .env("GH_PROMPT_DISABLED", "1")
        .env("GH_NO_UPDATE_NOTIFIER", "1")
        .current_dir(tmp.path())
        .args([
            "-I",
            "-c",
            include_str!("commands/managed_install.py"),
            "verify-notice",
            "--root",
            ".",
            "--version",
            &v.to_string(),
            "--current",
            TOOL_VERSION,
        ]);
    let mut child = tokio::process::Command::from(cmd)
        .kill_on_drop(true)
        .spawn()?;
    let status = match tokio::time::timeout(Duration::from_secs(25), child.wait()).await {
        Ok(status) => status?,
        Err(e) => {
            child.kill().await?;
            return Err(e.into());
        }
    };
    ensure!(status.success(), "no verified notice");
    Ok(())
}
#[tokio::main(flavor = "current_thread")]
async fn refresh() -> Result<()> {
    let (dir, off) = paths().context("no user directory")?;
    ensure!(!suppressed() && allowed(&off), "disabled");
    let _lock = lock(&dir)?;
    if cached(&dir, now()).is_some_and(|(a, _)| a < DAY) {
        return Ok(());
    }
    let client = reqwest::Client::builder()
        .user_agent("vibecommand-notices")
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .build()?;
    let current = current();
    let candidate = tokio::time::timeout(
        Duration::from_secs(6),
        update::official_latest(&client, &current),
    )
    .await??
    .filter(|v| v.cmp_precedence(&current).is_gt());
    if let Some(v) = &candidate {
        ensure!(v.to_string().len() <= 128, "long version");
        verify(&dir, v).await?;
    }
    if allowed(&off) {
        atomic(
            &dir,
            STATE,
            &serde_json::to_vec(&Record {
                checked: now(),
                current: current.to_string(),
                latest: candidate.map(|v| v.to_string()),
            })?,
        )?;
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn one_refresh_per_burst_backoff_after_failure() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let dir = tempfile::tempdir().unwrap();
        let count = AtomicUsize::new(0);
        let launch = || {
            count.fetch_add(1, Ordering::SeqCst);
            anyhow::bail!("offline")
        };
        std::thread::scope(|s| {
            for _ in 0..32 {
                s.spawn(|| {
                    let _ = schedule(dir.path(), 100, launch);
                });
            }
        });
        assert_eq!(count.load(Ordering::SeqCst), 1);
        schedule(dir.path(), 100 + RETRY - 1, launch).unwrap();
        assert!(schedule(dir.path(), 100 + RETRY, launch).is_err());
        assert_eq!(count.load(Ordering::SeqCst), 2);
        let _running = lock(dir.path()).unwrap();
        assert!(schedule(dir.path(), 100 + 2 * RETRY, launch).is_err());
        assert_eq!(count.load(Ordering::SeqCst), 2);
    }
    #[test]
    fn cache_is_bounded_version_scoped_and_clock_safe() {
        let t = tempfile::tempdir().unwrap();
        let d = t.path();
        for (current, latest, time, valid) in [
            (TOOL_VERSION, "99.0.0", 100, true),
            (TOOL_VERSION, "99.0.0", 99, false),
            (TOOL_VERSION, "0.0.0", 100, false),
            (TOOL_VERSION, "99.0.0;run", 100, false),
            ("0.0.1", "99.0.0", 100, false),
        ] {
            atomic(
                d,
                STATE,
                &serde_json::to_vec(&Record {
                    checked: 100,
                    current: current.into(),
                    latest: Some(latest.into()),
                })
                .unwrap(),
            )
            .unwrap();
            assert_eq!(cached(d, time).is_some(), valid);
        }
        atomic(d, STATE, &vec![b' '; 1025]).unwrap();
        assert!(cached(d, 100).is_none());
        atomic(d, STATE, br#"{\"checked\":0}"#).unwrap();
        assert!(cached(d, 100).is_none());
        atomic(
            d,
            STATE,
            &serde_json::to_vec(&Record {
                checked: 100,
                current: TOOL_VERSION.into(),
                latest: None,
            })
            .unwrap(),
        )
        .unwrap();
        schedule(d, 100 + DAY - 1, || {
            panic!("fresh negative cache scheduled a worker")
        })
        .unwrap();
        assert!(schedule(d, 100 + DAY, || anyhow::bail!("offline")).is_err());
        assert_eq!(cached(d, 100 + DAY), Some((DAY, None)));
    }
}

pub(crate) fn worker_entry() -> bool {
    if env::args_os().skip(1).eq([std::ffi::OsStr::new(WORKER)]) {
        let _ = refresh();
        true
    } else {
        false
    }
}
