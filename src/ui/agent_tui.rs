use std::fs;
use std::io::{self, IsTerminal, Write};
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use console::{measure_text_width, strip_ansi_codes};
use crossterm::cursor::{Hide, MoveTo, Show};
use crossterm::event::{
    read, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture,
    Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseEvent, MouseEventKind,
};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, size as terminal_size, Clear, ClearType,
    EnterAlternateScreen, LeaveAlternateScreen,
};
use unicode_segmentation::UnicodeSegmentation;
use vibe_core::ui::theme;

use crate::ai::AiProvider;
use crate::config::LoadedConfig;
use crate::ui::CliUi;

const MAX_ACTIVITY_ITEMS: usize = 120;
const HEADER_HEIGHT: usize = 3;
const FOOTER_HEIGHT: usize = 2;
const CHAT_HINT_LINES: usize = 4;
const CHAT_HEADER_HEIGHT: usize = 2 + CHAT_HINT_LINES + 1;
const LOG_HEADER_HEIGHT: usize = 2;
const INPUT_HEADER_HEIGHT: usize = 1;
const SECTION_DIVIDER_HEIGHT: usize = 1;
const MIN_LEFT_WIDTH: usize = 18;
const SCREEN_PADDING_X: usize = 2;
const PANEL_PADDING_X: usize = 2;
const PANEL_BORDER_WIDTH: usize = 1;
const SIDEBAR_BREAKPOINT_WIDTH: usize = 120;
const SIDEBAR_OUTER_WIDTH: usize = 63;
const COLUMN_GAP: usize = 2;
const SPLIT_BORDER: &str = "┃";
const MOUSE_SCROLL_LINES: usize = 3;

pub async fn run(
    initial_task: &str,
    provider: &dyn AiProvider,
    config: &LoadedConfig,
) -> Result<()> {
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        anyhow::bail!("vc agent requires an interactive terminal (stdin and stdout must be TTYs)");
    }
    let mut app = AgentApp::new(config, initial_task);
    let _screen = ScreenGuard::enter();
    app.render();

    if !initial_task.trim().is_empty() {
        app.push_user_message(initial_task.trim().to_string());
        fetch_agent_reply(&mut app, provider, config).await;
    }

    loop {
        let input = read_input(&mut app)?;
        let trimmed = input.trim();
        if trimmed.is_empty() {
            continue;
        }
        if handle_slash_command(&mut app, trimmed, config)? {
            if app.should_exit {
                break;
            }
            continue;
        }
        app.push_user_message(trimmed.to_string());
        fetch_agent_reply(&mut app, provider, config).await;
    }

    Ok(())
}

async fn fetch_agent_reply(app: &mut AgentApp, provider: &dyn AiProvider, config: &LoadedConfig) {
    let session_id = app.active_session().id;
    app.active_session_mut().status = SessionStatus::Thinking;
    app.push_activity(
        session_id,
        ActivityTone::Ai,
        text_for(
            &app.language,
            "Generating agent response…",
            "Generating agent response…",
        ),
    );
    app.render();

    let prompt = app.build_prompt_for_active();
    match provider.agent_reply(&prompt, config.language()).await {
        Ok(reply) => {
            let (body, command) = split_agent_response(&reply);
            let note = if command.is_some() {
                text_for(
                    &app.language,
                    "Agent replied with guidance and a runnable command.",
                    "Agent replied with guidance and a runnable command.",
                )
            } else {
                text_for(&app.language, "Agent replied.", "Agent replied.")
            };
            app.push_agent_message(body, command);
            app.active_session_mut().status = SessionStatus::Ready;
            app.push_activity(session_id, ActivityTone::Success, note);
        }
        Err(error) => {
            app.active_session_mut().status = SessionStatus::Error;
            let message = if app.language.starts_with("zh") {
                format!("Agent request failed: {}", error)
            } else {
                format!("Agent request failed: {}", error)
            };
            app.push_system_message(message.clone());
            app.push_activity(session_id, ActivityTone::Error, message);
        }
    }
}

fn handle_slash_command(app: &mut AgentApp, input: &str, config: &LoadedConfig) -> Result<bool> {
    if !input.starts_with('/') {
        return Ok(false);
    }

    let mut parts = input.splitn(2, ' ');
    let command = parts.next().unwrap_or_default();
    let rest = parts.next().unwrap_or("").trim();

    match command {
        "/q" | "/quit" | "/exit" => {
            app.should_exit = true;
            app.push_activity(
                app.active_session().id,
                ActivityTone::Muted,
                "Exiting agent TUI.".to_string(),
            );
        }
        "/help" => app.push_system_message(help_text(&app.language)),
        "/new" => {
            if rest.is_empty() {
                app.push_system_message(text_for(
                    &app.language,
                    "Usage: /new <task description>",
                    "Usage: /new <task description>",
                ));
            } else {
                app.create_session(rest);
            }
        }
        "/switch" | "/swtich" => {
            if rest.is_empty() {
                app.push_system_message(text_for(
                    &app.language,
                    "Usage: /switch <session number>",
                    "Usage: /switch <session number>",
                ));
            } else if let Ok(index) = rest.parse::<usize>() {
                app.switch_session(index);
            } else {
                app.push_system_message(text_for(
                    &app.language,
                    "Session number must be numeric.",
                    "Session number must be numeric.",
                ));
            }
        }
        "/chat" => {
            if let Some(message) = app.apply_scroll_command(ScrollTarget::Chat, rest) {
                app.push_system_message(message);
            }
        }
        "/log" => {
            if let Some(message) = app.apply_scroll_command(ScrollTarget::Log, rest) {
                app.push_system_message(message);
            }
        }
        "/clear" => {
            let session_id = app.active_session().id;
            let session = app.active_session_mut();
            session.messages.clear();
            session.last_command = None;
            session.status = SessionStatus::Idle;
            session.chat_scroll = 0;
            session.chat_stick_to_bottom = true;
            app.push_activity(
                session_id,
                ActivityTone::Muted,
                text_for(
                    &app.language,
                    "Cleared the active session messages.",
                    "Cleared the active session messages.",
                ),
            );
        }
        "/save" => {
            let path = app.save_active_session(None, config)?;
            let message = if app.language.starts_with("zh") {
                format!("Session saved to {}", path.display())
            } else {
                format!("Session saved to {}", path.display())
            };
            app.push_system_message(message);
        }
        "/export" => {
            if rest.is_empty() {
                app.push_system_message(text_for(
                    &app.language,
                    "Usage: /export <file path>",
                    "Usage: /export <file path>",
                ));
            } else {
                let path = app.save_active_session(Some(PathBuf::from(rest)), config)?;
                let message = if app.language.starts_with("zh") {
                    format!("Session exported to {}", path.display())
                } else {
                    format!("Session exported to {}", path.display())
                };
                app.push_system_message(message);
            }
        }
        _ => {
            let message = if app.language.starts_with("zh") {
                format!("Unknown command: {command}. Use /help to view available commands.")
            } else {
                format!("Unknown command: {command}. Use /help to view available commands.")
            };
            app.push_system_message(message);
        }
    }

    Ok(true)
}

fn read_input(app: &mut AgentApp) -> Result<String> {
    app.input_buffer.clear();
    let mut frame = app.render();
    draw_input_prompt(&app.theme, &frame, &app.input_buffer)?;

    loop {
        match read()? {
            Event::Key(event)
                if matches!(event.kind, KeyEventKind::Press | KeyEventKind::Repeat) =>
            {
                if let Some(input) = handle_input_key_event(app, event)? {
                    return Ok(input);
                }
                frame = app.render();
                draw_input_prompt(&app.theme, &frame, &app.input_buffer)?;
            }
            Event::Mouse(event) => {
                handle_mouse_event(app, &frame, event);
                frame = app.render();
                draw_input_prompt(&app.theme, &frame, &app.input_buffer)?;
            }
            Event::Paste(text) => {
                app.input_buffer.push_str(
                    &text
                        .replace(['\r', '\n', '\t'], " ")
                        .chars()
                        .filter(|ch| !ch.is_control())
                        .collect::<String>(),
                );
                frame = app.render();
                draw_input_prompt(&app.theme, &frame, &app.input_buffer)?;
            }
            Event::Resize(_, _) => {
                frame = app.render();
                draw_input_prompt(&app.theme, &frame, &app.input_buffer)?;
            }
            _ => {}
        }
    }
}

