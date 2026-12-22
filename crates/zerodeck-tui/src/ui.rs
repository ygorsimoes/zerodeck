//! Ratatui rendering for the `ZeroDeck` terminal dashboard.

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
/// This is the single rendering entry point used by the crossterm loop and by `TestBackend` tests.
pub fn render_app(app: &App, area: Rect, buf: &mut Buffer) {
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
        render_confirm(app, action, area, buf);
    }
}

fn panel(title: &str, theme: Theme) -> Block<'static> {
    Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(theme.border())
        .title(Span::styled(title.to_owned(), theme.title()))
}

fn field_line(label: &str, value: impl Into<String>, theme: Theme) -> Line<'static> {
    Line::from(vec![
        Span::styled(format!("{label}: "), theme.muted()),
        Span::styled(value.into(), Style::new()),
    ])
}

fn option_text(value: Option<&str>) -> String {
    value.map_or_else(|| "—".to_owned(), str::to_owned)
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
        Span::styled("canal: ", theme.muted()),
        Span::styled(option_text(channel), theme.header()),
        Span::raw("  "),
    ];
    let (badge, badge_style) = health_badge(app.doctor(), theme);
    spans.push(Span::styled(badge, badge_style));
    let line1 = Line::from(spans);
    let source = status.map_or("carregando status", Status::source_label);
    let line2 = Line::from(Span::styled(
        format!("fonte: {source}  ·  dashboard ZeroDeck"),
        theme.muted(),
    ));
    Paragraph::new(Text::from(vec![line1, line2])).render(area, buf);
}

fn health_badge(doctor: &Load<DoctorReport>, theme: Theme) -> (String, Style) {
    match doctor {
        Load::Loading => ("● verificação pendente".to_owned(), theme.warn()),
        Load::Failed(_) => ("● diagnóstico indisponível".to_owned(), theme.danger()),
        Load::Ready(report) => {
            let (_, warn, fail) = report.counts();
            if fail > 0 {
                ("● falha".to_owned(), theme.danger())
            } else if warn > 0 || !report.healthy {
                ("● atenção".to_owned(), theme.warn())
            } else {
                ("● saudável".to_owned(), theme.ok())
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
            Span::styled("Erro: ", theme.danger()),
            Span::styled(error.to_owned(), theme.danger()),
        ])
    } else if let Some(message) = app.message() {
        Line::from(vec![
            Span::styled("• ", theme.accent()),
            Span::styled(message.to_owned(), theme.info()),
        ])
    } else {
        Line::from("")
    };
    Paragraph::new(line).render(area, buf);
}

fn render_footer(app: &App, area: Rect, buf: &mut Buffer) {
    let theme = app.theme();
    let hint = if app.help_open() {
        "Esc/? fechar ajuda · q sair"
    } else if app.confirm_action().is_some() {
        "Enter confirmar · Esc cancelar"
    } else if app.tab() == Tab::Logs {
        "Tab/←→ abas · ↑↓/j k rolar · PgUp/PgDn/End · r atualizar · ? ajuda · q sair"
    } else {
        "Tab/Shift-Tab/←→ abas · ↑↓/j k seleção · Enter confirmar · r atualizar · ? ajuda · q sair"
    };
    Paragraph::new(Line::from(Span::styled(hint, theme.muted()))).render(area, buf);
}

fn render_message_panel(title: &str, message: &str, theme: Theme, area: Rect, buf: &mut Buffer) {
    Paragraph::new(Line::from(Span::styled(message.to_owned(), theme.info())))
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
        Line::from(Span::styled(heading.to_owned(), theme.danger())),
        Line::from(error.to_owned()),
    ]))
    .block(panel(title, theme))
    .wrap(Wrap { trim: false })
    .render(area, buf);
}

