//! Rendering.
//!
//! The interface shows the panels in the order chosen by [`PanelOrder`] — two
//! when the keys and translations share one table, three otherwise — plus a
//! status line and the bottom key hints. Rows are wrapped to the panel width;
//! the key tree and translations share row heights so items stay opposite each
//! other even with comments and wrapped text. Panels keep their scroll position
//! and move only when the cursor reaches an edge; the offset is measured in lines,
//! so a multi-line comment scrolls a line at a time. They carry a scrollbar on the
//! right border. Dialogs reuse the project text area widget.

use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, Clear, HighlightSpacing, List, ListItem, ListState, Paragraph, Scrollbar,
    ScrollbarOrientation, ScrollbarState, Wrap,
};
use rust_i18n::t;
use unicode_width::UnicodeWidthStr;

/// Scroll offset (first visible line) shared with the app between frames.
type OffsetCell = std::cell::Cell<usize>;

use crate::app::{
    App, CommentTarget, ConfirmKind, InputKind, LangRow, Mode, Panel, PanelOrder, Picker, TrRow,
    TranslationState, filter_by_query,
};
use crate::bindings::{self, Action};
use crate::components::{CURSOR, TextArea, TextAreaState, picker_list, selected_style};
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
    // Hidden on the desktop: only the page has backends to choose from.
    Action::SwitchBackend,
];

/// Keys panel maximal width.
const KEYS_MAX_WIDTH: u16 = 40;

/// Translations panel maximal base width before extra space is distributed.
const TRANSLATIONS_MAX_WIDTH: u16 = 60;

pub fn draw(frame: &mut Frame, app: &App) {
    let area = frame.area();

    let items: Vec<String> = HELP
        .iter()
        .filter(|action| **action != Action::SwitchBackend || !app.backends.is_empty())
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
        Mode::SelectBackend(_) => draw_select_backend(frame, app, area),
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

/// Main panels in screen order; each panel gets a search field while searching.
fn draw_main(frame: &mut Frame, app: &App, area: Rect) {
    let panels = app.panels();
    let widths = panel_widths(app, area.width, panels);
    let cols =
        Layout::horizontal(widths.iter().map(|width| Constraint::Length(*width))).split(area);

    // The search field is a compact single line plus its border.
    let search_height = if app.search.is_some() { 3 } else { 0 };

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

    match app.order {
        // «languages → keys»: the language list and one keys/translations table.
        PanelOrder::LanguagesFirst => {
            draw_single_panel(frame, app, contents[0].1, contents[0].0);
            draw_keys_table(frame, app, contents[1].1);
        }
        // «keys → languages»: key tree, language list and translations.
        PanelOrder::KeysFirst => {
            draw_single_panel(frame, app, contents[0].1, contents[0].0);
            draw_paired_panels(frame, app, contents[1].1, contents[2].1, contents[1].0);
        }
    }
}

/// Search field at the beginning of a panel: one line, scrolled to the cursor.
fn draw_search_input(frame: &mut Frame, app: &App, area: Rect, panel: Panel) {
    let Some(search) = app.search.as_ref() else {
        return;
    };
    let Some(input) = search.input(panel) else {
        return;
    };
    let mut state = input.clone();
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
        .compact(true)
        .render_stateful(frame, area, &mut state);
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
    /// Height of the comment block above the item text.
    fn comment_height(&self) -> usize {
        self.comments.len()
    }

    /// The row as visual lines: the comment block, then the item text.
    fn into_lines(self) -> Vec<Line<'static>> {
        let mut lines = self.comments;
        lines.extend(self.lines);
        if lines.is_empty() {
            lines.push(Line::default());
        }
        lines
    }
}

/// Row content shared by two paired panels and padded to one height.
struct AlignedRow {
    left: Vec<Line<'static>>,
    right: Vec<Line<'static>>,
    /// Lines of the comment block above the row on both sides.
    comment_height: usize,
}

/// List state that puts the cursor on the given row.
fn cursor_state(selected: usize) -> ListState {
    ListState::default().with_selected(Some(selected))
}

