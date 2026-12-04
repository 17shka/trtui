//! Dialog widgets.
//!
//! The input dialogs need a cursor-aware text view and a multi-line comment
//! editor with their states. These are kept here instead of a widget crate: the
//! usual one (`ratatui-interact`) depends on `crossterm` and therefore does not
//! build for the web. The choice lists are plain `ratatui` lists.

use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::widgets::{Block, HighlightSpacing, List, StatefulWidget, Widget};

/// Text cursor moves this many lines on Page Up/Page Down.
const PAGE_STEP: usize = 10;

/// Byte offset of a character in a string.
fn byte_index(text: &str, char_index: usize) -> usize {
    text.char_indices()
        .nth(char_index)
        .map_or(text.len(), |(offset, _)| offset)
}

/// Start of the word before the cursor position.
fn word_start(chars: &[char], pos: usize) -> usize {
    let mut pos = pos.min(chars.len());
    while pos > 0 && chars[pos - 1].is_whitespace() {
        pos -= 1;
    }
    while pos > 0 && !chars[pos - 1].is_whitespace() {
        pos -= 1;
    }
    pos
}

/// End of the word at the cursor position, past the spaces after it.
fn word_end(chars: &[char], pos: usize) -> usize {
    let mut pos = pos.min(chars.len());
    while pos < chars.len() && !chars[pos].is_whitespace() {
        pos += 1;
    }
    while pos < chars.len() && chars[pos].is_whitespace() {
        pos += 1;
    }
    pos
}

/// Rows a line takes at the given width: wrapping is by character.
fn wrapped_rows(line: &str, width: usize) -> usize {
    line.chars().count().div_ceil(width.max(1)).max(1)
}

/// Single-line input: text and cursor.
#[derive(Clone, Debug, Default)]
pub struct InputState {
    pub text: String,
    /// Cursor position in characters from the start.
    pub cursor_pos: usize,
    /// Whether the cursor is drawn.
    pub focused: bool,
}

impl InputState {
    pub fn empty() -> Self {
        Self::default()
    }