fn render_dashboard(app: &App, area: Rect, buf: &mut Buffer) {
    let theme = app.theme();
    match app.status() {
        Load::Loading => {
            render_message_panel("Dashboard", "Carregando status...", theme, area, buf);
        }
        Load::Failed(error) => {
            render_failed_panel(
                "Dashboard",
                "Falha ao carregar status",
                error,
                theme,
                area,
                buf,
            );
        }
        Load::Ready(Status::Unavailable { detail }) => {
            Paragraph::new(Text::from(vec![
                Line::from(Span::styled("Status indisponível", theme.warn())),
                Line::from(detail.clone()),
                Line::from(Span::styled(
                    "Execute `zerodeck status --json` para tentar novamente.",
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
            "Versão instalada",
            option_text(status.installed_version()),
            theme,
        ),
        field_line("Build", option_text(status.installed_build_id()), theme),
        field_line("Canal", option_text(status.channel_label()), theme),
        field_line("Confirmado", short_option(status.last_confirmed()), theme),
        field_line("Ativo", short_option(status.active()), theme),
        field_line("Rollback", short_option(status.rollback()), theme),
    ];
    if let Some(version) = status.controller_version()
        && status.installed_version() != Some(version)
    {
        lines.push(field_line("Controller", version.to_owned(), theme));
    }
    if let Some(pending) = status.pending() {
        lines.push(field_line(
            "Pendente",
            format!(
                "{} · candidato {} · was_running={}",
                pending.phase,
                short_option(pending.candidate.as_deref()),
                pending.was_running
            ),
            theme,
        ));
    }
    Paragraph::new(Text::from(lines))
        .block(panel("Instalação", theme))
        .render(area, buf);
}

fn render_candidate_panel(status: &Status, theme: Theme, area: Rect, buf: &mut Buffer) {
    let lines = match status.candidate_state() {
        Some(CandidateState::Release(candidate)) => vec![
            field_line("Versão", candidate.version.clone(), theme),
            field_line("Build", candidate.build_id.clone(), theme),
            field_line("Canal", candidate.channel.clone(), theme),
            field_line("Tamanho", format!("{} bytes", candidate.size), theme),
            field_line("Digest", short_digest(&candidate.digest), theme),
        ],
        Some(CandidateState::Unknown) => vec![Line::from(Span::styled(
            "Candidato desconhecido (autorização ilegível)",
            theme.warn(),
        ))],
        Some(CandidateState::None) => vec![Line::from(Span::styled(
            "Nenhum candidato autorizado",
            theme.muted(),
        ))],
        None => vec![Line::from(Span::styled(
            "Snapshot público não inclui o candidato",
            theme.muted(),
        ))],
    };
    Paragraph::new(Text::from(lines))
        .block(panel("Candidato", theme))
        .render(area, buf);
}

fn preview_lines(preview: &Preview, theme: Theme) -> Vec<Line<'static>> {
    let expires = if is_expired(preview.expires) {
        format!("{} (expirado)", preview.expires)
    } else {
        preview.expires.to_string()
    };
    vec![
        Line::from(vec![
            Span::styled(format!("PR #{}", preview.pr), theme.preview()),
            Span::raw("  "),
            Span::styled(format!("v{}", preview.version), theme.header()),
        ]),
        field_line("Build", preview.build_id.clone(), theme),
        field_line("Escopo", option_text(preview.scope.as_deref()), theme),
        field_line("Anchor", short_option(preview.anchor.as_deref()), theme),
        field_line("Expira", expires, theme),
        field_line("Digest", short_digest(&preview.digest), theme),
    ]
}

fn render_preview_panel(status: &Status, theme: Theme, area: Rect, buf: &mut Buffer) {
    let lines = status.preview().map_or_else(
        || {
            vec![Line::from(Span::styled(
                "Nenhum preview ativo",
                theme.muted(),
            ))]
        },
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
            "Nenhum digest em quarentena",
            theme.ok(),
        )));
    } else {
        lines.push(Line::from(Span::styled(
            format!("{count} item(ns) em quarentena"),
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
                format!("  +{} outro(s)", digests.len() - 4),
                theme.muted(),
            )));
        }
    }
    Paragraph::new(Text::from(lines))
        .block(panel("Quarentena", theme))
        .render(area, buf);
}

fn result_lines(status: &Status, theme: Theme) -> Vec<Line<'static>> {
    if matches!(status, Status::Public(_)) {
        return vec![Line::from(Span::styled(
            "Não disponível no snapshot público",
            theme.muted(),
        ))];
    }
    vec![
        field_line("Resultado", option_text(status.last_result()), theme),
        field_line("Erro", option_text(status.last_error()), theme),
    ]
}

fn render_result_panel(status: &Status, theme: Theme, area: Rect, buf: &mut Buffer) {
    Paragraph::new(Text::from(result_lines(status, theme)))
        .block(panel("Último resultado / erro", theme))
        .wrap(Wrap { trim: false })
        .render(area, buf);
}

