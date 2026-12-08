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

type AllowsAffordance<T> = unsafe extern "C-unwind" fn(&T, Sel) -> Bool;

struct Suppressed<T: Message>(RefCell<Vec<Weak<T>>>);

impl<T: Message> Suppressed<T> {
    const fn new() -> Self {
        Self(RefCell::new(Vec::new()))
    }

    fn register(&self, object: &T) {
        let mut list = self.0.borrow_mut();
        let mut present = false;
        list.retain(|entry| {
            let Some(existing) = entry.load() else {
                return false;
            };
            if std::ptr::eq(&*existing, object) {
                present = true;
            }
            true
        });
        if !present {
            list.push(Weak::from(object));
        }
    }

    fn contains(&self, object: &T) -> bool {
        self.0.borrow().iter().any(|entry| {
            entry
                .load()
                .is_some_and(|existing| std::ptr::eq(&*existing, object))
        })
    }
}

thread_local! {
    static SUPPRESSED: Suppressed<WKWebView> = const { Suppressed::new() };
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
    let hooked = *HOOKED.get_or_init(|| {
        add_override(
            class_of(webview),
            sel!(allowsWritingToolsAffordance),
            allows_writing_tools_affordance,
            &INHERITED_ALLOWS_AFFORDANCE,
        )
    });
    if !hooked {
        return false;
    }
    SUPPRESSED.with(|suppressed| suppressed.register(webview));
    true
}

fn add_override<T: Message>(
    class: &AnyClass,
    selector: Sel,
    hook: AllowsAffordance<T>,
    inherited_slot: &OnceLock<Imp>,
) -> bool {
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
    let _ = inherited_slot.set(inherited.implementation());
    // SAFETY: `hook` matches `- (BOOL)<selector>` (2 args: self, _cmd).
    let class = (class as *const AnyClass).cast_mut();
    unsafe {
        objc2::ffi::class_addMethod(
            class,
            selector,
            std::mem::transmute::<AllowsAffordance<T>, Imp>(hook),
            types,
        )
    }
    .as_bool()
}

/// The class `object` reports, which Key-Value Observing does not replace.
fn class_of<T: Message>(object: &T) -> &'static AnyClass {
    unsafe { msg_send![object, class] }
}

fn dispatch_allows<T: Message>(
    object: &T,
    selector: Sel,
    suppressed: &Suppressed<T>,
    inherited_slot: &OnceLock<Imp>,
) -> Bool {
    if suppressed.contains(object) {
        return Bool::NO;
    }
    if let Some(inherited) = inherited_slot.get() {
        // SAFETY: the inherited method has the same signature.
        let inherited = unsafe { std::mem::transmute::<Imp, AllowsAffordance<T>>(*inherited) };
        return unsafe { inherited(object, selector) };
    }
    Bool::NO
}

unsafe extern "C-unwind" fn allows_writing_tools_affordance(
    webview: &WKWebView,
    selector: Sel,
) -> Bool {
    SUPPRESSED.with(|suppressed| {
        dispatch_allows(webview, selector, suppressed, &INHERITED_ALLOWS_AFFORDANCE)
    })
}

#[cfg(test)]
mod tests {
    use objc2::{
        define_class,
        rc::Retained,
        runtime::{NSObject, NSObjectProtocol},
        AnyThread,
    };

    use super::*;

    define_class!(
        #[unsafe(super(NSObject))]
        #[name = "BuzzTestAffordanceBase"]
        struct AffordanceBase;

        unsafe impl NSObjectProtocol for AffordanceBase {}

        impl AffordanceBase {
            #[unsafe(method(allowsWritingToolsAffordance))]
            fn allows_writing_tools_affordance(&self) -> Bool {
                Bool::YES
            }
        }
    );

    define_class!(
        #[unsafe(super(AffordanceBase))]
        #[name = "BuzzTestAffordanceSub"]
        struct AffordanceSub;

        unsafe impl NSObjectProtocol for AffordanceSub {}
    );

    define_class!(
        #[unsafe(super(NSObject))]
        #[name = "BuzzTestNoAffordance"]
        struct NoAffordance;

        unsafe impl NSObjectProtocol for NoAffordance {}
    );

    thread_local! {
        static TEST_SUPPRESSED: Suppressed<AffordanceSub> = const { Suppressed::new() };
    }
    static TEST_INHERITED: OnceLock<Imp> = OnceLock::new();

    unsafe extern "C-unwind" fn test_allows_override(
        object: &AffordanceSub,
        selector: Sel,
    ) -> Bool {
        TEST_SUPPRESSED
            .with(|suppressed| dispatch_allows(object, selector, suppressed, &TEST_INHERITED))
    }

    #[test]
    fn suppresses_registered_instances_and_delegates_others_to_super() {
        let registered: Retained<AffordanceSub> =
            unsafe { msg_send![AffordanceSub::alloc(), init] };
        let guest: Retained<AffordanceSub> = unsafe { msg_send![AffordanceSub::alloc(), init] };

        let before: Bool = unsafe { msg_send![&*registered, allowsWritingToolsAffordance] };
        assert_eq!(before, Bool::YES);

        assert!(add_override(
            class_of(&*registered),
            sel!(allowsWritingToolsAffordance),
            test_allows_override,
            &TEST_INHERITED,
        ));

        TEST_SUPPRESSED.with(|suppressed| {
            // Re-registering the same instance is idempotent.
            suppressed.register(&registered);
            suppressed.register(&registered);
            assert_eq!(suppressed.0.borrow().len(), 1);
        });

        let registered_allows: Bool =
            unsafe { msg_send![&*registered, allowsWritingToolsAffordance] };
        let guest_allows: Bool = unsafe { msg_send![&*guest, allowsWritingToolsAffordance] };
        assert_eq!(registered_allows, Bool::NO);
        assert_eq!(guest_allows, Bool::YES);

        // Dropping a registered instance lets the next registration prune its weak ref.
        drop(registered);
        let replacement: Retained<AffordanceSub> =
            unsafe { msg_send![AffordanceSub::alloc(), init] };
        TEST_SUPPRESSED.with(|suppressed| {
            suppressed.register(&replacement);
            assert_eq!(suppressed.0.borrow().len(), 1);
        });
    }

    #[test]
    fn skips_classes_without_the_selector_or_with_their_own_implementation() {
        let missing: Retained<NoAffordance> = unsafe { msg_send![NoAffordance::alloc(), init] };
        let missing_slot = OnceLock::new();
        assert!(!add_override::<NoAffordance>(
            class_of(&*missing),
            sel!(allowsWritingToolsAffordance),
            {
                unsafe extern "C-unwind" fn unused(_: &NoAffordance, _: Sel) -> Bool {
                    Bool::NO
                }
                unused
            },
            &missing_slot,
        ));
        assert!(missing_slot.get().is_none());

        // A class that defines its own implementation keeps it (`class_addMethod` returns false).
        let base: Retained<AffordanceBase> = unsafe { msg_send![AffordanceBase::alloc(), init] };
        let base_slot = OnceLock::new();
        assert!(!add_override::<AffordanceBase>(
            class_of(&*base),
            sel!(allowsWritingToolsAffordance),
            {
                unsafe extern "C-unwind" fn unused(_: &AffordanceBase, _: Sel) -> Bool {
                    Bool::NO
                }
                unused
            },
            &base_slot,
        ));
        let still_yes: Bool = unsafe { msg_send![&*base, allowsWritingToolsAffordance] };
        assert_eq!(still_yes, Bool::YES);
    }
}
