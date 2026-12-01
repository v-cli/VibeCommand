use std::process::{Command, Output};

fn run(bin: &str, args: &[&str]) -> Output {
    Command::new(bin).args(args).output().unwrap()
}

#[test]
fn all_entry_points_report_the_package_version() {
    for bin in [
        env!("CARGO_BIN_EXE_vc"),
        env!("CARGO_BIN_EXE_vibecommand"),
        env!("CARGO_BIN_EXE_va"),
        env!("CARGO_BIN_EXE_vibeagent"),
        env!("CARGO_BIN_EXE_vcli"),
        env!("CARGO_BIN_EXE_vibecli"),
        env!("CARGO_BIN_EXE_v-cli"),
    ] {
        let result = run(bin, &["--version"]);
        assert!(result.status.success(), "{bin}");
        assert_eq!(
            String::from_utf8(result.stdout)
                .unwrap()
                .split_whitespace()
                .last(),
            Some(env!("CARGO_PKG_VERSION"))
        );
    }
}

#[test]
fn agent_shortcuts_use_agent_parser() {
    let help = run(env!("CARGO_BIN_EXE_vc"), &["agent", "--help"]);
    assert!(help.status.success());
    for bin in [env!("CARGO_BIN_EXE_va"), env!("CARGO_BIN_EXE_vibeagent")] {
        let alias = run(bin, &["--help"]);
        assert!(alias.status.success());
        assert_eq!(alias.stdout, help.stdout);
    }
}

#[test]
fn directory_shortcuts_list_and_filter_the_same_tools() {
    for bin in [
        env!("CARGO_BIN_EXE_vibecli"),
        env!("CARGO_BIN_EXE_vcli"),
        env!("CARGO_BIN_EXE_v-cli"),
    ] {
        let list = run(bin, &[]);
        assert!(list.status.success());
        let list = String::from_utf8(list.stdout).unwrap();
        let help = run(bin, &["-h"]);
        assert!(help.status.success());
        assert_eq!(list.as_bytes(), help.stdout);
        assert!(list.is_ascii());
        for heading in ["Usage:", "Arguments:", "Options:"] {
            assert!(list.contains(heading));
        }
        assert_eq!(listed_tools(&list), ["acf", "vc", "vv", "vr"]);
        for (args, tool) in [(&["VIBEVERSION"][..], "vv"), (&["sync", "plan"][..], "vr")] {
            let result = run(bin, args);
            assert!(result.status.success());
            let text = String::from_utf8(result.stdout).unwrap();
            assert_eq!(listed_tools(&text), [tool]);
            assert!(text.contains("Featured commands:"));
        }
        let miss = run(bin, &["no-such-tool"]);
        assert!(!miss.status.success());
        assert!(miss.stdout.is_empty());
        assert!(String::from_utf8(miss.stderr)
            .unwrap()
            .contains("No matching tools"));
    }
}

fn listed_tools(text: &str) -> Vec<&str> {
    let (_, rows) = text.split_once("Tools:\n").expect("Tools section");
    rows.lines()
        .take_while(|line| !line.is_empty())
        .map(|line| line.split_whitespace().next().unwrap())
        .collect()
}
