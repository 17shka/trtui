use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Layout, Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, Cell, Clear, List, ListItem, ListState, Paragraph, Row, Table, TableState, Wrap,
};
use rust_i18n::t;

use crate::app::{App, ConfirmKind, InputKind, Mode, Panel, PanelOrder, TranslationState};
use crate::bindings::{self, Action};
use crate::store::Format;

/// Подсказки в нижней строке: действие и его текст из переводов.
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
    (Action::SortAlpha, "action.sort_alpha"),
    (Action::SortLength, "action.sort_length"),
    (Action::SortReverse, "action.sort_reverse"),
    (Action::SortMissing, "action.sort_missing"),
    (Action::ToggleComments, "action.comments"),
    (Action::Search, "action.search"),
    (Action::Save, "action.save"),
    (Action::Open, "action.open"),
    (Action::Quit, "action.quit"),
    (Action::SwitchLanguage, "action.lang"),
    (Action::NewEditor, "action.new"),
];

/// Префикс комментария для формата файла.
fn comment_prefix(format: Format) -> &'static str {
    match format {
        Format::YmlV1 | Format::YmlV2 | Format::TomlV1 | Format::TomlV2 | Format::FtlV1 => "#",
        Format::JsonV1 | Format::JsonV2 => "//",
        Format::CsvV1 => "",
    }
}

/// Сколько подсказок помещается в одну строку по заданной ширине.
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

/// Ширина панели языков: код, имя и число переведённых ключей.
const LANGS_WIDTH: u16 = 18;
/// Границы ширины панели ключей.
const KEYS_MIN_WIDTH: u16 = 18;
const KEYS_MAX_WIDTH: u16 = 40;

pub fn draw(frame: &mut Frame, app: &App) {
    let area = frame.area();

    // Вычисляем высоту области подсказок так, чтобы все клавиши поместились.
    let items: Vec<String> = HELP
        .iter()
        .map(|(action, label)| format!("{} {}", bindings::hint(*action), t!(*label)))
        .collect();
    let items_per_row = help_items_per_row(&items, area.width as usize);
    let help_height = if items_per_row > 0 {
        (items.len() + items_per_row - 1) / items_per_row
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
    }
}

fn border_style(focused: bool) -> Style {
    if focused {
        Style::default().fg(Color::Cyan)
    } else {
        Style::default().fg(Color::DarkGray)
    }
}

/// Панели: в первом режиме — языки, ключи, переводы; во втором — ключи и
/// переводы (языки видны в таблице переводов).
fn draw_main(frame: &mut Frame, app: &App, area: Rect) {
    let search_active = matches!(app.mode, Mode::Search);
    let focused = app.focus;

    match app.order {
        PanelOrder::LanguagesFirst => {
            let cols = Layout::horizontal([
                Constraint::Length(LANGS_WIDTH),
                Constraint::Length(keys_width(app)),
                Constraint::Min(30),
            ])
            .split(area);

            let mut areas = [cols[0], cols[1], cols[2]];
            let mut search_area = None;

            if search_active {
                let idx = match focused {
                    Panel::Languages => 0,
                    Panel::Keys => 1,
                    Panel::Translations => 2,
                };
                let split =
                    Layout::vertical([Constraint::Length(3), Constraint::Min(0)]).split(cols[idx]);
                search_area = Some(split[0]);
                areas[idx] = split[1];
            }

            if let Some(area) = search_area {
                draw_search_input(frame, app, area);
            }

            draw_lang_list(frame, app, areas[0]);
            draw_key_tree(frame, app, areas[1]);
            draw_translations(frame, app, areas[2]);
        }
        PanelOrder::KeysFirst => {
            let cols =
                Layout::horizontal([Constraint::Length(keys_width(app)), Constraint::Min(30)])
                    .split(area);

            let mut areas = [cols[0], cols[1]];
            let mut search_area = None;

            if search_active {
                let idx = match focused {
                    Panel::Keys => 0,
                    Panel::Translations => 1,
                    Panel::Languages => 0,
                };
                let split =
                    Layout::vertical([Constraint::Length(3), Constraint::Min(0)]).split(cols[idx]);
                search_area = Some(split[0]);
                areas[idx] = split[1];
            }

            if let Some(area) = search_area {
                draw_search_input(frame, app, area);
            }

            draw_key_tree(frame, app, areas[0]);
            draw_translations(frame, app, areas[1]);
        }
    }
}