fn handle_input_key_event(app: &mut AgentApp, event: KeyEvent) -> Result<Option<String>> {
    match event.code {
        KeyCode::Enter => {
            let input = std::mem::take(&mut app.input_buffer);
            print!("\x1b[?25l");
            io::stdout().flush()?;
            Ok(Some(input))
        }
        KeyCode::Backspace => {
            if let Some((index, _)) = app.input_buffer.grapheme_indices(true).next_back() {
                app.input_buffer.truncate(index);
            }
            Ok(None)
        }
        KeyCode::Tab => {
            if let Some(completed) = autocomplete_slash_command(&app.input_buffer) {
                app.input_buffer = completed;
            }
            Ok(None)
        }
        KeyCode::Esc => {
            app.input_buffer.clear();
            Ok(None)
        }
        KeyCode::Char(ch)
            if event.modifiers.contains(KeyModifiers::CONTROL) && ch.eq_ignore_ascii_case(&'c') =>
        {
            print!("\x1b[?25l");
            io::stdout().flush()?;
            Ok(Some("/quit".to_string()))
        }
        KeyCode::Char(ch)
            if !event
                .modifiers
                .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
        {
            app.input_buffer.push(ch);
            Ok(None)
        }
        _ => Ok(None),
    }
}

fn handle_mouse_event(app: &mut AgentApp, frame: &RenderFrame, event: MouseEvent) {
    let row = usize::from(event.row) + 1;
    let col = usize::from(event.column) + 1;
    let delta = match event.kind {
        MouseEventKind::ScrollUp => -(MOUSE_SCROLL_LINES as isize),
        MouseEventKind::ScrollDown => MOUSE_SCROLL_LINES as isize,
        _ => return,
    };

    if frame.chat_area.contains(row, col) {
        app.scroll_target_by(ScrollTarget::Chat, delta);
    } else if frame.log_area.is_some_and(|area| area.contains(row, col)) {
        app.scroll_target_by(ScrollTarget::Log, delta);
    }
}

fn split_agent_response(raw: &str) -> (String, Option<String>) {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return (String::new(), None);
    }
    let mut lines = trimmed.lines().collect::<Vec<_>>();
    if let Some(last) = lines.last().map(|line| line.trim()) {
        // Accept a full-width colon in model responses as well.
        for marker in ["Command:", "command:", "COMMAND:", "Command\u{FF1A}"] {
            if let Some(rest) = last.strip_prefix(marker) {
                let command = rest.trim().trim_matches('`').to_string();
                lines.pop();
                let body = lines.join("\n").trim().to_string();
                return (body, (!command.is_empty()).then_some(command));
            }
        }
    }
    (trimmed.to_string(), None)
}

fn help_text(language: &str) -> String {
    if language.starts_with("zh") {
        [
            "Available commands:",
            "/new <task>   create a new session and switch to it",
            "/switch <n>   switch to a session (also accepts /swtich)",
            "/chat up|down|top|bottom [n]  scroll the chat pane",
            "/log up|down|top|bottom [n]   scroll the log pane",
            "/clear        clear the active session messages",
            "/save         save the active session to .v-cli/vc/agent-sessions/",
            "/export <path> export the active session to a file",
            "/quit       exit the agent TUI",
        ]
        .join("\n")
    } else {
        [
            "Available commands:",
            "/new <task>   create a new session and switch to it",
            "/switch <n>   switch to a session (also accepts /swtich)",
            "/chat up|down|top|bottom [n]  scroll the chat pane",
            "/log up|down|top|bottom [n]   scroll the log pane",
            "/clear        clear the active session messages",
            "/save         save the active session to .v-cli/vc/agent-sessions/",
            "/export <path> export the active session to a file",
            "/quit         exit the agent TUI",
        ]
        .join("\n")
    }
}

fn text_for(language: &str, zh: &str, en: &str) -> String {
    if language.starts_with("zh") {
        zh.to_string()
    } else {
        en.to_string()
    }
}

struct ScreenGuard;

struct RenderFrame {
    prompt_row: usize,
    prompt_col: usize,
    prompt_width: usize,
    chat_area: Rect,
    log_area: Option<Rect>,
}

#[derive(Clone, Copy)]
struct Rect {
    top: usize,
    bottom: usize,
    left: usize,
    right: usize,
}

impl Rect {
    fn contains(self, row: usize, col: usize) -> bool {
        row >= self.top && row <= self.bottom && col >= self.left && col <= self.right
    }
}

impl ScreenGuard {
    fn enter() -> Self {
        let _ = enable_raw_mode();
        let _ = execute!(
            io::stdout(),
            EnterAlternateScreen,
            Clear(ClearType::All),
            MoveTo(0, 0),
            Hide,
            EnableMouseCapture,
            EnableBracketedPaste
        );
        let _ = io::stdout().flush();
        Self
    }
}

impl Drop for ScreenGuard {
    fn drop(&mut self) {
        let _ = execute!(
            io::stdout(),
            DisableMouseCapture,
            DisableBracketedPaste,
            Show,
            Clear(ClearType::All),
            MoveTo(0, 0),
            LeaveAlternateScreen
        );
        let _ = disable_raw_mode();
        let _ = io::stdout().flush();
    }
}

#[derive(Clone)]
struct AgentTheme {
    color_enabled: bool,
}

impl AgentTheme {
    fn new() -> Self {
        let ui = CliUi::new(Some("VC"));
        Self {
            color_enabled: ui.color_enabled,
        }
    }

    fn paint(&self, text: &str, color: u8, bold: bool) -> String {
        theme::paint(text, color, bold, self.color_enabled)
    }

    fn pad(&self, text: &str, width: usize) -> String {
        // Limit every rendered cell before padding: a long title, model name or
        // paste must never wrap a panel border onto the next terminal row.
        let clipped = if display_width(text) > width {
            clip_styled(text, width)
        } else {
            text.to_string()
        };
        format!(
            "{clipped}{}",
            " ".repeat(width.saturating_sub(display_width(&clipped)))
        )
    }

    fn wrap(&self, text: &str, width: usize) -> Vec<String> {
        if width == 0 {
            return vec![String::new()];
        }
        let mut lines = Vec::new();
        for raw in text.lines() {
            let safe = terminal_text(raw);
            let raw = safe.as_str();
            if raw.trim().is_empty() {
                lines.push(String::new());
                continue;
            }
            let mut current = String::new();
            for grapheme in raw.graphemes(true) {
                let candidate = format!("{current}{grapheme}");
                if measure_text_width(&candidate) > width && !current.is_empty() {
                    lines.push(std::mem::take(&mut current));
                }
                current.push_str(grapheme);
            }
            if !current.is_empty() {
                lines.push(current.trim_end().to_string());
            }
        }
        if lines.is_empty() {
            lines.push(String::new());
        }
        lines
    }
}

#[derive(Clone, Copy)]
enum SessionStatus {
    Idle,
    Thinking,
    Ready,
    Error,
}

impl SessionStatus {
    fn label(self, language: &str) -> String {
        match self {
            SessionStatus::Idle => text_for(language, "waiting", "waiting"),
            SessionStatus::Thinking => text_for(language, "running", "running"),
            SessionStatus::Ready => text_for(language, "ready", "ready"),
            SessionStatus::Error => text_for(language, "error", "error"),
        }
    }

    fn color(self) -> u8 {
        match self {
            SessionStatus::Idle => theme::colors::MUTED,
            SessionStatus::Thinking => theme::colors::AI,
            SessionStatus::Ready => theme::colors::SUCCESS,
            SessionStatus::Error => theme::colors::ERROR,
        }
    }

    fn short_label(self) -> &'static str {
        match self {
            SessionStatus::Idle => "waiting",
            SessionStatus::Thinking => "running",
            SessionStatus::Ready => "ready",
            SessionStatus::Error => "error",
        }
    }
}

#[derive(Clone, Copy)]
enum MessageRole {
    User,
    Agent,
    System,
}

struct ChatMessage {
    role: MessageRole,
    body: String,
    command: Option<String>,
}

#[derive(Clone, Copy)]
enum ScrollTarget {
    Chat,
    Log,
}

#[derive(Clone, Copy)]
enum ActivityTone {
    Success,
    Error,
    Ai,
    Muted,
}

