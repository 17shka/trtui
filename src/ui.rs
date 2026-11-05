use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Layout, Margin, Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, Cell, Clear, List, ListItem, ListState, Paragraph, Row, Table, TableState, Wrap,
};
use rust_i18n::t;

use crate::app::{App, ConfirmKind, InputKind, Mode, Panel, PanelOrder, TranslationState};
use crate::bindings::{self, Action};
use crate::store::Format;

/// Bottom hints: action and its text from translations.
const HELP: &[(Action, &str)] = &[
    (Action::FocusNext, "action.panel"),
    (Action::Navigate, "action.select"),
    (Action::Add, "action.add"),
    (Action::Delete, "action.delete"),
    (Action::Rename, "action.rename"),
    (Action::Edit, "action.edit"),
    (Action::ToggleAllGroups, "action.collapse"),
    (Action::ToggleOrder, "action.order"),
    (Action::Duplicate, "action.duplicate"),
    (Action::SortPanel, "action.sort_panel"),
    (Action::Search, "action.search"),
    (Action::Save, "action.save"),
    (Action::Open, "action.open"),
    (Action::Quit, "action.quit"),
    (Action::SwitchLanguage, "action.lang"),
    (Action::NewEditor, "action.new"),
];

/// Translate an action hint key into the current interface language.
fn action_label(key: &str) -> String {
    match key {
        "action.panel" => t!("action.panel").to_string(),
        "action.select" => t!("action.select").to_string(),
        "action.add" => t!("action.add").to_string(),
        "action.delete" => t!("action.delete").to_string(),
        "action.rename" => t!("action.rename").to_string(),
        "action.edit" => t!("action.edit").to_string(),
        "action.collapse" => t!("action.collapse").to_string(),
        "action.order" => t!("action.order").to_string(),
        "action.duplicate" => t!("action.duplicate").to_string(),
        "action.sort_panel" => t!("action.sort_panel").to_string(),
        "action.search" => t!("action.search").to_string(),
        "action.save" => t!("action.save").to_string(),
        "action.open" => t!("action.open").to_string(),
        "action.quit" => t!("action.quit").to_string(),
        "action.lang" => t!("action.lang").to_string(),
        "action.new" => t!("action.new").to_string(),
        _ => key.to_string(),
    }
}

/// How many hints fit in one line at the given width.
fn help_items_per_row(items: &[String], available_width: usize) -> usize {
    if items.is_empty() {
        return 0;
    }
    let mut items_per_row = 1usize;
    let mut used = 0usize;
    for (i, item) in items.iter().enumerate() {
        let need = item.len() + if i > 0 { 3 } else { 0 };
        if used + need > available_width && i > 0 {
            break;
        }
        used += need;
        items_per_row = i + 1;
    }
    items_per_row.min(items.len())
}

/// Keys panel maximal width.
const KEYS_MAX_WIDTH: u16 = 40;

pub fn draw(frame: &mut Frame, app: &App) {
    let area = frame.area();

    // Calculate hint area height so all keys fit.
    let items: Vec<String> = HELP
        .iter()
        .map(|(action, label)| format!("{} {}", bindings::hint(*action), action_label(label)))
        .collect();
    let items_per_row = help_items_per_row(&items, area.width as usize);
    let help_height = if items_per_row > 0 {
        items.len().div_ceil(items_per_row)
    } else {
        0
    };

    let chunks = Layout::vertical([
        Constraint::Min(0),
        Constraint::Length(1),
        Constraint::Length(help_height as u16),
    ])
    .split(area);

    draw_main(frame, app, chunks[0]);
    draw_status(frame, app, chunks[1]);
    draw_help(frame, chunks[2], &items, items_per_row);

    match &app.mode {
        Mode::Normal => {}
        Mode::Input(kind) => draw_input(frame, app, kind, area),
        Mode::Confirm(kind) => draw_confirm(frame, kind, area),
        Mode::Search => {}
        Mode::SelectLang { .. } => draw_select_lang(frame, app, area),
        Mode::Format { .. } => draw_formats(frame, app, area),
        Mode::OpenChoice => draw_open_choice(frame, app, area),
        Mode::SortPanel { .. } => draw_sort_panel(frame, app, area),
    }
}

fn border_style(focused: bool) -> Style {
    if focused {
        Style::default().fg(Color::Cyan)
    } else {
        Style::default().fg(Color::DarkGray)
    }
}

