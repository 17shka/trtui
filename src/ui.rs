//! Rendering.
//!
//! The interface is three panels in the order chosen by [`PanelOrder`], a
//! status line and the bottom key hints. Rows are wrapped to the panel width;
//! the middle panel and translations share row heights so items stay opposite
//! each other even with comments and wrapped text. Dialogs reuse the
//! `ratatui-interact` text area and list picker widgets.

use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Block, Clear, Paragraph, Wrap};
use ratatui_interact::components::{
    ListPicker, ListPickerStyle, TextArea, TextAreaState, WrapMode,
};
use rust_i18n::t;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::app::{
    App, CommentTarget, ConfirmKind, InputKind, LangRow, Mode, Panel, PanelOrder, Picker, TrRow,
    TranslationState,
};
use crate::bindings::{self, Action};
use crate::i18n;
use crate::store::Format;
use crate::tree::{Row as TreeRow, SortDirection};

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
    Action::Comment,
    Action::ToggleComments,
    Action::Search,
    Action::Save,
    Action::Open,
    Action::Quit,
    Action::SwitchLanguage,
    Action::NewEditor,
];

/// Keys panel maximal width.
const KEYS_MAX_WIDTH: u16 = 40;

/// Translations panel maximal base width before extra space is distributed.
const TRANSLATIONS_MAX_WIDTH: u16 = 60;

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
        Mode::Comment(target) => draw_comment(frame, app, target, area),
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

/// Maximum height of an expanded search field.
const SEARCH_MAX_HEIGHT: u16 = 8;

/// Main panels in screen order; each panel gets a search field while searching.
fn draw_main(frame: &mut Frame, app: &App, area: Rect) {
    let panels = app.panels();
    let widths = panel_widths(app, area.width, panels);
    let cols =
        Layout::horizontal(widths.iter().map(|width| Constraint::Length(*width))).split(area);

    // The search fields share one height so the paired panels stay aligned.
    let search_height = if app.search.is_some() {
        panels
            .iter()
            .zip(cols.iter())
            .map(|(panel, col)| search_input_height(app, *panel, *col))
            .max()
            .unwrap_or(3)
    } else {
        0
    };

    let mut contents = Vec::with_capacity(panels.len());
    for (panel, col) in panels.iter().zip(cols.iter()) {
        let content = if search_height > 0 {
            let rows = Layout::vertical([Constraint::Length(search_height), Constraint::Min(0)])
                .split(*col);
            draw_search_input(frame, app, rows[0], *panel);
            rows[1]
        } else {
            *col
        };
        contents.push((*panel, content));
    }

    if contents.len() == 3 {
        draw_single_panel(frame, app, contents[0].1, contents[0].0);
        draw_paired_panels(frame, app, contents[1].1, contents[2].1, contents[1].0);
    }
}

/// Height of the search field needed to show its whole query.
fn search_input_height(app: &App, panel: Panel, area: Rect) -> u16 {
    let Some(search) = app.search.as_ref() else {
        return 3;
    };
    let (text, cursor) = search
        .input(panel)
        .map(|input| (input.text.as_str(), input.cursor_pos))
        .unwrap_or(("", 0));
    let mut state = text_area_state(text, cursor);
    state.focused = search.panel == panel && !search.fixed;
    let width = area.width.saturating_sub(2) as usize;
    let lines = visual_lines(&state, width) as u16;
    (lines + 2).clamp(3, SEARCH_MAX_HEIGHT)
}

/// Search field at the beginning of a panel.
fn draw_search_input(frame: &mut Frame, app: &App, area: Rect, panel: Panel) {
    let Some(search) = app.search.as_ref() else {
        return;
    };
    let Some(input) = search.input(panel) else {
        return;
    };
    let mut state = text_area_state(&input.text, input.cursor_pos);
    state.focused = search.panel == panel && !search.fixed;
    let color = if search.panel == panel {
        Color::Cyan
    } else {
        Color::DarkGray
    };
    let title = t!("search.title").to_string();
    TextArea::new()
        .label(&title)
        .border_color(color)
        .wrap_mode(WrapMode::Soft)
        .render_stateful(frame, area, &mut state);
}

/// Text area state that mirrors a single-line input.
fn text_area_state(text: &str, cursor: usize) -> TextAreaState {
    let mut state = TextAreaState::new(text);
    state.focused = true;
    state.cursor_line = 0;
    state.cursor_col = cursor.min(text.chars().count());
    state
}

/// Visual lines of a text area, including the extra cursor row that appears
/// when the cursor is at the end of a line that exactly fills the width.
fn visual_lines(state: &TextAreaState, width: usize) -> usize {
    let mut lines = state.visual_line_count(width);
    if state.focused
        && width > 0
        && let Some(text) = state.lines.get(state.cursor_line)
    {
        let chars = text.chars().count();
        if chars > 0 && state.cursor_col >= chars && chars % width == 0 {
            lines += 1;
        }
    }
    lines
}

/// Width of the keys panel: as much as the tree needs, within limits.
fn keys_width(app: &App) -> u16 {
    let needed = app
        .tree
        .rows
        .iter()
        .map(|row| {
            UnicodeWidthStr::width(row.prefix.as_str())
                + UnicodeWidthStr::width(row.name.as_str())
                + 2
        })
        .max()
        .unwrap_or(0) as u16;
    let title = format!(" {} — {} ", t!("panel.keys"), app.store.keys.len());
    let min_width = UnicodeWidthStr::width(title.as_str()) as u16;
    (needed + 4).max(min_width).min(KEYS_MAX_WIDTH)
}

/// Width of the languages panel: the longest code plus its counter.
fn langs_width(app: &App) -> u16 {
    let needed = app
        .lang_rows()
        .iter()
        .map(|row| {
            UnicodeWidthStr::width(row.code.as_str())
                + 1
                + row.translated.to_string().chars().count()
                + 1
                + row.total.to_string().chars().count()
                + 3
        })
        .max()
        .unwrap_or(0) as u16;
    let title = format!(" {} ", t!("panel.languages"));
    let min_width = UnicodeWidthStr::width(title.as_str()) as u16;
    (needed + 4).max(min_width).min(KEYS_MAX_WIDTH)
}

