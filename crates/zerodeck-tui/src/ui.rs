//! Ratatui rendering for the `ZeroDeck` terminal dashboard.

use std::borrow::Cow;

use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{
    Block, BorderType, Clear, List, ListItem, ListState, Paragraph, StatefulWidget, Tabs, Widget,
    Wrap,
};

use crate::app::{App, Tab};
use crate::model::{
    Action, CandidateState, CheckStatus, DoctorReport, Load, Preview, Status, UpdateCheck,
};
use crate::theme::Theme;

/// Renders the whole dashboard into `area`/`buf`.
///
/// `command_line` resolves the exact command shown in the confirmation modal. This is the single
/// rendering entry point used by the crossterm loop and by `TestBackend` tests.
pub fn render_app(
    app: &App,
    area: Rect,
    buf: &mut Buffer,
    command_line: &dyn Fn(Action) -> String,
) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let chunks = Layout::vertical([
        Constraint::Length(2),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Min(1),
        Constraint::Length(1),
    ])
    .split(area);
    render_header(app, chunks[0], buf);
    render_tabs(app, chunks[1], buf);
    render_notice(app, chunks[2], buf);
    match app.tab() {
        Tab::Dashboard => render_dashboard(app, chunks[3], buf),
        Tab::Diagnostic => render_diagnostics(app, chunks[3], buf),
        Tab::Qam => render_qam(app, chunks[3], buf),
        Tab::Logs => render_logs(app, chunks[3], buf),
        Tab::Actions => render_actions(app, chunks[3], buf),
    }
    render_footer(app, chunks[4], buf);
    if app.help_open() {
        render_help(app, area, buf);
    } else if let Some(action) = app.confirm_action() {
        render_confirm(app, action, area, buf, command_line);
    }
}

fn panel(title: &str, theme: Theme) -> Block<'static> {
    Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(theme.border())
        .title(Span::styled(title.to_owned(), theme.title()))
}

fn field_line<'a>(label: &str, value: impl Into<Cow<'a, str>>, theme: Theme) -> Line<'a> {
    Line::from(vec![
        Span::styled(format!("{label}: "), theme.muted()),
        Span::styled(value.into(), Style::new()),
    ])
}

fn option_text(value: Option<&str>) -> Cow<'_, str> {
    value.map_or(Cow::Borrowed("—"), Cow::Borrowed)
}

fn short_digest(value: &str) -> String {
    let count = value.chars().count();
    if count <= 20 {
        value.to_owned()
    } else {
        let prefix: String = value.chars().take(12).collect();
        let suffix: String = value.chars().skip(count - 6).collect();
        format!("{prefix}…{suffix}")
    }
}

fn short_option(value: Option<&str>) -> String {
    value.map_or_else(|| "—".to_owned(), short_digest)
}

fn is_expired(expires: u64) -> bool {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .is_ok_and(|elapsed| elapsed.as_secs() > expires)
}

fn format_timestamp(seconds: u64) -> String {
    let days = i64::try_from(seconds / 86_400).unwrap_or(i64::MAX);
    let seconds_of_day = seconds % 86_400;
    let hour = seconds_of_day / 3_600;
    let minute = (seconds_of_day % 3_600) / 60;
    let second = seconds_of_day % 60;
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02} UTC")
}

/// Converts days since 1970-01-01 to a civil date (Howard Hinnant's algorithm).
fn civil_from_days(days_since_epoch: i64) -> (i64, u32, u32) {
    let z = days_since_epoch + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    (
        year,
        u32::try_from(m).unwrap_or(1),
        u32::try_from(d).unwrap_or(1),
    )
}

fn render_header(app: &App, area: Rect, buf: &mut Buffer) {
    let theme = app.theme();
    let status = app.status().ready();
    let version = status.and_then(Status::header_version);
    let channel = status.and_then(Status::channel_label);
    let mut spans = vec![
        Span::styled("ZeroDeck", theme.accent()),
        Span::raw(" "),
        Span::styled(
            version.map_or_else(|| "v—".to_owned(), |value| format!("v{value}")),
            theme.info(),
        ),
        Span::raw("  "),
        Span::styled("channel: ", theme.muted()),
        Span::styled(option_text(channel), theme.header()),
        Span::raw("  "),
    ];
    let (badge, badge_style) = health_badge(app.doctor(), theme);
    spans.push(Span::styled(badge, badge_style));
    let line1 = Line::from(spans);
    let source = status.map_or("loading status", Status::source_label);
    let line2 = Line::from(Span::styled(
        format!("source: {source}  ·  ZeroDeck dashboard"),
        theme.muted(),
    ));
    Paragraph::new(Text::from(vec![line1, line2])).render(area, buf);
}

fn health_badge(doctor: &Load<DoctorReport>, theme: Theme) -> (String, Style) {
    match doctor {
        Load::Loading | Load::NeedsAuthorization => ("● checking".to_owned(), theme.warn()),
        Load::Failed(_) => ("● diagnostics unavailable".to_owned(), theme.danger()),
        Load::Ready(report) => {
            let (_, warn, fail) = report.counts();
            if fail > 0 {
                ("● failure".to_owned(), theme.danger())
            } else if warn > 0 || !report.healthy {
                ("● warning".to_owned(), theme.warn())
            } else {
                ("● healthy".to_owned(), theme.ok())
            }
        }
    }
}