impl ActivityTone {
    fn color(self) -> u8 {
        match self {
            ActivityTone::Success => theme::colors::SUCCESS,
            ActivityTone::Error => theme::colors::ERROR,
            ActivityTone::Ai => theme::colors::AI,
            ActivityTone::Muted => theme::colors::MUTED,
        }
    }
}

struct ActivityItem {
    session_id: usize,
    at: Duration,
    tone: ActivityTone,
    message: String,
}

struct AgentSession {
    id: usize,
    title: String,
    task: String,
    messages: Vec<ChatMessage>,
    status: SessionStatus,
    last_command: Option<String>,
    chat_scroll: usize,
    chat_stick_to_bottom: bool,
}

struct AgentApp {
    sessions: Vec<AgentSession>,
    active_index: usize,
    activity: Vec<ActivityItem>,
    started_at: Instant,
    theme: AgentTheme,
    model_label: String,
    profile_label: String,
    language: String,
    current_path: PathBuf,
    project_root: PathBuf,
    project_name: String,
    input_buffer: String,
    log_scroll: usize,
    log_stick_to_bottom: bool,
    should_exit: bool,
}

struct LayoutMetrics {
    content_width: usize,
    body_height: usize,
    show_sidebar: bool,
    left_outer_width: usize,
    sidebar_outer_width: usize,
    sidebar_width: usize,
    left_width: usize,
    input_height: usize,
    message_height: usize,
    log_height: usize,
    prompt_row: usize,
    prompt_col: usize,
    body_row_start: usize,
    left_col_start: usize,
    right_col_start: usize,
}

struct Viewport {
    lines: Vec<String>,
    start: usize,
    total: usize,
}

impl AgentApp {
    fn new(config: &LoadedConfig, initial_task: &str) -> Self {
        let resolved = config.resolve_ai_settings();
        let profile_label = resolved
            .active_profile_name
            .clone()
            .unwrap_or_else(|| format!("{}/{}", resolved.provider, resolved.model));
        let title = if initial_task.trim().is_empty() {
            text_for(config.language(), "Main Session", "Main Session")
        } else {
            summarize_title(initial_task)
        };
        let session = AgentSession {
            id: 1,
            title,
            task: initial_task.trim().to_string(),
            messages: Vec::new(),
            status: SessionStatus::Idle,
            last_command: None,
            chat_scroll: 0,
            chat_stick_to_bottom: true,
        };
        let project_name = config
            .project_root
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("workspace")
            .to_string();
        let current_path = std::env::current_dir().unwrap_or_else(|_| config.project_root.clone());

        let mut app = Self {
            sessions: vec![session],
            active_index: 0,
            activity: Vec::new(),
            started_at: Instant::now(),
            theme: AgentTheme::new(),
            model_label: format!("{}/{}", resolved.provider, resolved.model),
            profile_label,
            language: config.language().to_string(),
            current_path,
            project_root: config.project_root.clone(),
            project_name,
            input_buffer: String::new(),
            log_scroll: 0,
            log_stick_to_bottom: true,
            should_exit: false,
        };
        app.push_activity(
            1,
            ActivityTone::Muted,
            text_for(
                &app.language,
                "Agent TUI is now controlling the terminal.",
                "Agent TUI is now controlling the terminal.",
            ),
        );
        app.push_activity(
            1,
            ActivityTone::Ai,
            if initial_task.trim().is_empty() {
                text_for(
                    &app.language,
                    "Waiting for the first task.",
                    "Waiting for the first task.",
                )
            } else {
                text_for(
                    &app.language,
                    "Loaded the initial task.",
                    "Loaded the initial task.",
                )
            },
        );
        app
    }

    fn active_session(&self) -> &AgentSession {
        &self.sessions[self.active_index]
    }

    fn active_session_mut(&mut self) -> &mut AgentSession {
        &mut self.sessions[self.active_index]
    }

    fn push_user_message(&mut self, body: String) {
        let session_id = self.active_session().id;
        self.active_session_mut().messages.push(ChatMessage {
            role: MessageRole::User,
            body: body.clone(),
            command: None,
        });
        self.active_session_mut().chat_stick_to_bottom = true;
        if self.active_session().task.trim().is_empty() {
            self.active_session_mut().task = body.clone();
            self.active_session_mut().title = summarize_title(&body);
        }
        self.push_activity(
            session_id,
            ActivityTone::Muted,
            if self.language.starts_with("zh") {
                format!("User sent: {}", one_line(&body, 48))
            } else {
                format!("User sent: {}", one_line(&body, 48))
            },
        );
    }

    fn push_agent_message(&mut self, body: String, command: Option<String>) {
        let session = self.active_session_mut();
        session.last_command = command.clone();
        session.chat_stick_to_bottom = true;
        session.messages.push(ChatMessage {
            role: MessageRole::Agent,
            body,
            command,
        });
    }

    fn push_system_message(&mut self, body: String) {
        self.active_session_mut().chat_stick_to_bottom = true;
        self.active_session_mut().messages.push(ChatMessage {
            role: MessageRole::System,
            body,
            command: None,
        });
    }

    fn push_activity(&mut self, session_id: usize, tone: ActivityTone, message: String) {
        self.activity.push(ActivityItem {
            session_id,
            at: self.started_at.elapsed(),
            tone,
            message,
        });
        if self.log_stick_to_bottom {
            self.log_scroll = usize::MAX;
        }
        if self.activity.len() > MAX_ACTIVITY_ITEMS {
            let overflow = self.activity.len() - MAX_ACTIVITY_ITEMS;
            self.activity.drain(0..overflow);
        }
    }

    fn create_session(&mut self, task: &str) {
        let id = self.sessions.len() + 1;
        self.sessions.push(AgentSession {
            id,
            title: summarize_title(task),
            task: task.trim().to_string(),
            messages: Vec::new(),
            status: SessionStatus::Idle,
            last_command: None,
            chat_scroll: 0,
            chat_stick_to_bottom: true,
        });
        self.active_index = self.sessions.len() - 1;
        self.push_activity(
            id,
            ActivityTone::Success,
            format!("Created and switched to session [{id}]."),
        );
    }

    fn switch_session(&mut self, id: usize) {
        if let Some(index) = self.sessions.iter().position(|session| session.id == id) {
            self.active_index = index;
            self.push_activity(
                id,
                ActivityTone::Muted,
                format!("Switched to session [{id}]."),
            );
        } else {
            let message = format!("Session [{id}] was not found.");
            self.push_system_message(message);
        }
    }

    fn compute_layout(&self) -> LayoutMetrics {
        let (cols, rows) = terminal_size().unwrap_or((80, 24));
        compute_layout_for_size(usize::from(rows), usize::from(cols))
    }

    fn max_scroll_offset(&self, target: ScrollTarget, layout: &LayoutMetrics) -> usize {
        match target {
            ScrollTarget::Chat => self
                .collect_chat_lines(layout.left_width)
                .len()
                .saturating_sub(layout.message_height),
            ScrollTarget::Log => self
                .collect_log_lines(layout.sidebar_width)
                .len()
                .saturating_sub(layout.log_height),
        }
    }

    fn scroll_target_by(&mut self, target: ScrollTarget, delta: isize) {
        let layout = self.compute_layout();
        let max_offset = self.max_scroll_offset(target, &layout);
        let (scroll, stick) = match target {
            ScrollTarget::Chat => {
                let session = self.active_session_mut();
                (&mut session.chat_scroll, &mut session.chat_stick_to_bottom)
            }
            ScrollTarget::Log => (&mut self.log_scroll, &mut self.log_stick_to_bottom),
        };

        let current = if *stick {
            max_offset
        } else {
            (*scroll).min(max_offset)
        };

        if delta.is_negative() {
            *scroll = current.saturating_sub(delta.unsigned_abs());
            *stick = false;
        } else {
            let next = current.saturating_add(delta as usize).min(max_offset);
            *scroll = next;
            *stick = next >= max_offset;
        }
    }