    /// Input with the cursor at the end of the text.
    pub fn new(text: &str) -> Self {
        Self {
            text: text.to_string(),
            cursor_pos: text.chars().count(),
            focused: false,
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn insert_char(&mut self, ch: char) {
        let at = byte_index(&self.text, self.cursor_pos);
        self.text.insert(at, ch);
        self.cursor_pos += 1;
    }

    pub fn delete_char_backward(&mut self) {
        if self.cursor_pos == 0 {
            return;
        }
        self.cursor_pos -= 1;
        let at = byte_index(&self.text, self.cursor_pos);
        self.text.remove(at);
    }

    pub fn delete_char_forward(&mut self) {
        if self.cursor_pos >= self.text.chars().count() {
            return;
        }
        let at = byte_index(&self.text, self.cursor_pos);
        self.text.remove(at);
    }

    /// Deletes the word before the cursor.
    pub fn delete_word_backward(&mut self) {
        let end = self.cursor_pos;
        self.move_word_left();
        let start = self.cursor_pos;
        let (from, to) = (byte_index(&self.text, start), byte_index(&self.text, end));
        self.text.replace_range(from..to, "");
    }

    pub fn move_left(&mut self) {
        self.cursor_pos = self.cursor_pos.saturating_sub(1);
    }

    pub fn move_right(&mut self) {
        self.cursor_pos = (self.cursor_pos + 1).min(self.text.chars().count());
    }

    pub fn move_home(&mut self) {
        self.cursor_pos = 0;
    }

    pub fn move_end(&mut self) {
        self.cursor_pos = self.text.chars().count();
    }

    /// Moves the cursor to the start of the previous word.
    pub fn move_word_left(&mut self) {
        let chars: Vec<char> = self.text.chars().collect();
        self.cursor_pos = word_start(&chars, self.cursor_pos);
    }

    /// Moves the cursor past the current word and the spaces after it.
    pub fn move_word_right(&mut self) {
        let chars: Vec<char> = self.text.chars().collect();
        self.cursor_pos = word_end(&chars, self.cursor_pos);
    }
}

/// Helpers used by the rendering tests only.
#[cfg(test)]
impl InputState {
    /// Types the text at the cursor.
    pub fn insert_str(&mut self, text: &str) {
        for ch in text.chars() {
            self.insert_char(ch);
        }
    }

    /// Replaces the text and puts the cursor at its end.
    pub fn set_text(&mut self, text: &str) {
        self.text = text.to_string();
        self.cursor_pos = self.text.chars().count();
    }
}

/// Multi-line text: lines and a cursor.
#[derive(Clone, Debug, Default)]
pub struct TextAreaState {
    pub lines: Vec<String>,
    /// Cursor line in `lines`.
    pub cursor_line: usize,
    /// Cursor position in characters from the line start.
    pub cursor_col: usize,
    /// Whether the cursor is drawn.
    pub focused: bool,
}

impl TextAreaState {
    /// Text area with the cursor at the end of the text.
    pub fn new(text: &str) -> Self {
        let mut state = Self {
            lines: text.split('\n').map(str::to_string).collect(),
            ..Self::default()
        };
        state.move_to_end();
        state
    }

    pub fn empty() -> Self {
        Self::new("")
    }

    /// Whole text, lines joined with `\n`.
    pub fn text(&self) -> String {
        self.lines.join("\n")
    }

    pub fn move_to_end(&mut self) {
        self.normalize();
        self.cursor_line = self.lines.len().saturating_sub(1);
        self.cursor_col = self.line_len(self.cursor_line);
    }

    pub fn insert_char(&mut self, ch: char) {
        self.normalize();
        let at = byte_index(&self.lines[self.cursor_line], self.cursor_col);
        self.lines[self.cursor_line].insert(at, ch);
        self.cursor_col += 1;
    }

    /// Tab in a comment: a literal tab, as in the source file.
    pub fn insert_tab(&mut self) {
        self.insert_char('\t');
    }

    /// Splits the current line at the cursor.
    pub fn insert_newline(&mut self) {
        self.normalize();
        let at = byte_index(&self.lines[self.cursor_line], self.cursor_col);
        let rest = self.lines[self.cursor_line].split_off(at);
        self.lines.insert(self.cursor_line + 1, rest);
        self.cursor_line += 1;
        self.cursor_col = 0;
    }

    /// Deletes the character before the cursor; at a line start it joins lines.
    pub fn delete_char_backward(&mut self) {
        self.normalize();
        if self.cursor_col > 0 {
            self.cursor_col -= 1;
            let at = byte_index(&self.lines[self.cursor_line], self.cursor_col);
            self.lines[self.cursor_line].remove(at);
        } else if self.cursor_line > 0 {
            let current = self.lines.remove(self.cursor_line);
            self.cursor_line -= 1;
            let line = &mut self.lines[self.cursor_line];
            self.cursor_col = line.chars().count();
            line.push_str(&current);
        }
    }

    /// Deletes the character after the cursor; at a line end it joins lines.
    pub fn delete_char_forward(&mut self) {
        self.normalize();
        if self.cursor_col < self.line_len(self.cursor_line) {
            let at = byte_index(&self.lines[self.cursor_line], self.cursor_col);
            self.lines[self.cursor_line].remove(at);
        } else if self.cursor_line + 1 < self.lines.len() {
            let next = self.lines.remove(self.cursor_line + 1);
            self.lines[self.cursor_line].push_str(&next);
        }
    }

    /// Deletes the word before the cursor within the current line.
    pub fn delete_word_backward(&mut self) {
        self.normalize();
        if self.cursor_col == 0 {
            self.delete_char_backward();
            return;
        }
        let end = self.cursor_col;
        self.move_word_left();
        let (from, to) = (
            byte_index(&self.lines[self.cursor_line], self.cursor_col),
            byte_index(&self.lines[self.cursor_line], end),
        );
        self.lines[self.cursor_line].replace_range(from..to, "");
    }

    /// Deletes the word after the cursor within the current line.
    pub fn delete_word_forward(&mut self) {
        self.normalize();
        if self.cursor_col >= self.line_len(self.cursor_line) {
            self.delete_char_forward();
            return;
        }
        let start = self.cursor_col;
        self.move_word_right();
        let (from, to) = (
            byte_index(&self.lines[self.cursor_line], start),
            byte_index(&self.lines[self.cursor_line], self.cursor_col),
        );
        self.lines[self.cursor_line].replace_range(from..to, "");
    }

    pub fn move_left(&mut self) {
        self.normalize();
        if self.cursor_col > 0 {
            self.cursor_col -= 1;
        } else if self.cursor_line > 0 {
            self.cursor_line -= 1;
            self.cursor_col = self.line_len(self.cursor_line);
        }
    }

    pub fn move_right(&mut self) {
        self.normalize();
        if self.cursor_col < self.line_len(self.cursor_line) {
            self.cursor_col += 1;
        } else if self.cursor_line + 1 < self.lines.len() {
            self.cursor_line += 1;
            self.cursor_col = 0;
        }
    }

    pub fn move_up(&mut self) {
        self.normalize();
        if self.cursor_line > 0 {
            self.cursor_line -= 1;
            self.cursor_col = self.cursor_col.min(self.line_len(self.cursor_line));
        }
    }

    pub fn move_down(&mut self) {
        self.normalize();
        if self.cursor_line + 1 < self.lines.len() {
            self.cursor_line += 1;
            self.cursor_col = self.cursor_col.min(self.line_len(self.cursor_line));
        }
    }

    pub fn move_line_start(&mut self) {
        self.cursor_col = 0;
    }

    pub fn move_line_end(&mut self) {
        self.normalize();
        self.cursor_col = self.line_len(self.cursor_line);
    }

    pub fn move_page_up(&mut self) {
        for _ in 0..PAGE_STEP {
            self.move_up();
        }
    }

    pub fn move_page_down(&mut self) {
        for _ in 0..PAGE_STEP {
            self.move_down();
        }
    }

    /// Moves the cursor to the start of the previous word.
    pub fn move_word_left(&mut self) {
        self.normalize();
        if self.cursor_col == 0 {
            self.move_left();
            return;
        }
        let chars: Vec<char> = self.lines[self.cursor_line].chars().collect();
        self.cursor_col = word_start(&chars, self.cursor_col);
    }

    /// Moves the cursor past the current word and the spaces after it.
    pub fn move_word_right(&mut self) {
        self.normalize();
        let chars: Vec<char> = self.lines[self.cursor_line].chars().collect();
        if self.cursor_col >= chars.len() {
            self.move_right();
            return;
        }
        self.cursor_col = word_end(&chars, self.cursor_col);
    }

    /// Rows the text takes at the given width: lines are wrapped by characters.
    pub fn visual_line_count(&self, width: usize) -> usize {
        self.lines
            .iter()
            .map(|line| wrapped_rows(line, width))
            .sum()
    }

    /// Length of a line in characters.
    fn line_len(&self, line: usize) -> usize {
        self.lines.get(line).map_or(0, |text| text.chars().count())
    }

    /// Keeps the cursor inside the existing text.
    fn normalize(&mut self) {
        if self.lines.is_empty() {
            self.lines.push(String::new());
        }
        self.cursor_line = self.cursor_line.min(self.lines.len() - 1);
        self.cursor_col = self.cursor_col.min(self.line_len(self.cursor_line));
    }

    /// Visual row of the cursor at the given width.
    fn cursor_row(&self, width: usize) -> usize {
        let width = width.max(1);
        let above: usize = self
            .lines
            .iter()
            .take(self.cursor_line)
            .map(|line| wrapped_rows(line, width))
            .sum();
        above + self.cursor_col / width
    }

    /// Line and first character of a visual row.
    fn visual_row(&self, width: usize, index: usize) -> Option<(usize, usize)> {
        let width = width.max(1);
        let mut first = 0;
        for (line, text) in self.lines.iter().enumerate() {
            let rows = wrapped_rows(text, width);
            if index < first + rows {
                return Some((line, (index - first) * width));
            }
            first += rows;
        }
        None
    }
}

/// Marker of the row under the cursor.
///
/// It has a fixed width and is drawn on every row, so the text never shifts.
pub const CURSOR: &str = "> ";

/// Style of the row under the cursor.
///
/// Only the background is set: row spans keep their own foreground, so the
/// semantic colours (missing, partial, placeholders) survive on the selection.
pub fn selected_style() -> Style {
    Style::default()
        .bg(Color::Gray)
        .add_modifier(Modifier::BOLD)
}

/// Chooser list: the row under the cursor is marked and highlighted.
pub fn picker_list<'a>(items: impl IntoIterator<Item = &'a str>) -> List<'a> {
    List::new(items)
        .highlight_symbol(CURSOR)
        .highlight_spacing(HighlightSpacing::Always)
        .highlight_style(selected_style())
}