fn render_tabs(app: &App, area: Rect, buf: &mut Buffer) {
    let theme = app.theme();
    let titles: Vec<Line<'_>> = Tab::ALL.iter().map(|tab| Line::from(tab.title())).collect();
    let tabs = Tabs::new(titles)
        .select(app.tab().index())
        .highlight_style(theme.selection())
        .divider("  ");
    tabs.render(area, buf);
}

fn render_notice(app: &App, area: Rect, buf: &mut Buffer) {
    let theme = app.theme();
    let line = if let Some(error) = app.error() {
        Line::from(vec![
            Span::styled("Error: ", theme.danger()),
            Span::styled(error, theme.danger()),
        ])
    } else if let Some(message) = app.message() {
        Line::from(vec![
            Span::styled("• ", theme.accent()),
            Span::styled(message, theme.info()),
        ])
    } else {
        Line::from("")
    };
    Paragraph::new(line).render(area, buf);
}

fn render_footer(app: &App, area: Rect, buf: &mut Buffer) {
    let theme = app.theme();
    let hint = if app.help_open() {
        "Esc/? close help · q quit"
    } else if app.confirm_action().is_some() {
        "Enter/y confirm · Esc/n cancel"
    } else if app.tab() == Tab::Logs {
        "Tab/←→ tabs · ↑↓/j k scroll · Home/End/PgUp/PgDn · r refresh · ? help · q quit"
    } else if app.tab() == Tab::Qam {
        "Tab/Shift-Tab/←→ tabs · Enter load QAM via sudo · r refresh · ? help · q quit"
    } else {
        "Tab/Shift-Tab/←→ tabs · ↑↓/j k select · Enter confirm · r refresh · ? help · q quit"
    };
    Paragraph::new(Line::from(Span::styled(hint, theme.muted()))).render(area, buf);
}

fn render_message_panel(title: &str, message: &str, theme: Theme, area: Rect, buf: &mut Buffer) {
    Paragraph::new(Line::from(Span::styled(message, theme.info())))
        .block(panel(title, theme))
        .wrap(Wrap { trim: false })
        .render(area, buf);
}

fn render_failed_panel(
    title: &str,
    heading: &str,
    error: &str,
    theme: Theme,
    area: Rect,
    buf: &mut Buffer,
) {
    Paragraph::new(Text::from(vec![
        Line::from(Span::styled(heading, theme.danger())),
        Line::from(error),
    ]))
    .block(panel(title, theme))
    .wrap(Wrap { trim: false })
    .render(area, buf);
}

fn render_dashboard(app: &App, area: Rect, buf: &mut Buffer) {
    let theme = app.theme();
    match app.status() {
        Load::Loading => {
            render_message_panel("Dashboard", "Loading status...", theme, area, buf);
        }
        Load::NeedsAuthorization => {
            render_message_panel(
                "Dashboard",
                "Status requires authorization.",
                theme,
                area,
                buf,
            );
        }
        Load::Failed(error) => {
            render_failed_panel(
                "Dashboard",
                "Failed to load status",
                error,
                theme,
                area,
                buf,
            );
        }
        Load::Ready(Status::Unavailable { detail }) => {
            Paragraph::new(Text::from(vec![
                Line::from(Span::styled("Status unavailable", theme.warn())),
                Line::from(detail.as_str()),
                Line::from(Span::styled(
                    "Run `zerodeck status --json` to try again.",
                    theme.muted(),
                )),
            ]))
            .block(panel("Dashboard", theme))
            .wrap(Wrap { trim: false })
            .render(area, buf);
        }
        Load::Ready(status) => render_status_panels(status, theme, area, buf),
    }
}

fn render_status_panels(status: &Status, theme: Theme, area: Rect, buf: &mut Buffer) {
    if area.width >= 90 {
        let rows = Layout::vertical([
            Constraint::Percentage(38),
            Constraint::Percentage(34),
            Constraint::Percentage(28),
        ])
        .split(area);
        let top = Layout::horizontal([Constraint::Percentage(55), Constraint::Percentage(45)])
            .split(rows[0]);
        render_install_panel(status, theme, top[0], buf);
        render_candidate_panel(status, theme, top[1], buf);
        let middle = Layout::horizontal([Constraint::Percentage(55), Constraint::Percentage(45)])
            .split(rows[1]);
        render_preview_panel(status, theme, middle[0], buf);
        let right = Layout::vertical([Constraint::Percentage(50), Constraint::Percentage(50)])
            .split(middle[1]);
        render_quarantine_panel(status, theme, right[0], buf);
        render_result_panel(status, theme, right[1], buf);
        render_update_panel(status, theme, rows[2], buf);
    } else {
        let rows = Layout::vertical([
            Constraint::Percentage(24),
            Constraint::Percentage(18),
            Constraint::Percentage(18),
            Constraint::Percentage(20),
            Constraint::Percentage(20),
        ])
        .split(area);
        render_install_panel(status, theme, rows[0], buf);
        render_candidate_panel(status, theme, rows[1], buf);
        render_preview_panel(status, theme, rows[2], buf);
        render_quarantine_and_result_panel(status, theme, rows[3], buf);
        render_update_panel(status, theme, rows[4], buf);
    }
}

