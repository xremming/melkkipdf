#![cfg(feature = "testing")]

//! Searching a document's text from the sidebar on the right: results as the
//! query is typed, stepping between hits, and the index filling in behind
//! it. Uses Slint's testing backend so the tests run without a display.

mod common;

use std::time::Duration;

use common::{Scratch, write_drawn_pdf, write_linked_pdf, write_text_pdf};
use i_slint_backend_testing::{AccessibleRole, ElementHandle};
use melkkipdf::SearchMode;
use melkkipdf::testing::{EmbeddingModel, Harness, Tabs};
use slint::platform::{Key, PointerEventButton, WindowEvent};
use slint::{ComponentHandle, Model};

/// A 20 page document whose text mentions the Orient Express on pages 4, 8
/// and 13, the last far down its page.
fn book() -> Vec<Vec<&'static str>> {
    let mut pages: Vec<Vec<&str>> = vec![vec!["Nothing to see on this page"]; 20];
    pages[0] = vec!["Introduction"];
    pages[3] = vec!["The Orient Express leaves Paris"];
    pages[7] = vec!["Orient", "Express, again across a line"];
    let mut page_13 = vec!["filler line"; 30];
    page_13.push("the orient express at last");
    pages[12] = page_13;
    pages
}

fn indexed(pages: &[Vec<&str>]) -> Harness {
    let h = Harness::uniform(pages.len(), 600.0, 800.0);
    h.viewport(1000.0, 900.0);
    let pages: Vec<&[&str]> = pages.iter().map(Vec::as_slice).collect();
    h.index_text(&pages);
    h
}

fn wait(milliseconds: u64) {
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(milliseconds));
}

fn status(h: &Harness) -> String {
    h.window.get_search_status().into()
}

#[test]
fn typing_lists_every_hit_and_goes_to_the_first() {
    let h = indexed(&book());
    h.viewer.search_edited("orient express");
    assert_eq!(h.result_pages(), [3, 7, 12]);
    assert_eq!(status(&h), "3 matches.");
    assert_eq!(h.window.get_search_current(), 0);
    assert_eq!(h.current_page(), 4, "the view did not move to the first hit");

    let result = h.window.get_search_results().row_data(1).unwrap();
    assert_eq!(result.found, "Orient Express");
    assert_eq!(result.after, ", again across a line");
}

#[test]
fn the_first_hit_is_the_one_from_the_page_being_read() {
    let h = indexed(&book());
    h.viewer.go_to_page("10");
    h.viewer.search_edited("orient");
    assert_eq!(h.window.get_search_current(), 2);
    assert_eq!(h.current_page(), 13);
}

/// A 60 page document with 100 't's on every page, so that one 't' has more
/// hits than are listed, and with "train" on pages 1, 38 and 50.
fn timetable() -> Vec<Vec<&'static str>> {
    const FILLER: &str = "tttttttttttttttttttttttttttttttttttttttttttttttttt";
    let mut pages = vec![vec![FILLER, FILLER]; 60];
    for page in [0, 37, 49] {
        pages[page].push("train");
    }
    pages
}

#[test]
fn a_common_first_letter_does_not_lose_the_readers_place() {
    let h = indexed(&timetable());
    h.viewer.go_to_page("40");
    h.viewer.search_edited("t");
    assert_eq!(h.current_page(), 40);
    // The list is cut short on both sides of the hit gone to.
    assert_eq!(h.window.get_search_results().row_count(), 2000);
    assert_eq!(status(&h), "6003 matches, showing 2000 from page 30.");
    let current = h.window.get_search_current() as usize;
    assert_eq!(h.window.get_search_results().row_data(current).unwrap().page, 39);
    h.viewer.search_step(-1);
    assert_eq!(h.current_page(), 39, "the hit before was not listed");
}

#[test]
fn hits_past_the_most_listed_are_listed_up_to_the_last() {
    let h = indexed(&timetable());
    h.viewer.go_to_page("60");
    h.viewer.search_edited("t");
    assert_eq!(h.current_page(), 60);
    assert_eq!(h.window.get_search_results().row_count(), 2000);
    assert_eq!(h.result_pages().last(), Some(&59));

    let h = indexed(&timetable());
    h.viewer.search_edited("t");
    assert_eq!(status(&h), "6003 matches, showing the first 2000.");
}

/// Presses on the page being read and turns the wheel until the view is `pages`
/// further down, with the button still held.
fn drag_down(h: &Harness, pages: i32) {
    let page = h.current_page();
    h.viewer.select_from(page as usize - 1, 74.0, 79.0);
    while h.current_page() < page + pages {
        h.viewer.select_scroll(0.0, -400.0, false);
    }
}

#[test]
fn every_edit_searches_from_where_the_query_was_begun() {
    let h = indexed(&timetable());
    h.viewer.go_to_page("36");
    // "tra" goes to page 38. Taking it back and typing on must not search
    // from there, nor must a query that is found only further on.
    for (query, page) in [("tra", 38), ("t", 36), ("train", 38)] {
        h.viewer.search_edited(query);
        wait(150);
        assert_eq!(h.current_page(), page, "after {query:?}");
    }

    // Moving on, by stepping or otherwise, is where the next edit searches
    // from.
    h.viewer.search_step(1);
    assert_eq!(h.current_page(), 50);
    h.viewer.search_edited("trai");
    wait(150);
    assert_eq!(h.current_page(), 50);
    h.viewer.go_to_page("20");
    h.viewer.search_edited("train");
    wait(150);
    assert_eq!(h.current_page(), 38);
    h.viewer.nav_page(1);
    h.viewer.search_edited("trai");
    wait(150);
    assert_eq!(h.current_page(), 50);

    // So is scrolling on with a drag.
    h.viewer.go_to_page("30");
    h.viewer.search_edited("train");
    wait(150);
    assert_eq!(h.current_page(), 38);
    drag_down(&h, 5);
    let dragged_to = h.current_page();
    assert!((41..50).contains(&dragged_to), "dragged to page {dragged_to}");
    h.viewer.select_done();
    h.viewer.search_edited("trai");
    wait(150);
    assert_eq!(h.current_page(), 50);

    // An emptied field begins a new query, from the page now being read.
    h.viewer.search_edited("");
    wait(150);
    h.viewer.search_edited("t");
    wait(150);
    assert_eq!(h.current_page(), 50);
}

