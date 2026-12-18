//! A chart leaving the pane: `Y` copies it as text as it is drawn, `M` the numbers
//! behind it as a Markdown table, in the style of `clipboard::markdown_table`.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

/// A Markdown table: the names on top, the columns marked `right` aligned to the
/// right. A `|` inside a cell is escaped and a line break becomes a space, so every
/// cell stays in its column.
pub fn markdown(header: &[String], right: &[bool], rows: &[Vec<String>]) -> String {
    let clean = |s: &str| s.replace(['\n', '\r', '\t'], " ").replace('|', "\\|");
    let line = |cells: &[String]| {
        let cells: Vec<String> = cells.iter().map(|c| clean(c)).collect();
        format!("| {} |", cells.join(" | "))
    };
    let rule: Vec<&str> = (0..header.len())
        .map(|i| match right.get(i) {
            Some(true) => "---:",
            _ => "---",
        })
        .collect();
    let mut out = vec![line(header), format!("| {} |", rule.join(" | "))];
    out.extend(rows.iter().map(|r| line(r)));
    out.join("\n")
}

/// A chart drawn into `area` of `buf` as text: the title from its top border, then
/// every line inside the border, without the border, the spaces at the ends of lines
/// and the empty lines at the bottom.
pub fn chart_text(buf: &Buffer, area: Rect) -> String {
    if area.width < 3 || area.height < 3 {
        return String::new();
    }
    let row = |y: u16, from: u16, to: u16| -> String {
        (from..to).map(|x| buf[(x, y)].symbol()).collect::<String>()
    };
    let border = row(area.y, area.x, area.right());
    let title = border
        .trim_matches(|c: char| "╭╮─ ".contains(c))
        .to_string();
    let mut lines = vec![title];
    for y in area.y + 1..area.bottom() - 1 {
        lines.push(row(y, area.x + 1, area.right() - 1).trim_end().to_string());
    }
    while lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::style::Style;
    use ratatui::widgets::{Block, BorderType, Borders, Widget};

    #[test]
    fn a_markdown_table_escapes_and_aligns() {
        let text = markdown(
            &["status".into(), "rows".into()],
            &[false, true],
            &[
                vec!["a|b".into(), "1,200".into()],
                vec!["two\nlines".into(), "3".into()],
            ],
        );
        assert_eq!(
            text,
            "| status | rows |\n| --- | ---: |\n| a\\|b | 1,200 |\n| two lines | 3 |"
        );
    }

    #[test]
    fn chart_text_is_the_title_and_the_inside() {
        let area = Rect::new(1, 1, 12, 5);
        let mut buf = Buffer::empty(Rect::new(0, 0, 14, 7));
        Block::default()
            .title(" amount ")
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .render(area, &mut buf);
        buf.set_string(2, 2, "█▄ 12", Style::default());
        buf.set_string(2, 3, "sum", Style::default());
        assert_eq!(chart_text(&buf, area), "amount\n█▄ 12\nsum");
    }
}
