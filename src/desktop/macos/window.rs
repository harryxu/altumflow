use anyhow::{Result, bail};
use dispatch2::DispatchQueue;
use objc2::{MainThreadMarker, rc::Retained};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSFloatingWindowLevel, NSNormalWindowLevel,
    NSWindow, NSWindowCollectionBehavior, NSWindowLevel,
};

const POPUP_WINDOW_TITLE: &str = "Altumflow";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct WindowPolicy {
    pub(crate) level: NSWindowLevel,
    pub(crate) collection_behavior: NSWindowCollectionBehavior,
}

pub(crate) fn window_policy(pinned: bool) -> WindowPolicy {
    if pinned {
        WindowPolicy {
            level: NSFloatingWindowLevel,
            collection_behavior: NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::FullScreenAuxiliary,
        }
    } else {
        WindowPolicy {
            level: NSNormalWindowLevel,
            collection_behavior: NSWindowCollectionBehavior::MoveToActiveSpace,
        }
    }
}

fn on_main_thread<R: Send>(f: impl FnOnce(MainThreadMarker) -> R + Send) -> R {
    if let Some(mtm) = MainThreadMarker::new() {
        f(mtm)
    } else {
        let mut result = None;
        DispatchQueue::main().exec_sync(|| {
            // SAFETY: `DispatchQueue::main()` always executes on the main thread.
            let mtm = unsafe { MainThreadMarker::new_unchecked() };
            result = Some(f(mtm));
        });
        result.expect("main queue closure executed synchronously")
    }
}

fn find_popup_window(mtm: MainThreadMarker) -> Option<Retained<NSWindow>> {
    let app = NSApplication::sharedApplication(mtm);
    app.windows()
        .iter()
        .find(|window| window.title().to_string() == POPUP_WINDOW_TITLE)
}

pub(super) fn set_popup_pinned(pinned: bool) -> Result<()> {
    let policy = window_policy(pinned);
    on_main_thread(move |mtm| {
        let Some(window) = find_popup_window(mtm) else {
            bail!("Could not find the Altumflow translation popup window");
        };
        window.setLevel(policy.level);
        window.setCollectionBehavior(policy.collection_behavior);
        Ok(())
    })
}

pub(crate) fn activation_policy_for_dock(visible: bool) -> NSApplicationActivationPolicy {
    if visible {
        NSApplicationActivationPolicy::Regular
    } else {
        NSApplicationActivationPolicy::Accessory
    }
}

pub(super) fn set_dock_visible(visible: bool) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(activation_policy_for_dock(visible));
    if visible {
        #[allow(deprecated)]
        app.activateIgnoringOtherApps(true);
    }
}

pub(super) fn focus_popup() -> bool {
    on_main_thread(|mtm| {
        let Some(window) = find_popup_window(mtm) else {
            return false;
        };
        let app = NSApplication::sharedApplication(mtm);
        #[allow(deprecated)]
        app.activateIgnoringOtherApps(true);
        window.makeKeyAndOrderFront(None);
        true
    })
}

#[cfg(test)]
mod tests {
    use objc2_app_kit::{
        NSFloatingWindowLevel, NSNormalWindowLevel, NSWindowCollectionBehavior,
    };

    use super::*;

    #[test]
    fn maps_pin_state_to_macos_window_level_and_space_behavior() {
        let pinned = window_policy(true);
        assert_eq!(pinned.level, NSFloatingWindowLevel);
        assert!(
            pinned
                .collection_behavior
                .contains(NSWindowCollectionBehavior::CanJoinAllSpaces)
        );
        assert!(
            pinned
                .collection_behavior
                .contains(NSWindowCollectionBehavior::FullScreenAuxiliary)
        );

        let unpinned = window_policy(false);
        assert_eq!(unpinned.level, NSNormalWindowLevel);
        assert!(
            unpinned
                .collection_behavior
                .contains(NSWindowCollectionBehavior::MoveToActiveSpace)
        );
        assert!(
            !unpinned
                .collection_behavior
                .contains(NSWindowCollectionBehavior::CanJoinAllSpaces)
        );
    }

    #[test]
    fn maps_dock_visibility_to_macos_activation_policy() {
        use objc2_app_kit::NSApplicationActivationPolicy;

        assert_eq!(
            activation_policy_for_dock(true),
            NSApplicationActivationPolicy::Regular
        );
        assert_eq!(
            activation_policy_for_dock(false),
            NSApplicationActivationPolicy::Accessory
        );
    }
}