/// Panels: in first mode — languages, keys, translations; in second — keys and translations (languages visible in translations table).
fn draw_main(frame: &mut Frame, app: &App, area: Rect) {
    let search_active = app.search.is_some();

    match app.order {
        PanelOrder::LanguagesFirst => {
            let cols = Layout::horizontal([
                Constraint::Length(langs_width(app)),
                Constraint::Length(keys_width(app)),
                Constraint::Fill(1),
            ])
            .split(area);

            let mut areas = [cols[0], cols[1], cols[2]];

            if search_active {
                let split0 =
                    Layout::vertical([Constraint::Length(3), Constraint::Min(0)]).split(cols[0]);
                let split1 =
                    Layout::vertical([Constraint::Length(3), Constraint::Min(0)]).split(cols[1]);
                let split2 =
                    Layout::vertical([Constraint::Length(3), Constraint::Min(0)]).split(cols[2]);
                areas[0] = split0[1];
                areas[1] = split1[1];
                areas[2] = split2[1];
                let search = app.search.as_ref().expect("search is active");
                draw_search_input(
                    frame,
                    app,
                    split0[0],
                    Panel::Languages,
                    search.panel == Panel::Languages,
                );
                draw_search_input(
                    frame,
                    app,
                    split1[0],
                    Panel::Keys,
                    search.panel == Panel::Keys,
                );
                draw_search_input(
                    frame,
                    app,
                    split2[0],
                    Panel::Translations,
                    search.panel == Panel::Translations,
                );
            }

            draw_lang_list(frame, app, areas[0]);
            draw_key_tree(frame, app, areas[1]);
            draw_translations(frame, app, areas[2]);
        }
        PanelOrder::KeysFirst => {
            let cols = Layout::horizontal([
                Constraint::Length(keys_width(app)),
                Constraint::Length(langs_width(app)),
                Constraint::Fill(1),
            ])
            .split(area);

            let mut areas = [cols[0], cols[1], cols[2]];

            if search_active {
                let split0 =
                    Layout::vertical([Constraint::Length(3), Constraint::Min(0)]).split(cols[0]);
                let split1 =
                    Layout::vertical([Constraint::Length(3), Constraint::Min(0)]).split(cols[1]);
                let split2 =
                    Layout::vertical([Constraint::Length(3), Constraint::Min(0)]).split(cols[2]);
                areas[0] = split0[1];
                areas[1] = split1[1];
                areas[2] = split2[1];
                let search = app.search.as_ref().expect("search is active");
                draw_search_input(
                    frame,
                    app,
                    split0[0],
                    Panel::Keys,
                    search.panel == Panel::Keys,
                );
                draw_search_input(
                    frame,
                    app,
                    split1[0],
                    Panel::Languages,
                    search.panel == Panel::Languages,
                );
                draw_search_input(
                    frame,
                    app,
                    split2[0],
                    Panel::Translations,
                    search.panel == Panel::Translations,
                );
            }

            draw_key_tree(frame, app, areas[0]);
            draw_lang_list(frame, app, areas[1]);
            draw_translations(frame, app, areas[2]);
        }
    }
}

/// Search field at the beginning of the panel.
/// `active` — true if this panel is currently receiving input.
fn draw_search_input(frame: &mut Frame, app: &App, area: Rect, panel: Panel, active: bool) {
    let search = app.search.as_ref().expect("search is active");
    let query: String = search
        .queries
        .get(&panel)
        .map(|q| q.chars().collect())
        .unwrap_or_default();
    let cursor = search.cursors.get(&panel).copied().unwrap_or(0);

    let border_color = if active { Color::Cyan } else { Color::DarkGray };
    let title_color = if active { Color::Cyan } else { Color::DarkGray };

    let block = Block::bordered()
        .title(Span::styled(
            format!(" {} ", t!("search.title")),
            Style::default()
                .fg(title_color)
                .add_modifier(Modifier::BOLD),
        ))
        .border_style(Style::default().fg(border_color));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let max_w = inner.width.saturating_sub(2) as usize;
    let start = if cursor < max_w {
        0
    } else {
        cursor + 1 - max_w
    };
    let shown: String = query.chars().skip(start).take(max_w).collect();
    let cur_off = (cursor - start) as u16;

    let mut spans = vec![Span::raw(" ")];
    spans.extend(spans_with_placeholders(
        &shown,
        Style::default().add_modifier(Modifier::BOLD),
    ));
    spans.push(Span::raw(" "));
    frame.render_widget(Paragraph::new(Line::from(spans)), inner);

    // Cursor only in active search panel and only if search is not fixed.
    if active && !search.fixed {
        frame.set_cursor_position(Position::new(inner.x + 1 + cur_off, inner.y));
    }
}

/// Keys panel takes exactly as much space as the tree needs.
/// The tree is drawn with selection indent and border — that is also included in width.
fn keys_width(app: &App) -> u16 {
    let needed = app
        .tree
        .rows
        .iter()
        .map(|row| row.prefix.chars().count() + row.name.chars().count())
        .max()
        .unwrap_or(0) as u16;
    (needed + 4).min(KEYS_MAX_WIDTH)
}

/// Languages panel takes exactly as much space as the language list needs.
/// Calculated from the longest language row: code + translated/total count.
/// Includes borders (2) and highlight symbol "▌ " (2).
fn langs_width(app: &App) -> u16 {
    let needed = app
        .lang_rows()
        .iter()
        .map(|row| {
            row.code.chars().count()
                + 1 // space
                + row.translated.to_string().chars().count()
                + 1 // "/"
                + row.total.to_string().chars().count()
        })
        .max()
        .unwrap_or(0) as u16;
    (needed + 4).min(KEYS_MAX_WIDTH)
}