/// Minimal width of the translations panel: its widest visible value.
fn translations_width(app: &App) -> u16 {
    let content = app
        .tr_rows()
        .iter()
        .map(|row| {
            let text = if row.missing && !row.is_group {
                t!("value.empty").to_string()
            } else {
                row.right.clone()
            };
            text.lines().map(UnicodeWidthStr::width).max().unwrap_or(0)
        })
        .max()
        .unwrap_or(0);
    let title = format!(" {} ", t!("panel.translations"));
    let title_width = UnicodeWidthStr::width(title.as_str());
    (content + 4)
        .max(title_width + 4)
        .min(TRANSLATIONS_MAX_WIDTH as usize) as u16
}

/// Distributes the space left after the minimal widths proportionally.
///
/// Every panel gets its minimum plus a share of the leftover space weighted by
/// that minimum, so a panel that needs more content space keeps growing faster.
fn distribute_widths(needs: &[u16], total: u16) -> Vec<u16> {
    if needs.is_empty() {
        return Vec::new();
    }
    let sum: u32 = needs.iter().map(|need| *need as u32).sum();
    if sum == 0 {
        return vec![0; needs.len()];
    }
    let total = total as u32;
    let mut widths: Vec<u32> = if total >= sum {
        needs
            .iter()
            .map(|need| {
                let need = *need as u32;
                need + (total - sum) * need / sum
            })
            .collect()
    } else {
        needs
            .iter()
            .map(|need| (*need as u32) * total / sum)
            .collect()
    };
    let used: u32 = widths.iter().sum();
    let remainder = total.saturating_sub(used);
    if let Some((idx, _)) = needs.iter().enumerate().max_by_key(|(_, need)| **need) {
        widths[idx] += remainder;
    }
    widths.into_iter().map(|width| width as u16).collect()
}

/// Gives the first `fixed` panels exactly their minimal width and distributes
/// the rest of the space among the remaining panels.
///
/// Fixed panels keep their size while the selected row changes, so scrolling a
/// list never resizes them.
fn fixed_widths(needs: &[u16], total: u16, fixed: usize) -> Vec<u16> {
    if needs.is_empty() {
        return Vec::new();
    }
    // Always leave at least one panel to absorb the leftover space.
    let fixed = fixed.min(needs.len() - 1);
    let fixed_sum: u32 = needs[..fixed].iter().map(|need| *need as u32).sum();
    if u32::from(total) <= fixed_sum {
        // Not enough room even for the minimal widths: shrink the fixed ones
        // only, so the layout still does not depend on the selection.
        let mut widths = distribute_widths(&needs[..fixed], total);
        widths.resize(needs.len(), 0);
        return widths;
    }
    let rest = (u32::from(total) - fixed_sum) as u16;
    let mut widths = needs[..fixed].to_vec();
    widths.extend(distribute_widths(&needs[fixed..], rest));
    widths
}

/// Widths of the panels in screen order.
fn panel_widths(app: &App, total: u16, panels: &[Panel]) -> Vec<u16> {
    let needs: Vec<u16> = panels
        .iter()
        .map(|panel| match panel {
            Panel::Languages => langs_width(app),
            Panel::Keys => keys_width(app),
            Panel::Translations => translations_width(app),
        })
        .collect();
    match app.order {
        // «Keys → languages»: keys and languages only take the space they need,
        // translations fill the rest. Scrolling the key tree then never resizes
        // the other panels, because their width does not depend on the selection.
        PanelOrder::KeysFirst => fixed_widths(&needs, total, 2),
        // «Languages → keys»: language codes are short, so the languages panel
        // also takes only its minimal width; keys and translations share the rest.
        PanelOrder::LanguagesFirst => fixed_widths(&needs, total, 1),
    }
}

/// A panel row: comments are shown above the item text.
struct PanelRow {
    comments: Vec<Line<'static>>,
    lines: Vec<Line<'static>>,
    /// Line that fills the extra height when the row wraps: for the key tree it
    /// repeats the branch, so the wrapped lines stay attached to their item.
    continuation: Option<Line<'static>>,
}

impl PanelRow {
    fn height(&self) -> u16 {
        (self.comments.len() + self.lines.len()).max(1) as u16
    }
}

/// Row content shared by two paired panels and padded to one height.
struct AlignedRow {
    left: Vec<Line<'static>>,
    right: Vec<Line<'static>>,
    height: u16,
}

/// Draws a standalone panel: languages or keys.
fn draw_single_panel(frame: &mut Frame, app: &App, area: Rect, panel: Panel) {
    let inner = draw_block(frame, area, &panel_title(app, panel), app.focus == panel);
    let width = inner.width.saturating_sub(2) as usize;
    let rows = match panel {
        Panel::Languages => language_rows(app, width),
        Panel::Keys => key_rows(app, width),
        Panel::Translations => translation_rows(app, width),
    };
    if rows.is_empty() {
        render_centered_hint(frame, inner, &panel_hint(panel));
        return;
    }
    let selected = match panel {
        Panel::Languages => app.lang_idx,
        _ => app.key_row,
    };
    let heights: Vec<u16> = rows.iter().map(PanelRow::height).collect();
    draw_rows(frame, inner, &rows, &heights, selected, true);
}

