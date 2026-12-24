//! Text search: an index of every page's text, built in the background as a
//! document opens, and the search over it.
//!
//! The index holds each page's text with every character's position, so a
//! search is a scan over text already in memory, fast enough to run on every
//! keystroke, and each hit can be outlined on its page without asking MuPDF
//! again.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::thread;
use std::time::{Duration, Instant};

use icu_casemap::{CaseMapper, CaseMapperBorrowed};
use icu_normalizer::DecomposingNormalizerBorrowed;
use icu_properties::props::{
    DefaultIgnorableCodePoint, GeneralCategory, GeneralCategoryGroup, Script,
};
use icu_properties::script::ScriptWithExtensions;
use icu_properties::{
    CodePointMapData, CodePointMapDataBorrowed, CodePointSetData, CodePointSetDataBorrowed,
};
use mupdf::text_page::TextBlockType;
use mupdf::{Device, DisplayList, Document, Matrix, Quad, TextPageFlags};
use slint::Weak;

use crate::MainWindow;
use crate::render::page_count;

/// Marks the byte of the index's text that stands for a line break: the space
/// put between two lines, or the one the first of them ends with.
pub(crate) const BETWEEN_LINES: u32 = u32::MAX;

/// Characters of context shown before and after a hit in the results list.
const CONTEXT_BEFORE: usize = 24;
const CONTEXT_AFTER: usize = 60;

/// How often the indexer hands over the pages it has read, so the first
/// searches see pages as they come rather than all of them at the end.
const INDEX_BATCH: Duration = Duration::from_millis(100);

/// How far a line's direction may be off the page's edges, as the sine of the
/// angle, and still count as along them. The text layer of a scan is often a
/// degree or two off.
const LINE_TILT: f32 = 0.1;

/// One page's text in reading order, with where each character sits.
#[derive(Clone, Debug, Default)]
pub struct PageText {
    /// The text with every run of whitespace, line breaks included, as one
    /// space, so a phrase matches however the page wraps it.
    pub(crate) text: String,
    /// `text` as search matches it: each character through [`fold_into`],
    /// with runs of whitespace again as one space, since punctuation that
    /// folds away can leave two in a row, and none where a line ends in a
    /// hyphen or breaks text in a script written without spaces.
    folded: String,
    /// The bytes of `folded` that begin a line after one that ends in an
    /// ordinary hyphen. It may have split a word, as `folded` has it, or be
    /// one a space comes after, as in "pre- and post-war", so a query's space
    /// is found there too.
    hyphen_breaks: Vec<u32>,
    /// For each byte of `folded`, where the character of `text` it came from
    /// starts. Folding changes lengths, as 'ß' to "ss" and 'é' to "e", so a
    /// hit in `folded` needs this to find its text.
    origin: Vec<u32>,
    /// For each byte of `text`, the glyph it came from, or [`BETWEEN_LINES`].
    pub(crate) glyph_of_byte: Vec<u32>,
    /// For each glyph, the byte of `text` its character starts at, or where
    /// the next character will start for a glyph that added none, as a space
    /// after a space. Selection finds glyphs by where they are and needs
    /// their text, the other way round from [`Self::areas`].
    pub(crate) byte_of_glyph: Vec<u32>,
    /// Where each glyph starts and ends along its line, and the line it is
    /// on. Glyphs come in reading order, so a line's glyphs are together and
    /// lines never go back.
    pub(crate) glyphs: Vec<Glyph>,
    /// Each line's direction and thickness.
    pub(crate) lines: Vec<Line>,
}

/// A character on the page, as how far along its line (see [`Line::place`])
/// its near and far edges are. Its other two edges are taken to be the
/// line's, to keep down the size of the index, which has one of these for
/// every character of the document.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Glyph {
    pub(crate) start: f32,
    pub(crate) end: f32,
    pub(crate) line: u32,
}

/// A line of text, which may run any way across the page: a wide table is
/// often printed sideways, and Japanese may be written down the page.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Line {
    /// The unit vector the text runs along, `(1.0, 0.0)` for upright text.
    direction: (f32, f32),
    /// The line's edges across its direction, its top and bottom for upright
    /// text, in points from the page's corner.
    pub(crate) top: f32,
    pub(crate) bottom: f32,
}

impl Line {
    #[cfg(any(test, feature = "testing"))]
    fn upright(top: f32, bottom: f32) -> Self {
        Self { direction: (1.0, 0.0), top, bottom }
    }

    /// The point `x`, `y` points from the page's top-left corner as how far
    /// it is along the line's direction and across it. For upright text that
    /// is `x` and `y` themselves.
    pub(crate) fn place(&self, x: f32, y: f32) -> (f32, f32) {
        let (dx, dy) = self.direction;
        (x * dx + y * dy, y * dx - x * dy)
    }

    /// Whether `other` runs the same way, so that how far along and across
    /// the two a point is can be compared.
    pub(crate) fn is_parallel_to(&self, other: &Self) -> bool {
        let ((ax, ay), (bx, by)) = (self.direction, other.direction);
        ax * bx + ay * by > 1.0 - LINE_TILT * LINE_TILT / 2.0
    }

    /// The smallest upright rectangle around the part of the line between
    /// `start` and `end` along it.
    fn area(&self, start: f32, end: f32) -> Area {
        let (dx, dy) = self.direction;
        let span = |a: f32, b: f32| (a.min(b), a.max(b));
        let (along_x0, along_x1) = span(start * dx, end * dx);
        let (across_x0, across_x1) = span(-self.top * dy, -self.bottom * dy);
        let (along_y0, along_y1) = span(start * dy, end * dy);
        let (across_y0, across_y1) = span(self.top * dx, self.bottom * dx);
        Area {
            x: along_x0 + across_x0,
            y: along_y0 + across_y0,
            width: (along_x1 - along_x0) + (across_x1 - across_x0),
            height: (along_y1 - along_y0) + (across_y1 - across_y0),
        }
    }
}