#[test]
fn a_search_does_not_wrap_round_until_every_page_is_indexed() {
    let mut pages = vec![vec!["nothing"]; 20];
    pages[2] = vec!["needle"];
    pages[16] = vec!["needle"];
    let slices: Vec<&[&str]> = pages.iter().map(Vec::as_slice).collect();
    let begin = || {
        let h = Harness::uniform(20, 600.0, 800.0);
        h.viewport(1000.0, 900.0);
        h.viewer.go_to_page("15");
        h.index_text_from(0, &slices[..5]);
        h.viewer.search_edited("needle");
        assert_eq!(h.current_page(), 15, "the view went back to an earlier hit");
        assert_eq!(status(&h), "1 match so far.");
        assert_eq!(h.window.get_search_current(), -1);
        h
    };
    let h = begin();
    // Asking for the next hit does not go back either.
    h.viewer.search_step(1);
    assert_eq!(h.current_page(), 15);
    h.index_text_from(5, &slices[5..]);
    wait(150);
    assert_eq!(h.current_page(), 17);
    assert_eq!(h.window.get_search_current(), 1);

    // The reader moving on by hand is not pulled to the hit found later.
    let h = begin();
    h.viewer.go_to_page("8");
    h.index_text_from(5, &slices[5..]);
    wait(150);
    assert_eq!(h.current_page(), 8);

    // Nor is a drag that has scrolled on.
    let h = begin();
    drag_down(&h, 1);
    let dragged_to = h.current_page();
    h.index_text_from(5, &slices[5..]);
    wait(150);
    assert_eq!(h.current_page(), dragged_to);

    // With nothing from the page on, the search wraps round at the end.
    let h = begin();
    h.index_text_from(5, &[&["nothing"][..]; 15]);
    wait(150);
    assert_eq!(h.current_page(), 3);
}

#[test]
fn hits_are_outlined_on_their_pages() {
    let h = indexed(&book());
    h.viewer.search_edited("orient express");
    // The current hit, then one broken over two lines, then an ordinary one.
    assert_eq!(h.highlights(3), [(72.0, true)]);
    assert_eq!(h.highlights(7), [(72.0, false), (92.0, false)]);
    assert_eq!(h.highlights(12), [(672.0, false)]);
    assert!(h.highlights(0).is_empty());

    h.viewer.search_step(1);
    assert_eq!(h.highlights(3), [(72.0, false)]);
    assert_eq!(h.highlights(7), [(72.0, true), (92.0, true)]);

    // Clearing the query clears everything.
    h.viewer.search_edited("");
    wait(150);
    assert!(h.highlights(7).is_empty());
    assert!(h.result_pages().is_empty());
    assert_eq!(status(&h), "");
}

#[test]
fn hits_on_the_same_page_are_listed_under_one_heading() {
    let h = indexed(&book());
    h.viewer.search_edited("line");
    // One hit on page 8, then 30 on page 13, where only the first carries
    // the page's heading and count.
    let results = h.window.get_search_results();
    let page_hits: Vec<i32> = results.iter().map(|r| r.page_hits).collect();
    let mut expected = vec![1, 30];
    expected.resize(31, 0);
    assert_eq!(page_hits, expected);
    assert_eq!(h.result_pages()[1..], [12; 30]);

    // The rows still stand for single hits, so picking one goes to that hit.
    h.viewer.go_to_search_result(5);
    assert_eq!(h.window.get_search_current(), 5);
    assert_eq!(h.current_page(), 13);
}

#[test]
fn stepping_goes_round_the_hits_both_ways() {
    let h = indexed(&book());
    h.viewer.search_edited("orient");
    let mut pages = Vec::new();
    for _ in 0..3 {
        h.viewer.search_step(1);
        pages.push(h.current_page());
    }
    assert_eq!(pages, [8, 13, 4]);
    h.viewer.search_step(-1);
    assert_eq!(h.current_page(), 13);
    assert_eq!(h.window.get_search_current(), 2);
}

#[test]
fn picking_a_result_goes_to_it() {
    let h = indexed(&book());
    h.viewer.search_edited("orient");
    h.viewer.go_to_search_result(2);
    assert_eq!(h.current_page(), 13);
    assert_eq!(h.window.get_search_current(), 2);
}

#[test]
fn a_hit_far_down_a_page_is_scrolled_into_view() {
    let h = indexed(&book());
    h.viewer.fit_width();
    h.viewer.search_edited("at last");
    assert_eq!(h.current_page(), 13);

    // In continuous mode the view starts below the page's top, so the hit
    // is in view.
    h.viewer.go_to_page("13");
    let page_top = -h.scroll_y();
    h.viewer.search_step(1);
    assert!(-h.scroll_y() > page_top, "the view stayed at the top of the page");

    // In paged mode the page is scrolled within.
    h.viewer.set_continuous(false);
    h.viewer.search_step(1);
    assert!(h.window.get_paged_offset_y() < 0.0, "the page was not scrolled to the hit");
}

