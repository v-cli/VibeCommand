//! Discovery and explicit managed operations are separate: a discovered URL is never install authority.
use anyhow::{bail, ensure, Context, Result};
use reqwest::{redirect::Policy, Client, Url};
use semver::Version;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    env,
    io::{self, IsTerminal, Write},
    path::PathBuf,
    time::Duration,
};

use crate::i18n::{t, tf};

const CURRENT: &str = env!("CARGO_PKG_VERSION");
const BUILD: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/VERSION"));
const RELEASES: &str = "https://api.github.com/repos/v-cli/VibeCommand/releases";
const PAGE: usize = 30;

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
}

#[derive(Deserialize)]
struct LegacyManifest {
    version: String,
}

#[derive(Serialize)]
struct UpdateReport<'a> {
    current: &'static str,
    latest: Option<&'a str>,
    channel: &'static str,
    source: &'static str,
    status: &'static str,
    installed: bool,
}

fn select(current: &Version, best: &mut Option<Version>, candidate: Version, preview: bool) {
    if current.pre.is_empty() && (preview || !candidate.pre.is_empty()) {
        return;
    }
    if best
        .as_ref()
        .is_none_or(|old| candidate.cmp_precedence(old).is_gt())
    {
        *best = Some(candidate);
    }
}

async fn fetch<T: DeserializeOwned>(client: &Client, url: Url) -> Result<T> {
    let mut response = client.get(url).send().await.map_err(|e| e.without_url())?;
    ensure!(
        response.status().is_success(),
        "update source returned HTTP {}",
        response.status().as_u16()
    );
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|e| e.without_url())? {
        ensure!(
            bytes.len() + chunk.len() <= 2 * 1024 * 1024,
            "update metadata exceeds size limit"
        );
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes).map_err(|_| anyhow::anyhow!("invalid update metadata"))
}

fn custom_url(raw: &str) -> Result<Url> {
    let url = Url::parse(raw).context("invalid VC_UPDATE_MANIFEST_URL")?;
    let loopback = matches!(url.host_str(), Some("127.0.0.1" | "[::1]"));
    ensure!(url.username().is_empty() && url.password().is_none() && url.host().is_some()
        && (url.scheme() == "https" || (url.scheme() == "http" && loopback)),
        "custom update source must be HTTPS (HTTP allowed on loopback only), without embedded credentials");
    Ok(url)
}

async fn discover(client: &Client, current: &Version) -> Result<(Option<Version>, &'static str)> {
    if let Some(raw) = env::var_os("VC_UPDATE_MANIFEST_URL").filter(|v| !v.is_empty()) {
        let url = custom_url(
            raw.to_str()
                .context("invalid VC_UPDATE_MANIFEST_URL")?
                .trim(),
        )?;
        let manifest: LegacyManifest = fetch(client, url).await?;
        let ver = Version::parse(manifest.version.trim())
            .map_err(|_| anyhow::anyhow!("manifest version must be SemVer"))?;
        let mut best = None;
        select(current, &mut best, ver, false);
        return Ok((best, "custom"));
    }
    Ok((official_latest(client, current).await?, "github"))
}

pub(crate) async fn official_latest(client: &Client, current: &Version) -> Result<Option<Version>> {
    let mut best = None;
    for page in 1..=10 {
        let url = Url::parse_with_params(
            RELEASES,
            &[("page", page.to_string()), ("per_page", PAGE.to_string())],
        )?;
        let releases: Vec<Release> = fetch(client, url).await?;
        let last = releases.len() < PAGE;
        for release in releases.into_iter().filter(|r| !r.draft) {
            if let Some(ver) = release
                .tag_name
                .strip_prefix('v')
                .and_then(|s| Version::parse(s).ok())
            {
                select(current, &mut best, ver, release.prerelease);
            }
        }
        if last {
            return Ok(best);
        }
    }
    bail!("release listing exceeds scan limit; cannot determine latest version")
}

pub(crate) fn managed_location() -> Result<(PathBuf, PathBuf)> {
    let exe = env::current_exe()?;
    let generation = exe.parent().context("unknown install location")?;
    let versions = generation.parent().context("unknown install location")?;
    ensure!(
        generation.file_name().and_then(|n| n.to_str()) == Some(CURRENT)
            && versions.file_name().and_then(|n| n.to_str()) == Some("versions"),
        "not a managed VC installation; use your original installer (no files changed)"
    );
    let root = versions.parent().context("missing install root")?;
    ensure!(
        root.join("receipt.json").is_file(),
        "no managed install receipt; use the original installer"
    );
    Ok((root.to_owned(), exe))
}