/// A rectangle on a page in points from its top-left corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// The text around a hit, for the results list.
#[derive(Clone, Debug, PartialEq)]
pub struct Snippet {
    pub before: String,
    pub found: String,
    pub after: String,
}

/// Builds a [`PageText`] one line and character at a time, in reading order.
#[derive(Default)]
pub struct PageTextBuilder {
    page: PageText,
    /// Whether a line ended in a hyphen and nothing searchable has come
    /// since, so the word it split goes on without a space in `folded`.
    joining: bool,
    /// Whether that hyphen was an ordinary one, which a space may come after.
    suspended: bool,
    /// Whether a line has started and nothing searchable has come since, so
    /// a space `folded` ends with may stand for no more than the line break.
    broken: bool,
}

impl PageTextBuilder {
    /// Starts a line spanning `top` to `bottom` points from the page's top, for
    /// tests.
    #[cfg(any(test, feature = "testing"))]
    pub fn start_line(&mut self, top: f32, bottom: f32) {
        self.start_line_along(Line::upright(top, bottom));
    }

    fn start_line_along(&mut self, line: Line) {
        // A word hyphenated at the end of the line goes on on the next, so
        // only `text` gets a space there, for the snippet, and the word is
        // still found whole. So is a compound such as "well-known" that
        // breaks after its own hyphen, as the hyphen folds away within a
        // line too.
        let before = self.page.text.trim_end_matches(' ');
        if ends_in_hyphen(before) {
            self.joining = true;
            self.suspended = !before.ends_with(SOFT_HYPHEN);
            // A space the line ends with comes after the hyphen, so it does
            // not end the word either.
            if before.len() < self.page.text.len()
                && self.page.origin.last() == Some(&(before.len() as u32))
            {
                self.page.folded.pop();
                self.page.origin.pop();
            }
        }
        // Many PDFs end each line with a space of its own, which then stands
        // for the break, since copying and selecting by the line look for it.
        if self.page.text.ends_with(' ')
            && let Some(glyph) = self.page.glyph_of_byte.last_mut()
        {
            *glyph = BETWEEN_LINES;
        }
        self.push_space(BETWEEN_LINES);
        self.broken = true;
        self.page.lines.push(line);
    }

    /// Adds a character spanning `start` to `end` along the line, which for
    /// upright text is points from the page's left.
    pub fn push(&mut self, character: char, start: f32, end: f32) {
        let line = self.page.lines.len().saturating_sub(1) as u32;
        let glyph = self.page.glyphs.len() as u32;
        self.page.glyphs.push(Glyph { start, end, line });
        self.page.byte_of_glyph.push(self.page.text.len() as u32);
        if character.is_whitespace() {
            self.push_space(glyph);
        } else {
            let byte = self.page.text.len() as u32;
            self.push_text(character, glyph);
            let folded_from = self.page.folded.len();
            fold_into(character, &mut self.page.folded);
            let added = self.page.folded.len() - folded_from;
            if added > 0 {
                if self.broken {
                    self.join_unspaced(folded_from);
                }
                if self.joining && self.suspended {
                    self.page.hyphen_breaks.push(folded_from as u32);
                }
                self.joining = false;
                self.broken = false;
            }
            self.page.origin.extend(std::iter::repeat_n(byte, added));
        }
    }

    /// Ends a word with a space in `text` and in `folded`, each unless it is
    /// empty or already ends with one, and `folded` also not while joining a
    /// hyphenated word.
    fn push_space(&mut self, glyph: u32) {
        if !self.page.text.is_empty() && !self.page.text.ends_with(' ') {
            self.push_text(' ', glyph);
        }
        let folded = &mut self.page.folded;
        if !self.joining && !folded.is_empty() && !folded.ends_with(' ') {
            folded.push(' ');
            // `text` is not empty either, so it now ends with the space this
            // one stands for, whether or not that space was just added.
            self.page.origin.push(self.page.text.len() as u32 - 1);
        }
    }

    /// Takes the space before byte `at` of `folded` out again when only a line
    /// break put it there: between two characters of scripts written without
    /// spaces, which wrap in the middle of a word and leave nothing to show
    /// for it that a reader would type.
    fn join_unspaced(&mut self, at: usize) {
        let folded = &mut self.page.folded;
        let Some(before) = folded[..at].strip_suffix(' ') else {
            return;
        };
        let unspaced = |character: Option<char>| character.is_some_and(is_unspaced);
        if unspaced(before.chars().next_back()) && unspaced(folded[at..].chars().next()) {
            folded.remove(at - 1);
            self.page.origin.pop();
        }
    }

    fn push_text(&mut self, character: char, glyph: u32) {
        self.page.text.push(character);
        for _ in 0..character.len_utf8() {
            self.page.glyph_of_byte.push(glyph);
        }
    }