#[test]
fn a_hit_beside_the_view_of_a_zoomed_page_is_scrolled_into_view() {
    // Hits at the left and right of a page that is 1600 pixels wide in a view
    // of 1000, and one after a page's width in a spread twice that.
    let mut line = " ".repeat(65);
    line.replace_range(0..4, "left");
    line.push_str("right");
    let h = indexed(&[vec![line.as_str()], vec![line.as_str()]]);
    for _ in 0..20 {
        if h.density() < 8.0 / 3.0 - 0.01 {
            h.viewer.zoom_in();
        }
    }
    let density = h.density();
    let page_w = 600.0 * density;
    assert!(page_w > 1500.0, "the page is only {page_w} wide");
    // From the left edge of the view to the column's.
    let column = |column: f32, content_x: f32| content_x + (72.0 + column * 7.0) * density;
    let in_view = |x0: f32, x1: f32| assert!(x0 >= 0.0 && x1 <= 1000.0, "{x0} to {x1}");

    // The list centres its rows, which here are as wide as its content.
    h.viewer.search_edited("right");
    let right = h.window.get_scroll_x();
    in_view(column(65.0, right), column(70.0, right));
    h.viewer.search_edited("left");
    wait(150);
    let left = h.window.get_scroll_x();
    in_view(column(0.0, left), column(4.0, left));
    // A hit in view already leaves the view as it is across.
    h.window.set_scroll_x(-30.0);
    h.viewer.search_step(1);
    assert_eq!(h.window.get_scroll_x(), -30.0);

    h.viewer.set_continuous(false);
    h.viewer.search_edited("right");
    wait(150);
    let offset = h.window.get_paged_offset_x();
    in_view(column(65.0, offset), column(70.0, offset));
    h.viewer.search_edited("left");
    wait(150);
    assert_eq!(h.window.get_paged_offset_x(), 0.0);

    // On the right page of a spread, past the left one and the gap of 4px.
    h.viewer.set_spread(melkkipdf::Spread::Odd);
    h.viewer.search_edited("right");
    wait(150);
    h.viewer.go_to_search_result(1);
    let offset = h.window.get_paged_offset_x() + page_w + 4.0;
    in_view(column(65.0, offset), column(70.0, offset));
}

#[test]
fn typing_searches_at_once_then_at_most_every_interval() {
    let h = indexed(&book());
    h.viewer.search_edited("i");
    let first = status(&h);
    assert!(first.ends_with("matches."), "the first keystroke did not search: {first:?}");

    // Keys in quick succession wait for the interval, and the search that
    // then runs is for the latest query.
    h.viewer.search_edited("in");
    h.viewer.search_edited("int");
    assert_eq!(status(&h), first);
    wait(150);
    assert_eq!(status(&h), "1 match.");
    assert_eq!(h.result_pages(), [0]);
}

#[test]
fn a_long_query_already_searches_while_it_is_typed() {
    let h = indexed(&book());
    h.viewer.search_edited("o");
    let first_letter = status(&h);
    // Typing steadily, a key every 40ms, never pauses long enough for a
    // search that waits for typing to stop, yet the results already move on
    // from the first letter.
    for query in ["or", "ori", "orie", "orien"] {
        wait(40);
        h.viewer.search_edited(query);
    }
    assert_ne!(status(&h), first_letter, "no search ran while typing");
    assert_eq!(status(&h), "3 matches.");
}

#[test]
fn hits_fill_in_as_the_index_grows() {
    let pages = book();
    let h = Harness::uniform(pages.len(), 600.0, 800.0);
    h.viewport(1000.0, 900.0);
    let slices: Vec<&[&str]> = pages.iter().map(Vec::as_slice).collect();
    h.index_text_from(0, &slices[..5]);
    assert_eq!(status(&h), "Indexing for search, 5 of 20 pages.");

    h.viewer.search_edited("orient");
    assert_eq!(status(&h), "1 match so far.");
    h.index_text_from(5, &slices[5..]);
    wait(150);
    assert_eq!(status(&h), "3 matches.");
    assert_eq!(h.result_pages(), [3, 7, 12]);
}

#[test]
fn a_scanned_document_says_it_has_no_text() {
    let h = indexed(&vec![Vec::new(); 5]);
    assert_eq!(status(&h), "This document has no searchable text.");
    h.viewer.search_edited("anything");
    assert_eq!(status(&h), "This document has no searchable text.");
}

/// Presses and releases `key`, with Control held when `control`.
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

fn shown() -> Tabs {
    let t = Tabs::new();
    t.open("a.pdf", 5);
    t.window.window().set_size(slint::LogicalSize::new(1200.0, 800.0));
    t.window.show().unwrap();
    t
}

#[test]
fn ctrl_f_opens_the_sidebar_with_the_cursor_in_its_field() {
    let t = shown();
    assert!(!t.window.get_search_open());
    press(&t, "f", true);
    assert!(t.window.get_search_open());

    for key in ["o", "k"] {
        press(&t, key, false);
    }
    assert_eq!(t.window.get_search_text(), "ok", "typing did not reach the search field");

    // Esc hands the keys back to the document, where C switches modes.
    press(&t, Key::Escape, false);
    press(&t, "c", false);
    assert!(!t.window.get_continuous());
    assert_eq!(t.window.get_search_text(), "ok");
}

#[test]
fn ctrl_f_in_the_field_closes_the_sidebar() {
    let t = shown();
    press(&t, "f", true);
    press(&t, "f", true);
    assert!(!t.window.get_search_open(), "Ctrl+F in the field left the sidebar open");

    // The keys are back with the document, where C switches modes.
    press(&t, "c", false);
    assert!(!t.window.get_continuous());
    assert_eq!(t.window.get_search_text(), "");
}

#[test]
fn text_input_is_active_only_while_the_cursor_is_in_a_field() {
    // What macOS is told, so its Caps Lock indicator leaves with the cursor.
    let t = shown();
    assert!(!t.window.get_text_input_active());
    press(&t, "f", true);
    assert!(t.window.get_text_input_active());
    press(&t, "f", true);
    assert!(!t.window.get_text_input_active(), "closing the sidebar left the field active");

    press(&t, "f", true);
    press(&t, Key::Escape, false);
    assert!(!t.window.get_text_input_active(), "Esc left the field active");
}

#[test]
fn ctrl_f_selects_the_query_so_typing_replaces_it() {
    let t = shown();
    press(&t, "f", true);
    for key in ["o", "k"] {
        press(&t, key, false);
    }
    press(&t, Key::Escape, false);
    press(&t, "f", true);
    press(&t, "x", false);
    assert_eq!(t.window.get_search_text(), "x", "typing did not replace the query");
}

