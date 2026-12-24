//! What the viewer has to tell macOS, or hear from it, that winit leaves out:
//! the documents the app bundle is asked to open, that the app is about to
//! quit, and when nothing is being typed into.
//!
//! Finder, `open` and the Dock do not pass a document on the command line; they
//! send an "open documents" Apple Event to the running app instead. winit does
//! not handle that event, so without this the viewer would start empty.

use std::path::PathBuf;

use objc2::rc::Retained;
use objc2::runtime::{NSObject, NSObjectProtocol};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSApplicationWillFinishLaunchingNotification, NSApplicationWillTerminateNotification,
    NSTextInputContext, NSView,
};
use objc2_foundation::{
    NSAppleEventDescriptor, NSAppleEventManager, NSNotification, NSNotificationCenter,
};
use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use slint::winit_030::winit::window::Window;

// Four-character codes from <CoreServices/AE/AppleEvents.h>. They are spelled
// out here because the typed bindings for them would pull in the whole of
// objc2-core-services.
const CORE_EVENT_CLASS: u32 = u32::from_be_bytes(*b"aevt");
const OPEN_DOCUMENTS: u32 = u32::from_be_bytes(*b"odoc");
const DIRECT_OBJECT: u32 = u32::from_be_bytes(*b"----");

struct Ivars {
    on_open: Box<dyn Fn(PathBuf)>,
    on_quit: Box<dyn Fn()>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements and the class does not
    // implement Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    struct AppHandler;

    impl AppHandler {
        #[unsafe(method(applicationWillFinishLaunching:))]
        fn will_finish_launching(&self, _notification: &NSNotification) {
            let manager = NSAppleEventManager::sharedAppleEventManager();
            // SAFETY: The selector names a method of this class with the
            // signature the Apple Event Manager calls it with.
            unsafe {
                let _: () = msg_send![
                    &manager,
                    setEventHandler: self,
                    andSelector: sel!(handleOpenDocuments:withReplyEvent:),
                    forEventClass: CORE_EVENT_CLASS,
                    andEventID: OPEN_DOCUMENTS,
                ];
            }
        }

        #[unsafe(method(applicationWillTerminate:))]
        fn will_terminate(&self, _notification: &NSNotification) {
            (self.ivars().on_quit)();
        }

        #[unsafe(method(handleOpenDocuments:withReplyEvent:))]
        fn handle_open_documents(
            &self,
            event: &NSAppleEventDescriptor,
            _reply: &NSAppleEventDescriptor,
        ) {
            // SAFETY: paramDescriptorForKeyword: takes an AEKeyword, which is
            // a u32, and returns a possibly nil descriptor.
            let documents: Option<Retained<NSAppleEventDescriptor>> =
                unsafe { msg_send![event, paramDescriptorForKeyword: DIRECT_OBJECT] };
            let Some(documents) = documents else {
                return;
            };
            // Apple Event lists are 1-based.
            for index in 1..=documents.numberOfItems() {
                let path = documents
                    .descriptorAtIndex(index)
                    .and_then(|document| document.fileURLValue()?.to_file_path());
                if let Some(path) = path {
                    (self.ivars().on_open)(path);
                }
            }
        }
    }

    unsafe impl NSObjectProtocol for AppHandler {}
);

/// Calls `on_open` with each document macOS asks the app to open, both the one
/// it was launched with and any sent to it while running, and `on_quit` when
/// the app is about to quit.
///
/// Quitting from the menu, with Cmd+Q, from the Dock or by logging out never
/// returns from the event loop: AppKit exits the process from inside it, once
/// it has said that it will. Only closing the window ends the loop.
///
/// Must be called before the event loop starts. Apple's documented place to
/// install the handler is when launching is about to finish: after AppKit has
/// installed its default handlers and before it delivers the launch document.
pub fn handle_app_events(on_open: impl Fn(PathBuf) + 'static, on_quit: impl Fn() + 'static) {
    let mtm = MainThreadMarker::new().expect("must be called on the main thread");
    let handler = AppHandler::alloc(mtm)
        .set_ivars(Ivars { on_open: Box::new(on_open), on_quit: Box::new(on_quit) });
    // SAFETY: NSObject's init takes no arguments and returns the initialised
    // object, and the ivars were set above, as define_class! requires before
    // calling the superclass initialiser.
    let handler: Retained<AppHandler> = unsafe { msg_send![super(handler), init] };

    let center = NSNotificationCenter::defaultCenter();
    // SAFETY: Each selector names a method of this class that takes the
    // notification as its only argument.
    unsafe {
        center.addObserver_selector_name_object(
            &handler,
            sel!(applicationWillFinishLaunching:),
            Some(NSApplicationWillFinishLaunchingNotification),
            None,
        );
        center.addObserver_selector_name_object(
            &handler,
            sel!(applicationWillTerminate:),
            Some(NSApplicationWillTerminateNotification),
            None,
        );
    }

    // Neither the notification centre nor the Apple Event Manager retains its
    // target, and the handler is needed for as long as the app runs.
    std::mem::forget(handler);
}

/// Tells macOS whether the cursor is in a text field of `window`.
///
/// winit's view is a text input client whether or not anything takes text, and
/// `set_ime_allowed` does not tell AppKit when that changes. Left at that,
/// macOS goes on showing its Caps Lock and input source indicators where the
/// cursor last was, over the page once the field is gone.
pub fn text_input_changed(window: &Window, active: bool) {
    let mtm = MainThreadMarker::new().expect("must be called on the main thread");
    let Ok(handle) = window.window_handle() else {
        return;
    };
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        return;
    };
    // SAFETY: The handle is of a live window, whose view it points to, and
    // this is the main thread.
    let view: &NSView = unsafe { handle.ns_view.cast().as_ref() };
    let Some(context) = view.inputContext() else {
        return;
    };
    // Another window's context, such as the open dialog's, is not this one's
    // to replace, and AppKit activates this one again with its window.
    if NSTextInputContext::currentInputContext(mtm).as_deref() != Some(&*context) {
        return;
    }
    if active {
        context.activate();
    } else {
        context.deactivate();
    }
}
