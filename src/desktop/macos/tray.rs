use std::{cell::RefCell, ptr};

use anyhow::{Context as _, Result};
use async_channel::Sender;
use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::Retained, runtime::AnyObject, sel,
};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSBitmapImageRep, NSCalibratedRGBColorSpace,
    NSEventMask, NSEventModifierFlags, NSEventType, NSImage, NSMenu, NSMenuItem, NSStatusBar,
    NSStatusItem, NSVariableStatusItemLength,
};
use objc2_foundation::{NSObject, NSSize, NSString};

use crate::desktop::Command;

const SMALL_ICON_SIZE: usize = 16;
const LARGE_ICON_SIZE: usize = 32;
const SMALL_ICON_BYTES: usize = SMALL_ICON_SIZE * SMALL_ICON_SIZE * 4;
const ICON_BYTES: usize = SMALL_ICON_BYTES + LARGE_ICON_SIZE * LARGE_ICON_SIZE * 4;

// Rasterized monochrome black 16px (1x) and 32px (2x) images in ARGB order.
pub(crate) const TEMPLATE_ICON_ARGB: &[u8; ICON_BYTES] =
    include_bytes!("../../../assets/tray-icon-black.argb");

pub(crate) struct TemplateIcon {
    pub(crate) small_rgba: Vec<u8>,
    pub(crate) large_rgba: Vec<u8>,
}

pub(crate) fn decode_template_icon(argb: &[u8]) -> TemplateIcon {
    let (small, large) = argb.split_at(SMALL_ICON_BYTES);
    TemplateIcon {
        small_rgba: argb_to_rgba(small),
        large_rgba: argb_to_rgba(large),
    }
}

fn argb_to_rgba(argb: &[u8]) -> Vec<u8> {
    let mut rgba = Vec::with_capacity(argb.len());
    for pixel in argb.chunks_exact(4) {
        rgba.extend_from_slice(&[pixel[1], pixel[2], pixel[3], pixel[0]]);
    }
    rgba
}

#[derive(Clone, Copy)]
pub(crate) struct MenuItemSpec {
    pub(crate) label: &'static str,
    pub(crate) tag: isize,
    pub(crate) command: Command,
}

pub(crate) const MENU_ITEMS: [MenuItemSpec; 5] = [
    MenuItemSpec {
        label: "Open Translation",
        tag: 1,
        command: Command::Translate,
    },
    MenuItemSpec {
        label: "Settings",
        tag: 2,
        command: Command::OpenSettings,
    },
    MenuItemSpec {
        label: "Check for Updates…",
        tag: 5,
        command: Command::CheckUpdates,
    },
    MenuItemSpec {
        label: "About",
        tag: 3,
        command: Command::OpenAbout,
    },
    MenuItemSpec {
        label: "Quit",
        tag: 4,
        command: Command::Quit,
    },
];

pub(crate) fn command_for_tag(tag: isize) -> Option<Command> {
    MENU_ITEMS
        .iter()
        .find(|item| item.tag == tag)
        .map(|item| item.command)
}

