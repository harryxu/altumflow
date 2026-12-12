use std::{
    collections::HashMap,
    ffi::c_void,
    ptr,
    sync::{Arc, Mutex},
};

use anyhow::{Result, bail};
use async_channel::Sender;

use crate::desktop::{
    Command,
    shortcut::{
        GlobalShortcut, GlobalShortcutAction, GlobalShortcutHost, ShortcutKey, ShortcutModifiers,
    },
};

const CMD_KEY: u32 = 1 << 8;
const SHIFT_KEY: u32 = 1 << 9;
const OPTION_KEY: u32 = 1 << 11;
const CONTROL_KEY: u32 = 1 << 12;

const K_EVENT_CLASS_KEYBOARD: u32 = u32::from_be_bytes(*b"keyb");
const K_EVENT_HOT_KEY_PRESSED: u32 = 5;
const K_EVENT_PARAM_DIRECT_OBJECT: u32 = u32::from_be_bytes(*b"----");
const TYPE_EVENT_HOT_KEY_ID: u32 = u32::from_be_bytes(*b"hkid");

const HOTKEY_SIGNATURE: u32 = u32::from_be_bytes(*b"ALTF");
const HOTKEY_ID_TRANSLATE_SELECTION: u32 = 1;
const HOTKEY_ID_TRANSLATE: u32 = 2;
const EVENT_NOT_HANDLED_ERR: i32 = -9874;

type OSStatus = i32;
type EventTargetRef = *mut c_void;
type EventHandlerCallRef = *mut c_void;
type EventRef = *mut c_void;
type EventHandlerRef = *mut c_void;
type EventHotKeyRef = *mut c_void;

#[repr(C)]
#[derive(Clone, Copy)]
struct EventTypeSpec {
    event_class: u32,
    event_kind: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct EventHotKeyID {
    signature: u32,
    id: u32,
}

type EventHandlerUPP =
    unsafe extern "C" fn(EventHandlerCallRef, EventRef, *mut c_void) -> OSStatus;

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn GetApplicationEventTarget() -> EventTargetRef;
    fn InstallEventHandler(
        in_target: EventTargetRef,
        in_handler: EventHandlerUPP,
        in_num_types: u32,
        in_list: *const EventTypeSpec,
        in_user_data: *mut c_void,
        out_ref: *mut EventHandlerRef,
    ) -> OSStatus;
    fn RemoveEventHandler(in_handler_ref: EventHandlerRef) -> OSStatus;
    fn GetEventParameter(
        in_event: EventRef,
        in_name: u32,
        in_desired_type: u32,
        out_actual_type: *mut u32,
        in_buffer_size: usize,
        out_actual_size: *mut usize,
        out_data: *mut c_void,
    ) -> OSStatus;
    fn RegisterEventHotKey(
        in_hot_key_code: u32,
        in_hot_key_modifiers: u32,
        in_hot_key_id: EventHotKeyID,
        in_target: EventTargetRef,
        in_options: u32,
        out_ref: *mut EventHotKeyRef,
    ) -> OSStatus;
    fn UnregisterEventHotKey(in_hot_key: EventHotKeyRef) -> OSStatus;
}

pub(crate) const fn hotkey_id(action: GlobalShortcutAction) -> u32 {
    match action {
        GlobalShortcutAction::TranslateSelection => HOTKEY_ID_TRANSLATE_SELECTION,
        GlobalShortcutAction::Translate => HOTKEY_ID_TRANSLATE,
    }
}

pub(crate) const fn command_for_hotkey_id(id: u32) -> Option<Command> {
    match id {
        HOTKEY_ID_TRANSLATE_SELECTION => Some(Command::TranslateSelection),
        HOTKEY_ID_TRANSLATE => Some(Command::Translate),
        _ => None,
    }
}

pub(crate) fn has_action_conflict(
    bindings: &[(GlobalShortcutAction, Option<GlobalShortcut>)],
    target: GlobalShortcutAction,
    candidate: GlobalShortcut,
) -> bool {
    bindings
        .iter()
        .any(|&(action, bound)| action != target && bound == Some(candidate))
}

unsafe extern "C" fn hotkey_handler(
    _next_handler: EventHandlerCallRef,
    event: EventRef,
    user_data: *mut c_void,
) -> OSStatus {
    let mut hot_key_id = EventHotKeyID::default();
    let status = unsafe {
        GetEventParameter(
            event,
            K_EVENT_PARAM_DIRECT_OBJECT,
            TYPE_EVENT_HOT_KEY_ID,
            ptr::null_mut(),
            std::mem::size_of::<EventHotKeyID>(),
            ptr::null_mut(),
            (&raw mut hot_key_id).cast::<c_void>(),
        )
    };
    if status != 0 || hot_key_id.signature != HOTKEY_SIGNATURE {
        return EVENT_NOT_HANDLED_ERR;
    }
    let Some(command) = command_for_hotkey_id(hot_key_id.id) else {
        return EVENT_NOT_HANDLED_ERR;
    };
    if !user_data.is_null() {
        // SAFETY: `user_data` points to the `Sender<Command>` kept alive in `HotKeyState`
        // until `RemoveEventHandler` completes.
        let sender = unsafe { &*(user_data as *const Sender<Command>) };
        let _ = sender.try_send(command);
    }
    0
}