/// Draws the middle panel and translations with synchronized row heights.
fn draw_paired_panels(
    frame: &mut Frame,
    app: &App,
    middle_area: Rect,
    translations_area: Rect,
    middle_panel: Panel,
) {
    let middle_inner = draw_block(
        frame,
        middle_area,
        &panel_title(app, middle_panel),
        app.focus == middle_panel,
    );
    let translations_inner = draw_block(
        frame,
        translations_area,
        &panel_title(app, Panel::Translations),
        app.focus == Panel::Translations,
    );

    let middle_width = middle_inner.width.saturating_sub(2) as usize;
    let translations_width = translations_inner.width as usize;
    let middle_rows = match middle_panel {
        Panel::Languages => language_rows(app, middle_width),
        _ => key_rows(app, middle_width),
    };
    let translations_rows = translation_rows(app, translations_width);

    if middle_rows.is_empty() {
        render_centered_hint(frame, middle_inner, &panel_hint(middle_panel));
    }
    if translations_rows.is_empty() {
        render_centered_hint(frame, translations_inner, &panel_hint(Panel::Translations));
    }
    if middle_rows.is_empty() && translations_rows.is_empty() {
        return;
    }

    let aligned = align_rows(&middle_rows, &translations_rows);
    let heights: Vec<u16> = aligned.iter().map(|row| row.height).collect();
    let selected = match middle_panel {
        Panel::Languages => app.lang_idx,
        _ => app.key_row,
    };
    let viewport = middle_inner.height.min(translations_inner.height);
    let offset = scroll_offset(&heights, selected, viewport);
    let start = row_index(&heights, offset);
    let mut y = middle_inner.y;
    for (idx, row) in aligned.iter().enumerate().skip(start) {
        if y >= middle_inner.bottom() || y >= translations_inner.bottom() {
            break;
        }
        let height = row.height;
        let left_height = height.min(middle_inner.bottom() - y);
        let right_height = height.min(translations_inner.bottom() - y);
        if left_height > 0 {
            render_row(
                frame,
                middle_inner,
                y,
                left_height,
                row.left.get(..left_height as usize).unwrap_or(&row.left),
                idx == selected,
                true,
            );
        }
        if right_height > 0 {
            render_row(
                frame,
                translations_inner,
                y,
                right_height,
                row.right.get(..right_height as usize).unwrap_or(&row.right),
                idx == selected,
                false,
            );
        }
        y += height;
    }
}

fn draw_block(frame: &mut Frame, area: Rect, title: &str, focused: bool) -> Rect {
    let block = Block::bordered()
        .title(title.to_string())
        .border_style(border_style(focused));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    inner
}

fn panel_title(app: &App, panel: Panel) -> String {
    match panel {
        Panel::Languages => format!(" {} ", t!("panel.languages")),
        Panel::Keys => format!(" {} — {} ", t!("panel.keys"), app.store.keys.len()),
        Panel::Translations => format!(" {} ", t!("panel.translations")),
    }
}

fn panel_hint(_panel: Panel) -> String {
    t!("value.empty").to_string()
}

fn draw_rows(
    frame: &mut Frame,
    area: Rect,
    rows: &[PanelRow],
    heights: &[u16],
    selected: usize,
    gutter: bool,
) {
    let offset = scroll_offset(heights, selected, area.height);
    let start = row_index(heights, offset);
    let mut y = area.y;
    for (idx, row) in rows.iter().enumerate().skip(start) {
        if y >= area.bottom() {
            break;
        }
        let height = heights[idx];
        let visible = height.min(area.bottom() - y);
        let mut lines = Vec::with_capacity(height as usize);
        lines.extend(row.comments.iter().cloned());
        lines.extend(row.lines.iter().cloned());
        lines.resize(height as usize, Line::default());
        lines.truncate(visible as usize);
        render_row(frame, area, y, visible, &lines, idx == selected, gutter);
        y += height;
    }
}

fn align_rows(left: &[PanelRow], right: &[PanelRow]) -> Vec<AlignedRow> {
    let count = left.len().max(right.len());
    (0..count)
        .map(|idx| {
            let left = left.get(idx);
            let right = right.get(idx);
            let comment_height = left
                .map_or(0, |row| row.comments.len())
                .max(right.map_or(0, |row| row.comments.len()));
            let text_height = left
                .map_or(0, |row| row.lines.len())
                .max(right.map_or(0, |row| row.lines.len()))
                .max(1);
            let height = comment_height + text_height;
            AlignedRow {
                left: compose_side(left, comment_height, height),
                right: compose_side(right, comment_height, height),
                height: height as u16,
            }
        })
        .collect()
}

/// Comments first, then blank padding so text starts at the same line on both sides.
fn compose_side(
    row: Option<&PanelRow>,
    comment_height: usize,
    height: usize,
) -> Vec<Line<'static>> {
    let mut lines = Vec::with_capacity(height);
    if let Some(row) = row {
        lines.extend(row.comments.iter().cloned());
    }
    lines.resize(comment_height, Line::default());
    if let Some(row) = row {
        lines.extend(row.lines.iter().cloned());
    }
    // The other panel may be taller, so the wrapped row continues below its text.
    let continuation = row
        .and_then(|row| row.continuation.clone())
        .unwrap_or_default();
    lines.resize(height, continuation);
    lines
}