/// Renders rows of visual lines into `inner` and a scrollbar on the right border
/// of `block_area` when they overflow the viewport.
///
/// The offset is measured in lines, not rows, so a comment taller than the space
/// left scrolls one line at a time instead of jumping in as a block. The row under
/// the cursor keeps its key line (the text after the comment block) in view, so a
/// long comment is revealed above the item it describes.
///
/// `block_area` is the whole bordered panel, so the scrollbar lands on its right
/// border between the corners and keeps the content width unchanged.
#[allow(clippy::too_many_arguments)] // the panel geometry and scroll inputs are all distinct
fn render_rows(
    frame: &mut Frame,
    block_area: Rect,
    inner: Rect,
    rows: &[Vec<Line<'static>>],
    comment_heights: &[usize],
    selected: usize,
    offset: &OffsetCell,
    gutter: bool,
    focused: bool,
) {
    if rows.is_empty() || inner.height == 0 {
        return;
    }
    let heights: Vec<usize> = rows.iter().map(|row| row.len().max(1)).collect();
    let total: usize = heights.iter().sum();
    let viewport = inner.height as usize;

    let anchors = row_anchors(&heights, comment_heights);
    let first = sticky_line_offset(&heights, &anchors, selected, viewport, offset.get());
    offset.set(first);

    let lines = build_rows(
        rows,
        comment_heights,
        selected,
        gutter,
        inner.width as usize,
    );
    let scroll = first.min(u16::MAX as usize) as u16;
    frame.render_widget(Paragraph::new(lines).scroll((scroll, 0)), inner);

    if let Some((position, positions)) = scroll_range(total, first, viewport) {
        draw_scrollbar(frame, block_area, position, positions, viewport, focused);
    }
}

/// Flattens the rows into styled visual lines, highlighting the row under the
/// cursor and marking its key line in the gutter.
fn build_rows(
    rows: &[Vec<Line<'static>>],
    comment_heights: &[usize],
    selected: usize,
    gutter: bool,
    width: usize,
) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    for (idx, row) in rows.iter().enumerate() {
        let height = row.len().max(1);
        let comment_height = comment_heights
            .get(idx)
            .copied()
            .unwrap_or(0)
            .min(height - 1);
        for line_idx in 0..height {
            let content = row.get(line_idx).cloned().unwrap_or_default();
            let highlight = idx == selected && line_idx >= comment_height;
            let marker = idx == selected && line_idx == comment_height;
            lines.push(visual_line(content, gutter, highlight, marker, width));
        }
    }
    lines
}

/// One visual line with the gutter marker and, when highlighted, a background
/// that fills the whole width of the panel.
fn visual_line(
    content: Line<'static>,
    gutter: bool,
    highlight: bool,
    marker: bool,
    width: usize,
) -> Line<'static> {
    let mut spans = Vec::with_capacity(content.spans.len() + 1);
    let mut used = 0;
    if gutter {
        if marker {
            spans.push(Span::styled(CURSOR, Style::default().fg(Color::Yellow)));
        } else {
            spans.push(Span::raw(" ".repeat(CURSOR.len())));
        }
        used += CURSOR.len();
    }
    used += line_width(&content);
    spans.extend(content.spans);
    // Pad the highlighted row so its background reaches the right edge.
    if highlight && used < width {
        spans.push(Span::raw(" ".repeat(width - used)));
    }
    let mut line = Line::from(spans);
    if highlight {
        line.style = selected_style();
    }
    line
}

/// Display width of a line's spans.
fn line_width(line: &Line<'static>) -> usize {
    line.spans
        .iter()
        .map(|span| UnicodeWidthStr::width(span.content.as_ref()))
        .sum()
}

/// Global line index of each row's key text (the first line after its comments).
fn row_anchors(heights: &[usize], comment_heights: &[usize]) -> Vec<usize> {
    let mut anchors = Vec::with_capacity(heights.len());
    let mut start = 0;
    for (height, comment) in heights.iter().zip(comment_heights) {
        let height = (*height).max(1);
        let comment = (*comment).min(height - 1);
        anchors.push(start + comment);
        start += height;
    }
    anchors
}

/// First visible line that keeps the cursor's key line in view.
///
/// The previous offset is kept while the key line is visible, so the view moves
/// only when the cursor reaches an edge. Past the bottom edge the key line lands
/// on the last visible row; past the top edge it lands on the first. Because the
/// offset is measured in lines, tall comments scroll one line at a time.
fn sticky_line_offset(
    heights: &[usize],
    anchors: &[usize],
    selected: usize,
    viewport: usize,
    previous: usize,
) -> usize {
    let len = heights.len();
    if len == 0 || viewport == 0 {
        return 0;
    }
    let selected = selected.min(len - 1);
    let total: usize = heights.iter().map(|height| (*height).max(1)).sum();
    let max_first = total.saturating_sub(viewport);
    let anchor = anchors[selected];

    let mut first = previous.min(max_first);
    if anchor < first {
        // Cursor above the viewport: scroll up so the key line becomes the first.
        first = anchor;
    } else if anchor >= first + viewport {
        // Cursor below the viewport: scroll down so the key line becomes the last.
        first = anchor + 1 - viewport;
    }
    first.min(max_first)
}

