//! Text selection: turning points on a page into places in its text, and
//! the text between two such places into what goes on the clipboard.
//!
//! A selection is kept as a range of the search index's text, not as points,
//! so it survives a zoom, a new spread or a switch between the reading modes
//! untouched, and its outline on the page comes from [`PageText::areas`] like
//! a search hit's.

use icu_properties::props::BidiClass;
use icu_properties::{CodePointMapData, CodePointMapDataBorrowed};

use crate::search::{BETWEEN_LINES, Line, PageText, SOFT_HYPHEN};

const BIDI: CodePointMapDataBorrowed<'static, BidiClass> = CodePointMapData::<BidiClass>::new();

/// A place in the document's text: a page and a byte offset into that page's
/// text. Ordered by page, then by offset, so two of them sort into document
/// order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct TextPos {
    pub page: usize,
    pub byte: usize,
}

/// An end of a selection, from a point on the page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct End {
    /// The place between two characters nearest to the point.
    pub caret: TextPos,
    /// Where the character the point is on starts, which may be the one
    /// before the caret or the one after. Selecting by the word or the line
    /// takes the one this character is in: at the end of a word the caret
    /// alone does not say whether the word or the space after it was meant.
    pub character: TextPos,
}

/// What a selection is made of, from how many times the reader clicked: one
/// click selects by the character, two by the word, three by the line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Unit {
    #[default]
    Char,
    Word,
    Line,
}

impl Unit {
    pub fn from_clicks(clicks: u32) -> Self {
        match clicks {
            0 | 1 => Self::Char,
            2 => Self::Word,
            _ => Self::Line,
        }
    }
}

impl PageText {
    /// The length of the page's text in bytes.
    pub fn len(&self) -> usize {
        self.text.len()
    }

    /// The glyphs of `line`, as a range of indices into `glyphs`.
    fn line_glyphs(&self, line: u32) -> std::ops::Range<usize> {
        let start = self.glyphs.partition_point(|glyph| glyph.line < line);
        let end = start + self.glyphs[start..].partition_point(|glyph| glyph.line == line);
        start..end
    }

    /// The byte of `text` just after glyph `glyph`'s character: the byte the
    /// next glyph on the line starts at, or the end of the line's text. The
    /// space put between two lines belongs to neither.
    fn glyph_end(&self, glyph: usize) -> usize {
        let start = self.byte_of_glyph[glyph] as usize;
        let mut end = self.byte_of_glyph.get(glyph + 1).map_or(self.text.len(), |&b| b as usize);
        while end > start && self.glyph_of_byte[end - 1] == BETWEEN_LINES {
            end -= 1;
        }
        end
    }

    /// Whether the text goes on to the left of glyph `glyph`, one of `line`,
    /// as in Hebrew and Arabic. Where the glyphs either side of it are says
    /// so, whatever order the document put them in, except where the text
    /// turns round, as it does at a number or a name in Latin letters: there
    /// the character itself decides.
    fn runs_backwards(&self, glyph: usize, line: &std::ops::Range<usize>) -> bool {
        let middle = |glyph: usize| self.glyphs[glyph].start + self.glyphs[glyph].end;
        let from_last = (glyph > line.start).then(|| middle(glyph) < middle(glyph - 1));
        let to_next = (glyph + 1 < line.end).then(|| middle(glyph + 1) < middle(glyph));
        match (from_last, to_next) {
            (Some(last), Some(next)) if last == next => last,
            (Some(backwards), None) | (None, Some(backwards)) => backwards,
            _ => {
                let character = self.text[self.byte_of_glyph[glyph] as usize..].chars().next();
                character.is_some_and(|character| {
                    matches!(BIDI.get(character), BidiClass::RightToLeft | BidiClass::ArabicLetter)
                })
            }
        }
    }