    fn apply_scroll_command(&mut self, target: ScrollTarget, args: &str) -> Option<String> {
        let layout = self.compute_layout();
        let mut parts = args.split_whitespace();
        let action = parts.next().unwrap_or_default().to_ascii_lowercase();
        let count = parts
            .next()
            .and_then(|value| value.parse::<usize>().ok())
            .unwrap_or(5);

        if action.is_empty() {
            return Some(text_for(
                &self.language,
                "Usage: /chat up|down|top|bottom [n] or /log up|down|top|bottom [n]",
                "Usage: /chat up|down|top|bottom [n] or /log up|down|top|bottom [n]",
            ));
        }

        let max_offset = self.max_scroll_offset(target, &layout);

        let (scroll, stick) = match target {
            ScrollTarget::Chat => {
                let session = self.active_session_mut();
                (&mut session.chat_scroll, &mut session.chat_stick_to_bottom)
            }
            ScrollTarget::Log => (&mut self.log_scroll, &mut self.log_stick_to_bottom),
        };

        let current = if *stick {
            max_offset
        } else {
            (*scroll).min(max_offset)
        };

        match action.as_str() {
            "top" => {
                *scroll = 0;
                *stick = false;
            }
            "bottom" | "end" => {
                *scroll = max_offset;
                *stick = true;
            }
            "up" | "prev" => {
                *scroll = current.saturating_sub(count);
                *stick = false;
            }
            "down" | "next" => {
                let next = current.saturating_add(count).min(max_offset);
                *scroll = next;
                *stick = next >= max_offset;
            }
            _ => {
                return Some(text_for(
                    &self.language,
                    "Supported scroll actions are up / down / top / bottom.",
                    "Supported scroll actions are up / down / top / bottom.",
                ));
            }
        }

        None
    }

    fn collect_chat_lines(&self, width: usize) -> Vec<String> {
        let session = self.active_session();
        let mut lines = Vec::new();

        if session.messages.is_empty() {
            return self.theme.wrap(
                &text_for(
                    &self.language,
                    "The agent session is ready. Type a task directly, or use /new to create parallel sessions.",
                    "The agent session is ready. Type a task directly, or use /new to create parallel sessions.",
                ),
                width.saturating_sub(2),
            );
        }

        for message in &session.messages {
            lines.extend(self.render_message(message, width));
            lines.push(String::new());
        }

        while lines.last().is_some_and(|line| line.is_empty()) {
            lines.pop();
        }
        lines
    }

    fn collect_log_lines(&self, width: usize) -> Vec<String> {
        let mut lines = Vec::new();
        for item in &self.activity {
            let entry = format!(
                "{} [{}] {}",
                format_elapsed(item.at),
                item.session_id,
                item.message
            );
            lines.extend(
                self.theme
                    .wrap(&entry, width)
                    .into_iter()
                    .map(|line| self.theme.paint(&line, item.tone.color(), false)),
            );
        }
        if lines.is_empty() {
            lines.push(text_for(
                &self.language,
                "No log entries yet.",
                "No log entries yet.",
            ));
        }
        lines
    }

    fn build_viewport(
        &self,
        lines: Vec<String>,
        height: usize,
        requested_offset: usize,
        stick_to_bottom: bool,
    ) -> Viewport {
        let total = lines.len();
        let max_offset = total.saturating_sub(height);
        let start = if stick_to_bottom {
            max_offset
        } else {
            requested_offset.min(max_offset)
        };
        let mut visible = lines[start..(start + height).min(total)].to_vec();
        while visible.len() < height {
            visible.push(String::new());
        }
        Viewport {
            lines: visible,
            start,
            total,
        }
    }

    fn build_prompt_for_active(&self) -> String {
        let session = self.active_session();
        let history = session
            .messages
            .iter()
            .rev()
            .take(10)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .map(|message| match message.role {
                MessageRole::User => format!("User: {}", message.body),
                MessageRole::Agent => {
                    let mut rendered = format!("Agent: {}", message.body);
                    if let Some(command) = &message.command {
                        rendered.push_str(&format!("\nAgent Command: {command}"));
                    }
                    rendered
                }
                MessageRole::System => format!("System: {}", message.body),
            })
            .collect::<Vec<_>>()
            .join("\n\n");

        format!(
            "Workspace root:\n{}\n\nProject:\n{}\n\nSession title:\n{}\n\nSession task:\n{}\n\nRecent conversation:\n{}\n",
            self.project_root.display(),
            self.project_name,
            session.title,
            if session.task.trim().is_empty() {
                "(not set)"
            } else {
                session.task.as_str()
            },
            if history.trim().is_empty() {
                "(empty)"
            } else {
                history.as_str()
            }
        )
    }