fn render_row(
    frame: &mut Frame,
    area: Rect,
    y: u16,
    height: u16,
    lines: &[Line<'static>],
    selected: bool,
    gutter: bool,
) {
    let rect = Rect::new(area.x, y, area.width, height);
    let mut rendered = Vec::with_capacity(lines.len());
    for (idx, line) in lines.iter().enumerate() {
        let mut spans = Vec::with_capacity(line.spans.len() + 1);
        if gutter {
            let marker = if selected && idx == 0 { "▌ " } else { "  " };
            spans.push(Span::styled(marker, Style::default().fg(Color::Yellow)));
        }
        spans.extend(line.spans.iter().cloned());
        rendered.push(Line::from(spans));
    }
    let style = if selected {
        Style::default()
            .bg(Color::DarkGray)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default()
    };
    frame.render_widget(Paragraph::new(Text::from(rendered)).style(style), rect);
}

/// Start row that keeps the selected row visible.
fn scroll_offset(heights: &[u16], selected: usize, viewport: u16) -> u32 {
    let Some(last) = heights.len().checked_sub(1) else {
        return 0;
    };
    let selected = selected.min(last);
    let before: u32 = heights[..selected]
        .iter()
        .map(|height| *height as u32)
        .sum();
    let own = heights[selected] as u32;
    if own >= viewport as u32 {
        before
    } else {
        (before + own).saturating_sub(viewport as u32)
    }
}

fn row_index(heights: &[u16], offset: u32) -> usize {
    let mut used = 0u32;
    for (idx, height) in heights.iter().enumerate() {
        if used + *height as u32 > offset {
            return idx;
        }
        used += *height as u32;
    }
    heights.len().saturating_sub(1)
}

/// Languages rows: code, translated count and the language comment above.
fn language_rows(app: &App, width: usize) -> Vec<PanelRow> {
    app.lang_rows()
        .iter()
        .map(|row| {
            let code_style = match app.lang_state(&row.code) {
                TranslationState::Complete => Style::default(),
                TranslationState::Partial => Style::default().fg(Color::Yellow),
                TranslationState::Missing => Style::default().fg(Color::Red),
            };
            let comments = if app.show_comments {
                app.store
                    .lang_comment(&row.code)
                    .map(|comment| comment_lines(comment, width, ""))
                    .unwrap_or_default()
            } else {
                Vec::new()
            };
            PanelRow {
                comments,
                lines: language_text_lines(row, width, code_style),
                continuation: None,
            }
        })
        .collect()
}

fn language_text_lines(row: &LangRow, width: usize, code_style: Style) -> Vec<Line<'static>> {
    let count = format!(" {}/{}", row.translated, row.total);
    if UnicodeWidthStr::width(row.code.as_str()) + UnicodeWidthStr::width(count.as_str()) <= width {
        return vec![Line::from(vec![
            Span::styled(row.code.clone(), code_style),
            Span::styled(count, Style::default().fg(Color::DarkGray)),
        ])];
    }
    wrap_text(&format!("{}{}", row.code, count), width, width)
        .into_iter()
        .map(|line| Line::from(Span::styled(line, code_style)))
        .collect()
}

/// Key tree rows: comments above each key.
fn key_rows(app: &App, width: usize) -> Vec<PanelRow> {
    let lang = app.selected_lang();
    app.tree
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
            let comment = if app.show_comments {
                lang.as_ref()
                    .and_then(|lang| app.store.comment(&row.path, lang))
            } else {
                None
            };
            let continuation = tree_continuation(&row.prefix);
            let lines = key_text_lines(row, width, name_style, &continuation);
            PanelRow {
                comments: comment
                    .map(|comment| comment_lines(comment, width, &key_comment_indent(&row.prefix)))
                    .unwrap_or_default(),
                lines,
                continuation: (!continuation.is_empty()).then(|| {
                    Line::from(Span::styled(
                        continuation,
                        Style::default().fg(Color::DarkGray),
                    ))
                }),
            }
        })
        .collect()
}

fn key_text_lines(
    row: &TreeRow,
    width: usize,
    name_style: Style,
    continuation: &str,
) -> Vec<Line<'static>> {
    let prefix_width = UnicodeWidthStr::width(row.prefix.as_str());
    let total_width = prefix_width + UnicodeWidthStr::width(row.name.as_str());
    if total_width <= width {
        return vec![Line::from(vec![
            Span::styled(row.prefix.clone(), Style::default().fg(Color::DarkGray)),
            Span::styled(row.name.clone(), name_style),
        ])];
    }

    let available = width.saturating_sub(prefix_width).max(1);
    wrap_text(&row.name, available, available)
        .into_iter()
        .enumerate()
        .map(|(idx, chunk)| {
            let mut spans = Vec::with_capacity(2);
            if idx == 0 {
                spans.push(Span::styled(
                    row.prefix.clone(),
                    Style::default().fg(Color::DarkGray),
                ));
            } else if !continuation.is_empty() {
                spans.push(Span::styled(
                    continuation.to_string(),
                    Style::default().fg(Color::DarkGray),
                ));
            }
            spans.push(Span::styled(chunk, name_style));
            Line::from(spans)
        })
        .collect()
}

/// Prefix of the lines that continue a wrapped tree row.
///
/// The branch characters stay and the connector becomes a vertical line, so the
/// key name keeps its column: `  ├── ` → `  │   `.
fn tree_continuation(prefix: &str) -> String {
    if prefix.is_empty() {
        return String::new();
    }
    let base = prefix
        .strip_suffix("├── ")
        .or_else(|| prefix.strip_suffix("└── "))
        .unwrap_or(prefix);
    format!("{base}│   ")
}

/// Translation rows: comments live in the keys panel only.
fn translation_rows(app: &App, width: usize) -> Vec<PanelRow> {
    app.tr_rows()
        .iter()
        .map(|row| PanelRow {
            comments: Vec::new(),
            lines: translation_text_lines(row, width),
            continuation: None,
        })
        .collect()
}