pub(crate) fn trusted_python() -> Result<PathBuf> {
    let cwd = env::current_dir()?.canonicalize()?;
    let python_name = if cfg!(windows) {
        "python.exe"
    } else {
        "python3"
    };
    env::split_paths(&env::var_os("PATH").unwrap_or_default())
        .filter(|p| p.is_absolute() && p.canonicalize().is_ok_and(|v| v != cwd))
        .map(|p| p.join(python_name))
        .find(|p| p.is_file())
        .context("trusted Python 3.9+ required on PATH")
}

fn managed(args: &crate::cli::UpdateArgs, online: Option<&Version>) -> Result<()> {
    ensure!(
        online.is_some() || args.yes,
        "local managed changes require --yes"
    );
    let (root, exe) = managed_location()?;
    let mut cmd = std::process::Command::new(trusted_python()?);
    cmd.args([
        "-I",
        "-c",
        include_str!("managed_install.py"),
        if online.is_some() {
            "online"
        } else if args.rollback {
            "rollback"
        } else {
            "upgrade"
        },
    ]);
    cmd.arg("--root").arg(root).arg("--running").arg(&exe);
    if let Some(v) = online {
        cmd.arg("--version").arg(v.to_string()).arg("--yes");
    }
    if args.rehearsal {
        cmd.arg("--rehearsal");
    }
    if let Some(dir) = &args.from {
        cmd.arg("--bundle")
            .arg(std::path::absolute(dir)?)
            .arg("--version")
            .arg(args.to.as_deref().context("missing --to")?)
            .arg("--commit")
            .arg(args.commit.as_deref().context("missing --commit")?);
    }
    let output = cmd.output().context("starting managed VC installer")?;
    ensure!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(())
}

fn refused(code: &str, message: &str, machine: bool, request_id: Option<&str>) -> Result<bool> {
    if machine {
        crate::print_envelope(
            request_id,
            Value::Null,
            json!({"code":code, "message":message, "retryable":false, "details":{}}),
        )?;
    } else {
        eprintln!("vc update: {message}");
    }
    Ok(false)
}

fn confirm(version: &Version) -> Result<bool> {
    eprint!(
        "{} ",
        tf(
            "confirm_online_update",
            &vibe_core::i18n::I18n::detect_locale(),
            &[
                ("current", CURRENT),
                ("version", &version.to_string()),
                ("os", env::consts::OS),
                ("arch", env::consts::ARCH)
            ]
        )
    );
    io::stderr().flush()?;
    let mut line = String::new();
    io::stdin().read_line(&mut line)?;
    Ok(matches!(
        line.trim().to_ascii_lowercase().as_str(),
        "y" | "yes"
    ))
}