    fn save_active_session(
        &mut self,
        explicit_path: Option<PathBuf>,
        config: &LoadedConfig,
    ) -> Result<PathBuf> {
        let session = self.active_session();
        let output_path = if let Some(path) = explicit_path {
            path
        } else {
            let dir = config.project_root.join(".vc").join("agent-sessions");
            fs::create_dir_all(&dir)
                .with_context(|| format!("failed to create {}", dir.display()))?;
            dir.join(format!(
                "{}-{}.md",
                slugify(&session.title),
                unix_timestamp()
            ))
        };
        if let Some(parent) = output_path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent).with_context(|| {
                    format!("failed to create parent directory {}", parent.display())
                })?;
            }
        }
        fs::write(&output_path, self.render_session_markdown(session))
            .with_context(|| format!("failed to write {}", output_path.display()))?;
        self.push_activity(
            session.id,
            ActivityTone::Success,
            if self.language.starts_with("zh") {
                format!("Session written to {}", output_path.display())
            } else {
                format!("Session written to {}", output_path.display())
            },
        );
        Ok(output_path)
    }

    fn render_session_markdown(&self, session: &AgentSession) -> String {
        let mut out = String::new();
        out.push_str(&format!("# {}\n\n", session.title));
        out.push_str(&format!("Project: `{}`\n\n", self.project_root.display()));
        if !session.task.trim().is_empty() {
            out.push_str("## Task\n\n");
            out.push_str(session.task.trim());
            out.push_str("\n\n");
        }
        out.push_str("## Messages\n\n");
        for message in &session.messages {
            let role = match message.role {
                MessageRole::User => "User",
                MessageRole::Agent => "Agent",
                MessageRole::System => "System",
            };
            out.push_str(&format!("### {role}\n\n{}\n\n", message.body.trim()));
            if let Some(command) = &message.command {
                out.push_str(&format!("Command: `{command}`\n\n"));
            }
        }
        out
    }

    fn render(&self) -> RenderFrame {
        let (cols, rows) = terminal_size().unwrap_or((80, 24));
        let (buffer, frame) = self.render_at_size(rows as usize, cols as usize);
        print!("{buffer}");
        let _ = io::stdout().flush();
        frame
    }

    /// Compose a complete frame independently of the terminal for geometry tests.
    fn render_at_size(&self, rows: usize, cols: usize) -> (String, RenderFrame) {
        if rows < 16 || cols < 32 {
            return self.render_compact(rows.max(1), cols.max(1));
        }
        let layout = compute_layout_for_size(rows, cols);
        let mut buffer = String::with_capacity(8192);

        // Synchronized output is ignored safely by terminals without CSI 2026.
        buffer.push_str("\x1b[?2026h\x1b[?25l\x1b[H");

        buffer.push_str(&self.render_screen_line(
            &self.render_topbar(layout.content_width),
            layout.content_width,
        ));
        buffer.push_str("\r\n");

        buffer.push_str(&self.render_screen_line(
            &self.render_tabs(layout.content_width),
            layout.content_width,
        ));
        buffer.push_str("\r\n");

        buffer.push_str(&self.render_screen_line(
            &self.theme.paint(
                &"─".repeat(layout.content_width),
                theme::colors::MUTED,
                false,
            ),
            layout.content_width,
        ));
        buffer.push_str("\r\n");

        let left_lines = self.render_chat_column(&layout);
        let right_lines = layout.show_sidebar.then(|| self.render_sidebar(&layout));
        for index in 0..layout.body_height {
            let left = left_lines.get(index).cloned().unwrap_or_default();
            let mut row = self.render_panel_line(&left, layout.left_width);
            if let Some(lines) = &right_lines {
                let right = lines.get(index).cloned().unwrap_or_default();
                row.push_str(&" ".repeat(COLUMN_GAP));
                row.push_str(&self.render_panel_line(&right, layout.sidebar_width));
            }
            buffer.push_str(&self.render_screen_line(&row, layout.content_width));
            buffer.push_str("\r\n");
        }

        buffer.push_str(&self.render_screen_line(
            &self.theme.paint(
                &"─".repeat(layout.content_width),
                theme::colors::MUTED,
                false,
            ),
            layout.content_width,
        ));
        buffer.push_str("\r\n");

        buffer.push_str(
            &self.render_screen_line(&self.render_statusbar(&layout), layout.content_width),
        );
        // Do not print a newline after the bottom row (which can scroll).
        buffer.push_str("\x1b[?2026l");

        let frame = RenderFrame {
            prompt_row: layout.prompt_row,
            prompt_col: layout.prompt_col,
            prompt_width: layout.left_width,
            chat_area: Rect {
                top: layout.body_row_start,
                bottom: layout.body_row_start + CHAT_HEADER_HEIGHT + layout.message_height - 1,
                left: layout.left_col_start,
                right: layout.left_col_start + layout.left_outer_width - 1,
            },
            log_area: layout.show_sidebar.then_some(Rect {
                top: layout.body_row_start,
                bottom: layout.body_row_start + LOG_HEADER_HEIGHT + layout.log_height - 1,
                left: layout.right_col_start,
                right: layout.right_col_start + layout.sidebar_outer_width - 1,
            }),
        };
        (buffer, frame)
    }

    fn render_compact(&self, rows: usize, cols: usize) -> (String, RenderFrame) {
        let content_width = cols.saturating_sub(1);
        let mut buffer = String::from("\x1b[?2026h\x1b[?25l\x1b[H");
        for row in 1..=rows {
            let line = match row {
                1 => one_line("vc agent · terminal too small", content_width),
                2 => one_line("Resize to at least 32x16", content_width),
                _ => String::new(),
            };
            buffer.push_str(&format!("{}\x1b[K", self.theme.pad(&line, content_width)));
            if row < rows {
                buffer.push_str("\r\n");
            }
        }
        buffer.push_str("\x1b[?2026l");
        let frame = RenderFrame {
            prompt_row: rows,
            prompt_col: 1,
            prompt_width: content_width,
            chat_area: Rect {
                top: 0,
                bottom: 0,
                left: 0,
                right: 0,
            },
            log_area: None,
        };
        (buffer, frame)
    }

    fn render_topbar(&self, width: usize) -> String {
        let session = self.active_session();
        let left = format!(
            "{}  {}  {}",
            self.theme.paint("#", theme::colors::AI, true),
            self.theme.paint("vc agent", theme::colors::SUCCESS, true),
            self.theme.paint(
                &terminal_text(&self.project_name),
                theme::colors::MUTED,
                false
            )
        );
        let right = format!(
            "{}  {}",
            self.theme.paint(
                &terminal_text(&self.model_label),
                theme::colors::INFO,
                false
            ),
            self.theme.paint(
                &session.status.label(&self.language),
                session.status.color(),
                true
            )
        );
        join_lr(&self.theme, &left, &right, width)
    }

    fn render_tabs(&self, width: usize) -> String {
        let mut tabs = Vec::new();
        for (index, session) in self.sessions.iter().enumerate() {
            let label = if index == self.active_index {
                format!(">[{}] {} ACTIVE", session.id, one_line(&session.title, 16))
            } else {
                format!(" [{}] {}", session.id, one_line(&session.title, 18))
            };
            tabs.push(if index == self.active_index {
                self.theme.paint(&label, theme::colors::SUCCESS, true)
            } else {
                self.theme.paint(&label, theme::colors::MUTED, false)
            });
        }
        let left = tabs.join("  ");
        let right = self.theme.paint(
            "/new /switch /save /export /quit",
            theme::colors::MUTED,
            false,
        );
        join_lr(&self.theme, &left, &right, width)
    }

    fn render_chat_column(&self, layout: &LayoutMetrics) -> Vec<String> {
        let session = self.active_session();
        let chat_lines = self.collect_chat_lines(layout.left_width);
        let viewport = self.build_viewport(
            chat_lines,
            layout.message_height,
            session.chat_scroll,
            session.chat_stick_to_bottom,
        );
        let mut lines = Vec::new();

        let state = self
            .theme
            .paint(session.status.short_label(), session.status.color(), true);
        let title_width = layout
            .left_width
            .saturating_sub(display_width(&state) + 1)
            .max(1);
        let title_prefix = format!("[{}] ", session.id);
        let title = format!(
            "{title_prefix}{}",
            one_line(
                &session.title,
                title_width
                    .saturating_sub(display_width(&title_prefix))
                    .max(1),
            )
        );
        lines.push(join_lr(
            &self.theme,
            &self.theme.paint(&title, theme::colors::AI, true),
            &state,
            layout.left_width,
        ));
        lines.push(self.theme.paint(
            &one_line(
                &format!(
                    "{} {}  ·  {} {}/{}",
                    text_for(&self.language, "Task:", "Task:"),
                    if session.task.trim().is_empty() {
                        text_for(
                            &self.language,
                            "waiting for first input",
                            "waiting for first input",
                        )
                    } else {
                        one_line(&session.task, layout.left_width.saturating_sub(28))
                    },
                    text_for(&self.language, "Chat", "Chat"),
                    if viewport.total == 0 {
                        0
                    } else {
                        viewport.start + 1
                    },
                    viewport.total
                ),
                layout.left_width,
            ),
            theme::colors::MUTED,
            false,
        ));
        lines.extend(self.render_chat_command_hints(layout.left_width));
        lines.push(self.theme.paint(
            &"─".repeat(layout.left_width.min(48)),
            theme::colors::MUTED,
            false,
        ));
        lines.extend(viewport.lines);
        lines.push(self.theme.paint(
            &"─".repeat(layout.left_width.min(48)),
            theme::colors::MUTED,
            false,
        ));
        lines.extend(self.render_input_panel(layout.left_width, layout.input_height));
        lines.truncate(layout.body_height);
        while lines.len() < layout.body_height {
            lines.push(String::new());
        }
        lines
    }

    fn render_chat_command_hints(&self, width: usize) -> Vec<String> {
        let hints = if self.language.starts_with("zh") {
            [
                "/new <task> create and switch session · /switch <n> switch session",
                "/chat up|down [n] page chat up/down · /chat top|bottom jump to start/end",
                "/log up|down [n] page log up/down · /log top|bottom jump to start/end",
                "/save persist session · /export <path> export Markdown · /clear reset · /quit exit",
            ]
        } else {
            [
                "/new <task> create and switch session · /switch <n> switch session",
                "/chat up|down [n] page chat up/down · /chat top|bottom jump to start/end",
                "/log up|down [n] page log up/down · /log top|bottom jump to start/end",
                "/save persist session · /export <path> export Markdown · /clear reset · /quit exit",
            ]
        };

        hints
            .into_iter()
            .map(|hint| {
                self.theme
                    .paint(&one_line(hint, width), theme::colors::MUTED, false)
            })
            .collect()
    }

    fn render_message(&self, message: &ChatMessage, width: usize) -> Vec<String> {
        let (label, color) = match message.role {
            MessageRole::User => ("U", theme::colors::SUCCESS),
            MessageRole::Agent => ("AI", theme::colors::AI),
            MessageRole::System => ("SYS", theme::colors::WARNING),
        };
        let prefix = self.theme.paint(&format!("[{label}]"), color, true);
        let body_width = width.saturating_sub(6);
        let wrapped = self.theme.wrap(&message.body, body_width);
        let mut lines = Vec::new();
        for (index, line) in wrapped.into_iter().enumerate() {
            if index == 0 {
                lines.push(format!("{prefix} {line}"));
            } else {
                lines.push(format!("     {line}"));
            }
        }
        if let Some(command) = &message.command {
            let label = self.theme.paint(
                &text_for(&self.language, "Command", "Command"),
                theme::colors::WARNING,
                true,
            );
            let command_lines = self.theme.wrap(command, body_width.saturating_sub(2));
            if let Some(first) = command_lines.first() {
                lines.push(format!("     {} {}", label, first));
            }
            for line in command_lines.iter().skip(1) {
                lines.push(format!("            {line}"));
            }
        }
        lines
    }

    fn render_sidebar(&self, layout: &LayoutMetrics) -> Vec<String> {
        let viewport = self.build_viewport(
            self.collect_log_lines(layout.sidebar_width),
            layout.log_height,
            self.log_scroll,
            self.log_stick_to_bottom,
        );
        let mut lines = Vec::new();
        lines.push(join_lr(
            &self.theme,
            &self.theme.paint("Logs", theme::colors::INFO, true),
            &self.theme.paint(
                &format!(
                    "{}/{}",
                    if viewport.total == 0 {
                        0
                    } else {
                        viewport.start + 1
                    },
                    viewport.total
                ),
                theme::colors::MUTED,
                false,
            ),
            layout.sidebar_width,
        ));
        lines.push(self.theme.paint(
            &one_line("/log up <n>   /log down <n>", layout.sidebar_width),
            theme::colors::MUTED,
            false,
        ));
        lines.extend(viewport.lines);
        lines.push(self.theme.paint(
            &"─".repeat(layout.sidebar_width.min(24)),
            theme::colors::MUTED,
            false,
        ));
        lines.extend(self.render_agents_panel(layout.sidebar_width, layout.input_height));
        while lines.len() < layout.body_height {
            lines.push(String::new());
        }
        lines.truncate(layout.body_height);
        lines
    }

    fn render_agents_panel(&self, width: usize, panel_height: usize) -> Vec<String> {
        let mut lines = Vec::new();
        lines.push(self.theme.paint("Agents", theme::colors::INFO, true));
        if panel_height == 1 {
            return lines;
        }

        lines.push(self.theme.paint(
            &one_line("/log down <n>   /switch <n>", width),
            theme::colors::MUTED,
            false,
        ));

        let visible_slots = panel_height.saturating_sub(lines.len());
        if visible_slots == 0 {
            lines.truncate(panel_height);
            return lines;
        }

        let summary_slot = usize::from(self.sessions.len() > visible_slots && visible_slots >= 2);
        let session_slots = visible_slots.saturating_sub(summary_slot).max(1);
        let max_start = self.sessions.len().saturating_sub(session_slots);
        let start = self
            .active_index
            .saturating_sub(session_slots / 2)
            .min(max_start);
        let end = (start + session_slots).min(self.sessions.len());

        for index in start..end {
            lines.push(self.render_agent_list_item(index, width));
        }

        let hidden = self
            .sessions
            .len()
            .saturating_sub(end.saturating_sub(start));
        if summary_slot == 1 && hidden > 0 && lines.len() < panel_height {
            lines.push(self.theme.paint(
                &one_line(
                    &format!(
                        "… +{} {}",
                        hidden,
                        text_for(&self.language, "hidden", "hidden")
                    ),
                    width,
                ),
                theme::colors::MUTED,
                false,
            ));
        }

        while lines.len() < panel_height {
            lines.push(String::new());
        }
        lines.truncate(panel_height);
        lines
    }

    fn render_agent_list_item(&self, index: usize, width: usize) -> String {
        let session = &self.sessions[index];
        let status_label = session.status.short_label();
        let marker = if index == self.active_index {
            self.theme.paint("●", theme::colors::SUCCESS, true)
        } else {
            self.theme.paint("○", theme::colors::MUTED, false)
        };
        let status = self.theme.paint(status_label, session.status.color(), true);
        let prefix = format!("{} {} [{}] ", "•", status_label, session.id);
        let title_width = width.saturating_sub(display_width(&prefix)).max(4);
        let id_and_title = if index == self.active_index {
            self.theme.paint(
                &format!("[{}] {}", session.id, one_line(&session.title, title_width)),
                theme::colors::SUCCESS,
                true,
            )
        } else {
            self.theme.paint(
                &format!("[{}] {}", session.id, one_line(&session.title, title_width)),
                theme::colors::MUTED,
                false,
            )
        };
        format!("{marker} {status} {id_and_title}")
    }

    fn render_input_panel(&self, width: usize, input_height: usize) -> Vec<String> {
        let mut lines = Vec::new();
        let title = self.theme.paint(
            &text_for(&self.language, "Input", "Input"),
            theme::colors::INFO,
            true,
        );
        let subtitle = self.theme.paint(
            &format!(
                "({})",
                one_line(
                    "Type a task or command, then press Enter to send",
                    width.saturating_sub(8)
                )
            ),
            theme::colors::MUTED,
            false,
        );
        lines.push(format!("{} {}", title, subtitle));
        lines.extend(self.render_input_command_suggestions(width, input_height.saturating_sub(1)));
        while lines.len() < input_height {
            lines.push(String::new());
        }
        lines.truncate(input_height);
        lines
    }

    fn render_input_command_suggestions(
        &self,
        width: usize,
        available_lines: usize,
    ) -> Vec<String> {
        if available_lines == 0 {
            return Vec::new();
        }

        let suggestions = matching_slash_commands(&self.input_buffer);
        if suggestions.is_empty() {
            if self.input_buffer.trim_start().starts_with('/') {
                return vec![self.theme.paint(
                    &one_line(
                        &text_for(
                            &self.language,
                            "No matching command. Use /help for the full list.",
                            "No matching command. Use /help for the full list.",
                        ),
                        width,
                    ),
                    theme::colors::WARNING,
                    false,
                )];
            }
            return Vec::new();
        }

        suggestions
            .into_iter()
            .take(available_lines)
            .enumerate()
            .map(|(index, hint)| {
                let line = format!(
                    "{}  {}",
                    hint.usage,
                    text_for(&self.language, hint.note_zh, hint.note_en)
                );
                self.theme.paint(
                    &one_line(&line, width),
                    if index == 0 {
                        theme::colors::SUCCESS
                    } else {
                        theme::colors::MUTED
                    },
                    index == 0,
                )
            })
            .collect()
    }

    fn render_statusbar(&self, layout: &LayoutMetrics) -> String {
        let session = self.active_session();
        let left = self.theme.paint(
            &join_lr(
                &self.theme,
                &format!(
                    "{} {}",
                    text_for(&self.language, "Path:", "Path:"),
                    terminal_text(&self.current_path.display().to_string())
                ),
                &format!("AI {}", terminal_text(&self.profile_label)),
                layout.left_width,
            ),
            theme::colors::MUTED,
            false,
        );
        if layout.show_sidebar {
            let right = self.theme.paint(
                &one_line(
                    &format!(
                        "{} [{}] · {}/{}",
                        text_for(&self.language, "Session", "Session"),
                        session.id,
                        self.active_index + 1,
                        self.sessions.len()
                    ),
                    layout.sidebar_width,
                ),
                theme::colors::SUCCESS,
                true,
            );
            return format!(
                "{}{}{}",
                self.render_panel_line(&left, layout.left_width),
                " ".repeat(COLUMN_GAP),
                self.render_panel_line(&right, layout.sidebar_width)
            );
        }

        let right = self.theme.paint(
            &format!(
                "{} [{}] · {}/{}",
                text_for(&self.language, "Session", "Session"),
                session.id,
                self.active_index + 1,
                self.sessions.len()
            ),
            theme::colors::SUCCESS,
            true,
        );
        self.render_panel_line(
            &join_lr(&self.theme, &left, &right, layout.left_width),
            layout.left_width,
        )
    }

    fn render_screen_line(&self, line: &str, width: usize) -> String {
        format!(
            "{}{}\x1b[K",
            " ".repeat(SCREEN_PADDING_X),
            self.theme.pad(line, width),
        )
    }

    fn render_panel_line(&self, line: &str, inner_width: usize) -> String {
        format!(
            "{}{}{}{}{}",
            self.theme.paint(SPLIT_BORDER, theme::colors::MUTED, false),
            " ".repeat(PANEL_PADDING_X),
            self.theme.pad(line, inner_width),
            " ".repeat(PANEL_PADDING_X),
            self.theme.paint(SPLIT_BORDER, theme::colors::MUTED, false),
        )
    }
}