fn render_install_panel(status: &Status, theme: Theme, area: Rect, buf: &mut Buffer) {
    let mut lines = vec![
        field_line(
            "Installed version",
            option_text(status.installed_version()),
            theme,
        ),
        field_line("Build", option_text(status.installed_build_id()), theme),
        field_line("Channel", option_text(status.channel_label()), theme),
        field_line("Confirmed", short_option(status.last_confirmed()), theme),
        field_line("Active", short_option(status.active()), theme),
        field_line("Rollback", short_option(status.rollback()), theme),
    ];
    if let Some(version) = status.controller_version()
        && status.installed_version() != Some(version)
    {
        lines.push(field_line("Controller", version, theme));
    }
    if let Some(pending) = status.pending() {
        lines.push(field_line(
            "Pending",
            format!(
                "{} · candidate {} · was_running={}",
                pending.phase,
                short_option(pending.candidate.as_deref()),
                pending.was_running
            ),
            theme,
        ));
    }
    Paragraph::new(Text::from(lines))
        .block(panel("Installation", theme))
        .render(area, buf);
}

fn render_candidate_panel(status: &Status, theme: Theme, area: Rect, buf: &mut Buffer) {
    let lines = match status.candidate_state() {
        Some(CandidateState::Release(candidate)) => vec![
            field_line("Version", candidate.version.as_str(), theme),
            field_line("Build", candidate.build_id.as_str(), theme),
            field_line("Channel", candidate.channel.as_str(), theme),
            field_line("Size", format!("{} bytes", candidate.size), theme),
            field_line("Digest", short_digest(&candidate.digest), theme),
        ],
        Some(CandidateState::Unknown) => vec![Line::from(Span::styled(
            "Unknown candidate (authorization unreadable)",
            theme.warn(),
        ))],
        Some(CandidateState::None) => vec![Line::from(Span::styled(
            "No authorized candidate",
            theme.muted(),
        ))],
        None => vec![Line::from(Span::styled(
            "Public snapshot does not include the candidate",
            theme.muted(),
        ))],
    };
    Paragraph::new(Text::from(lines))
        .block(panel("Candidate", theme))
        .render(area, buf);
}

fn preview_lines(preview: &Preview, theme: Theme) -> Vec<Line<'_>> {
    let expires = if is_expired(preview.expires) {
        format!("{} (expired)", format_timestamp(preview.expires))
    } else {
        format_timestamp(preview.expires)
    };
    vec![
        Line::from(vec![
            Span::styled(format!("PR #{}", preview.pr), theme.preview()),
            Span::raw("  "),
            Span::styled(format!("v{}", preview.version), theme.header()),
        ]),
        field_line("Build", preview.build_id.as_str(), theme),
        field_line("Scope", option_text(preview.scope.as_deref()), theme),
        field_line("Anchor", short_option(preview.anchor.as_deref()), theme),
        field_line("Expires", expires, theme),
        field_line("Digest", short_digest(&preview.digest), theme),
    ]
}

fn render_preview_panel(status: &Status, theme: Theme, area: Rect, buf: &mut Buffer) {
    let lines = status.preview().map_or_else(
        || vec![Line::from(Span::styled("No active preview", theme.muted()))],
        |preview| preview_lines(preview, theme),
    );
    Paragraph::new(Text::from(lines))
        .block(panel("Preview", theme))
        .render(area, buf);
}

fn render_quarantine_panel(status: &Status, theme: Theme, area: Rect, buf: &mut Buffer) {
    let mut lines = Vec::new();
    let count = status.quarantine_count();
    if count == 0 {
        lines.push(Line::from(Span::styled(
            "No quarantined digests",
            theme.ok(),
        )));
    } else {
        lines.push(Line::from(Span::styled(
            format!("{count} quarantined item(s)"),
            theme.warn(),
        )));
        let digests = status.quarantine();
        for digest in digests.iter().take(4) {
            lines.push(Line::from(Span::styled(
                format!("  {}", short_digest(digest)),
                theme.muted(),
            )));
        }
        if digests.len() > 4 {
            lines.push(Line::from(Span::styled(
                format!("  +{} more", digests.len() - 4),
                theme.muted(),
            )));
        }
    }
    Paragraph::new(Text::from(lines))
        .block(panel("Quarantine", theme))
        .render(area, buf);
}

fn result_lines(status: &Status, theme: Theme) -> Vec<Line<'_>> {
    if matches!(status, Status::Public(_)) {
        return vec![Line::from(Span::styled(
            "Not available in the public snapshot",
            theme.muted(),
        ))];
    }
    vec![
        field_line("Result", option_text(status.last_result()), theme),
        field_line("Error", option_text(status.last_error()), theme),
    ]
}