#[test]
fn clicking_the_document_hands_the_keys_back_to_it() {
    for continuous in [true, false] {
        let t = shown();
        t.viewer(0).set_continuous(continuous);
        press(&t, "f", true);
        press(&t, "o", false);

        let content = ElementHandle::find_by_element_id(&t.window, "MainWindow::content")
            .next()
            .expect("no page area");
        content.mock_single_click(PointerEventButton::Left);
        // With the keys back at the document, C switches modes and typing no
        // longer reaches the field.
        press(&t, "c", false);
        assert_ne!(t.window.get_continuous(), continuous, "the keys stayed with the field");
        assert_eq!(t.window.get_search_text(), "o");
        assert!(t.window.get_search_open(), "the click closed the sidebar");
    }
}

#[test]
fn ctrl_f_after_esc_goes_back_to_the_field() {
    let t = shown();
    press(&t, "f", true);
    press(&t, Key::Escape, false);
    press(&t, "f", true);
    assert!(t.window.get_search_open(), "Ctrl+F in the document closed the sidebar");

    press(&t, "o", false);
    assert_eq!(t.window.get_search_text(), "o", "typing did not reach the search field");
}

#[test]
fn the_clear_button_empties_the_query_and_keeps_the_cursor_in_the_field() {
    let directory = Scratch::new("search-clear");
    let path = directory.join("book.pdf");
    write_text_pdf(&path, &[&["Once upon a time"]]);
    let t = Tabs::new();
    t.open_file(&path);
    t.finish_indexing();
    t.window.window().set_size(slint::LogicalSize::new(1200.0, 800.0));
    t.window.show().unwrap();

    let clear_button =
        || ElementHandle::find_by_element_id(&t.window, "MainWindow::search-clear").next();
    press(&t, "f", true);
    assert!(clear_button().is_none(), "an empty field has a clear button");

    press(&t, "o", false);
    assert_eq!(t.window.get_search_results().row_count(), 2);
    let button = clear_button().expect("no clear button once there is a query");
    button.invoke_accessible_default_action();
    assert_eq!(t.window.get_search_text(), "");
    assert!(clear_button().is_none(), "the clear button stayed after clearing");
    // Clearing is an edit like any other, so it waits out the interval since
    // the search before it.
    wait(100);
    assert_eq!(t.window.get_search_results().row_count(), 0);
    assert_eq!(t.window.get_search_status(), "");

    press(&t, "k", false);
    assert_eq!(t.window.get_search_text(), "k", "typing did not go on in the field");
}

/// Opens a real document with `pages` of text and shows it, with its text
/// indexed for search.
fn shown_with_text(name: &str, pages: &[&[&str]]) -> (Scratch, Tabs) {
    let directory = Scratch::new(name);
    let path = directory.join("book.pdf");
    write_text_pdf(&path, pages);
    let t = Tabs::new();
    t.open_file(&path);
    t.finish_indexing();
    t.window.window().set_size(slint::LogicalSize::new(1200.0, 800.0));
    t.window.show().unwrap();
    (directory, t)
}

#[test]
fn a_query_typed_while_the_document_loads_is_searched_once_it_has() {
    let directory = Scratch::new("search-loading");
    let path = directory.join("book.pdf");
    write_text_pdf(&path, &[&["Chapter one"], &["The end"]]);
    let t = Tabs::new();
    t.open("a.pdf", 5);
    t.viewer(0).set_search_mode(SearchMode::Meaning);
    t.window.window().set_size(slint::LogicalSize::new(1200.0, 800.0));
    t.window.show().unwrap();

    t.start_opening(&path);
    assert_eq!(t.window.get_search_mode(), 0, "the last tab's mode stayed for the new one");
    press(&t, "f", true);
    for key in ["e", "n", "d"] {
        press(&t, key, false);
    }
    t.finish_loading();
    assert_eq!(t.window.get_search_text(), "end", "loading emptied the field");
    t.finish_indexing();
    wait(150);
    assert_eq!(t.window.get_search_status(), "1 match.");
    assert_eq!(t.window.get_current_page(), 2);

    // The kind of search picked meanwhile is kept too.
    let other = directory.join("other.pdf");
    write_text_pdf(&other, &[&["Introduction"]]);
    t.start_opening(&other);
    assert_eq!(t.window.get_search_text(), "");
    press_shifted(&t, "F");
    t.finish_loading();
    assert_eq!(t.window.get_search_mode(), 1);
    assert_eq!(t.viewer(2).search_mode(), SearchMode::Meaning);
}

#[test]
fn arrow_keys_in_the_field_step_between_hits() {
    let (_directory, t) =
        shown_with_text("search-arrows", &[&["Chapter one"], &["The end"], &["Another end"]]);
    press(&t, "f", true);
    for key in ["e", "n", "d"] {
        press(&t, key, false);
    }
    assert_eq!(t.window.get_search_current(), 0);

    press(&t, Key::DownArrow, false);
    assert_eq!(t.window.get_search_current(), 1);
    press(&t, Key::UpArrow, false);
    assert_eq!(t.window.get_search_current(), 0);
    assert_eq!(t.window.get_search_text(), "end", "the arrows changed the query");
}

#[test]
fn stepping_keeps_the_current_hit_in_view_in_the_list() {
    let pages: Vec<[&str; 1]> = vec!["A line to find"; 60].into_iter().map(|line| [line]).collect();
    let pages: Vec<&[&str]> = pages.iter().map(|page| page.as_slice()).collect();
    let (_directory, t) = shown_with_text("search-list-scroll", &pages);
    press(&t, "f", true);
    press(&t, "f", false);
    assert_eq!(t.window.get_search_results().row_count(), 60);

    assert!(current_result_in_view(&t), "the first hit is not in view");

    // Up from the first hit goes round to the last, far down the list, and
    // Down from there back to the top.
    press(&t, Key::UpArrow, false);
    assert_eq!(t.window.get_search_current(), 59);
    assert!(current_result_in_view(&t), "the list did not scroll down to the last hit");
    press(&t, Key::DownArrow, false);
    assert_eq!(t.window.get_search_current(), 0);
    assert!(current_result_in_view(&t), "the list did not scroll back up to the first hit");
}

