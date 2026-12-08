//! Hides macOS's floating Writing Tools / Ask Siri affordance next to text
//! selections in Buzz's own webviews.
//!
//! On macOS 27+, `WKWebView` exposes `-allowsWritingToolsAffordance`, which
//! AppKit's `NSTextInputContext` queries whenever text is selected — even in
//! read-only message text, and even when `WKWebViewConfiguration.writingToolsBehavior`
//! is `NSWritingToolsBehaviorNone`. Returning `NO` suppresses the floating
//! affordance while leaving Buzz Browser guest webviews and the right-click
//! context menu unchanged.
//!
//! On macOS releases whose `WKWebView` does not implement
//! `-allowsWritingToolsAffordance`, `install` is a no-op.

use std::{cell::RefCell, sync::OnceLock};

use objc2::{
    msg_send,
    rc::Weak,
    runtime::{AnyClass, Bool, Imp, Sel},
    sel, Message,
};
use objc2_foundation::MainThreadMarker;
use objc2_web_kit::WKWebView;

type AllowsAffordance = unsafe extern "C-unwind" fn(&WKWebView, Sel) -> Bool;

thread_local! {
    static SUPPRESSED: RefCell<Vec<Weak<WKWebView>>> = const { RefCell::new(Vec::new()) };
}

/// The `-allowsWritingToolsAffordance` Wry's webview class inherits from
/// `WKWebView`, delegated to for non-Buzz webviews (such as Buzz Browser
/// guests).
static INHERITED_ALLOWS_AFFORDANCE: OnceLock<Imp> = OnceLock::new();

/// Whether Buzz's override was added to Wry's webview class.
static HOOKED: OnceLock<bool> = OnceLock::new();

/// Suppresses the floating Writing Tools / Ask Siri selection affordance on
/// `webview`. Safe to call multiple times or for multiple Buzz webviews.
pub(crate) fn install(webview: &tauri::webview::PlatformWebview) {
    if MainThreadMarker::new().is_none() {
        return;
    }
    // SAFETY: Wry's macOS webview is a WKWebView.
    let webview = unsafe { &*webview.inner().cast::<WKWebView>() };
    install_on(webview);
}

fn install_on(webview: &WKWebView) -> bool {
    if MainThreadMarker::new().is_none() {
        return false;
    }
    let hooked = *HOOKED.get_or_init(|| install_hook(webview));
    if !hooked {
        return false;
    }
    SUPPRESSED.with(|list| {
        let mut list = list.borrow_mut();
        let mut present = false;
        list.retain(|entry| {
            let Some(existing) = entry.load() else {
                return false;
            };
            if std::ptr::eq(&*existing, webview) {
                present = true;
            }
            true
        });
        if !present {
            list.push(Weak::from(webview));
        }
    });
    true
}

fn install_hook(webview: &WKWebView) -> bool {
    let class = class_of(webview);
    let selector = sel!(allowsWritingToolsAffordance);
    let Some(inherited) = class.instance_method(selector) else {
        return false;
    };
    if inherited.arguments_count() != 2 {
        return false;
    }
    // SAFETY: `inherited` is a valid Objective-C method pointer.
    let types = unsafe { objc2::ffi::method_getTypeEncoding(inherited) };
    if types.is_null() {
        return false;
    }
    let _ = INHERITED_ALLOWS_AFFORDANCE.set(inherited.implementation());
    let hook: AllowsAffordance = allows_writing_tools_affordance;
    // SAFETY: `hook` matches `- (BOOL)allowsWritingToolsAffordance` (2 args: self, _cmd).
    let class = (class as *const AnyClass).cast_mut();
    unsafe {
        objc2::ffi::class_addMethod(
            class,
            selector,
            std::mem::transmute::<AllowsAffordance, Imp>(hook),
            types,
        )
    }
    .as_bool()
}

/// The class `object` reports, which Key-Value Observing does not replace.
fn class_of<T: Message>(object: &T) -> &'static AnyClass {
    unsafe { msg_send![object, class] }
}

fn is_suppressed(webview: &WKWebView) -> bool {
    SUPPRESSED.with(|list| {
        list.borrow().iter().any(|entry| {
            entry
                .load()
                .is_some_and(|existing| std::ptr::eq(&*existing, webview))
        })
    })
}

unsafe extern "C-unwind" fn allows_writing_tools_affordance(
    webview: &WKWebView,
    selector: Sel,
) -> Bool {
    if is_suppressed(webview) {
        return Bool::NO;
    }
    if let Some(inherited) = INHERITED_ALLOWS_AFFORDANCE.get() {
        // SAFETY: the inherited method has the same signature.
        let inherited = unsafe { std::mem::transmute::<Imp, AllowsAffordance>(*inherited) };
        return unsafe { inherited(webview, selector) };
    }
    Bool::NO
}
