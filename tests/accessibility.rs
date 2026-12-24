#![cfg(feature = "testing")]

//! What assistive technology finds in the window: the role, name and state of
//! each control, and that activating one there does what a click does. Uses
//! Slint's testing backend so the tests run without a display.

mod common;

use common::{Embedded, Scratch, write_image_pdf};
use i_slint_backend_testing::{AccessibleRole, ElementHandle};
use melkkipdf::testing::{Screenshot, Tabs};
use slint::ComponentHandle;
use std::time::Duration;

fn show(t: &Tabs) {
    t.window.window().set_size(slint::LogicalSize::new(1200.0, 900.0));
    t.window.show().unwrap();
    settle();
}

/// Gives the window a frame to react to what changed.
fn settle() {
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(50));
}

/// The one element of `role` named `label`.
fn control(t: &Tabs, role: AccessibleRole, label: &str) -> ElementHandle {
    let found: Vec<_> = ElementHandle::find_by_accessible_label(&t.window, label)
        .filter(|element| element.accessible_role() == Some(role))
        .collect();
    match found.as_slice() {
        [element] => element.clone(),
        _ => panic!("{} elements of role {role:?} are named {label:?}", found.len()),
    }
}

fn activate(t: &Tabs, role: AccessibleRole, label: &str) {
    control(t, role, label).invoke_accessible_default_action();
    settle();
}

/// Whether an element is shown as on, for one that can be on or off. What
/// it is set to reaches assistive technology only if it says it can be.
fn checked(element: &ElementHandle) -> Option<bool> {
    element.accessible_checked().filter(|_| element.accessible_checkable() == Some(true))
}

/// Whether an element is shown as selected, for one that can be.
fn selected(element: &ElementHandle) -> Option<bool> {
    element
        .accessible_item_selected()
        .filter(|_| element.accessible_item_selectable() == Some(true))
}

#[test]
fn the_toolbar_works_without_a_pointer() {
    let t = Tabs::new();
    t.open("a.pdf", 20);
    show(&t);
    let button = |label: &str| control(&t, AccessibleRole::Button, label);
    let press = |label: &str| activate(&t, AccessibleRole::Button, label);

    button("Open a PDF (O)");
    let density = t.window.get_density();
    press("Zoom in (+)");
    assert!(t.window.get_density() > density);
    assert_eq!(checked(&button("Zoom in (+)")), None, "zooming in is no state to be in");
    let zoomed = t.window.get_density();
    press("Page Fit");
    assert!(t.window.get_density() < zoomed);

    // The groups that pick one of several say which one is picked.
    assert_eq!(checked(&button("One page at a time (C)")), Some(false));
    press("One page at a time (C)");
    assert!(!t.window.get_continuous());
    assert_eq!(checked(&button("One page at a time (C)")), Some(true));
    assert_eq!(checked(&button("Scroll through the pages (C)")), Some(false));

    // The ones that show or hide something say whether it is there.
    let sidebar = "Outline, thumbnails and images (T)";
    assert_eq!(checked(&button(sidebar)), Some(true));
    press(sidebar);
    assert!(!t.window.get_sidebar_open());
    assert_eq!(checked(&button(sidebar)), Some(false));
    let screenshot = "Screenshot a page, or drag over part of one (Y)";
    press(screenshot);
    assert!(t.window.global::<Screenshot>().get_active());
    assert_eq!(checked(&button(screenshot)), Some(true));
    press("Search the text (/)");
    assert!(t.window.get_search_open());
    assert_eq!(checked(&button("Search the text (/)")), Some(true));
    assert_eq!(checked(&button("Exact")), Some(true));
    press("Keyboard shortcuts (?)");
    assert!(t.window.get_help_open());
    assert_eq!(checked(&button("Keyboard shortcuts (?)")), Some(true));
}

#[test]
fn document_tabs_are_picked_and_closed_without_a_pointer() {
    let t = Tabs::new();
    t.open("a.pdf", 1);
    t.open("b.pdf", 1);
    show(&t);
    let tab = |label: &str| control(&t, AccessibleRole::Tab, label);
    assert_eq!(selected(&tab("a.pdf")), Some(false));
    assert_eq!(selected(&tab("b.pdf")), Some(true));

    activate(&t, AccessibleRole::Tab, "a.pdf");
    assert_eq!(t.active_tab(), 0);
    assert_eq!(selected(&tab("a.pdf")), Some(true));

    activate(&t, AccessibleRole::Button, "Close a.pdf");
    assert_eq!(t.titles(), ["b.pdf"]);
}

