//! Rendering.
//!
//! The interface is three panels in the order chosen by [`PanelOrder`], a
//! status line and the bottom key hints. Lists are drawn with the selection
//! state kept in [`App`]; dialogs reuse the `ratatui-interact` input, list
//! picker and checkbox widgets.

use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, Cell, Clear, List, ListItem, ListState, Paragraph, Row, Table, TableState, Wrap,
};
use ratatui_interact::components::{Input, InputStyle, ListPicker, ListPickerStyle};
use rust_i18n::t;

use crate::app::{App, ConfirmKind, InputKind, Mode, Panel, PanelOrder, Picker, TranslationState};
use crate::bindings::{self, Action};
use crate::i18n;
use crate::store::Format;
use crate::tree::SortDirection;

/// Bottom hints: actions in display order.
const HELP: &[Action] = &[
    Action::FocusNext,
    Action::Navigate,
    Action::Add,
    Action::Delete,
    Action::Rename,
    Action::Edit,
    Action::ToggleGroup,
    Action::ToggleAllGroups,
    Action::ToggleOrder,
    Action::SortPanel,
    Action::Search,
    Action::Save,
    Action::Open,
    Action::Quit,
    Action::SwitchLanguage,
    Action::NewEditor,
];

/// Keys panel maximal width.
const KEYS_MAX_WIDTH: u16 = 40;

pub fn draw(frame: &mut Frame, app: &App) {
    let area = frame.area();

    let items: Vec<String> = HELP
        .iter()
        .map(|action| {
            format!(
                "{} {}",
                bindings::hint(*action),
                i18n::action_label(*action)
            )
        })
        .collect();
    let items_per_row = help_items_per_row(&items, area.width as usize);
    let help_height = if items_per_row == 0 {
        0
    } else {
        items.len().div_ceil(items_per_row)
    };

    // The status line is shown only when there is something to report.
    let status_height = if app.message.is_some() { 1 } else { 0 };
    let chunks = Layout::vertical([
        Constraint::Min(0),
        Constraint::Length(status_height),
        Constraint::Length(help_height as u16),
    ])
    .split(area);

    draw_main(frame, app, chunks[0]);
    if status_height > 0 {
        draw_status(frame, app, chunks[1]);
    }
    draw_help(frame, chunks[2], &items, items_per_row);

    match &app.mode {
        Mode::Normal | Mode::Search => {}
        Mode::Input(kind) => draw_input(frame, app, kind, area),
        Mode::Confirm(kind) => draw_confirm(frame, kind, area),
        Mode::SelectLang(_) => draw_select_lang(frame, app, area),
        Mode::Format(_) => draw_formats(frame, app, area),
        Mode::OpenChoice(_) => draw_open_choice(frame, app, area),
        Mode::SortPanel { .. } => draw_sort_panel(frame, app, area),
    }
}

/// How many hints fit in one line at the given width.
fn help_items_per_row(items: &[String], available_width: usize) -> usize {
    if items.is_empty() {
        return 0;
    }
    let mut items_per_row = 1usize;
    let mut used = 0usize;
    let mut previous = false;
    for (i, item) in items.iter().enumerate() {
        let width = item.chars().count();
        let need = width + if previous { 3 } else { 0 };
        if used + need > available_width && i > 0 {
            break;
        }
        used += need;
        items_per_row = i + 1;
        previous = true;
    }
    items_per_row.min(items.len())
}

fn border_style(focused: bool) -> Style {
    if focused {
        Style::default().fg(Color::Cyan)
    } else {
        Style::default().fg(Color::DarkGray)
    }
}

