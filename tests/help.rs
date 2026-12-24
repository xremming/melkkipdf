#![cfg(feature = "testing")]

//! The help page: every shortcut on one page over the window. Uses Slint's
//! testing backend so the tests run without a display.

use i_slint_backend_testing::ElementHandle;
use melkkipdf::testing::Tabs;
use slint::ComponentHandle;
use slint::platform::{Key, PointerEventButton, WindowEvent};

/// Presses and releases `key` in a shown window.
fn press(t: &Tabs, key: impl Into<slint::SharedString> + Clone) {
    let window = t.window.window();
    window.dispatch_event(WindowEvent::KeyPressed { text: key.clone().into() });
    window.dispatch_event(WindowEvent::KeyReleased { text: key.into() });
}

fn shown() -> Tabs {
    let t = Tabs::new();
    t.open("a.pdf", 5);
    t.window.window().set_size(slint::LogicalSize::new(1200.0, 900.0));
    t.window.show().unwrap();
    t
}

#[test]
fn a_question_mark_shows_the_help_and_esc_puts_it_away() {
    let t = shown();
    assert!(!t.window.get_help_open());
    press(&t, "?");
    assert!(t.window.get_help_open());
    press(&t, Key::Escape);
    assert!(!t.window.get_help_open());

    press(&t, Key::F1);
    assert!(t.window.get_help_open());
    press(&t, Key::F1);
    assert!(!t.window.get_help_open());
    press(&t, "?");
    press(&t, "?");
    assert!(!t.window.get_help_open());
}

#[test]
fn the_document_keeps_still_under_the_help() {
    let t = shown();
    press(&t, "?");
    press(&t, "c");
    press(&t, "l");
    assert!(t.window.get_continuous(), "C switched modes under the help");
    assert_eq!(t.window.get_current_page(), 1, "L turned the page under the help");

    // Put away, the keys reach the document again.
    press(&t, Key::Escape);
    press(&t, "c");
    assert!(!t.window.get_continuous());
}

#[test]
fn the_wheel_does_not_scroll_the_document_under_the_help() {
    let t = Tabs::new();
    t.open("a.pdf", 20);
    // Tall enough for the whole help page, which then has no use for the
    // wheel itself.
    t.window.window().set_size(slint::LogicalSize::new(1000.0, 2000.0));
    t.window.show().unwrap();
    // Each turn is an event of its own time, as one arriving with another
    // would go wherever that one went.
    let wheel = |x: f32, y: f32| {
        i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_secs(1));
        t.window.window().dispatch_event(WindowEvent::PointerScrolled {
            position: slint::LogicalPosition::new(x, y),
            delta_x: 0.0,
            delta_y: -300.0,
        });
        i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_secs(1));
    };
    // Beside the help page, on the dimmed window, and on the page itself.
    let places = [(600.0, 1990.0), (600.0, 1000.0)];

    press(&t, "?");
    for (x, y) in places {
        wheel(x, y);
        assert_eq!(t.window.get_scroll_y(), 0.0, "the document scrolled from {x}, {y}");
    }
    t.viewer(0).set_continuous(false);
    for (x, y) in places {
        wheel(x, y);
        assert_eq!(t.window.get_current_page(), 1, "the page turned from {x}, {y}");
    }

    // Put away, the wheel reaches the document again.
    t.viewer(0).set_continuous(true);
    press(&t, Key::Escape);
    for (x, y) in places {
        let before = t.window.get_scroll_y();
        wheel(x, y);
        assert!(t.window.get_scroll_y() < before, "nothing scrolled from {x}, {y}");
    }
}

#[test]
fn the_help_ends_with_the_licence_notice() {
    let t = shown();
    // The search leaves out what is scrolled out of view, and with the
    // fonts on some systems the page scrolls at the usual height, putting
    // its end out of view.
    t.window.window().set_size(slint::LogicalSize::new(1200.0, 2000.0));
    let texts = || {
        ElementHandle::find_by_element_type_name(&t.window, "Text")
            .filter_map(|text| text.accessible_label())
            .collect::<Vec<_>>()
    };
    let says =
        |texts: &[slint::SharedString], words: &str| texts.iter().any(|text| text.contains(words));
    assert!(!says(&texts(), "GNU Affero General Public License"));

    // The GNU AGPL asks for the copyright, the lack of warranty and where
    // the licence is to be shown together.
    press(&t, "?");
    let texts = texts();
    assert!(says(&texts, "copyright © 2026 Maximilian Remming"), "{texts:?}");
    assert!(says(&texts, "GNU Affero General Public License, version 3 or later"));
    assert!(says(&texts, "no warranty"));
    assert!(says(&texts, "github.com/xremming/melkkipdf"));
}

#[test]
fn the_toolbar_button_shows_the_help_and_leaves_the_keys_with_the_document() {
    let t = shown();
    press(&t, "/");
    let button = ElementHandle::find_by_element_id(&t.window, "MainWindow::help-toggle")
        .next()
        .expect("no help button");
    button.mock_single_click(PointerEventButton::Left);
    assert!(t.window.get_help_open());
    press(&t, Key::Escape);
    press(&t, "c");
    assert!(!t.window.get_continuous(), "the keys stayed with the search field");
}
