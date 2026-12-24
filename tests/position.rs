#![cfg(feature = "testing")]

//! Changing how pages are laid out must not lose the reader's place: switching
//! the spread, switching between continuous and paged, zooming, fitting and
//! resizing all keep the page being read at the top of the view.

use melkkipdf::Spread;
use melkkipdf::testing::Harness;

const PAGES: usize = 60;

fn setup() -> Harness {
    let h = Harness::uniform(PAGES, 600.0, 800.0);
    h.viewport(1000.0, 900.0);
    h
}

/// Does what the live list does whenever its offset changes: reports it back,
/// which is also what moves the page counter.
fn settle(h: &Harness) {
    if h.continuous() {
        h.viewer.scrolled(-h.scroll_y());
    }
}

/// Asserts the 0-based `page` is in the row at the top of the view once the
/// list has reported its offset.
#[track_caller]
fn assert_reading(h: &Harness, page: i32, context: &str) {
    settle(h);
    let top = h.pages_at_top();
    assert!(top.contains(&page), "{context}: reading page {} but the top row is {top:?}", page + 1);
    let counter = h.current_page() - 1;
    assert!(
        top.contains(&counter),
        "{context}: the counter says {} but the top row is {top:?}",
        counter + 1
    );
}

/// Opens at the 0-based `page`, checking the jump itself landed there.
fn go_to(h: &Harness, page: i32) {
    h.viewer.go_to_page(&(page + 1).to_string());
    assert_reading(h, page, "after go_to_page");
}

/// A named step in a sequence of view changes.
type Step<T> = (&'static str, fn(&T));

const SPREADS: [(Spread, &str); 3] =
    [(Spread::None, "single"), (Spread::Odd, "odd"), (Spread::Even, "even")];
/// A left page in odd spreads, a right page in odd spreads, and one near the end.
const START_PAGES: [i32; 3] = [10, 11, 57];

#[test]
fn changing_the_spread_keeps_the_page() {
    for continuous in [true, false] {
        for (from, from_name) in SPREADS {
            for (to, to_name) in SPREADS {
                for page in START_PAGES {
                    let h = setup();
                    h.viewer.set_continuous(continuous);
                    h.viewer.set_spread(from);
                    go_to(&h, page);
                    h.viewer.set_spread(to);
                    let mode = if continuous { "continuous" } else { "paged" };
                    assert_reading(&h, page, &format!("{mode}, {from_name} to {to_name}"));
                }
            }
        }
    }
}

#[test]
fn switching_between_continuous_and_paged_keeps_the_page() {
    for (spread, name) in SPREADS {
        for page in START_PAGES {
            let h = setup();
            h.viewer.set_spread(spread);
            go_to(&h, page);
            h.viewer.set_continuous(false);
            assert_reading(&h, page, &format!("{name}, to paged"));
            h.viewer.set_continuous(true);
            assert_reading(&h, page, &format!("{name}, back to continuous"));
        }
    }
}

#[test]
fn cycling_through_every_mode_keeps_the_page() {
    let h = setup();
    go_to(&h, 23);
    for step in 0..12 {
        match step % 4 {
            0 => h.viewer.set_spread(Spread::Odd),
            1 => h.viewer.toggle_continuous(),
            2 => h.viewer.set_spread(Spread::Even),
            _ => h.viewer.set_spread(Spread::None),
        }
        assert_reading(&h, 23, &format!("step {step}"));
    }
}

#[test]
fn zooming_and_fitting_keep_the_page() {
    for continuous in [true, false] {
        let h = setup();
        h.viewer.set_continuous(continuous);
        go_to(&h, 30);
        let steps: [Step<Harness>; 5] = [
            ("zoom in", |h| h.viewer.zoom_in()),
            ("zoom in again", |h| h.viewer.zoom_in()),
            ("zoom out", |h| h.viewer.zoom_out()),
            ("page width", |h| h.viewer.fit_width()),
            ("page fit", |h| h.viewer.fit_page()),
        ];
        for (name, step) in steps {
            step(&h);
            assert_reading(&h, 30, name);
        }
    }
}

#[test]
fn resizing_the_window_keeps_the_page() {
    let h = setup();
    h.viewer.fit_width();
    go_to(&h, 30);
    for (width, height) in [(600.0, 900.0), (1400.0, 700.0), (1000.0, 900.0)] {
        h.viewport(width, height);
        assert_reading(&h, 30, &format!("resized to {width}x{height}"));
    }
}

#[test]
fn a_page_scrolled_partway_into_stays_on_top() {
    let h = setup();
    go_to(&h, 11);
    // Scroll a third of a row further, as the wheel would, then regroup.
    let row = -h.scroll_y() / 11.0;
    h.scroll_by_user(-h.scroll_y() + row / 3.0);
    assert_reading(&h, 11, "scrolled partway");
    h.viewer.set_spread(Spread::Odd);
    assert_reading(&h, 11, "odd spread");
    h.viewer.set_spread(Spread::None);
    assert_reading(&h, 11, "single again");
}

// The tests below run the real list view: the window is shown and laid out
// between steps, so the list reports its offset back through the app the way
// it does on screen, including where its own layout moves it.

use std::time::Duration;

use melkkipdf::testing::{Tabs, pages_at_top};
use slint::ComponentHandle;

/// A shown window with the app wired up, sized like a small desktop window.
fn live() -> Tabs {
    let t = Tabs::new();
    t.window.window().set_size(slint::LogicalSize::new(1000.0, 900.0));
    t.window.show().unwrap();
    t
}

/// Lets the window lay itself out and run what that triggers, a few rounds
/// over, as successive frames would.
fn pump(t: &Tabs) {
    for _ in 0..6 {
        i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(20));
        // Looking the rows up lays the list out, as drawing a frame would.
        let _ = i_slint_backend_testing::ElementHandle::find_by_element_type_name(
            &t.window,
            "PageRowView",
        )
        .count();
    }
}

