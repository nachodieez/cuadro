//! The motions of a plain value, as Vim's: the value is a list of characters and the
//! cursor an index into it. A character is what the eye sees as one (a grapheme): an
//! accent written as two code points, or an emoji made of several, is one character.
//! Each one is kept as a stand-in `char` for the motions (its first, or `\n` for a line
//! break), where it starts in the value, and how many cells it takes on screen (CJK and
//! emoji take two).
//!
//! The value is drawn wrapped by cells, and a wrapped line counts as a line for `j`,
//! `k`, `gg`, `G` and the scrolling keys. A line break in the value ends a line as in
//! Vim: `0`, `^`, `$`, `h`, `l` and `f` stay inside it. An *item* is a run of
//! characters that are not separators (blanks, `|` `,` `;` `=`, brackets and quotes),
//! for `w`, `b`, `e`, `ge`, `y` and the position line: on `12|7|305` the items are 12, 7
//! and 305, and `6.34`, `-3`, `ord_12` and `2025-03-01` are one item each. A *word*
//! (`W`, `B`, `E`, `gE`) is a run of anything but blanks.

use ratatui::text::Span;
use unicode_segmentation::UnicodeSegmentation;

/// What ends an item: blanks, `|` `,` `;` `=`, brackets and quotes.
pub fn is_separator(c: char) -> bool {
    c.is_whitespace()
        || matches!(
            c,
            '|' | ','
                | ';'
                | '='
                | '['
                | ']'
                | '('
                | ')'
                | '{'
                | '}'
                | '<'
                | '>'
                | '"'
                | '\''
                | '`'
        )
}

/// What a word motion stops at.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Class {
    /// A run of characters that are not separators.
    Item,
    /// A run of characters that are not blank.
    Word,
}

impl Class {
    pub fn holds(self, c: char) -> bool {
        match self {
            Class::Item => !is_separator(c),
            Class::Word => !c.is_whitespace(),
        }
    }
}

/// The characters of `value`: for each its stand-in `char`, where it starts (in bytes,
/// with the end of the value last) and the cells it takes. A line break takes none; a
/// tab or another control character is drawn as one space, and so is a character that
/// would take no cell (a zero-width space), so the cursor can always be seen on it.
pub fn units(value: &str) -> (Vec<char>, Vec<usize>, Vec<usize>) {
    let mut reps = Vec::new();
    let mut starts = Vec::new();
    let mut cells = Vec::new();
    for (at, g) in value.grapheme_indices(true) {
        let rep = if g.contains('\n') {
            '\n'
        } else {
            g.chars().next().unwrap_or(' ')
        };
        reps.push(rep);
        starts.push(at);
        cells.push(if rep == '\n' {
            0
        } else {
            Span::raw(shown(g)).width()
        });
    }
    starts.push(value.len());
    (reps, starts, cells)
}

/// How a character is drawn: itself, or one space for a control character or one that
/// takes no cell.
pub fn shown(g: &str) -> &str {
    if g.contains(char::is_control) || Span::raw(g).width() == 0 {
        " "
    } else {
        g
    }
}

/// The wrapped lines of `text` in a list `width` cells wide, as `(first character,
/// characters)`; `cells` is the width of each character. A line break starts a new line
/// and is in neither; an empty line has no characters. A character wider than the list
/// gets a line of its own.
pub fn segments(text: &[char], cells: &[usize], width: usize) -> Vec<(usize, usize)> {
    let width = width.max(1);
    let mut out = Vec::new();
    let mut start = 0;
    loop {
        let end = text[start..]
            .iter()
            .position(|&c| c == '\n')
            .map_or(text.len(), |i| start + i);
        if end == start {
            out.push((start, 0));
        }
        let mut at = start;
        while at < end {
            let (mut len, mut used) = (0, 0);
            while at + len < end && (len == 0 || used + cells[at + len] <= width) {
                used += cells[at + len];
                len += 1;
            }
            out.push((at, len));
            at += len;
        }
        if end >= text.len() {
            return out;
        }
        start = end + 1;
    }
}

/// The wrapped line that holds `pos`.
pub fn line_of(segments: &[(usize, usize)], pos: usize) -> usize {
    segments
        .partition_point(|&(start, _)| start <= pos)
        .saturating_sub(1)
}