fn render_result_panel(status: &Status, theme: Theme, area: Rect, buf: &mut Buffer) {
    Paragraph::new(Text::from(result_lines(status, theme)))
        .block(panel("Last result / error", theme))
        .wrap(Wrap { trim: false })
        .render(area, buf);
}

fn render_quarantine_and_result_panel(status: &Status, theme: Theme, area: Rect, buf: &mut Buffer) {
    let chunks =
        Layout::vertical([Constraint::Percentage(45), Constraint::Percentage(55)]).split(area);
    render_quarantine_panel(status, theme, chunks[0], buf);
    render_result_panel(status, theme, chunks[1], buf);
}

fn update_lines(update: &UpdateCheck, theme: Theme) -> Vec<Line<'_>> {
    vec![
        field_line("Outcome", option_text(update.outcome.as_deref()), theme),
        field_line("Channel", option_text(update.channel.as_deref()), theme),
        field_line(
            "Available",
            option_text(update.available_version.as_deref()),
            theme,
        ),
        field_line(
            "Valid until",
            update
                .valid_until
                .map_or_else(|| "—".to_owned(), format_timestamp),
            theme,
        ),
        field_line("Failure", option_text(update.failure.as_deref()), theme),
        field_line(
            "Checked at",
            update
                .checked_at
                .map_or_else(|| "—".to_owned(), format_timestamp),
            theme,
        ),
    ]
}

fn render_update_panel(status: &Status, theme: Theme, area: Rect, buf: &mut Buffer) {
    let lines = match status.update() {
        Some(update) => update_lines(update, theme),
        None if matches!(status, Status::Public(_)) => vec![Line::from(Span::styled(
            "No update check recorded",
            theme.muted(),
        ))],
        None => vec![Line::from(Span::styled(
            "Controller document does not include the last update check",
            theme.muted(),
        ))],
    };
    Paragraph::new(Text::from(lines))
        .block(panel("Last update check", theme))
        .render(area, buf);
}

fn render_diagnostics(app: &App, area: Rect, buf: &mut Buffer) {
    let theme = app.theme();
    match app.doctor() {
        Load::Loading => {
            render_message_panel("Diagnostic", "Loading diagnostics...", theme, area, buf);
        }
        Load::NeedsAuthorization => {
            render_message_panel(
                "Diagnostic",
                "Diagnostics require authorization.",
                theme,
                area,
                buf,
            );
        }
        Load::Failed(error) => {
            render_failed_panel(
                "Diagnostic",
                "Failed to load diagnostics",
                error,
                theme,
                area,
                buf,
            );
        }
        Load::Ready(report) => {
            let block = panel("Diagnostic", theme);
            let inner = block.inner(area);
            block.render(area, buf);
            let chunks = Layout::vertical([Constraint::Length(1), Constraint::Min(1)]).split(inner);
            let (ok, warn, fail) = report.counts();
            let summary = Line::from(vec![
                Span::styled("Summary: ", theme.muted()),
                Span::styled(format!("{ok} ok"), theme.ok()),
                Span::raw(" · "),
                Span::styled(format!("{warn} warn"), theme.warn()),
                Span::raw(" · "),
                Span::styled(format!("{fail} fail"), theme.danger()),
            ]);
            Paragraph::new(summary).render(chunks[0], buf);
            let items: Vec<ListItem<'_>> = report
                .checks
                .iter()
                .map(|check| {
                    let style = match check.status {
                        CheckStatus::Ok => theme.ok(),
                        CheckStatus::Warn => theme.warn(),
                        CheckStatus::Fail => theme.danger(),
                    };
                    let mut spans = vec![
                        Span::styled(format!("{} ", check.status.symbol()), style),
                        Span::styled(check.name.as_str(), theme.header()),
                        Span::raw(": "),
                        Span::raw(check.detail.as_str()),
                    ];
                    if let Some(code) = &check.code {
                        spans.push(Span::styled(format!(" [{code}]"), theme.muted()));
                    }
                    ListItem::new(Line::from(spans))
                })
                .collect();
            Widget::render(List::new(items), chunks[1], buf);
        }
    }
}

