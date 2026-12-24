#![cfg(feature = "testing")]

//! Links on the pages: a click follows one to its page, dog-earing the page
//! left, or hands its address to the system, while a drag from one selects
//! text as a drag anywhere does. Uses Slint's testing backend so the tests
//! run without a display.

mod common;

use common::pointer::{self, touch};
use common::{Scratch, broken_link, link_to_page, link_to_uri, page_object, write_linked_pdf};
use i_slint_core::input::TouchPhase;
use melkkipdf::testing::{Area, Harness, LinkTarget, PageLink, Tabs};

/// Where the harness's text sits on a page: lines start 72pt from the top,
/// 14pt tall and 20pt apart, and characters are 7pt wide from 72pt in.
fn at(line: usize, column: usize) -> (f32, f32) {
    (72.0 + column as f32 * 7.0 + 2.0, 72.0 + line as f32 * 20.0 + 7.0)
}

/// A point on the right half of a character, which a selection takes in.
fn after(line: usize, column: usize) -> (f32, f32) {
    let (x, y) = at(line, column);
    (x + 3.0, y)
}

/// A link over `count` characters from `column` on `line`.
fn link_over(line: usize, column: usize, count: usize, target: LinkTarget) -> PageLink {
    let area = Area {
        x: 72.0 + column as f32 * 7.0,
        y: 72.0 + line as f32 * 20.0,
        width: count as f32 * 7.0,
        height: 14.0,
    };
    PageLink { area, target }
}

fn harness() -> Harness {
    let h = Harness::uniform(3, 600.0, 800.0);
    h.viewport(1000.0, 900.0);
    h.index_text(&[&["Read chapter two for more"], &[""], &["Chapter two"]]);
    let target = LinkTarget::Page { page: 2, top: Some(100.0) };
    h.viewer.set_links(vec![vec![link_over(0, 5, 7, target)], vec![], vec![]]);
    h
}

#[test]
fn letting_go_on_a_link_hands_it_over_to_be_followed() {
    let h = harness();
    assert!(h.viewer.link_under(0, at(0, 6).0, at(0, 6).1));
    assert!(!h.viewer.link_under(0, at(0, 1).0, at(0, 1).1));
    assert!(!h.viewer.link_under(1, at(0, 6).0, at(0, 6).1));

    let (x, y) = at(0, 6);
    h.viewer.select_from(0, x, y);
    let followed = h.viewer.select_done();
    assert_eq!(
        followed.map(|link| link.target),
        Some(LinkTarget::Page { page: 2, top: Some(100.0) })
    );
    assert!(h.selection(0).is_empty(), "a click on a link selects nothing");
}

#[test]
fn a_drag_from_a_link_selects_text_instead_of_following_it() {
    let h = harness();
    let (x, y) = at(0, 5);
    h.viewer.select_from(0, x, y);
    // A wobble within a click's reach is still a click.
    h.viewer.select_to(0, x + 0.2, y + 0.2);
    assert!(h.selection(0).is_empty());
    let (to_x, to_y) = at(0, 20);
    h.viewer.select_to(0, to_x, to_y);
    assert!(!h.selection(0).is_empty(), "the drag selects from where it pressed");
    assert!(h.viewer.select_done().is_none(), "a drag follows no link");
    let text = h.viewer.selected_text().unwrap_or_default();
    assert!(text.starts_with("chapter"), "selected {text:?}");
}

#[test]
fn a_press_beside_a_link_selects_as_before() {
    let h = harness();
    let (x, y) = at(0, 1);
    h.viewer.select_from(0, x, y);
    let (to_x, to_y) = after(0, 3);
    h.viewer.select_to(0, to_x, to_y);
    assert!(h.viewer.select_done().is_none());
    assert_eq!(h.viewer.selected_text().as_deref(), Some("ead"));
}

#[test]
fn a_click_on_a_link_lets_go_of_the_selection() {
    let h = harness();
    let (x, y) = at(0, 1);
    h.viewer.select_from(0, x, y);
    let (to_x, to_y) = at(0, 3);
    h.viewer.select_to(0, to_x, to_y);
    h.viewer.select_done();
    assert!(!h.selection(0).is_empty());
    let (x, y) = at(0, 6);
    h.viewer.select_from(0, x, y);
    assert!(h.selection(0).is_empty());
    h.viewer.select_done();
}

