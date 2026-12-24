#![cfg(feature = "testing")]

//! What is remembered between runs: each document's view, and the tabs that
//! were open. Uses Slint's testing backend so the tests run without a display.

mod common;

use std::path::Path;

use common::{Scratch, write_pdf};
use melkkipdf::Spread;
use melkkipdf::testing::Tabs;

fn tabs() -> Tabs {
    Tabs::new()
}

/// A window remembering its settings in `file`, as one run of the app.
fn run_with(file: &Path) -> Tabs {
    Tabs::with_settings_file(file.to_path_buf())
}

#[test]
fn reopening_a_document_restores_its_view() {
    let t = tabs();
    t.open("a.pdf", 20);
    let a = t.viewer(0);
    a.set_continuous(false);
    a.set_spread(Spread::Odd);
    a.zoom_in();
    a.go_to_page("9");
    let density = t.window.get_density();
    t.window.invoke_close_tab(0);

    t.open("a.pdf", 20);
    assert!(!t.window.get_continuous());
    assert_eq!(t.window.get_spread_mode(), 1);
    assert_eq!(t.window.get_density(), density);
    assert_eq!(t.window.get_current_page(), 9);
}

#[test]
fn a_restored_page_renders_in_paged_mode_at_a_zoom_of_its_own() {
    let t = tabs();
    t.open("a.pdf", 60);
    let a = t.viewer(0);
    a.set_viewport(1000.0, 900.0);
    a.set_continuous(false);
    a.zoom_in();
    a.go_to_page("50");
    t.window.invoke_close_tab(0);
    let _ = t.take_render_requests();

    t.open("a.pdf", 60);
    t.viewer(0).set_viewport(1000.0, 900.0);
    assert_eq!(t.window.get_current_page(), 50);
    let requests = t.take_render_requests();
    assert!(requests.contains(&49), "the restored page was not asked for, only {requests:?}");
    assert!(!requests.contains(&0), "asked for the first page, which is not shown");
}

#[test]
fn a_document_never_opened_before_gets_the_defaults() {
    let t = tabs();
    t.open("a.pdf", 20);
    t.viewer(0).set_spread(Spread::Even);
    t.viewer(0).set_continuous(false);
    t.window.invoke_close_tab(0);

    t.open("b.pdf", 20);
    assert!(t.window.get_continuous());
    assert_eq!(t.window.get_spread_mode(), 0);
    assert_eq!(t.window.get_current_page(), 1);
}

#[test]
fn a_continuous_position_waits_for_the_viewport() {
    let t = tabs();
    t.open("a.pdf", 20);
    t.viewer(0).set_viewport(800.0, 600.0);
    t.viewer(0).go_to_page("7");
    let scroll = t.window.get_scroll_y();
    t.window.invoke_close_tab(0);

    t.open("a.pdf", 20);
    // The page counter shows the restored page at once, but the offset that
    // reaches it depends on the zoom the viewport decides.
    assert_eq!(t.window.get_current_page(), 7);
    assert_eq!(t.window.get_scroll_y(), 0.0);

    // The list reports its initial offset before the viewport is known, which
    // must not overwrite the restored position.
    t.viewer(0).scrolled(0.0);
    t.viewer(0).set_viewport(800.0, 600.0);
    assert_eq!(t.window.get_scroll_y(), scroll);
    assert_eq!(t.window.get_current_page(), 7);
}

#[test]
fn settings_and_tabs_survive_a_restart() {
    let directory = Scratch::new("restart");
    let settings = directory.join("state").join("documents.json");
    let (a, b) = (directory.join("a.pdf"), directory.join("b.pdf"));
    write_pdf(&a, 6);
    write_pdf(&b, 3);

    {
        let run = run_with(&settings);
        run.open_file(&a);
        run.open_file(&b);
        run.window.invoke_select_tab(0);
        run.viewer(0).set_spread(Spread::Even);
        run.viewer(0).set_continuous(false);
        run.viewer(0).go_to_page("4");
        run.save();
    }

    let run = run_with(&settings);
    run.restore();
    assert_eq!(run.titles(), ["a.pdf", "b.pdf"]);
    assert_eq!(run.active_tab(), 0);
    assert_eq!(run.window.get_spread_mode(), 2);
    assert!(!run.window.get_continuous());
    assert_eq!(run.window.get_current_page(), 4);

    // The other tab kept the defaults it was left with.
    run.window.invoke_select_tab(1);
    run.finish_loading();
    assert_eq!(run.window.get_spread_mode(), 0);
    assert!(run.window.get_continuous());
}