fn render_qam(app: &App, area: Rect, buf: &mut Buffer) {
    let theme = app.theme();
    match app.qam() {
        Load::Loading => render_message_panel("QAM", "Loading QAM...", theme, area, buf),
        Load::NeedsAuthorization => {
            let lines = vec![
                Line::from(Span::styled("Authorization required", theme.warn())),
                Line::from("QAM status reads root-owned state and is queried through sudo."),
                Line::from(Span::styled(
                    "Press Enter to query QAM status via sudo.",
                    theme.header(),
                )),
                Line::from(""),
                Line::from(Span::styled(
                    "Tip: use the Actions tab to switch QAM off/auto/on, or run `zerodeck qam <mode>`.",
                    theme.muted(),
                )),
            ];
            Paragraph::new(Text::from(lines))
                .block(panel("QAM", theme))
                .wrap(Wrap { trim: false })
                .render(area, buf);
        }
        Load::Failed(error) => {
            let lines = vec![
                Line::from(Span::styled("Failed to load QAM", theme.danger())),
                Line::from(error.as_str()),
                Line::from(""),
                Line::from(Span::styled(
                    "Press Enter to retry via sudo.",
                    theme.muted(),
                )),
            ];
            Paragraph::new(Text::from(lines))
                .block(panel("QAM", theme))
                .wrap(Wrap { trim: false })
                .render(area, buf);
        }
        Load::Ready(qam) => {
            let lines = vec![
                field_line("Mode", qam.mode.as_str(), theme),
                field_line("Source", qam.source.as_str(), theme),
                Line::from(""),
                Line::from(Span::styled(
                    "Tip: use the Actions tab to switch QAM off/auto/on, or run `zerodeck qam <mode>`.",
                    theme.muted(),
                )),
            ];
            Paragraph::new(Text::from(lines))
                .block(panel("QAM", theme))
                .wrap(Wrap { trim: false })
                .render(area, buf);
        }
    }
}

fn render_logs(app: &App, area: Rect, buf: &mut Buffer) {
    let theme = app.theme();
    let block = panel("Logs", theme);
    let inner = block.inner(area);
    match app.logs() {
        Load::Loading => {
            Paragraph::new(Line::from(Span::styled("Loading logs...", theme.info())))
                .block(block)
                .render(area, buf);
        }
        Load::NeedsAuthorization => {
            Paragraph::new(Line::from(Span::styled(
                "Logs require authorization.",
                theme.info(),
            )))
            .block(block)
            .render(area, buf);
        }
        Load::Failed(error) => {
            Paragraph::new(Text::from(vec![
                Line::from(Span::styled("Failed to load logs", theme.danger())),
                Line::from(error.as_str()),
            ]))
            .block(block)
            .wrap(Wrap { trim: false })
            .render(area, buf);
        }
        Load::Ready(text) => {
            let lines: Vec<Line<'_>> = text.lines().map(Line::from).collect();
            let viewport_height = usize::from(inner.height.max(1));
            app.set_logs_viewport_height(viewport_height);
            let max_scroll = lines.len().saturating_sub(viewport_height);
            let scroll = app.logs_scroll().min(max_scroll);
            let scroll = u16::try_from(scroll).unwrap_or(u16::MAX);
            let body = if lines.is_empty() {
                Text::from("(no lines)")
            } else {
                Text::from(lines)
            };
            Paragraph::new(body)
                .block(block)
                .scroll((scroll, 0))
                .render(area, buf);
        }
    }
}

fn render_actions(app: &App, area: Rect, buf: &mut Buffer) {
    let theme = app.theme();
    let items: Vec<ListItem<'_>> = Action::ALL
        .iter()
        .map(|action| {
            let privilege_style = if action.privileged() {
                theme.warn()
            } else {
                theme.ok()
            };
            let mut spans = vec![
                Span::styled(action.label(), theme.header()),
                Span::raw("  ·  "),
                Span::styled(action.command_display(), theme.muted()),
                Span::raw("  ·  "),
                Span::styled(action.privilege_hint(), privilege_style),
            ];
            if action.destructive() {
                spans.push(Span::raw("  ·  "));
                spans.push(Span::styled("destructive", theme.danger()));
            }
            ListItem::new(Line::from(spans))
        })
        .collect();
    let list = List::new(items)
        .block(panel("Actions", theme))
        .highlight_style(theme.selection())
        .highlight_symbol("▶ ");
    let mut state = ListState::default();
    state.select(Some(app.action_selected()));
    StatefulWidget::render(list, area, buf, &mut state);
}

fn render_confirm(
    app: &App,
    action: Action,
    area: Rect,
    buf: &mut Buffer,
    command_line: &dyn Fn(Action) -> String,
) {
    let theme = app.theme();
    let vertical = Layout::vertical([
        Constraint::Percentage(20),
        Constraint::Percentage(60),
        Constraint::Percentage(20),
    ])
    .split(area);
    let horizontal = Layout::horizontal([
        Constraint::Percentage(10),
        Constraint::Percentage(80),
        Constraint::Percentage(10),
    ])
    .split(vertical[1]);
    let popup = horizontal[1];
    Clear.render(popup, buf);
    let warning = if action.destructive() {
        "This action changes the installation and ZeroDeck state."
    } else {
        "This read-only check runs through the privileged controller path (sudo)."
    };
    let lines = vec![
        field_line("Action", action.label(), theme),
        field_line("Command", command_line(action), theme),
        field_line(
            "Privilege",
            if action.privileged() {
                "requires sudo (authorization)"
            } else {
                "no sudo"
            },
            theme,
        ),
        Line::from(""),
        Line::from(Span::styled(warning, theme.warn())),
        Line::from(""),
        Line::from(Span::styled(
            "Enter/y confirm · Esc/n cancel",
            theme.header(),
        )),
    ];
    Paragraph::new(Text::from(lines))
        .block(panel("Confirm action", theme))
        .wrap(Wrap { trim: false })
        .render(popup, buf);
}

