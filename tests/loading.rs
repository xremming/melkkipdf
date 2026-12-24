#![cfg(feature = "testing")]

//! Documents are read on their worker thread, so a long one does not freeze
//! the window. Its tab appears at once and says it is loading until then.
//! Uses Slint's testing backend so the tests run without a display.

mod common;

use std::path::Path;

use common::{Scratch, write_pdf, write_raw_pdf, write_text_pdf};
use melkkipdf::testing::Tabs;
use mupdf::pdf::{Encryption, PdfDocument, PdfWriteOptions};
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

/// MuPDF gives up on the whole outline over any one of these.
#[test]
fn an_outline_keeps_its_good_entries_beside_the_bad_ones() {
    let directory = Scratch::new("bad-destinations");
    let path = directory.join("a.pdf");
    write_outlined_pdf(
        &path,
        &[
            "/Title (One) /Next 7 0 R /First 10 0 R /Dest [3 0 R /Fit]",
            "/Title (Past the end) /Next 8 0 R /Dest [2 /Fit]",
            "/Title (Action) /Next 9 0 R /A << /S /GoTo /D [99 /Fit] >>",
            "/Title <FEFF0054007700F6> /Dest [1 /Fit]",
            "/Title (Within one) /Next 11 0 R /Dest [-1 /Fit]",
            "/Title (Also within) /A << /S /GoTo /D [4 0 R /Fit] >>",
        ],
    );

    let t = Tabs::new();
    t.open_file(&path);
    let entry = |title: &str, page, depth| (title.into(), page, depth);
    assert_eq!(
        outline(&t),
        [
            entry("One", 0, 0),
            entry("Within one", -1, 1),
            entry("Also within", 1, 1),
            entry("Past the end", -1, 0),
            entry("Action", -1, 0),
            entry("Tw\u{f6}", 1, 0),
        ]
    );
}

#[test]
fn an_outline_keeps_its_good_entries_beside_a_bad_name_and_a_bad_page() {
    let directory = Scratch::new("bad-names");
    let path = directory.join("a.pdf");
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R /Outlines 5 0 R \
         /Dests << /good [3 0 R /Fit] /bad [7 /Fit] >> >>",
        "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>",
        // A page that cannot be read, being its own parent.
        "<< /Type /Page /Parent 4 0 R >>",
        "<< /Type /Outlines /First 6 0 R >>",
        "<< /Title (Good) /Next 7 0 R /Dest /good >>",
        "<< /Title (Bad) /Next 8 0 R /Dest /bad >>",
        "<< /Title (Good text) /Next 9 0 R /Dest (good) >>",
        "<< /Title (Bad text) /Next 10 0 R /Dest (bad) >>",
        "<< /Title (Bad page) /Next 11 0 R /Dest [4 0 R /XYZ 0 0 0] >>",
        "<< /Title (Elsewhere) /A << /S /GoToR /F (b.pdf) /D [99 /Fit] >> >>",
    ];
    write_raw_pdf(&path, &objects.map(String::from));

    let t = Tabs::new();
    t.open_file(&path);
    let pages: Vec<i32> = outline(&t).iter().map(|entry| entry.1).collect();
    assert_eq!(pages, [0, -1, 0, -1, -1, -1]);
}

/// A tool that removes pages carelessly leaves the old count behind.
#[test]
fn a_document_claiming_more_pages_than_it_has_opens_with_those_it_has() {
    let directory = Scratch::new("overstated");
    let path = directory.join("a.pdf");
    let page = "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>";
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 4 >>",
        page,
        page,
    ];
    write_raw_pdf(&path, &objects.map(String::from));

    let t = Tabs::new();
    t.open_file(&path);
    assert_eq!(t.titles(), ["a.pdf"], "{}", t.window.get_notice());
    assert_eq!(t.window.get_page_count(), 2);
}