#[test]
fn only_the_tab_shown_is_loaded_until_the_others_are_looked_at() {
    let directory = Scratch::new("lazy");
    let settings = directory.join("documents.json");
    let paths = ["a.pdf", "b.pdf", "c.pdf"].map(|name| directory.join(name));
    {
        let run = run_with(&settings);
        for path in &paths {
            write_pdf(path, 6);
            run.open_file(path);
        }
        run.window.invoke_select_tab(2);
        run.viewer(2).go_to_page("5");
        run.window.invoke_toggle_bookmark();
        run.window.invoke_select_tab(1);
        run.save();
    }

    // The others are there by name from the start. A run that never looks at
    // them keeps them for the next, along with their views.
    for _ in 0..2 {
        let run = run_with(&settings);
        run.restore();
        assert_eq!(run.titles(), ["a.pdf", "b.pdf", "c.pdf"]);
        assert_eq!(run.active_tab(), 1);
        assert_eq!(run.loaded(), [false, true, false]);
        run.save();
    }

    let run = run_with(&settings);
    run.restore();
    run.window.invoke_select_tab(2);
    assert_eq!(run.status(), "Loading c.pdf…");
    run.finish_loading();
    assert_eq!(run.loaded(), [false, true, true]);
    assert_eq!(run.window.get_current_page(), 5);
    assert_eq!(run.flags().len(), 1);

    // Closing down to a tab not looked at yet shows it, so loads it.
    run.window.invoke_close_tab(2);
    run.window.invoke_close_tab(1);
    run.finish_loading();
    assert_eq!(run.titles(), ["a.pdf"]);
    assert_eq!(run.window.get_page_count(), 6);
}

#[test]
fn going_through_the_tabs_leaves_the_settings_to_the_autosave() {
    let directory = Scratch::new("switching");
    let settings = directory.join("documents.json");
    let paths = ["a.pdf", "b.pdf"].map(|name| directory.join(name));
    {
        let run = run_with(&settings);
        for path in &paths {
            write_pdf(path, 6);
            run.open_file(path);
        }
        run.save();
    }

    {
        let run = run_with(&settings);
        run.restore();
        run.autosave();
        std::fs::remove_file(&settings).unwrap();
        run.window.invoke_select_tab(0);
        run.finish_loading();
    }
    assert!(!settings.exists(), "showing a tab for the first time saved the settings");
}

#[test]
fn a_document_opens_as_another_viewer_has_left_it_since() {
    let directory = Scratch::new("two-viewers");
    let settings = directory.join("documents.json");
    let paths = ["a.pdf", "b.pdf", "c.pdf"].map(|name| directory.join(name));
    for path in &paths {
        write_pdf(path, 6);
    }
    let [a, b, c] = &paths;
    {
        let run = run_with(&settings);
        run.open_file(a);
        run.open_file(b);
        run.save();
    }

    // To the first, a.pdf is a tab it has yet to show, and c.pdf unheard of.
    let first = run_with(&settings);
    first.restore();
    assert_eq!(first.loaded(), [false, true]);
    {
        let second = run_with(&settings);
        for path in [a, c] {
            second.open_file(path);
            second.window.invoke_go_to_page("4".into());
            second.window.invoke_toggle_bookmark();
        }
        second.save();
    }

    first.window.invoke_select_tab(0);
    first.finish_loading();
    assert_eq!(first.window.get_current_page(), 4);
    assert_eq!(first.flags().len(), 1);
    first.open_file(c);
    assert_eq!(first.window.get_current_page(), 4);
    assert_eq!(first.flags().len(), 1);
    first.save();
    drop(first);

    let run = run_with(&settings);
    run.open_file(a);
    assert_eq!(run.window.get_current_page(), 4);
    assert_eq!(run.flags().len(), 1);
}