fn render_help(app: &App, area: Rect, buf: &mut Buffer) {
    let theme = app.theme();
    let vertical = Layout::vertical([
        Constraint::Percentage(12),
        Constraint::Percentage(76),
        Constraint::Percentage(12),
    ])
    .split(area);
    let horizontal = Layout::horizontal([
        Constraint::Percentage(12),
        Constraint::Percentage(76),
        Constraint::Percentage(12),
    ])
    .split(vertical[1]);
    let popup = horizontal[1];
    Clear.render(popup, buf);
    let entries = [
        ("Tab / Shift-Tab / ← →", "switch tabs"),
        ("↑ ↓ / j k", "select action or scroll logs"),
        ("Enter", "confirm action; load QAM on the QAM tab"),
        ("Esc", "cancel modal or close help"),
        ("Home / End / PgUp / PgDn", "scroll logs or jump in actions"),
        ("r", "reload status, diagnostics and logs"),
        ("?", "open this help"),
        ("q / Ctrl-C", "quit"),
    ];
    let mut lines = Vec::new();
    for (keys, description) in entries {
        lines.push(Line::from(vec![
            Span::styled(format!("{keys:<24}"), theme.header()),
            Span::raw(description),
        ]));
    }
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        "Privileged actions always open a confirmation modal with the exact command before leaving the dashboard.",
        theme.muted(),
    )));
    Paragraph::new(Text::from(lines))
        .block(panel("Help — keys", theme))
        .wrap(Wrap { trim: false })
        .render(popup, buf);
}

#[cfg(test)]
mod tests {
    use super::{format_timestamp, render_app};
    use crate::app::App;
    use crate::model::{Action, DoctorReport, Load, QamStatus, Status};
    use crate::theme::Theme;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::buffer::Buffer;
    use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use ratatui::style::Color;