/// Languages list: code and translated key count.
fn draw_lang_list(frame: &mut Frame, app: &App, area: Rect) {
    let focused = app.focus == Panel::Languages;
    let items: Vec<ListItem> = app
        .lang_rows()
        .iter()
        .map(|row| {
            // Language without translations — red, with partial — yellow.
            let code_style = match app.lang_state(&row.code) {
                TranslationState::Complete => Style::default(),
                TranslationState::Partial => Style::default().fg(Color::Yellow),
                TranslationState::Missing => Style::default().fg(Color::Red),
            };
            let mut spans = vec![Span::styled(row.code.clone(), code_style)];
            spans.push(Span::styled(
                format!(" {}/{}", row.translated, row.total),
                Style::default().fg(Color::DarkGray),
            ));
            ListItem::new(Line::from(spans))
        })
        .collect();

    let list = List::new(items)
        .block(
            Block::bordered()
                .title(format!(
                    " {} — {} ",
                    t!("panel.languages"),
                    app.store.langs.len()
                ))
                .border_style(border_style(focused)),
        )
        .highlight_style(
            Style::default()
                .bg(Color::DarkGray)
                .add_modifier(Modifier::BOLD),
        )
        .highlight_symbol("▌ ");

    let mut state = ListState::default();
    if !app.store.langs.is_empty() {
        state.select(Some(app.lang_idx.min(app.store.langs.len() - 1)));
    }
    frame.render_stateful_widget(list, area, &mut state);

    if app.store.langs.is_empty() {
        render_hint(frame, area, &t!("hint.no_langs"));
    }
}

/// Key tree: dot paths shown as hierarchy.
fn draw_key_tree(frame: &mut Frame, app: &App, area: Rect) {
    let focused = app.focus == Panel::Keys;
    let items: Vec<ListItem> = app
        .tree
        .rows
        .iter()
        .map(|row| {
            // State depends on panel mode:
            // «keys → translations» — by all languages;
            // «languages → keys → translations» — by target language.
            let state = if app.order == PanelOrder::KeysFirst {
                if row.leaf {
                    app.key_state_all_langs(&row.path)
                } else {
                    app.group_state_all_langs(&row.path)
                }
            } else {
                match app.selected_lang() {
                    Some(lang) => {
                        if row.leaf {
                            app.key_state_single_lang(&row.path, lang)
                        } else {
                            app.group_state_single_lang(&row.path, lang)
                        }
                    }
                    None => TranslationState::Complete,
                }
            };
            let name_style = match state {
                TranslationState::Complete => {
                    if row.leaf {
                        Style::default()
                    } else {
                        Style::default().fg(Color::DarkGray)
                    }
                }
                TranslationState::Partial => Style::default().fg(Color::Yellow),
                TranslationState::Missing => Style::default().fg(Color::Red),
            };

            let lines: Vec<Line> = vec![Line::from(vec![
                Span::styled(row.prefix.clone(), Style::default().fg(Color::DarkGray)),
                Span::styled(row.name.clone(), name_style),
            ])];

            ListItem::from(ratatui::text::Text::from(lines))
        })
        .collect();

    let list = List::new(items)
        .block(
            Block::bordered()
                .title(format!(" {} — {} ", t!("panel.keys"), app.store.keys.len()))
                .border_style(border_style(focused)),
        )
        .highlight_style(
            Style::default()
                .bg(Color::DarkGray)
                .add_modifier(Modifier::BOLD),
        )
        .highlight_symbol("▌ ");

    let mut state = ListState::default();
    if !app.tree.rows.is_empty() {
        state.select(Some(app.key_row.min(app.tree.rows.len() - 1)));
    }
    frame.render_stateful_widget(list, area, &mut state);

    if app.tree.rows.is_empty() {
        render_hint(frame, area, &t!("hint.no_keys"));
    }
}

/// Translations: rows match the middle panel.
fn draw_translations(frame: &mut Frame, app: &App, area: Rect) {
    let focused = app.focus == Panel::Translations;
    let rows_data = app.tr_rows();

    let title = format!(" {} ", t!("panel.translations"));

    let rows: Vec<Row> = rows_data
        .iter()
        .map(|row| {
            // Translation: placeholders highlighted, mismatch with source key — yellow.
            let mut lines: Vec<Line> = Vec::new();

            if row.is_group {
                // Group: how many of its keys are translated.
                let style = match row.state {
                    TranslationState::Complete => Style::default().fg(Color::DarkGray),
                    TranslationState::Partial => Style::default().fg(Color::Yellow),
                    TranslationState::Missing => Style::default().fg(Color::Red),
                };
                lines.push(Line::from(Span::styled(row.right.clone(), style)));
            } else if row.missing {
                lines.push(Line::from(Span::styled(
                    t!("value.empty").to_string(),
                    Style::default().fg(Color::DarkGray),
                )));
            } else {
                let style = if row.placeholders_differ {
                    Style::default().fg(Color::Yellow)
                } else {
                    Style::default()
                };
                let spans = spans_with_placeholders(&row.right, style);

                lines.push(Line::from(spans));
            }

            // Cell with multiple lines: comments on top, translation below.
            Row::new(vec![Cell::from(ratatui::text::Text::from(lines))])
        })
        .collect();

    // Both commands: one column — only translation, no header.
    let table = Table::new(rows, [Constraint::Min(0)])
        .column_spacing(1)
        .block(
            Block::bordered()
                .title(title)
                .border_style(border_style(focused)),
        )
        .row_highlight_style(Style::default().bg(Color::DarkGray));

    let mut state = TableState::default();
    if !rows_data.is_empty() {
        state.select(Some(app.tr_selected().min(rows_data.len() - 1)));
    }
    frame.render_stateful_widget(table, area, &mut state);

    if rows_data.is_empty() {
        render_hint(frame, area, &t!("hint.select_key"));
    }
}