#[track_caller]
fn assert_live_reading(t: &Tabs, page: i32, context: &str) {
    pump(t);
    let top = pages_at_top(&t.window);
    assert!(top.contains(&page), "{context}: reading page {} but the top row is {top:?}", page + 1);
    assert_eq!(t.window.get_current_page(), page + 1, "{context}: the counter moved");
}

#[test]
fn live_spread_changes_keep_the_page() {
    for (from, from_name) in SPREADS {
        for (to, to_name) in SPREADS {
            for page in [29, 30] {
                let t = live();
                t.open("a.pdf", PAGES);
                pump(&t);
                t.viewer(0).set_spread(from);
                t.viewer(0).go_to_page(&(page + 1).to_string());
                assert_live_reading(&t, page, &format!("{from_name}, after go_to_page"));
                t.viewer(0).set_spread(to);
                assert_live_reading(&t, page, &format!("{from_name} to {to_name}"));
            }
        }
    }
}

#[test]
fn live_mode_zoom_and_fit_changes_keep_the_page() {
    let t = live();
    t.open("a.pdf", PAGES);
    pump(&t);
    t.viewer(0).go_to_page("31");
    let steps: [Step<Tabs>; 8] = [
        ("odd spread", |t| t.viewer(0).set_spread(Spread::Odd)),
        ("paged", |t| t.viewer(0).set_continuous(false)),
        ("continuous", |t| t.viewer(0).set_continuous(true)),
        ("zoom in", |t| t.viewer(0).zoom_in()),
        ("page width", |t| t.viewer(0).fit_width()),
        ("even spread", |t| t.viewer(0).set_spread(Spread::Even)),
        ("zoom out", |t| t.viewer(0).zoom_out()),
        ("single", |t| t.viewer(0).set_spread(Spread::None)),
    ];
    for (name, step) in steps {
        step(&t);
        assert_live_reading(&t, 30, name);
    }
}

/// Moves the list to `offset` as the wheel does.
fn scroll_to(t: &Tabs, offset: f32) {
    t.viewer(0).user_scrolled();
    t.window.set_scroll_y(-offset);
    pump(t);
}

#[test]
fn the_page_being_read_at_the_end_follows_the_reader() {
    let t = live();
    // Slides of which between two and three fit the view.
    t.open_sized("deck.pdf", 40, 800.0, 300.0);
    pump(&t);
    let reading = |page: i32, context: &str| {
        pump(&t);
        assert_eq!(t.window.get_current_page(), page, "{context}");
        assert_eq!(t.viewer(0).reading_page() as i32 + 1, page, "{context}");
    };
    t.viewer(0).nav_end();
    reading(40, "End");
    let end = -t.window.get_scroll_y();

    // The page asked for is the one being read, though the end of the
    // document keeps it from the top of the view.
    for page in ["39", "40"] {
        t.viewer(0).go_to_page(page);
        reading(page.parse().unwrap(), "asked for");
        assert_eq!(-t.window.get_scroll_y(), end, "the view moved");
    }

    // Scrolling away gives the page at the top, and scrolling back down the
    // last one, whatever was asked for before.
    t.viewer(0).go_to_page("39");
    pump(&t);
    scroll_to(&t, 0.0);
    reading(1, "scrolled to the start");
    scroll_to(&t, end - 100.0);
    reading(37, "scrolled near the end");
    scroll_to(&t, end);
    reading(40, "scrolled to the end");
    t.viewer(0).nav_line(-1);
    reading(37, "a line up");
    t.viewer(0).nav_line(1);
    reading(40, "a line down");

    // It is also the page that stays when the layout changes, and the one
    // remembered for the next time.
    assert_eq!(t.viewer(0).settings().page, 39);
    t.viewer(0).set_continuous(false);
    reading(40, "paged");
    t.viewer(0).set_continuous(true);
    reading(40, "continuous again");
    t.viewer(0).zoom_out();
    reading(40, "zoomed out");

    // Page Down goes on to the last page and stays there, and Page Up
    // scrolls back to the start of the page at the top.
    t.viewer(0).fit_page();
    t.viewer(0).go_to_page("39");
    pump(&t);
    for step in 0..3 {
        t.viewer(0).nav_page(1);
        reading(40, &format!("page down {step}"));
    }
    t.viewer(0).nav_page(-1);
    pump(&t);
    assert!(-t.window.get_scroll_y() < end, "page up did not scroll");
    reading(38, "page up");
}