struct SlashCommandHint {
    usage: &'static str,
    note_zh: &'static str,
    note_en: &'static str,
}

const SLASH_COMMAND_HINTS: [SlashCommandHint; 11] = [
    SlashCommandHint {
        usage: "/new <task>",
        note_zh: "create and switch to a session",
        note_en: "create and switch to a session",
    },
    SlashCommandHint {
        usage: "/switch <n>",
        note_zh: "switch to a session",
        note_en: "switch to a session",
    },
    SlashCommandHint {
        usage: "/chat up <n>",
        note_zh: "scroll chat up by n lines",
        note_en: "scroll chat up by n lines",
    },
    SlashCommandHint {
        usage: "/chat down <n>",
        note_zh: "scroll chat down by n lines",
        note_en: "scroll chat down by n lines",
    },
    SlashCommandHint {
        usage: "/log up <n>",
        note_zh: "scroll logs up by n lines",
        note_en: "scroll logs up by n lines",
    },
    SlashCommandHint {
        usage: "/log down <n>",
        note_zh: "scroll logs down by n lines",
        note_en: "scroll logs down by n lines",
    },
    SlashCommandHint {
        usage: "/save",
        note_zh: "save the current session",
        note_en: "save the current session",
    },
    SlashCommandHint {
        usage: "/export <path>",
        note_zh: "export the current session",
        note_en: "export the current session",
    },
    SlashCommandHint {
        usage: "/clear",
        note_zh: "clear the current session",
        note_en: "clear the current session",
    },
    SlashCommandHint {
        usage: "/help",
        note_zh: "show the full command reference",
        note_en: "show the full command reference",
    },
    SlashCommandHint {
        usage: "/quit",
        note_zh: "exit the agent TUI",
        note_en: "exit the agent TUI",
    },
];

