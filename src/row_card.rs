//! The row card: the row under the cursor as a vertical list of column and value.
//!
//! A wide result does not fit the screen, so reading one row means scrolling sideways.
//! The card shows every field of the row at once, in a panel at the right of the table
//! (or as a popup when the pane is narrow), and follows the cursor.
//!
//! The card owns its state, keys and drawing. `App` holds it while it is open and acts
//! on the [`Outcome`] of a key.

use crate::app::ColumnLayout;
use crate::theme::Theme;
use crossterm::event::{KeyCode, KeyEvent};
use ratatui::{
    layout::{Position, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Borders, Clear, Paragraph},
    Frame,
};

/// A pane narrower than this has no room for the card beside the table: it is drawn
/// over the table, as a popup, while it has the focus.
pub const SIDE_MIN_WIDTH: u16 = 90;
/// The widest the column of field names gets.
const MAX_NAME_WIDTH: usize = 28;
/// Fields the wheel moves.
const WHEEL_FIELDS: isize = 3;

/// What a key asks of the caller. A `usize` is the column of the field under the cursor.
#[derive(Debug, PartialEq)]
pub enum Outcome {
    Stay,
    /// Close the card.
    Close,
    /// Give the keys back to the table; the card stays and follows the cursor.
    Leave,
    /// Put the table's cursor on this column.
    GoTo(usize),
    /// Open the whole value of this field in the value viewer.
    OpenValue(usize),
    /// Copy the value of this field.
    Copy(usize),
}

#[derive(Default)]
pub struct RowCard {
    pub query: String,
    pub searching: bool,
    /// The field under the cursor, as an index into `fields`.
    cursor: usize,
    scroll: usize,
    /// The columns listed, after narrowing with `/`: the ones that are drawn in the
    /// table, in that order, then the hidden ones. Set while drawing.
    fields: Vec<usize>,
    page: usize,
    /// Where the card and its fields were drawn, for the mouse.
    pub area: Rect,
    list: Rect,
    /// Drawn over the table, not beside it.
    pub popup: bool,
}

impl RowCard {
    /// The column of the field under the cursor.
    pub fn current(&self) -> Option<usize> {
        self.fields.get(self.cursor).copied()
    }

    fn move_by(&mut self, fields: isize) {
        let last = self.fields.len().saturating_sub(1);
        self.cursor = self.cursor.saturating_add_signed(fields).min(last);
    }

    pub fn is_typing(&self) -> bool {
        self.searching
    }

    pub fn handle_key(&mut self, key: &KeyEvent) -> Outcome {
        if self.searching {
            match key.code {
                KeyCode::Esc => {
                    self.searching = false;
                    self.query.clear();
                    self.cursor = 0;
                }
                KeyCode::Enter => self.searching = false,
                KeyCode::Down => self.move_by(1),
                KeyCode::Up => self.move_by(-1),
                KeyCode::Backspace => {
                    self.query.pop();
                    self.cursor = 0;
                }
                KeyCode::Char(c) => {
                    self.query.push(c);
                    self.cursor = 0;
                }
                _ => {}
            }
            return Outcome::Stay;
        }
        let page = self.page.max(1) as isize;
        let current = self.current();
        let on = |outcome: fn(usize) -> Outcome| current.map_or(Outcome::Stay, outcome);
        match key.code {
            KeyCode::Char('j') | KeyCode::Down => self.move_by(1),
            KeyCode::Char('k') | KeyCode::Up => self.move_by(-1),
            KeyCode::PageDown => self.move_by(page),
            KeyCode::PageUp => self.move_by(-page),
            KeyCode::Char('g') | KeyCode::Home => self.cursor = 0,
            KeyCode::Char('G') | KeyCode::End => self.move_by(isize::MAX),
            KeyCode::Char('/') => self.searching = true,
            KeyCode::Enter => return on(Outcome::GoTo),
            KeyCode::Char('l') | KeyCode::Right | KeyCode::Char(' ') => {
                return on(Outcome::OpenValue)
            }
            KeyCode::Char('y') => return on(Outcome::Copy),
            // Esc first undoes the narrowing, then gives the keys back to the table.
            // q does what Esc does.
            KeyCode::Esc | KeyCode::Char('q') if !self.query.is_empty() => {
                self.query.clear();
                self.cursor = 0;
            }
            KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char('h') | KeyCode::Left => {
                return Outcome::Leave
            }
            KeyCode::Char('K') => return Outcome::Close,
            _ => {}
        }
        Outcome::Stay
    }