#[test]
fn every_page_can_be_read_in_a_document_all_in_view() {
    let t = live();
    t.open_sized("strips.pdf", 3, 800.0, 100.0);
    pump(&t);
    assert_eq!(t.window.get_current_page(), 1);
    for page in ["3", "2", "1"] {
        t.viewer(0).go_to_page(page);
        pump(&t);
        assert_eq!(t.window.get_current_page().to_string(), page);
    }
    t.viewer(0).nav_end();
    pump(&t);
    assert_eq!(t.window.get_current_page(), 3);
    t.viewer(0).nav_home();
    pump(&t);
    assert_eq!(t.window.get_current_page(), 1);
}

#[test]
fn the_last_spread_reads_as_the_page_asked_for() {
    for continuous in [true, false] {
        let h = Harness::uniform(40, 600.0, 800.0);
        h.viewport(1000.0, 900.0);
        h.viewer.set_spread(Spread::Odd);
        h.viewer.set_continuous(continuous);
        let reading = |page: i32| {
            settle(&h);
            assert_eq!(h.current_page(), page);
            assert_eq!(h.viewer.reading_page() as i32 + 1, page);
        };
        h.viewer.go_to_page("39");
        reading(39);
        h.viewer.nav_end();
        reading(40);
        h.viewer.nav_page(-1);
        reading(37);
        h.viewer.nav_page(1);
        reading(40);
        h.viewer.go_to_page("2");
        h.viewer.nav_home();
        reading(1);
    }
}

#[test]
fn a_view_brought_to_the_end_by_a_resize_or_a_zoom_reads_the_last_page() {
    let t = live();
    t.open_sized("deck.pdf", 40, 800.0, 300.0);
    pump(&t);
    let resize = |height: f32| {
        t.window.window().set_size(slint::LogicalSize::new(1000.0, height));
        pump(&t);
    };
    let reading = |page: i32, context: &str| {
        pump(&t);
        assert_eq!(t.window.get_current_page(), page, "{context}");
        assert_eq!(t.viewer(0).reading_page() as i32 + 1, page, "{context}");
    };
    t.viewer(0).nav_end();
    reading(40, "End");
    resize(600.0);
    resize(900.0);
    reading(40, "made shorter and tall again");

    let viewer = t.viewer(0);
    let pinch = || {
        viewer.pinch_started();
        viewer.pinch_moved(0.8, 0.0, 0.0);
        viewer.pinch_ended();
    };
    let zooms: [(&str, &dyn Fn()); 2] =
        [("zooming out", &|| viewer.zoom_out()), ("a pinch", &pinch)];
    for (name, zoom_out) in zooms {
        viewer.fit_width();
        viewer.go_to_page("36");
        reading(36, name);
        for _ in 0..6 {
            zoom_out();
            pump(&t);
        }
        reading(40, name);
    }

    // A page asked for near the end is the one read until the reader goes on.
    t.viewer(0).go_to_page("39");
    reading(39, "asked for");
    t.viewer(0).nav_line(1);
    reading(40, "a line down");
}

#[test]
fn live_switching_tabs_keeps_each_tabs_page() {
    let t = live();
    // Different page shapes give the two documents different row heights,
    // which is what trips the list up when one replaces the other.
    t.open("portrait.pdf", PAGES);
    pump(&t);
    t.viewer(0).go_to_page("41");
    pump(&t);
    t.open_sized("landscape.pdf", 90, 800.0, 450.0);
    pump(&t);
    t.viewer(1).go_to_page("12");
    pump(&t);

    for round in 0..3 {
        t.window.invoke_select_tab(0);
        assert_live_reading(&t, 40, &format!("round {round}, portrait"));
        t.window.invoke_select_tab(1);
        assert_live_reading(&t, 11, &format!("round {round}, landscape"));
    }
}