#[test]
fn a_press_on_a_link_given_up_is_not_followed_by_a_later_click() {
    let t = Tabs::new();
    t.open("a.pdf", 3);
    t.open("b.pdf", 3);
    t.window.invoke_select_tab(0);
    t.index_text(0, &[&["Read chapter two for more"], &[], &[]]);
    let viewer = t.viewer(0);
    let link = || link_over(0, 5, 7, LinkTarget::Page { page: 2, top: None });
    viewer.set_links(vec![vec![link()], vec![], vec![]]);
    let ((on_x, on_y), (beside_x, beside_y)) = (at(0, 6), at(0, 20));

    // The button is let go of over another tab.
    viewer.select_from(0, on_x, on_y);
    t.window.invoke_select_tab(1);
    t.window.invoke_select_tab(0);
    assert!(viewer.select_done().is_none(), "the other tab's release followed the link");

    // Esc lets go of the press along with the selection.
    viewer.select_from(0, on_x, on_y);
    viewer.clear_selection();
    assert!(viewer.select_done().is_none(), "a press given up followed the link");

    // A press whose release never came does not outlive the next one.
    viewer.select_from(0, on_x, on_y);
    viewer.select_from(0, beside_x, beside_y);
    assert!(viewer.select_done().is_none(), "a click beside the link followed it");
}

/// A shown window with a web link on the first page, and where in the window
/// the link is.
fn shown_link(continuous: bool) -> (Tabs, (f32, f32)) {
    let t = Tabs::new();
    t.open("a.pdf", 3);
    pointer::show(&t);
    t.viewer(0).set_continuous(continuous);
    pointer::pump(&t);
    let link = link_over(0, 5, 7, LinkTarget::Uri("https://example.com/".into()));
    t.viewer(0).set_links(vec![vec![link], vec![], vec![]]);
    let (x, y) = at(0, 8);
    let place = pointer::on_top_page(&t, x, y);
    (t, place)
}

#[test]
fn a_tap_on_a_link_follows_it() {
    for continuous in [false, true] {
        let (t, link) = shown_link(continuous);
        touch(&t, 0, link, TouchPhase::Started);
        pointer::pump(&t);
        touch(&t, 0, link, TouchPhase::Ended);
        assert_eq!(t.opened().len(), 1, "continuous: {continuous}");
    }
}

#[test]
fn a_pinch_with_a_finger_on_a_link_does_not_follow_it() {
    // The second finger lands after the list has passed the first one's
    // press on to the page, or before it.
    for (continuous, wait) in [(false, true), (true, true), (true, false)] {
        let (t, (x, y)) = shown_link(continuous);
        touch(&t, 0, (x, y), TouchPhase::Started);
        if wait {
            pointer::pump(&t);
        }
        touch(&t, 1, (x, y + 200.0), TouchPhase::Started);
        assert!(t.opened().is_empty(), "the second finger followed the link");
        let zoom = t.viewer(0).settings().zoom;
        for step in 1..5 {
            touch(&t, 1, (x, y + 200.0 + step as f32 * 20.0), TouchPhase::Moved);
        }
        assert!(t.viewer(0).settings().zoom > zoom, "the pinch did not zoom");

        // The finger still down once the other lifts is no tap either. The
        // pinch moved the link, so one over the whole page stands in for it.
        let mut link = t.viewer(0).page_links(0).remove(0);
        link.area = Area { x: 0.0, y: 0.0, width: 600.0, height: 800.0 };
        t.viewer(0).set_links(vec![vec![link], vec![], vec![]]);
        touch(&t, 1, (x, y + 280.0), TouchPhase::Ended);
        touch(&t, 0, (x, y), TouchPhase::Ended);
        pointer::pump(&t);
        assert!(t.opened().is_empty(), "the last finger followed the link");
    }
}

/// Asserts that no link was followed, and that the next tap on `link`
/// follows it, once.
#[track_caller]
fn assert_the_next_tap_is_the_first(t: &Tabs, link: (f32, f32), context: &str) {
    pointer::pump(t);
    assert!(t.opened().is_empty(), "{context}: followed the link");
    touch(t, 0, link, TouchPhase::Started);
    touch(t, 0, link, TouchPhase::Ended);
    pointer::pump(t);
    assert_eq!(t.opened().len(), 1, "{context}: the next tap did not follow the link");
}