    /// Whether `(x, y)` is on the card, and on which field: `Some(None)` is the card
    /// outside its fields.
    pub fn hit(&self, x: u16, y: u16) -> Option<Option<usize>> {
        let at = Position::new(x, y);
        if !self.area.contains(at) {
            return None;
        }
        if !self.list.contains(at) {
            return Some(None);
        }
        let field = self.scroll + (y - self.list.y) as usize;
        Some((field < self.fields.len()).then_some(field))
    }

    /// Put the cursor on a field, as a click does.
    pub fn select(&mut self, field: usize) {
        self.cursor = field.min(self.fields.len().saturating_sub(1));
    }

    /// One notch of the wheel over the card.
    pub fn wheel(&mut self, down: bool) {
        self.move_by(if down { WHEEL_FIELDS } else { -WHEEL_FIELDS });
    }

    /// Draw the card in `area`. `values` holds the row's value per column (`None` is
    /// NULL), `table_column` the table's cursor column: without the focus, the card
    /// keeps its cursor on that field, so the two move together.
    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        frame: &mut Frame,
        theme: &Theme,
        area: Rect,
        focused: bool,
        title: String,
        headers: &[String],
        layout: &ColumnLayout,
        values: &[Option<String>],
        table_column: Option<usize>,
    ) {
        let query = self.query.to_lowercase();
        let hidden =
            (0..headers.len()).filter(|c| layout.hidden.contains(c) && !layout.folded.contains(c));
        self.fields = layout
            .display()
            .iter()
            .copied()
            .chain(hidden)
            .filter(|&c| query.is_empty() || headers[c].to_lowercase().contains(&query))
            .collect();
        if !focused {
            if let Some(at) = table_column.and_then(|c| self.fields.iter().position(|f| *f == c)) {
                self.cursor = at;
            }
        }
        self.cursor = self.cursor.min(self.fields.len().saturating_sub(1));

        // Borders, and one line of keys at the bottom.
        self.area = area;
        self.page = area.height.saturating_sub(3).max(1) as usize;
        self.list = Rect {
            x: area.x + 1,
            y: area.y + 1,
            width: area.width.saturating_sub(2),
            height: area.height.saturating_sub(3),
        };
        if self.cursor < self.scroll {
            self.scroll = self.cursor;
        } else if self.cursor >= self.scroll + self.page {
            self.scroll = self.cursor + 1 - self.page;
        }

        frame.render_widget(Clear, area);
        let border = if focused {
            theme.info
        } else {
            theme.border_idle
        };
        let narrowed = if self.query.is_empty() {
            String::new()
        } else {
            format!(" · {} of {} fields", self.fields.len(), headers.len())
        };
        let block = Block::default()
            .title(format!(" {title}{narrowed} "))
            .title_style(Style::default().fg(theme.info).add_modifier(Modifier::BOLD))
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(border))
            .style(Style::default().bg(theme.bg).fg(theme.fg));
        frame.render_widget(block, area);

        let width = self.list.width as usize;
        let name_width = self
            .fields
            .iter()
            .map(|&c| headers[c].chars().count())
            .max()
            .unwrap_or(0)
            .min(MAX_NAME_WIDTH)
            .min(width / 2);
        let value_width = width.saturating_sub(name_width + 2);
        let lines: Vec<Line> = self
            .fields
            .iter()
            .enumerate()
            .skip(self.scroll)
            .take(self.page)
            .map(|(i, &col)| {
                let name: String = headers[col].chars().take(name_width).collect();
                let name_style = if layout.hidden.contains(&col) {
                    Style::default().fg(theme.fg_muted)
                } else {
                    Style::default().fg(theme.info)
                };
                let mut spans = vec![Span::styled(format!("{name:<name_width$}  "), name_style)];
                match values.get(col).and_then(|v| v.as_deref()) {
                    None => spans.push(Span::styled("∅", Style::default().fg(theme.fg_muted))),
                    // A map reads as pairs here too; the value viewer has every key.
                    Some(text) => match crate::maps::cell_line(text, value_width, theme) {
                        Some(pairs) => spans.extend(pairs.spans),
                        None => spans.push(Span::raw(one_line(text, value_width))),
                    },
                }
                let line = Line::from(spans);
                if i == self.cursor {
                    line.style(Style::default().bg(theme.bg_sel))
                } else {
                    line
                }
            })
            .collect();
        frame.render_widget(Paragraph::new(lines), self.list);

        // State only: the keys are in the key bar below.
        let hint = if self.searching {
            format!(" / {}_ ", self.query)
        } else if !self.query.is_empty() {
            format!(" /{} ", self.query)
        } else if focused {
            String::new()
        } else {
            " K closes the card ".to_string()
        };
        let hint_area = Rect {
            x: area.x + 1,
            y: area.y + area.height.saturating_sub(2),
            width: area.width.saturating_sub(2),
            height: 1,
        };
        frame.render_widget(
            Paragraph::new(hint).style(Style::default().fg(theme.fg_dim).bg(theme.bg)),
            hint_area,
        );
    }
}