/// Scrollbar position and length for the lines, or `None` when they all fit.
///
/// The thumb travels over the reachable scroll positions, not over every line: the
/// last position shows the final lines at the bottom, so there are `total - visible + 1`
/// of them. Without this the thumb would stop before the end.
fn scroll_range(total: usize, offset: usize, visible: usize) -> Option<(usize, usize)> {
    if total <= visible {
        return None;
    }
    let positions = total - visible + 1;
    Some((offset.min(positions - 1), positions))
}

/// Scrollbar drawn on the right border of a panel.
///
/// The track is invisible (`None`), so the border stays and only the thumb marks
/// the position; the corners are left free for the block glyphs.
fn draw_scrollbar(
    frame: &mut Frame,
    block_area: Rect,
    position: usize,
    positions: usize,
    viewport: usize,
    focused: bool,
) {
    let area = Rect {
        y: block_area.y.saturating_add(1),
        height: block_area.height.saturating_sub(2),
        ..block_area
    };
    let color = if focused {
        Color::Cyan
    } else {
        Color::DarkGray
    };
    let scrollbar = Scrollbar::new(ScrollbarOrientation::VerticalRight)
        .begin_symbol(None)
        .end_symbol(None)
        .track_symbol(None)
        .thumb_symbol("█")
        .thumb_style(Style::default().fg(color));
    let mut state = ScrollbarState::new(positions)
        .position(position)
        .viewport_content_length(viewport);
    frame.render_stateful_widget(scrollbar, area, &mut state);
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
    let comment_heights: Vec<usize> = rows.iter().map(PanelRow::comment_height).collect();
    let lines: Vec<Vec<Line<'static>>> = rows.into_iter().map(PanelRow::into_lines).collect();
    let offset = match panel {
        Panel::Languages => app.scroll.languages(),
        _ => app.scroll.keys(),
    };
    render_rows(
        frame,
        area,
        inner,
        &lines,
        &comment_heights,
        selected,
        offset,
        true,
        app.focus == panel,
    );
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

    let mut left = Vec::with_capacity(middle_rows.len().max(translations_rows.len()));
    let mut right = Vec::new();
    let mut comment_heights = Vec::new();
    for row in align_rows(&middle_rows, &translations_rows) {
        left.push(row.left);
        right.push(row.right);
        comment_heights.push(row.comment_height);
    }
    let selected = match middle_panel {
        Panel::Languages => app.lang_idx,
        _ => app.key_row,
    };
    // Both lists scroll alike only while they see the same number of rows.
    let viewport = middle_inner.height.min(translations_inner.height);
    let middle_content = Rect {
        height: viewport,
        ..middle_inner
    };
    let translations_content = Rect {
        height: viewport,
        ..translations_inner
    };
    let offset = match middle_panel {
        Panel::Languages => app.scroll.languages(),
        _ => app.scroll.keys(),
    };
    render_rows(
        frame,
        middle_area,
        middle_content,
        &left,
        &comment_heights,
        selected,
        offset,
        true,
        app.focus == middle_panel,
    );
    render_rows(
        frame,
        translations_area,
        translations_content,
        &right,
        &comment_heights,
        selected,
        offset,
        false,
        app.focus == Panel::Translations,
    );
}

/// Space between the key and translation columns of the merged table.
const TABLE_COLUMN_GAP: u16 = 2;

