//! Keyboard / wheel navigation behavior. Run with `cargo test --features testing`.
#![cfg(feature = "testing")]

use i_slint_backend_testing::ElementHandle;
use melkkipdf::Spread;
use melkkipdf::testing::{Harness, Screenshot, Tabs};
use slint::ComponentHandle;
use slint::platform::{Key, PointerEventButton, WindowEvent};

/// A harness with a known viewport, so fit and scroll math are defined.
fn setup(count: usize) -> Harness {
    let harness = Harness::uniform(count, 600.0, 800.0);
    harness.viewport(1000.0, 900.0);
    harness
}

#[test]
fn home_goes_to_the_first_page() {
    let h = setup(20);
    h.viewer.nav_page(1);
    h.viewer.nav_page(1);
    h.viewer.nav_home();
    assert_eq!(h.current_page(), 1);
    assert_eq!(h.scroll_y(), 0.0);
}

#[test]
fn end_reaches_the_last_page_when_fit_to_width() {
    let h = setup(449);
    h.viewer.fit_width();
    h.viewer.nav_end();
    assert_eq!(h.current_page(), 449);
}

#[test]
fn end_reaches_the_last_page_when_fit_to_page() {
    let h = setup(449);
    h.viewer.fit_page();
    h.viewer.nav_end();
    assert_eq!(h.current_page(), 449);
}

#[test]
fn end_reaches_the_last_page_in_spread_modes() {
    let h = setup(449);
    h.viewer.fit_width();

    h.viewer.set_spread(Spread::Even); // even
    h.viewer.nav_end();
    assert_eq!(h.current_page(), 449, "even spread End should reach the last page");

    h.viewer.set_spread(Spread::Odd); // odd
    h.viewer.nav_end();
    assert_eq!(h.current_page(), 449, "odd spread End should reach the last page");
}

#[test]
fn page_navigation_moves_one_page_at_a_time() {
    let h = setup(20);
    h.viewer.nav_home();
    assert_eq!(h.current_page(), 1);
    h.viewer.nav_page(1);
    assert_eq!(h.current_page(), 2);
    h.viewer.nav_page(1);
    assert_eq!(h.current_page(), 3);
    h.viewer.nav_page(-1);
    assert_eq!(h.current_page(), 2);
}

#[test]
fn page_navigation_clamps_at_both_ends() {
    let h = setup(5);
    h.viewer.nav_home();
    h.viewer.nav_page(-1);
    assert_eq!(h.current_page(), 1, "cannot page before the first page");
    h.viewer.nav_end();
    h.viewer.nav_page(1);
    assert_eq!(h.current_page(), 5, "cannot page past the last page");
}

#[test]
fn continuous_arrows_scroll_and_do_not_change_page() {
    let h = setup(20);
    h.viewer.fit_page(); // a whole page fits
    h.viewer.nav_home();
    assert_eq!(h.scroll_y(), 0.0);
    assert_eq!(h.current_page(), 1);

    h.viewer.nav_line(1); // arrow down
    assert!(h.scroll_y() < 0.0, "continuous mode should scroll on arrow down");
    assert_eq!(h.current_page(), 1, "continuous scrolling must not jump pages");
}

#[test]
fn continuous_arrow_scroll_steps_are_uniform() {
    let h = setup(20);
    h.viewer.nav_home();
    h.viewer.nav_line(1);
    let one = h.scroll_y();
    h.viewer.nav_line(1);
    let two = h.scroll_y();
    assert!(one < 0.0);
    // Two steps should be exactly twice one step.
    assert!((two - 2.0 * one).abs() < 0.5, "one={one}, two={two}");
}

#[test]
fn paged_arrows_change_pages_when_the_page_fits() {
    let h = Harness::uniform(20, 600.0, 800.0);
    h.viewport(1000.0, 1400.0); // tall viewport: the whole page fits
    h.viewer.set_continuous(false);
    h.viewer.fit_page();
    h.viewer.nav_home();
    assert_eq!(h.current_page(), 1);
    h.viewer.nav_line(1);
    assert_eq!(h.current_page(), 2, "paged arrow down moves to the next page");
    h.viewer.nav_line(-1);
    assert_eq!(h.current_page(), 1);
}