/// Sort settings panel: toggling modes and their order.
fn draw_sort_panel(frame: &mut Frame, app: &App, area: Rect) {
    let active_sort = match app.focus {
        Panel::Languages => &app.lang_sort,
        _ => &app.key_sort,
    };
    let (tab, selected) = match app.mode {
        Mode::SortPanel { tab, selected } => (tab, selected),
        _ => (0, 0),
    };
    let options: Vec<(String, bool)> = match tab {
        0 => vec![
            (t!("sort.enabled").into_owned(), active_sort.enabled),
            (
                t!("sort.type.by_name").into_owned(),
                active_sort
                    .criteria
                    .iter()
                    .any(|c| c.sort_type == crate::tree::SortType::ByName),
            ),
            (
                t!("sort.type.by_length").into_owned(),
                active_sort
                    .criteria
                    .iter()
                    .any(|c| c.sort_type == crate::tree::SortType::ByLength),
            ),
            (
                t!("sort.missing_first").into_owned(),
                active_sort.missing_first,
            ),
        ],
        1 => vec![
            (
                t!("sort.type.by_name").into_owned(),
                active_sort
                    .criteria
                    .iter()
                    .find(|c| c.sort_type == crate::tree::SortType::ByName)
                    .is_some_and(|c| c.inverse),
            ),
            (
                t!("sort.type.by_length").into_owned(),
                active_sort
                    .criteria
                    .iter()
                    .find(|c| c.sort_type == crate::tree::SortType::ByLength)
                    .is_some_and(|c| c.inverse),
            ),
        ],
        _ => Vec::new(),
    };

    let width = 42.min(area.width.saturating_sub(4));
    let height = 12.min(area.height.saturating_sub(4));
    let rect = centered_rect(width, height, area);

    frame.render_widget(Clear, rect);
    frame.render_widget(
        Block::bordered()
            .title(format!(" {} ", t!("action.sort_panel")))
            .border_style(border_style(true)),
        rect,
    );

    let items: Vec<ListItem> = options
        .iter()
        .enumerate()
        .map(|(i, (label, enabled))| {
            let marker = if i == selected { "► " } else { "  " };
            let state = if *enabled { "[x]" } else { "[ ]" };
            ListItem::from(format!("{marker}{state} {}", label))
        })
        .collect();

    let list = List::new(items);
    frame.render_widget(
        list,
        rect.inner(Margin {
            vertical: 1,
            horizontal: 1,
        }),
    );
}

/// Text with highlighted placeholders `%{name}`.
fn spans_with_placeholders(text: &str, style: Style) -> Vec<Span<'static>> {
    let mut spans = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("%{") {
        if start > 0 {
            spans.push(Span::styled(rest[..start].to_string(), style));
        }
        let after = &rest[start + 2..];
        match after.find('}') {
            Some(end) => {
                spans.push(Span::styled(
                    format!("%{{{}}}", &after[..end]),
                    style.fg(Color::Cyan).add_modifier(Modifier::BOLD),
                ));
                rest = &after[end + 1..];
            }
            None => {
                spans.push(Span::styled(rest[start..].to_string(), style));
                rest = "";
            }
        }
    }
    if !rest.is_empty() {
        spans.push(Span::styled(rest.to_string(), style));
    }
    spans
}

/// Bottom line: search, message, or sort modes.
fn draw_status(frame: &mut Frame, app: &App, area: Rect) {
    let labels = app.sort_labels();
    let line = if labels.is_empty() {
        Line::default()
    } else {
        Line::from(Span::styled(
            format!(" {}", t!("msg.sorted", sort = labels.join(", "))),
            Style::default().fg(Color::DarkGray),
        ))
    };
    frame.render_widget(Paragraph::new(line), area);
}

/// Bottom hints are collected from key table and action texts,
/// so key names are not stored in translations.
fn draw_help(frame: &mut Frame, area: Rect, items: &[String], items_per_row: usize) {
    if items.is_empty() {
        return;
    }

    let n_cols = items_per_row;
    let n_rows = items.len().div_ceil(n_cols);

    let mut lines: Vec<Line> = Vec::new();
    for row in 0..n_rows {
        let mut cells = Vec::new();
        for col in 0..n_cols {
            let idx = col * n_rows + row;
            if idx < items.len() {
                cells.push(items[idx].clone());
            }
        }
        lines.push(Line::from(cells.join("   ")));
    }

    frame.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: true })
            .alignment(Alignment::Center)
            .style(Style::default().fg(Color::White)),
        area,
    );
}

