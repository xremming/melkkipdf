#![cfg(feature = "testing")]

//! Opening a document that already has a tab reads it again if its file has
//! changed since, as a document exported again has, without losing the
//! reader's view, place and search. Uses Slint's testing backend so the tests
//! run without a display.

mod common;

use std::path::Path;

use common::{Scratch, write_pdf, write_text_pdf};
use melkkipdf::testing::Tabs;
use melkkipdf::{PageLayout, SearchMode, Spread};
use slint::ComponentHandle;

/// Replaces the document at `path` by one of `pages` pages, the way a program
/// that saves safely does: written beside it and renamed over it.
fn replace(path: &Path, pages: usize) {
    let fresh = path.with_extension("new.pdf");
    write_pdf(&fresh, pages);
    std::fs::rename(&fresh, path).unwrap();
}

/// A window with the document of `pages` pages at `path` open.
fn opened(path: &Path, pages: usize) -> Tabs {
    write_pdf(path, pages);
    let t = Tabs::new();
    t.window.invoke_viewport_resized(1000.0, 900.0);
    t.open_file(path);
    t
}

/// How far down the row at the top of the view the view begins, in points.
fn into_row(t: &Tabs) -> f32 {
    let page = t.window.get_current_page() - 1;
    let gap = t.window.global::<PageLayout>().get_row_gap();
    let row = t.window.get_row_height_pt() * t.window.get_density() + gap;
    (-t.window.get_scroll_y() - page as f32 * row) / t.window.get_density()
}

#[test]
fn a_document_replaced_on_disk_is_read_again_when_opened_again() {
    let directory = Scratch::new("replaced");
    let a = directory.join("a.pdf");
    let t = opened(&a, 1);
    t.open("other.pdf", 7);

    replace(&a, 3);
    t.start_opening(&a);
    assert_eq!(t.titles(), ["a.pdf", "other.pdf"]);
    assert_eq!(t.active_tab(), 0);
    assert_eq!(t.status(), "Loading a.pdf…");
    t.finish_loading();
    assert_eq!(t.window.get_page_count(), 3);
}

#[test]
fn a_document_rewritten_in_place_is_read_again_when_opened_again() {
    let directory = Scratch::new("rewritten");
    let a = directory.join("a.pdf");
    write_text_pdf(&a, &[&["old"]]);
    let t = Tabs::new();
    t.open_file(&a);
    t.finish_indexing();
    write_text_pdf(&a, &[&["new words"], &["and more"]]);

    t.open_file(&a);
    t.finish_indexing();
    assert_eq!(t.window.get_page_count(), 2);
    t.viewer(0).search_edited("new words");
    assert_eq!(t.window.get_search_status(), "1 match.");
}

#[test]
fn a_document_that_has_not_changed_is_only_shown() {
    let directory = Scratch::new("unchanged");
    let a = directory.join("a.pdf");
    let t = opened(&a, 3);
    let viewer = t.viewer(0);
    t.open("other.pdf", 7);
    t.start_opening(&a);
    assert_eq!(t.active_tab(), 0);
    assert!(std::rc::Rc::ptr_eq(&viewer, &t.viewer(0)), "the document was read again");

    // Nor is there anything to read again once the file has gone.
    std::fs::remove_file(&a).unwrap();
    t.start_opening(&a);
    assert!(std::rc::Rc::ptr_eq(&viewer, &t.viewer(0)), "the document was let go of");
}

#[test]
fn reading_a_document_again_keeps_the_view_and_the_place() {
    let directory = Scratch::new("place");
    let a = directory.join("a.pdf");
    let t = opened(&a, 20);
    t.viewer(0).zoom_in();
    t.window.invoke_go_to_page("7".into());
    t.viewer(0).nav_line(1);
    t.viewer(0).nav_line(1);
    t.window.invoke_toggle_bookmark();
    let (density, scroll) = (t.window.get_density(), t.window.get_scroll_y());
    assert!(into_row(&t) > 10.0, "the view did not scroll into the page");

    replace(&a, 25);
    t.open_file(&a);
    assert_eq!(t.window.get_page_count(), 25);
    assert_eq!(t.window.get_current_page(), 7);
    assert_eq!(t.window.get_density(), density);
    assert!((t.window.get_scroll_y() - scroll).abs() < 0.5, "the view moved within the page");
    assert_eq!(t.flags(), [(6, "Page 7".to_string())]);
    assert_eq!(t.return_page(), Some(0));
}