#[test]
fn the_sidebar_works_without_a_pointer() {
    let t = Tabs::new();
    let outline = [("Part", -1, 0), ("First", 1, 1), ("Second", 4, 1)];
    t.open_outlined("a.pdf", vec![(600.0, 800.0); 20], &outline);
    show(&t);
    let item = |label: &str| control(&t, AccessibleRole::ListItem, label);

    activate(&t, AccessibleRole::ListItem, "Second");
    assert_eq!(t.window.get_current_page(), 5);
    assert_eq!(selected(&item("Second")), Some(true));
    assert_eq!(selected(&item("First")), Some(false));
    // A heading that leads nowhere says so, and stays where it is.
    assert_eq!(item("Part").accessible_enabled(), Some(false));
    assert_eq!(item("First").accessible_enabled(), Some(true));
    activate(&t, AccessibleRole::ListItem, "Part");
    assert_eq!(t.window.get_current_page(), 5);

    let tab = |label: &str| control(&t, AccessibleRole::Tab, label);
    assert_eq!(selected(&tab("Outline")), Some(true));
    activate(&t, AccessibleRole::Tab, "Pages");
    assert_eq!(t.window.get_sidebar_tab(), 1);
    assert_eq!(selected(&tab("Outline")), Some(false));
    assert_eq!(selected(&tab("Pages")), Some(true));
    activate(&t, AccessibleRole::ListItem, "Page 2");
    assert_eq!(t.window.get_current_page(), 2);

    // Side by side, a row of thumbnails is both of its pages.
    activate(&t, AccessibleRole::Button, "Two pages side by side, from the first page (2)");
    activate(&t, AccessibleRole::ListItem, "Pages 3–4");
    assert_eq!(t.window.get_current_page(), 3);

    activate(&t, AccessibleRole::Tab, "Images");
    assert_eq!(t.window.get_sidebar_tab(), 2);
}

#[test]
fn an_image_is_copied_without_a_pointer() {
    let directory = Scratch::new("accessible-images");
    let path = directory.join("images.pdf");
    let image = |fill| Embedded::at(72.0, 72.0, 300.0, 200.0, (60, 40)).filled(fill);
    write_image_pdf(&path, &[&[], &[image([200, 0, 0])], &[image([0, 200, 0])]]);
    let t = Tabs::new();
    t.open_file(&path);
    t.finish_cataloguing();
    t.window.set_sidebar_tab(2);
    show(&t);

    let filter = control(&t, AccessibleRole::Checkbox, "Hide small images");
    assert_eq!(checked(&filter), Some(true));
    activate(&t, AccessibleRole::ListItem, "Image on page 2, 60 × 40");
    assert_eq!(t.window.get_copied_row(), 0);
    t.finish_screenshot();
    assert_eq!(t.copied_image(), Some((60, 40)));

    activate(&t, AccessibleRole::Button, "Go to page 3");
    assert_eq!(t.window.get_current_page(), 3);
}

#[test]
fn flags_and_search_results_lead_to_their_pages_without_a_pointer() {
    let t = Tabs::new();
    t.open("a.pdf", 20);
    show(&t);
    t.index_text(0, &[&["nothing"], &["a word here"], &["nothing"], &["the word again"]]);
    t.viewer(0).go_to_page("7");
    t.window.invoke_toggle_bookmark();
    t.viewer(0).go_to_page("1");
    settle();
    activate(&t, AccessibleRole::Button, "Bookmark, Page 7");
    assert_eq!(t.window.get_current_page(), 7);

    t.window.set_search_open(true);
    t.window.invoke_search_edited("word".into());
    i_slint_backend_testing::mock_elapsed_time(Duration::from_secs(1));
    let result = |label: &str| control(&t, AccessibleRole::ListItem, label);
    activate(&t, AccessibleRole::ListItem, "a word here");
    assert_eq!(t.window.get_search_current(), 0);
    assert_eq!(selected(&result("a word here")), Some(true));
    activate(&t, AccessibleRole::ListItem, "the word again");
    assert_eq!(t.window.get_search_current(), 1);
    assert_eq!(selected(&result("a word here")), Some(false));
}