/// Main panels in screen order; each panel gets a search field while searching.
fn draw_main(frame: &mut Frame, app: &App, area: Rect) {
    let panels = app.panels();
    let constraints = panels.iter().map(|panel| match panel {
        Panel::Languages => Constraint::Length(langs_width(app)),
        Panel::Keys => Constraint::Length(keys_width(app)),
        Panel::Translations => Constraint::Fill(1),
    });
    let cols = Layout::horizontal(constraints).split(area);

    for (panel, col) in panels.iter().zip(cols.iter()) {
        let content = if app.search.is_some() {
            let rows = Layout::vertical([Constraint::Length(3), Constraint::Min(0)]).split(*col);
            draw_search_input(frame, app, rows[0], *panel);
            rows[1]
        } else {
            *col
        };
        match panel {
            Panel::Languages => draw_lang_list(frame, app, content),
            Panel::Keys => draw_key_tree(frame, app, content),
            Panel::Translations => draw_translations(frame, app, content),
        }
    }
}

/// Search field at the beginning of a panel.
fn draw_search_input(frame: &mut Frame, app: &App, area: Rect, panel: Panel) {
    let Some(search) = app.search.as_ref() else {
        return;
    };
    let mut state = search.input(panel).cloned().unwrap_or_default();
    state.focused = search.panel == panel && !search.fixed;
    let color = if search.panel == panel {
        Color::Cyan
    } else {
        Color::DarkGray
    };
    let style = InputStyle::default()
        .focused_border(color)
        .unfocused_border(color);
    let title = t!("search.title").to_string();
    Input::new(&state)
        .label(&title)
        .style(style)
        .render_stateful(frame, area);
}

/// Width of the keys panel: as much as the tree needs, within limits.
fn keys_width(app: &App) -> u16 {
    let needed = app
        .tree
        .rows
        .iter()
        .map(|row| row.prefix.chars().count() + row.name.chars().count() + 2)
        .max()
        .unwrap_or(0) as u16;
    let title = format!(" {} — {} ", t!("panel.keys"), app.store.keys.len());
    let min_width = title.chars().count() as u16;
    (needed + 4).max(min_width).min(KEYS_MAX_WIDTH)
}

/// Width of the languages panel: the longest code plus its counter.
fn langs_width(app: &App) -> u16 {
    let needed = app
        .lang_rows()
        .iter()
        .map(|row| {
            row.code.chars().count()
                + 1
                + row.translated.to_string().chars().count()
                + 1
                + row.total.to_string().chars().count()
                + 3
        })
        .max()
        .unwrap_or(0) as u16;
    let title = format!(" {} ", t!("panel.languages"));
    let min_width = title.chars().count() as u16;
    (needed + 4).max(min_width).min(KEYS_MAX_WIDTH)
}

/// Languages list: code and translated key count.
fn draw_lang_list(frame: &mut Frame, app: &App, area: Rect) {
    let focused = app.focus == Panel::Languages;
    let rows = app.lang_rows();
    let items: Vec<ListItem> = rows
        .iter()
        .map(|row| {
            let code_style = match app.lang_state(&row.code) {
                TranslationState::Complete => Style::default(),
                TranslationState::Partial => Style::default().fg(Color::Yellow),
                TranslationState::Missing => Style::default().fg(Color::Red),
            };
            let spans = vec![
                Span::styled(row.code.clone(), code_style),
                Span::styled(
                    format!(" {}/{}   ", row.translated, row.total),
                    Style::default().fg(Color::DarkGray),
                ),
            ];
            ListItem::new(Line::from(spans))
        })
        .collect();

    let list = List::new(items)
        .block(
            Block::bordered()
                .title(format!(" {} ", t!("panel.languages")))
                .border_style(border_style(focused)),
        )
        .highlight_style(
            Style::default()
                .bg(Color::DarkGray)
                .add_modifier(Modifier::BOLD),
        )
        .highlight_symbol("▌ ");

    let mut state = ListState::default();
    if !rows.is_empty() {
        state.select(Some(app.lang_idx.min(rows.len() - 1)));
    }
    frame.render_stateful_widget(list, area, &mut state);

    if rows.is_empty() {
        render_hint(frame, area, &t!("hint.no_langs"));
    }
}

