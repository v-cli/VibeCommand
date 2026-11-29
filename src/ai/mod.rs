pub mod anthropic;
pub mod gemini;
pub mod openai_chat;
pub mod openai_responses;
pub mod provider;

use anyhow::{bail, Result};
use std::borrow::Cow;

use crate::config::{ApiFormat, LoadedConfig};

pub use provider::AiProvider;

fn platform_shell() -> &'static str {
    if cfg!(target_os = "windows") {
        "Windows PowerShell"
    } else if cfg!(target_os = "macos") {
        "macOS zsh/POSIX shell"
    } else {
        "Linux POSIX shell"
    }
}

pub fn get_provider(config: &LoadedConfig) -> Result<Box<dyn AiProvider>> {
    let settings = config.resolve_ai_settings();
    if settings.api_key.trim().is_empty() && !is_local_base_url(&settings.base_url) {
        bail!(
            "AI is not configured. Run `vc setup` or `vc config --ai` first, or set {}.",
            settings.env_key
        );
    }

    let provider: Box<dyn AiProvider> = match settings.api_format {
        ApiFormat::Anthropic => Box::new(anthropic::AnthropicProvider::new(settings)),
        ApiFormat::OpenAiResponses => {
            Box::new(openai_responses::OpenAiResponsesProvider::new(settings))
        }
        ApiFormat::OpenAiChat => Box::new(openai_chat::OpenAiChatProvider::new(settings)),
        ApiFormat::Gemini => Box::new(gemini::GeminiProvider::new(settings)),
    };

    Ok(provider)
}

pub fn build_command_system_prompt(language: &str) -> Cow<'static, str> {
    let shell = platform_shell();
    let text = if language.starts_with("zh") {
        format!(
            "You are a cross-platform CLI assistant running on {shell}. Reply concisely in the user's current language. If there is a directly executable command for {shell}, put exactly one executable command in the final paragraph, prefixed with `Command:` on the same line. Do not use Markdown headings, lists, or code fences. Do not add explanations after the command line. If no command should be executed, do not output a `Command:` line."
        )
    } else {
        format!(
            "You are a cross-platform CLI assistant running on {shell}. Reply in the user's language with a concise recommendation. If there is a concrete command for {shell} to run, put exactly one executable command in the final paragraph on a single line starting with `Command:`. Do not use markdown headings, bullet lists, or code fences, and do not add any explanation after the command line. If no command should be run, do not include a `Command:` line."
        )
    };
    Cow::Owned(text)
}

pub fn build_explain_system_prompt(language: &str) -> Cow<'static, str> {
    let shell = platform_shell();
    let text = if language.starts_with("zh") {
        format!(
            "You are a cross-platform CLI assistant running on {shell}. Explain this command concisely in the user's current language, including what it does and the meaning of key arguments. Do not output Markdown headings."
        )
    } else {
        format!(
            "You are a cross-platform CLI assistant running on {shell}. Explain the command concisely in the user's language, including what it does and the meaning of the important flags. No markdown headings."
        )
    };
    Cow::Owned(text)
}

pub fn build_result_system_prompt(language: &str) -> Cow<'static, str> {
    let shell = platform_shell();
    let text = if language.starts_with("zh") {
        format!(
            "You are a cross-platform CLI assistant running on {shell}. Based on the command result, output 2 to 4 concise lines in the user's current language. First state whether execution succeeded, failed, or partially succeeded; then summarize the key result, risk, or next step. Do not repeat the full log and do not output Markdown headings."
        )
    } else {
        format!(
            "You are a cross-platform CLI assistant running on {shell}. Summarize the command result in 2 to 4 lines using the user's language. Start with whether the command succeeded, failed, or partially succeeded; then highlight the most important outcome, risk, or next step. Do not repeat the full logs and do not use markdown headings."
        )
    };
    Cow::Owned(text)
}

pub fn build_agent_system_prompt(language: &str) -> Cow<'static, str> {
    let shell = platform_shell();
    let text = if language.starts_with("zh") {
        format!(
            "You are the vc agent running in a dedicated terminal TUI on {shell}. Reply in the user's current language, and keep it concise, direct, and actionable. Prefer a current assessment, the next 1 to 3 steps, and any risks that need user confirmation. Do not output Markdown headings or code fences. If the user needs to run a command manually, put exactly one command for {shell} on the final line prefixed with `Command:`."
        )
    } else {
        format!(
            "You are vc agent running inside a dedicated terminal TUI on {shell}. Reply in the user's language with concise, actionable guidance. Prioritize the current assessment, the next 1 to 3 steps, and any risk that needs confirmation. Do not use markdown headings or code fences; if the user should manually run a command, put exactly one command for {shell} on the final line starting with `Command:`."
        )
    };
    Cow::Owned(text)
}