fn translation_text_lines(row: &TrRow, width: usize) -> Vec<Line<'static>> {
    if row.is_group {
        let style = match row.state {
            TranslationState::Complete => Style::default().fg(Color::DarkGray),
            TranslationState::Partial => Style::default().fg(Color::Yellow),
            TranslationState::Missing => Style::default().fg(Color::Red),
        };
        return wrap_text(&row.right, width, width)
            .into_iter()
            .map(|line| Line::from(Span::styled(line, style)))
            .collect();
    }
    if row.missing {
        return vec![Line::from(Span::styled(
            t!("value.empty").to_string(),
            Style::default().fg(Color::DarkGray),
        ))];
    }
    let style = if row.placeholders_differ {
        Style::default().fg(Color::Yellow)
    } else {
        Style::default()
    };
    wrap_text(&row.right, width, width)
        .into_iter()
        .map(|line| Line::from(spans_with_placeholders(&line, style)))
        .collect()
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

    let label_width = fields
        .iter()
        .map(|field| UnicodeWidthStr::width(i18n::sort_field(*field).as_str()))
        .max()
        .unwrap_or(0);
    let max_width = area.width.saturating_sub(4).max(24);
    let title = format!(
        "{} — {}",
        t!("dialog.sort_panel"),
        match app.sort_target() {
            Panel::Languages => t!("panel.languages"),
            _ => t!("panel.keys"),
        }
    );
    let hint = edit_close_hint();
    let hint_width = UnicodeWidthStr::width(hint.as_str());
    let title_width = UnicodeWidthStr::width(title.as_str());
    let width = (title_width + 4)
        .max(label_width + 8)
        .max(hint_width + 4)
        .max(24)
        .min(max_width as usize) as u16;
    let max_height = area.height.saturating_sub(2).max(5);
    let height = (fields.len() as u16 + 3).min(max_height);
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

    render_hint_at(frame, parts[1], &hint);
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

/// Comment lines with a `#` prefix, wrapped to the panel width.
fn comment_lines(comment: &str, width: usize, indent: &str) -> Vec<Line<'static>> {
    let style = Style::default()
        .fg(Color::Cyan)
        .add_modifier(Modifier::ITALIC);
    let indent_width = UnicodeWidthStr::width(indent);
    let available = width.saturating_sub(indent_width + 2).max(1);
    let mut out = Vec::new();
    for raw in comment.split('\n') {
        if raw.is_empty() {
            out.push(Line::from(Span::styled(format!("{indent}#"), style)));
            continue;
        }
        for chunk in wrap_line(raw, available) {
            out.push(Line::from(Span::styled(
                format!("{indent}# {chunk}"),
                style,
            )));
        }
    }
    out
}

/// Comment indentation of a key: comments look like children of the key.
fn key_comment_indent(prefix: &str) -> String {
    if prefix.is_empty() {
        return String::new();
    }
    let base = prefix
        .strip_suffix("├── ")
        .or_else(|| prefix.strip_suffix("└── "))
        .unwrap_or(prefix);
    format!("{base}│ ")
}

/// Wraps text to the given display widths. The first logical line uses
/// `first_width`, the rest use `rest_width`.
fn wrap_text(text: &str, first_width: usize, rest_width: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut first = true;
    for raw in text.split('\n') {
        let width = if first { first_width } else { rest_width };
        first = false;
        if raw.is_empty() {
            out.push(String::new());
        } else {
            out.extend(wrap_line(raw, width.max(1)));
        }
    }
    if out.is_empty() {
        out.push(String::new());
    }
    out
}

/// Wraps one line, preferring spaces and hard-splitting long words.
fn wrap_line(text: &str, width: usize) -> Vec<String> {
    if text.is_empty() {
        return vec![String::new()];
    }
    let width = width.max(1);
    let mut lines = Vec::new();
    let mut current = String::new();
    let mut current_width = 0usize;
    let mut last_space: Option<usize> = None;

    for ch in text.chars() {
        let char_width = ch.width().unwrap_or(0);
        if current_width + char_width > width && !current.is_empty() {
            if let Some(space) = last_space {
                let rest = current[space + 1..].to_string();
                lines.push(current[..space].trim_end().to_string());
                current = rest;
                current_width = UnicodeWidthStr::width(current.as_str());
                last_space = None;
            } else {
                lines.push(std::mem::take(&mut current));
                current_width = 0;
            }
        }
        if ch == ' ' && current.trim().is_empty() && !lines.is_empty() {
            continue;
        }
        if ch == ' ' {
            last_space = Some(current.len());
        }
        current.push(ch);
        current_width += char_width;
    }
    if !current.trim_end().is_empty() || lines.is_empty() {
        lines.push(current.trim_end().to_string());
    }
    lines
}