/// Turns the wheel down over the results list, and says whether the current
/// hit's row is still in view in it.
fn scroll_results_down(t: &Tabs) -> bool {
    let list = ElementHandle::find_by_element_id(&t.window, "MainWindow::search-list")
        .next()
        .expect("no results list");
    let (place, size) = (list.absolute_position(), list.size());
    let position =
        slint::LogicalPosition::new(place.x + size.width / 2.0, place.y + size.height / 2.0);
    t.window.window().dispatch_event(WindowEvent::PointerScrolled {
        position,
        delta_x: 0.0,
        delta_y: -900.0,
    });
    current_result_in_view(t)
}

fn current_result_in_view(t: &Tabs) -> bool {
    let list = ElementHandle::find_by_element_id(&t.window, "MainWindow::search-list")
        .next()
        .expect("no results list");
    let top = list.absolute_position().y;
    let bottom = top + list.size().height;
    ElementHandle::find_by_element_id(&t.window, "MainWindow::search-result")
        .filter(|row| row.accessible_item_selected() == Some(true))
        .any(|row| {
            let row_top = row.absolute_position().y;
            row_top >= top && row_top + row.size().height <= bottom
        })
}

#[test]
fn a_new_search_shows_its_current_hit_in_the_list() {
    let line: &[&str] = &["A line to find"];
    let (_directory, t) = shown_with_text("search-list-new", &[line; 60]);
    press(&t, "f", true);
    press(&t, "f", false);
    assert!(!scroll_results_down(&t), "the list did not scroll");
    // The current hit is again the first, as it was for the letter before.
    press(&t, "i", false);
    wait(150);
    assert_eq!(t.window.get_search_current(), 0);
    assert_eq!(t.window.get_search_results().row_count(), 60);
    assert!(current_result_in_view(&t), "the list stayed scrolled away");
}

#[test]
fn a_hit_far_down_the_list_is_shown_in_it_from_the_first_key() {
    let pages = timetable();
    let pages: Vec<&[&str]> = pages.iter().map(Vec::as_slice).collect();
    let t = Tabs::new();
    t.open("a.pdf", pages.len());
    t.window.window().set_size(slint::LogicalSize::new(1200.0, 800.0));
    t.window.show().unwrap();
    t.index_text(0, &pages);
    t.viewer(0).go_to_page("40");
    press(&t, "f", true);
    press(&t, "t", false);
    wait(150);
    assert!(t.window.get_search_current() > 500);
    assert!(current_result_in_view(&t), "the list does not show the current hit");
    // Nor does the list lose it as the search narrows and its rows change.
    press(&t, "r", false);
    wait(150);
    assert_eq!(t.window.get_search_results().row_count(), 3);
    assert_eq!(t.window.get_current_page(), 50);
    assert!(current_result_in_view(&t), "the list does not show the current hit");
}

#[test]
fn a_tab_does_not_take_over_the_scroll_offset_of_anothers_results() {
    let line: &[&str] = &["ok here"];
    let t = Tabs::new();
    for title in ["a.pdf", "b.pdf"] {
        t.open(title, 60);
    }
    t.window.window().set_size(slint::LogicalSize::new(1200.0, 800.0));
    t.window.show().unwrap();
    t.window.set_search_open(true);
    for tab in 0..2 {
        t.index_text(tab, &[line; 60]);
        t.viewer(tab).search_edited("ok");
    }
    wait(150);
    assert!(!scroll_results_down(&t), "the list did not scroll");
    t.window.invoke_select_tab(0);
    assert_eq!(t.window.get_search_current(), 0);
    assert!(current_result_in_view(&t), "the list stayed scrolled as the other tab's was");
}

#[test]
fn a_long_hit_fits_the_width_of_the_list() {
    let (_directory, t) = shown_with_text(
        "search-long",
        &[&[
            "Somewhere in an exceedingly long sentence the remarkable expression wanted here sits",
        ]],
    );
    press(&t, "f", true);
    for key in "remarkable expression wanted".chars() {
        press(&t, key.to_string(), false);
    }
    wait(150);
    assert_eq!(t.window.get_search_results().row_count(), 1);

    // The text before the hit gives way, so the hit shows within the list
    // rather than pushed past its right edge.
    let list = ElementHandle::find_by_element_id(&t.window, "MainWindow::search-list")
        .next()
        .expect("no results list");
    let list_left = list.absolute_position().x;
    let list_right = list_left + list.size().width;
    let found = ElementHandle::find_by_accessible_label(&t.window, "remarkable expression wanted")
        .find(|text| text.accessible_role() == Some(AccessibleRole::Text))
        .expect("the hit is not shown");
    let left = found.absolute_position().x;
    assert!(found.size().width > 0.0, "the hit has no room");
    assert!(
        left >= list_left && left + found.size().width <= list_right,
        "the hit runs past the list"
    );
}

#[test]
fn the_sidebar_sits_on_the_right_and_takes_its_width_from_the_pages() {
    let t = shown();
    let element = |id: &str| {
        ElementHandle::find_by_element_id(&t.window, id).next().unwrap_or_else(|| panic!("no {id}"))
    };
    let content_width = element("MainWindow::content").size().width;

    t.window.set_search_open(true);
    let sidebar = element("MainWindow::search-sidebar");
    assert_eq!(sidebar.size().width, 300.0);
    assert_eq!(sidebar.absolute_position().x + sidebar.size().width, 1200.0);
    assert_eq!(element("MainWindow::content").size().width, content_width - 300.0);

    // The toolbar has a button for it at its right end, like the one on the
    // left for the other sidebar.
    let toggle = element("MainWindow::search-toggle");
    assert!(toggle.absolute_position().x > 1100.0);
}