pub fn truncate_for_prompt(raw: &str, max_lines: usize, max_chars: usize) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return "(empty)".to_string();
    }

    let mut lines = trimmed
        .lines()
        .take(max_lines)
        .map(str::trim_end)
        .collect::<Vec<_>>()
        .join("\n");
    if trimmed.lines().count() > max_lines {
        lines.push_str("\n...[truncated]");
    }

    if lines.chars().count() <= max_chars {
        return lines;
    }

    let mut clipped = String::new();
    for ch in lines.chars() {
        if clipped.chars().count() + 1 >= max_chars {
            break;
        }
        clipped.push(ch);
    }
    clipped.push('…');
    clipped
}

pub fn build_result_prompt(
    input: &str,
    command: &str,
    exit_code: i32,
    stdout: &str,
    stderr: &str,
) -> String {
    format!(
        "User request:\n{}\n\nExecuted command:\n{}\n\nExit code:\n{}\n\nStdout:\n{}\n\nStderr:\n{}",
        truncate_for_prompt(input, 8, 600),
        truncate_for_prompt(command, 8, 600),
        exit_code,
        truncate_for_prompt(stdout, 24, 2400),
        truncate_for_prompt(stderr, 24, 2400),
    )
}

pub fn clean_text_output(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }

    let mut lines = Vec::new();
    let mut in_fence = false;
    for line in trimmed.lines() {
        let current = line.trim();
        if current.starts_with("```") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence
            && matches!(
                current,
                "powershell" | "pwsh" | "cmd" | "shell" | "bash" | "sh"
            )
        {
            continue;
        }
        lines.push(current);
    }

    let joined = lines.join("\n").trim().trim_matches('`').trim().to_string();
    if joined.starts_with("Command:") {
        return joined["Command:".len()..].trim().to_string();
    }
    if joined.starts_with("Command:") {
        return joined["Command:".len()..].trim().to_string();
    }
    if joined.starts_with("Command:") {
        return joined["Command:".len()..].trim().to_string();
    }
    joined
}

pub fn clean_command_output(raw: &str) -> String {
    let cleaned = clean_text_output(raw);
    if cleaned.is_empty() {
        return cleaned;
    }

    let parts = cleaned
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>();
    if parts.is_empty() {
        return String::new();
    }
    if parts.len() == 1 {
        return parts[0].trim_matches('`').trim().to_string();
    }
    parts.join(" ")
}

pub fn is_local_base_url(base_url: &str) -> bool {
    let trimmed = base_url.trim();
    trimmed.contains("localhost") || trimmed.contains("127.0.0.1") || trimmed.contains("::1")
}

pub fn normalize_base_url(base_url: &str, endpoint: &str) -> String {
    let base = base_url.trim_end_matches('/');
    if base.ends_with(endpoint) {
        return base.to_string();
    }
    if endpoint.starts_with("/v1/") && base.ends_with("/v1") {
        return format!("{base}{}", &endpoint[3..]);
    }
    format!("{base}{endpoint}")
}

pub fn build_gemini_endpoint(base_url: &str, model: &str) -> String {
    let base = base_url.trim_end_matches('/');
    if base.contains(":generateContent") {
        return base.to_string();
    }
    if base.ends_with(model) {
        format!("{base}:generateContent")
    } else {
        format!("{base}/{model}:generateContent")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncate_for_prompt_marks_clipped_multiline_text() {
        let value = truncate_for_prompt("a\nb\nc\nd", 2, 32);
        assert!(value.contains("...[truncated]"));
    }

    #[test]
    fn clean_command_output_strips_code_fences() {
        let raw = "```powershell\nGet-ChildItem\n```";
        assert_eq!(clean_command_output(raw), "Get-ChildItem");
    }

    #[test]
    fn command_prompt_requests_explicit_command_marker() {
        let prompt = build_command_system_prompt("en");
        assert!(prompt.contains("Command:"));

        let zh_prompt = build_command_system_prompt("zh-CN");
        assert!(zh_prompt.contains("Command:"));
    }
}
