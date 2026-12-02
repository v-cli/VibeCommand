use clap::{Arg, Command};
use std::process::ExitCode;

struct Tool {
    name: &'static str,
    description: &'static str,
    examples: &'static str,
}

// Keep the directory in display order. These are examples, not commands to execute.
const TOOLS: &[Tool] = &[
    Tool {
        name: "acf (Agent Context Forge)",
        description: "Build project context and resume tasks",
        examples: "acf inspect, acf context build, acf task resume",
    },
    Tool {
        name: "vc (vibecommand)",
        description: "Generate and explain shell commands with AI",
        examples: "vc agent (va / vibeagent), vc explain, vc history",
    },
    Tool {
        name: "vv (vibeversion)",
        description: "Save and restore local snapshots",
        examples: "vv save, vv list, vv restore",
    },
    Tool {
        name: "vr (viberemote)",
        description: "Pair projects and review sync plans",
        examples: "vr pair list, vr status, vr sync plan",
    },
];

fn directory(tools: &[&Tool]) -> String {
    let width = tools.iter().map(|tool| tool.name.len()).max().unwrap_or(0);
    let mut lines = vec!["Tools:".to_owned()];
    for tool in tools {
        lines.push(format!("  {:width$}  {}", tool.name, tool.description));
    }
    lines.push("\nFeatured commands:".to_owned());
    for tool in tools {
        lines.push(format!("  {}", tool.examples));
    }
    lines.join("\n")
}

pub fn main_entry() -> ExitCode {
    if crate::notice::worker_entry() {
        return ExitCode::SUCCESS;
    }
    let overview = directory(&TOOLS.iter().collect::<Vec<_>>());
    let mut cli = Command::new("vcli")
        .version(env!("CARGO_PKG_VERSION"))
        .about("VibeCLI (vcli) - Browse the v-cli tools and their featured commands")
        .before_help(" ")
        .help_template(format!(
            "{{before-help}}{{about-with-newline}}\n{{usage-heading}} {{usage}}\n\n{overview}\n\n{{all-args}}{{after-help}}"
        ))
        .arg(Arg::new("query").value_name("QUERY").num_args(0..).help(
            "Filter by tool name, command, or keyword (case-insensitive)",
        ));
    let args = cli.get_matches_mut();
    let query = args
        .get_many::<String>("query")
        .into_iter()
        .flatten()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join(" ")
        .trim()
        .to_ascii_lowercase();
    crate::notice::startup();
    if query.is_empty() {
        if let Err(error) = cli.print_help() {
            eprintln!("Cannot print the directory: {error}");
            return ExitCode::FAILURE;
        }
        return ExitCode::SUCCESS;
    }
    let matches: Vec<_> = TOOLS
        .iter()
        .filter(|tool| {
            [tool.name, tool.description, tool.examples]
                .iter()
                .any(|field| field.to_ascii_lowercase().contains(&query))
        })
        .collect();
    if matches.is_empty() {
        eprintln!("No matching tools or featured commands. Run vcli to list all tools.");
        ExitCode::FAILURE
    } else {
        println!("{}", directory(&matches));
        ExitCode::SUCCESS
    }
}