#[test]
fn scrolling_reports_the_page_at_the_top() {
    let h = setup(20);
    h.viewer.fit_width();
    // Jump to page 5, capture the offset, then reproduce it as a user scroll.
    h.viewer.go_to_page("5");
    let offset = -h.scroll_y();
    h.viewer.nav_home();
    assert_eq!(h.current_page(), 1);
    h.scroll_by_user(offset);
    assert_eq!(h.current_page(), 5);
}

#[test]
fn the_counter_keeps_the_page_at_the_top_until_it_leaves() {
    let h = setup(20);
    h.viewer.go_to_page("5");
    let offset = -h.scroll_y();
    let row_height = offset / 4.0;
    // Most of page 5 has scrolled past, but it is still the one at the top,
    // which is also the page a relayout would keep there.
    h.scroll_by_user(offset + row_height * 0.6);
    assert_eq!(h.current_page(), 5);
    h.viewer.set_spread(Spread::None);
    assert_eq!(h.current_page(), 5);
}

#[test]
fn paging_down_from_a_hair_short_of_a_page_moves_on() {
    let h = setup(20);
    h.viewer.go_to_page("4");
    let offset = -h.scroll_y();
    // A fit or the list's own layout can land a fraction of a pixel short of
    // a page's top, which is still that page.
    h.scroll_by_user(offset - 0.05);
    assert_eq!(h.current_page(), 4);
    h.viewer.nav_page(1);
    assert_eq!(h.current_page(), 5, "paging down stayed on the page at the top");
}

/// Presses and releases `key` in a shown window.
fn press(t: &Tabs, key: impl Into<slint::SharedString> + Clone) {
    let window = t.window.window();
    window.dispatch_event(WindowEvent::KeyPressed { text: key.clone().into() });
    window.dispatch_event(WindowEvent::KeyReleased { text: key.into() });
}

#[test]
fn hjkl_move_as_the_arrows_do() {
    let t = Tabs::new();
    t.open("a.pdf", 20);
    t.window.window().set_size(slint::LogicalSize::new(1000.0, 900.0));
    t.window.show().unwrap();
    // Paged, with the page fitting, so every key moves a whole page.
    t.viewer(0).set_continuous(false);
    t.viewer(0).fit_page();
    assert_eq!(t.window.get_current_page(), 1);

    let pairs = [
        ("j", Key::DownArrow, 1),
        ("k", Key::UpArrow, -1),
        ("l", Key::RightArrow, 1),
        ("h", Key::LeftArrow, -1),
    ];
    let mut page = 1;
    for (letter, arrow, step) in pairs {
        press(&t, letter);
        page += step;
        assert_eq!(t.window.get_current_page(), page, "{letter} did not move");
        press(&t, arrow);
        page += step;
        assert_eq!(t.window.get_current_page(), page, "{arrow:?} did not move");
    }
}

/// Presses and releases `key` with Shift held.
fn press_shifted(t: &Tabs, key: &str) {
    let window = t.window.window();
    window.dispatch_event(WindowEvent::KeyPressed { text: Key::Shift.into() });
    press(t, key);
    window.dispatch_event(WindowEvent::KeyReleased { text: Key::Shift.into() });
}

#[test]
fn shift_j_k_and_space_turn_pages_as_in_zathura() {
    let t = Tabs::new();
    t.open("a.pdf", 20);
    t.window.window().set_size(slint::LogicalSize::new(1000.0, 900.0));
    t.window.show().unwrap();
    t.viewer(0).set_continuous(false);
    t.viewer(0).fit_page();

    press_shifted(&t, "J");
    press_shifted(&t, "J");
    assert_eq!(t.window.get_current_page(), 3);
    press_shifted(&t, "K");
    assert_eq!(t.window.get_current_page(), 2);
    press(&t, " ");
    assert_eq!(t.window.get_current_page(), 3);
    press_shifted(&t, " ");
    assert_eq!(t.window.get_current_page(), 2);
}

#[test]
fn a_colon_types_a_page_number_into_the_page_field() {
    let t = Tabs::new();
    t.open("a.pdf", 20);
    t.window.window().set_size(slint::LogicalSize::new(1000.0, 900.0));
    t.window.show().unwrap();

    for key in [":", "1", "2"] {
        press(&t, key);
    }
    press(&t, Key::Return);
    assert_eq!(t.window.get_current_page(), 12, "the number did not reach the page field");

    // The keys are back with the document, where C switches modes.
    press(&t, "c");
    assert!(!t.window.get_continuous(), "the keys stayed with the page field");

    // Esc leaves the field without going anywhere.
    for key in [":", "5"] {
        press(&t, key);
    }
    press(&t, Key::Escape);
    press(&t, "c");
    assert!(t.window.get_continuous());
    assert_eq!(t.window.get_current_page(), 12);
}

