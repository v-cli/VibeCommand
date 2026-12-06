use serde_json::Value;
use std::{
    fs,
    io::{Read, Write},
    net::TcpListener,
    process::{Command, Stdio},
    sync::atomic::{AtomicUsize, Ordering},
    thread,
};

// Exercise the installed CLI contract, with no public network and an unusable project config.
fn check(reply: &str, expect_ok: bool) -> Value {
    check_with(reply, expect_ok, &["--check"])
}

fn check_with(reply: &str, expect_ok: bool, options: &[&str]) -> Value {
    let output = run_check(reply, options, true);
    assert_eq!(output.status.success(), expect_ok, "{:?}", output);
    assert!(output.stderr.is_empty(), "{:?}", output);
    let json: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["ok"], expect_ok);
    assert_eq!(json["requestId"], "check-42");
    assert_eq!(json["tool"], "vc");
    json
}

fn run_check(reply: &str, options: &[&str], machine: bool) -> std::process::Output {
    let socket = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/version", socket.local_addr().unwrap());
    let reply = reply.to_owned();
    thread::spawn(move || {
        let (mut stream, _) = socket.accept().unwrap();
        let mut request = [0; 4096];
        let _ = stream.read(&mut request).unwrap();
        stream.write_all(reply.as_bytes()).unwrap();
    });
    // Wall-clock ticks can coincide for parallel child processes on Windows.
    // Reserve each fixture exclusively, including across PID reuse after an interrupted run.
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let dir = loop {
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("vc-update-{}-{id}", std::process::id()));
        match fs::create_dir(&path) {
            Ok(()) => break path,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => panic!("could not reserve update fixture: {e}"),
        }
    };
    let config = dir.join(".v-cli/vc");
    fs::create_dir_all(&config).unwrap();
    fs::write(config.join("config.toml"), "invalid [toml").unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_vc"));
    command.arg("update").args(options).arg("--non-interactive");
    if machine {
        command.args(["--json", "--request-id", "check-42"]);
    }
    let output = command
        .current_dir(&dir)
        .stdin(Stdio::null())
        .env("VC_UPDATE_MANIFEST_URL", url)
        .env("HOME", &dir)
        .env("USERPROFILE", &dir)
        .env("XDG_CONFIG_HOME", &dir)
        .env("NO_PROXY", "127.0.0.1")
        .env("no_proxy", "127.0.0.1")
        .output()
        .unwrap();
    assert_eq!(
        fs::read_to_string(config.join("config.toml")).unwrap(),
        "invalid [toml"
    );
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
    fs::remove_dir_all(dir).unwrap();
    output
}

#[test]
fn default_check_prints_only_the_pretty_report() {
    let response = "HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n{\"version\":\"99.0.0\"}";
    let output = run_check(response, &["--check", "--yes"], false);
    assert!(output.status.success());
    assert!(output.stderr.is_empty());
    let version = env!("CARGO_PKG_VERSION");
    let channel = if semver::Version::parse(version).unwrap().pre.is_empty() {
        "stable"
    } else {
        "preview"
    };
    assert_eq!(
        String::from_utf8(output.stdout).unwrap().replace("\r\n", "\n"),
        format!(
            "{{\n  \"current\": \"{version}\",\n  \"latest\": \"99.0.0\",\n  \"channel\": \"{channel}\",\n  \"source\": \"custom\",\n  \"status\": \"updateAvailable\",\n  \"installed\": false\n}}\n"
        )
    );

    let error = run_check(
        "HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n",
        &["--check"],
        false,
    );
    assert!(!error.status.success());
    assert!(error.stdout.is_empty());
    assert!(String::from_utf8_lossy(&error.stderr).contains("HTTP 403"));
}

#[test]
fn checks_are_read_only_and_semver_ordered() {
    for (version, expected) in [
        ("0.0.1", "upToDate"),
        (env!("CARGO_PKG_VERSION"), "upToDate"),
        ("99.0.0", "updateAvailable"),
    ] {
        let body = format!(
            r#"{{"version":"{version}","download_url":"https://invalid.example/do-not-fetch"}}"#
        );
        let json = check(
            &format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            ),
            true,
        );
        assert_eq!(json["data"]["source"], "custom");
        assert_eq!(json["data"]["installed"], false);
        assert_eq!(json["data"]["latest"], version);
        assert_eq!(json["data"]["status"], expected);
    }
}

#[test]
fn custom_discovery_cannot_trigger_an_install() {
    let response = "HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n{\"version\":\"99.0.0\"}";
    assert_eq!(check_with(response, true, &[])["data"]["installed"], false);
    assert_eq!(
        check_with(response, true, &["--check", "--yes"])["data"]["installed"],
        false
    );
    assert_eq!(
        check_with(response, false, &["--yes"])["error"]["code"],
        "untrusted_update_source"
    );
}

#[test]
fn errors_are_structured_and_nonzero() {
    for response in [
        "HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n",
        "HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n{\"version\":\"2026.11.29.02\"}",
    ] {
        let json = check(response, false);
        assert_eq!(json["error"]["code"], "update_check_failed");
        assert!(json["data"].is_null());
    }
}