    /// The place in the text nearest to the point `x`, `y` points from the
    /// page's top-left corner, or `None` on a page without text. The nearest
    /// line is found first, by how far the point is above or below it and
    /// then by how far to its side, so a point in the gutter between two
    /// columns goes to the column it is level with. Those are taken the way
    /// the text runs, and among lines running different ways, as a sideways
    /// note beside upright text, the nearest wins. On that line the point
    /// falls before or after the nearest glyph, whichever half of it the
    /// point is on, and a point past the line's end is the end of the line.
    /// Before is on the right where the text runs from right to left. Comes
    /// with where the character of that glyph starts.
    pub fn position_at(&self, x: f32, y: f32) -> Option<(usize, usize)> {
        struct Nearest<'a> {
            line: &'a Line,
            glyphs: std::ops::Range<usize>,
            across: f32,
            along: f32,
        }
        // The nearest line of each direction there is.
        let mut nearest: Vec<Nearest> = Vec::new();
        for (index, line) in self.lines.iter().enumerate() {
            let glyphs = self.line_glyphs(index as u32);
            if glyphs.is_empty() {
                continue;
            }
            let (start, end) = self.glyphs[glyphs.clone()]
                .iter()
                .fold((f32::INFINITY, f32::NEG_INFINITY), |(start, end), glyph| {
                    (start.min(glyph.start), end.max(glyph.end))
                });
            let (at, level) = line.place(x, y);
            let across = (line.top - level).max(level - line.bottom).max(0.0);
            let along = (start - at).max(at - end).max(0.0);
            let candidate = Nearest { line, glyphs, across, along };
            match nearest.iter_mut().find(|best| best.line.is_parallel_to(line)) {
                Some(best) if (across, along) < (best.across, best.along) => *best = candidate,
                Some(_) => {}
                None => nearest.push(candidate),
            }
        }
        let Nearest { line, glyphs, .. } = nearest
            .into_iter()
            .min_by(|a, b| a.across.hypot(a.along).total_cmp(&b.across.hypot(b.along)))?;
        let (at, _) = line.place(x, y);
        let distance = |glyph: usize| {
            let g = &self.glyphs[glyph];
            (g.start - at).max(at - g.end).max(0.0)
        };
        // The first of the nearest glyphs, so a point between two glyphs
        // that touch goes after the first, which the midpoint test below
        // agrees with.
        let glyph = glyphs
            .clone()
            .min_by(|&a, &b| distance(a).total_cmp(&distance(b)).then(a.cmp(&b)))
            .expect("a line with glyphs has a nearest one");
        let g = &self.glyphs[glyph];
        let on_near_half = at < (g.start + g.end) / 2.0;
        let byte = if on_near_half != self.runs_backwards(glyph, &glyphs) {
            self.byte_of_glyph[glyph] as usize
        } else {
            self.glyph_end(glyph)
        };
        // Whitespace that added nothing to the text has no character of its
        // own there, so it goes with the one before it on the line, or after
        // it at the line's start.
        let has_text = |&glyph: &usize| {
            self.glyph_of_byte.get(self.byte_of_glyph[glyph] as usize) == Some(&(glyph as u32))
        };
        let character = (glyphs.start..=glyph)
            .rev()
            .find(has_text)
            .or_else(|| (glyph..glyphs.end).find(has_text))
            .map_or(byte, |glyph| self.byte_of_glyph[glyph] as usize);
        Some((byte.min(self.text.len()), character.min(self.text.len())))
    }

    /// The word around `byte`: the run of text without spaces it is in, or
    /// the space itself when it is on one. A line break is not on the page,
    /// so there it is the word the line ends with.
    pub fn word_at(&self, byte: usize) -> (usize, usize) {
        let byte = byte.min(self.text.len());
        if self.text[byte..].starts_with(' ') && self.glyph_of_byte[byte] != BETWEEN_LINES {
            return (byte, byte + 1);
        }
        let start = self.text[..byte].rfind(' ').map_or(0, |space| space + 1);
        let end = self.text[byte..].find(' ').map_or(self.text.len(), |space| byte + space);
        (start, end)
    }

    /// The line around `byte`, as the page lays it out.
    pub fn line_at(&self, byte: usize) -> (usize, usize) {
        let byte = byte.min(self.text.len());
        let is_break = |index: usize| self.glyph_of_byte[index] == BETWEEN_LINES;
        let start = (0..byte).rev().find(|&index| is_break(index)).map_or(0, |index| index + 1);
        let end = (byte..self.text.len()).find(|&index| is_break(index)).unwrap_or(self.text.len());
        (start, end)
    }

    /// The text from byte `start` to `end` as it goes on the clipboard: the
    /// page's lines on lines of their own, and a word hyphenated across two
    /// of them put back together.
    pub fn copied_text(&self, start: usize, end: usize) -> String {
        let mut out = String::with_capacity(end - start);
        for (offset, character) in self.text[start..end].char_indices() {
            if self.glyph_of_byte[start + offset] == BETWEEN_LINES {
                if out.ends_with(SOFT_HYPHEN) {
                    out.pop();
                } else {
                    out.push('\n');
                }
            } else {
                out.push(character);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::Unit;
    use crate::search::{PageText, PageTextBuilder};

    /// A page with `lines` of text, each 10pt tall and 20pt apart from the
    /// top, and each character 5pt wide from the left.
    fn page(lines: &[&str]) -> PageText {
        let mut builder = PageTextBuilder::default();
        for (index, line) in lines.iter().enumerate() {
            let top = index as f32 * 20.0;
            builder.start_line(top, top + 10.0);
            for (column, character) in line.chars().enumerate() {
                let x = column as f32 * 5.0;
                builder.push(character, x, x + 5.0);
            }
        }
        builder.finish()
    }

    /// The place in the text a point on `page` goes to.
    fn caret(page: &PageText, x: f32, y: f32) -> Option<usize> {
        page.position_at(x, y).map(|(caret, _)| caret)
    }

    #[test]
    fn a_point_on_a_glyph_falls_on_its_nearer_side() {
        let page = page(&["abc"]);
        assert_eq!(caret(&page, 1.0, 5.0), Some(0));
        assert_eq!(caret(&page, 4.0, 5.0), Some(1));
        assert_eq!(caret(&page, 11.0, 5.0), Some(2));
        assert_eq!(caret(&page, 14.0, 5.0), Some(3));
    }

    #[test]
    fn a_point_past_a_line_goes_to_its_ends() {
        let page = page(&["abc", "def"]);
        assert_eq!(caret(&page, -50.0, 5.0), Some(0));
        assert_eq!(caret(&page, 500.0, 5.0), Some(3));
        // The end of the first line, not the space between the lines.
        assert_eq!(caret(&page, 500.0, 25.0), Some(7));
        assert_eq!(caret(&page, -50.0, 25.0), Some(4));
    }

    #[test]
    fn a_point_on_the_whitespace_a_page_ends_with_goes_to_its_end() {
        for lines in [&["abc  "][..], &["abc   "], &["abc ", "  "], &["abc", "  "]] {
            let page = page(lines);
            assert_eq!(page.len(), 3, "{lines:?}");
            for line in 0..lines.len() {
                for x in 15..40 {
                    let position = caret(&page, x as f32, line as f32 * 20.0 + 5.0);
                    assert_eq!(position, Some(3), "{lines:?} at {x} on line {line}");
                }
            }
        }
        // Whitespace is all some pages have.
        assert_eq!(caret(&page(&["   "]), 8.0, 5.0), Some(0));
    }

    #[test]
    fn a_point_is_on_a_character_whichever_half_it_is_on() {
        let on = |page: &PageText, x: f32, y: f32| page.position_at(x, y).map(|(_, on)| on);
        let page = page(&["ab  c  ", " de"]);
        for (column, character) in [(0, 0), (1, 1), (2, 2), (3, 2), (4, 3), (5, 3), (6, 3)] {
            let x = column as f32 * 5.0;
            assert_eq!(on(&page, x + 1.0, 5.0), Some(character), "left of column {column}");
            assert_eq!(on(&page, x + 4.0, 5.0), Some(character), "right of column {column}");
        }
        assert_eq!(on(&page, 500.0, 5.0), Some(3));
        assert_eq!(on(&page, 1.0, 25.0), Some(5));
    }

    #[test]
    fn a_point_between_lines_goes_to_the_nearer_one() {
        let page = page(&["abc", "def"]);
        assert_eq!(caret(&page, 0.0, 12.0), Some(0));
        assert_eq!(caret(&page, 0.0, 18.0), Some(4));
        assert_eq!(caret(&page, 0.0, -100.0), Some(0));
        assert_eq!(caret(&page, 0.0, 100.0), Some(4));
    }

    #[test]
    fn a_point_in_a_gutter_goes_to_the_column_it_is_level_with() {
        // Two columns: the left one is one line, the right one two, and the
        // right column comes after the left in reading order.
        let mut builder = PageTextBuilder::default();
        builder.start_line(0.0, 10.0);
        builder.push('a', 0.0, 5.0);
        builder.start_line(0.0, 10.0);
        builder.push('b', 100.0, 105.0);
        builder.start_line(20.0, 30.0);
        builder.push('c', 100.0, 105.0);
        let page = builder.finish();
        // Level with the second right-hand line, where the left column has
        // nothing, even though the left column's line is nearer in all.
        assert_eq!(caret(&page, 40.0, 25.0), Some(4));
        // Level with both, the nearer column wins.
        assert_eq!(caret(&page, 10.0, 5.0), Some(1));
        assert_eq!(caret(&page, 90.0, 5.0), Some(2));
    }

    /// A page with one line of `glyphs`, each 5pt wide from the given column.
    fn placed(glyphs: &[(char, usize)]) -> PageText {
        let mut builder = PageTextBuilder::default();
        builder.start_line(0.0, 10.0);
        for &(character, column) in glyphs {
            builder.push(character, column as f32 * 5.0, column as f32 * 5.0 + 5.0);
        }
        builder.finish()
    }

    /// Where a point on the left half of each column of `page`'s only line
    /// goes, and one on its right half.
    fn halves(page: &PageText, columns: usize) -> Vec<(usize, usize)> {
        (0..columns)
            .map(|column| {
                let x = column as f32 * 5.0;
                let at = |x: f32| caret(page, x, 5.0).expect("the page has text");
                (at(x + 1.0), at(x + 4.0))
            })
            .collect()
    }

    #[test]
    fn text_from_right_to_left_begins_on_the_right() {
        let page = placed(&[('ש', 3), ('ל', 2), ('ו', 1), ('ם', 0)]);
        assert_eq!(caret(&page, 50.0, 5.0), Some(0));
        assert_eq!(caret(&page, -50.0, 5.0), Some(8));
        assert_eq!(halves(&page, 4), [(8, 6), (6, 4), (4, 2), (2, 0)]);
        // A single letter has only itself to go by.
        assert_eq!(halves(&placed(&[('ש', 0)]), 1), [(2, 0)]);
        assert_eq!(halves(&placed(&[('a', 0)]), 1), [(0, 1)]);
    }

    #[test]
    fn a_number_in_text_from_right_to_left_runs_the_other_way() {
        // "אב 12 גד" as it is drawn: the first word at the right, the number
        // in the middle and the last word at the left.
        let page = placed(&[
            ('א', 7),
            ('ב', 6),
            (' ', 5),
            ('1', 3),
            ('2', 4),
            (' ', 2),
            ('ג', 1),
            ('ד', 0),
        ]);
        assert_eq!(
            halves(&page, 8),
            [(12, 10), (10, 8), (8, 7), (5, 6), (6, 7), (5, 4), (4, 2), (2, 0)]
        );
    }

    #[test]
    fn a_page_without_text_has_no_position() {
        assert_eq!(caret(&page(&[]), 0.0, 0.0), None);
        assert_eq!(caret(&page(&[""]), 0.0, 0.0), None);
    }

    #[test]
    fn words_and_lines_around_a_byte() {
        let page = page(&["the cat", "sat"]);
        assert_eq!(page.word_at(0), (0, 3));
        assert_eq!(page.word_at(5), (4, 7));
        assert_eq!(page.word_at(3), (3, 4));
        assert_eq!(page.word_at(9), (8, 11));
        assert_eq!(page.line_at(5), (0, 7));
        assert_eq!(page.line_at(8), (8, 11));
        assert_eq!(page.line_at(11), (8, 11));
    }

    #[test]
    fn copied_text_keeps_line_breaks_and_joins_hyphenated_words() {
        let page = page(&["the hyphen\u{AD}", "ation of", "words"]);
        assert_eq!(page.copied_text(0, page.len()), "the hyphenation of\nwords");
        assert_eq!(page.copied_text(4, 18), "hyphenation");
        // An ordinary hyphen may be the word's own, so it stays.
        let page = self::page(&["a well-", "known fact"]);
        assert_eq!(page.copied_text(0, page.len()), "a well-\nknown fact");
    }

    #[test]
    fn a_line_ending_in_a_space_still_ends_there() {
        let page = page(&["the first ", "hyphen\u{AD} ", "ation  ", "", "last "]);
        assert_eq!(page.copied_text(0, page.len()), "the first\nhyphenation\nlast");
        assert_eq!(page.line_at(5), (0, 9));
        assert_eq!(page.line_at(12), (10, 18));
        // The space is off the end of the line's text, so a point on it goes
        // to that end, and the word there is the line's last.
        assert_eq!(caret(&page, 47.0, 5.0), Some(9));
        assert_eq!(page.word_at(9), (4, 9));
    }

    #[test]
    fn units_come_from_clicks() {
        assert_eq!(Unit::from_clicks(1), Unit::Char);
        assert_eq!(Unit::from_clicks(2), Unit::Word);
        assert_eq!(Unit::from_clicks(3), Unit::Line);
        assert_eq!(Unit::from_clicks(7), Unit::Line);
    }
}