    pub fn finish(mut self) -> PageText {
        // A trailing space from the last line's end matches nothing useful.
        if self.page.text.ends_with(' ') {
            self.page.text.pop();
            self.page.glyph_of_byte.pop();
            // Whitespace after that space added nothing to `text`, so its
            // glyphs start just past the space, which is now past the end.
            let end = self.page.text.len() as u32;
            for start in self.page.byte_of_glyph.iter_mut().rev().take_while(|start| **start > end)
            {
                *start = end;
            }
        }
        if self.page.folded.ends_with(' ') {
            self.page.folded.pop();
            self.page.origin.pop();
        }
        let mut page = self.page;
        // Grown a character at a time, the buffers end up with room for up to
        // as much again, and the index lives as long as the tab.
        page.text.shrink_to_fit();
        page.folded.shrink_to_fit();
        page.origin.shrink_to_fit();
        page.hyphen_breaks.shrink_to_fit();
        page.glyph_of_byte.shrink_to_fit();
        page.byte_of_glyph.shrink_to_fit();
        page.glyphs.shrink_to_fit();
        page.lines.shrink_to_fit();
        // Searching slices `text` at these offsets and tells characters apart
        // by them, so a mistake here would panic or lose hits far from it.
        debug_assert_eq!(page.glyph_of_byte.len(), page.text.len());
        debug_assert_eq!(page.byte_of_glyph.len(), page.glyphs.len());
        debug_assert!(page.byte_of_glyph.windows(2).all(|pair| pair[0] <= pair[1]));
        debug_assert!(page.byte_of_glyph.iter().all(|&start| start as usize <= page.text.len()));
        debug_assert_eq!(page.origin.len(), page.folded.len());
        debug_assert!(page.origin.windows(2).all(|pair| pair[0] <= pair[1]));
        debug_assert!(page.origin.iter().all(|&start| {
            (start as usize) < page.text.len() && page.text.is_char_boundary(start as usize)
        }));
        page
    }
}

pub(crate) const SOFT_HYPHEN: char = '\u{AD}';

/// Whether `line` ends in a hyphen that a word goes on after: a soft one, or
/// an ordinary one right after a letter, which most typesetting programs
/// break words with. After a space it is a dash, and after a digit more
/// likely part of a range.
fn ends_in_hyphen(line: &str) -> bool {
    if line.ends_with(SOFT_HYPHEN) {
        return true;
    }
    line.strip_suffix(['-', '\u{2010}', '\u{2011}'])
        .and_then(|word| word.chars().rev().find(|&character| !is_diacritic(character)))
        .is_some_and(char::is_alphabetic)
}

/// Whether `character` is of a script that is written without spaces between
/// words: Chinese, Japanese, or one of South-East Asia's. Korean has them.
fn is_unspaced(character: char) -> bool {
    // By the extensions, which give the marks that Hiragana and Katakana
    // share, such as 'ー', to both.
    let scripts = ScriptWithExtensions::new();
    [
        Script::Han,
        Script::Hiragana,
        Script::Katakana,
        Script::Thai,
        Script::Lao,
        Script::Khmer,
        Script::Myanmar,
    ]
    .iter()
    .any(|&script| scripts.has_script(character, script))
}

const NFKD: DecomposingNormalizerBorrowed<'static> = DecomposingNormalizerBorrowed::new_nfkd();
const CASE: CaseMapperBorrowed<'static> = CaseMapper::new();
const CATEGORY: CodePointMapDataBorrowed<'static, GeneralCategory> =
    CodePointMapData::<GeneralCategory>::new();
const IGNORABLE: CodePointSetDataBorrowed<'static> =
    CodePointSetData::new::<DefaultIgnorableCodePoint>();

/// Punctuation that search keeps, because it is part of what readers search
/// for: "C#", "AT&T", "name@example.com", "50%", "§ 12". Without it such a
/// query would lose the punctuation and match far more than was meant, "C#"
/// every 'c' on the page.
const PUNCTUATION_ALLOWLIST: [char; 5] = ['#', '&', '@', '%', '§'];

/// Appends `character` to `out` as search matches it: close to Unicode's
/// compatibility caseless match (NFKD, full case folding, then NFKD again),
/// with diacritics, invisible characters, and punctuation outside
/// [`PUNCTUATION_ALLOWLIST`] removed. Readers type plain letters, while PDFs
/// have ligatures, full-width forms, typographic quotes, and accents that the
/// reader may not know or bother to type. The caller collapses the whitespace
/// it is given, and whitespace that decomposition produces, as from '¨', is
/// dropped.
fn fold_into(character: char, out: &mut String) {
    // Almost all PDF text is ASCII, and there a letter or digit needs no more
    // than lowering.
    if character.is_ascii_alphanumeric() {
        out.push(character.to_ascii_lowercase());
        return;
    }
    let mut buffer = [0; 4];
    let decomposed = NFKD.normalize(character.encode_utf8(&mut buffer));
    let folded = CASE.fold_string(&decomposed);
    for part in NFKD.normalize(&folded).chars() {
        let ignored = part.is_whitespace()
            || is_diacritic(part)
            || IGNORABLE.contains(part)
            || (GeneralCategoryGroup::Punctuation.contains(CATEGORY.get(part))
                && !PUNCTUATION_ALLOWLIST.contains(&part));
        if !ignored {
            out.push(part);
        }
    }
}

/// Whether `character` is a mark that search ignores: one of the combining
/// marks that Latin, Greek, and Cyrillic letters or symbols take, or a Hebrew
/// or Arabic point, cantillation mark, or Quranic sign, which ordinary text
/// mostly leaves out. The marks of scripts such as Devanagari or Thai are
/// kept, since there they are written as part of the word and change it.
fn is_diacritic(character: char) -> bool {
    // The gaps in the Hebrew range are punctuation, which a hit should not
    // take in at its end the way it does a mark.
    matches!(
        character,
        '\u{0300}'..='\u{036F}'
            | '\u{0591}'..='\u{05BD}'
            | '\u{05BF}'
            | '\u{05C1}'..='\u{05C2}'
            | '\u{05C4}'..='\u{05C5}'
            | '\u{05C7}'
            | '\u{0610}'..='\u{061A}'
            | '\u{064B}'..='\u{065F}'
            | '\u{0670}'
            | '\u{1AB0}'..='\u{1AFF}'
            | '\u{1DC0}'..='\u{1DFF}'
            | '\u{20D0}'..='\u{20FF}'
            | '\u{FE20}'..='\u{FE2F}'
    )
}

/// `query` prepared for matching the way the index's text is: folded, each
/// run of whitespace as one space, and trimmed. `None` when nothing is left.
fn normalize(query: &str) -> Option<String> {
    let mut needle = String::new();
    for character in query.chars() {
        if !character.is_whitespace() {
            fold_into(character, &mut needle);
        } else if !needle.is_empty() && !needle.ends_with(' ') {
            needle.push(' ');
        }
    }
    if needle.ends_with(' ') {
        needle.pop();
    }
    (!needle.is_empty()).then_some(needle)
}