fn render_quarantine_and_result_panel(status: &Status, theme: Theme, area: Rect, buf: &mut Buffer) {
    let chunks =
        Layout::vertical([Constraint::Percentage(45), Constraint::Percentage(55)]).split(area);
    render_quarantine_panel(status, theme, chunks[0], buf);
    render_result_panel(status, theme, chunks[1], buf);
}

fn update_lines(update: &UpdateCheck, theme: Theme) -> Vec<Line<'static>> {
    vec![
        field_line("Outcome", option_text(update.outcome.as_deref()), theme),
        field_line("Canal", option_text(update.channel.as_deref()), theme),
        field_line(
            "Disponível",
            option_text(update.available_version.as_deref()),
            theme,
        ),
        field_line(
            "Válido até",
            update
                .valid_until
                .map_or_else(|| "—".to_owned(), |value| value.to_string()),
            theme,
        ),
        field_line("Falha", option_text(update.failure.as_deref()), theme),
        field_line(
            "Verificado em",
            update
                .checked_at
                .map_or_else(|| "—".to_owned(), |value| value.to_string()),
            theme,
        ),
    ]
}

fn render_update_panel(status: &Status, theme: Theme, area: Rect, buf: &mut Buffer) {
    let lines = match status.update() {
        Some(update) => update_lines(update, theme),
        None if matches!(status, Status::Public(_)) => vec![Line::from(Span::styled(
            "Nenhum check de update registrado",
            theme.muted(),
        ))],
        None => vec![Line::from(Span::styled(
            "Documento do controller não inclui o último check de update",
            theme.muted(),
        ))],
    };
    Paragraph::new(Text::from(lines))
        .block(panel("Último check de update", theme))
        .render(area, buf);
}