    const PUBLIC_JSON: &str = r#"{
        "schema": 1,
        "controller_version": "0.1.7",
        "current": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        "last_confirmed": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
        "rollback": "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc",
        "installed_version": "0.1.7",
        "installed_build_id": "build-public",
        "selected_channel": "stable",
        "pinned": false,
        "preview": {
            "pr": 42,
            "version": "0.1.8-preview",
            "build_id": "build-preview",
            "digest": "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee",
            "scope": "managed",
            "anchor": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
            "expires": 1893456000
        },
        "update": {
            "checked_at": 1700000000,
            "channel": "stable",
            "outcome": "available",
            "available_version": "0.1.8",
            "valid_until": 1700003600,
            "failure": null
        },
        "quarantined": 2,
        "updated_at": 1700000100
    }"#;

    const CONTROLLER_JSON: &str = r#"{
        "active": "1111111111111111111111111111111111111111111111111111111111111111",
        "rollback": "2222222222222222222222222222222222222222222222222222222222222222",
        "candidate": {
            "version": "0.1.8",
            "build_id": "build-candidate",
            "digest": "3333333333333333333333333333333333333333333333333333333333333333",
            "channel": "beta",
            "size": 1048576
        },
        "quarantine": ["4444444444444444444444444444444444444444444444444444444444444444"],
        "pending": null,
        "preview": {
            "pr": 7,
            "version": "0.1.8-rc.1",
            "build_id": "build-preview",
            "digest": "5555555555555555555555555555555555555555555555555555555555555555",
            "anchor": {
                "generation": "1111111111111111111111111111111111111111111111111111111111111111",
                "selection": "unknown",
                "data_schema": 1
            },
            "expires": 1893456000
        },
        "last_result": "upgraded to 0.1.7",
        "last_error": "none"
    }"#;

    const DOCTOR_JSON: &str = r#"{
        "healthy": true,
        "checks": [
            {"name": "update root", "status": "ok", "detail": "/home/.zerodeck"},
            {"name": "steam", "status": "warn", "detail": "not running", "code": "steam_stopped"},
            {"name": "daemon", "status": "fail", "detail": "unreachable"}
        ]
    }"#;

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn display_command(action: Action) -> String {
        action.command_display()
    }

    fn render_buffer_with(
        app: &App,
        width: u16,
        height: u16,
        command_line: &dyn Fn(Action) -> String,
    ) -> Buffer {
        let backend = TestBackend::new(width, height);
        let mut terminal = Terminal::new(backend).expect("terminal");
        terminal
            .draw(|frame| render_app(app, frame.area(), frame.buffer_mut(), command_line))
            .expect("draw");
        terminal.backend().buffer().clone()
    }

    fn render_buffer(app: &App, width: u16, height: u16) -> Buffer {
        render_buffer_with(app, width, height, &display_command)
    }

    fn render_text_with(
        app: &App,
        width: u16,
        height: u16,
        command_line: &dyn Fn(Action) -> String,
    ) -> String {
        let buffer = render_buffer_with(app, width, height, command_line);
        let area = buffer.area;
        let mut output = String::new();
        for y in 0..area.height {
            for x in 0..area.width {
                output.push_str(buffer.cell((x, y)).map_or(" ", |cell| cell.symbol()));
            }
            output.push('\n');
        }
        output
    }

    fn render_text(app: &App, width: u16, height: u16) -> String {
        render_text_with(app, width, height, &display_command)
    }

    fn ready_app(status: &str, doctor: &str) -> App {
        let mut app = App::with_theme(Theme::color());
        app.set_status(Load::Ready(Status::parse(status).expect("status")));
        app.set_doctor(Load::Ready(DoctorReport::parse(doctor).expect("doctor")));
        app.set_qam(Load::Ready(
            QamStatus::parse(r#"{"mode":"auto","source":"file"}"#).expect("qam"),
        ));
        app.set_logs(Load::Ready("line 0\nline 1\nline 2".to_owned()));
        app
    }

    #[test]
    fn renders_header_tabs_and_public_dashboard_values() {
        let app = ready_app(PUBLIC_JSON, r#"{"healthy":true,"checks":[]}"#);
        let text = render_text(&app, 120, 40);
        for expected in [
            "ZeroDeck",
            "v0.1.7",
            "channel: stable",
            "healthy",
            "Dashboard",
            "Diagnostic",
            "QAM",
            "Logs",
            "Actions",
            "Installation",
            "build-public",
            "Preview",
            "PR #42",
            "managed",
            "Expires",
            "2030-01-01 00:00:00 UTC",
            "Quarantine",
            "2 quarantined item(s)",
            "Last update check",
            "Outcome: available",
            "0.1.8",
            "2023-11-14 23:13:20 UTC",
            "2023-11-14 22:13:20 UTC",
            "Tab/Shift-Tab",
        ] {
            assert!(text.contains(expected), "missing {expected:?} in:\n{text}");
        }
    }

    #[test]
    fn renders_controller_dashboard_values() {
        let app = ready_app(CONTROLLER_JSON, DOCTOR_JSON);
        let text = render_text(&app, 120, 40);
        for expected in [
            "source: controller",
            "Candidate",
            "0.1.8",
            "build-candidate",
            "beta",
            "1048576 bytes",
            "Quarantine",
            "1 quarantined item(s)",
            "PR #7",
            "Last result / error",
            "upgraded to 0.1.7",
            "none",
        ] {
            assert!(text.contains(expected), "missing {expected:?} in:\n{text}");
        }
    }

    #[test]
    fn renders_unavailable_loading_and_failed_states() {
        let mut app = App::with_theme(Theme::color());
        let text = render_text(&app, 100, 30);
        assert!(text.contains("Loading status"));

        app.set_status(Load::Failed("permission denied".to_owned()));
        let text = render_text(&app, 100, 30);
        assert!(text.contains("Failed to load status"));
        assert!(text.contains("permission denied"));

        app.set_status(Load::Ready(
            Status::parse(r#"{"schema":1,"available":false,"detail":"public snapshot missing"}"#)
                .expect("unavailable"),
        ));
        let text = render_text(&app, 100, 30);
        assert!(text.contains("Status unavailable"));
        assert!(text.contains("public snapshot missing"));
    }

    #[test]
    fn renders_diagnostics_checks_and_summary() {
        let mut app = ready_app(PUBLIC_JSON, DOCTOR_JSON);
        app.handle_key(key(KeyCode::Tab));
        let text = render_text(&app, 100, 30);
        for expected in [
            "Summary: 1 ok · 1 warn · 1 fail",
            "✔",
            "!",
            "✖",
            "update root",
            "steam_stopped",
            "unreachable",
        ] {
            assert!(text.contains(expected), "missing {expected:?} in:\n{text}");
        }
    }

    #[test]
    fn renders_qam_authorization_ready_and_failed_states() {
        let mut app = ready_app(PUBLIC_JSON, DOCTOR_JSON);
        app.handle_key(key(KeyCode::Tab));
        app.handle_key(key(KeyCode::Tab));
        let text = render_text(&app, 100, 30);
        for expected in ["Mode: auto", "Source: file", "Tip:"] {
            assert!(text.contains(expected), "missing {expected:?} in:\n{text}");
        }
        assert!(!text.to_lowercase().contains("probe"), "{text}");

        app.set_qam(Load::NeedsAuthorization);
        let text = render_text(&app, 100, 30);
        for expected in [
            "Authorization required",
            "Press Enter to query QAM status via sudo.",
        ] {
            assert!(text.contains(expected), "missing {expected:?} in:\n{text}");
        }

        app.set_qam(Load::Failed("permission denied".to_owned()));
        let text = render_text(&app, 100, 30);
        for expected in [
            "Failed to load QAM",
            "permission denied",
            "Press Enter to retry via sudo.",
        ] {
            assert!(text.contains(expected), "missing {expected:?} in:\n{text}");
        }
    }

    #[test]
    fn renders_logs_with_scroll() {
        let mut app = ready_app(PUBLIC_JSON, DOCTOR_JSON);
        let lines = (0..60)
            .map(|index| format!("line {index}"))
            .collect::<Vec<_>>()
            .join("\n");
        app.set_logs(Load::Ready(lines));
        for _ in 0..3 {
            app.handle_key(key(KeyCode::Tab));
        }
        let text = render_text(&app, 100, 24);
        assert!(text.contains("line 0"), "{text}");

        app.handle_key(key(KeyCode::End));
        let text = render_text(&app, 100, 24);
        assert!(text.contains("line 59"), "{text}");
        assert!(!text.contains("line 0 "), "{text}");

        app.handle_key(key(KeyCode::Up));
        let text = render_text(&app, 100, 24);
        assert!(!text.contains("line 59"), "{text}");
        assert!(text.contains("line 58"), "{text}");

        app.handle_key(key(KeyCode::Home));
        let text = render_text(&app, 100, 24);
        assert!(text.contains("line 0"), "{text}");
    }

    #[test]
    fn renders_actions_and_confirmation_modal_with_exact_command() {
        let mut app = ready_app(PUBLIC_JSON, DOCTOR_JSON);
        for _ in 0..4 {
            app.handle_key(key(KeyCode::Tab));
        }
        let text = render_text(&app, 120, 30);
        for expected in [
            "Check for update",
            "zerodeckctl update --apply --start",
            "requires sudo",
            "destructive",
        ] {
            assert!(text.contains(expected), "missing {expected:?} in:\n{text}");
        }
        assert!(!text.contains("no sudo"), "{text}");

        app.handle_key(key(KeyCode::Enter));
        assert_eq!(app.confirm_action(), Some(Action::UpdateCheck));
        let text = render_text(&app, 160, 30);
        for expected in [
            "Confirm action",
            "Check for update",
            "requires sudo (authorization)",
            "This read-only check runs through the privileged controller path (sudo).",
        ] {
            assert!(text.contains(expected), "missing {expected:?} in:\n{text}");
        }
        app.handle_key(key(KeyCode::Esc));

        app.handle_key(key(KeyCode::Down));
        app.handle_key(key(KeyCode::Enter));
        assert_eq!(app.confirm_action(), Some(Action::Upgrade));
        let full_command = |action: Action| {
            format!(
                "sudo --preserve-env=NO_COLOR /home/.zerodeck/bin/zerodeckctl {} --root /home/.zerodeck",
                action.args().join(" ")
            )
        };
        let text = render_text_with(&app, 160, 30, &full_command);
        for expected in [
            "Confirm action",
            "Upgrade now",
            "sudo --preserve-env=NO_COLOR /home/.zerodeck/bin/zerodeckctl update --apply --start --root /home/.zerodeck",
            "requires sudo (authorization)",
            "This action changes the installation and ZeroDeck state.",
            "Enter/y confirm",
            "Esc/n cancel",
        ] {
            assert!(text.contains(expected), "missing {expected:?} in:\n{text}");
        }
        app.handle_key(key(KeyCode::Esc));
        let text = render_text(&app, 120, 30);
        assert!(!text.contains("Confirm action"), "{text}");
    }

    #[test]
    fn renders_help_overlay() {
        let mut app = ready_app(PUBLIC_JSON, DOCTOR_JSON);
        app.handle_key(key(KeyCode::Char('?')));
        let text = render_text(&app, 120, 30);
        for expected in [
            "Help — keys",
            "Shift-Tab",
            "Home / End / PgUp / PgDn",
            "q / Ctrl-C",
            "quit",
        ] {
            assert!(text.contains(expected), "missing {expected:?} in:\n{text}");
        }
    }

    #[test]
    fn formats_timestamps_as_utc() {
        assert_eq!(format_timestamp(0), "1970-01-01 00:00:00 UTC");
        assert_eq!(format_timestamp(1_700_000_000), "2023-11-14 22:13:20 UTC");
        assert_eq!(format_timestamp(1_893_456_000), "2030-01-01 00:00:00 UTC");
    }

    #[test]
    fn monochrome_render_has_no_colors() {
        let mut app = App::with_theme(Theme::monochrome());
        app.set_status(Load::Ready(Status::parse(PUBLIC_JSON).expect("status")));
        app.set_doctor(Load::Ready(
            DoctorReport::parse(DOCTOR_JSON).expect("doctor"),
        ));
        let buffer = render_buffer(&app, 120, 40);
        for cell in buffer.content() {
            assert_eq!(
                cell.fg,
                Color::Reset,
                "unexpected fg on {:?}",
                cell.symbol()
            );
            assert_eq!(
                cell.bg,
                Color::Reset,
                "unexpected bg on {:?}",
                cell.symbol()
            );
        }
    }

    #[test]
    fn narrow_layout_still_renders_tabs_and_panels() {
        let app = ready_app(PUBLIC_JSON, DOCTOR_JSON);
        let text = render_text(&app, 72, 24);
        for expected in [
            "Dashboard",
            "Diagnostic",
            "QAM",
            "Logs",
            "Actions",
            "Installation",
        ] {
            assert!(text.contains(expected), "missing {expected:?} in:\n{text}");
        }
    }
}