#[test]
fn several_fingers_on_a_link_do_not_follow_it() {
    use TouchPhase::{Cancelled, Ended, Moved, Started};
    // The second finger lands 200 pixels below the first, and the third
    // another 200, or on the toolbar, and each moves by so much.
    type Steps = &'static [(i32, f32, TouchPhase)];
    let touches: [(&str, Steps); 8] = [
        ("the second lifts first", &[(1, 0.0, Ended), (0, 0.0, Ended)]),
        ("the first lifts first", &[(0, 0.0, Ended), (1, 0.0, Ended)]),
        ("both are taken", &[(1, 0.0, Cancelled), (0, 0.0, Cancelled)]),
        (
            "a pinch",
            &[
                (1, 40.0, Moved),
                (1, 20.0, Moved),
                (1, 0.0, Moved),
                (1, 0.0, Ended),
                (0, 0.0, Ended),
            ],
        ),
        (
            "a pinch, the first lifting first",
            &[
                (1, 40.0, Moved),
                (1, 20.0, Moved),
                (1, 0.0, Moved),
                (0, 0.0, Ended),
                (1, 0.0, Ended),
            ],
        ),
        (
            "a pinch that is taken",
            &[(1, 40.0, Moved), (1, 0.0, Moved), (0, 0.0, Cancelled), (1, 0.0, Cancelled)],
        ),
        ("a third finger", &[(2, 0.0, Started), (1, 0.0, Ended), (0, 0.0, Ended), (2, 0.0, Ended)]),
        (
            "a second lands again",
            &[(1, 0.0, Ended), (1, 0.0, Started), (0, 0.0, Ended), (1, 0.0, Ended)],
        ),
    ];
    for (name, steps) in touches {
        // With the press passed on by the list or still held back by it, and
        // with time between the steps or none.
        for (continuous, wait, pause) in [
            (false, true, true),
            (true, true, true),
            (true, true, false),
            (true, false, true),
            (true, false, false),
        ] {
            let context = format!("{name}, continuous: {continuous}, {wait}, {pause}");
            let (t, (x, y)) = shown_link(continuous);
            // Every finger is on the link.
            let mut link = t.viewer(0).page_links(0).remove(0);
            link.area = Area { x: 0.0, y: 0.0, width: 600.0, height: 800.0 };
            t.viewer(0).set_links(vec![vec![link], vec![], vec![]]);
            let place = |finger: i32, moved: f32| (x, y + finger as f32 * 200.0 + moved);
            touch(&t, 0, place(0, 0.0), Started);
            if wait {
                pointer::pump(&t);
            }
            touch(&t, 1, place(1, 0.0), Started);
            for (finger, moved, phase) in steps {
                if pause {
                    pointer::pump(&t);
                }
                touch(&t, *finger, place(*finger, *moved), *phase);
            }
            assert_the_next_tap_is_the_first(&t, (x, y), &context);
        }
    }
}

#[test]
fn a_finger_beside_the_document_keeps_the_other_from_tapping() {
    for continuous in [false, true] {
        let (t, link) = shown_link(continuous);
        touch(&t, 0, (500.0, 5.0), TouchPhase::Started);
        touch(&t, 1, link, TouchPhase::Started);
        touch(&t, 0, (500.0, 5.0), TouchPhase::Ended);
        touch(&t, 1, link, TouchPhase::Ended);
        assert_the_next_tap_is_the_first(&t, link, &format!("continuous: {continuous}"));
    }
}

#[test]
fn a_touch_the_system_takes_does_not_follow_a_link() {
    for (continuous, wait) in [(false, true), (true, true), (true, false)] {
        let (t, link) = shown_link(continuous);
        touch(&t, 0, link, TouchPhase::Started);
        if wait {
            pointer::pump(&t);
        }
        touch(&t, 0, link, TouchPhase::Cancelled);
        assert_the_next_tap_is_the_first(&t, link, &format!("continuous: {continuous}, {wait}"));
    }
}

#[test]
fn a_finger_that_never_lifts_does_not_keep_later_ones_from_tapping() {
    // Wayland says nothing of the fingers on a touchscreen that goes away, and
    // counts them from the start again on the next.
    for continuous in [false, true] {
        let (t, link) = shown_link(continuous);
        touch(&t, 0, link, TouchPhase::Started);
        pointer::pump(&t);
        assert_the_next_tap_is_the_first(&t, link, &format!("continuous: {continuous}"));
    }
}

#[test]
fn a_press_on_a_link_taken_away_does_not_follow_it() {
    let (t, link) = shown_link(false);
    pointer::press(&t, link);
    pointer::cancel(&t);
    assert!(t.opened().is_empty());
    // The next click there does.
    pointer::press(&t, link);
    pointer::release(&t, link);
    assert_eq!(t.opened().len(), 1);
}

