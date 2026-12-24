//! The sidebar's page thumbnails: each has the shape of its page, in rows of
//! one height. Run with `cargo test --features testing`.
#![cfg(feature = "testing")]

use i_slint_backend_testing::ElementHandle;
use melkkipdf::Spread;
use melkkipdf::testing::Harness;
use slint::{ComponentHandle, LogicalSize};

/// The box a thumbnail has to fit in.
const BOX: (f32, f32) = (96.0, 128.0);

/// Shows the thumbnails of a document with the given page sizes.
fn thumbnails(pages: Vec<(f32, f32)>, spread: Spread) -> Harness {
    let h = Harness::with_pages(pages);
    h.viewer.set_spread(spread);
    h.window.set_sidebar_open(true);
    h.window.set_sidebar_tab(1);
    h.window.window().set_size(LogicalSize::new(1200.0, 1000.0));
    h.window.show().expect("failed to show the window");
    h
}

fn elements(h: &Harness, id: &str) -> Vec<ElementHandle> {
    ElementHandle::find_by_element_id(&h.window, id).collect()
}

#[test]
fn a_thumbnail_has_the_shape_of_its_page() {
    // A4, a slide, a banner, a receipt and a square.
    let pages =
        vec![(595.0, 842.0), (960.0, 540.0), (2000.0, 200.0), (200.0, 2000.0), (500.0, 500.0)];
    let h = thumbnails(pages.clone(), Spread::None);
    let sheets = elements(&h, "ThumbView::sheet");
    assert_eq!(sheets.len(), pages.len());
    for (sheet, (width, height)) in sheets.iter().zip(pages) {
        let size = sheet.size();
        let scale = (BOX.0 / width).min(BOX.1 / height);
        assert!(
            (size.width - width * scale).abs() < 0.1 && (size.height - height * scale).abs() < 0.1,
            "a {width}x{height} page has a {}x{} thumbnail",
            size.width,
            size.height
        );
    }
}

#[test]
fn thumbnails_are_evenly_spaced_whatever_their_shape() {
    let h = thumbnails(vec![(595.0, 842.0), (2000.0, 200.0), (200.0, 2000.0)], Spread::None);
    let middles: Vec<f32> = elements(&h, "ThumbView::sheet")
        .iter()
        .map(|sheet| sheet.absolute_position().y + sheet.size().height / 2.0)
        .collect();
    assert_eq!(middles.len(), 3);
    assert!((middles[1] - middles[0] - 160.0).abs() < 0.1, "{middles:?}");
    assert!((middles[2] - middles[1] - 160.0).abs() < 0.1, "{middles:?}");
}

#[test]
fn the_thumbnails_of_a_spread_sit_together() {
    let h = thumbnails(vec![(200.0, 2000.0), (200.0, 2000.0)], Spread::Odd);
    let sheets = elements(&h, "ThumbView::sheet");
    assert_eq!(sheets.len(), 2);
    let gap =
        sheets[1].absolute_position().x - sheets[0].absolute_position().x - sheets[0].size().width;
    assert!((gap - 4.0).abs() < 0.1, "the pages are {gap} apart");
}