/// What the page field in the toolbar says, once the window has had a frame
/// to react to what changed.
fn page_field(t: &Tabs) -> String {
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(16));
    let field = ElementHandle::find_by_element_id(&t.window, "PageField::input")
        .next()
        .expect("no page field");
    field.accessible_value().expect("the page field has no text").into()
}

#[test]
fn a_page_number_half_typed_outlasts_a_look_at_another_window() {
    let t = Tabs::new();
    t.open("a.pdf", 200);
    t.window.window().set_size(slint::LogicalSize::new(1000.0, 900.0));
    t.window.show().unwrap();
    let activate = |active| {
        t.window.window().dispatch_event(WindowEvent::WindowActiveChanged(active));
    };
    activate(true);
    t.viewer(0).go_to_page("5");
    for key in [":", "1", "2"] {
        press(&t, key);
    }
    activate(false);
    assert_eq!(page_field(&t), "12", "the number went with the focus");
    activate(true);
    assert_eq!(page_field(&t), "12", "the number did not come back");
    press(&t, "0");
    press(&t, Key::Return);
    assert_eq!(t.window.get_current_page(), 120);

    // The cursor going to the search field gives a number up, as Esc does.
    for key in [":", "7"] {
        press(&t, key);
    }
    let window = t.window.window();
    window.dispatch_event(WindowEvent::KeyPressed { text: Key::Control.into() });
    press(&t, "f");
    window.dispatch_event(WindowEvent::KeyReleased { text: Key::Control.into() });
    assert_eq!(page_field(&t), "120");
}

#[test]
fn the_page_field_follows_the_page_after_a_number_was_typed_into_it() {
    let t = Tabs::new();
    t.open("a.pdf", 20);
    t.window.window().set_size(slint::LogicalSize::new(1000.0, 900.0));
    t.window.show().unwrap();
    assert_eq!(page_field(&t), "1");

    for key in [":", "1", "2"] {
        press(&t, key);
    }
    assert_eq!(page_field(&t), "12");
    press(&t, Key::Return);
    assert_eq!(page_field(&t), "12");
    t.viewer(0).go_to_page("5");
    assert_eq!(page_field(&t), "5", "the field stopped following the page");

    // The page it leads to does not change, so the field has to go back to
    // the page by itself.
    for key in [":", "9", "9", "9"] {
        press(&t, key);
    }
    press(&t, Key::Return);
    assert_eq!(page_field(&t), t.window.get_current_page().to_string());

    // A number given up with Esc, or with a click on the document, goes too.
    t.viewer(0).go_to_page("5");
    for key in [":", "7"] {
        press(&t, key);
    }
    press(&t, Key::Escape);
    assert_eq!(page_field(&t), "5", "Esc left the number typed in the field");
    for key in [":", "7"] {
        press(&t, key);
    }
    let position = slint::LogicalPosition::new(600.0, 500.0);
    let button = PointerEventButton::Left;
    t.window.window().dispatch_event(WindowEvent::PointerPressed { position, button });
    t.window.window().dispatch_event(WindowEvent::PointerReleased { position, button });
    assert_eq!(page_field(&t), "5", "a click left the number typed in the field");
}

#[test]
fn zoom_and_fit_have_single_keys() {
    let t = Tabs::new();
    t.open("a.pdf", 20);
    t.window.window().set_size(slint::LogicalSize::new(1000.0, 900.0));
    t.window.show().unwrap();
    t.viewer(0).set_continuous(false);

    press(&t, "s");
    let width = t.window.get_density();
    press(&t, "a");
    let page = t.window.get_density();
    assert!(page < width, "fitting the page should zoom out from fitting the width");
    press(&t, "+");
    assert!(t.window.get_density() > page);
    press(&t, "-");
    press(&t, "-");
    assert!(t.window.get_density() < page);
    press(&t, "=");
    // At 100% a point is a CSS pixel: 96 per inch over 72 points.
    assert!((t.window.get_density() - 96.0 / 72.0).abs() < 1e-4, "= is 100%");
}