pub(crate) fn dispatch_menu_tag(tag: isize, commands: &Sender<Command>) {
    if let Some(command) = command_for_tag(tag) {
        let _ = commands.try_send(command);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StatusClickAction {
    OpenTranslation,
    ShowMenu,
}

pub(crate) fn status_click_action(
    event_type: NSEventType,
    modifiers: NSEventModifierFlags,
) -> StatusClickAction {
    if matches!(
        event_type,
        NSEventType::RightMouseUp | NSEventType::RightMouseDown
    ) || modifiers.contains(NSEventModifierFlags::Control)
    {
        StatusClickAction::ShowMenu
    } else {
        StatusClickAction::OpenTranslation
    }
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Sender<Command>]
    struct TrayMenuTarget;

    impl TrayMenuTarget {
        #[unsafe(method(statusItemClicked:))]
        fn status_item_clicked(&self, _sender: Option<&AnyObject>) {
            let Some(mtm) = MainThreadMarker::new() else {
                return;
            };
            let action = NSApplication::sharedApplication(mtm)
                .currentEvent()
                .map(|event| status_click_action(event.r#type(), event.modifierFlags()))
                .unwrap_or(StatusClickAction::OpenTranslation);
            match action {
                StatusClickAction::OpenTranslation => {
                    let _ = self.ivars().try_send(Command::Translate);
                }
                StatusClickAction::ShowMenu => {
                    TRAY_STATE.with(|slot| {
                        if let Some(state) = slot.borrow().as_ref() {
                            #[allow(deprecated)]
                            state.status_item.popUpStatusItemMenu(&state.menu);
                        }
                    });
                }
            }
        }

        #[unsafe(method(menuItemClicked:))]
        fn menu_item_clicked(&self, sender: &NSMenuItem) {
            dispatch_menu_tag(sender.tag(), self.ivars());
        }
    }
);

impl TrayMenuTarget {
    fn new(commands: Sender<Command>, mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(commands);
        // SAFETY: `NSObject`'s `init` initializes the base object after ivars are set.
        unsafe { msg_send![super(this), init] }
    }
}

struct TrayState {
    status_item: Retained<NSStatusItem>,
    menu: Retained<NSMenu>,
    _target: Retained<TrayMenuTarget>,
}

thread_local! {
    static UPDATE_AVAILABLE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static TRAY_STATE: RefCell<Option<TrayState>> = const { RefCell::new(None) };
    static TRAY_COMMANDS: RefCell<Option<Sender<Command>>> = const { RefCell::new(None) };
}

pub fn start(commands: Sender<Command>, visible: bool) -> Result<()> {
    let mtm = MainThreadMarker::new().context("macOS tray must be started on the main thread")?;

    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    TRAY_COMMANDS.with(|slot| *slot.borrow_mut() = Some(commands));
    if visible {
        show()?;
    }
    Ok(())
}

pub fn set_visible(visible: bool) -> Result<()> {
    if visible {
        show()
    } else {
        hide();
        Ok(())
    }
}

pub fn set_update_available(available: bool) {
    UPDATE_AVAILABLE.set(available);
    TRAY_STATE.with(|slot| {
        if let Some(state) = slot.borrow().as_ref()
            && let Some(item) = state.menu.itemWithTag(5)
        {
            item.setTitle(&NSString::from_str(if available {
                "● Update Available…"
            } else {
                "Check for Updates…"
            }));
        }
    });
}

fn show() -> Result<()> {
    if TRAY_STATE.with(|slot| slot.borrow().is_some()) {
        return Ok(());
    }
    let Some(commands) = TRAY_COMMANDS.with(|slot| slot.borrow().clone()) else {
        return Ok(());
    };
    let mtm = MainThreadMarker::new().context("macOS tray must be started on the main thread")?;

    let status_bar = NSStatusBar::systemStatusBar();
    let status_item = status_bar.statusItemWithLength(NSVariableStatusItemLength);
    let target = TrayMenuTarget::new(commands, mtm);

    if let Some(button) = status_item.button(mtm) {
        let image = build_template_image(&decode_template_icon(TEMPLATE_ICON_ARGB))?;
        button.setImage(Some(&image));
        let title = NSString::from_str("Altumflow");
        button.setToolTip(Some(&title));
        button.sendActionOn(NSEventMask::LeftMouseUp | NSEventMask::RightMouseUp);
        // SAFETY: `target` is retained in `TrayState` for the lifetime of `status_item`,
        // and `statusItemClicked:` matches `TrayMenuTarget::status_item_clicked`.
        unsafe {
            button.setTarget(Some(&target));
            button.setAction(Some(sel!(statusItemClicked:)));
        }
    }

    let menu = NSMenu::new(mtm);
    for (index, item) in MENU_ITEMS.iter().enumerate() {
        if index == MENU_ITEMS.len() - 1 {
            menu.addItem(&NSMenuItem::separatorItem(mtm));
        }
        let title = NSString::from_str(item.label);
        let key_equivalent = NSString::from_str("");
        // SAFETY: `menuItemClicked:` matches `TrayMenuTarget::menu_item_clicked` signature.
        let menu_item = unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(mtm),
                &title,
                Some(sel!(menuItemClicked:)),
                &key_equivalent,
            )
        };
        menu_item.setTag(item.tag);
        // SAFETY: `target` is retained in `TrayState` for the lifetime of `menu`.
        unsafe {
            menu_item.setTarget(Some(&target));
        }
        menu.addItem(&menu_item);
    }

    TRAY_STATE.with(|slot| {
        *slot.borrow_mut() = Some(TrayState {
            status_item,
            menu,
            _target: target,
        });
    });

    set_update_available(UPDATE_AVAILABLE.get());
    Ok(())
}

fn hide() {
    TRAY_STATE.with(|slot| {
        if let Some(state) = slot.borrow_mut().take() {
            NSStatusBar::systemStatusBar().removeStatusItem(&state.status_item);
        }
    });
}

pub fn shutdown() {
    hide();
    TRAY_COMMANDS.with(|slot| {
        slot.borrow_mut().take();
    });
}

fn build_template_image(icon: &TemplateIcon) -> Result<Retained<NSImage>> {
    let point_size = NSSize::new(SMALL_ICON_SIZE as f64, SMALL_ICON_SIZE as f64);
    let image = NSImage::initWithSize(NSImage::alloc(), point_size);

    for (pixels, size) in [
        (&icon.small_rgba, SMALL_ICON_SIZE),
        (&icon.large_rgba, LARGE_ICON_SIZE),
    ] {
        // SAFETY: Passing `null_mut()` tells AppKit to allocate an owned bitmap buffer
        // of `size * size * 4` bytes, which we immediately populate via `bitmapData()`.
        let rep = unsafe {
            NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
                NSBitmapImageRep::alloc(),
                ptr::null_mut(),
                size as isize,
                size as isize,
                8,
                4,
                true,
                false,
                NSCalibratedRGBColorSpace,
                (size * 4) as isize,
                32,
            )
        }
        .context("Could not allocate macOS tray bitmap representation")?;

        let dest = rep.bitmapData();
        if dest.is_null() {
            anyhow::bail!("macOS tray bitmap buffer was null");
        }
        // SAFETY: `dest` points to AppKit's freshly allocated `size * size * 4` byte buffer,
        // matching `pixels.len()`.
        unsafe {
            ptr::copy_nonoverlapping(pixels.as_ptr(), dest, pixels.len());
        }
        rep.setSize(point_size);
        image.addRepresentation(&rep);
    }

    image.setTemplate(true);
    Ok(image)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_argb_template_icon_into_1x_and_2x_rgba() {
        let mut raw = vec![0u8; 16 * 16 * 4 + 32 * 32 * 4];
        // First 1x pixel: A=0x80, R=0x11, G=0x22, B=0x33 -> RGBA [0x11, 0x22, 0x33, 0x80]
        raw[0..4].copy_from_slice(&[0x80, 0x11, 0x22, 0x33]);
        // First 2x pixel: A=0xff, R=0x44, G=0x55, B=0x66 -> RGBA [0x44, 0x55, 0x66, 0xff]
        let offset_2x = 16 * 16 * 4;
        raw[offset_2x..offset_2x + 4].copy_from_slice(&[0xff, 0x44, 0x55, 0x66]);

        let icon = decode_template_icon(&raw);
        assert_eq!(icon.small_rgba.len(), 16 * 16 * 4);
        assert_eq!(icon.large_rgba.len(), 32 * 32 * 4);
        assert_eq!(&icon.small_rgba[0..4], &[0x11, 0x22, 0x33, 0x80]);
        assert_eq!(&icon.large_rgba[0..4], &[0x44, 0x55, 0x66, 0xff]);

        let bundled = decode_template_icon(TEMPLATE_ICON_ARGB);
        assert!(bundled.small_rgba.chunks_exact(4).any(|px| px[3] > 0));
        assert!(bundled.large_rgba.chunks_exact(4).any(|px| px[3] > 0));
    }

    #[test]
    fn menu_items_match_expected_labels_and_dispatch_commands() {
        let labels: Vec<&str> = MENU_ITEMS.iter().map(|item| item.label).collect();
        assert_eq!(
            labels,
            vec![
                "Open Translation",
                "Settings",
                "Check for Updates…",
                "About",
                "Quit"
            ]
        );

        let (sender, receiver) = async_channel::bounded(4);
        for item in MENU_ITEMS {
            assert_eq!(command_for_tag(item.tag), Some(item.command));
            dispatch_menu_tag(item.tag, &sender);
            assert_eq!(receiver.try_recv().unwrap(), item.command);
        }

        assert_eq!(command_for_tag(-1), None);
        assert_eq!(command_for_tag(999), None);
        dispatch_menu_tag(999, &sender);
        assert!(receiver.try_recv().is_err());
    }

    #[test]
    fn left_click_opens_translation_and_right_or_ctrl_click_shows_menu() {
        use objc2_app_kit::{NSEventModifierFlags, NSEventType};

        assert_eq!(
            status_click_action(NSEventType::LeftMouseUp, NSEventModifierFlags::empty()),
            StatusClickAction::OpenTranslation
        );
        assert_eq!(
            status_click_action(NSEventType::RightMouseUp, NSEventModifierFlags::empty()),
            StatusClickAction::ShowMenu
        );
        assert_eq!(
            status_click_action(NSEventType::RightMouseDown, NSEventModifierFlags::empty()),
            StatusClickAction::ShowMenu
        );
        assert_eq!(
            status_click_action(NSEventType::LeftMouseUp, NSEventModifierFlags::Control),
            StatusClickAction::ShowMenu
        );
    }
}
