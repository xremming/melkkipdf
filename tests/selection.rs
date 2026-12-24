#![cfg(feature = "testing")]

//! Selecting text with the pointer and copying it: a drag within a page,
//! across pages and across a spread, clicks for a word or a line, and the
//! keys that copy, select all and let go. Uses Slint's testing backend so the
//! tests run without a display.

mod common;

use std::time::Duration;

use common::{HELVETICA, Scratch, page_object, pointer, write_drawn_pdf, write_text_pdf};
use i_slint_backend_testing::mock_elapsed_time;
use melkkipdf::testing::{Harness, Tabs, selection_areas};
use slint::platform::{Key, WindowEvent};
use slint::{ComponentHandle, Model};

/// Where the harness's text sits on a page: lines start 72pt from the top,
/// 14pt tall and 20pt apart, and characters are 7pt wide from 72pt in. This
/// gives a point on the left half of a character, which a selection begins
/// or ends before.
fn at(line: usize, column: usize) -> (f32, f32) {
    (72.0 + column as f32 * 7.0 + 2.0, 72.0 + line as f32 * 20.0 + 7.0)
}

/// A point on the right half of a character, which a selection takes in.
fn after(line: usize, column: usize) -> (f32, f32) {
    let (x, y) = at(line, column);
    (x + 3.0, y)
}

/// The area of `count` characters from `column` on `line`.
fn area(line: usize, column: usize, count: usize) -> (f32, f32, f32, f32) {
    (72.0 + column as f32 * 7.0, 72.0 + line as f32 * 20.0, count as f32 * 7.0, 14.0)
}

fn indexed(pages: &[&[&str]]) -> Harness {
    let h = Harness::uniform(pages.len(), 600.0, 800.0);
    h.viewport(1000.0, 900.0);
    h.index_text(pages);
    h
}

/// Drags from one point to another on `page`, both in points from its
/// corner, and lets go.
fn drag(h: &Harness, page: usize, from: (f32, f32), to: (f32, f32)) {
    h.viewer.select_from(page, from.0, from.1);
    h.viewer.select_to(page, to.0, to.1);
    h.viewer.select_done();
}

#[test]
fn a_drag_selects_the_text_between_and_copies_it_by_the_line() {
    let h = indexed(&[&["the cat sat", "on the mat"]]);
    // From the 'c' of "cat" to the end of "the" on the next line.
    drag(&h, 0, at(0, 4), after(1, 5));
    assert_eq!(h.selection(0), [area(0, 4, 7), area(1, 0, 6)]);

    assert_eq!(h.viewer.selected_text().as_deref(), Some("cat sat\non the"));
}

#[test]
fn dragging_backwards_selects_the_same_text() {
    let h = indexed(&[&["the cat sat", "on the mat"]]);
    drag(&h, 0, after(1, 5), at(0, 4));
    assert_eq!(h.selection(0), [area(0, 4, 7), area(1, 0, 6)]);
}

#[test]
fn a_click_alone_selects_nothing() {
    let h = indexed(&[&["the cat sat"]]);
    drag(&h, 0, at(0, 4), at(0, 4));
    assert!(h.selection(0).is_empty());
    assert_eq!(h.viewer.selected_text(), None);
}

#[test]
fn a_second_click_selects_the_word_and_a_third_the_line() {
    let h = indexed(&[&["the cat sat", "on the mat"]]);
    let (x, y) = at(0, 5);
    h.viewer.select_from(0, x, y);
    h.viewer.select_done();
    h.viewer.select_from(0, x, y);
    h.viewer.select_done();
    assert_eq!(h.selection(0), [area(0, 4, 3)]);
    assert_eq!(h.viewer.selected_text().as_deref(), Some("cat"));

    h.viewer.select_from(0, x, y);
    h.viewer.select_done();
    assert_eq!(h.selection(0), [area(0, 0, 11)]);
    assert_eq!(h.viewer.selected_text().as_deref(), Some("the cat sat"));
}