/// Comment editing window with a multi-line editor.
fn draw_comment(frame: &mut Frame, app: &App, target: &CommentTarget, area: Rect) {
    let title = match target {
        CommentTarget::Language(lang) => t!("dialog.lang_comment", lang = lang).to_string(),
        CommentTarget::Key { key, lang } => {
            t!("dialog.key_comment", key = key, lang = lang).to_string()
        }
    };
    let hint = format!(
        "{} {}  ·  {} {}",
        bindings::hint(Action::CommentApply),
        i18n::action_label(Action::CommentApply),
        bindings::hint(Action::Cancel),
        i18n::action_label(Action::Cancel),
    );
    let max_width = area.width.saturating_sub(4).max(30);
    let title_width = UnicodeWidthStr::width(title.as_str()) as u16;
    let hint_width = UnicodeWidthStr::width(hint.as_str()) as u16;
    let mut state = app.comment_input.clone();
    state.focused = true;
    let text_width = state
        .lines
        .iter()
        .map(|line| UnicodeWidthStr::width(line.as_str()))
        .max()
        .unwrap_or(0) as u16;
    let width = (title_width + 4)
        .max(text_width + 4)
        .max(hint_width + 4)
        .max(30)
        .min(max_width);
    let max_height = area.height.saturating_sub(2).max(5);
    let inner_width = width.saturating_sub(2) as usize;
    let lines = visual_lines(&state, inner_width) as u16;
    let height = (lines + 3).max(5).min(max_height);
    let inner = dialog_frame(frame, area, width, height, &title, Color::Yellow);
    let parts = Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).split(inner);

    let placeholder = t!("dialog.comment_placeholder").to_string();
    TextArea::new()
        .with_border(false)
        .placeholder(&placeholder)
        .wrap_mode(WrapMode::Soft)
        .render_stateful(frame, parts[0], &mut state);

    render_hint_at(frame, parts[1], &hint);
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
    let max_width = area.width.saturating_sub(4).max(30);
    let title_width = UnicodeWidthStr::width(title) as u16;
    let item_width = items
        .iter()
        .map(|item| UnicodeWidthStr::width(item.as_str()))
        .max()
        .unwrap_or(0) as u16;
    let query_text_width = UnicodeWidthStr::width(picker.query.text.as_str()) as u16;
    let hint_width = UnicodeWidthStr::width(hint) as u16;
    let width = (title_width + 4)
        .max(item_width + 4)
        .max(query_text_width + 4)
        .max(hint_width + 4)
        .max(30)
        .min(max_width);
    let max_height = area.height.saturating_sub(2).max(6);
    let query_width = width.saturating_sub(4) as usize;
    let mut query = text_area_state(&picker.query.text, picker.query.cursor_pos);
    let query_lines = visual_lines(&query, query_width).clamp(1, 6) as u16;
    let query_height = (query_lines + 2).min(max_height.saturating_sub(4)).max(3);
    let list_height =
        (items.len().max(1) as u16).min(max_height.saturating_sub(query_height + 3).max(1));
    let height = (query_height + list_height + 3).min(max_height).max(6);
    let inner = dialog_frame(frame, area, width, height, title, Color::Yellow);
    let parts = Layout::vertical([
        Constraint::Length(query_height),
        Constraint::Min(1),
        Constraint::Length(1),
    ])
    .split(inner);

    let title = t!("search.title").to_string();
    query.focused = true;
    TextArea::new()
        .label(&title)
        .border_color(Color::Yellow)
        .wrap_mode(WrapMode::Soft)
        .render_stateful(frame, parts[0], &mut query);

    let mut list_state = picker.state.clone();
    if items.is_empty() {
        render_centered_hint(frame, parts[1], &t!("value.empty"));
    } else {
        list_state.set_total(items.len());
        list_state.ensure_visible(parts[1].height as usize);
        let list = ListPicker::new(items, &list_state).style(list_style());
        frame.render_widget(list, parts[1]);
    }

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
    let title = t!("dialog.open_choice").to_string();
    let title_width = UnicodeWidthStr::width(title.as_str());
    let item_width = items
        .iter()
        .map(|item| UnicodeWidthStr::width(item.as_str()))
        .max()
        .unwrap_or(0);
    let max_width = area.width.saturating_sub(4).max(24);
    let hint = apply_cancel_hint();
    let hint_width = UnicodeWidthStr::width(hint.as_str());
    let width = (title_width + 4)
        .max(item_width + 4)
        .max(hint_width + 4)
        .max(24)
        .min(max_width as usize) as u16;
    let max_height = area.height.saturating_sub(2).max(5);
    let height = (items.len() as u16 + 3).min(max_height);
    let inner = dialog_frame(frame, area, width, height, &title, Color::Yellow);
    let parts = Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).split(inner);
    let mut list_state = state.clone();
    list_state.set_total(items.len());
    list_state.ensure_visible(parts[0].height as usize);
    let list = ListPicker::new(&items, &list_state).style(list_style());
    frame.render_widget(list, parts[0]);
    render_hint_at(frame, parts[1], &hint);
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

    let hint = apply_cancel_hint();
    let max_width = area.width.saturating_sub(4).max(20);
    let title_width = UnicodeWidthStr::width(title.as_str()) as u16;
    let text_width = UnicodeWidthStr::width(app.input.text.as_str()) as u16;
    let hint_width = UnicodeWidthStr::width(hint.as_str()) as u16;
    let width = (text_width + 4)
        .max(title_width + 4)
        .max(hint_width + 4)
        .max(30)
        .min(max_width);
    let max_height = area.height.saturating_sub(2).max(5);
    let inner_text_width = width.saturating_sub(2) as usize;
    let mut input = text_area_state(&app.input.text, app.input.cursor_pos);
    let max_lines = max_height.saturating_sub(3).max(1) as usize;
    let lines = visual_lines(&input, inner_text_width).min(max_lines);
    let height = (lines as u16 + 3).max(5).min(max_height);
    let inner = dialog_frame(frame, area, width, height, &title, Color::Yellow);
    let parts = Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).split(inner);

    input.focused = true;
    TextArea::new()
        .with_border(false)
        .wrap_mode(WrapMode::Soft)
        .render_stateful(frame, parts[0], &mut input);
    render_hint_at(frame, parts[1], &hint);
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
        ConfirmKind::Open => (
            t!("dialog.open").to_string(),
            t!("confirm.unsaved").to_string(),
            unsaved_hint(),
        ),
    };

    let max_width = area.width.saturating_sub(4).max(24);
    let title_width = UnicodeWidthStr::width(title.as_str());
    let question_width = UnicodeWidthStr::width(question.as_str());
    let hint_width = UnicodeWidthStr::width(hint.as_str());
    let width = (title_width + 4)
        .max(question_width + 4)
        .max(hint_width + 4)
        .max(24)
        .min(max_width as usize) as u16;
    let max_height = area.height.saturating_sub(2).max(5);
    let inner_width = width.saturating_sub(2) as usize;
    let question_lines = wrap_text(
        &question,
        inner_width.saturating_sub(1),
        inner_width.saturating_sub(1),
    )
    .len() as u16;
    let height = (question_lines + 3).max(5).min(max_height);
    let inner = dialog_frame(frame, area, width, height, &title, Color::Red);

    let question_area = Rect {
        height: inner.height.saturating_sub(1),
        ..inner
    };
    frame.render_widget(
        Paragraph::new(format!(" {question}")).wrap(Wrap { trim: false }),
        question_area,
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

    fn render_lines(app: &App) -> Vec<String> {
        let mut terminal = Terminal::new(TestBackend::new(100, 40)).unwrap();
        terminal.draw(|frame| draw(frame, app)).unwrap();
        let buffer = terminal.backend().buffer().clone();
        (0..buffer.area.height)
            .map(|y| {
                (0..buffer.area.width)
                    .map(|x| buffer[(x, y)].symbol())
                    .collect()
            })
            .collect()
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
    fn wrapped_tree_row_keeps_its_branch() {
        let _guard = crate::i18n::LOCALE_LOCK.lock().unwrap();
        rust_i18n::set_locale("en");
        let mut app = sample("en", PanelOrder::LanguagesFirst);
        app.store.set_translation(
            "settings.menu.title",
            "en",
            "A translation that is long enough to be wrapped over several lines in the panel",
        );
        app.rebuild_tree();

        let lines = render_lines(&app);
        let row = lines
            .iter()
            .position(|line| line.contains("└── title"))
            .expect("the key row is visible");
        let branch = lines[row]
            .chars()
            .position(|ch| ch == '└')
            .expect("the row has a connector");
        let next: Vec<char> = lines[row + 1].chars().collect();
        assert_eq!(next[branch], '│', "the wrapped line continues the branch");
    }

    #[test]
    fn tree_continuation_replaces_the_connector() {
        assert_eq!(tree_continuation(""), "");
        assert_eq!(tree_continuation("  ├── "), "  │   ");
        assert_eq!(tree_continuation("  └── "), "  │   ");
        assert_eq!(tree_continuation("│   ├── "), "│   │   ");
    }

    #[test]
    fn wrapped_key_name_keeps_its_column() {
        let row = TreeRow {
            path: "settings.menu.appearance.theme".to_string(),
            name: "appearance.theme.with.a.very.long.name".to_string(),
            prefix: "│   │   ├── ".to_string(),
            leaf: true,
        };
        let continuation = tree_continuation(&row.prefix);
        let lines = key_text_lines(&row, 20, Style::default(), &continuation);
        assert!(lines.len() > 1, "the name is wrapped");
        let first: Vec<char> = line_text(&lines[0]).chars().collect();
        let second: Vec<char> = line_text(&lines[1]).chars().collect();
        let column = first
            .iter()
            .position(|ch| *ch == 'a')
            .expect("the name starts somewhere");
        let connector = first
            .iter()
            .position(|ch| *ch == '├')
            .expect("the row has a connector");
        assert_eq!(second[connector], '│', "the branch continues");
        assert!(
            second[column..].iter().any(|ch| !ch.is_whitespace()),
            "the wrapped name stays in its column"
        );
    }

    fn line_text(line: &Line<'static>) -> String {
        line.spans
            .iter()
            .map(|span| span.content.as_ref())
            .collect()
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
        assert!(text.contains("Sort — Keys"));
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

    #[test]
    fn comments_are_shown_and_hidden() {
        let _guard = crate::i18n::LOCALE_LOCK.lock().unwrap();
        rust_i18n::set_locale("en");
        let mut app = sample("en", PanelOrder::LanguagesFirst);
        app.store.set_comment("about", "en", "About screen");
        app.store.set_lang_comment("en", "EN");

        let text = render(&app);
        assert!(text.contains("About screen"));
        assert!(text.contains("# EN"));

        app.show_comments = false;
        let text = render(&app);
        assert!(!text.contains("About screen"));
        assert!(!text.contains("# EN"));
    }

    #[test]
    fn comment_dialog_is_rendered() {
        let _guard = crate::i18n::LOCALE_LOCK.lock().unwrap();
        rust_i18n::set_locale("en");
        let mut app = sample("en", PanelOrder::LanguagesFirst);
        app.mode = Mode::Comment(CommentTarget::Key {
            key: "about".to_string(),
            lang: "en".to_string(),
        });
        app.comment_input = ratatui_interact::components::TextAreaState::new("About screen");

        let text = render(&app);
        assert!(text.contains("Comment · about [en]"));
        assert!(text.contains("About screen"));
        assert!(text.contains("Enter apply  ·  Esc cancel"));
        assert_no_raw_keys(&text);
    }

    #[test]
    fn input_dialog_expands_for_long_text() {
        let _guard = crate::i18n::LOCALE_LOCK.lock().unwrap();
        rust_i18n::set_locale("en");
        let mut app = sample("en", PanelOrder::LanguagesFirst);
        let long = "x".repeat(80);
        app.mode = Mode::Input(InputKind::NewKey);
        app.input = ratatui_interact::components::InputState::new(&long);

        let text = render(&app);
        assert!(text.contains(&long), "long input is fully visible");
    }

    #[test]
    fn comments_are_above_and_keep_panels_aligned() {
        let _guard = crate::i18n::LOCALE_LOCK.lock().unwrap();
        rust_i18n::set_locale("en");
        let mut app = sample("en", PanelOrder::LanguagesFirst);
        app.store.add_key("alpha");
        app.store.add_key("beta");
        app.store.add_key("gamma");
        app.store
            .add_key("LONGKEYSTART with many words to wrap over lines");
        app.store.set_translation("alpha", "en", "FIRST");
        let long = format!("SECOND {}", "word ".repeat(30)) + "ENDMARK";
        app.store.set_translation("beta", "en", &long);
        app.store.set_translation("gamma", "en", "THIRD");
        app.store.set_translation(
            "LONGKEYSTART with many words to wrap over lines",
            "en",
            "LONGTRANS",
        );
        app.store.set_comment(
            "beta",
            "en",
            "COMMENTSTART important text that wraps\nCOMMENTTAIL",
        );
        app.rebuild_tree();

        let lines = render_lines(&app);
        let find = |needle: &str| {
            lines
                .iter()
                .position(|line| line.contains(needle))
                .unwrap_or_else(|| panic!("missing {needle}"))
        };

        let beta = find("beta");
        let second = find("SECOND");
        let comment = find("COMMENTSTART");
        assert!(comment < beta, "the comment is above the key");
        assert_eq!(beta, second, "key and translation start on one line");

        let end = find("ENDMARK");
        let gamma = find("gamma");
        let third = find("THIRD");
        assert!(end < gamma, "a long translation gets its own lines");
        assert_eq!(gamma, third, "the next key and translation stay aligned");

        let long_key = find("LONGKEYSTART");
        let long_translation = find("LONGTRANS");
        assert_eq!(
            long_key, long_translation,
            "a wrapped key and its translation stay aligned"
        );
    }

    #[test]
    fn cursor_on_a_full_line_adds_one_row() {
        let mut state = TextAreaState::new("abcd");
        state.focused = true;
        state.cursor_col = 4;
        assert_eq!(visual_lines(&state, 4), 2);

        state.cursor_col = 3;
        assert_eq!(visual_lines(&state, 4), 1);
    }

    #[test]
    fn nested_key_comments_follow_the_tree() {
        let _guard = crate::i18n::LOCALE_LOCK.lock().unwrap();
        rust_i18n::set_locale("en");
        let mut app = sample("en", PanelOrder::LanguagesFirst);
        app.store
            .set_comment("settings.menu.title", "en", "TREE COMMENTS");
        app.rebuild_tree();

        let text = render(&app);
        assert!(text.contains("│ # TREE"), "{text}");
    }

    #[test]
    fn search_query_on_an_exact_line_is_not_hidden() {
        let _guard = crate::i18n::LOCALE_LOCK.lock().unwrap();
        rust_i18n::set_locale("en");
        let mut app = sample("en", PanelOrder::LanguagesFirst);
        app.focus = Panel::Languages;
        app.search = Some(crate::app::Search::new(Panel::Languages));
        if let Some(search) = app.search.as_mut() {
            search.query_mut(Panel::Languages).insert_str("x");
        }
        app.mode = Mode::Search;
        app.rebuild_tree();

        // Compute the width after the search mode has changed the filtered rows.
        let panels = app.panels();
        let widths = panel_widths(&app, 100, panels);
        let languages = panels
            .iter()
            .position(|panel| *panel == Panel::Languages)
            .expect("languages panel");
        let content_width = widths[languages].saturating_sub(2) as usize;
        let query = "x".repeat(content_width.max(1));
        if let Some(search) = app.search.as_mut() {
            search.query_mut(Panel::Languages).set_text(query.clone());
        }
        app.rebuild_tree();

        let text = render(&app);
        assert!(text.contains(&query), "the search query is visible: {text}");
    }

    #[test]
    fn group_comment_is_above_the_group() {
        let _guard = crate::i18n::LOCALE_LOCK.lock().unwrap();
        rust_i18n::set_locale("en");
        let mut app = sample("en", PanelOrder::LanguagesFirst);
        app.store.set_comment("settings.menu", "en", "GROUPNOTE");
        app.rebuild_tree();

        let lines = render_lines(&app);
        let find = |needle: &str| {
            lines
                .iter()
                .position(|line| line.contains(needle))
                .unwrap_or_else(|| panic!("missing {needle}"))
        };
        let comment = find("GROUPNOTE");
        let group = find("menu");
        let child = find("appearance");
        assert!(comment < group, "the comment is above the group: {lines:?}");
        assert!(group < child, "the group is above its children");
        assert!(
            lines[comment].contains("│ # GROUPNOTE"),
            "{}",
            lines[comment]
        );
        assert!(
            lines[comment].contains("│ # GROUPNOTE"),
            "{}",
            lines[comment]
        );
    }

    #[test]
    fn leftover_space_is_shared_proportionally() {
        let widths = distribute_widths(&[10, 20, 50], 100);
        assert_eq!(widths.iter().map(|width| *width as u32).sum::<u32>(), 100);
        assert!(widths[0] >= 10);
        assert!(widths[1] >= 20);
        assert!(widths[2] >= 50);
        assert!(widths[0] < widths[1] && widths[1] < widths[2]);
    }

    #[test]
    fn widths_fit_a_narrow_area() {
        let widths = distribute_widths(&[10, 20, 50], 40);
        assert_eq!(widths.iter().map(|width| *width as u32).sum::<u32>(), 40);
    }

    #[test]
    fn languages_first_fixes_the_languages_width() {
        let _guard = crate::i18n::LOCALE_LOCK.lock().unwrap();
        rust_i18n::set_locale("en");
        let app = sample("en", PanelOrder::LanguagesFirst);

        let widths = panel_widths(&app, 120, app.panels());
        assert_eq!(
            widths[0],
            langs_width(&app),
            "languages take only the minimal width"
        );
        assert_eq!(widths.iter().map(|width| *width as u32).sum::<u32>(), 120);
    }

    #[test]
    fn keys_first_panels_keep_their_width_on_selection() {
        let _guard = crate::i18n::LOCALE_LOCK.lock().unwrap();
        rust_i18n::set_locale("en");
        let mut app = sample("en", PanelOrder::KeysFirst);
        app.store.add_key("zebra");
        app.store
            .set_translation("zebra", "en", "a very long translation value");
        app.store.set_translation("about", "en", "x");
        app.rebuild_tree();

        let row_of = |app: &App, path: &str| {
            app.tree
                .rows
                .iter()
                .position(|row| row.path == path)
                .unwrap()
        };

        app.key_row = row_of(&app, "about");
        let short = panel_widths(&app, 120, app.panels());
        app.key_row = row_of(&app, "zebra");
        let long = panel_widths(&app, 120, app.panels());

        assert_eq!(short, long, "selection must not resize the panels");
        assert_eq!(short.iter().map(|width| *width as u32).sum::<u32>(), 120);
    }

    #[test]
    fn empty_language_picker_keeps_the_query_visible() {
        let _guard = crate::i18n::LOCALE_LOCK.lock().unwrap();
        rust_i18n::set_locale("en");
        let mut app = sample("en", PanelOrder::LanguagesFirst);
        app.mode = Mode::SelectLang(Picker::new(0, 0));
        if let Mode::SelectLang(picker) = &mut app.mode {
            picker.query.insert_str("zzz");
        }

        let text = render(&app);
        assert!(text.contains("zzz"), "the query is visible: {text}");
        assert!(text.contains("empty"), "the empty label is shown");
        assert!(!text.contains("No items"));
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