#[test]
fn a_page_that_cannot_be_read_does_not_keep_the_document_from_opening() {
    let directory = Scratch::new("unreadable");
    let path = directory.join("a.pdf");
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R 4 0 R 5 0 R] /Count 3 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 400] >>",
        // Its own parent, which it would inherit its size from.
        "<< /Type /Page /Parent 4 0 R >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 500 600] >>",
    ];
    write_raw_pdf(&path, &objects.map(String::from));
    let document = mupdf::Document::open(path.to_str().unwrap()).unwrap();
    assert!(document.load_page(1).is_err());

    let t = Tabs::new();
    t.open_file(&path);
    assert_eq!(t.titles(), ["a.pdf"], "{}", t.window.get_notice());
    assert_eq!(t.window.get_page_count(), 3);
    // It stands in the size of the page before it.
    let sizes: Vec<(f32, f32)> =
        t.window.get_rows().iter().map(|row| (row.left.width_pt, row.left.height_pt)).collect();
    assert_eq!(sizes, [(300.0, 400.0), (300.0, 400.0), (500.0, 600.0)]);
}

#[test]
fn a_document_with_no_page_that_can_be_read_says_why() {
    let directory = Scratch::new("none-readable");
    let path = directory.join("a.pdf");
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 3 0 R >>",
    ];
    write_raw_pdf(&path, &objects.map(String::from));

    let t = Tabs::new();
    t.open_file(&path);
    assert!(t.titles().is_empty());
    assert!(t.window.get_notice().contains("Failed to open"), "{}", t.window.get_notice());
}

/// MuPDF opens it all the same, and draws its pages blank.
#[test]
fn a_document_that_needs_a_password_is_refused_and_says_so() {
    let directory = Scratch::new("password");
    let plain = directory.join("plain.pdf");
    write_text_pdf(&plain, &[&["secret"]]);
    let document = PdfDocument::open(plain.to_str().unwrap()).unwrap();
    let protect = |name: &str, user: &str| {
        let path = directory.join(name);
        let mut options = PdfWriteOptions::default();
        options
            .set_encryption(Encryption::Aes256)
            .set_user_password(user)
            .set_owner_password("owner");
        document.save_with_options(path.to_str().unwrap(), options).unwrap();
        path
    };

    let t = Tabs::new();
    t.open_file(&protect("locked.pdf", "letmein"));
    assert!(t.titles().is_empty());
    let notice = t.window.get_notice();
    assert!(notice.ends_with("locked.pdf: it needs a password."), "{notice}");

    // A password only for changing the document keeps nobody from reading it.
    t.open_file(&protect("restricted.pdf", ""));
    assert_eq!(t.titles(), ["restricted.pdf"]);
    t.finish_indexing();
    t.viewer(0).search_edited("secret");
    assert!(!t.window.get_search_status().contains("No matches"));
}

/// Opens a document of `pages` pages of text, does `meanwhile` to its file
/// between its page worker and its other workers reading it, and waits for
/// those to end.
fn read_with(name: &str, pages: usize, meanwhile: impl Fn(&Path)) -> Tabs {
    let directory = Scratch::new(name);
    let a = directory.join("a.pdf");
    write_text_pdf(&a, &vec![&["needle"][..]; pages]);

    let t = Tabs::new();
    t.start_opening(&a);
    t.finish_loading_after(|| meanwhile(&a));
    t.finish_indexing();
    t.finish_cataloguing();
    t
}

#[test]
fn a_file_gone_before_it_is_indexed_is_said_to_be_unreadable() {
    let t = read_with("vanished", 3, |path| std::fs::remove_file(path).unwrap());
    assert_eq!(t.window.get_page_count(), 3);
    assert_eq!(t.window.get_search_status(), "The text of this document could not be read.");
    assert_eq!(t.window.get_image_status(), "The images of this document could not be read.");
    assert!(t.window.get_images_ready());
}

#[test]
fn a_file_shortened_before_it_is_indexed_is_read_as_far_as_it_goes() {
    let t = read_with("shortened", 5, |path| write_text_pdf(path, &[&["needle"], &["needle"]]));
    assert_eq!(t.window.get_page_count(), 5);
    assert_eq!(t.window.get_search_status(), "The text of 3 of 5 pages could not be read.");
    assert_eq!(t.window.get_image_status(), "The images of 3 of 5 pages could not be read.");

    t.viewer(0).search_edited("needle");
    assert_eq!(t.window.get_search_status(), "2 matches.");
}