#[test]
fn a_double_click_selects_the_word_from_either_half_of_its_letters() {
    // The last letter's right half is as near to the space after it, and at
    // the end of a line to the line break.
    let h = indexed(&[&["the cat sat", "on the mat"]]);
    for (line, column, word) in [(0, 4, "cat"), (0, 6, "cat"), (0, 10, "sat"), (1, 9, "mat")] {
        for (x, y) in [at(line, column), after(line, column)] {
            // A click elsewhere first, so that none of these is a third.
            drag(&h, 0, at(0, 0), at(0, 0));
            drag(&h, 0, (x, y), (x, y));
            drag(&h, 0, (x, y), (x, y));
            assert_eq!(h.viewer.selected_text().as_deref(), Some(word), "at {x}, {y}");
        }
    }
    // The space itself is still selected by a double click on it.
    let (x, y) = after(0, 3);
    drag(&h, 0, (x, y), (x, y));
    drag(&h, 0, (x, y), (x, y));
    assert_eq!(h.selection(0), [area(0, 3, 1)]);
}

#[test]
fn dragging_back_by_the_word_keeps_the_word_it_began_on() {
    let h = indexed(&[&["the cat sat"]]);
    // On the left half of the 'c', whose nearest place is before the word.
    let (x, y) = at(0, 4);
    drag(&h, 0, (x, y), (x, y));
    drag(&h, 0, (x, y), after(0, 2));
    assert_eq!(h.viewer.selected_text().as_deref(), Some("the cat"));
}

#[test]
fn dragging_by_the_word_takes_in_whole_words() {
    let h = indexed(&[&["the cat sat", "on the mat"]]);
    let (x, y) = at(0, 5);
    h.viewer.select_from(0, x, y);
    h.viewer.select_done();
    h.viewer.select_from(0, x, y);
    // Onto the 'm' of "mat", which is then taken in whole.
    let (to_x, to_y) = after(1, 7);
    h.viewer.select_to(0, to_x, to_y);
    h.viewer.select_done();
    assert_eq!(h.selection(0), [area(0, 4, 7), area(1, 0, 10)]);
    assert_eq!(h.viewer.selected_text().as_deref(), Some("cat sat\non the mat"));
}

#[test]
fn dragging_by_the_word_onto_a_letter_of_two_bytes_takes_in_its_word() {
    let h = indexed(&[&["hyvää päivää"]]);
    let (x, y) = at(0, 1);
    h.viewer.select_from(0, x, y);
    h.viewer.select_done();
    h.viewer.select_from(0, x, y);
    // Onto the first 'ä' of "päivää", the drag's end falling just past it.
    let (to_x, to_y) = after(0, 7);
    h.viewer.select_to(0, to_x, to_y);
    h.viewer.select_done();
    assert_eq!(h.selection(0), [area(0, 0, 12)]);
    assert_eq!(h.viewer.selected_text().as_deref(), Some("hyvää päivää"));
}

#[test]
fn a_drag_past_the_page_reaches_the_next_one() {
    let h = indexed(&[&["first page"], &["second page"]]);
    // Rows are a page's height plus the gap, which in points depends on the
    // density: the gap is in pixels.
    let row_pt = 800.0 + 16.0 / h.density();
    let (from_x, from_y) = at(0, 0);
    let (to_x, to_y) = at(0, 7);
    drag(&h, 0, (from_x, from_y), (to_x, to_y + row_pt));
    assert_eq!(h.selection(0), [area(0, 0, 10)]);
    assert_eq!(h.selection(1), [area(0, 0, 7)]);
    assert_eq!(h.viewer.selected_text().as_deref(), Some("first page\nsecond "));

    // Far below the last page is the end of its text.
    drag(&h, 0, (from_x, from_y), (5000.0, 5000.0));
    assert_eq!(h.selection(1), [area(0, 0, 11)]);
    assert_eq!(h.viewer.selected_text().as_deref(), Some("first page\nsecond page"));
}

#[test]
fn a_drag_across_a_spread_reaches_its_other_page() {
    let h = indexed(&[&["left page"], &["right page"]]);
    h.viewer.set_spread(melkkipdf::Spread::Odd);
    h.viewer.set_continuous(false);
    // The right page starts a page's width and the spread's gap, which is
    // in pixels, to the right.
    let right_pt = 600.0 + 4.0 / h.density();
    let (from_x, from_y) = at(0, 0);
    let (to_x, to_y) = at(0, 5);
    drag(&h, 0, (from_x, from_y), (to_x + right_pt, to_y));
    assert_eq!(h.selection(0), [area(0, 0, 9)]);
    assert_eq!(h.selection(1), [area(0, 0, 5)]);
    assert_eq!(h.viewer.selected_text().as_deref(), Some("left page\nright"));
}

#[test]
fn the_selection_survives_a_zoom_and_a_change_of_mode() {
    let h = indexed(&[&["the cat sat"]]);
    drag(&h, 0, at(0, 4), after(0, 6));
    h.viewer.zoom_in();
    h.viewer.set_continuous(false);
    assert_eq!(h.selection(0), [area(0, 4, 3)]);
}