/// Open source selection dialog: file or folder.
fn draw_open_choice(frame: &mut Frame, _app: &App, area: Rect) {
    let width = 28.min(area.width.saturating_sub(4)).max(24);
    let dlg = centered_rect(width, 5, area);
    frame.render_widget(Clear, dlg);

    let block = Block::bordered()
        .title(Span::styled(
            format!(" {} ", t!("dialog.open")),
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        ))
        .border_style(Style::default().fg(Color::Yellow));
    let inner = block.inner(dlg);
    frame.render_widget(block, dlg);

    let items = [
        format!(" f — {}", t!("open.choice_file")),
        format!(" d — {}", t!("open.choice_folder")),
    ];
    let text = items.join("   ");
    frame.render_widget(
        Paragraph::new(text).style(Style::default().fg(Color::White)),
        inner,
    );

    render_hint_at(
        frame,
        Rect {
            x: inner.x,
            y: inner.y + inner.height.saturating_sub(1),
            width: inner.width,
            height: 1,
        },
        &format!("{} {}", bindings::hint(Action::Cancel), t!("action.cancel")),
    );
}

fn draw_input(frame: &mut Frame, app: &App, kind: &InputKind, area: Rect) {
    let title = match kind {
        InputKind::NewKey => t!("dialog.new_key").to_string(),
        InputKind::RenameKey(key) => t!("dialog.rename_key", key = key).to_string(),
        InputKind::NewLang => t!("dialog.new_lang").to_string(),
        InputKind::RenameLang(lang) => t!("dialog.rename_lang", lang = lang).to_string(),
        InputKind::EditTranslation { key, lang } => {
            t!("dialog.edit_translation", lang = lang, key = key).to_string()
        }
    };

    let width = 64.min(area.width.saturating_sub(4)).max(20);
    let dlg = centered_rect(width, 5, area);
    frame.render_widget(Clear, dlg);

    let block = Block::bordered()
        .title(Span::styled(
            format!(" {title} "),
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        ))
        .border_style(Style::default().fg(Color::Yellow));
    let inner = block.inner(dlg);
    frame.render_widget(block, dlg);

    let max_w = inner.width.saturating_sub(2) as usize;
    let start = if app.cursor < max_w {
        0
    } else {
        app.cursor + 1 - max_w
    };
    let shown: String = app.input.iter().skip(start).take(max_w).collect();
    let cur_off = (app.cursor - start) as u16;

    // Placeholders `%{name}` highlighted, as when viewing.
    let mut spans = vec![Span::raw(" ")];
    spans.extend(spans_with_placeholders(
        &shown,
        Style::default().add_modifier(Modifier::BOLD),
    ));
    spans.push(Span::raw(" "));
    frame.render_widget(Paragraph::new(Line::from(spans)), inner);

    render_hint_at(
        frame,
        Rect {
            x: inner.x,
            y: inner.y + inner.height.saturating_sub(1),
            width: inner.width,
            height: 1,
        },
        &format!(
            "{} {}  ·  {} {}",
            bindings::hint(Action::Apply),
            t!("action.apply"),
            bindings::hint(Action::Cancel),
            t!("action.cancel")
        ),
    );

    frame.set_cursor_position(Position::new(inner.x + 1 + cur_off, inner.y));
}

/// File format selection window: then the system save dialog opens.
fn draw_formats(frame: &mut Frame, app: &App, area: Rect) {
    let query = match app.mode {
        Mode::Format { ref query, .. } => query.clone(),
        _ => String::new(),
    };

    // Filter formats by query.
    let filtered: Vec<Format> = Format::ALL
        .iter()
        .filter(|f| {
            let short = f.short_name().to_lowercase();
            let q = query.to_lowercase();
            short.contains(&q)
        })
        .copied()
        .collect();

    let width = 60.min(area.width.saturating_sub(4)).max(30);
    let list_height = filtered.len().saturating_add(1) as u16;
    let height = (list_height + 7).min(area.height.saturating_sub(2)).max(10);
    let dlg = centered_rect(width, height, area);
    frame.render_widget(Clear, dlg);

    let block = Block::bordered()
        .title(Span::styled(
            format!(" {} ", t!("dialog.format")),
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        ))
        .border_style(Style::default().fg(Color::Yellow));
    let inner = block.inner(dlg);
    frame.render_widget(block, dlg);

    // Split into search field, table, and hint.
    let layout = Layout::vertical([
        Constraint::Length(3),
        Constraint::Min(1),
        Constraint::Length(1),
    ])
    .split(inner);
    let search_area = layout[0];
    let list_area = layout[1];
    let hint_area = layout[2];

    // Query input field (like in search panel: Cyan border + title).
    let search_block = Block::bordered()
        .title(Span::styled(
            format!(" {} ", t!("search.title")),
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ))
        .border_style(Style::default().fg(Color::Cyan));
    let search_inner = search_block.inner(search_area);
    frame.render_widget(search_block, search_area);

    let max_w = search_inner.width.saturating_sub(2) as usize;
    let shown: String = query.chars().take(max_w).collect();
    let mut spans = vec![Span::raw(" ")];
    spans.extend(spans_with_placeholders(
        &shown,
        Style::default().add_modifier(Modifier::BOLD),
    ));
    spans.push(Span::raw(" "));
    frame.render_widget(Paragraph::new(Line::from(spans)), search_inner);

    // Formats table: one column with short name.
    let rows: Vec<Row> = filtered
        .iter()
        .enumerate()
        .map(|(i, f)| {
            let is_selected = i == app.format_idx.min(filtered.len().saturating_sub(1));
            let style = if is_selected {
                Style::default()
                    .bg(Color::DarkGray)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default()
            };
            Row::new([Cell::new(f.short_name()).style(style)])
        })
        .collect();
    let widths = [Constraint::Min(0)];
    let table = Table::new(rows, widths)
        .row_highlight_style(Style::default().bg(Color::DarkGray))
        .highlight_symbol("\u{2502} ");
    let mut state = TableState::default();
    if !filtered.is_empty() {
        state.select(Some(app.format_idx.min(filtered.len().saturating_sub(1))));
    }
    frame.render_stateful_widget(table, list_area, &mut state);

    render_hint_at(
        frame,
        hint_area,
        &format!(
            "{} {}  \u{00b7}  {} {}",
            bindings::hint(Action::Apply),
            t!("action.apply"),
            bindings::hint(Action::Cancel),
            t!("action.cancel")
        ),
    );
}