struct HotKeyState {
    handler_ref: Option<EventHandlerRef>,
    hotkey_refs: HashMap<GlobalShortcutAction, EventHotKeyRef>,
    sender_ptr: Option<*mut Sender<Command>>,
    desired: HashMap<GlobalShortcutAction, GlobalShortcut>,
    paused: bool,
}

// SAFETY: Carbon hotkey registration/unregistration and handler pointers are guarded
// by `HotKeyState`'s mutex and only mutated from main-thread UI/lifecycle calls.
unsafe impl Send for HotKeyState {}

impl HotKeyState {
    fn unregister_action(&mut self, action: GlobalShortcutAction) {
        if let Some(hotkey_ref) = self.hotkey_refs.remove(&action) {
            // SAFETY: `hotkey_ref` was returned by `RegisterEventHotKey` and has not been unregistered.
            unsafe {
                UnregisterEventHotKey(hotkey_ref);
            }
        }
    }

    fn unregister_all(&mut self) {
        for action in GlobalShortcutAction::ALL {
            self.unregister_action(action);
        }
    }

    fn register_action(&mut self, action: GlobalShortcutAction, shortcut: GlobalShortcut) -> Result<()> {
        self.unregister_action(action);
        let mut hotkey_ref: EventHotKeyRef = ptr::null_mut();
        let id = EventHotKeyID {
            signature: HOTKEY_SIGNATURE,
            id: hotkey_id(action),
        };
        // SAFETY: `GetApplicationEventTarget()` returns the process's Carbon application target;
        // `out_ref` is a valid stack pointer.
        let status = unsafe {
            RegisterEventHotKey(
                carbon_key_code(shortcut.key),
                carbon_modifiers(shortcut.modifiers),
                id,
                GetApplicationEventTarget(),
                0,
                &raw mut hotkey_ref,
            )
        };
        if status != 0 || hotkey_ref.is_null() {
            bail!(
                "macOS could not register the global shortcut (OSStatus {status}). It may already be in use."
            );
        }
        self.hotkey_refs.insert(action, hotkey_ref);
        Ok(())
    }

    fn current_bindings(&self) -> [(GlobalShortcutAction, Option<GlobalShortcut>); 2] {
        [
            (
                GlobalShortcutAction::TranslateSelection,
                self.desired.get(&GlobalShortcutAction::TranslateSelection).copied(),
            ),
            (
                GlobalShortcutAction::Translate,
                self.desired.get(&GlobalShortcutAction::Translate).copied(),
            ),
        ]
    }

    fn install_handler(&mut self, sender: Sender<Command>) -> Result<()> {
        if self.handler_ref.is_some() {
            return Ok(());
        }
        let sender_ptr = Box::into_raw(Box::new(sender));
        let spec = EventTypeSpec {
            event_class: K_EVENT_CLASS_KEYBOARD,
            event_kind: K_EVENT_HOT_KEY_PRESSED,
        };
        let mut handler_ref: EventHandlerRef = ptr::null_mut();
        // SAFETY: `spec` is valid for the duration of the call; `sender_ptr` stays alive
        // until `RemoveEventHandler` in `shutdown`.
        let status = unsafe {
            InstallEventHandler(
                GetApplicationEventTarget(),
                hotkey_handler,
                1,
                &raw const spec,
                sender_ptr.cast::<c_void>(),
                &raw mut handler_ref,
            )
        };
        if status != 0 || handler_ref.is_null() {
            // SAFETY: Handler was not installed, so we own `sender_ptr` and must free it.
            unsafe {
                drop(Box::from_raw(sender_ptr));
            }
            bail!("Could not install macOS global shortcut handler (OSStatus {status})");
        }
        self.handler_ref = Some(handler_ref);
        self.sender_ptr = Some(sender_ptr);
        Ok(())
    }

    fn shutdown(&mut self) {
        self.unregister_all();
        if let Some(handler_ref) = self.handler_ref.take() {
            // SAFETY: `handler_ref` was returned by `InstallEventHandler`.
            unsafe {
                RemoveEventHandler(handler_ref);
            }
        }
        if let Some(sender_ptr) = self.sender_ptr.take() {
            // SAFETY: Handler has been removed, so no Carbon callback can read `sender_ptr`.
            unsafe {
                drop(Box::from_raw(sender_ptr));
            }
        }
    }
}