/// Поле поиска в начале выбранной панели.
fn draw_search_input(frame: &mut Frame, app: &App, area: Rect) {
    let search = app.search.as_ref().expect("поиск активен");
    let query: String = search.query.chars().collect();

    let block = Block::bordered()
        .title(Span::styled(
            format!(" {} ", t!("search.title")),
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ))
        .border_style(Style::default().fg(Color::Cyan));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let max_w = inner.width.saturating_sub(2) as usize;
    let start = if app.search_cursor < max_w {
        0
    } else {
        app.search_cursor + 1 - max_w
    };
    let shown: String = query.chars().skip(start).take(max_w).collect();
    let cur_off = (app.search_cursor - start) as u16;

    let mut spans = vec![Span::raw(" ")];
    spans.extend(spans_with_placeholders(
        &shown,
        Style::default().add_modifier(Modifier::BOLD),
    ));
    spans.push(Span::raw(" "));
    frame.render_widget(Paragraph::new(Line::from(spans)), inner);

    frame.set_cursor_position(Position::new(inner.x + 1 + cur_off, inner.y));
}

/// Ширина колонки с кодами языков — по самому длинному коду, но не меньше
/// заголовка.
fn langs_column_width(app: &App) -> u16 {
    let codes = app
        .store
        .langs
        .iter()
        .map(|lang| lang.chars().count() as u16)
        .max()
        .unwrap_or(2)
        .max(2);
    let header = t!("table.lang").chars().count() as u16;
    codes.max(header) + 2
}

/// Панель ключей занимает ровно столько места, сколько нужно дереву.
/// Дерево рисуется с отступом выделения и рамкой — это тоже входит в ширину.
fn keys_width(app: &App) -> u16 {
    let needed = app
        .tree
        .rows
        .iter()
        .map(|row| row.prefix.chars().count() + row.name.chars().count())
        .max()
        .unwrap_or(0) as u16;
    (needed + 4).clamp(KEYS_MIN_WIDTH, KEYS_MAX_WIDTH)
}