impl PageText {
    /// Whether the page has any text at all. A scanned page has none.
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// Whether byte `index` of `folded` is where a character of `text` begins
    /// its folding, or the end of `folded`.
    fn starts_character(&self, index: usize) -> bool {
        index == 0 || index == self.folded.len() || self.origin[index] != self.origin[index - 1]
    }

    /// Where `needle` ends in `folded` if it is there from byte `start` on,
    /// with each of its spaces a space there or one of `hyphen_breaks`.
    fn match_end(&self, start: usize, needle: &str) -> Option<usize> {
        let mut end = start;
        for (index, word) in needle.split(' ').enumerate() {
            if index > 0 {
                if self.folded[end..].starts_with(' ') {
                    end += 1;
                } else if self.hyphen_breaks.binary_search(&(end as u32)).is_err() {
                    return None;
                }
            }
            if !self.folded[end..].starts_with(word) {
                return None;
            }
            end += word.len();
        }
        Some(end)
    }

    /// Every place `needle` is in `folded`, as byte ranges of it.
    fn matches<'a>(&'a self, needle: &'a str) -> impl Iterator<Item = (usize, usize)> + 'a {
        // Only a space can be one of the breaks, so the first word is there
        // as it is wherever the needle is.
        let first_word = needle.split(' ').next().unwrap_or(needle);
        let mut from = 0;
        std::iter::from_fn(move || {
            while let Some(offset) = self.folded[from..].find(first_word) {
                let start = from + offset;
                if self.starts_character(start)
                    && let Some(end) = self.match_end(start, needle)
                    && self.starts_character(end)
                {
                    from = end;
                    return Some((start, end));
                }
                // Part of one character's folding, as "s" is of 'ß' folded to
                // "ss", is not a hit. A hit may still overlap this match, so
                // the search goes on one character later rather than after it.
                from = start + self.folded[start..].chars().next().map_or(1, char::len_utf8);
            }
            None
        })
    }

    /// The range of `text` that bytes `start` to `end` of `folded` came from,
    /// taking in any diacritics that follow as separate characters, since
    /// they belong to the letter before them.
    fn source(&self, start: usize, end: usize) -> (usize, usize) {
        let last = self.origin[end - 1] as usize;
        let mut end = last;
        for character in self.text[last..].chars() {
            if end > last && !is_diacritic(character) {
                break;
            }
            end += character.len_utf8();
        }
        (self.origin[start] as usize, end)
    }

    /// The areas covering the text from byte `start` to `end`, one per line.
    pub fn areas(&self, start: usize, end: usize) -> Vec<Area> {
        let mut areas: Vec<(u32, f32, f32)> = Vec::new();
        for &glyph in &self.glyph_of_byte[start..end] {
            let Some(glyph) = self.glyphs.get(glyph as usize) else {
                continue;
            };
            match areas.last_mut() {
                Some((line, start, end)) if *line == glyph.line => {
                    *start = start.min(glyph.start);
                    *end = end.max(glyph.end);
                }
                _ => areas.push((glyph.line, glyph.start, glyph.end)),
            }
        }
        areas
            .into_iter()
            .map(|(line, start, end)| self.lines[line as usize].area(start, end))
            .collect()
    }

    /// The hit from byte `start` to `end` with some of the text around it.
    pub fn snippet(&self, start: usize, end: usize) -> Snippet {
        let before = &self.text[..start];
        let skip = before.chars().count().saturating_sub(CONTEXT_BEFORE);
        let mut before: String = before.chars().skip(skip).collect();
        if skip > 0 {
            before.insert(0, '…');
        }
        let after = &self.text[end..];
        let mut after_text: String = after.chars().take(CONTEXT_AFTER).collect();
        if after_text.len() < after.len() {
            after_text.push('…');
        }
        Snippet { before, found: self.text[start..end].to_string(), after: after_text }
    }
}

/// One occurrence of the query: its page and its byte range in that page's
/// text.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    pub page: usize,
    pub start: usize,
    pub end: usize,
}

/// What a search found: hits one after another in document order, at most the
/// limit it was given, and how many there are in all.
#[derive(Debug, Default)]
pub struct Found {
    pub hits: Vec<Hit>,
    pub total: usize,
    /// How many hits come before the first of `hits`.
    pub skipped: usize,
    /// The index in `hits` of the first one at or after the place the search
    /// was asked to look from, if there is any.
    pub first: Option<usize>,
}

/// Finds `query` in `pages`, ignoring case, diacritics, most punctuation, and
/// how whitespace and lines break (see [`fold_into`]). Counts every hit but
/// keeps at most `limit`: when there are more, half of them from before the
/// first hit at or after `from`, a page and a byte of its text, as far as
/// there are that many on either side, so that the reader can step both ways
/// from there. With no hit from there on, the first in the document are kept.
pub fn search(pages: &[PageText], query: &str, limit: usize, from: (usize, usize)) -> Found {
    let Some(needle) = normalize(query) else {
        return Found::default();
    };
    let (mut total, mut before) = (0_usize, 0_usize);
    for (page, text) in pages.iter().enumerate() {
        for (start, _) in text.matches(&needle) {
            total += 1;
            if (page, text.origin[start] as usize) < from {
                before += 1;
            }
        }
    }
    if total == 0 {
        return Found::default();
    }
    let any = before < total;
    let skipped =
        if any { before.saturating_sub(limit / 2).min(total.saturating_sub(limit)) } else { 0 };
    let hits = pages
        .iter()
        .enumerate()
        .flat_map(|(page, text)| text.matches(&needle).map(move |found| (page, text, found)))
        .skip(skipped)
        .take(limit)
        .map(|(page, text, (start, end))| {
            let (start, end) = text.source(start, end);
            Hit { page, start, end }
        })
        .collect();
    Found { hits, total, skipped, first: any.then(|| before - skipped) }
}