/// The character on wrapped line `line` that covers cell `want` of it, or the last one
/// when the line is shorter.
pub fn at_column(segments: &[(usize, usize)], cells: &[usize], line: usize, want: usize) -> usize {
    let Some(&(start, len)) = segments.get(line) else {
        return 0;
    };
    let mut col = 0;
    for (i, &width) in cells.iter().enumerate().skip(start).take(len) {
        col += width;
        if col > want {
            return i;
        }
    }
    (start + len).saturating_sub(1).max(start)
}

/// The cell of its wrapped line where `pos` starts.
pub fn column_of(segments: &[(usize, usize)], cells: &[usize], pos: usize) -> usize {
    let start = segments[line_of(segments, pos)].0;
    cells[start.min(pos)..pos.min(cells.len())].iter().sum()
}

/// Whether `pos` is an empty line: `w`, `b` and `ge` stop there, as in Vim.
fn is_empty_line(text: &[char], pos: usize) -> bool {
    (pos == text.len() || text[pos] == '\n') && (pos == 0 || text[pos - 1] == '\n')
}

/// The first character of the line (between line breaks) that holds `pos`.
pub fn line_start(text: &[char], pos: usize) -> usize {
    text[..pos.min(text.len())]
        .iter()
        .rposition(|&c| c == '\n')
        .map_or(0, |i| i + 1)
}

/// Where the line that holds `pos` ends: its line break, or the end of the text.
pub fn line_end(text: &[char], pos: usize) -> usize {
    let pos = pos.min(text.len());
    text[pos..]
        .iter()
        .position(|&c| c == '\n')
        .map_or(text.len(), |i| pos + i)
}

/// The last character of the line that holds `pos` (its start when it is empty).
pub fn line_last(text: &[char], pos: usize) -> usize {
    line_end(text, pos)
        .saturating_sub(1)
        .max(line_start(text, pos))
}

/// The last place the cursor can be.
pub fn last(text: &[char]) -> usize {
    match text.last() {
        None => 0,
        Some('\n') => text.len(),
        Some(_) => text.len() - 1,
    }
}

/// `^`: the first character of the line that is not blank.
pub fn first_non_blank(text: &[char], pos: usize) -> usize {
    let (start, end) = (line_start(text, pos), line_end(text, pos));
    (start..end)
        .find(|&i| !text[i].is_whitespace())
        .unwrap_or_else(|| line_last(text, pos))
}

/// `g_`: the last character of the line that is not blank.
pub fn last_non_blank(text: &[char], pos: usize) -> usize {
    let (start, end) = (line_start(text, pos), line_end(text, pos));
    (start..end)
        .rev()
        .find(|&i| !text[i].is_whitespace())
        .unwrap_or_else(|| line_last(text, pos))
}

/// The start of the line `lines` line breaks after the one that holds `pos`, or of the
/// last line.
pub fn line_below(text: &[char], pos: usize, lines: usize) -> usize {
    let mut at = line_start(text, pos);
    for _ in 0..lines {
        let end = line_end(text, at);
        if end >= text.len() {
            break;
        }
        at = end + 1;
    }
    at
}

/// `w` / `W`: the start of the next item or word; an empty line on the
/// way; the last character when there is none.
pub fn next_start(text: &[char], pos: usize, class: Class) -> usize {
    let mut i = pos;
    while i < text.len() && class.holds(text[i]) {
        i += 1;
    }
    while i < text.len() && !class.holds(text[i]) {
        if i > pos && is_empty_line(text, i) {
            return i;
        }
        i += 1;
    }
    if i >= text.len() {
        last(text)
    } else {
        i
    }
}

/// `b` / `B`: the start of this item or word, or of the one before, or an empty line
/// on the way; the start of the text when there is none.
pub fn prev_start(text: &[char], pos: usize, class: Class) -> usize {
    let mut i = pos.min(text.len());
    while i > 0 && !class.holds(text[i - 1]) {
        i -= 1;
        if i < pos && is_empty_line(text, i) {
            return i;
        }
    }
    while i > 0 && class.holds(text[i - 1]) {
        i -= 1;
    }
    i
}

/// `e` / `E`: the end of this item or word, or of the next; the last character when
/// there is none.
pub fn next_end(text: &[char], pos: usize, class: Class) -> usize {
    let mut i = pos + 1;
    while i < text.len() && !class.holds(text[i]) {
        i += 1;
    }
    if i >= text.len() {
        return last(text);
    }
    while i + 1 < text.len() && class.holds(text[i + 1]) {
        i += 1;
    }
    i
}