/// The links in a file: a page's own `/Rect` and `/Dest` are in PDF user
/// space, with the origin at the bottom-left of its 792pt tall page, and
/// come out in points from the top-left corner like everything else.
#[test]
fn links_in_a_document_go_to_their_page_or_open_their_address() {
    let directory = Scratch::new("links-real");
    let path = directory.join("linked.pdf");
    let annotations = vec![
        link_to_page([72.0, 680.0, 200.0, 700.0], 3, 500.0),
        link_to_uri([72.0, 640.0, 200.0, 660.0], "https://example.com/paper"),
        link_to_uri([72.0, 600.0, 200.0, 620.0], "javascript:alert(1)"),
    ];
    write_linked_pdf(&path, &[&["Contents"], &[""], &[""], &["Chapter"]], &[annotations]);

    let t = Tabs::new();
    t.open_file(&path);
    let links = t.viewer(0).page_links(0);
    assert_eq!(links.len(), 3, "{links:?}");
    assert_eq!(links[0].target, LinkTarget::Page { page: 3, top: Some(292.0) });
    let area = links[0].area;
    assert!((area.x - 72.0).abs() < 0.5 && (area.y - 92.0).abs() < 0.5, "{area:?}");
    assert!((area.width - 128.0).abs() < 0.5 && (area.height - 20.0).abs() < 0.5, "{area:?}");
    assert_eq!(links[1].target, LinkTarget::Uri("https://example.com/paper".into()));
    assert!(t.viewer(0).page_links(1).is_empty());

    // The link to a page goes there and dog-ears the page left.
    t.window.invoke_select_from(0, 100.0, 100.0);
    t.window.invoke_select_done();
    assert_eq!(t.window.get_current_page(), 4);
    assert_eq!(t.return_page(), Some(0));

    // The web address is handed on and said so.
    t.window.invoke_select_from(0, 100.0, 140.0);
    t.window.invoke_select_done();
    assert_eq!(t.opened(), vec!["https://example.com/paper".to_string()]);
    assert!(t.window.get_notice().contains("example.com"), "{}", t.window.get_notice());

    // A script is not, and the notice says what the link was.
    t.window.invoke_select_from(0, 100.0, 180.0);
    t.window.invoke_select_done();
    assert_eq!(t.opened().len(), 1);
    assert!(t.window.get_notice().contains("javascript:alert(1)"), "{}", t.window.get_notice());

    // The cursor knows a link from the rest of the page.
    t.window.invoke_hover_page(0, 100.0, 100.0);
    assert!(t.window.get_link_under_pointer());
    t.window.invoke_hover_page(0, 400.0, 400.0);
    assert!(!t.window.get_link_under_pointer());
    t.window.invoke_hover_page(0, 100.0, 140.0);
    assert!(t.window.get_link_under_pointer());
    t.window.invoke_leave_page();
    assert!(!t.window.get_link_under_pointer());
}

#[test]
fn a_link_to_a_rectangle_goes_to_its_top() {
    let directory = Scratch::new("links-rectangle");
    let path = directory.join("rectangle.pdf");
    // From 100 to 700 points up a page 792 tall.
    let link = format!(
        "<< /Type /Annot /Subtype /Link /Rect [72 680 200 700] \
         /Dest [{} 0 R /FitR 72 100 540 700] >>",
        page_object(1)
    );
    write_linked_pdf(&path, &[&["Contents"], &["Figure"]], &[vec![link]]);

    let t = Tabs::new();
    t.open_file(&path);
    let links = t.viewer(0).page_links(0);
    assert_eq!(links[0].target, LinkTarget::Page { page: 1, top: Some(92.0) });
}

/// MuPDF takes a destination naming an object the file lacks as the first
/// page rather than refusing it, so the document opens with the link in
/// place. The guard against a link MuPDF cannot resolve at all is in the
/// worker, where its iterator would otherwise panic.
#[test]
fn a_broken_link_does_not_keep_the_document_from_opening() {
    let directory = Scratch::new("links-broken");
    let path = directory.join("broken.pdf");
    let annotations = vec![
        broken_link([72.0, 680.0, 200.0, 700.0]),
        link_to_uri([72.0, 640.0, 200.0, 660.0], "https://example.com/"),
    ];
    write_linked_pdf(&path, &[&["Contents"], &["More"]], &[annotations]);

    let t = Tabs::new();
    t.open_file(&path);
    assert!(!t.window.get_notice().contains("Failed"), "{}", t.window.get_notice());
    let links = t.viewer(0).page_links(0);
    assert!(t.viewer(0).page_links(1).is_empty());
    assert_eq!(links.len(), 2, "{links:?}");
    assert_eq!(links[1].target, LinkTarget::Uri("https://example.com/".into()));
}