/// The unit vector the line of `characters` runs along, taken from the first
/// that has any width: the top edge of a character's quad goes the way the
/// text does. Text within [`LINE_TILT`] of the page's edges is taken to run
/// along them.
fn line_direction(characters: &[(char, Quad)]) -> (f32, f32) {
    let run = characters.iter().find_map(|(_, quad)| {
        let (dx, dy) = (quad.ur.x - quad.ul.x, quad.ur.y - quad.ul.y);
        let length = dx.hypot(dy);
        (length > 0.0).then(|| (dx / length, dy / length))
    });
    match run {
        None => (1.0, 0.0),
        Some((dx, dy)) if dy.abs() < LINE_TILT => (dx.signum(), 0.0),
        Some((dx, dy)) if dx.abs() < LINE_TILT => (0.0, dy.signum()),
        Some(run) => run,
    }
}

/// Reads one page's text and where each character sits.
fn read_page(document: &Document, index: i32) -> Result<PageText, mupdf::Error> {
    let page = document.load_page(index)?;
    let bounds = page.bounds()?;
    // The page's own text leaves out what annotations and form fields show,
    // which is on the page as much as the rest. A display list has them too,
    // but it drops invisible text whose glyphs are blank, as the text layer
    // of a scan can be, so an empty one only gives the page to read into. One
    // device reads it all, since each one, as it is dropped, turns round the
    // right-to-left text of the whole page that was drawn as it is seen.
    let text_page = DisplayList::new(bounds)?.to_text_page(TextPageFlags::empty())?;
    page.run(&Device::from_text_page(&text_page, TextPageFlags::empty())?, &Matrix::IDENTITY)?;
    let mut builder = PageTextBuilder::default();
    for block in text_page.blocks() {
        if block.r#type() != TextBlockType::Text {
            continue;
        }
        for line in block.lines() {
            let characters: Vec<(char, Quad)> = line
                .chars()
                .filter_map(|character| Some((character.char()?, character.quad())))
                .collect();
            let mut line = Line {
                direction: line_direction(&characters),
                top: f32::INFINITY,
                bottom: f32::NEG_INFINITY,
            };
            let mut edges: Vec<(f32, f32)> = Vec::with_capacity(characters.len());
            for (character, quad) in &characters {
                let (mut start, mut end) = (f32::INFINITY, f32::NEG_INFINITY);
                for corner in [&quad.ul, &quad.ur, &quad.ll, &quad.lr] {
                    let (along, across) = line.place(corner.x - bounds.x0, corner.y - bounds.y0);
                    start = start.min(along);
                    end = end.max(along);
                    line.top = line.top.min(across);
                    line.bottom = line.bottom.max(across);
                }
                // MuPDF adds a space where the gap between two words calls for
                // one, and between words from right to left that space goes
                // backwards, over the words as well as the gap. It is taken
                // to be at the end of the first of them instead, so that
                // points on the second are not on the space.
                let forwards = line.direction.0 * (quad.ur.x - quad.ul.x)
                    + line.direction.1 * (quad.ur.y - quad.ul.y);
                if character.is_whitespace()
                    && forwards < 0.0
                    && let Some(&(last, _)) = edges.last()
                {
                    (start, end) = (last, last);
                }
                edges.push((start, end));
            }
            builder.start_line_along(line);
            for ((character, _), (start, end)) in characters.into_iter().zip(edges) {
                builder.push(character, start, end);
            }
        }
    }
    Ok(builder.finish())
}

/// Pages a document's indexer has read: `pages` are the pages from
/// `first_page` on. The last message says the indexer has `ended`, whether
/// or not it got to every page.
pub struct Indexed {
    pub doc: i32,
    pub first_page: usize,
    pub pages: Vec<PageText>,
    pub ended: bool,
}

/// Calls its function when dropped. A worker holds one for as long as it
/// runs, so the viewer hears that it has ended whichever way it does: at the
/// last page, on a file that has gone since the document was opened, or by
/// panicking on a page. Without that the viewer would wait for ever for the
/// pages that never came.
pub struct AtEnd<F: FnMut()>(pub F);

impl<F: FnMut()> Drop for AtEnd<F> {
    fn drop(&mut self) {
        (self.0)();
    }
}

/// Keeps a document's indexer running. Dropping it, as closing the tab does,
/// stops the indexer at the next page.
pub struct IndexHandle {
    stop: Arc<AtomicBool>,
}

impl Drop for IndexHandle {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Starts reading the text of every page of the document at `path` on a
/// thread of its own, sending the pages to `sender` in batches and calling
/// the window's `text-indexed` callback after each, tagged with `doc`. A page
/// whose text cannot be read counts as having none. The file may have gone or
/// changed since its page worker opened it, so the pages can stop short.
pub fn spawn_indexer(
    path: PathBuf,
    doc: i32,
    window: Weak<MainWindow>,
    sender: Sender<Indexed>,
) -> IndexHandle {
    let stop = Arc::new(AtomicBool::new(false));
    let stopped = stop.clone();
    thread::spawn(move || {
        let _end = AtEnd(|| {
            let _ = sender.send(Indexed { doc, first_page: 0, pages: Vec::new(), ended: true });
            let _ = window.upgrade_in_event_loop(|window| window.invoke_text_indexed());
        });
        let document = match Document::open(path.as_path()) {
            Ok(document) => document,
            Err(err) => {
                log!("Failed to open {} for searching: {err}.", path.display());
                return;
            }
        };
        let count = page_count(&document).unwrap_or(0).max(0);
        let mut batch = Vec::new();
        let mut first_page = 0;
        let mut last_sent = Instant::now();
        for index in 0..count {
            if stopped.load(Ordering::Relaxed) {
                return;
            }
            batch.push(read_page(&document, index).unwrap_or_else(|err| {
                log!("Failed to read the text of page {} of {}: {err}.", index + 1, path.display());
                PageText::default()
            }));
            if last_sent.elapsed() >= INDEX_BATCH || index + 1 == count {
                let pages = std::mem::take(&mut batch);
                let sent = pages.len();
                if sender.send(Indexed { doc, first_page, pages, ended: false }).is_err() {
                    return;
                }
                let _ = window.upgrade_in_event_loop(|window| window.invoke_text_indexed());
                first_page += sent;
                last_sent = Instant::now();
            }
        }
    });
    IndexHandle { stop }
}

#[cfg(test)]
mod tests {
    use super::{Area, Found, Hit, PageText, PageTextBuilder, Snippet, normalize};