/// Key tree: dot paths shown as hierarchy.
fn draw_key_tree(frame: &mut Frame, app: &App, area: Rect) {
    let focused = app.focus == Panel::Keys;
    let lang = app.selected_lang();
    let items: Vec<ListItem> = app
        .tree
        .rows
        .iter()
        .map(|row| {
            // «keys → translations» uses all languages, the other order uses
            // the selected one.
            let state = if app.order == PanelOrder::KeysFirst {
                if row.leaf {
                    app.key_state_all_langs(&row.path)
                } else {
                    app.group_state_all_langs(&row.path)
                }
            } else {
                match &lang {
                    Some(lang) if row.leaf => app.key_state_single_lang(&row.path, lang),
                    Some(lang) => app.group_state_single_lang(&row.path, lang),
                    None => TranslationState::Complete,
                }
            };
            let name_style = match state {
                TranslationState::Complete if row.leaf => Style::default(),
                TranslationState::Complete => Style::default().fg(Color::DarkGray),
                TranslationState::Partial => Style::default().fg(Color::Yellow),
                TranslationState::Missing => Style::default().fg(Color::Red),
            };

            ListItem::new(Line::from(vec![
                Span::styled(row.prefix.clone(), Style::default().fg(Color::DarkGray)),
                Span::styled(row.name.clone(), name_style),
            ]))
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

    let rows: Vec<Row> = rows_data
        .iter()
        .map(|row| {
            let lines: Vec<Line> = if row.is_group {
                let style = match row.state {
                    TranslationState::Complete => Style::default().fg(Color::DarkGray),
                    TranslationState::Partial => Style::default().fg(Color::Yellow),
                    TranslationState::Missing => Style::default().fg(Color::Red),
                };
                vec![Line::from(Span::styled(row.right.clone(), style))]
            } else if row.missing {
                vec![Line::from(Span::styled(
                    t!("value.empty").to_string(),
                    Style::default().fg(Color::DarkGray),
                ))]
            } else {
                let style = if row.placeholders_differ {
                    Style::default().fg(Color::Yellow)
                } else {
                    Style::default()
                };
                vec![Line::from(spans_with_placeholders(&row.right, style))]
            };
            Row::new(vec![Cell::from(ratatui::text::Text::from(lines))])
        })
        .collect();

    let table = Table::new(rows, [Constraint::Min(0)])
        .column_spacing(1)
        .block(
            Block::bordered()
                .title(format!(" {} ", t!("panel.translations")))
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

/// Sort settings: one three-state checkbox row per field.
///
/// Enter cycles the selected rule, Left/Right move the row and Esc closes;
/// changes are applied immediately.
fn draw_sort_panel(frame: &mut Frame, app: &App, area: Rect) {
    let Mode::SortPanel { field: selected } = &app.mode else {
        return;
    };
    let selected = *selected;
    let config = app.sort_config();
    let fields = config.ordered_fields();

    let width = 48.min(area.width.saturating_sub(4)).max(30);
    let height = (fields.len() as u16 + 3).min(area.height.saturating_sub(2));
    let target = match app.sort_target() {
        Panel::Languages => t!("panel.languages"),
        _ => t!("panel.keys"),
    };
    let title = format!("{} — {target}", t!("dialog.sort_panel"));
    let inner = dialog_frame(frame, area, width, height, &title, Color::Cyan);
    let parts = Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).split(inner);

    for (i, field) in fields.iter().enumerate() {
        let y = parts[0].y + i as u16;
        if y >= parts[0].bottom() {
            break;
        }
        let (marker, marker_style) = match config.direction(*field) {
            None => ("[ ]", Style::default().fg(Color::DarkGray)),
            Some(SortDirection::Ascending) => ("[+]", Style::default().fg(Color::Green)),
            Some(SortDirection::Descending) => ("[-]", Style::default().fg(Color::Yellow)),
        };
        let cursor = if *field == selected { "▌ " } else { "  " };
        let label_style = if *field == selected {
            Style::default().add_modifier(Modifier::BOLD)
        } else {
            Style::default()
        };
        let line = Line::from(vec![
            Span::styled(cursor, Style::default().fg(Color::Yellow)),
            Span::styled(marker, marker_style),
            Span::raw(" "),
            Span::styled(i18n::sort_field(*field), label_style),
        ]);
        frame.render_widget(
            Paragraph::new(line),
            Rect::new(parts[0].x, y, parts[0].width, 1),
        );
    }

    render_hint_at(frame, parts[1], &edit_close_hint());
}

/// Splits text into spans, highlighting rust-i18n placeholders.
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

/// Bottom line: errors only.
fn draw_status(frame: &mut Frame, app: &App, area: Rect) {
    let Some(message) = &app.message else {
        return;
    };
    frame.render_widget(
        Paragraph::new(Span::styled(
            format!(" {message}"),
            Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
        )),
        area,
    );
}

/// Bottom hints are collected from the key table and action texts.
fn draw_help(frame: &mut Frame, area: Rect, items: &[String], items_per_row: usize) {
    if items.is_empty() {
        return;
    }
    let n_rows = items.len().div_ceil(items_per_row);
    let mut lines: Vec<Line> = Vec::new();
    for row in 0..n_rows {
        let mut cells = Vec::new();
        for col in 0..items_per_row {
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

/// Interface language selection menu with search.
fn draw_select_lang(frame: &mut Frame, app: &App, area: Rect) {
    let Mode::SelectLang(picker) = &app.mode else {
        return;
    };
    let locales: Vec<String> = i18n::filter_locales(&app.ui_locales, picker.query.text())
        .into_iter()
        .cloned()
        .collect();
    draw_picker(
        frame,
        area,
        t!("dialog.language").as_ref(),
        picker,
        &locales,
        &edit_close_hint(),
    );
}

/// File format selection window: the system save dialog opens next.
fn draw_formats(frame: &mut Frame, app: &App, area: Rect) {
    let Mode::Format(picker) = &app.mode else {
        return;
    };
    let formats = Format::matching(picker.query.text());
    let labels: Vec<String> = formats
        .iter()
        .map(|format| format.short_name().to_string())
        .collect();
    draw_picker(
        frame,
        area,
        t!("dialog.format").as_ref(),
        picker,
        &labels,
        &apply_cancel_hint(),
    );
}

/// Dialog with a search field, a list and the given key hint.
fn draw_picker(
    frame: &mut Frame,
    area: Rect,
    title: &str,
    picker: &Picker,
    items: &[String],
    hint: &str,
) {
    let width = 60.min(area.width.saturating_sub(4)).max(30);
    let height = (items.len() as u16 + 7)
        .min(area.height.saturating_sub(2))
        .max(8);
    let inner = dialog_frame(frame, area, width, height, title, Color::Yellow);
    let parts = Layout::vertical([
        Constraint::Length(3),
        Constraint::Min(1),
        Constraint::Length(1),
    ])
    .split(inner);

    let title = t!("search.title").to_string();
    let mut query = picker.query.clone();
    query.focused = true;
    Input::new(&query)
        .label(&title)
        .render_stateful(frame, parts[0]);

    let mut list_state = picker.state.clone();
    list_state.set_total(items.len());
    list_state.ensure_visible(parts[1].height as usize);
    let list = ListPicker::new(items, &list_state).style(list_style());
    frame.render_widget(list, parts[1]);

    render_hint_at(frame, parts[2], hint);
}

fn list_style() -> ListPickerStyle {
    ListPickerStyle {
        selected_style: Style::default()
            .fg(Color::White)
            .bg(Color::DarkGray)
            .add_modifier(Modifier::BOLD),
        normal_style: Style::default(),
        indicator: "▌ ",
        indicator_empty: "  ",
        bordered: false,
        ..Default::default()
    }
}

fn apply_cancel_hint() -> String {
    format!(
        "{} {}  ·  {} {}",
        bindings::hint(Action::Apply),
        i18n::action_label(Action::Apply),
        bindings::hint(Action::Cancel),
        i18n::action_label(Action::Cancel),
    )
}

/// Hint for the sorting and interface language windows.
fn edit_close_hint() -> String {
    format!(
        "{} {}  ·  {} {}",
        bindings::hint(Action::Apply),
        t!("action.edit"),
        bindings::hint(Action::Cancel),
        t!("action.close"),
    )
}

/// Open source selection dialog: file or folder.
fn draw_open_choice(frame: &mut Frame, app: &App, area: Rect) {
    let Mode::OpenChoice(state) = &app.mode else {
        return;
    };
    let items = [
        t!("open.choice_file").to_string(),
        t!("open.choice_folder").to_string(),
    ];
    let width = 36.min(area.width.saturating_sub(4)).max(24);
    let height = 7.min(area.height.saturating_sub(2));
    let inner = dialog_frame(
        frame,
        area,
        width,
        height,
        t!("dialog.open_choice").as_ref(),
        Color::Yellow,
    );
    let parts = Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).split(inner);
    let mut list_state = state.clone();
    list_state.set_total(items.len());
    list_state.ensure_visible(parts[0].height as usize);
    let list = ListPicker::new(&items, &list_state).style(list_style());
    frame.render_widget(list, parts[0]);
    render_hint_at(frame, parts[1], &apply_cancel_hint());
}

/// Text input dialog with an apply/cancel hint.
fn draw_input(frame: &mut Frame, app: &App, kind: &InputKind, area: Rect) {
    let title = match kind {
        InputKind::NewKey => t!("dialog.new_key").to_string(),
        InputKind::NewLang => t!("dialog.new_lang").to_string(),
        InputKind::RenameKey(name) | InputKind::RenameLang(name) => {
            t!("dialog.rename", name = name).to_string()
        }
        InputKind::EditTranslation { key, lang } => {
            t!("dialog.edit_translation", lang = lang, key = key).to_string()
        }
    };

    let width = 64.min(area.width.saturating_sub(4)).max(20);
    let inner = dialog_frame(frame, area, width, 5, &title, Color::Yellow);
    let parts = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(0),
        Constraint::Length(1),
    ])
    .split(inner);

    let mut input = app.input.clone();
    input.focused = true;
    Input::new(&input)
        .with_border(false)
        .render_stateful(frame, parts[0]);
    render_hint_at(frame, parts[2], &apply_cancel_hint());
}

fn draw_confirm(frame: &mut Frame, kind: &ConfirmKind, area: Rect) {
    let (title, question, hint) = match kind {
        ConfirmKind::DeleteKey(key) => (
            t!("dialog.delete_key").to_string(),
            t!("dialog.delete_key_q", key = key).to_string(),
            yes_no_hint(),
        ),
        ConfirmKind::DeleteLang(lang) => (
            t!("dialog.delete_lang").to_string(),
            t!("dialog.delete_lang_q", lang = lang).to_string(),
            yes_no_hint(),
        ),
        ConfirmKind::DeleteGroup(path) => (
            t!("dialog.delete_group").to_string(),
            t!("dialog.delete_group_q", path = path).to_string(),
            yes_no_hint(),
        ),
        ConfirmKind::Quit => (
            t!("dialog.quit").to_string(),
            t!("confirm.unsaved").to_string(),
            unsaved_hint(),
        ),
        ConfirmKind::NewEditor => (
            t!("dialog.new_editor").to_string(),
            t!("confirm.unsaved").to_string(),
            unsaved_hint(),
        ),
    };

    let width = 60.min(area.width.saturating_sub(4)).max(30);
    let inner = dialog_frame(frame, area, width, 5, &title, Color::Red);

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

fn yes_no_hint() -> String {
    format!(
        "{} {}  ·  {} {}",
        bindings::hint(Action::Yes),
        i18n::action_label(Action::Yes),
        bindings::hint(Action::No),
        i18n::action_label(Action::No),
    )
}

/// Save / don't save / cancel for the unsaved-changes dialog.
fn unsaved_hint() -> String {
    format!(
        "{}/{} {}  ·  {} {}  ·  {} {}",
        bindings::hint(Action::Yes),
        bindings::hint(Action::Apply),
        t!("confirm.save"),
        bindings::hint(Action::No),
        t!("confirm.dont_save"),
        bindings::hint(Action::Cancel),
        t!("confirm.cancel"),
    )
}

fn render_hint(frame: &mut Frame, area: Rect, text: &str) {
    let inner = Block::bordered().inner(area);
    render_centered_hint(frame, inner, text);
}

/// Centers a hint vertically and horizontally in a content area.
fn render_centered_hint(frame: &mut Frame, area: Rect, text: &str) {
    let rows = Layout::vertical([
        Constraint::Fill(1),
        Constraint::Length(1),
        Constraint::Fill(1),
    ])
    .split(area);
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

/// Draws a centered dialog frame and returns its inner area.
fn dialog_frame(
    frame: &mut Frame,
    area: Rect,
    width: u16,
    height: u16,
    title: &str,
    title_color: Color,
) -> Rect {
    let rect = centered_rect(width, height, area);
    frame.render_widget(Clear, rect);
    let block = Block::bordered()
        .title(Span::styled(
            format!(" {title} "),
            Style::default()
                .fg(title_color)
                .add_modifier(Modifier::BOLD),
        ))
        .border_style(Style::default().fg(title_color));
    let inner = block.inner(rect);
    frame.render_widget(block, rect);
    inner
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
    use crate::tree::SortField;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    fn sample(locale: &str, order: PanelOrder) -> App {
        let dir = std::env::temp_dir().join(format!("trtui_test_ui_{locale}"));
        let _ = std::fs::remove_dir_all(&dir);
        let langs = vec!["en".to_string(), "ru".to_string()];
        let mut app = App::new(Some(dir), &langs.clone(), langs, locale.to_string());
        app.order = order;
        app.store.add_key("settings.menu.title");
        app.store.add_key("settings.menu.appearance.theme");
        app.store.add_key("about");
        app.store.add_key("advanced");
        app.store
            .set_translation("settings.menu.title", "ru", "Заголовок");
        app.rebuild_tree();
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
    fn both_panel_orders_are_rendered() {
        let _guard = crate::i18n::LOCALE_LOCK.lock().unwrap();
        rust_i18n::set_locale("en");
        for order in [PanelOrder::LanguagesFirst, PanelOrder::KeysFirst] {
            let text = render(&sample("en", order));
            assert!(text.contains("Keys"));
            assert!(text.contains("Translations"));
            assert!(text.contains("Languages"));
            assert!(
                !text.contains("Languages —"),
                "no language count in the title"
            );
        }
    }

    #[test]
    fn sort_panel_lists_every_field() {
        let _guard = crate::i18n::LOCALE_LOCK.lock().unwrap();
        rust_i18n::set_locale("en");
        let mut app = sample("en", PanelOrder::LanguagesFirst);
        app.focus = Panel::Keys;
        app.mode = Mode::SortPanel {
            field: SortField::Name,
        };
        let text = render(&app);
        assert!(text.contains("Sort panel"));
        assert!(text.contains("Name"));
        assert!(text.contains("Length"));
        assert!(text.contains("Translation"));
        assert!(text.contains("[+] Name"), "enabled rule is marked with +");
        assert!(
            text.contains("[ ] Length"),
            "disabled rule is an empty checkbox"
        );
        assert!(text.contains("Enter edit  ·  Esc close"));
        assert_no_raw_keys(&text);
    }

    #[test]
    fn language_picker_uses_edit_close_hint() {
        let _guard = crate::i18n::LOCALE_LOCK.lock().unwrap();
        rust_i18n::set_locale("en");
        let mut app = sample("en", PanelOrder::LanguagesFirst);
        app.mode = Mode::SelectLang(Picker::new(app.ui_locales.len(), 0));

        let text = render(&app);
        assert!(text.contains("Enter edit  ·  Esc close"));
        assert_no_raw_keys(&text);
    }

    #[test]
    fn unsaved_dialog_offers_save_discard_cancel() {
        let _guard = crate::i18n::LOCALE_LOCK.lock().unwrap();
        rust_i18n::set_locale("en");
        let mut app = sample("en", PanelOrder::LanguagesFirst);
        app.mode = Mode::Confirm(ConfirmKind::Quit);

        let text = render(&app);
        assert!(text.contains("There are unsaved changes."));
        assert!(text.contains("Save"));
        assert!(text.contains("Don't save"));
        assert!(text.contains("Cancel"));
    }

    #[test]
    fn search_fields_are_shown_on_every_panel() {
        let _guard = crate::i18n::LOCALE_LOCK.lock().unwrap();
        rust_i18n::set_locale("en");
        let mut app = sample("en", PanelOrder::LanguagesFirst);
        app.focus = Panel::Keys;
        app.search = Some(crate::app::Search::new(Panel::Keys));
        if let Some(search) = app.search.as_mut() {
            search.query_mut(Panel::Keys).insert_str("menu");
        }
        app.mode = Mode::Search;
        app.rebuild_tree();

        let text = render(&app);
        assert_eq!(text.matches("Search").count(), 3, "one field per panel");
        assert!(text.contains("menu"));
        assert!(!text.contains("about"), "keys are filtered");
    }

    #[test]
    fn format_picker_lists_formats() {
        let _guard = crate::i18n::LOCALE_LOCK.lock().unwrap();
        rust_i18n::set_locale("en");
        let mut app = sample("en", PanelOrder::LanguagesFirst);
        app.mode = Mode::Format(Picker::new(Format::matching("").len(), 0));

        let text = render(&app);
        assert!(text.contains("Format"));
        assert!(text.contains("YML v1"));
        assert!(text.contains("CSV"));
    }

    #[test]
    fn untranslated_keys_are_marked_in_every_language() {
        let _guard = crate::i18n::LOCALE_LOCK.lock().unwrap();
        rust_i18n::set_locale("en");
        let app = sample("en", PanelOrder::LanguagesFirst);
        let about = app
            .tree
            .rows
            .iter()
            .find(|row| row.leaf && row.path == "about")
            .expect("key about exists");
        assert_eq!(
            app.key_state_all_langs(&about.path),
            TranslationState::Missing
        );
        let translated = app
            .tree
            .rows
            .iter()
            .find(|row| row.leaf && row.path == "settings.menu.title")
            .expect("key settings.menu.title exists");
        assert_eq!(
            app.key_state_all_langs(&translated.path),
            TranslationState::Partial
        );
    }

    /// Unreplaced rust-i18n key is returned as is: `panel.keys`.
    fn assert_no_raw_keys(text: &str) {
        for prefix in [
            "panel.", "hint.", "value.", "action.", "dialog.", "error.", "msg.", "sort.", "open.",
            "search.",
        ] {
            assert!(
                !text.contains(prefix),
                "key {prefix} remains in the interface"
            );
        }
    }

    /// Print layout: `cargo test dump_layout -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn dump_layout() {
        let _guard = crate::i18n::LOCALE_LOCK.lock().unwrap();
        rust_i18n::set_locale("ru");
        for order in [PanelOrder::LanguagesFirst, PanelOrder::KeysFirst] {
            let app = sample("ru", order);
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

        let mut app = sample("ru", PanelOrder::LanguagesFirst);
        app.mode = Mode::SortPanel {
            field: SortField::Translation,
        };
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

        let mut app = sample("ru", PanelOrder::LanguagesFirst);
        app.focus = Panel::Keys;
        app.search = Some(crate::app::Search::new(Panel::Keys));
        if let Some(search) = app.search.as_mut() {
            search.query_mut(Panel::Keys).insert_str("menu");
        }
        app.mode = Mode::Search;
        app.rebuild_tree();
        let mut terminal = Terminal::new(TestBackend::new(110, 14)).unwrap();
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

        let mut app = sample("ru", PanelOrder::LanguagesFirst);
        app.mode = Mode::Confirm(ConfirmKind::Quit);
        let mut terminal = Terminal::new(TestBackend::new(110, 14)).unwrap();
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
