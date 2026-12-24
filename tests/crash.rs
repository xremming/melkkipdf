#![cfg(feature = "testing")]

//! A document that takes the viewer down while it is being read must not do
//! so again on every start: its tab comes back, but is left alone until the
//! reader asks for it. Uses Slint's testing backend so the tests run without
//! a display.

mod common;

use std::path::{Path, PathBuf};

use common::{Scratch, write_pdf};
use melkkipdf::testing::Tabs;

/// A window remembering its settings in `file`, as one run of the app.
fn run_with(file: &Path) -> Tabs {
    Tabs::with_settings_file(file.to_path_buf())
}

/// Two-page documents called `names` in `directory`.
fn documents<const N: usize>(directory: &Scratch, names: [&str; N]) -> [PathBuf; N] {
    names.map(|name| {
        let path = directory.join(name);
        write_pdf(&path, 2);
        path
    })
}

/// Opens the document at `path` and waits until all of it has been read.
fn read(run: &Tabs, path: &Path) {
    run.open_file(path);
    run.finish_indexing();
    run.finish_cataloguing();
}

#[test]
fn a_document_that_crashed_the_viewer_while_opening_is_left_unread() {
    let directory = Scratch::new("opening");
    let settings = directory.join("documents.json");
    let [a, b, c] = documents(&directory, ["a.pdf", "b.pdf", "c.pdf"]);
    {
        let run = run_with(&settings);
        read(&run, &a);
        read(&run, &c);
        run.start_opening(&b);
    }

    // However often the viewer starts, and whether or not it was closed
    // properly since, until the tab is asked for.
    for closed_properly in [false, true, false] {
        let run = run_with(&settings);
        run.restore();
        assert_eq!(run.titles(), ["a.pdf", "c.pdf", "b.pdf"]);
        assert_eq!(run.active_tab(), 1);
        assert_eq!(run.loaded(), [false, true, false]);
        assert_eq!(
            run.window.get_notice(),
            "MelkkiPDF closed unexpectedly while reading b.pdf, so it was not opened again. \
             Select its tab to try once more."
        );
        run.finish_indexing();
        run.finish_cataloguing();
        if closed_properly {
            run.save();
        } else {
            run.autosave();
        }
    }

    // Read to the end this time, it is a document like any other.
    {
        let run = run_with(&settings);
        run.restore();
        run.window.invoke_select_tab(2);
        run.finish_loading();
        run.finish_indexing();
        run.finish_cataloguing();
        assert_eq!(run.window.get_page_count(), 2);
        run.autosave();
    }
    let run = run_with(&settings);
    run.restore();
    assert_eq!(run.active_tab(), 2);
    assert_eq!(run.window.get_notice(), "");
}

#[test]
fn a_document_that_crashed_the_viewer_before_its_tab_was_saved_gets_one() {
    let directory = Scratch::new("unsaved");
    let settings = directory.join("documents.json");
    let [a, b, gone] = documents(&directory, ["a.pdf", "b.pdf", "gone.pdf"]);
    {
        let run = run_with(&settings);
        read(&run, &a);
        run.autosave();
        let saved = std::fs::read(&settings).unwrap();
        run.start_opening(&b);
        run.start_opening(&gone);
        run.autosave();
        // As if the crash had come first.
        std::fs::write(&settings, saved).unwrap();
        std::fs::remove_file(&gone).unwrap();
    }

    {
        let run = run_with(&settings);
        run.restore();
        assert_eq!(run.titles(), ["a.pdf", "b.pdf"]);
        assert_eq!(run.active_tab(), 0);
        assert_eq!(run.loaded(), [true, false]);
        assert!(run.window.get_notice().contains("while reading b.pdf, so"));

        // Closed, it does not come back.
        run.window.invoke_close_tab(1);
        run.finish_indexing();
        run.finish_cataloguing();
        run.save();
    }
    let run = run_with(&settings);
    run.restore();
    assert_eq!(run.titles(), ["a.pdf"]);
    assert_eq!(run.window.get_notice(), "");
}

#[test]
fn a_document_that_crashed_the_viewer_while_being_catalogued_is_left_unread() {
    let directory = Scratch::new("cataloguing");
    let settings = directory.join("documents.json");
    let [a, b] = documents(&directory, ["a.pdf", "b.pdf"]);
    {
        let run = run_with(&settings);
        run.open_file(&a);
        run.finish_indexing();
        run.open_file(&b);
        // The images of both are still to be read.
        run.autosave();
    }

    // With nothing safe to show, the window starts empty but for the tabs.
    let run = run_with(&settings);
    run.restore();
    assert_eq!(run.titles(), ["a.pdf", "b.pdf"]);
    assert_eq!(run.active_tab(), -1);
    assert_eq!(run.loaded(), [false, false]);
    assert_eq!(
        run.window.get_notice(),
        "MelkkiPDF closed unexpectedly while reading a.pdf and b.pdf, so they were not opened \
         again. Select a tab to try once more."
    );

    // Trying one of them leaves the notice to the other.
    run.window.invoke_select_tab(0);
    assert_eq!(
        run.window.get_notice(),
        "MelkkiPDF closed unexpectedly while reading b.pdf, so it was not opened again. Select \
         its tab to try once more."
    );
    run.window.invoke_close_tab(0);
    assert_eq!(run.active_tab(), -1);

    // Another document still opens, and closing it does not fall back on
    // the other.
    let [c] = documents(&directory, ["c.pdf"]);
    read(&run, &c);
    assert_eq!(run.window.get_page_count(), 2);
    run.window.invoke_close_tab(1);
    assert_eq!(run.active_tab(), -1);
    assert_eq!(run.loaded(), [false]);
    assert_eq!(run.status(), "Open a PDF to get started.");
}