fn render_diagnostics(app: &App, area: Rect, buf: &mut Buffer) {
    let theme = app.theme();
    match app.doctor() {
        Load::Loading => {
            render_message_panel("Diagnóstico", "Carregando diagnóstico...", theme, area, buf);
        }
        Load::Failed(error) => {
            render_failed_panel(
                "Diagnóstico",
                "Falha ao carregar diagnóstico",
                error,
                theme,
                area,
                buf,
            );
        }
        Load::Ready(report) => {
            let block = panel("Diagnóstico", theme);
            let inner = block.inner(area);
            block.render(area, buf);
            let chunks = Layout::vertical([Constraint::Length(1), Constraint::Min(1)]).split(inner);
            let (ok, warn, fail) = report.counts();
            let summary = Line::from(vec![
                Span::styled("Resumo: ", theme.muted()),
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
                        Span::styled(check.name.clone(), theme.header()),
                        Span::raw(": "),
                        Span::raw(check.detail.clone()),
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
        Load::Loading => render_message_panel("QAM", "Carregando QAM...", theme, area, buf),
        Load::Failed(error) => {
            render_failed_panel("QAM", "Falha ao carregar QAM", error, theme, area, buf);
        }
        Load::Ready(qam) => {
            let lines = vec![
                field_line("Modo", qam.mode.clone(), theme),
                field_line("Fonte", qam.source.clone(), theme),
                field_line(
                    "Probe",
                    app.probe()
                        .map_or_else(|| "não executado".to_owned(), str::to_owned),
                    theme,
                ),
                Line::from(""),
                Line::from(Span::styled(
                    "Dica: use a aba Ações para alternar QAM off/auto/on ou execute `zerodeck qam <modo>`.",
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
            Paragraph::new(Line::from(Span::styled("Carregando logs...", theme.info())))
                .block(block)
                .render(area, buf);
        }
        Load::Failed(error) => {
            Paragraph::new(Text::from(vec![
                Line::from(Span::styled("Falha ao carregar logs", theme.danger())),
                Line::from(error.clone()),
            ]))
            .block(block)
            .wrap(Wrap { trim: false })
            .render(area, buf);
        }
        Load::Ready(text) => {
            let lines: Vec<Line<'_>> = text
                .lines()
                .map(|line| Line::from(line.to_owned()))
                .collect();
            let max_scroll = lines.len().saturating_sub(inner.height as usize);
            let scroll = app.logs_scroll().min(max_scroll);
            let scroll = u16::try_from(scroll).unwrap_or(u16::MAX);
            let body = if lines.is_empty() {
                Text::from("(sem linhas)")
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
                Span::styled(action.label().to_owned(), theme.header()),
                Span::raw("  ·  "),
                Span::styled(action.command_display(), theme.muted()),
                Span::raw("  ·  "),
                Span::styled(action.privilege_hint().to_owned(), privilege_style),
            ];
            if action.destructive() {
                spans.push(Span::raw("  ·  "));
                spans.push(Span::styled("destrutiva", theme.danger()));
            }
            ListItem::new(Line::from(spans))
        })
        .collect();
    let list = List::new(items)
        .block(panel("Ações", theme))
        .highlight_style(theme.selection())
        .highlight_symbol("▶ ");
    let mut state = ListState::default();
    state.select(Some(app.action_selected()));
    StatefulWidget::render(list, area, buf, &mut state);
}

fn render_confirm(app: &App, action: Action, area: Rect, buf: &mut Buffer) {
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
    let lines = vec![
        field_line("Ação", action.label().to_owned(), theme),
        field_line("Comando", action.command_display(), theme),
        field_line(
            "Privilégio",
            if action.privileged() {
                "requer sudo (autorização)".to_owned()
            } else {
                "sem sudo".to_owned()
            },
            theme,
        ),
        Line::from(""),
        Line::from(Span::styled(
            "Esta ação altera a instalação e o estado do ZeroDeck.",
            theme.warn(),
        )),
        Line::from(""),
        Line::from(Span::styled(
            "Enter confirmar · Esc cancelar",
            theme.header(),
        )),
    ];
    Paragraph::new(Text::from(lines))
        .block(panel("Confirmar ação", theme))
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
        ("Tab / Shift-Tab / ← →", "alternar abas"),
        ("↑ ↓ / j k", "selecionar ação ou rolar logs"),
        ("Enter", "confirmar ação selecionada"),
        ("Esc", "cancelar modal ou fechar ajuda"),
        ("PgUp / PgDn / End", "rolar logs"),
        ("r", "recarregar dados"),
        ("?", "abrir esta ajuda"),
        ("q", "sair"),
    ];
    let mut lines = Vec::new();
    for (keys, description) in entries {
        lines.push(Line::from(vec![
            Span::styled(format!("{keys:<22}"), theme.header()),
            Span::raw(description),
        ]));
    }
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        "Ações destrutivas exigem confirmação no modal antes de sair do dashboard.",
        theme.muted(),
    )));
    Paragraph::new(Text::from(lines))
        .block(panel("Ajuda — teclas", theme))
        .wrap(Wrap { trim: false })
        .render(popup, buf);
}

#[cfg(test)]
mod tests {
    use super::render_app;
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

    fn render_buffer(app: &App, width: u16, height: u16) -> Buffer {
        let backend = TestBackend::new(width, height);
        let mut terminal = Terminal::new(backend).expect("terminal");
        terminal
            .draw(|frame| render_app(app, frame.area(), frame.buffer_mut()))
            .expect("draw");
        terminal.backend().buffer().clone()
    }

    fn render_text(app: &App, width: u16, height: u16) -> String {
        let buffer = render_buffer(app, width, height);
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

    fn ready_app(status: &str, doctor: &str) -> App {
        let mut app = App::with_theme(Theme::color());
        app.set_status(Load::Ready(Status::parse(status).expect("status")));
        app.set_doctor(Load::Ready(DoctorReport::parse(doctor).expect("doctor")));
        app.set_qam(Load::Ready(
            QamStatus::parse(r#"{"mode":"auto","source":"file"}"#).expect("qam"),
        ));
        app.set_logs(Load::Ready("linha 0\nlinha 1\nlinha 2".to_owned()));
        app
    }

    #[test]
    fn renders_header_tabs_and_public_dashboard_values() {
        let app = ready_app(PUBLIC_JSON, r#"{"healthy":true,"checks":[]}"#);
        let text = render_text(&app, 120, 40);
        for expected in [
            "ZeroDeck",
            "v0.1.7",
            "canal: stable",
            "saudável",
            "Dashboard",
            "Diagnóstico",
            "QAM",
            "Logs",
            "Ações",
            "Instalação",
            "build-public",
            "Preview",
            "PR #42",
            "managed",
            "Expira",
            "1893456000",
            "Quarentena",
            "2 item(ns) em quarentena",
            "Último check de update",
            "Outcome: available",
            "0.1.8",
            "1700003600",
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
            "fonte: controller",
            "Candidato",
            "0.1.8",
            "build-candidate",
            "beta",
            "1048576 bytes",
            "Quarentena",
            "1 item(ns) em quarentena",
            "PR #7",
            "Último resultado / erro",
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
        assert!(text.contains("Carregando status"));

        app.set_status(Load::Failed("permissão negada".to_owned()));
        let text = render_text(&app, 100, 30);
        assert!(text.contains("Falha ao carregar status"));
        assert!(text.contains("permissão negada"));

        app.set_status(Load::Ready(
            Status::parse(r#"{"schema":1,"available":false,"detail":"snapshot público ausente"}"#)
                .expect("unavailable"),
        ));
        let text = render_text(&app, 100, 30);
        assert!(text.contains("Status indisponível"));
        assert!(text.contains("snapshot público ausente"));
    }

    #[test]
    fn renders_diagnostics_checks_and_summary() {
        let mut app = ready_app(PUBLIC_JSON, DOCTOR_JSON);
        app.handle_key(key(KeyCode::Tab));
        let text = render_text(&app, 100, 30);
        for expected in [
            "Resumo: 1 ok · 1 warn · 1 fail",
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
    fn renders_qam_and_probe_state() {
        let mut app = ready_app(PUBLIC_JSON, DOCTOR_JSON);
        app.handle_key(key(KeyCode::Tab));
        app.handle_key(key(KeyCode::Tab));
        let text = render_text(&app, 100, 30);
        for expected in ["Modo: auto", "Fonte: file", "Probe: não executado", "Dica:"] {
            assert!(text.contains(expected), "missing {expected:?} in:\n{text}");
        }
        app.set_probe(Some("concluído".to_owned()));
        let text = render_text(&app, 100, 30);
        assert!(text.contains("Probe: concluído"));
    }

    #[test]
    fn renders_logs_with_scroll() {
        let mut app = ready_app(PUBLIC_JSON, DOCTOR_JSON);
        let lines = (0..60)
            .map(|index| format!("linha {index}"))
            .collect::<Vec<_>>()
            .join("\n");
        app.set_logs(Load::Ready(lines));
        app.handle_key(key(KeyCode::Tab));
        app.handle_key(key(KeyCode::Tab));
        app.handle_key(key(KeyCode::Tab));
        app.handle_key(key(KeyCode::End));
        let text = render_text(&app, 100, 24);
        assert!(text.contains("linha 59"), "{text}");
        assert!(!text.contains("linha 0 "), "{text}");
        app.handle_key(key(KeyCode::Home));
        let text = render_text(&app, 100, 24);
        assert!(text.contains("linha 0"), "{text}");
    }

    #[test]
    fn renders_actions_and_destructive_confirmation_modal() {
        let mut app = ready_app(PUBLIC_JSON, DOCTOR_JSON);
        for _ in 0..4 {
            app.handle_key(key(KeyCode::Tab));
        }
        let text = render_text(&app, 120, 30);
        for expected in [
            "Verificar atualização",
            "zerodeckctl update --apply --start",
            "requer sudo",
            "sem sudo",
            "destrutiva",
        ] {
            assert!(text.contains(expected), "missing {expected:?} in:\n{text}");
        }
        app.handle_key(key(KeyCode::Down));
        app.handle_key(key(KeyCode::Enter));
        assert_eq!(app.confirm_action(), Some(Action::Upgrade));
        let text = render_text(&app, 120, 30);
        for expected in [
            "Confirmar ação",
            "Atualizar agora (upgrade)",
            "zerodeckctl update --apply --start",
            "requer sudo (autorização)",
            "Enter confirmar",
            "Esc cancelar",
        ] {
            assert!(text.contains(expected), "missing {expected:?} in:\n{text}");
        }
        app.handle_key(key(KeyCode::Esc));
        let text = render_text(&app, 120, 30);
        assert!(!text.contains("Confirmar ação"), "{text}");
    }

    #[test]
    fn renders_help_overlay() {
        let mut app = ready_app(PUBLIC_JSON, DOCTOR_JSON);
        app.handle_key(key(KeyCode::Char('?')));
        let text = render_text(&app, 120, 30);
        for expected in [
            "Ajuda — teclas",
            "Shift-Tab",
            "PgUp / PgDn / End",
            "q",
            "sair",
        ] {
            assert!(text.contains(expected), "missing {expected:?} in:\n{text}");
        }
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
            "Diagnóstico",
            "QAM",
            "Logs",
            "Ações",
            "Instalação",
        ] {
            assert!(text.contains(expected), "missing {expected:?} in:\n{text}");
        }
    }
}