fn matching_slash_commands(input: &str) -> Vec<&'static SlashCommandHint> {
    let query = input.trim_start();
    if !query.starts_with('/') {
        return Vec::new();
    }

    let query = query.to_ascii_lowercase();
    let command_prefix = query.split_whitespace().next().unwrap_or_default();
    let needs_full_prefix_match = query.contains(' ');

    SLASH_COMMAND_HINTS
        .iter()
        .filter(|hint| {
            let usage = hint.usage.to_ascii_lowercase();
            let usage_command = usage.split_whitespace().next().unwrap_or_default();
            if needs_full_prefix_match {
                usage.starts_with(&query)
            } else {
                usage.starts_with(&query) || usage_command.starts_with(command_prefix)
            }
        })
        .collect()
}

fn autocomplete_slash_command(input: &str) -> Option<String> {
    let query = input.trim();
    if !query.starts_with('/') {
        return None;
    }

    let hint = matching_slash_commands(query).into_iter().next()?;
    Some(hint.usage.to_string())
}

fn draw_input_prompt(theme: &AgentTheme, frame: &RenderFrame, input: &str) -> Result<()> {
    if frame.prompt_width < 4 {
        return Ok(());
    }
    let prompt = "▶ ";
    let visible = visible_input_tail(&terminal_text(input), frame.prompt_width.saturating_sub(3));
    let cursor_col = frame.prompt_col + 2 + display_width(&visible);
    let content = format!(
        "{}{}",
        theme.paint(prompt, theme::colors::SUCCESS, true),
        visible
    );
    print!(
        "\x1b[{};{}H{}\x1b[{};{}H\x1b[?25h",
        frame.prompt_row,
        frame.prompt_col,
        theme.pad(&content, frame.prompt_width),
        frame.prompt_row,
        cursor_col
    );
    io::stdout().flush()?;
    Ok(())
}

fn visible_input_tail(input: &str, max_width: usize) -> String {
    if max_width == 0 {
        return String::new();
    }
    if measure_text_width(input) <= max_width {
        return input.to_string();
    }

    let mut tail = String::new();
    for grapheme in input.graphemes(true).rev() {
        let candidate = format!("{grapheme}{tail}");
        if measure_text_width(&candidate) + 1 > max_width {
            break;
        }
        tail = candidate;
    }
    format!("…{tail}")
}

fn compute_layout_for_size(rows: usize, cols: usize) -> LayoutMetrics {
    let width = cols.max(1);
    let height = rows.max(1);
    let body_height = height.saturating_sub(HEADER_HEIGHT + FOOTER_HEIGHT).max(1);
    // Leave the last column empty: printing in the bottom-right cell triggers
    // automatic wrap/scroll in many terminals, even on the alternate screen.
    let content_width = width.saturating_sub(SCREEN_PADDING_X * 2 + 1).max(1);
    let min_left_outer_width = MIN_LEFT_WIDTH + PANEL_BORDER_WIDTH * 2 + PANEL_PADDING_X * 2;
    let show_sidebar = width > SIDEBAR_BREAKPOINT_WIDTH
        && content_width > SIDEBAR_OUTER_WIDTH + COLUMN_GAP + min_left_outer_width;
    let sidebar_outer_width = if show_sidebar { SIDEBAR_OUTER_WIDTH } else { 0 };
    let sidebar_width = SIDEBAR_OUTER_WIDTH
        .saturating_sub(PANEL_BORDER_WIDTH * 2 + PANEL_PADDING_X * 2)
        .max(1);
    let left_outer_width = content_width
        .saturating_sub(sidebar_outer_width + if show_sidebar { COLUMN_GAP } else { 0 })
        .max(1);
    let left_width = left_outer_width
        .saturating_sub(PANEL_BORDER_WIDTH * 2 + PANEL_PADDING_X * 2)
        .max(1);

    let preferred_input_height = body_height.saturating_mul(28) / 100;
    let max_input_height = body_height
        .saturating_sub(CHAT_HEADER_HEIGHT + SECTION_DIVIDER_HEIGHT + 1)
        .max(1);
    let min_input_height = 4.min(max_input_height);
    let input_height = preferred_input_height
        .max(min_input_height)
        .min(max_input_height);
    let message_height = body_height
        .saturating_sub(input_height + CHAT_HEADER_HEIGHT + SECTION_DIVIDER_HEIGHT)
        .max(1);
    let log_height = body_height
        .saturating_sub(input_height + LOG_HEADER_HEIGHT + SECTION_DIVIDER_HEIGHT)
        .max(1);
    let prompt_row = (HEADER_HEIGHT
        + CHAT_HEADER_HEIGHT
        + message_height
        + SECTION_DIVIDER_HEIGHT
        + INPUT_HEADER_HEIGHT)
        .min(HEADER_HEIGHT + body_height);
    let prompt_col = SCREEN_PADDING_X + PANEL_BORDER_WIDTH + PANEL_PADDING_X + 1;
    let body_row_start = HEADER_HEIGHT + 1;
    let left_col_start = SCREEN_PADDING_X + 1;
    let right_col_start = left_col_start + left_outer_width + COLUMN_GAP;

    LayoutMetrics {
        content_width,
        body_height,
        show_sidebar,
        left_outer_width,
        sidebar_outer_width,
        sidebar_width,
        left_width,
        input_height,
        message_height,
        log_height,
        prompt_row,
        prompt_col,
        body_row_start,
        left_col_start,
        right_col_start,
    }
}

fn summarize_title(task: &str) -> String {
    let trimmed = task.trim();
    if trimmed.is_empty() {
        return "Session".to_string();
    }
    let words = trimmed
        .split_whitespace()
        .take(4)
        .collect::<Vec<_>>()
        .join(" ");
    if words.is_empty() {
        one_line(trimmed, 24)
    } else {
        one_line(&words, 24)
    }
}

fn terminal_text(text: &str) -> String {
    strip_ansi_codes(text)
        .chars()
        .map(|ch| if ch == '\t' { ' ' } else { ch })
        .filter(|ch| !ch.is_control() && *ch != '\u{7f}')
        .collect()
}

fn one_line(text: &str, max_width: usize) -> String {
    let safe = terminal_text(text.lines().next().unwrap_or_default());
    let single = safe.trim();
    if measure_text_width(single) <= max_width {
        return single.to_string();
    }
    let mut out = String::new();
    if max_width == 0 {
        return String::new();
    }
    for grapheme in single.graphemes(true) {
        let candidate = format!("{out}{grapheme}");
        if measure_text_width(&candidate) + 1 > max_width {
            break;
        }
        out.push_str(grapheme);
    }
    out.push('…');
    out
}

/// Clip styled fragments at grapheme boundaries. Only SGR produced by our
/// theme is retained; arbitrary terminal control codes are never replayed.
fn clip_styled(text: &str, width: usize) -> String {
    let mut result = String::new();
    let mut rest = text;
    let mut used = 0;
    let mut styled = false;
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix("\x1b[") {
            if let Some(end) = after.find('m') {
                if after[..end]
                    .chars()
                    .all(|ch| ch.is_ascii_digit() || ch == ';')
                {
                    result.push_str(&rest[..end + 3]);
                    styled = true;
                    rest = &after[end + 1..];
                    continue;
                }
            }
            // Invalid escape: do not emit it or the remainder.
            break;
        }
        let next = rest.find("\x1b[").unwrap_or(rest.len());
        let (plain, tail) = rest.split_at(next);
        for grapheme in plain.graphemes(true) {
            let char_width = measure_text_width(grapheme);
            if used + char_width > width {
                if styled {
                    result.push_str("\x1b[0m");
                }
                return result;
            }
            result.push_str(grapheme);
            used += char_width;
        }
        rest = tail;
    }
    result
}