/// `ge` / `gE`: the end of the item or word before, or an empty line on the way; the
/// start of the text when there is none.
pub fn prev_end(text: &[char], pos: usize, class: Class) -> usize {
    let len = text.len();
    let mut i = pos.min(len);
    // Leave the item or word under the cursor.
    while i < len && class.holds(text[i]) {
        if i == 0 {
            return 0;
        }
        i -= 1;
    }
    loop {
        if (i < len && class.holds(text[i])) || (i < pos && is_empty_line(text, i)) || i == 0 {
            return i;
        }
        i -= 1;
    }
}

/// The items of `text`, as `(first, last)` character.
pub fn items(text: &[char]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < text.len() {
        if Class::Item.holds(text[i]) {
            let start = i;
            while i + 1 < text.len() && Class::Item.holds(text[i + 1]) {
                i += 1;
            }
            out.push((start, i));
        }
        i += 1;
    }
    out
}

/// Where `pos` stands among `items`: `Ok(i)` inside item `i`, `Err(i)` before item `i`
/// (on what separates them).
pub fn item_at(items: &[(usize, usize)], pos: usize) -> Result<usize, usize> {
    let after = items.partition_point(|&(start, _)| start <= pos);
    match after.checked_sub(1) {
        Some(i) if items[i].1 >= pos => Ok(i),
        _ => Err(after),
    }
}

/// `f` `F` `t` `T`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Find {
    /// `f`: onto the next one.
    To,
    /// `F`: onto the one before.
    Back,
    /// `t`: just before the next one.
    Till,
    /// `T`: just after the one before.
    BackTill,
}

impl Find {
    pub fn of(key: char) -> Option<Self> {
        match key {
            'f' => Some(Find::To),
            'F' => Some(Find::Back),
            't' => Some(Find::Till),
            'T' => Some(Find::BackTill),
            _ => None,
        }
    }

    /// What `,` does after this one.
    pub fn reversed(self) -> Self {
        match self {
            Find::To => Find::Back,
            Find::Back => Find::To,
            Find::Till => Find::BackTill,
            Find::BackTill => Find::Till,
        }
    }
}

/// The place `find` reaches for the `count`th `target` in the line that holds `pos`, or
/// `None` when the line has too few. `again` is a `;` or `,`: as in Vim, a `t` repeated
/// from just before a match goes on to the next one instead of staying.
pub fn find(
    text: &[char],
    pos: usize,
    find: Find,
    target: char,
    count: usize,
    again: bool,
) -> Option<usize> {
    let (start, end) = (line_start(text, pos), line_end(text, pos));
    let count = count.max(1);
    match find {
        Find::To | Find::Till => {
            let skip = usize::from(find == Find::Till && again && count == 1);
            let from = pos + 1 + skip;
            let hit = (from..end).filter(|&i| text[i] == target).nth(count - 1)?;
            Some(if find == Find::Till { hit - 1 } else { hit })
        }
        Find::Back | Find::BackTill => {
            let skip = usize::from(find == Find::BackTill && again && count == 1);
            let to = pos.checked_sub(skip)?;
            let hit = (start..to)
                .rev()
                .filter(|&i| text[i] == target)
                .nth(count - 1)?;
            Some(if find == Find::BackTill { hit + 1 } else { hit })
        }
    }
}

/// Whether a search for `pattern` ignores case: when it has no capital letter (Vim's
/// `smartcase`).
pub fn smartcase(pattern: &str) -> bool {
    !pattern.chars().any(char::is_uppercase)
}

/// The characters where `pattern` starts in `value` (cut at `starts`, as [`units`]
/// does), overlapping matches included. The pattern is plain text, not a regex.
pub fn find_all(value: &str, starts: &[usize], pattern: &str, ignore_case: bool) -> Vec<usize> {
    let pattern: Vec<&str> = pattern.graphemes(true).collect();
    let n = starts.len().saturating_sub(1);
    if pattern.is_empty() || pattern.len() > n {
        return Vec::new();
    }
    let unit = |i: usize| &value[starts[i]..starts[i + 1]];
    let lower = |s: &str| s.chars().flat_map(char::to_lowercase).collect::<String>();
    let pattern: Vec<String> = pattern
        .iter()
        .map(|p| if ignore_case { lower(p) } else { p.to_string() })
        .collect();
    let same = |a: &str, b: &str| {
        a == b || (ignore_case && a.chars().flat_map(char::to_lowercase).eq(b.chars()))
    };
    (0..=n - pattern.len())
        .filter(|&i| {
            pattern
                .iter()
                .enumerate()
                .all(|(k, p)| same(unit(i + k), p))
        })
        .collect()
}