pub struct MacosShortcutHost {
    state: Mutex<HotKeyState>,
}

impl MacosShortcutHost {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(HotKeyState {
                handler_ref: None,
                hotkey_refs: HashMap::new(),
                sender_ptr: None,
                desired: HashMap::new(),
                paused: false,
            }),
        })
    }

    pub fn install(
        &self,
        sender: Sender<Command>,
        initial: &[(GlobalShortcutAction, Option<GlobalShortcut>)],
    ) -> Result<()> {
        let mut state = self.state.lock().unwrap();
        state.install_handler(sender)?;
        for &(action, shortcut) in initial {
            if let Some(shortcut) = shortcut {
                if has_action_conflict(&state.current_bindings(), action, shortcut) {
                    eprintln!("Skipping duplicate global shortcut for {action:?}.");
                    continue;
                }
                state.desired.insert(action, shortcut);
                if !state.paused
                    && let Err(error) = state.register_action(action, shortcut)
                {
                    eprintln!("Could not register global shortcut for {action:?}. {error:#}");
                }
            }
        }
        Ok(())
    }

    pub fn shutdown(&self) {
        let mut state = self.state.lock().unwrap();
        state.shutdown();
    }
}

impl GlobalShortcutHost for MacosShortcutHost {
    fn supports_in_app_binding(&self) -> bool {
        true
    }

    fn set_shortcut(
        &self,
        action: GlobalShortcutAction,
        shortcut: Option<GlobalShortcut>,
    ) -> Result<()> {
        let mut state = self.state.lock().unwrap();
        if let Some(candidate) = shortcut
            && has_action_conflict(&state.current_bindings(), action, candidate)
        {
            bail!("This shortcut is already assigned to another Altumflow action.");
        }
        let previous = state.desired.get(&action).copied();
        match shortcut {
            Some(shortcut) => {
                state.desired.insert(action, shortcut);
            }
            None => {
                state.desired.remove(&action);
            }
        }
        if state.paused {
            return Ok(());
        }
        match shortcut {
            Some(shortcut) => {
                if let Err(error) = state.register_action(action, shortcut) {
                    match previous {
                        Some(previous) => {
                            state.desired.insert(action, previous);
                            let _ = state.register_action(action, previous);
                        }
                        None => {
                            state.desired.remove(&action);
                        }
                    }
                    return Err(error);
                }
                Ok(())
            }
            None => {
                state.unregister_action(action);
                Ok(())
            }
        }
    }

    fn set_paused(&self, paused: bool) {
        let mut state = self.state.lock().unwrap();
        if state.paused == paused {
            return;
        }
        state.paused = paused;
        if paused {
            state.unregister_all();
        } else {
            let entries: Vec<_> = state.desired.iter().map(|(&a, &s)| (a, s)).collect();
            for (action, shortcut) in entries {
                let _ = state.register_action(action, shortcut);
            }
        }
    }
}

pub(crate) fn carbon_modifiers(modifiers: ShortcutModifiers) -> u32 {
    let mut mask = 0;
    if modifiers.meta {
        mask |= CMD_KEY;
    }
    if modifiers.shift {
        mask |= SHIFT_KEY;
    }
    if modifiers.alt {
        mask |= OPTION_KEY;
    }
    if modifiers.control {
        mask |= CONTROL_KEY;
    }
    mask
}