fn join_lr(_theme: &AgentTheme, left: &str, right: &str, width: usize) -> String {
    let left_width = display_width(left);
    let right_width = display_width(right);
    if left_width + right_width >= width {
        // Retain semantic colors when a narrow screen forces truncation.
        let right = if right_width > width {
            clip_styled(right, width)
        } else {
            right.to_string()
        };
        let gap = usize::from(width > display_width(&right));
        let left_space = width.saturating_sub(display_width(&right) + gap);
        let clipped_left = clip_styled(left, left_space);
        return format!("{clipped_left}{}{right}", " ".repeat(gap));
    }
    format!(
        "{left}{}{right}",
        " ".repeat(width - left_width - right_width)
    )
}

fn display_width(text: &str) -> usize {
    measure_text_width(&strip_ansi_codes(text))
}

fn format_elapsed(duration: Duration) -> String {
    let secs = duration.as_secs();
    format!("{:02}:{:02}", secs / 60, secs % 60)
}

fn slugify(input: &str) -> String {
    let mut slug = String::new();
    let mut last_dash = false;
    for ch in input.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash {
            slug.push('-');
            last_dash = true;
        }
    }
    let trimmed = slug.trim_matches('-').to_string();
    if trimmed.is_empty() {
        "session".to_string()
    } else {
        trimmed
    }
}

fn unix_timestamp() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_app() -> AgentApp {
        AgentApp {
            sessions: vec![AgentSession {
                id: 1,
                title: "Investigate failing smoke test".to_string(),
                task: "Inspect the current TUI session".to_string(),
                messages: Vec::new(),
                status: SessionStatus::Ready,
                last_command: None,
                chat_scroll: 0,
                chat_stick_to_bottom: true,
            }],
            active_index: 0,
            activity: vec![ActivityItem {
                session_id: 1,
                at: Duration::from_secs(5),
                tone: ActivityTone::Muted,
                message: "Session initialized".to_string(),
            }],
            started_at: Instant::now(),
            theme: AgentTheme {
                color_enabled: false,
            },
            model_label: "openai/gpt-test".to_string(),
            profile_label: "default".to_string(),
            language: "en".to_string(),
            current_path: PathBuf::from("D:/workspace"),
            project_root: PathBuf::from("D:/workspace"),
            project_name: "workspace".to_string(),
            input_buffer: String::new(),
            log_scroll: 0,
            log_stick_to_bottom: true,
            should_exit: false,
        }
    }

    #[test]
    fn split_agent_response_extracts_command_marker() {
        let (body, command) = split_agent_response("Inspect the folder.\nCommand: Get-ChildItem");
        assert_eq!(body, "Inspect the folder.");
        assert_eq!(command.as_deref(), Some("Get-ChildItem"));
    }

    #[test]
    fn slugify_collapses_non_alnum_sequences() {
        assert_eq!(slugify("Auth Refactor / Session"), "auth-refactor-session");
    }

    #[test]
    fn compute_layout_uses_real_terminal_rows_and_cols() {
        let layout = compute_layout_for_size(32, 120);
        assert_eq!(layout.content_width, 115);
        assert_eq!(layout.body_height, 27);
    }

    #[test]
    fn compute_layout_keeps_agents_and_input_panels_same_height() {
        let layout = compute_layout_for_size(36, 100);
        assert_eq!(
            layout.body_height,
            CHAT_HEADER_HEIGHT
                + layout.message_height
                + SECTION_DIVIDER_HEIGHT
                + layout.input_height
        );
        assert_eq!(
            layout.body_height,
            LOG_HEADER_HEIGHT + layout.log_height + SECTION_DIVIDER_HEIGHT + layout.input_height
        );
    }

    #[test]
    fn compute_layout_hides_sidebar_at_and_below_reference_breakpoint() {
        let layout = compute_layout_for_size(32, 120);
        assert!(!layout.show_sidebar);
        assert_eq!(layout.left_outer_width, layout.content_width);
    }

    #[test]
    fn compute_layout_shows_fixed_width_sidebar_on_wide_terminals() {
        let layout = compute_layout_for_size(32, 140);
        assert!(layout.show_sidebar);
        assert_eq!(layout.sidebar_outer_width, SIDEBAR_OUTER_WIDTH);
    }

    #[test]
    fn frames_fit_terminal_without_wrapping_or_scrolling() {
        let mut app = test_app();
        app.project_name = "Very long project👩‍💻".repeat(30);
        app.model_label = "model/path-very-long".repeat(12);
        app.sessions[0].title = "Hello👩‍💻".repeat(60);
        app.sessions[0].messages.push(ChatMessage {
            role: MessageRole::Agent,
            body: "Text👩‍💻 with \x1b[31m escape".repeat(30),
            command: None,
        });
        for color in [false, true] {
            app.theme.color_enabled = color;
            for (rows, cols) in [(1, 1), (8, 24), (16, 32), (24, 80), (32, 120), (32, 140)] {
                let (output, frame) = app.render_at_size(rows, cols);
                let plain = strip_ansi_codes(&output);
                let lines: Vec<_> = plain.split('\n').collect();
                assert_eq!(lines.len(), rows, "{rows}x{cols}");
                assert!(
                    lines.iter().take(rows - 1).all(|line| line.ends_with('\r')),
                    "raw-mode newlines must return to column 1"
                );
                assert!(
                    lines
                        .iter()
                        .all(|line| measure_text_width(line.trim_end_matches('\r')) < cols),
                    "{rows}x{cols} color={color}"
                );
                assert!(frame.prompt_row <= rows);
                assert!(frame.prompt_col <= cols);
                assert!(!plain.contains("\x1b"));
            }
        }
    }

    #[test]
    fn styled_clipping_keeps_graphemes_and_color_reset() {
        let clipped = clip_styled("\x1b[38;5;78m👩‍💻abc\x1b[0m", 3);
        assert_eq!(strip_ansi_codes(&clipped), "👩‍💻a");
        assert!(clipped.ends_with("\x1b[0m"));
        assert_eq!(clip_styled("👩‍💻abc", 0), "");
    }

    #[test]
    fn grapheme_input_and_truncation_do_not_split_emoji() {
        assert_eq!(one_line("👩‍💻hello", 3), "👩‍💻…");
        assert!(visible_input_tail("abc👩‍💻", 4).ends_with("👩‍💻"));
        assert_eq!(terminal_text("a\x1b[31m\tb\n"), "a b");
    }

    #[test]
    fn matching_slash_commands_respects_subcommand_prefixes() {
        let hints = matching_slash_commands("/log d");
        assert_eq!(hints.len(), 1);
        assert_eq!(hints[0].usage, "/log down <n>");
    }

    #[test]
    fn render_agent_list_item_places_status_before_session_id() {
        let app = test_app();
        let line = app.render_agent_list_item(0, 64);
        assert!(line.contains("ready [1]"));
        assert!(line.find("ready").unwrap() < line.find("[1]").unwrap());
    }

    #[test]
    fn render_chat_column_uses_session_id_and_title_in_header() {
        let app = test_app();
        let layout = compute_layout_for_size(32, 100);
        let lines = app.render_chat_column(&layout);
        assert!(lines[0].contains("[1] Investigate failing smoke test"));
        assert!(!lines[0].contains("Agent [1]"));
    }

    #[test]
    fn render_sidebar_uses_logs_title_and_single_line_basic_log_hints() {
        let app = test_app();
        let layout = compute_layout_for_size(32, 100);
        let lines = app.render_sidebar(&layout);
        assert!(lines[0].contains("Logs"));
        assert_eq!(lines[1], "/log up <n>   /log down <n>");
    }

    #[test]
    fn render_agents_panel_uses_single_line_basic_hints() {
        let app = test_app();
        let lines = app.render_agents_panel(32, 6);
        assert_eq!(lines[0], "Agents");
        assert_eq!(lines[1], "/log down <n>   /switch <n>");
    }

    #[test]
    fn render_input_panel_reserves_prompt_row_below_subtitle() {
        let app = test_app();
        let lines = app.render_input_panel(48, 6);
        assert!(lines[0].contains("Input"));
        assert!(lines[0].contains("Type a task or command"));
    }
}