#[test]
fn a_real_document_is_indexed_in_the_background_and_searched() {
    let directory = Scratch::new("search-real");
    let path = directory.join("book.pdf");
    write_text_pdf(
        &path,
        &[&["Chapter one"], &["All aboard the Orient Express", "bound for Istanbul"], &["The end"]],
    );

    let t = Tabs::new();
    t.open_file(&path);
    t.finish_indexing();
    t.window.invoke_search_edited("orient express".into());
    assert_eq!(t.window.get_search_status(), "1 match.");
    let result = t.window.get_search_results().row_data(0).expect("no result");
    assert_eq!(result.page, 1);
    assert_eq!(result.found, "Orient Express");
    assert_eq!(t.window.get_current_page(), 2);

    // Its outline sits on the first line, 72pt from the page's top.
    let row = t.window.get_rows().row_data(1).unwrap();
    let highlight = row.left.highlights.row_data(0).expect("no outline");
    assert!((70.0..90.0).contains(&highlight.y), "the outline is at {}", highlight.y);
    assert!(highlight.x > 72.0 && highlight.width > 0.0);
}

#[test]
fn text_in_annotations_is_found_where_it_is_drawn() {
    // What a reader typed onto the page is not part of its own contents.
    let note = "<< /Type /Annot /Subtype /FreeText /Rect [100 600 300 620] /F 4 \
                /DA (/Helv 12 Tf 0 g) /Contents (Virtanen) >>";
    let directory = Scratch::new("search-annotations");
    let path = directory.join("form.pdf");
    write_linked_pdf(&path, &[&["Name"]], &[vec![note.into()]]);
    let t = Tabs::new();
    t.open_file(&path);
    t.finish_indexing();
    t.window.invoke_search_edited("virtanen".into());
    assert_eq!(t.window.get_search_status(), "1 match.");
    let row = t.window.get_rows().row_data(0).unwrap();
    let highlight = row.left.highlights.row_data(0).expect("no outline");
    assert!((100.0..110.0).contains(&highlight.x), "the outline is at {}", highlight.x);
    assert!((165.0..192.0).contains(&highlight.y), "the outline is at {}", highlight.y);
}

#[test]
fn text_in_form_fields_is_found() {
    let appearance = "<< /Type /Annot /Subtype /Widget /FT /Tx /T (Name) /V (Virtanen) \
                      /DA (/F1 12 Tf 0 g) /Rect [100 600 300 620] /F 4 >>";
    let directory = Scratch::new("search-fields");
    let path = directory.join("form.pdf");
    write_linked_pdf(&path, &[&["Name"]], &[vec![appearance.into()]]);
    let t = Tabs::new();
    t.open_file(&path);
    t.finish_indexing();
    t.window.invoke_search_edited("virtanen".into());
    assert_eq!(t.window.get_search_status(), "1 match.");
}

#[test]
fn an_invisible_text_layer_of_blank_glyphs_is_found() {
    // The text layer of a scan, in a font that draws nothing at all.
    let names: Vec<String> = ('A'..='Z').map(|letter| format!("/{letter}")).collect();
    let font = format!(
        "<< /Type /Font /Subtype /Type3 /FontBBox [0 0 0 0] /FontMatrix [0.001 0 0 0.001 0 0] \
         /CharProcs << >> /Encoding << /Type /Encoding /Differences [32 /space 65 {}] >> \
         /FirstChar 32 /LastChar 90 /Widths [{}] >>",
        names.join(" "),
        "600 ".repeat(59)
    );
    let layer = "BT /F1 12 Tf 3 Tr 72 708 Td (THE ORIENT) Tj ET \
                 BT /F1 12 Tf 3 Tr 72 688 Td (EXPRESS) Tj ET";
    let directory = Scratch::new("search-blank");
    let path = directory.join("scan.pdf");
    write_drawn_pdf(&path, &[layer], &[], &font);
    let t = Tabs::new();
    t.open_file(&path);
    t.finish_indexing();
    t.window.invoke_search_edited("orient express".into());
    assert_eq!(t.window.get_search_status(), "1 match.");
    t.viewer(0).select_all();
    assert_eq!(t.viewer(0).selected_text().as_deref(), Some("THE ORIENT\nEXPRESS"));
}

#[test]
fn a_slash_opens_the_search_and_n_steps_through_the_hits_from_the_document() {
    let t = shown();
    t.index_text(0, &[&["nothing"], &["ok here"], &["nothing"], &["ok again"], &["ok once more"]]);
    press(&t, "/", false);
    assert!(t.window.get_search_open(), "/ did not open the search");
    for key in ["o", "k"] {
        press(&t, key, false);
    }
    wait(1000);
    assert_eq!(t.window.get_search_text(), "ok", "typing did not reach the search field");
    assert_eq!(t.window.get_search_current(), 0);

    // Back in the document, N and Shift+N step through the hits, wrapping.
    press(&t, Key::Escape, false);
    press(&t, "n", false);
    assert_eq!(t.window.get_search_current(), 1);
    press(&t, "n", false);
    press(&t, "n", false);
    assert_eq!(t.window.get_search_current(), 0, "N did not wrap around");
    let shift = || Key::Shift.into();
    t.window.window().dispatch_event(WindowEvent::KeyPressed { text: shift() });
    press(&t, "N", false);
    t.window.window().dispatch_event(WindowEvent::KeyReleased { text: shift() });
    assert_eq!(t.window.get_search_current(), 2);
    // The keys stayed with the document throughout.
    assert_eq!(t.window.get_search_text(), "ok");
}

/// A four page document where pages 2 and 4 are about the Orient Express,
/// the last in fewer words.
fn travelogue() -> Vec<Vec<&'static str>> {
    vec![
        vec!["Introduction"],
        vec!["The Orient Express leaves Paris"],
        vec!["Nothing to see on this page"],
        vec!["Orient Express again"],
    ]
}

/// Like [`indexed`], searching by meaning, with every page vectorized and
/// the search ready to run again at once.
fn vectorized(pages: &[Vec<&str>]) -> Harness {
    let h = indexed(pages);
    h.viewer.set_search_mode(SearchMode::Meaning);
    h.finish_vectorizing();
    wait(100);
    h
}