/// Draws the merged keys/translations panel as a single table.
///
/// The keys of the tree sit in the left column and the translations of the
/// selected language in the right one; each row shares its height, so a wrapped
/// key, its comment and its long translation stay on the same lines.
fn draw_keys_table(frame: &mut Frame, app: &App, area: Rect) {
    // Two titles on one border: the key count on the left and the right column's
    // name aligned to the right.
    let block = Block::bordered()
        .title(panel_title(app, Panel::Keys))
        .title(Line::from(format!(" {} ", t!("panel.translations"))).right_aligned())
        .border_style(border_style(app.focus == Panel::Keys));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    // Split the inner width between the key tree and the translations, leaving a
    // gap between the columns. The translation need is a constant, not the width of
    // the selected language's values, so switching languages never shifts the
    // column boundary; the first column also carries the cursor marker.
    let usable = inner.width.saturating_sub(TABLE_COLUMN_GAP);
    let columns = distribute_widths(&[keys_width(app), TRANSLATIONS_MAX_WIDTH], usable);
    let (key_col, translation_col) = match columns.as_slice() {
        [key, translation] => (*key, *translation),
        _ => (usable, 0),
    };
    let key_width = key_col.saturating_sub(2) as usize;
    let translation_width = translation_col as usize;

    let keys = key_rows(app, key_width);
    if keys.is_empty() {
        render_centered_hint(frame, inner, &panel_hint(Panel::Keys));
        return;
    }
    let translations = translation_rows(app, translation_width);
    let mut rows = Vec::with_capacity(keys.len());
    let mut comment_heights = Vec::with_capacity(keys.len());
    for row in align_rows(&keys, &translations) {
        let height = row.left.len().max(row.right.len()).max(1);
        let mut lines = Vec::with_capacity(height);
        for line_idx in 0..height {
            lines.push(merge_columns(
                row.left.get(line_idx),
                row.right.get(line_idx),
                key_width,
            ));
        }
        rows.push(lines);
        comment_heights.push(row.comment_height);
    }

    render_rows(
        frame,
        area,
        inner,
        &rows,
        &comment_heights,
        app.key_row,
        app.scroll.keys(),
        true,
        app.focus == Panel::Keys,
    );
}

/// Puts the key and translation lines side by side in the merged table.
fn merge_columns(
    left: Option<&Line<'static>>,
    right: Option<&Line<'static>>,
    key_width: usize,
) -> Line<'static> {
    let empty = Line::default();
    let left = left.unwrap_or(&empty);
    let right = right.unwrap_or(&empty);

    let mut spans = Vec::with_capacity(left.spans.len() + right.spans.len() + 2);
    let left_width = line_width(left);
    spans.extend(left.spans.iter().cloned());
    if left_width < key_width {
        spans.push(Span::raw(" ".repeat(key_width - left_width)));
    }
    spans.push(Span::raw(" ".repeat(TABLE_COLUMN_GAP as usize)));
    spans.extend(right.spans.iter().cloned());
    Line::from(spans)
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
                comment_height,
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
    wrap_text(&format!("{}{}", row.code, count), width)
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
    wrap_text(&row.name, available)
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
        return wrap_text(&row.right, width)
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
    wrap_text(&row.right, width)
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

    let index = fields
        .iter()
        .position(|field| *field == selected)
        .unwrap_or(0);
    let items: Vec<ListItem<'static>> = fields
        .iter()
        .map(|field| {
            let (marker, marker_style) = match config.direction(*field) {
                None => ("[ ]", Style::default().fg(Color::DarkGray)),
                Some(SortDirection::Ascending) => ("[+]", Style::default().fg(Color::Green)),
                Some(SortDirection::Descending) => ("[-]", Style::default().fg(Color::Yellow)),
            };
            ListItem::new(Line::from(vec![
                Span::styled(marker, marker_style),
                Span::raw(" "),
                Span::raw(i18n::sort_field(*field)),
            ]))
        })
        .collect();
    let list = List::new(items)
        .highlight_symbol(Line::styled(CURSOR, Style::default().fg(Color::Yellow)))
        .highlight_spacing(HighlightSpacing::Always)
        .highlight_style(selected_style());
    frame.render_stateful_widget(list, parts[0], &mut cursor_state(index));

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
    let available = width
        .saturating_sub(UnicodeWidthStr::width(indent) + 2)
        .max(1);
    wrap_text(comment, available)
        .into_iter()
        .map(|chunk| Line::from(Span::styled(format!("{indent}# {chunk}"), style)))
        .collect()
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