#[test]
fn the_place_is_kept_though_another_tab_is_shown_meanwhile() {
    let directory = Scratch::new("meanwhile");
    let a = directory.join("a.pdf");
    let t = opened(&a, 20);
    t.viewer(0).go_to_page("7");
    t.viewer(0).nav_line(1);
    let scroll = t.window.get_scroll_y();

    replace(&a, 25);
    t.start_opening(&a);
    t.open("other.pdf", 7);
    t.finish_loading();
    assert_eq!(t.window.get_page_count(), 7);
    t.window.invoke_select_tab(0);
    assert_eq!(t.window.get_page_count(), 25);
    assert!((t.window.get_scroll_y() - scroll).abs() < 0.5, "the view moved within the page");
}

#[test]
fn reading_a_document_again_keeps_the_search_without_moving_the_view() {
    let directory = Scratch::new("search");
    let a = directory.join("a.pdf");
    let pages: [&[&str]; 6] = [&["none"], &["words"], &["none"], &["words"], &["none"], &["none"]];
    for shown in [true, false] {
        write_text_pdf(&a, &pages);
        let t = Tabs::new();
        t.window.invoke_viewport_resized(1000.0, 900.0);
        t.open("other.pdf", 7);
        t.open_file(&a);
        t.finish_indexing();
        t.viewer(1).search_edited("words");
        assert_eq!(t.window.get_search_status(), "2 matches.");
        t.window.invoke_go_to_page("5".into());
        let scroll = t.window.get_scroll_y();

        let mut longer = pages.to_vec();
        longer.push(&["words"]);
        write_text_pdf(&a, &longer);
        t.start_opening(&a);
        assert_eq!(t.window.get_search_text(), "words");
        if !shown {
            t.window.invoke_select_tab(0);
            assert_eq!(t.window.get_search_text(), "");
        }
        t.finish_loading();
        t.finish_indexing();
        t.window.invoke_select_tab(1);
        assert_eq!(t.window.get_search_text(), "words");
        assert_eq!(t.window.get_search_status(), "3 matches.");
        assert_eq!(t.window.get_current_page(), 5);
        assert!((t.window.get_scroll_y() - scroll).abs() < 0.5, "the search moved the view");
    }
}

#[test]
fn reading_a_document_again_keeps_the_kind_of_search() {
    let directory = Scratch::new("search-mode");
    let a = directory.join("a.pdf");
    let t = opened(&a, 2);
    t.window.invoke_search_mode_changed(SearchMode::Meaning.index());

    replace(&a, 3);
    t.open_file(&a);
    assert_eq!(t.viewer(0).search_mode(), SearchMode::Meaning);
    assert_eq!(t.window.get_search_mode(), SearchMode::Meaning.index());

    // What is typed while it is read is searched for as in any document.
    write_text_pdf(&a, &[&["none"], &["none"], &["words"]]);
    t.start_opening(&a);
    t.window.set_search_mode(SearchMode::Exact.index());
    t.window.set_search_text("words".into());
    t.finish_loading();
    t.finish_indexing();
    // The text came in sooner after the first search than another follows.
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_secs(1));
    assert_eq!(t.window.get_search_status(), "1 match.");
}

#[test]
fn reading_a_document_again_that_has_grown_shorter_goes_to_its_end() {
    for continuous in [true, false] {
        let directory = Scratch::new(if continuous { "shorter" } else { "shorter-paged" });
        let a = directory.join("a.pdf");
        let t = opened(&a, 20);
        t.viewer(0).set_spread(Spread::Even);
        t.viewer(0).set_continuous(continuous);
        t.window.invoke_go_to_page("12".into());
        t.window.invoke_go_to_page("15".into());
        assert_eq!(t.return_page(), Some(11));

        replace(&a, 5);
        t.open_file(&a);
        assert_eq!(t.window.get_continuous(), continuous);
        assert_eq!(t.window.get_spread_mode(), 2);
        assert_eq!(t.window.get_current_page(), 5, "continuous: {continuous}");
        // There is no page left to flip back to.
        assert_eq!(t.return_page(), None);
    }
}