#[test]
fn a_page_without_text_selects_nothing() {
    let h = indexed(&[&[]]);
    drag(&h, 0, at(0, 0), at(3, 0));
    assert!(h.selection(0).is_empty());
    assert_eq!(h.viewer.selected_text(), None);
}

/// Shows a window with a document of ten pages of text, and drags from the
/// first page to below the window's bottom edge, holding there until that
/// page has scrolled well out of view.
fn dragged_off_the_first_page() -> Tabs {
    let t = Tabs::new();
    t.open("a.pdf", 10);
    t.index_text(0, &[&["the cat sat"] as &[&str]; 10]);
    pointer::show(&t);
    let (x, y) = at(0, 4);
    pointer::press(&t, pointer::on_top_page(&t, x, y));
    pointer::move_to(&t, (500.0, 1000.0));
    for _ in 0..24 {
        pointer::pump(&t);
    }
    assert!(t.window.get_current_page() > 2, "the drag did not scroll the pages");
    assert!(t.window.get_current_page() < 9, "the drag ran to the end already");
    t
}

#[test]
fn a_drag_held_past_the_edge_ends_wherever_it_is_let_go_of() {
    let t = dragged_off_the_first_page();
    pointer::release(&t, (500.0, 1000.0));
    let (scrolled, text) = (t.window.get_scroll_y(), t.viewer(0).selected_text());
    for _ in 0..5 {
        pointer::pump(&t);
    }
    assert_eq!(t.window.get_scroll_y(), scrolled, "the pages scrolled on after the release");
    assert_eq!(t.viewer(0).selected_text(), text);

    // The pointer is let go of too, so moving it selects nothing more and
    // the next press reaches the page under it.
    pointer::move_to(&t, (500.0, 300.0));
    assert_eq!(t.viewer(0).selected_text(), text);
    pointer::press(&t, (500.0, 300.0));
    pointer::release(&t, (500.0, 300.0));
    assert_eq!(t.viewer(0).selected_text(), None);
}

#[test]
fn a_drag_goes_on_once_the_page_it_began_on_has_left_the_view() {
    let t = dragged_off_the_first_page();
    // Back into the view, a little way into the text of the page there.
    let (x, y) = after(0, 2);
    let (x, _) = pointer::on_top_page(&t, x, y);
    pointer::move_to(&t, (x, 450.0));
    let scrolled = t.window.get_scroll_y();
    pointer::pump(&t);
    assert_eq!(t.window.get_scroll_y(), scrolled, "the pages scrolled on inside the view");
    let pages = |t: &Tabs| {
        let text = t.viewer(0).selected_text().unwrap_or_default();
        (text.lines().count(), text)
    };
    let (before, _) = pages(&t);

    // The wheel still scrolls the pages under the drag, and the selection
    // reaches on to the page that comes under the pointer.
    pointer::wheel(&t, (x, 450.0), 0.0, -2400.0);
    pointer::pump(&t);
    let (scrolled_to, _) = pages(&t);
    assert!(scrolled_to > before, "the selection stayed at {scrolled_to} pages");

    // And back up, onto the first line of the page at the top of the view.
    let (x, y) = after(0, 2);
    let (x, y) = pointer::on_top_page(&t, x, y);
    let (_, all) = pages(&t);
    pointer::move_to(&t, (x, y));
    let (_, text) = pages(&t);
    assert!(all.starts_with(&text) && text.ends_with("the"), "selected {text:?}");
    pointer::release(&t, (x, y));
    assert_eq!(pages(&t).1, text);
}

#[test]
fn a_drag_goes_on_over_pages_wider_than_the_view_scrolled_across() {
    let t = Tabs::new();
    t.open("a.pdf", 10);
    t.index_text(0, &[&["the cat sat"] as &[&str]; 10]);
    pointer::show(&t);
    while t.window.get_density() * 600.0 < 1300.0 {
        t.viewer(0).zoom_in();
    }
    t.window.set_scroll_x(-60.0);
    pointer::pump(&t);
    let (x, y) = at(0, 4);
    let from = pointer::on_top_page(&t, x, y);
    pointer::press(&t, from);
    for _ in 0..4 {
        pointer::wheel(&t, from, 0.0, -2000.0);
        pointer::pump(&t);
    }
    let (x, y) = after(0, 2);
    pointer::move_to(&t, pointer::on_top_page(&t, x, y));
    let text = t.viewer(0).selected_text().unwrap_or_default();
    assert!(text.starts_with("cat sat\nthe cat sat\n") && text.ends_with("\nthe"), "{text:?}");
}

