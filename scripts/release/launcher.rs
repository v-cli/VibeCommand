//! Stable launcher, built separately with rustc (no Cargo installation entry).
use std::{env, io, process::Command};

fn run() -> io::Result<i32> {
    let exe = env::current_exe()?;
    let invalid = || {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid managed VC installation",
        )
    };
    let name = exe
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or_else(invalid)?;
    if ![
        "vc",
        "vibecommand",
        "va",
        "vibeagent",
        "vcli",
        "vibecli",
        "v-cli",
    ]
    .contains(&name)
    {
        return Err(invalid());
    }
    let bin = exe.parent().ok_or_else(invalid)?;
    let root = bin.parent().ok_or_else(invalid)?;
    let state = std::fs::read_to_string(root.join("active"))?;
    let version = state.lines().next().ok_or_else(invalid)?;
    if version.is_empty()
        || !version.as_bytes()[0].is_ascii_digit()
        || version.len() > 128
        || !version
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".+-".contains(&b))
        || version.ends_with('.')
    {
        return Err(invalid());
    }
    let mut child = Command::new(
        root.join("versions")
            .join(version)
            .join(exe.file_name().unwrap()),
    );
    child.args(env::args_os().skip(1));
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        Err(child.exec())
    }
    #[cfg(windows)]
    {
        Ok(child.status()?.code().unwrap_or(1))
    }
}
fn main() {
    match run() {
        Ok(code) => std::process::exit(code),
        Err(err) => {
            eprintln!("VC launcher: {err}");
            std::process::exit(1);
        }
    }
}