fn draw_confirm(frame: &mut Frame, kind: &ConfirmKind, area: Rect) {
    let (title, question, hint) = match kind {
        ConfirmKind::DeleteKey(key) => (
            t!("dialog.delete_key").to_string(),
            t!("dialog.delete_key_q", key = key).to_string(),
            format!(
                "{} {}  ·  {} {}",
                bindings::hint(Action::Yes),
                t!("action.yes"),
                bindings::hint(Action::No),
                t!("action.no")
            ),
        ),
        ConfirmKind::DeleteLang(lang) => (
            t!("dialog.delete_lang").to_string(),
            t!("dialog.delete_lang_q", lang = lang).to_string(),
            format!(
                "{} {}  ·  {} {}",
                bindings::hint(Action::Yes),
                t!("action.yes"),
                bindings::hint(Action::No),
                t!("action.no")
            ),
        ),
        ConfirmKind::DeleteGroup(path) => (
            t!("dialog.delete_group").to_string(),
            t!("dialog.delete_group_q", path = path).to_string(),
            format!(
                "{} {}  ·  {} {}",
                bindings::hint(Action::Yes),
                t!("action.yes"),
                bindings::hint(Action::No),
                t!("action.no")
            ),
        ),
        ConfirmKind::Quit => (
            t!("dialog.quit").to_string(),
            t!("dialog.quit_q").to_string(),
            format!(
                "{} {}  ·  {} {}",
                bindings::hint(Action::Yes),
                t!("action.yes"),
                bindings::hint(Action::No),
                t!("action.no")
            ),
        ),
        ConfirmKind::NewEditor => (
            t!("dialog.new_editor").to_string(),
            t!("dialog.new_editor_q").to_string(),
            format!(
                "{} {}  ·  {} {}  ·  {} {}",
                bindings::hint(Action::Yes),
                t!("action.save_open"),
                bindings::hint(Action::No),
                t!("action.dont_save_open"),
                bindings::hint(Action::Cancel),
                t!("action.cancel")
            ),
        ),
    };

    let width = 60.min(area.width.saturating_sub(4)).max(30);
    let dlg = centered_rect(width, 5, area);
    frame.render_widget(Clear, dlg);

    let block = Block::bordered()
        .title(format!(" {title} "))
        .border_style(Style::default().fg(Color::Red));
    let inner = block.inner(dlg);
    frame.render_widget(block, dlg);

    frame.render_widget(
        Paragraph::new(format!(" {question}")).wrap(Wrap { trim: false }),
        inner,
    );
    render_hint_at(
        frame,
        Rect {
            x: inner.x,
            y: inner.y + inner.height.saturating_sub(1),
            width: inner.width,
            height: 1,
        },
        &hint,
    );
}

/// Interface language selection menu with search.
fn draw_select_lang(frame: &mut Frame, app: &App, area: Rect) {
    let width = 40.min(area.width.saturating_sub(4)).max(24);
    let height = (app.ui_locales.len() as u16 + 6)
        .min(area.height.saturating_sub(2))
        .max(10);
    let dlg = centered_rect(width, height, area);
    frame.render_widget(Clear, dlg);

    let block = Block::bordered()
        .title(Span::styled(
            format!(" {} ", t!("action.lang")),
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        ))
        .border_style(Style::default().fg(Color::Yellow));
    let inner = block.inner(dlg);
    frame.render_widget(block, dlg);

    // Search field at the beginning of the menu.
    let sl_areas = Layout::vertical([
        Constraint::Length(3),
        Constraint::Min(0),
        Constraint::Length(1),
    ])
    .split(inner);
    let search_area = sl_areas[0];
    let list_area = sl_areas[1];

    // Filter languages by query.
    let (selected, query) = match app.mode {
        Mode::SelectLang {
            selected,
            ref query,
        } => (selected, query.clone()),
        _ => (0, String::new()),
    };
    let filtered: Vec<&String> = app
        .ui_locales
        .iter()
        .filter(|lang| lang.to_lowercase().contains(&query.to_lowercase()))
        .collect();

    // Draw query input field (like in search panel: border and title).
    let search_block = Block::bordered()
        .title(Span::styled(
            format!(" {} ", t!("search.title")),
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ))
        .border_style(Style::default().fg(Color::Cyan));
    let search_inner = search_block.inner(search_area);
    frame.render_widget(search_block, search_area);

    let max_w = search_inner.width.saturating_sub(2) as usize;
    let shown: String = query.chars().take(max_w).collect();
    let mut spans = vec![Span::raw(" ")];
    spans.extend(spans_with_placeholders(
        &shown,
        Style::default().add_modifier(Modifier::BOLD),
    ));
    spans.push(Span::raw(" "));
    frame.render_widget(Paragraph::new(Line::from(spans)), search_inner);

    // Draw filtered language list.
    let items: Vec<ListItem> = filtered
        .iter()
        .enumerate()
        .map(|(i, lang)| {
            let is_selected = i == selected;
            let style = if is_selected {
                Style::default()
                    .bg(Color::DarkGray)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default()
            };
            ListItem::new(Line::from(Span::styled((*lang).clone(), style)))
        })
        .collect();
    let list = List::new(items)
        .highlight_style(Style::default().bg(Color::DarkGray))
        .highlight_symbol("▌ ");
    let mut state = ListState::default();
    if !filtered.is_empty() {
        state.select(Some(selected.min(filtered.len().saturating_sub(1))));
    }
    frame.render_stateful_widget(list, list_area, &mut state);
    let hint = format!(
        "{} {} · {} {}",
        bindings::hint(Action::Apply),
        t!("action.apply"),
        bindings::hint(Action::Cancel),
        t!("action.cancel")
    );
    render_hint_at(frame, sl_areas[2], &hint);
}