/// Presses and releases `key` with `modifier` held.
fn press_with(t: &Tabs, modifier: Key, key: impl Into<slint::SharedString> + Clone) {
    let window = t.window.window();
    window.dispatch_event(WindowEvent::KeyPressed { text: modifier.into() });
    press(t, key);
    window.dispatch_event(WindowEvent::KeyReleased { text: modifier.into() });
}

#[test]
fn caps_lock_does_not_change_what_the_single_keys_do() {
    let t = Tabs::new();
    t.open("a.pdf", 20);
    t.window.window().set_size(slint::LogicalSize::new(1000.0, 900.0));
    t.window.show().unwrap();

    // Caps Lock turns the letters into capitals with no Shift held.
    press(&t, "D");
    assert_eq!(t.flags().len(), 1, "D did not flag the page");
    press(&t, "C");
    assert!(!t.window.get_continuous(), "C did not switch modes");
    press(&t, "A");
    press(&t, "J");
    assert_eq!(t.window.get_current_page(), 2);
    press(&t, "J");
    press(&t, "D");
    press(&t, "K");
    press(&t, "D");
    assert_eq!(t.flags().len(), 3);

    // From page 2 the next flag is on page 3, and the previous on page 1.
    press(&t, "B");
    assert_eq!(t.window.get_current_page(), 3, "B went back with Caps Lock on");
    // With Shift held too, Linux takes the letter back to a small one while
    // macOS leaves it a capital, and either way it is Shift+B.
    press_shifted(&t, "b");
    assert_eq!(t.window.get_current_page(), 2, "Shift+B went on with Caps Lock on");
    press_shifted(&t, "B");
    assert_eq!(t.window.get_current_page(), 1);
    // A key with no shifted meaning still has none.
    press_shifted(&t, "d");
    assert_eq!(t.flags().len(), 3, "Shift+D took the flag away");
}

#[test]
fn the_single_keys_do_nothing_with_ctrl_cmd_or_alt_held() {
    let t = Tabs::new();
    t.open("a.pdf", 20);
    t.window.window().set_size(slint::LogicalSize::new(1000.0, 900.0));
    t.window.show().unwrap();
    t.viewer(0).set_continuous(false);
    t.viewer(0).fit_page();
    press(&t, "d");
    press(&t, "m");
    press(&t, "l");
    press(&t, "l");
    let density = t.window.get_density();

    for modifier in [Key::Control, Key::Meta, Key::Alt] {
        for key in ["s", "d", "m", "b", "t", "y", "h", "j", "k", "l", " "] {
            press_with(&t, modifier, key);
        }
        press_with(&t, modifier, Key::PageDown);
        assert_eq!(t.window.get_current_page(), 3, "{modifier:?} turned the page");
        assert_eq!(t.return_page(), Some(0), "{modifier:?}+M moved the dog-ear");
        assert_eq!(t.flags().len(), 1, "{modifier:?}+D flagged the page");
        assert_eq!(t.window.get_density(), density, "{modifier:?}+S changed the zoom");
        assert!(t.window.get_sidebar_open(), "{modifier:?}+T hid the sidebar");
        assert!(!t.window.global::<Screenshot>().get_active(), "{modifier:?}+Y took a screenshot");
    }
    for modifier in [Key::Meta, Key::Alt] {
        for key in ["a", "c", "o", "n", "2"] {
            press_with(&t, modifier, key);
        }
        assert!(!t.window.get_continuous(), "{modifier:?}+C switched modes");
        assert_eq!(t.window.get_spread_mode(), 0, "{modifier:?}+2 changed the spread");
    }

    // Ctrl+End and Ctrl+Home are how other viewers go to the ends.
    press_with(&t, Key::Control, Key::End);
    assert_eq!(t.window.get_current_page(), 20);
    press_with(&t, Key::Control, Key::Home);
    assert_eq!(t.window.get_current_page(), 1);

    // Option types a symbol on a Mac as AltGr does elsewhere, where Alt is
    // no part of it.
    press_with(&t, Key::Alt, "/");
    assert_eq!(t.window.get_search_open(), cfg!(target_os = "macos"));
    press(&t, Key::Escape);
    let density = t.window.get_density();
    press_with(&t, Key::AltGr, "+");
    assert!(t.window.get_density() > density, "AltGr kept + from zooming");
}
