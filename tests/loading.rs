#![cfg(feature = "testing")]

//! Documents are read on their worker thread, so a long one does not freeze
//! the window. Its tab appears at once and says it is loading until then.
//! Uses Slint's testing backend so the tests run without a display.

mod common;

use std::path::Path;

use common::{Scratch, write_pdf, write_raw_pdf};
use melkkipdf::testing::Tabs;
use slint::Model;

/// Writes a PDF of two blank pages, objects 3 and 4, with the outline
/// `entries`, dictionaries numbered from 6 on without their brackets.
fn write_outlined_pdf(path: &Path, entries: &[&str]) {
    let page = "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>";
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R /Outlines 5 0 R >>".into(),
        "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>".into(),
        page.into(),
        page.into(),
        "<< /Type /Outlines /First 6 0 R >>".into(),
    ];
    objects.extend(entries.iter().map(|entry| format!("<< {entry} >>")));
    write_raw_pdf(path, &objects);
}

/// The outline shown, as each entry's title, 0-based page and depth.
fn outline(t: &Tabs) -> Vec<(String, i32, i32)> {
    t.window
        .get_outline()
        .iter()
        .map(|entry| (entry.title.into(), entry.page, entry.depth))
        .collect()
}

#[test]
fn a_loading_document_has_its_tab_at_once() {
    let directory = Scratch::new("at-once");
    let a = directory.join("a.pdf");
    write_pdf(&a, 3);

    let t = Tabs::new();
    t.start_opening(&a);
    assert_eq!(t.titles(), ["a.pdf"]);
    assert_eq!(t.active_tab(), 0);
    assert_eq!(t.window.get_doc_title(), "a.pdf");
    assert_eq!(t.window.get_page_count(), 0);
    assert_eq!(t.status(), "Loading a.pdf…");

    t.finish_loading();
    assert_eq!(t.window.get_page_count(), 3);
    assert_eq!(t.window.get_current_page(), 1);
}

#[test]
fn a_document_loading_in_the_background_leaves_the_shown_tab_alone() {
    let directory = Scratch::new("background");
    let a = directory.join("a.pdf");
    write_pdf(&a, 3);

    let t = Tabs::new();
    t.open("shown.pdf", 5);
    t.start_opening(&a);
    t.window.invoke_select_tab(0);

    t.finish_loading();
    assert_eq!(t.active_tab(), 0);
    assert_eq!(t.window.get_doc_title(), "shown.pdf");
    assert_eq!(t.window.get_page_count(), 5);

    t.window.invoke_select_tab(1);
    assert_eq!(t.window.get_doc_title(), "a.pdf");
    assert_eq!(t.window.get_page_count(), 3);
}

#[test]
fn opening_a_loading_document_again_shows_its_tab() {
    let directory = Scratch::new("again");
    let a = directory.join("a.pdf");
    write_pdf(&a, 2);

    let t = Tabs::new();
    t.start_opening(&a);
    t.open("other.pdf", 1);
    t.start_opening(&a);
    assert_eq!(t.titles(), ["a.pdf", "other.pdf"]);
    assert_eq!(t.active_tab(), 0);
    t.finish_loading();
    assert_eq!(t.window.get_page_count(), 2);
}

/// MuPDF leaves the title of an entry without one null, which its bindings
/// read all the same.
#[test]
fn an_outline_entry_without_a_title_does_not_crash() {
    let directory = Scratch::new("untitled");
    let path = directory.join("a.pdf");
    let entries =
        ["/Parent 5 0 R /Next 7 0 R /Dest [3 0 R /Fit]", "/Title (Two) /Dest [4 0 R /Fit]"];
    write_outlined_pdf(&path, &entries);

    let t = Tabs::new();
    t.open_file(&path);
    assert_eq!(outline(&t), [("".into(), 0, 0), ("Two".into(), 1, 0)]);
}
