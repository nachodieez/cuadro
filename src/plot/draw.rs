//! Drawing in text cells: eighth blocks for bars, Braille for dots, and text that never
//! runs past the area it was given.

use crate::theme::Theme;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Style};

/// A bar's top cell, by how many eighths of the cell it fills (1 to 8).
pub const EIGHTHS: [&str; 8] = ["▁", "▂", "▃", "▄", "▅", "▆", "▇", "█"];

/// A bar lying on its side, by how many eighths of the cell it fills (1 to 8).
pub const LEFT_EIGHTHS: [&str; 8] = ["▏", "▎", "▍", "▌", "▋", "▊", "▉", "█"];

/// A bar lying on its side, `eighths` eighths of a cell long: full blocks and a
/// partial end.
pub fn side_bar(eighths: usize) -> String {
    let mut bar = LEFT_EIGHTHS[7].repeat(eighths / 8);
    if eighths % 8 > 0 {
        bar.push_str(LEFT_EIGHTHS[eighths % 8 - 1]);
    }
    bar
}

/// What a bar `eighths` eighths tall shows in the cell `row` rows above its foot.
pub fn bar_cell(eighths: usize, row: usize) -> Option<&'static str> {
    let full = eighths / 8;
    match row {
        r if r < full => Some(EIGHTHS[7]),
        r if r == full && eighths % 8 > 0 => Some(EIGHTHS[eighths % 8 - 1]),
        _ => None,
    }
}

/// The bit of the dot at `(dx, dy)` of a Braille cell, two dots wide and four tall.
pub fn dot_bit(dx: u32, dy: u32) -> u8 {
    const BITS: [[u8; 4]; 2] = [[0x01, 0x02, 0x04, 0x40], [0x08, 0x10, 0x20, 0x80]];
    BITS[(dx & 1) as usize][(dy & 3) as usize]
}

/// The Braille character with these dots.
pub fn braille(bits: u8) -> char {
    char::from_u32(0x2800 + bits as u32).unwrap_or(' ')
}

/// Write `text` from `(x, y)`, cut at the right edge of `area`; nothing outside it.
/// Returns the column after the last cell written.
pub fn put(buf: &mut Buffer, area: Rect, x: u16, y: u16, text: &str, style: Style) -> u16 {
    if y < area.y || y >= area.bottom() || x >= area.right() {
        return x;
    }
    let mut x = x.max(area.x);
    for ch in text.chars() {
        if x >= area.right() {
            break;
        }
        if let Some(cell) = buf.cell_mut((x, y)) {
            cell.set_char(ch).set_style(style);
        }
        x += 1;
    }
    x
}

/// Set one cell inside `area`.
pub fn set(buf: &mut Buffer, area: Rect, x: u16, y: u16, symbol: &str, style: Style) {
    if area.contains((x, y).into()) {
        if let Some(cell) = buf.cell_mut((x, y)) {
            cell.set_symbol(symbol).set_style(style);
        }
    }
}

/// Text width in cells (every character used here is one cell wide).
pub fn width(text: &str) -> u16 {
    text.chars().count() as u16
}

/// `a` mixed with `b`, `t` of the way to `b`. Themes without true colours get `a` or `b`.
pub fn mix(a: Color, b: Color, t: f64) -> Color {
    match (a, b) {
        (Color::Rgb(ar, ag, ab), Color::Rgb(br, bg, bb)) => {
            let m = |x: u8, y: u8| (x as f64 + (y as f64 - x as f64) * t).round() as u8;
            Color::Rgb(m(ar, br), m(ag, bg), m(ab, bb))
        }
        _ if t < 0.5 => a,
        _ => b,
    }
}

/// Colours for cells of dots, from one point to the most crowded cell.
pub fn density_ramp(theme: &Theme) -> [Color; 4] {
    [
        mix(theme.info, theme.bg, 0.45),
        theme.info,
        mix(theme.info, theme.warn, 0.5),
        theme.warn,
    ]
}