    /// Searches from the start of the document.
    fn search(pages: &[PageText], query: &str, limit: usize) -> Found {
        super::search(pages, query, limit, (0, 0))
    }

    /// A page with `lines` of text, each 10pt tall and 20pt apart, and each
    /// character 5pt wide.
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

    #[test]
    fn finds_every_occurrence_in_document_order() {
        let pages = [page(&["the cat sat"]), page(&["no match here"]), page(&["cat and cat"])];
        let found = search(&pages, "cat", 100);
        assert_eq!(found.total, 3);
        let places: Vec<(usize, usize)> =
            found.hits.iter().map(|hit| (hit.page, hit.start)).collect();
        assert_eq!(places, [(0, 4), (2, 0), (2, 8)]);
    }

    #[test]
    fn ignores_case_and_how_whitespace_breaks() {
        let pages = [page(&["The Orient", "EXPRESS  departs"])];
        let found = search(&pages, "  orient   express ", 100);
        assert_eq!(found.total, 1);
        let hit = found.hits[0];
        assert_eq!(&pages[0].text[hit.start..hit.end], "Orient EXPRESS");
    }

    #[test]
    fn a_blank_query_finds_nothing() {
        let pages = [page(&["anything"])];
        assert_eq!(search(&pages, "   ", 100).total, 0);
    }

    #[test]
    fn keeps_only_the_first_hits_but_counts_them_all() {
        let pages = [page(&["a a a a a"])];
        let found = search(&pages, "a", 2);
        assert_eq!(found.hits.len(), 2);
        assert_eq!(found.total, 5);
    }

    #[test]
    fn the_hits_kept_are_those_around_where_the_search_looks_from() {
        let pages = [page(&["a a a"]), page(&["b"]), page(&["a a a a"])];
        let kept = |limit: usize, from: (usize, usize)| {
            let found = super::search(&pages, "a", limit, from);
            assert_eq!(found.total, 7);
            let places: Vec<(usize, usize)> =
                found.hits.iter().map(|hit| (hit.page, hit.start)).collect();
            (places, found.skipped, found.first)
        };
        assert_eq!(kept(2, (0, 0)), (vec![(0, 0), (0, 2)], 0, Some(0)));
        assert_eq!(kept(2, (1, 0)), (vec![(0, 4), (2, 0)], 2, Some(1)));
        assert_eq!(kept(4, (1, 0)), (vec![(0, 2), (0, 4), (2, 0), (2, 2)], 1, Some(2)));
        // From a place on a page, and as many before as it takes at the end.
        assert_eq!(kept(4, (2, 5)), (vec![(2, 0), (2, 2), (2, 4), (2, 6)], 3, Some(3)));
        // With nothing from there on, or room for all, from the first.
        assert_eq!(kept(2, (3, 0)), (vec![(0, 0), (0, 2)], 0, None));
        assert_eq!(kept(9, (1, 0)).1, 0);
        assert_eq!(kept(9, (1, 0)).2, Some(3));
    }

    #[test]
    fn a_hit_across_lines_has_an_area_per_line() {
        let pages = [page(&["see the Orient", "Express leave"])];
        let hit: Hit = search(&pages, "orient express", 1).hits[0];
        let areas = pages[0].areas(hit.start, hit.end);
        assert_eq!(
            areas,
            [
                Area { x: 40.0, y: 0.0, width: 30.0, height: 10.0 },
                Area { x: 0.0, y: 20.0, width: 35.0, height: 10.0 },
            ]
        );
    }

    /// The text of every hit of `query` in `lines`.
    fn found(lines: &[&str], query: &str) -> Vec<String> {
        let pages = [page(lines)];
        let hits = search(&pages, query, 100).hits;
        hits.iter().map(|hit| pages[0].text[hit.start..hit.end].to_string()).collect()
    }

    #[test]
    fn letters_whose_folding_changes_length_still_line_up() {
        // 'ẞ' folds to "ss", which takes fewer bytes, so the text after it has
        // to be mapped back to find its characters.
        let pages = [page(&["GROẞE Bahn"])];
        let hit = search(&pages, "bahn", 1).hits[0];
        assert_eq!(&pages[0].text[hit.start..hit.end], "Bahn");
        assert_eq!(pages[0].areas(hit.start, hit.end)[0].x, 30.0);
        assert_eq!(found(&["GROẞE Bahn"], "grosse"), ["GROẞE"]);
    }

    #[test]
    fn folds_case_fully() {
        assert_eq!(found(&["Straße"], "STRASSE"), ["Straße"]);
        assert_eq!(found(&["ΟΔΟΣ"], "οδος"), ["ΟΔΟΣ"]);
        // Greek writes sigma as 'ς' at the end of a word and 'σ' elsewhere.
        assert_eq!(found(&["οδός"], "ΟΔΟΣ"), ["οδός"]);
    }