#[test]
fn opening_a_restored_document_shows_and_loads_its_tab() {
    let directory = Scratch::new("restored-again");
    let settings = directory.join("documents.json");
    let (a, b) = (directory.join("a.pdf"), directory.join("b.pdf"));
    write_pdf(&a, 2);
    write_pdf(&b, 3);
    {
        let run = run_with(&settings);
        run.open_file(&a);
        run.open_file(&b);
        run.save();
    }

    let run = run_with(&settings);
    run.restore();
    assert_eq!(run.loaded(), [false, true]);
    run.open_file(&a);
    assert_eq!(run.titles(), ["a.pdf", "b.pdf"]);
    assert_eq!(run.active_tab(), 0);
    assert_eq!(run.window.get_page_count(), 2);
}

#[test]
fn the_neighbour_of_a_shown_document_gone_since_last_time_is_shown() {
    let directory = Scratch::new("shown-gone");
    let settings = directory.join("documents.json");
    let paths = ["a.pdf", "b.pdf", "c.pdf"].map(|name| directory.join(name));
    {
        let run = run_with(&settings);
        for path in &paths {
            write_pdf(path, 2);
            run.open_file(path);
        }
        run.window.invoke_select_tab(1);
        run.save();
    }
    std::fs::remove_file(&paths[1]).unwrap();

    let run = run_with(&settings);
    run.restore();
    assert_eq!(run.titles(), ["a.pdf", "c.pdf"]);
    assert_eq!(run.active_tab(), 1);
    assert_eq!(run.loaded(), [false, true]);
}

#[test]
fn a_document_gone_since_last_time_is_not_reopened() {
    let directory = Scratch::new("gone");
    let settings = directory.join("documents.json");
    let (a, b) = (directory.join("a.pdf"), directory.join("b.pdf"));
    write_pdf(&a, 2);
    write_pdf(&b, 2);

    {
        let run = run_with(&settings);
        run.open_file(&a);
        run.open_file(&b);
        run.save();
    }
    std::fs::remove_file(&a).unwrap();

    let run = run_with(&settings);
    run.restore();
    assert_eq!(run.titles(), ["b.pdf"]);
    assert_eq!(run.active_tab(), 0);
}

#[test]
fn closing_every_tab_leaves_nothing_to_reopen() {
    let directory = Scratch::new("closed");
    let settings = directory.join("documents.json");
    let a = directory.join("a.pdf");
    write_pdf(&a, 2);

    {
        let run = run_with(&settings);
        run.open_file(&a);
        run.window.invoke_close_tab(0);
    }

    let run = run_with(&settings);
    run.restore();
    assert!(run.titles().is_empty());
    assert_eq!(run.window.get_page_count(), 0);
}

#[test]
fn how_the_images_are_listed_is_remembered_across_runs() {
    let directory = Scratch::new("image-filters");
    let file = directory.join("documents.json");
    {
        let t = run_with(&file);
        assert!(t.window.get_hide_small_images());
        assert!(t.window.get_group_repeated_images());
        t.window.invoke_image_filters_changed(false, true);
        t.save();
    }
    let t = run_with(&file);
    assert!(!t.window.get_hide_small_images());
    assert!(t.window.get_group_repeated_images());
}

// Only here, as macOS has no files with such names.
#[cfg(target_os = "linux")]
#[test]
fn a_document_whose_name_is_not_utf8_opens_and_reopens() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let directory = Scratch::new("raw-name");
    let settings = directory.join("documents.json");
    let document = directory.join(OsStr::from_bytes(b"caf\xe9.pdf"));
    write_pdf(&directory.join("plain.pdf"), 6);
    std::fs::rename(directory.join("plain.pdf"), &document).unwrap();

    {
        let run = run_with(&settings);
        run.open_file(&document);
        assert_eq!(run.titles(), ["caf\u{fffd}.pdf"]);
        run.viewer(0).go_to_page("4");
        run.save();
    }

    let run = run_with(&settings);
    run.restore();
    assert_eq!(run.titles(), ["caf\u{fffd}.pdf"]);
    assert_eq!(run.window.get_current_page(), 4);
}