/// The `count`th match after `pos` (`forward`) or before it, and whether the search went
/// past an end of the text to reach it.
pub fn next_match(
    matches: &[usize],
    pos: usize,
    forward: bool,
    count: usize,
) -> Option<(usize, bool)> {
    if matches.is_empty() {
        return None;
    }
    let n = matches.len();
    // The index of the first match after pos, or of the last match before it.
    let mut index = if forward {
        matches.partition_point(|&m| m <= pos)
    } else {
        matches.partition_point(|&m| m < pos)
    };
    let mut wrapped = false;
    for step in 0..count.max(1) {
        if forward {
            if step > 0 {
                index += 1;
            }
            if index >= n {
                index = 0;
                wrapped = true;
            }
        } else if index == 0 {
            index = n - 1;
            wrapped = true;
        } else {
            index -= 1;
        }
    }
    Some((matches[index], wrapped))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chars(s: &str) -> Vec<char> {
        s.chars().collect()
    }

    /// Every character one cell wide.
    fn ones(text: &[char]) -> Vec<usize> {
        vec![1; text.len()]
    }

    fn segs(s: &str, width: usize) -> Vec<(usize, usize)> {
        let text = chars(s);
        segments(&text, &ones(&text), width)
    }

    #[test]
    fn segments_wrap_at_the_width_and_start_again_after_a_line_break() {
        assert_eq!(segs("abcdefg", 3), [(0, 3), (3, 3), (6, 1)]);
        // "ab", an empty line, "cd": the line breaks are at 2 and 3.
        assert_eq!(segs("ab\n\ncd", 5), [(0, 2), (3, 0), (4, 2)]);
        assert_eq!(segs("", 5), [(0, 0)]);
        assert_eq!(segs("ab\n", 5), [(0, 2), (3, 0)]);
    }

    #[test]
    fn wide_characters_wrap_by_their_cells_and_a_column_is_a_cell() {
        // 東京の注文 is five characters of two cells: four cells hold two of them.
        let (text, starts, cells) = units("東京の注文");
        assert_eq!(text.len(), 5);
        assert_eq!(starts.len(), 6);
        assert_eq!(cells, [2, 2, 2, 2, 2]);
        let segs = segments(&text, &cells, 4);
        assert_eq!(segs, [(0, 2), (2, 2), (4, 1)]);
        // Cell 3 of line 1 is the second character of it; cell 0 the first.
        assert_eq!(at_column(&segs, &cells, 1, 3), 3);
        assert_eq!(at_column(&segs, &cells, 1, 0), 2);
        assert_eq!(column_of(&segs, &cells, 3), 2);
        // A list one cell wide still gives each character a line.
        assert_eq!(segments(&text, &cells, 1).len(), 5);
        // Mixed: a1東 is 1 + 1 + 2 cells.
        let (text, _, cells) = units("a1東b");
        assert_eq!(segments(&text, &cells, 3), [(0, 2), (2, 2)]);
    }

    #[test]
    fn an_accent_or_an_emoji_of_several_code_points_is_one_character() {
        // e and a combining acute, a family of three joined, a thumb with a skin tone.
        let value = "e\u{301}x\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}\u{1F44D}\u{1F3FD}";
        let (text, starts, cells) = units(value);
        assert_eq!(text.len(), 4);
        assert_eq!(cells, [1, 1, 2, 2]);
        assert_eq!(
            &value[starts[2]..starts[3]],
            "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}"
        );
        // A line break written as \r\n is one character, and a line break for the motions.
        let (text, _, cells) = units("ab\r\ncd\tx\u{200B}");
        assert_eq!(text, ['a', 'b', '\n', 'c', 'd', '\t', 'x', '\u{200B}']);
        // The tab and the zero-width space are drawn as one space each.
        assert_eq!(cells, [1, 1, 0, 1, 1, 1, 1, 1]);
        assert_eq!(shown("\t"), " ");
        assert_eq!(shown("\u{200B}"), " ");
        assert_eq!(shown("東"), "東");
    }

    #[test]
    fn a_place_is_found_on_its_wrapped_line_and_a_column_is_kept_within_the_line() {
        let text = chars("abcdefg");
        let cells = ones(&text);
        let segs = segments(&text, &cells, 3);
        assert_eq!(line_of(&segs, 0), 0);
        assert_eq!(line_of(&segs, 4), 1);
        assert_eq!(line_of(&segs, 6), 2);
        assert_eq!(at_column(&segs, &cells, 1, 2), 5);
        // The last line has one character: column 2 becomes column 0.
        assert_eq!(at_column(&segs, &cells, 2, 2), 6);
        assert_eq!(column_of(&segs, &cells, 5), 2);
    }

    #[test]
    fn a_line_ends_at_a_line_break_not_at_the_wrap() {
        let text = chars("ab cd\n  ef  ");
        assert_eq!(line_start(&text, 4), 0);
        assert_eq!(line_last(&text, 1), 4);
        assert_eq!(line_start(&text, 8), 6);
        assert_eq!(line_last(&text, 7), 11);
        assert_eq!(first_non_blank(&text, 9), 8);
        assert_eq!(first_non_blank(&text, 3), 0);
        // g_: the last character that is not blank.
        assert_eq!(last_non_blank(&text, 7), 9);
        assert_eq!(last_non_blank(&text, 0), 4);
        // The line below, and no further than the last.
        assert_eq!(line_below(&text, 3, 1), 6);
        assert_eq!(line_below(&text, 3, 5), 6);
        assert_eq!(line_below(&text, 3, 0), 0);
    }

    #[test]
    fn w_b_e_stop_at_each_item_and_skip_the_separators() {
        let text = chars("12|7|305");
        assert_eq!(next_start(&text, 0, Class::Item), 3);
        assert_eq!(next_start(&text, 3, Class::Item), 5);
        // No item after the last one: w goes to the last character.
        assert_eq!(next_start(&text, 6, Class::Item), 7);
        assert_eq!(prev_start(&text, 7, Class::Item), 5);
        assert_eq!(prev_start(&text, 4, Class::Item), 3);
        assert_eq!(prev_start(&text, 3, Class::Item), 0);
        assert_eq!(next_end(&text, 0, Class::Item), 1);
        assert_eq!(next_end(&text, 1, Class::Item), 3);
        // From a separator, w goes to the next item.
        assert_eq!(next_start(&text, 2, Class::Item), 3);
    }

    #[test]
    fn an_item_keeps_dots_dashes_and_underscores_and_ends_at_separators() {
        let text = chars("6.34|-3, ord_12;a.b@c=2025-03-01 [x] (y) {z} <q> \"s\" 't' `u`");
        let found: Vec<String> = items(&text)
            .iter()
            .map(|&(a, b)| text[a..=b].iter().collect())
            .collect();
        assert_eq!(
            found,
            [
                "6.34",
                "-3",
                "ord_12",
                "a.b@c",
                "2025-03-01",
                "x",
                "y",
                "z",
                "q",
                "s",
                "t",
                "u"
            ]
        );
        // w from 6 goes to -3, then to ord_12.
        assert_eq!(next_start(&text, 0, Class::Item), 5);
        assert_eq!(next_start(&text, 5, Class::Item), 9);
        assert_eq!(next_end(&text, 0, Class::Item), 3);
    }

    #[test]
    fn w_b_and_ge_stop_on_an_empty_line_and_e_does_not() {
        // Checked against Neovim: ab, an empty line, cd.
        let text = chars("ab\n\ncd");
        assert_eq!(next_start(&text, 0, Class::Item), 3);
        assert_eq!(next_start(&text, 3, Class::Item), 4);
        assert_eq!(next_start(&text, 0, Class::Word), 3);
        assert_eq!(prev_start(&text, 4, Class::Item), 3);
        assert_eq!(prev_start(&text, 3, Class::Item), 0);
        assert_eq!(next_end(&text, 1, Class::Item), 5);
        assert_eq!(prev_end(&text, 4, Class::Item), 3);
        assert_eq!(prev_end(&text, 5, Class::Word), 3);
        assert_eq!(prev_end(&text, 3, Class::Item), 1);
        // Two empty lines are two stops.
        let text = chars("ab\n\n\ncd");
        assert_eq!(next_start(&text, 0, Class::Item), 3);
        assert_eq!(next_start(&text, 3, Class::Item), 4);
        assert_eq!(next_start(&text, 4, Class::Item), 5);
    }

    #[test]
    fn ge_goes_to_the_end_of_the_item_or_word_before() {
        let text = chars("12|7|305");
        assert_eq!(prev_end(&text, 6, Class::Item), 3);
        assert_eq!(prev_end(&text, 5, Class::Item), 3);
        assert_eq!(prev_end(&text, 4, Class::Item), 3);
        assert_eq!(prev_end(&text, 3, Class::Item), 1);
        // In the first item, ge goes to the start.
        assert_eq!(prev_end(&text, 1, Class::Item), 0);
        assert_eq!(prev_end(&text, 0, Class::Item), 0);
        // gE by words: from the dot of a.b to the y of x.y.
        let text = chars("x.y a.b");
        assert_eq!(prev_end(&text, 5, Class::Word), 2);
        assert_eq!(prev_end(&text, 5, Class::Item), 2);
    }

    #[test]
    fn capital_w_b_e_stop_at_runs_that_are_not_blank() {
        let text = chars("a,b c.d  e");
        assert_eq!(next_start(&text, 0, Class::Word), 4);
        assert_eq!(next_start(&text, 4, Class::Word), 9);
        assert_eq!(prev_start(&text, 9, Class::Word), 4);
        assert_eq!(next_end(&text, 0, Class::Word), 2);
        assert_eq!(next_end(&text, 2, Class::Word), 6);
        // A word motion crosses a line break.
        let text = chars("ab\ncd");
        assert_eq!(next_start(&text, 0, Class::Word), 3);
    }

    #[test]
    fn items_are_counted_and_a_place_says_which_item_it_is_in() {
        let text = chars("|12|75||3|");
        let found = items(&text);
        assert_eq!(found, [(1, 2), (4, 5), (8, 8)]);
        assert_eq!(item_at(&found, 0), Err(0));
        assert_eq!(item_at(&found, 2), Ok(0));
        assert_eq!(item_at(&found, 3), Err(1));
        assert_eq!(item_at(&found, 8), Ok(2));
        assert_eq!(item_at(&found, 9), Err(3));
    }

    #[test]
    fn f_and_t_find_in_the_line_with_a_count_and_semicolon_does_not_stick() {
        let text = chars("a|b|c|d\ne|f");
        assert_eq!(find(&text, 0, Find::To, '|', 1, false), Some(1));
        assert_eq!(find(&text, 0, Find::To, '|', 3, false), Some(5));
        assert_eq!(find(&text, 0, Find::Till, '|', 2, false), Some(2));
        // A repeated t from just before a match goes on to the next.
        assert_eq!(find(&text, 0, Find::Till, '|', 1, false), Some(0));
        assert_eq!(find(&text, 0, Find::Till, '|', 1, true), Some(2));
        assert_eq!(find(&text, 2, Find::Till, '|', 1, true), Some(4));
        assert_eq!(find(&text, 6, Find::Back, '|', 1, false), Some(5));
        assert_eq!(find(&text, 6, Find::BackTill, '|', 1, false), Some(6));
        assert_eq!(find(&text, 6, Find::BackTill, '|', 1, true), Some(4));
        // Not past the line break.
        assert_eq!(find(&text, 0, Find::To, 'e', 1, false), None);
        assert_eq!(find(&text, 9, Find::Back, 'a', 1, false), None);
    }

    fn search(value: &str, pattern: &str) -> Vec<usize> {
        let (_, starts, _) = units(value);
        find_all(value, &starts, pattern, smartcase(pattern))
    }

    #[test]
    fn search_ignores_case_unless_the_pattern_has_a_capital() {
        assert_eq!(search("Red red RED", "red"), [0, 4, 8]);
        assert_eq!(search("Red red RED", "Red"), [0]);
        assert_eq!(search("aaa", "aa"), [0, 1]);
        assert!(search("Red", "").is_empty());
        // Plain text, not a pattern: a dot is a dot.
        assert_eq!(search("a.b axb", "a.b"), [0]);
        // A match counts characters, so it starts at the character after a wide one.
        assert_eq!(search("東京 tokyo 東京", "東京"), [0, 9]);
        let (_, starts, _) = units("Ab");
        assert!(find_all("Ab", &starts, "ab", false).is_empty());
    }

    #[test]
    fn the_next_match_wraps_around_and_says_so() {
        let matches = [2, 5, 9];
        assert_eq!(next_match(&matches, 0, true, 1), Some((2, false)));
        assert_eq!(next_match(&matches, 2, true, 1), Some((5, false)));
        assert_eq!(next_match(&matches, 9, true, 1), Some((2, true)));
        assert_eq!(next_match(&matches, 2, true, 2), Some((9, false)));
        assert_eq!(next_match(&matches, 5, false, 1), Some((2, false)));
        assert_eq!(next_match(&matches, 2, false, 1), Some((9, true)));
        assert_eq!(next_match(&matches, 6, false, 2), Some((2, false)));
        assert_eq!(next_match(&[], 0, true, 1), None);
    }
}