/// Список языков: код и число переведённых ключей.
fn draw_lang_list(frame: &mut Frame, app: &App, area: Rect) {
    let focused = app.focus == Panel::Languages;
    let items: Vec<ListItem> = app
        .lang_rows()
        .iter()
        .map(|row| {
            // Язык без переводов — красный, с частичными — жёлтый.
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

/// Дерево ключей: пути через точку показаны иерархией.
fn draw_key_tree(frame: &mut Frame, app: &App, area: Rect) {
    let focused = app.focus == Panel::Keys;
    let items: Vec<ListItem> = app
        .tree
        .rows
        .iter()
        .map(|row| {
            // Состояние зависит от режима панелей:
            // «ключи → переводы» — по всем языкам;
            // «языки → ключи → переводы» — по целевому языку.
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
            let comment_span = app
                .show_comments
                .then(|| {
                    app.selected_lang()
                        .and_then(|lang| app.store.comment(&row.path, &lang))
                })
                .flatten()
                .filter(|c| !c.is_empty())
                .map(|c| {
                    let prefix = comment_prefix(app.store.format);
                    let text = if prefix.is_empty() {
                        c.to_string()
                    } else {
                        format!("{prefix} {c}")
                    };
                    Span::styled(text, Style::default().fg(Color::DarkGray))
                })
                .unwrap_or_default();
            ListItem::new(Line::from(vec![
                Span::styled(row.prefix.clone(), Style::default().fg(Color::DarkGray)),
                comment_span.clone(),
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

/// Переводы: строки совпадают со средней панелью.
fn draw_translations(frame: &mut Frame, app: &App, area: Rect) {
    let focused = app.focus == Panel::Translations;
    let rows_data = app.tr_rows();

    let mut title = format!(" {}", t!("panel.translations"));
    if let Some(lang) = app.selected_lang() {
        title.push_str(&format!(" · {lang}"));
    }
    title.push(' ');

    let rows: Vec<Row> = rows_data
        .iter()
        .map(|row| {
            // Перевод: плейсхолдеры подсвечиваются, расхождение с исходным
            // ключом — жёлтым.
            let right = if row.is_group {
                // Группа: сколько её ключей переведено.
                Cell::from(row.right.clone()).style(Style::default().fg(Color::DarkGray))
            } else if row.missing {
                Cell::from(t!("value.empty").to_string())
                    .style(Style::default().fg(Color::DarkGray))
            } else {
                let style = if row.placeholders_differ {
                    Style::default().fg(Color::Yellow)
                } else {
                    Style::default()
                };
                let mut spans = spans_with_placeholders(&row.right, style);
                if app.show_comments {
                    if let Some(lang) = app.selected_lang() {
                        if let Some(comment) = app.store.comment(&row.path, &lang) {
                            if !comment.is_empty() {
                                let prefix = comment_prefix(app.store.format);
                                let text = if prefix.is_empty() {
                                    comment.to_string()
                                } else {
                                    format!("{prefix} {comment}")
                                };
                                spans.insert(
                                    0,
                                    Span::styled(text, Style::default().fg(Color::DarkGray)),
                                );
                            }
                        }
                    }
                }
                Cell::from(Line::from(spans))
            };
            // Ключи уже видны в соседней панели — повторять их не нужно.
            // Язык во втором режиме нужен: он задаёт, что правим.
            match app.order {
                PanelOrder::LanguagesFirst => Row::new(vec![right]),
                PanelOrder::KeysFirst => {
                    let left = if row.missing {
                        Cell::from(row.left.clone()).style(Style::default().fg(Color::Red))
                    } else {
                        Cell::from(row.left.clone())
                    };
                    Row::new(vec![left, right])
                }
            }
        })
        .collect();

    // В первом режиме колонка одна — заголовок не нужен.
    let table = match app.order {
        PanelOrder::LanguagesFirst => Table::new(rows, [Constraint::Min(0)]),
        PanelOrder::KeysFirst => Table::new(
            rows,
            [
                Constraint::Length(langs_column_width(app)),
                Constraint::Min(0),
            ],
        )
        .header(
            Row::new(vec![
                Cell::from(t!("table.lang").to_string()),
                Cell::from(t!("table.translation").to_string()),
            ])
            .style(Style::default().add_modifier(Modifier::BOLD)),
        ),
    }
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

/// Текст с подсвеченными плейсхолдерами `%{name}`.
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

/// Нижняя строка: поиск, сообщение или режимы сортировки.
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

/// Нижние подсказки собираются из таблицы клавиш и текстов действий,
/// поэтому названия клавиш не хранятся в переводах.
fn draw_help(frame: &mut Frame, area: Rect, items: &[String], items_per_row: usize) {
    if items.is_empty() {
        return;
    }

    let n_cols = items_per_row;
    let n_rows = (items.len() + n_cols - 1) / n_cols;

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
            .style(Style::default().fg(Color::White)),
        area,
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

    // Плейсхолдеры `%{name}` подсвечиваются, как при просмотре.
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

/// Окно выбора формата файла: дальше открывается системное окно сохранения.
fn draw_formats(frame: &mut Frame, app: &App, area: Rect) {
    let query = match app.mode {
        Mode::Format { ref query, .. } => query.clone(),
        _ => String::new(),
    };

    // Отфильтрованные форматы по запросу.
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

    // Разделить на поле поиска, таблицу и подсказку.
    let layout = Layout::vertical([
        Constraint::Length(3),
        Constraint::Min(1),
        Constraint::Length(1),
    ])
    .split(inner);
    let search_area = layout[0];
    let list_area = layout[1];
    let hint_area = layout[2];

    // Поле ввода запроса (как в панели поиска: рамка Cyan + заголовок).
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

    // Таблица форматов: 2 столбца — короткое имя и описание.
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
            Row::new([
                Cell::new(f.short_name()).style(style),
                Cell::new(format_name(*f)).style(style),
            ])
        })
        .collect();
    let widths = [Constraint::Length(15), Constraint::Min(20)];
    let table = Table::new(rows, widths)
        .highlight_style(Style::default().bg(Color::DarkGray))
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

/// Название формата файла локализации.
fn format_name(format: Format) -> String {
    let key = match format {
        Format::YmlV1 => "format.yml_v1",
        Format::YmlV2 => "format.yml_v2",
        Format::TomlV1 => "format.toml_v1",
        Format::TomlV2 => "format.toml_v2",
        Format::JsonV1 => "format.json_v1",
        Format::JsonV2 => "format.json_v2",
        Format::FtlV1 => "format.ftl_v1",
        Format::CsvV1 => "format.csv_v1",
    };
    t!(key).to_string()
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

/// Меню выбора языка интерфейса с поиском.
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

    // Поле поиска в начале меню.
    let sl_areas = Layout::vertical([
        Constraint::Length(3),
        Constraint::Min(0),
        Constraint::Length(1),
    ])
    .split(inner);
    let search_area = sl_areas[0];
    let list_area = sl_areas[1];

    // Фильтруем языки по запросу.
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

    // Рисуем поле ввода запроса (как в панели поиска: рамка и заголовок).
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

    // Рисуем отфильтрованный список языков.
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
        // На русском переведено меньше половины ключей.
        app.lang_idx = 1;
        app.rebuild_tree();

        // Уберём английский перевод у "settings.menu.title" — останется только русский.
        app.store
            .trs
            .get_mut("settings.menu.title")
            .map(|trs| trs.remove("en"));
        // Уберём все переводы у "about" — ключ без переводов ни на одном языке.
        app.store.trs.get_mut("about").map(|trs| trs.clear());

        // Жёлтый ключ: перевод есть не на всех языках.
        let yellow_row = app
            .tree
            .rows
            .iter()
            .find(|row| row.leaf && row.path == "settings.menu.title")
            .expect("есть ключ settings.menu.title");
        assert_eq!(
            app.key_state_all_langs(&yellow_row.path),
            TranslationState::Partial
        );

        // Красный ключ: нет переводов ни на одном языке.
        let red_row = app
            .tree
            .rows
            .iter()
            .find(|row| row.leaf && row.path == "about")
            .expect("есть ключ about");
        assert_eq!(
            app.key_state_all_langs(&red_row.path),
            TranslationState::Missing
        );

        // Группа жёлтая, если в ней есть жёлтый ключ.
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
        // Во втором режиме панели языков нет: языки видны в таблице переводов.
        let text = render(&sample("en", PanelOrder::KeysFirst));
        assert!(!text.contains("Languages —"));
    }

    /// Незаменённый ключ rust-i18n отдаётся как есть: `panel.keys`.
    fn assert_no_raw_keys(text: &str) {
        for prefix in [
            "panel.", "hint.", "table.", "value.", "action.", "dialog.", "error.", "msg.", "sort.",
            "format.", "search.",
        ] {
            assert!(!text.contains(prefix), "в интерфейсе остался ключ {prefix}");
        }
    }

    /// Печать раскладки в терминал: `cargo test dump_layout -- --ignored --nocapture`.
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

        // Поиск и диалог сохранения.
        let mut app = sample("ru", PanelOrder::LanguagesFirst);
        app.focus = Panel::Keys;
        app.search = Some(crate::app::Search {
            query: "menu".to_string(),
            scope: crate::app::SearchScope::Focused,
            panel: Panel::Keys,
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

        // Окно выбора формата.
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