/// The relative luminance of a colour (WCAG), from 0 for black to 1 for white.
pub fn luminance(c: Color) -> f64 {
    let Color::Rgb(r, g, b) = c else {
        return 0.5;
    };
    let lin = |v: u8| {
        let v = v as f64 / 255.0;
        if v <= 0.03928 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
}

/// The contrast of two colours (WCAG), from 1 to 21.
pub fn contrast(a: Color, b: Color) -> f64 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// The shades of a grid, from a little to the most: the background mixed with the
/// theme's info colour at rising strengths, so their luminance moves one way (darker for
/// more on a light background, brighter on a dark one). The strongest is the strongest
/// mix on which the text still reads at 4.5:1; the others are a quarter, a half and
/// three quarters of it.
pub fn shade_ramp(theme: &Theme) -> [Color; 4] {
    let strongest = (0..=100)
        .map(|i| i as f64 / 100.0)
        .take_while(|&t| contrast(theme.fg, mix(theme.bg, theme.info, t)) >= 4.5)
        .last()
        .unwrap_or(0.0);
    [1.0, 2.0, 3.0, 4.0].map(|k| mix(theme.bg, theme.info, strongest * k / 4.0))
}

/// The step of the ramp for a cell holding `count` points when the fullest holds `max`.
pub fn density_level(count: u32, max: u32) -> usize {
    if count <= 1 || max <= 1 {
        return 0;
    }
    let f = (count as f64).ln() / (max as f64).ln();
    (1.0 + f * 2.0).round().clamp(1.0, 3.0) as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shades_of_a_grid_move_one_way_and_keep_the_numbers_readable() {
        for theme in crate::theme::list_themes() {
            let ramp = shade_ramp(theme);
            let lum: Vec<f64> = std::iter::once(theme.bg)
                .chain(ramp)
                .map(luminance)
                .collect();
            let up = lum[1] > lum[0];
            for w in lum.windows(2) {
                // One way, and each step a visible one.
                assert_eq!(w[1] > w[0], up, "{}: {lum:?}", theme.name);
                assert!((w[1] - w[0]).abs() > 0.002, "{}: {lum:?}", theme.name);
            }
            for shade in ramp {
                let c = contrast(theme.fg, shade);
                assert!(c >= 4.5, "{}: {c}", theme.name);
            }
            // Darker for more on a light background, brighter on a dark one.
            assert_eq!(up, luminance(theme.bg) < 0.5, "{}", theme.name);
        }
        // Catppuccin Mocha and Latte, as the dark and the light appearance show them.
        let mocha = crate::theme::list_themes()
            .iter()
            .find(|t| t.name == "mocha")
            .unwrap();
        let lum = |c: Color| match c {
            Color::Rgb(r, g, b) => {
                (0.2126 * r as f64 + 0.7152 * g as f64 + 0.0722 * b as f64).round() as u8
            }
            _ => 0,
        };
        assert_eq!(shade_ramp(mocha).map(lum), [46, 61, 76, 92]);
        let latte = crate::theme::list_themes()
            .iter()
            .find(|t| t.name == "latte")
            .unwrap();
        assert_eq!(shade_ramp(latte).map(lum), [229, 217, 205, 194]);
    }

    #[test]
    fn bars_are_full_blocks_under_a_partial_top() {
        // 19 eighths: two full cells and a cell three eighths full.
        assert_eq!(bar_cell(19, 0), Some("█"));
        assert_eq!(bar_cell(19, 1), Some("█"));
        assert_eq!(bar_cell(19, 2), Some("▃"));
        assert_eq!(bar_cell(19, 3), None);
        assert_eq!(bar_cell(8, 0), Some("█"));
        assert_eq!(bar_cell(8, 1), None);
        assert_eq!(bar_cell(1, 0), Some("▁"));
        assert_eq!(bar_cell(0, 0), None);
        // On its side: 19 eighths are two full cells and three eighths of a third.
        assert_eq!(side_bar(19), "██▍");
        assert_eq!(side_bar(8), "█");
        assert_eq!(side_bar(1), "▏");
        assert_eq!(side_bar(0), "");
    }

    #[test]
    fn braille_dots_are_placed_by_column_and_row() {
        assert_eq!(braille(0), '⠀');
        assert_eq!(braille(dot_bit(0, 0)), '⠁');
        assert_eq!(braille(dot_bit(1, 3)), '⢀');
        assert_eq!(braille(dot_bit(0, 3) | dot_bit(1, 3)), '⣀');
        let all = (0..2)
            .flat_map(|x| (0..4).map(move |y| dot_bit(x, y)))
            .fold(0, |a, b| a | b);
        assert_eq!(braille(all), '⣿');
    }

    #[test]
    fn text_stops_at_the_edge_of_its_area() {
        let area = Rect::new(2, 1, 5, 2);
        let mut buf = Buffer::empty(Rect::new(0, 0, 10, 4));
        let end = put(&mut buf, area, 4, 1, "abcdef", Style::default());
        assert_eq!(end, 7);
        assert_eq!(buf[(6, 1)].symbol(), "c");
        assert_eq!(buf[(7, 1)].symbol(), " ");
        put(&mut buf, area, 0, 3, "zz", Style::default());
        assert_eq!(buf[(0, 3)].symbol(), " ", "below the area");
    }

    #[test]
    fn density_climbs_with_the_count() {
        assert_eq!(density_level(1, 50), 0);
        assert_eq!(density_level(50, 50), 3);
        assert!(density_level(3, 50) <= density_level(20, 50));
        assert_eq!(density_level(5, 1), 0);
    }
}