    #[test]
    fn part_of_one_letters_folding_is_not_a_hit() {
        assert_eq!(found(&["Straße"], "s"), ["S"]);
        assert_eq!(found(&["Straße"], "se"), Vec::<String>::new());
        assert_eq!(found(&["Straße"], "sse"), ["ße"]);
    }

    #[test]
    fn a_match_inside_a_letters_folding_does_not_hide_the_next() {
        // "sß" folds to "sss". The first "ss" in it ends inside 'ß', but the
        // one after it is all of 'ß'.
        assert_eq!(found(&["sß"], "ss"), ["ß"]);
        // Matches turned down this way are not counted, and the limit leaves
        // room for the hits after them.
        let pages = [page(&["ßs s"])];
        let found = search(&pages, "s", 1);
        assert_eq!(found.total, 2);
        assert_eq!(found.hits, [Hit { page: 0, start: 2, end: 3 }]);
    }

    #[test]
    fn ignores_diacritics_however_they_are_written() {
        let composed = "Le Café";
        let decomposed = "Le Cafe\u{301}";
        assert_eq!(found(&[composed], "cafe"), ["Café"]);
        assert_eq!(found(&[composed], "CAFÉ"), ["Café"]);
        // The accent is a character of its own here, and the hit takes it in
        // with the letter it sits on.
        assert_eq!(found(&[decomposed], "cafe"), ["Cafe\u{301}"]);
        assert_eq!(found(&[decomposed], "café"), ["Cafe\u{301}"]);
        assert_eq!(found(&["Άρης"], "αρης"), ["Άρης"]);
    }

    #[test]
    fn ignores_hebrew_and_arabic_points() {
        assert_eq!(found(&["كَتَبَ"], "كتب"), ["كَتَبَ"]);
        assert_eq!(found(&["שָׁלוֹם"], "שלום"), ["שָׁלוֹם"]);
        // Sof pasuq ends a verse. It is punctuation, not a point, so a hit
        // does not take it in.
        assert_eq!(found(&["שלום׃"], "שלום"), ["שלום"]);
    }

    #[test]
    fn keeps_marks_that_are_vowels() {
        // The vowel sign 'ु' is a nonspacing mark like an accent, but here it
        // makes "कुम" a different word from "कम".
        assert_eq!(found(&["कम"], "कुम"), Vec::<String>::new());
        assert_eq!(found(&["कुम"], "कुम"), ["कुम"]);
    }

    #[test]
    fn matches_compatibility_forms() {
        assert_eq!(found(&["eﬃcient"], "efficient"), ["eﬃcient"]);
        assert_eq!(found(&["ＡＢＣ ２０２６"], "abc 2026"), ["ＡＢＣ ２０２６"]);
    }

    #[test]
    fn ignores_punctuation() {
        assert_eq!(found(&["don’t stop"], "dont"), ["don’t"]);
        assert_eq!(found(&["don’t stop"], "don't stop"), ["don’t stop"]);
        assert_eq!(found(&["“Quoted,” he said."], "quoted he"), ["Quoted,” he"]);
        // A dash between spaces leaves one space, not two.
        assert_eq!(found(&["red – green"], "red green"), ["red – green"]);
        assert_eq!(search(&[page(&["a.b"])], "...", 100).total, 0);
    }

    #[test]
    fn keeps_punctuation_on_the_allowlist() {
        assert_eq!(found(&["Cat in C# code"], "C#"), ["C#"]);
        assert_eq!(found(&["AT&T and ATT"], "at&t"), ["AT&T"]);
        assert_eq!(found(&["name@example.com"], "@example"), ["@example"]);
        assert_eq!(found(&["up 50% from 50"], "50%"), ["50%"]);
        assert_eq!(found(&["see § 12 and 12"], "§ 12"), ["§ 12"]);
        // A full-width form is kept as its plain one.
        assert_eq!(found(&["Ｃ＃"], "c#"), ["Ｃ＃"]);
    }

    #[test]
    fn ignores_soft_hyphens() {
        assert_eq!(found(&["hyphen\u{AD}ation"], "hyphenation"), ["hyphen\u{AD}ation"]);
        assert_eq!(found(&["hyphen\u{AD}", "ation"], "hyphenation"), ["hyphen\u{AD} ation"]);
        // The word goes on past any space or empty line the break leaves.
        let spaced = ["hyphen\u{AD}", " ation"];
        assert_eq!(found(&spaced, "hyphenation"), ["hyphen\u{AD} ation"]);
        assert_eq!(found(&spaced, "ation"), ["ation"]);
        let gapped = ["hyphen\u{AD}", "", "ation"];
        assert_eq!(found(&gapped, "hyphenation"), ["hyphen\u{AD} ation"]);
        assert_eq!(found(&gapped, "ation"), ["ation"]);
        // Or past a space the line itself ends with.
        assert_eq!(found(&["hyphen\u{AD} ", "ation"], "hyphenation"), ["hyphen\u{AD} ation"]);
        // A space before the hyphen still ends the word it follows.
        assert_eq!(found(&["a \u{AD} ", "b"], "a b"), ["a \u{AD} b"]);
    }