#[test]
fn opening_the_menu_ends_a_drag() {
    let t = Tabs::new();
    t.open("a.pdf", 1);
    t.index_text(0, &[&["the cat sat"]]);
    pointer::show(&t);
    let place = |(x, y): (f32, f32)| pointer::on_top_page(&t, x, y);
    pointer::press(&t, place(at(0, 0)));
    pointer::move_to(&t, place(after(0, 2)));
    pointer::press_right(&t, place(after(0, 2)));
    pointer::move_to(&t, place(after(0, 6)));
    // What was dragged over so far is what the menu copies.
    assert_eq!(t.viewer(0).selected_text().as_deref(), Some("the"));
}

#[test]
fn a_pinch_on_the_trackpad_does_not_end_a_drag() {
    for continuous in [false, true] {
        let t = Tabs::new();
        t.open("a.pdf", 2);
        t.index_text(0, &[&["the cat sat"], &[]]);
        pointer::show(&t);
        t.viewer(0).set_continuous(continuous);
        pointer::pump(&t);
        let place = |(x, y): (f32, f32)| pointer::on_top_page(&t, x, y);
        let density = t.window.get_density();
        pointer::press(&t, place(at(0, 0)));
        pointer::move_to(&t, place(after(0, 2)));
        pointer::pinch(&t, place(after(0, 2)));
        assert_eq!(t.window.get_density(), density, "the pinch zoomed during the drag");
        let selected = || t.viewer(0).selected_text();
        pointer::move_to(&t, place(after(0, 6)));
        assert_eq!(selected().as_deref(), Some("the cat"), "continuous: {continuous}");
        pointer::pinch(&t, place(after(0, 6)));
        assert_eq!(t.window.get_density(), density, "another pinch zoomed during the drag");
        pointer::release(&t, place(after(0, 6)));

        // Let go of, it neither goes on nor keeps the next press from the page.
        pointer::move_to(&t, place(after(0, 9)));
        assert_eq!(selected().as_deref(), Some("the cat"));
        pointer::press(&t, place(at(0, 4)));
        pointer::move_to(&t, place(after(0, 6)));
        pointer::release(&t, place(after(0, 6)));
        assert_eq!(selected().as_deref(), Some("cat"));
    }
}

#[test]
fn a_tab_in_the_background_ends_its_drag() {
    let t = Tabs::new();
    t.open("a.pdf", 10);
    t.open("b.pdf", 10);
    t.window.invoke_select_tab(0);
    t.index_text(0, &[&["the cat sat"] as &[&str]; 10]);
    let viewer = t.viewer(0);
    viewer.set_viewport(1000.0, 900.0);
    let (x, y) = at(0, 0);
    viewer.select_from(0, x, y);
    viewer.select_to(0, x, 1000.0);
    let reached = viewer.selected_text();

    t.window.invoke_select_tab(1);
    for _ in 0..20 {
        mock_elapsed_time(Duration::from_millis(50));
    }
    assert_eq!(viewer.selected_text(), reached, "the drag went on in the background");
    t.window.invoke_select_tab(0);
    assert_eq!(viewer.reading_page(), 0);
    // The button let go of over the other tab is not still held here.
    viewer.select_to(0, x, 100.0);
    assert_eq!(viewer.selected_text(), reached);
}

#[test]
fn scrolling_across_during_a_drag_takes_its_end_along() {
    let h = indexed(&[&["the cat sat"]]);
    h.viewer.set_continuous(false);
    while h.density() * 600.0 < 1200.0 {
        h.viewer.zoom_in();
    }
    let (x, y) = at(0, 0);
    h.viewer.select_from(0, x, y);
    let (x, y) = after(0, 2);
    h.viewer.select_to(0, x, y);
    assert_eq!(h.selection(0), [area(0, 0, 3)]);
    // Four characters' worth, with the wheel and with Shift held on it.
    h.viewer.select_scroll(-14.0 * h.density(), 0.0, false);
    assert_eq!(h.selection(0), [area(0, 0, 5)]);
    h.viewer.select_scroll(0.0, -14.0 * h.density(), true);
    assert_eq!(h.selection(0), [area(0, 0, 7)]);
    // The page goes no further than its edge, and nor does the drag.
    h.viewer.select_scroll(5000.0, 0.0, false);
    assert_eq!(h.selection(0), [area(0, 0, 3)]);
}