/// Wraps text to the panel width. Existing newlines start new lines.
fn wrap_text(text: &str, width: usize) -> Vec<String> {
    let options =
        textwrap::Options::new(width.max(1)).word_splitter(textwrap::WordSplitter::NoHyphenation);
    let lines: Vec<String> = textwrap::wrap(text, options)
        .into_iter()
        .map(|chunk| chunk.into_owned())
        .collect();
    if lines.is_empty() {
        vec![String::new()]
    } else {
        lines
    }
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
    let locales: Vec<String> = filter_by_query(&app.ui_locales, picker.query.text().as_str())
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

/// Rendering backend selection menu (browser only).
fn draw_select_backend(frame: &mut Frame, app: &App, area: Rect) {
    let Mode::SelectBackend(picker) = &app.mode else {
        return;
    };
    let backends: Vec<String> = filter_by_query(&app.backends, picker.query.text().as_str())
        .into_iter()
        .cloned()
        .collect();
    draw_picker(
        frame,
        area,
        t!("dialog.backend").as_ref(),
        picker,
        &backends,
        &edit_close_hint(),
    );
}

/// File format selection window: the system save dialog opens next.
fn draw_formats(frame: &mut Frame, app: &App, area: Rect) {
    let Mode::Format(picker) = &app.mode else {
        return;
    };
    let formats = Format::matching(picker.query.text().as_str());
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
    let query_text_width = UnicodeWidthStr::width(picker.query.text().as_str()) as u16;
    let hint_width = UnicodeWidthStr::width(hint) as u16;
    let width = (title_width + 4)
        .max(item_width + 4)
        .max(query_text_width + 4)
        .max(hint_width + 4)
        .max(30)
        .min(max_width);
    let max_height = area.height.saturating_sub(2).max(6);
    let query_width = width.saturating_sub(4) as usize;
    let mut query = picker.query.clone();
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
        .render_stateful(frame, parts[0], &mut query);

    if items.is_empty() {
        render_centered_hint(frame, parts[1], &t!("value.empty"));
    } else {
        let mut state = picker.state;
        frame.render_stateful_widget(
            picker_list(items.iter().map(String::as_str)),
            parts[1],
            &mut state,
        );
    }

    render_hint_at(frame, parts[2], hint);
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

/// Open source selection dialog: new empty editor, file, folder or built-in strings.
fn draw_open_choice(frame: &mut Frame, app: &App, area: Rect) {
    let Mode::OpenChoice(state) = &app.mode else {
        return;
    };
    let items = [
        t!("open.choice_new").to_string(),
        t!("open.choice_file").to_string(),
        t!("open.choice_folder").to_string(),
        t!("open.choice_builtin").to_string(),
    ];
    let title = t!("dialog.open_choice").to_string();
    let title_width = UnicodeWidthStr::width(title.as_str());
    let item_width = items
        .iter()
        .map(|item| UnicodeWidthStr::width(item.as_str()))
        .max()
        .unwrap_or(0);
    // Every row starts with the cursor marker, so it needs its columns too.
    let marker_width = UnicodeWidthStr::width(CURSOR);
    let max_width = area.width.saturating_sub(4).max(24);
    let hint = apply_cancel_hint();
    let hint_width = UnicodeWidthStr::width(hint.as_str());
    let width = (title_width + 4)
        .max(item_width + marker_width + 3)
        .max(hint_width + 4)
        .max(24)
        .min(max_width as usize) as u16;
    let max_height = area.height.saturating_sub(2).max(5);
    let height = (items.len() as u16 + 3).min(max_height);
    let inner = dialog_frame(frame, area, width, height, &title, Color::Yellow);
    let parts = Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).split(inner);
    let mut state = *state;
    frame.render_stateful_widget(
        picker_list(items.iter().map(String::as_str)),
        parts[0],
        &mut state,
    );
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
    let text_width = UnicodeWidthStr::width(app.input.text().as_str()) as u16;
    let hint_width = UnicodeWidthStr::width(hint.as_str()) as u16;
    let width = (text_width + 4)
        .max(title_width + 4)
        .max(hint_width + 4)
        .max(30)
        .min(max_width);
    let max_height = area.height.saturating_sub(2).max(5);
    let inner_text_width = width.saturating_sub(2) as usize;
    let mut input = app.input.clone();
    let max_lines = max_height.saturating_sub(3).max(1) as usize;
    let lines = visual_lines(&input, inner_text_width).min(max_lines);
    let height = (lines as u16 + 3).max(5).min(max_height);
    let inner = dialog_frame(frame, area, width, height, &title, Color::Yellow);
    let parts = Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).split(inner);

    input.focused = true;
    TextArea::new()
        .with_border(false)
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
    let lines = wrap_text(&question, inner_width.saturating_sub(1));
    let height = (lines.len() as u16 + 3).max(5).min(max_height);
    let inner = dialog_frame(frame, area, width, height, &title, Color::Red);

    let question_area = Rect {
        height: inner.height.saturating_sub(1),
        ..inner
    };
    // Wrap once: the measured lines are drawn as is, so the height never cuts
    // the question off.
    let question_text: Vec<Line<'static>> = lines
        .into_iter()
        .enumerate()
        .map(|(idx, line)| Line::from(format!("{}{line}", if idx == 0 { " " } else { "  " })))
        .collect();
    frame.render_widget(Paragraph::new(question_text), question_area);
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
    let row = area.centered(Constraint::Fill(1), Constraint::Length(1));
    render_hint_at(frame, row, text);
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
    let rect = area.centered(Constraint::Length(width), Constraint::Length(height));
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

#[cfg(test)]
mod tests {
    use super::*;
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
    fn wrapped_key_name_keeps_its_branch_and_column() {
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
    fn input_dialog_expands_for_long_text() {
        let _guard = crate::i18n::LOCALE_LOCK.lock().unwrap();
        rust_i18n::set_locale("en");
        let mut app = sample("en", PanelOrder::LanguagesFirst);
        let long = "x".repeat(80);
        app.mode = Mode::Input(InputKind::NewKey);
        app.input = TextAreaState::new(&long);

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
    fn comments_follow_the_tree() {
        let _guard = crate::i18n::LOCALE_LOCK.lock().unwrap();
        rust_i18n::set_locale("en");
        let mut app = sample("en", PanelOrder::LanguagesFirst);
        app.store
            .set_comment("settings.menu.title", "en", "TREE COMMENTS");
        app.store.set_comment("settings.menu", "en", "GROUPNOTE");
        app.rebuild_tree();

        let text = render(&app);
        assert!(text.contains("│ # TREE"), "{text}");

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
    }

    #[test]
    fn panel_widths_fill_the_area() {
        let sum = |widths: &[u16]| widths.iter().map(|width| *width as u32).sum::<u32>();

        // Extra space is shared proportionally.
        let widths = distribute_widths(&[10, 20, 50], 100);
        assert_eq!(sum(&widths), 100);
        assert!(widths[0] >= 10 && widths[1] >= 20 && widths[2] >= 50);
        assert!(widths[0] < widths[1] && widths[1] < widths[2]);

        // A narrow area still fits its width.
        let widths = distribute_widths(&[10, 20, 50], 40);
        assert_eq!(sum(&widths), 40);

        // Languages-first: languages take the minimal width, the rest fills.
        let _guard = crate::i18n::LOCALE_LOCK.lock().unwrap();
        rust_i18n::set_locale("en");
        let app = sample("en", PanelOrder::LanguagesFirst);
        let widths = panel_widths(&app, 120, app.panels());
        assert_eq!(widths[0], langs_width(&app));
        assert_eq!(sum(&widths), 120);

        // Keys-first: the selection must not resize the panels.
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
        assert_eq!(sum(&short), 120);
    }

    #[test]
    fn scrolling_keeps_the_cursor_visible() {
        // Eight single-line rows in a five-row viewport.
        let heights = [1usize; 8];
        let anchors = [0, 1, 2, 3, 4, 5, 6, 7];
        let viewport = 5;

        // Moving inside the viewport keeps the offset.
        assert_eq!(sticky_line_offset(&heights, &anchors, 0, viewport, 0), 0);
        assert_eq!(sticky_line_offset(&heights, &anchors, 4, viewport, 0), 0);
        // Past the bottom edge it scrolls just enough to keep the cursor visible.
        assert_eq!(sticky_line_offset(&heights, &anchors, 5, viewport, 0), 1);
        assert_eq!(sticky_line_offset(&heights, &anchors, 7, viewport, 1), 3);
        // Moving up inside the viewport does not jump back to the top.
        assert_eq!(sticky_line_offset(&heights, &anchors, 4, viewport, 2), 2);
        // Past the top edge it scrolls up one row at a time.
        assert_eq!(sticky_line_offset(&heights, &anchors, 1, viewport, 2), 1);
        assert_eq!(sticky_line_offset(&heights, &anchors, 0, viewport, 1), 0);

        // A tall comment above the key uncovers line by line, not as a block.
        let heights = [1usize, 4, 1, 1, 1, 1, 1, 1, 1, 1];
        let comment_heights = [0usize, 3, 0, 0, 0, 0, 0, 0, 0, 0];
        let anchors = row_anchors(&heights, &comment_heights);
        let comment_start = heights[0];
        let comment_end = comment_start + comment_heights[1];

        let mut previous = 0;
        let mut visible = std::collections::BTreeSet::new();
        for selected in 0..heights.len() {
            previous = sticky_line_offset(&heights, &anchors, selected, viewport, previous);
            let low = comment_start.max(previous);
            let high = comment_end.min(previous + viewport);
            visible.insert(high.saturating_sub(low));
        }

        assert!(
            visible.contains(&1) && visible.contains(&2),
            "visible comment lines: {visible:?}"
        );
    }
}