#[test]
fn cycling_through_the_tabs_passes_over_a_document_that_crashed_the_viewer() {
    let directory = Scratch::new("cycling");
    let settings = directory.join("documents.json");
    let [a, b, c] = documents(&directory, ["a.pdf", "b.pdf", "c.pdf"]);
    {
        let run = run_with(&settings);
        read(&run, &a);
        read(&run, &c);
        run.start_opening(&b);
        run.window.invoke_move_tab(2, 1);
        run.window.invoke_select_tab(0);
        run.autosave();
    }

    let run = run_with(&settings);
    run.restore();
    assert_eq!(run.titles(), ["a.pdf", "b.pdf", "c.pdf"]);
    assert_eq!(run.active_tab(), 0);
    let shown = |dir| {
        run.window.invoke_cycle_tabs(dir);
        run.finish_loading();
        run.active_tab()
    };
    assert_eq!([shown(1), shown(1), shown(-1), shown(-1)], [2, 0, 2, 0]);
    assert_eq!(run.loaded(), [true, false, true]);

    // Asked for by itself, it is read, and cycling stops there from then on.
    run.window.invoke_select_tab(1);
    run.finish_loading();
    assert_eq!(run.loaded(), [true, true, true]);
    assert_eq!([shown(1), shown(-1), shown(-1)], [2, 1, 0]);
}

#[test]
fn opening_a_document_that_crashed_the_viewer_takes_back_that_it_was_not() {
    let directory = Scratch::new("asked-for");
    let settings = directory.join("documents.json");
    let [a, b] = documents(&directory, ["a.pdf", "b.pdf"]);
    {
        let run = run_with(&settings);
        read(&run, &a);
        run.start_opening(&b);
    }

    // As when the document is named on the command line.
    let run = run_with(&settings);
    run.restore();
    assert_ne!(run.window.get_notice(), "");
    run.open_file(&b);
    assert_eq!(run.active_tab(), 1);
    assert_eq!(run.loaded(), [true, true]);
    assert_eq!(run.window.get_notice(), "");
}

#[test]
fn closing_the_viewer_while_a_document_is_read_is_no_crash() {
    let directory = Scratch::new("closed");
    let settings = directory.join("documents.json");
    let [a] = documents(&directory, ["a.pdf"]);
    {
        let run = run_with(&settings);
        run.start_opening(&a);
        run.save();
    }

    let run = run_with(&settings);
    run.restore();
    assert_eq!(run.active_tab(), 0);
    assert_eq!(run.window.get_page_count(), 2);
    assert_eq!(run.window.get_notice(), "");
}

#[test]
fn a_document_another_viewer_is_still_reading_is_no_crash() {
    let directory = Scratch::new("alive");
    let settings = directory.join("documents.json");
    let [a, b] = documents(&directory, ["a.pdf", "b.pdf"]);
    let first = run_with(&settings);
    read(&first, &a);
    first.start_opening(&b);
    first.autosave();

    {
        let second = run_with(&settings);
        second.restore();
        assert_eq!(second.window.get_notice(), "");
        assert_eq!(second.active_tab(), 1);
        assert_eq!(second.loaded(), [false, true]);
        second.save();
    }

    // That the second closed properly says nothing of the first, which goes
    // down after all.
    drop(first);
    let run = run_with(&settings);
    run.restore();
    assert_ne!(run.window.get_notice(), "");
    assert_eq!(run.loaded(), [true, false]);
}

#[test]
fn a_document_that_crashed_the_viewer_is_left_unread_though_another_viewer_runs() {
    let directory = Scratch::new("beside");
    let settings = directory.join("documents.json");
    let [a, b] = documents(&directory, ["a.pdf", "b.pdf"]);
    let first = run_with(&settings);
    let _other = run_with(&settings);
    read(&first, &a);
    first.start_opening(&b);
    first.autosave();
    drop(first);

    let run = run_with(&settings);
    run.restore();
    assert_ne!(run.window.get_notice(), "");
    assert_eq!(run.loaded(), [true, false]);
}

#[test]
fn a_document_closed_while_it_is_read_is_forgotten_about() {
    let directory = Scratch::new("tab-closed");
    let settings = directory.join("documents.json");
    let [a] = documents(&directory, ["a.pdf"]);
    {
        let run = run_with(&settings);
        run.start_opening(&a);
        run.window.invoke_close_tab(0);
        read(&run, &a);
        run.autosave();
    }

    let run = run_with(&settings);
    run.restore();
    assert_eq!(run.active_tab(), 0);
    assert_eq!(run.window.get_notice(), "");
}