    #[test]
    fn a_word_broken_at_an_ordinary_hyphen_is_found_whole() {
        for hyphen in ['-', '\u{2010}', '\u{2011}'] {
            let first = format!("a hyphen{hyphen}");
            let whole = format!("hyphen{hyphen} ation");
            assert_eq!(found(&[&first, "ation rule"], "hyphenation"), [whole.as_str()]);
            // With a space of its own at the end of the line too.
            let spaced = format!("{first} ");
            assert_eq!(found(&[&spaced, "ation rule"], "hyphenation"), [whole.as_str()]);
        }
        let compound = ["a well-", "known fact"];
        for query in ["well-known", "wellknown"] {
            assert_eq!(found(&compound, query), ["well- known"]);
        }
        assert_eq!(found(&compound, "known fact"), ["known fact"]);
        assert_eq!(found(&["cafe\u{301}-", "bar"], "café-bar"), ["cafe\u{301}- bar"]);
        // A hyphen may also stand for a word left out, and then a space comes
        // after it, which finds the phrase whether or not the line breaks.
        let nachteile = ["Vor-", "und Nachteile, vor-", "und nachher"];
        assert_eq!(found(&nachteile, "Vor- und Nachteile"), ["Vor- und Nachteile"]);
        assert_eq!(found(&nachteile, "vor und"), ["Vor- und", "vor- und"]);
        assert_eq!(found(&nachteile, "Vor- und Nachteile, vor- und nachher").len(), 1);
        assert_eq!(found(&["pre- ", "and post-", "war"], "pre- and post-war").len(), 1);
        assert_eq!(found(&["pre-", "", "and post-war"], "pre- and post-war").len(), 1);
        // A soft hyphen is only ever there to split a word.
        assert_eq!(found(&["hyphen\u{AD}", "ation"], "hyphen ation"), Vec::<String>::new());
        // A dash after a space or a range is not a broken word.
        assert_eq!(found(&["red -", "green"], "red green"), ["red - green"]);
        assert_eq!(found(&["1990-", "1995"], "1990 1995"), ["1990- 1995"]);
    }

    #[test]
    fn text_without_spaces_is_found_across_lines() {
        assert_eq!(found(&["これは日本", "語の文章です"], "日本語"), ["日本 語"]);
        assert_eq!(found(&["これは日本 ", "語の文章です"], "日本語"), ["日本 語"]);
        assert_eq!(found(&["东西。中", "国人"], "中国"), ["中 国"]);
        // A mark that Hiragana and Katakana share, and one that decomposes.
        assert_eq!(found(&["コンピュー", "タ"], "コンピュータ"), ["コンピュー タ"]);
        assert_eq!(found(&["りん", "ごが"], "りんごが"), ["りん ごが"]);
        assert_eq!(found(&["ภาษา", "ไทย"], "ภาษาไทย"), ["ภาษา ไทย"]);
        // Korean has spaces, and so does a line break between scripts.
        assert_eq!(found(&["한국", "사람"], "한국 사람"), ["한국 사람"]);
        assert_eq!(found(&["使用", "Windows"], "使用 windows"), ["使用 Windows"]);
        // A space within a line is one the page shows.
        assert_eq!(found(&["日本 語"], "日本語"), Vec::<String>::new());
    }

    #[test]
    fn a_word_hyphenated_across_lines_has_an_area_per_line() {
        let pages = [page(&["a hyphen\u{AD}", "ation b"])];
        let hit = search(&pages, "hyphenation", 1).hits[0];
        assert_eq!(
            pages[0].areas(hit.start, hit.end),
            [
                Area { x: 10.0, y: 0.0, width: 35.0, height: 10.0 },
                Area { x: 0.0, y: 20.0, width: 25.0, height: 10.0 },
            ]
        );
    }

    #[test]
    fn a_phrase_across_a_hyphen_has_an_area_per_line_however_it_is_read() {
        let pages = [page(&["die Vor-", "und Nachteile"])];
        for query in ["vor- und", "vorund"] {
            let hit = search(&pages, query, 1).hits[0];
            assert_eq!(
                pages[0].areas(hit.start, hit.end),
                [
                    Area { x: 20.0, y: 0.0, width: 20.0, height: 10.0 },
                    Area { x: 0.0, y: 20.0, width: 15.0, height: 10.0 },
                ],
                "{query}"
            );
        }
    }

    #[test]
    fn every_word_on_a_page_can_be_found() {
        // Building each page also checks the index's invariants, in `finish`,
        // since tests run with debug assertions.
        let pages: [&[&str]; 10] = [
            &["hyphen\u{AD}", " ation"],
            &["abc ."],
            &["“ ”"],
            &["ab\u{AD}", "\u{AD}", "cd"],
            &["red – green"],
            &["GROẞE eﬃcient Straße"],
            &["Cafe\u{301}", "next"],
            &["sß ßs", "C# AT&T"],
            &["well- ", " known -", "fact"],
            &["日本 ", "。", "語 ー", "ab"],
        ];
        for lines in pages {
            let pages = [page(lines)];
            for word in pages[0].text.split(' ') {
                if normalize(word).is_some() {
                    let total = search(&pages, word, 1).total;
                    assert!(total > 0, "{word:?} not found in {lines:?}");
                }
            }
        }
    }

    #[test]
    fn a_snippet_shows_the_text_around_the_hit() {
        let text = "Beginning of the page with plenty of words before the word sought, then more.";
        let pages = [page(&[text])];
        let hit = search(&pages, "sought", 1).hits[0];
        let Snippet { before, found, after } = pages[0].snippet(hit.start, hit.end);
        assert_eq!(found, "sought");
        assert!(before.starts_with('…') && before.ends_with("the word "), "{before:?}");
        assert_eq!(after, ", then more.");
    }

    #[test]
    fn a_page_keeps_no_spare_room() {
        let line = "x".repeat(100);
        let page = page(&[line.as_str(); 25]);
        assert_eq!(page.text.capacity(), page.text.len());
        assert_eq!(page.folded.capacity(), page.folded.len());
        assert_eq!(page.origin.capacity(), page.origin.len());
        assert_eq!(page.hyphen_breaks.capacity(), page.hyphen_breaks.len());
        assert_eq!(page.glyph_of_byte.capacity(), page.glyph_of_byte.len());
        assert_eq!(page.byte_of_glyph.capacity(), page.byte_of_glyph.len());
        assert_eq!(page.glyphs.capacity(), page.glyphs.len());
        assert_eq!(page.lines.capacity(), page.lines.len());
    }

    #[test]
    fn a_page_without_text_is_empty() {
        assert!(page(&[]).is_empty());
        assert!(!page(&["x"]).is_empty());
    }
}