fn press(t: &Tabs, key: impl Into<slint::SharedString> + Clone, control: bool) {
    let window = t.window.window();
    if control {
        window.dispatch_event(WindowEvent::KeyPressed { text: Key::Control.into() });
    }
    window.dispatch_event(WindowEvent::KeyPressed { text: key.clone().into() });
    window.dispatch_event(WindowEvent::KeyReleased { text: key.into() });
    if control {
        window.dispatch_event(WindowEvent::KeyReleased { text: Key::Control.into() });
    }
}

#[test]
fn the_keys_copy_select_all_and_let_go() {
    let t = Tabs::new();
    t.open("a.pdf", 2);
    t.index_text(0, &[&["the cat sat"], &["on the mat"]]);
    let viewer = t.viewer(0);
    let (x, y) = at(0, 4);
    viewer.select_from(0, x, y);
    let (x, y) = after(0, 6);
    viewer.select_to(0, x, y);
    viewer.select_done();

    press(&t, "c", true);
    assert_eq!(t.copied(), "cat");

    press(&t, "a", true);
    assert_eq!(selection_areas(&t.window, 0), [area(0, 0, 11)]);
    assert_eq!(selection_areas(&t.window, 1), [area(0, 0, 10)]);
    press(&t, "c", true);
    assert_eq!(t.copied(), "the cat sat\non the mat");

    press(&t, Key::Escape, false);
    assert!(selection_areas(&t.window, 0).is_empty());
    assert!(selection_areas(&t.window, 1).is_empty());
    // Nothing to copy leaves the clipboard as it was.
    press(&t, "c", true);
    assert_eq!(t.copied(), "the cat sat\non the mat");
}

#[test]
fn a_real_documents_text_is_selected_where_it_is_drawn() {
    let directory = Scratch::new("selection-real");
    let path = directory.join("book.pdf");
    write_text_pdf(&path, &[&["All aboard the Orient Express", "bound for Istanbul"]]);

    let t = Tabs::new();
    t.open_file(&path);
    t.finish_indexing();
    let viewer = t.viewer(0);
    // Helvetica at 12pt: "All aboard the " is about 80pt wide from 72pt in,
    // and the baseline of the first line is 84pt from the top. A drag from
    // the 'O' of "Orient" to the end of the second line.
    viewer.select_from(0, 151.0, 80.0);
    viewer.select_to(0, 400.0, 100.0);
    viewer.select_done();
    assert_eq!(viewer.selected_text().as_deref(), Some("Orient Express\nbound for Istanbul"));

    let areas = selection_areas(&t.window, 0);
    assert_eq!(areas.len(), 2, "one area per line: {areas:?}");
    assert!((145.0..160.0).contains(&areas[0].0), "the first area starts at {}", areas[0].0);
    assert!((70.0..90.0).contains(&areas[0].1), "the first area is at {}", areas[0].1);
    assert!((70.0..74.0).contains(&areas[1].0), "the second area starts at {}", areas[1].0);
}

#[test]
fn text_running_up_the_page_is_found_and_selected_by_the_word() {
    // Two lines turned a quarter to the left, as a wide table on an upright
    // page is, their baselines 200 and 220pt from the left and each starting
    // 492pt from the page's top, beside an upright line.
    let contents = "BT /F1 12 Tf 0 1 -1 0 200 300 Tm (alpha beta gamma) Tj ET \
                    BT /F1 12 Tf 0 1 -1 0 220 300 Tm (delta epsilon zeta eta theta) Tj ET \
                    BT /F1 12 Tf 300 400 Td (upright) Tj ET";
    let directory = Scratch::new("selection-turned");
    let path = directory.join("table.pdf");
    write_drawn_pdf(&path, &[contents], &[], HELVETICA);
    let t = Tabs::new();
    t.open_file(&path);
    t.finish_indexing();
    let viewer = t.viewer(0);

    // "alpha " is 33pt long at 12pt and "beta" 23pt, going up from there.
    viewer.search_edited("beta");
    let row = t.window.get_rows().row_data(0).unwrap();
    let hit = row.left.highlights.row_data(0).expect("no outline");
    assert!((432.0..440.0).contains(&hit.y), "the outline is at {}", hit.y);
    assert!((20.0..27.0).contains(&hit.height), "the outline is {} tall", hit.height);
    assert!(hit.x > 180.0 && hit.x + hit.width < 210.0, "{} by {}", hit.x, hit.width);

    // A drag up the line, from the left half of the 'b' to the right of 'a'.
    let select = |from: (f32, f32), to: (f32, f32)| {
        viewer.select_from(0, from.0, from.1);
        viewer.select_to(0, to.0, to.1);
        viewer.select_done();
        viewer.selected_text()
    };
    assert_eq!(select((196.0, 458.0), (196.0, 437.0)).as_deref(), Some("beta"));
    let areas = selection_areas(&t.window, 0);
    assert_eq!(areas.len(), 1, "{areas:?}");
    assert!((20.0..27.0).contains(&areas[0].3), "the selection is {} tall", areas[0].3);
    // Past the end of the line is its end, though the next line goes on.
    assert_eq!(select((196.0, 458.0), (196.0, 350.0)).as_deref(), Some("beta gamma"));
    // Upright text beside it is as easy to reach as ever.
    assert_eq!(select((295.0, 388.0), (400.0, 388.0)).as_deref(), Some("upright"));
}

