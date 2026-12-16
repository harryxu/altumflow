use crate::desktop::PopupMode;
use anyhow::{Result, bail};
use dispatch2::DispatchQueue;
use gpui::DisplayId;
use objc2::{MainThreadMarker, rc::Retained};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSEvent, NSFloatingWindowLevel,
    NSNormalWindowLevel, NSScreen, NSWindow, NSWindowCollectionBehavior, NSWindowLevel,
};
use objc2_foundation::{NSNumber, ns_string};

const POPUP_WINDOW_TITLE: &str = "Altumflow";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct WindowPolicy {
    pub(crate) level: NSWindowLevel,
    pub(crate) collection_behavior: NSWindowCollectionBehavior,
}

pub(crate) fn window_policy(mode: PopupMode) -> WindowPolicy {
    match mode {
        PopupMode::Popup => WindowPolicy {
            level: NSNormalWindowLevel,
            collection_behavior: NSWindowCollectionBehavior::MoveToActiveSpace,
        },
        PopupMode::Window => WindowPolicy {
            level: NSNormalWindowLevel,
            collection_behavior: NSWindowCollectionBehavior::Managed
                | NSWindowCollectionBehavior::ParticipatesInCycle,
        },
        PopupMode::AlwaysOnTop => WindowPolicy {
            level: NSFloatingWindowLevel,
            collection_behavior: NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::FullScreenAuxiliary,
        },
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

pub(super) fn set_popup_mode(mode: PopupMode) -> Result<()> {
    let policy = window_policy(mode);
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

pub(super) fn focused_popup() -> Option<Retained<NSWindow>> {
    let app = NSApplication::sharedApplication(MainThreadMarker::new()?);
    app.keyWindow()
        .filter(|window| app.isActive() && window.title().to_string() == POPUP_WINDOW_TITLE)
}

pub(super) fn set_dock_visible(visible: bool) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let app = NSApplication::sharedApplication(mtm);
    // Switching to Accessory can resign the key window while hiding the Dock icon.
    let popup = if visible { None } else { focused_popup() };
    app.setActivationPolicy(activation_policy_for_dock(visible));
    if visible || popup.is_some() {
        #[allow(deprecated)]
        app.activateIgnoringOtherApps(true);
    }
    if let Some(popup) = popup {
        popup.makeKeyWindow();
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

fn display_id_for_screen(screen: &NSScreen) -> Option<u32> {
    let description = screen.deviceDescription();
    let value = description.objectForKey(ns_string!("NSScreenNumber"))?;
    let number = value.downcast_ref::<NSNumber>()?;
    Some(number.unsignedIntValue())
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct ScreenFrame {
    pub(crate) display_id: u32,
    pub(crate) x: f64,
    pub(crate) y: f64,
    pub(crate) width: f64,
    pub(crate) height: f64,
}

pub(crate) fn display_at_point(point: (f64, f64), screens: &[ScreenFrame]) -> Option<u32> {
    let (px, py) = point;
    screens
        .iter()
        .find(|screen| {
            px >= screen.x
                && px < screen.x + screen.width
                && py >= screen.y
                && py < screen.y + screen.height
        })
        .or_else(|| {
            screens.iter().find(|screen| {
                px >= screen.x
                    && px <= screen.x + screen.width
                    && py >= screen.y
                    && py <= screen.y + screen.height
            })
        })
        .map(|screen| screen.display_id)
}

pub(super) fn active_display_id() -> Option<DisplayId> {
    let mtm = MainThreadMarker::new()?;
    let mouse = NSEvent::mouseLocation();
    let screens: Vec<_> = NSScreen::screens(mtm)
        .iter()
        .filter_map(|screen| {
            let display_id = display_id_for_screen(&screen)?;
            let frame = screen.frame();
            Some(ScreenFrame {
                display_id,
                x: frame.origin.x,
                y: frame.origin.y,
                width: frame.size.width,
                height: frame.size.height,
            })
        })
        .collect();
    display_at_point((mouse.x, mouse.y), &screens).map(|id| DisplayId::new(u64::from(id)))
}

#[cfg(test)]
mod tests {
    use objc2_app_kit::{
        NSFloatingWindowLevel, NSNormalWindowLevel, NSWindowCollectionBehavior,
    };

    use super::*;

    #[test]
    fn maps_pin_state_to_macos_window_level_and_space_behavior() {
        let pinned = window_policy(PopupMode::AlwaysOnTop);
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

        let window = window_policy(PopupMode::Window);
        assert_eq!(window.level, NSNormalWindowLevel);
        assert!(
            window
                .collection_behavior
                .contains(NSWindowCollectionBehavior::ParticipatesInCycle)
        );
        assert!(
            !window
                .collection_behavior
                .contains(NSWindowCollectionBehavior::CanJoinAllSpaces)
        );

        let unpinned = window_policy(PopupMode::Popup);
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

    #[test]
    fn finds_display_containing_cursor_across_multiple_monitors() {
        // Primary external display at (0, 0) and built-in display to its left.
        let screens = [
            ScreenFrame {
                display_id: 1,
                x: 0.0,
                y: 0.0,
                width: 2560.0,
                height: 1440.0,
            },
            ScreenFrame {
                display_id: 2,
                x: -1512.0,
                y: 0.0,
                width: 1512.0,
                height: 982.0,
            },
        ];

        assert_eq!(display_at_point((1200.0, 700.0), &screens), Some(1));
        assert_eq!(display_at_point((-800.0, 500.0), &screens), Some(2));
        // Shared seam belongs to the display whose left edge starts at x = 0.
        assert_eq!(display_at_point((0.0, 500.0), &screens), Some(1));
        // Inclusive fallback handles a cursor clamped to the outer right/top edge.
        assert_eq!(display_at_point((2560.0, 1440.0), &screens), Some(1));
        assert_eq!(display_at_point((3000.0, 500.0), &screens), None);
    }
}