#[test]
fn searching_by_meaning_lists_the_pages_most_like_the_query_best_first() {
    let h = vectorized(&travelogue());
    h.viewer.search_edited("orient express");
    // The shorter page is more about the query than the longer one.
    assert_eq!(h.result_pages(), [3, 1]);
    assert_eq!(status(&h), "2 related pages.");
    assert_eq!(h.window.get_search_current(), 0);
    assert_eq!(h.current_page(), 4, "the view did not move to the page most like the query");
    // A page is the hit, so nothing on it is outlined, and its row shows how
    // it starts.
    assert!(h.highlights(3).is_empty());
    let result = h.window.get_search_results().row_data(0).unwrap();
    assert_eq!(result.found, "");
    assert_eq!(result.after, "Orient Express again");
    assert_eq!(result.page_hits, 1);
}

#[test]
fn the_passage_a_page_matched_by_is_outlined_and_starts_its_row() {
    // Thirty lines of filler, four words each, with the words sought on the
    // eleventh, so they sit in the windows starting at the 21st and 41st
    // words.
    let mut lines = vec!["aaa bbb ccc ddd"; 30];
    lines[10] = "the orient express at last";
    let pages = vec![vec!["Introduction"], lines];
    let h = vectorized(&pages);
    h.viewer.search_edited("orient express");
    assert_eq!(h.result_pages(), [1]);
    // The first of those windows: the 40 words from line 6 to line 15.
    let outlined: Vec<(f32, bool)> =
        (5..15).map(|line| (72.0 + line as f32 * 20.0, true)).collect();
    assert_eq!(h.highlights(1), outlined);
    assert_eq!(h.current_page(), 2);
    let result = h.window.get_search_results().row_data(0).unwrap();
    assert_eq!(result.found, "");
    assert!(result.after.starts_with("aaa bbb ccc ddd"), "{:?}", result.after);
    assert!(result.after.ends_with('…'), "{:?}", result.after);
}

#[test]
fn a_query_like_no_page_finds_nothing_by_meaning() {
    let h = vectorized(&travelogue());
    h.viewer.search_edited("marmalade");
    assert!(h.result_pages().is_empty());
    assert_eq!(status(&h), "No related pages.");
}

#[test]
fn the_search_starts_exact_and_switching_back_searches_the_text_again() {
    let h = indexed(&travelogue());
    assert_eq!(h.viewer.search_mode(), SearchMode::Exact);
    assert_eq!(h.window.get_search_mode(), 0);
    h.viewer.search_edited("orient express");
    assert_eq!(h.result_pages(), [1, 3]);

    h.viewer.set_search_mode(SearchMode::Meaning);
    assert_eq!(h.window.get_search_mode(), 1);
    h.finish_vectorizing();
    wait(100);
    assert_eq!(h.result_pages(), [3, 1]);

    h.viewer.set_search_mode(SearchMode::Exact);
    wait(100);
    assert_eq!(h.result_pages(), [1, 3]);
    assert_eq!(status(&h), "2 matches.");
}

#[test]
fn pages_are_vectorized_as_their_text_is_indexed() {
    let pages = travelogue();
    let h = Harness::uniform(pages.len(), 600.0, 800.0);
    h.viewport(1000.0, 900.0);
    h.viewer.set_search_mode(SearchMode::Meaning);
    h.viewer.search_edited("orient express");
    // Nothing is indexed, so there is nothing to vectorize yet.
    assert!(!h.viewer.vectorizing());

    // A page's chunk takes in part of the page after it, so with two pages
    // indexed only the first can be vectorized.
    h.index_text_from(0, &[pages[0].as_slice(), pages[1].as_slice()]);
    h.finish_vectorizing();
    wait(100);
    assert_eq!(status(&h), "No related pages so far, vectorizing 1 of 4 pages.");
    h.viewer.search_edited("");
    wait(100);
    assert_eq!(status(&h), "Vectorizing 1 of 4 pages.");

    h.index_text_from(2, &[pages[2].as_slice(), pages[3].as_slice()]);
    h.viewer.search_edited("orient express");
    h.finish_vectorizing();
    wait(100);
    assert_eq!(h.result_pages(), [3, 1]);
    assert_eq!(status(&h), "2 related pages.");
}

#[test]
fn a_long_document_is_vectorized_in_batches_that_show_as_they_go() {
    let pages = vec![vec!["Nothing to see on this page"]; 70];
    let h = indexed(&pages);
    h.viewer.set_search_mode(SearchMode::Meaning);
    assert_eq!(status(&h), "Vectorizing 0 of 70 pages.");
    h.take_vectorized_batch();
    assert_eq!(status(&h), "Vectorizing 32 of 70 pages.");
    h.viewer.search_edited("marmalade");
    wait(100);
    assert_eq!(status(&h), "No related pages so far, vectorizing 32 of 70 pages.");
    assert_eq!(h.finish_vectorizing(), 2, "batches after the first");
    wait(100);
    assert_eq!(status(&h), "No related pages.");
}

#[test]
fn the_view_follows_the_best_page_until_every_page_is_vectorized() {
    let mut pages = vec![vec!["nothing to see here"]; 70];
    pages[11] = vec!["the orient express leaves for somewhere"];
    pages[50] = vec!["orient express"];
    let begin = || {
        let h = indexed(&pages);
        h.viewer.set_search_mode(SearchMode::Meaning);
        h.take_vectorized_batch();
        wait(150);
        h.viewer.search_edited("orient express");
        wait(150);
        assert_eq!(h.current_page(), 12);
        h
    };
    let h = begin();
    h.finish_vectorizing();
    wait(150);
    assert_eq!(h.result_pages(), [50, 11]);
    assert_eq!(h.window.get_search_current(), 0);
    assert_eq!(h.current_page(), 51, "the view stayed on the best of the first pages");

    // Unless the reader has moved on.
    let h = begin();
    h.viewer.go_to_page("30");
    h.finish_vectorizing();
    wait(150);
    assert_eq!(h.current_page(), 30);

    // Or has a drag going on, for a selection or a screenshot.
    let drags: [fn(&Harness); 3] = [
        |h| h.viewer.select_from(11, 74.0, 79.0),
        |h| h.viewer.capture_from(11, 74.0, 79.0),
        |h| drag_down(h, 1),
    ];
    for drag in drags {
        let h = begin();
        drag(&h);
        let dragged_to = h.current_page();
        h.finish_vectorizing();
        wait(150);
        assert_eq!(h.current_page(), dragged_to, "the view left the drag");
    }
}