/// Opens a page drawn by `contents` with a font whose letters A to E stand for
/// "שלוםע", each 10pt wide, so that the document needs no font of its own.
fn open_hebrew(name: &str, contents: &str) -> Tabs {
    let letters = [('A', "05E9"), ('B', "05DC"), ('C', "05D5"), ('D', "05DD"), ('E', "05E2")];
    let mapped: String =
        letters.iter().map(|(code, to)| format!("<{:02X}> <{to}>\n", *code as u32)).collect();
    let cmap = format!(
        "/CIDInit /ProcSet findresource begin 12 dict begin begincmap \
         /CMapName /Hebrew def /CMapType 2 def \
         1 begincodespacerange <00> <FF> endcodespacerange \
         {} beginbfchar\n{mapped}endbfchar endcmap end end",
        letters.len()
    );
    let directory = Scratch::new(name);
    let path = directory.join("hebrew.pdf");
    // The second page only carries the mapping, as its content stream.
    let font = format!(
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /FirstChar 65 /LastChar 69 \
         /Widths [833 833 833 833 833] /ToUnicode {} 0 R >>",
        page_object(1) + 1
    );
    write_drawn_pdf(&path, &[contents, &cmap], &[], &font);
    let t = Tabs::new();
    t.open_file(&path);
    t.finish_indexing();
    t
}

#[test]
fn hebrew_is_selected_from_its_first_letter_to_its_last() {
    // "שלום עולם", each letter drawn left of the one before as Hebrew is, with
    // a gap of 4pt between the words.
    let mut contents = String::from("BT /F1 12 Tf");
    for (index, letter) in "ABCDECBD".chars().enumerate() {
        let x = 200 - index * 10 - if index >= 4 { 4 } else { 0 };
        contents.push_str(&format!(" 1 0 0 1 {x} 700 Tm ({letter}) Tj"));
    }
    contents.push_str(" ET");
    let t = open_hebrew("selection-hebrew", &contents);
    let viewer = t.viewer(0);
    let select = |from: f32, to: f32| {
        viewer.select_from(0, from, 88.0);
        viewer.select_to(0, to, 88.0);
        viewer.select_done();
        viewer.selected_text()
    };
    // From the right half of the second word's first letter to the left half
    // of it, which takes in that letter alone.
    assert_eq!(select(164.0, 157.0).as_deref(), Some("ע"));
    // From past the right edge of the line to past the left one.
    assert_eq!(select(300.0, 50.0).as_deref(), Some("שלום עולם"));
    assert_eq!(select(164.0, 127.0).as_deref(), Some("עולם"));
}

#[test]
fn hebrew_drawn_from_left_to_right_is_read_from_right_to_left() {
    // Many programs draw a line of it as it is seen, last letter first.
    let contents = "BT /F1 12 Tf 126 700 Td (DBCE) Tj 44 0 Td (DCBA) Tj ET";
    let t = open_hebrew("selection-hebrew-seen", contents);
    t.viewer(0).select_from(0, 300.0, 88.0);
    t.viewer(0).select_to(0, 50.0, 88.0);
    t.viewer(0).select_done();
    assert_eq!(t.viewer(0).selected_text().as_deref(), Some("שלום עולם"));
    t.window.invoke_search_edited("עולם".into());
    assert_eq!(t.window.get_search_status(), "1 match.");
}