/// Text view with a cursor; long lines are wrapped.
pub struct TextArea<'a> {
    label: Option<&'a str>,
    placeholder: Option<&'a str>,
    border: bool,
    border_color: Color,
}

impl<'a> TextArea<'a> {
    pub fn new() -> Self {
        Self {
            label: None,
            placeholder: None,
            border: true,
            border_color: Color::DarkGray,
        }
    }

    /// Border with a title.
    pub fn label(mut self, label: &'a str) -> Self {
        self.label = Some(label);
        self
    }

    /// Text shown while the area is empty.
    pub fn placeholder(mut self, placeholder: &'a str) -> Self {
        self.placeholder = Some(placeholder);
        self
    }

    pub fn with_border(mut self, border: bool) -> Self {
        self.border = border;
        self
    }

    pub fn border_color(mut self, color: Color) -> Self {
        self.border_color = color;
        self
    }

    /// Draws the area with the state that owns the cursor.
    pub fn render_stateful(self, frame: &mut Frame, area: Rect, state: &mut TextAreaState) {
        frame.render_stateful_widget(self, area, state);
    }
}

impl StatefulWidget for TextArea<'_> {
    type State = TextAreaState;

    fn render(self, area: Rect, buf: &mut Buffer, state: &mut TextAreaState) {
        if area.is_empty() {
            return;
        }
        let inner = if self.border {
            let mut block = Block::bordered().border_style(Style::default().fg(self.border_color));
            if let Some(label) = self.label {
                block = block.title(format!(" {label} "));
            }
            let inner = block.inner(area);
            block.render(area, buf);
            inner
        } else {
            area
        };
        if inner.is_empty() {
            return;
        }
        state.normalize();
        let width = inner.width as usize;
        let empty = state.lines.iter().all(String::is_empty);
        if empty && let Some(placeholder) = self.placeholder {
            buf.set_stringn(
                inner.x,
                inner.y,
                placeholder,
                width,
                Style::default().fg(Color::DarkGray),
            );
        }

        let cursor_row = state.cursor_row(width);
        let height = inner.height as usize;
        let first = cursor_row.saturating_sub(height.saturating_sub(1));
        let cursor_style = Style::default().add_modifier(Modifier::REVERSED);
        for index in first..first + height {
            let y = inner.y + (index - first) as u16;
            if y >= inner.bottom() {
                break;
            }
            let Some((line, start)) = state.visual_row(width, index) else {
                break;
            };
            for (offset, ch) in state.lines[line]
                .chars()
                .skip(start)
                .take(width)
                .enumerate()
            {
                let x = inner.x + offset as u16;
                buf[(x, y)].set_char(ch).set_style(Style::default());
            }
            if state.focused && index == cursor_row {
                let x = inner.x + (state.cursor_col % width.max(1)) as u16;
                if x < inner.right() {
                    buf[(x, y)].set_style(cursor_style);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_inserts_and_deletes_at_the_cursor() {
        let mut input = InputState::new("abc");
        input.move_home();
        input.insert_char('X');
        assert_eq!(input.text(), "Xabc");
        assert_eq!(input.cursor_pos, 1);
        input.delete_char_backward();
        assert_eq!(input.text(), "abc");
        input.delete_char_forward();
        assert_eq!(input.text(), "bc");
    }

    #[test]
    fn input_words_are_moved_over_and_deleted() {
        let mut input = InputState::new("one two three");
        input.move_word_left();
        assert_eq!(input.cursor_pos, 8);
        input.delete_word_backward();
        // The word before the cursor and its trailing space go away.
        assert_eq!(input.text(), "one three");
        assert_eq!(input.cursor_pos, 4);
        input.move_home();
        input.move_word_right();
        assert_eq!(input.cursor_pos, 4);
    }

    #[test]
    fn text_area_splits_and_joins_lines() {
        let mut state = TextAreaState::new("ab");
        state.insert_newline();
        state.insert_char('c');
        assert_eq!(state.lines, vec!["ab".to_string(), "c".to_string()]);
        assert_eq!((state.cursor_line, state.cursor_col), (1, 1));
        state.delete_char_backward();
        state.delete_char_backward();
        assert_eq!(state.lines, vec!["ab".to_string()]);
        assert_eq!((state.cursor_line, state.cursor_col), (0, 2));
    }

    #[test]
    fn text_area_moves_between_lines() {
        let mut state = TextAreaState::new("long line\nab\nc");
        state.move_to_end();
        assert_eq!((state.cursor_line, state.cursor_col), (2, 1));
        state.move_up();
        assert_eq!((state.cursor_line, state.cursor_col), (1, 1));
        state.move_up();
        assert_eq!((state.cursor_line, state.cursor_col), (0, 1));
        state.move_page_down();
        assert_eq!((state.cursor_line, state.cursor_col), (2, 1));
    }

    #[test]
    fn cursor_row_counts_wrapping() {
        let mut state = TextAreaState::new("abcdef");
        state.cursor_col = 5;
        assert_eq!(state.cursor_row(2), 2);
        state.cursor_col = 6;
        assert_eq!(state.cursor_row(2), 3);
    }
}
