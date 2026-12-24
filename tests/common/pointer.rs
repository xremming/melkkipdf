//! A shown window driven by the pointer and by fingers, whose events go
//! through the window as the platform sends them, onto pages measured where
//! the real layout puts them.

use std::time::Duration;

use i_slint_backend_testing::{ElementHandle, mock_elapsed_time};
use i_slint_core::input::{BackendMouseEvent, TouchPhase};
use i_slint_core::lengths::logical_point_from_api;
use i_slint_core::platform::InternalEvent;
use melkkipdf::testing::Tabs;
use slint::platform::{PointerEventButton, WindowEvent};
use slint::winit_030::winit;
use slint::{ComponentHandle, LogicalPosition, LogicalSize};

/// Shows `t`'s window at a size that fits a page across, with the sidebar
/// closed so the page area is simply the window's.
pub fn show(t: &Tabs) {
    t.window.set_sidebar_open(false);
    t.window.window().set_size(LogicalSize::new(1000.0, 900.0));
    t.window.show().unwrap();
    pump(t);
}

/// Lets the window lay itself out, as successive frames would.
pub fn pump(t: &Tabs) {
    for _ in 0..6 {
        mock_elapsed_time(Duration::from_millis(20));
        let _ = pages(t).count();
    }
}

fn pages(t: &Tabs) -> impl Iterator<Item = ElementHandle> {
    ElementHandle::find_by_element_type_name(&t.window, "PageImageView")
}

/// Where the point `x`, `y` in points from the corner of the topmost page
/// the window has is in the window.
pub fn on_top_page(t: &Tabs, x: f32, y: f32) -> (f32, f32) {
    let density = t.window.get_density();
    let corner = pages(t)
        .map(|page| page.absolute_position())
        .min_by(|a, b| a.y.total_cmp(&b.y))
        .expect("no page in the window");
    (corner.x + x * density, corner.y + y * density)
}

pub fn press(t: &Tabs, (x, y): (f32, f32)) {
    let (position, button) = (LogicalPosition::new(x, y), PointerEventButton::Left);
    t.window.window().dispatch_event(WindowEvent::PointerPressed { position, button });
}

pub fn move_to(t: &Tabs, (x, y): (f32, f32)) {
    let position = LogicalPosition::new(x, y);
    t.window.window().dispatch_event(WindowEvent::PointerMoved { position });
}

pub fn release(t: &Tabs, (x, y): (f32, f32)) {
    let (position, button) = (LogicalPosition::new(x, y), PointerEventButton::Left);
    t.window.window().dispatch_event(WindowEvent::PointerReleased { position, button });
}

/// The right button goes down, which opens the menu of a page.
pub fn press_right(t: &Tabs, (x, y): (f32, f32)) {
    let (position, button) = (LogicalPosition::new(x, y), PointerEventButton::Right);
    t.window.window().dispatch_event(WindowEvent::PointerPressed { position, button });
}

/// The wheel turns by `delta_x`, `delta_y` with the pointer at a point.
pub fn wheel(t: &Tabs, (x, y): (f32, f32), delta_x: f32, delta_y: f32) {
    let position = LogicalPosition::new(x, y);
    t.window.window().dispatch_event(WindowEvent::PointerScrolled { position, delta_x, delta_y });
}

/// The pointer is taken from the window, as when a gesture is given up.
pub fn cancel(t: &Tabs) {
    t.window.window().dispatch_event(WindowEvent::internal(BackendMouseEvent::Exit));
}

/// The trackpad reports a pinch at a point that came to nothing.
pub fn pinch(t: &Tabs, (x, y): (f32, f32)) {
    let position = logical_point_from_api(LogicalPosition::new(x, y));
    for (delta, phase) in
        [(0.0, TouchPhase::Started), (0.1, TouchPhase::Moved), (0.0, TouchPhase::Ended)]
    {
        t.window.window().dispatch_event(WindowEvent::internal(BackendMouseEvent::PinchGesture {
            position,
            delta,
            phase,
        }));
    }
}

/// Finger `id` lands, moves or lifts at a point of the window, or is taken by
/// the system. The app hears of it from winit before Slint does.
pub fn touch(t: &Tabs, id: i32, (x, y): (f32, f32), phase: TouchPhase) {
    t.follow_touch(
        id,
        match phase {
            TouchPhase::Started => winit::event::TouchPhase::Started,
            TouchPhase::Moved => winit::event::TouchPhase::Moved,
            TouchPhase::Ended => winit::event::TouchPhase::Ended,
            TouchPhase::Cancelled => winit::event::TouchPhase::Cancelled,
        },
    );
    t.window.window().dispatch_event(WindowEvent::internal(InternalEvent::Touch {
        id,
        position: logical_point_from_api(LogicalPosition::new(x, y)),
        phase,
        event_time: None,
        history: Default::default(),
    }));
}