#[test]
fn without_a_model_the_search_by_meaning_says_so() {
    let directory = Scratch::new("search-no-model");
    let model = EmbeddingModel::in_directory(directory.join("missing"));
    let h = Harness::with_model(vec![(600.0, 800.0); 2], model);
    h.viewport(1000.0, 900.0);
    h.index_text(&[&["Introduction"], &["The end"]]);
    h.viewer.set_search_mode(SearchMode::Meaning);
    h.viewer.search_edited("end");
    wait(100);
    assert_eq!(
        status(&h),
        "Loading the model, which takes a moment, then vectorizing 0 of 2 pages."
    );
    h.finish_vectorizing();
    wait(100);
    let status = status(&h);
    assert!(
        status.starts_with("Searching by meaning is unavailable: could not load the model from"),
        "{status}"
    );
    assert!(h.result_pages().is_empty());
    // Exact search is unaffected.
    h.viewer.set_search_mode(SearchMode::Exact);
    wait(100);
    assert_eq!(h.result_pages(), [1]);
}

/// Needs the model that `mise run model:fetch` downloads, so it is run by
/// hand: `mise run test:model`, or with `MELKKIPDF_MODEL_DIR` set,
/// `cargo test --features testing -- --ignored`.
#[test]
#[ignore = "needs the model that `mise run model:fetch` downloads; see `mise run test:model`"]
fn the_real_model_finds_pages_by_what_they_say_in_either_language() {
    let pages: [&[&str]; 4] = [
        &["Introduction"],
        &["The Orient Express leaves Paris for Istanbul,", "crossing Europe by rail."],
        &["Marmalade: oranges, sugar, and a long slow boil."],
        &["Juna lähtee Helsingistä Tampereelle aamulla."],
    ];
    let h = Harness::with_model(vec![(600.0, 800.0); pages.len()], EmbeddingModel::locate());
    h.viewport(1000.0, 900.0);
    h.index_text(&pages);
    h.viewer.set_search_mode(SearchMode::Meaning);
    h.finish_vectorizing();
    wait(100);
    let loaded = status(&h);
    assert!(!loaded.starts_with("Searching by meaning is unavailable"), "{loaded}");

    // A name or a topic finds its page, in whichever language either is in.
    for (query, page) in [("Istanbul", 1), ("marmalade recipe", 2), ("Helsinki", 3)] {
        h.viewer.search_edited(query);
        wait(100);
        assert_eq!(h.result_pages().first(), Some(&page), "{query:?} did not find page {page}");
    }
    // Finnish for a train journey finds both pages about one, the English
    // one as well as the Finnish.
    h.viewer.search_edited("junamatka");
    wait(100);
    let mut found = h.result_pages();
    found.truncate(2);
    found.sort_unstable();
    assert_eq!(found, [1, 3]);

    h.viewer.search_edited("xyzzy plugh");
    wait(100);
    assert!(h.result_pages().is_empty(), "{:?}", h.result_pages());
}

/// Presses and releases `key` with Ctrl and Shift held.
fn press_shifted(t: &Tabs, key: &str) {
    let window = t.window.window();
    window.dispatch_event(WindowEvent::KeyPressed { text: Key::Control.into() });
    window.dispatch_event(WindowEvent::KeyPressed { text: Key::Shift.into() });
    window.dispatch_event(WindowEvent::KeyPressed { text: key.into() });
    window.dispatch_event(WindowEvent::KeyReleased { text: key.into() });
    window.dispatch_event(WindowEvent::KeyReleased { text: Key::Shift.into() });
    window.dispatch_event(WindowEvent::KeyReleased { text: Key::Control.into() });
}

#[test]
fn ctrl_shift_f_switches_the_search_between_exact_and_meaning() {
    let (_directory, t) = shown_with_text("search-mode-key", &[&["Chapter one"], &["The end"]]);
    assert_eq!(t.window.get_search_mode(), 0);
    assert!(!t.window.get_search_open());

    // From the document: opens the sidebar, by meaning, with the cursor in
    // the field.
    press_shifted(&t, "F");
    assert!(t.window.get_search_open());
    assert_eq!(t.window.get_search_mode(), 1);
    assert_eq!(t.viewer(0).search_mode(), SearchMode::Meaning);
    press(&t, "e", false);
    assert_eq!(t.window.get_search_text(), "e", "the field did not get the cursor");

    // From the field: back to exact, keeping the query and the sidebar.
    press_shifted(&t, "F");
    assert_eq!(t.window.get_search_mode(), 0);
    assert_eq!(t.viewer(0).search_mode(), SearchMode::Exact);
    assert!(t.window.get_search_open());
    assert_eq!(t.window.get_search_text(), "e");
    // Plain Ctrl+F still closes the sidebar from the field.
    press(&t, "f", true);
    assert!(!t.window.get_search_open());
}

#[test]
fn the_search_field_grows_as_the_query_wraps() {
    let (_directory, t) = shown_with_text("search-field-grows", &[&["Chapter one"]]);
    press(&t, "f", true);
    let field = || {
        ElementHandle::find_by_element_id(&t.window, "MainWindow::search-input")
            .next()
            .expect("no search field")
            .size()
            .height
    };
    let one_line = field();
    // A hundred words, which wrap to a dozen lines or so in the sidebar.
    for key in "word ".chars().cycle().take(500) {
        press(&t, key.to_string(), false);
    }
    assert!(field() > one_line * 4.0, "the field stayed {} tall from {one_line}", field());
    // Enter still steps between hits rather than breaking the line.
    press(&t, Key::Return, false);
    assert!(!t.window.get_search_text().contains('\n'));
}