pub(crate) fn carbon_key_code(key: ShortcutKey) -> u32 {
    match key {
        ShortcutKey::Letter('a') => 0x00,
        ShortcutKey::Letter('s') => 0x01,
        ShortcutKey::Letter('d') => 0x02,
        ShortcutKey::Letter('f') => 0x03,
        ShortcutKey::Letter('h') => 0x04,
        ShortcutKey::Letter('g') => 0x05,
        ShortcutKey::Letter('z') => 0x06,
        ShortcutKey::Letter('x') => 0x07,
        ShortcutKey::Letter('c') => 0x08,
        ShortcutKey::Letter('v') => 0x09,
        ShortcutKey::Letter('b') => 0x0B,
        ShortcutKey::Letter('q') => 0x0C,
        ShortcutKey::Letter('w') => 0x0D,
        ShortcutKey::Letter('e') => 0x0E,
        ShortcutKey::Letter('r') => 0x0F,
        ShortcutKey::Letter('y') => 0x10,
        ShortcutKey::Letter('t') => 0x11,
        ShortcutKey::Digit('1') => 0x12,
        ShortcutKey::Digit('2') => 0x13,
        ShortcutKey::Digit('3') => 0x14,
        ShortcutKey::Digit('4') => 0x15,
        ShortcutKey::Digit('6') => 0x16,
        ShortcutKey::Digit('5') => 0x17,
        ShortcutKey::Equal => 0x18,
        ShortcutKey::Digit('9') => 0x19,
        ShortcutKey::Digit('7') => 0x1A,
        ShortcutKey::Minus => 0x1B,
        ShortcutKey::Digit('8') => 0x1C,
        ShortcutKey::Digit('0') => 0x1D,
        ShortcutKey::RightBracket => 0x1E,
        ShortcutKey::Letter('o') => 0x1F,
        ShortcutKey::Letter('u') => 0x20,
        ShortcutKey::LeftBracket => 0x21,
        ShortcutKey::Letter('i') => 0x22,
        ShortcutKey::Letter('p') => 0x23,
        ShortcutKey::Enter => 0x24,
        ShortcutKey::Letter('l') => 0x25,
        ShortcutKey::Letter('j') => 0x26,
        ShortcutKey::Quote => 0x27,
        ShortcutKey::Letter('k') => 0x28,
        ShortcutKey::Semicolon => 0x29,
        ShortcutKey::Backslash => 0x2A,
        ShortcutKey::Comma => 0x2B,
        ShortcutKey::Slash => 0x2C,
        ShortcutKey::Letter('n') => 0x2D,
        ShortcutKey::Letter('m') => 0x2E,
        ShortcutKey::Period => 0x2F,
        ShortcutKey::Tab => 0x30,
        ShortcutKey::Space => 0x31,
        ShortcutKey::Backtick => 0x32,
        ShortcutKey::Backspace => 0x33,
        ShortcutKey::Delete => 0x75,
        ShortcutKey::Function(1) => 0x7A,
        ShortcutKey::Function(2) => 0x78,
        ShortcutKey::Function(3) => 0x63,
        ShortcutKey::Function(4) => 0x76,
        ShortcutKey::Function(5) => 0x60,
        ShortcutKey::Function(6) => 0x61,
        ShortcutKey::Function(7) => 0x62,
        ShortcutKey::Function(8) => 0x64,
        ShortcutKey::Function(9) => 0x65,
        ShortcutKey::Function(10) => 0x6D,
        ShortcutKey::Function(11) => 0x67,
        ShortcutKey::Function(12) => 0x6F,
        ShortcutKey::Left => 0x7B,
        ShortcutKey::Right => 0x7C,
        ShortcutKey::Down => 0x7D,
        ShortcutKey::Up => 0x7E,
        ShortcutKey::Letter(_) | ShortcutKey::Digit(_) | ShortcutKey::Function(_) => 0xFF,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::shortcut::{GlobalShortcut, ShortcutKey};

    #[test]
    fn maps_shortcuts_to_macos_carbon_key_codes_and_modifiers() {
        // Official macOS ANSI virtual key codes from <HIToolbox/Events.h>
        assert_eq!(carbon_key_code(ShortcutKey::Letter('a')), 0x00);
        assert_eq!(carbon_key_code(ShortcutKey::Letter('s')), 0x01);
        assert_eq!(carbon_key_code(ShortcutKey::Letter('t')), 0x11);
        assert_eq!(carbon_key_code(ShortcutKey::Space), 0x31);
        assert_eq!(carbon_key_code(ShortcutKey::Function(1)), 0x7A);

        // Carbon modifier masks: cmdKey=0x0100, shiftKey=0x0200, optionKey=0x0800, controlKey=0x1000
        let default = GlobalShortcut::default_macos();
        assert_eq!(carbon_modifiers(default.modifiers), 0x1000 | 0x0800);

        let cmd_shift_s = GlobalShortcut::parse("cmd+shift+s").unwrap();
        assert_eq!(carbon_modifiers(cmd_shift_s.modifiers), 0x0100 | 0x0200);
    }

    #[test]
    fn maps_hotkey_ids_to_commands_and_detects_cross_action_conflicts() {
        use crate::desktop::shortcut::GlobalShortcutAction;

        assert_eq!(
            command_for_hotkey_id(hotkey_id(GlobalShortcutAction::TranslateSelection)),
            Some(Command::TranslateSelection)
        );
        assert_eq!(
            command_for_hotkey_id(hotkey_id(GlobalShortcutAction::Translate)),
            Some(Command::Translate)
        );
        assert_eq!(command_for_hotkey_id(999), None);

        let default = GlobalShortcut::default_macos();
        let other = GlobalShortcut::parse("ctrl+alt+o").unwrap();
        let existing = [
            (GlobalShortcutAction::TranslateSelection, Some(default)),
            (GlobalShortcutAction::Translate, None),
        ];
        assert!(has_action_conflict(
            &existing,
            GlobalShortcutAction::Translate,
            default
        ));
        assert!(!has_action_conflict(
            &existing,
            GlobalShortcutAction::Translate,
            other
        ));
        // Updating the same action with its own current shortcut is not a conflict.
        assert!(!has_action_conflict(
            &existing,
            GlobalShortcutAction::TranslateSelection,
            default
        ));
    }
}