/// A value on one line of `width` cells: line breaks become spaces, and a value that is
/// longer ends in `…` (the value viewer shows the rest).
fn one_line(text: &str, width: usize) -> String {
    let flat = text.replace(['\n', '\r', '\t'], " ");
    if flat.chars().count() <= width {
        return flat;
    }
    let mut cut: String = flat.chars().take(width.saturating_sub(1)).collect();
    cut.push('…');
    cut
}

/// Where the card goes in a table area of this size: beside the table when there is
/// room, else `None` (it is then drawn over the table while it has the focus).
pub fn side_split(area: Rect) -> Option<(Rect, Rect)> {
    if area.width < SIDE_MIN_WIDTH {
        return None;
    }
    let card = (area.width * 35 / 100).clamp(30, 60);
    let table = Rect {
        width: area.width - card,
        ..area
    };
    let card = Rect {
        x: area.x + table.width,
        width: card,
        ..area
    };
    Some((table, card))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::KeyModifiers;
    use ratatui::{backend::TestBackend, Terminal};

    fn key(card: &mut RowCard, code: KeyCode) -> Outcome {
        card.handle_key(&KeyEvent::new(code, KeyModifiers::NONE))
    }

    fn headers() -> Vec<String> {
        ["id", "plan", "count", "attrs"].map(String::from).to_vec()
    }

    fn draw(
        card: &mut RowCard,
        layout: &ColumnLayout,
        focused: bool,
        table_column: usize,
    ) -> String {
        let values = vec![
            Some("7".to_string()),
            Some("pro".to_string()),
            None,
            Some("a long value ".repeat(20)),
        ];
        let mut terminal = Terminal::new(TestBackend::new(50, 12)).unwrap();
        terminal
            .draw(|frame| {
                let area = frame.area();
                card.render(
                    frame,
                    crate::theme::default_theme(),
                    area,
                    focused,
                    "Row 3/100".to_string(),
                    &headers(),
                    layout,
                    &values,
                    Some(table_column),
                );
            })
            .unwrap();
        let buffer = terminal.backend().buffer();
        (0..buffer.area.height)
            .map(|y| {
                (0..buffer.area.width)
                    .map(|x| buffer.cell(Position::new(x, y)).unwrap().symbol())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn layout() -> ColumnLayout {
        let mut layout = ColumnLayout::default();
        layout.rebuild(4);
        layout
    }

    #[test]
    fn the_card_lists_every_field_with_its_value_on_one_line() {
        let mut card = RowCard::default();
        let screen = draw(&mut card, &layout(), true, 0);
        assert!(screen.contains("Row 3/100"), "{screen}");
        assert!(screen.contains("id     7"), "{screen}");
        assert!(screen.contains("plan   pro"), "{screen}");
        assert!(screen.contains("count  ∅"), "{screen}");
        // The long value is cut to the line, with the mark.
        let attrs = screen.lines().find(|l| l.contains("attrs")).unwrap();
        assert!(attrs.contains("a long value a long"), "{attrs}");
        assert!(attrs.contains('…'), "{attrs}");
    }

    #[test]
    fn hidden_columns_come_last_and_pinned_ones_first() {
        let mut layout = layout();
        layout.hidden.insert(0);
        layout.pinned.push(2);
        layout.rebuild(4);
        let mut card = RowCard::default();
        draw(&mut card, &layout, true, 0);
        assert_eq!(card.fields, [2, 1, 3, 0]);
    }

    #[test]
    fn without_the_focus_the_card_follows_the_table_cursor() {
        let mut card = RowCard::default();
        draw(&mut card, &layout(), false, 2);
        assert_eq!(card.current(), Some(2));
        draw(&mut card, &layout(), false, 1);
        assert_eq!(card.current(), Some(1));
        // With the focus it keeps its own.
        key(&mut card, KeyCode::Char('G'));
        draw(&mut card, &layout(), true, 0);
        assert_eq!(card.current(), Some(3));
    }

    #[test]
    fn keys_move_narrow_and_ask_for_the_field_under_the_cursor() {
        let mut card = RowCard::default();
        draw(&mut card, &layout(), true, 0);
        key(&mut card, KeyCode::Char('j'));
        assert_eq!(key(&mut card, KeyCode::Enter), Outcome::GoTo(1));
        assert_eq!(key(&mut card, KeyCode::Char('l')), Outcome::OpenValue(1));
        assert_eq!(key(&mut card, KeyCode::Char('y')), Outcome::Copy(1));
        // `/` narrows by name, any case.
        key(&mut card, KeyCode::Char('/'));
        assert!(card.is_typing());
        for c in "ATT".chars() {
            key(&mut card, KeyCode::Char(c));
        }
        let screen = draw(&mut card, &layout(), true, 0);
        assert!(screen.contains("1 of 4 fields"), "{screen}");
        assert_eq!(card.current(), Some(3));
        key(&mut card, KeyCode::Enter);
        assert!(!card.is_typing());
        // Esc undoes the narrowing, then leaves; K closes.
        assert_eq!(key(&mut card, KeyCode::Esc), Outcome::Stay);
        assert!(card.query.is_empty());
        assert_eq!(key(&mut card, KeyCode::Esc), Outcome::Leave);
        // q does the same, step by step.
        key(&mut card, KeyCode::Char('/'));
        key(&mut card, KeyCode::Char('a'));
        key(&mut card, KeyCode::Enter);
        assert_eq!(key(&mut card, KeyCode::Char('q')), Outcome::Stay);
        assert!(card.query.is_empty());
        assert_eq!(key(&mut card, KeyCode::Char('q')), Outcome::Leave);
        assert_eq!(key(&mut card, KeyCode::Char('K')), Outcome::Close);
    }

    #[test]
    fn a_click_is_resolved_to_the_field_under_it() {
        let mut card = RowCard::default();
        draw(&mut card, &layout(), true, 0);
        assert_eq!(card.hit(card.list.x + 1, card.list.y + 2), Some(Some(2)));
        // On the card, below its last field.
        assert_eq!(card.hit(card.list.x + 1, card.list.y + 6), Some(None));
        assert_eq!(card.hit(card.area.x, card.area.y), Some(None));
        // The card fills this test screen, so only a point past it is outside.
        assert_eq!(card.hit(60, 3), None);
    }

    #[test]
    fn the_card_goes_beside_the_table_only_in_a_wide_pane() {
        assert_eq!(side_split(Rect::new(0, 0, 89, 20)), None);
        let (table, card) = side_split(Rect::new(0, 0, 200, 20)).unwrap();
        assert_eq!((table.width, card.x, card.width), (140, 140, 60));
        let (table, card) = side_split(Rect::new(0, 0, 90, 20)).unwrap();
        assert_eq!((table.width, card.width), (59, 31));
    }
}