fn render_hint(frame: &mut Frame, area: Rect, text: &str) {
    let inner = Block::bordered().inner(area);
    let rows = Layout::vertical([
        Constraint::Fill(1),
        Constraint::Length(1),
        Constraint::Fill(1),
    ])
    .split(inner);
    render_hint_at(frame, rows[1], text);
}

fn render_hint_at(frame: &mut Frame, area: Rect, text: &str) {
    frame.render_widget(
        Paragraph::new(text)
            .alignment(Alignment::Center)
            .style(Style::default().fg(Color::DarkGray)),
        area,
    );
}

fn centered_rect(width: u16, height: u16, area: Rect) -> Rect {
    let vertical = Layout::vertical([
        Constraint::Fill(1),
        Constraint::Length(height),
        Constraint::Fill(1),
    ])
    .split(area);
    let horizontal = Layout::horizontal([
        Constraint::Fill(1),
        Constraint::Length(width),
        Constraint::Fill(1),
    ])
    .split(vertical[1]);
    horizontal[1]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{App, PanelOrder};
    use crate::store::Format;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    fn sample(locale: &str, order: PanelOrder) -> App {
        let dir = std::env::temp_dir().join(format!("trtui_test_ui_{locale}"));
        let _ = std::fs::remove_dir_all(&dir);
        let langs = vec!["en".to_string(), "ru".to_string()];
        let mut app = App::new(Some(dir), &langs.clone(), langs, locale.to_string());
        app.order = order;
        app.store.add_lang("en");
        app.store.add_lang("ru");
        app.store.add_key("settings.menu.title");
        app.store.add_key("settings.menu.appearance.theme");
        app.store.add_key("about");
        app.store.add_key("advanced");
        app.rebuild_tree();
        app.store
            .set_translation("settings.menu.title", "ru", "Заголовок");
        app.store
            .set_translation("settings.menu.appearance.theme", "ru", "");
        app.store.set_translation("about", "ru", "");
        app.store.set_translation("advanced", "ru", "");
        app
    }

    fn render(app: &App) -> String {
        let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
        terminal.draw(|frame| draw(frame, app)).unwrap();
        let buffer = terminal.backend().buffer().clone();
        buffer
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect::<String>()
    }

    #[test]
    fn russian_interface_has_no_missing_keys() {
        let _guard = crate::i18n::LOCALE_LOCK.lock().unwrap();
        rust_i18n::set_locale("ru");
        let text = render(&sample("ru", PanelOrder::LanguagesFirst));
        assert!(text.contains("Языки"));
        assert!(text.contains("Ключи"));
        assert!(text.contains("Переводы"));
        assert_no_raw_keys(&text);
    }

    #[test]
    fn english_interface_has_no_missing_keys() {
        let _guard = crate::i18n::LOCALE_LOCK.lock().unwrap();
        rust_i18n::set_locale("en");
        let text = render(&sample("en", PanelOrder::LanguagesFirst));
        assert!(text.contains("Languages"));
        assert!(text.contains("Keys"));
        assert!(text.contains("Translations"));
        assert_no_raw_keys(&text);
    }

    #[test]
    fn keys_are_shown_as_hierarchy() {
        let _guard = crate::i18n::LOCALE_LOCK.lock().unwrap();
        rust_i18n::set_locale("en");
        let text = render(&sample("en", PanelOrder::LanguagesFirst));
        assert!(text.contains("settings"));
        assert!(text.contains("menu"));
        assert!(text.contains("appearance"));
        assert!(text.contains("theme"));
    }

    #[test]
    fn untranslated_keys_are_yellow_and_groups_follow_their_keys() {
        let _guard = crate::i18n::LOCALE_LOCK.lock().unwrap();
        rust_i18n::set_locale("en");
        let mut app = sample("en", PanelOrder::LanguagesFirst);
        // Less than half of the keys are translated into Russian.
        app.lang_idx = 1;
        app.rebuild_tree();

        // Remove English translation from "settings.menu.title" — only Russian will remain.
        app.store
            .trs
            .get_mut("settings.menu.title")
            .map(|trs| trs.remove("en"));
        // Remove all translations from "about" — key has no translations in any language.
        app.store.trs.get_mut("about").map(|trs| trs.clear());

        // Yellow key: translation is not in all languages.
        let yellow_row = app
            .tree
            .rows
            .iter()
            .find(|row| row.leaf && row.path == "settings.menu.title")
            .expect("key settings.menu.title exists");
        assert_eq!(
            app.key_state_all_langs(&yellow_row.path),
            TranslationState::Partial
        );

        // Red key: no translations in any language.
        let red_row = app
            .tree
            .rows
            .iter()
            .find(|row| row.leaf && row.path == "about")
            .expect("key about exists");
        assert_eq!(
            app.key_state_all_langs(&red_row.path),
            TranslationState::Missing
        );

        // Group is yellow if it has a yellow key.
        assert_eq!(
            app.group_state_all_langs("settings"),
            TranslationState::Partial
        );
    }

    #[test]
    fn language_state_is_partial_when_some_keys_are_missing() {
        let _guard = crate::i18n::LOCALE_LOCK.lock().unwrap();
        rust_i18n::set_locale("en");
        let mut app = sample("en", PanelOrder::LanguagesFirst);
        app.store.set_translation("about", "ru", "");
        assert_eq!(app.lang_state("ru"), TranslationState::Partial);
        assert_eq!(app.lang_state("en"), TranslationState::Complete);
    }

    #[test]
    fn both_panel_orders_are_rendered() {
        let _guard = crate::i18n::LOCALE_LOCK.lock().unwrap();
        rust_i18n::set_locale("en");
        for order in [PanelOrder::LanguagesFirst, PanelOrder::KeysFirst] {
            let text = render(&sample("en", order));
            assert!(text.contains("Keys"));
            assert!(text.contains("Translations"));
        }
        // In the second mode there is a separate languages panel.
        let text = render(&sample("en", PanelOrder::KeysFirst));
        assert!(text.contains("Languages —"));
    }

    /// Unreplaced rust-i18n key is returned as is: `panel.keys`.
    fn assert_no_raw_keys(text: &str) {
        for prefix in [
            "panel.", "hint.", "table.", "value.", "action.", "dialog.", "error.", "msg.", "sort.",
            "format.", "search.",
        ] {
            assert!(
                !text.contains(prefix),
                "key {prefix} remains in the interface"
            );
        }
    }

    /// Print layout to terminal: `cargo test dump_layout -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn dump_layout() {
        let _guard = crate::i18n::LOCALE_LOCK.lock().unwrap();
        rust_i18n::set_locale("ru");
        for order in [PanelOrder::LanguagesFirst, PanelOrder::KeysFirst] {
            let mut app = sample("ru", order);
            app.store
                .set_translation("languageDisplayName", "en", "English");
            app.store
                .set_translation("languageDisplayName", "ru", "Русский");
            let mut terminal = Terminal::new(TestBackend::new(110, 16)).unwrap();
            terminal.draw(|frame| draw(frame, &app)).unwrap();
            let buffer = terminal.backend().buffer().clone();
            for y in 0..buffer.area.height {
                let mut line = String::new();
                for x in 0..buffer.area.width {
                    line.push_str(buffer[(x, y)].symbol());
                }
                println!("{line}");
            }
            println!();
        }

        // Search and save dialog.
        let mut app = sample("ru", PanelOrder::LanguagesFirst);
        app.focus = Panel::Keys;
        app.search = Some(crate::app::Search {
            scope: crate::app::SearchScope::Focused,
            panel: Panel::Keys,
            queries: std::collections::HashMap::from([(Panel::Keys, "menu".to_string())]),
            cursors: std::collections::HashMap::from([(Panel::Keys, 0)]),
            fixed: false,
        });
        app.rebuild_tree();
        let mut terminal = Terminal::new(TestBackend::new(110, 12)).unwrap();
        terminal.draw(|frame| draw(frame, &app)).unwrap();
        let buffer = terminal.backend().buffer().clone();
        for y in 0..buffer.area.height {
            let mut line = String::new();
            for x in 0..buffer.area.width {
                line.push_str(buffer[(x, y)].symbol());
            }
            println!("{line}");
        }
        println!();

        // Format selection window.
        let mut app = sample("ru", PanelOrder::LanguagesFirst);
        app.mode = Mode::Format {
            format: Format::YmlV1,
            query: String::new(),
        };
        app.format_idx = 1;
        let mut terminal = Terminal::new(TestBackend::new(110, 16)).unwrap();
        terminal.draw(|frame| draw(frame, &app)).unwrap();
        let buffer = terminal.backend().buffer().clone();
        for y in 0..buffer.area.height {
            let mut line = String::new();
            for x in 0..buffer.area.width {
                line.push_str(buffer[(x, y)].symbol());
            }
            println!("{line}");
        }
    }
}