pub async fn execute(
    args: &crate::cli::UpdateArgs,
    machine: bool,
    non_interactive: bool,
    request_id: Option<&str>,
) -> Result<bool> {
    if let Some(mode) = &args.reminders {
        let enabled = mode == "on";
        if let Err(e) = crate::notice::set_enabled(enabled) {
            return refused(
                "reminder_setting_failed",
                &e.to_string(),
                machine,
                request_id,
            );
        }
        if machine {
            crate::print_envelope(request_id, json!({"remindersEnabled":enabled}), Value::Null)?;
        } else {
            println!("VC startup reminders: {mode}");
        }
        return Ok(true);
    }
    if args.from.is_some() || args.rollback {
        let result = managed(args, None);
        if machine {
            match &result {
                Ok(()) => crate::print_envelope(
                    request_id,
                    json!({"status": if args.rollback {"rolledBack"} else {"upgraded"}}),
                    Value::Null,
                )?,
                Err(err) => crate::print_envelope(
                    request_id,
                    Value::Null,
                    json!({"code":"managed_update_failed", "message":err.to_string(), "retryable":false, "details":{}}),
                )?,
            }
        } else if let Err(err) = &result {
            eprintln!("vc update: {err}");
        } else {
            println!("VC managed installation switched. Run vc --version to inspect it.");
        }
        return Ok(result.is_ok());
    }
    if args.rehearsal {
        return refused(
            "invalid_update_mode",
            "--rehearsal is only for --from or --rollback",
            machine,
            request_id,
        );
    }
    let current = Version::parse(CURRENT)?;
    let result = async {
        let client = Client::builder()
            .user_agent(concat!("vibecommand/", env!("CARGO_PKG_VERSION")))
            .redirect(Policy::none())
            .connect_timeout(Duration::from_secs(3))
            .build()?;
        tokio::time::timeout(Duration::from_secs(10), discover(&client, &current))
            .await
            .context("update check timed out")?
    }
    .await;
    let (best, source) = match result {
        Ok(value) => value,
        Err(error) => {
            if machine {
                crate::print_envelope(
                    request_id,
                    Value::Null,
                    json!({"code":"update_check_failed", "message":error.to_string(), "retryable":false, "details":{}}),
                )?;
            } else {
                eprintln!("vc update: {error}");
            }
            return Ok(false);
        }
    };
    let available = best
        .as_ref()
        .is_some_and(|v| v.cmp_precedence(&current).is_gt());
    let latest = best.as_ref().map(ToString::to_string);
    let mut installed = false;
    let mut declined = false;
    if !args.check && source == "custom" && args.yes {
        return refused("untrusted_update_source", "custom sources are discovery-only; unset VC_UPDATE_MANIFEST_URL to install from GitHub Releases", machine, request_id);
    }
    if !args.check && available && source == "github" {
        if let Err(err) = managed_location() {
            return refused("unmanaged_install", &err.to_string(), machine, request_id);
        }
        if !args.yes
            && (machine
                || non_interactive
                || env::var_os("CI").is_some()
                || !io::stdin().is_terminal()
                || !io::stdout().is_terminal()
                || !io::stderr().is_terminal())
        {
            return refused(
                "confirmation_required",
                "a newer version is available; use --yes to install or --check for discovery only",
                machine,
                request_id,
            );
        }
        let v = best.as_ref().expect("available implies a candidate");
        if args.yes || confirm(v)? {
            if let Err(err) = managed(args, Some(v)) {
                return refused(
                    "managed_update_failed",
                    &err.to_string(),
                    machine,
                    request_id,
                );
            }
            installed = true;
        } else {
            declined = true;
        }
    }
    if machine || args.check {
        let report = UpdateReport {
            current: CURRENT,
            latest: latest.as_deref(),
            channel: if current.pre.is_empty() {
                "stable"
            } else {
                "preview"
            },
            source,
            status: if installed {
                "upgraded"
            } else if available {
                "updateAvailable"
            } else if best.is_none() {
                "noEligibleRelease"
            } else {
                "upToDate"
            },
            installed,
        };
        if machine {
            crate::print_envelope(request_id, serde_json::to_value(report)?, Value::Null)?;
        } else {
            println!("{}", serde_json::to_string_pretty(&report)?);
        }
    } else {
        let lang = vibe_core::i18n::I18n::detect_locale();
        println!(
            "{}",
            tf(
                "current_version",
                &lang,
                &[("version", CURRENT), ("build", BUILD.trim())]
            )
        );
        if source == "custom" {
            println!("{}", t("custom_update_info_only", &lang));
        }
        if installed {
            println!(
                "{}",
                tf(
                    "online_update_complete",
                    &lang,
                    &[("version", latest.as_deref().unwrap())]
                )
            );
        } else if declined {
            println!("{}", t("online_update_declined", &lang));
        } else if let Some(ver) = latest.filter(|_| available) {
            println!("{}", tf("update_available", &lang, &[("version", &ver)]));
        } else {
            println!(
                "{}",
                t(
                    if best.is_none() {
                        "no_eligible_release"
                    } else {
                        "already_latest"
                    },
                    &lang
                )
            );
        }
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn v(s: &str) -> Version {
        Version::parse(s).unwrap()
    }
    #[test]
    fn semver_channels_and_order() {
        let mut best = None;
        let stable = v("1.0.0");
        select(&stable, &mut best, v("2.0.0-alpha.1"), false);
        select(&stable, &mut best, v("2.0.0"), true);
        assert!(best.is_none());
        let preview = v("1.0.0-alpha.2");
        select(&preview, &mut best, v("1.0.0-alpha.10"), true);
        select(&preview, &mut best, v("1.0.0-alpha.3"), true);
        assert_eq!(best, Some(v("1.0.0-alpha.10")));
        select(&preview, &mut best, stable.clone(), false);
        assert_eq!(best, Some(stable));
        assert!(v("1.0.0+later").cmp_precedence(&v("1.0.0")).is_eq());
    }
}
