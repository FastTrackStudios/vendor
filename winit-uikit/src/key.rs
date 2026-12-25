//! A hardware keyboard's keys: what a `UIKey` is as winit's key event.
//!
//! The on-screen keyboard's keys come as text (`insertText:`), and only while
//! a text field is open. A hardware one's are presses, which go to the first
//! responder and up from there: see `pressesBegan:` in `view_controller.rs`.

use objc2_ui_kit::{UIKey, UIKeyModifierFlags, UIKeyboardHIDUsage};
use smol_str::SmolStr;
use winit_core::event::{ElementState, KeyEvent, Modifiers};
use winit_core::keyboard::{
    Key, KeyCode, KeyLocation, ModifiersKeys, ModifiersState, NamedKey, NativeKeyCode, PhysicalKey,
};

/// One key as it was pressed, read off its `UIKey`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Pressed {
    /// Its USB HID usage.
    pub usage: isize,
    /// What it types with the modifiers held.
    pub characters: String,
    /// What it types without them.
    pub plain: String,
    pub modifiers: ModifiersState,
}

impl Pressed {
    pub(crate) fn of(key: &UIKey) -> Self {
        Self {
            usage: key.keyCode().0 as isize,
            characters: key.characters().to_string(),
            plain: key.charactersIgnoringModifiers().to_string(),
            modifiers: modifiers(key.modifierFlags()),
        }
    }

    /// Whether the text system has this key while a text field is open: it
    /// comes again as `insertText:` or `deleteBackward`.
    pub(crate) fn typed(&self) -> bool {
        let shortcut = self.modifiers.control_key() || self.modifiers.meta_key();
        !shortcut
            && match code(self.usage) {
                Some(KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Backspace) => true,
                other => other.and_then(named).is_none(),
            }
    }

    pub(crate) fn event(&self, state: ElementState) -> KeyEvent {
        let code = code(self.usage);
        let shortcut = self.modifiers.control_key() || self.modifiers.meta_key();
        let plain = SmolStr::new(&self.plain);
        let logical_key = match code.and_then(named) {
            Some(named) => Key::Named(named),
            // With Control held `characters` is a control character: the key's own, shifted.
            None if shortcut && self.modifiers.shift_key() => {
                Key::Character(SmolStr::new(self.plain.to_uppercase()))
            },
            None if shortcut => Key::Character(plain.clone()),
            None => Key::Character(SmolStr::new(&self.characters)),
        };
        let text = match &logical_key {
            _ if state == ElementState::Released || shortcut => None,
            Key::Character(text) if !text.is_empty() => Some(text.clone()),
            Key::Named(NamedKey::Enter) => Some(SmolStr::new_static("\r")),
            _ => None,
        };
        KeyEvent {
            state,
            location: code.map_or(KeyLocation::Standard, location),
            repeat: false,
            key_without_modifiers: match &logical_key {
                Key::Named(named) => Key::Named(*named),
                _ => Key::Character(plain),
            },
            logical_key,
            physical_key: code.map_or(
                PhysicalKey::Unidentified(NativeKeyCode::Unidentified),
                PhysicalKey::Code,
            ),
            text_with_all_modifiers: text.clone(),
            text,
        }
    }
}

/// The modifiers held.
pub(crate) fn modifiers(flags: UIKeyModifierFlags) -> ModifiersState {
    [
        (UIKeyModifierFlags::Shift, ModifiersState::SHIFT),
        (UIKeyModifierFlags::Control, ModifiersState::CONTROL),
        (UIKeyModifierFlags::Alternate, ModifiersState::ALT),
        (UIKeyModifierFlags::Command, ModifiersState::META),
    ]
    .into_iter()
    .filter(|(flag, _)| flags.0 & flag.0 != 0)
    .fold(ModifiersState::empty(), |held, (_, state)| held | state)
}

/// What the window is told of them; UIKit doesn't say which side's they are.
pub(crate) fn told(state: ModifiersState) -> Modifiers {
    Modifiers::new(state, ModifiersKeys::empty())
}

fn location(code: KeyCode) -> KeyLocation {
    match code {
        KeyCode::ShiftLeft | KeyCode::ControlLeft | KeyCode::AltLeft | KeyCode::MetaLeft => {
            KeyLocation::Left
        },
        KeyCode::ShiftRight | KeyCode::ControlRight | KeyCode::AltRight | KeyCode::MetaRight => {
            KeyLocation::Right
        },
        KeyCode::NumLock
        | KeyCode::NumpadDivide
        | KeyCode::NumpadMultiply
        | KeyCode::NumpadSubtract
        | KeyCode::NumpadAdd
        | KeyCode::NumpadEnter
        | KeyCode::NumpadDecimal
        | KeyCode::NumpadEqual
        | KeyCode::Numpad0
        | KeyCode::Numpad1
        | KeyCode::Numpad2
        | KeyCode::Numpad3
        | KeyCode::Numpad4
        | KeyCode::Numpad5
        | KeyCode::Numpad6
        | KeyCode::Numpad7
        | KeyCode::Numpad8
        | KeyCode::Numpad9 => KeyLocation::Numpad,
        _ => KeyLocation::Standard,
    }
}

/// A key that types nothing, by its name.
fn named(code: KeyCode) -> Option<NamedKey> {
    Some(match code {
        KeyCode::Enter | KeyCode::NumpadEnter => NamedKey::Enter,
        KeyCode::Escape => NamedKey::Escape,
        KeyCode::Backspace => NamedKey::Backspace,
        KeyCode::Tab => NamedKey::Tab,
        KeyCode::CapsLock => NamedKey::CapsLock,
        KeyCode::NumLock => NamedKey::NumLock,
        KeyCode::Insert => NamedKey::Insert,
        KeyCode::Home => NamedKey::Home,
        KeyCode::PageUp => NamedKey::PageUp,
        KeyCode::Delete => NamedKey::Delete,
        KeyCode::End => NamedKey::End,
        KeyCode::PageDown => NamedKey::PageDown,
        KeyCode::ArrowRight => NamedKey::ArrowRight,
        KeyCode::ArrowLeft => NamedKey::ArrowLeft,
        KeyCode::ArrowDown => NamedKey::ArrowDown,
        KeyCode::ArrowUp => NamedKey::ArrowUp,
        KeyCode::ShiftLeft | KeyCode::ShiftRight => NamedKey::Shift,
        KeyCode::ControlLeft | KeyCode::ControlRight => NamedKey::Control,
        KeyCode::AltLeft | KeyCode::AltRight => NamedKey::Alt,
        KeyCode::MetaLeft | KeyCode::MetaRight => NamedKey::Meta,
        KeyCode::F1 => NamedKey::F1,
        KeyCode::F2 => NamedKey::F2,
        KeyCode::F3 => NamedKey::F3,
        KeyCode::F4 => NamedKey::F4,
        KeyCode::F5 => NamedKey::F5,
        KeyCode::F6 => NamedKey::F6,
        KeyCode::F7 => NamedKey::F7,
        KeyCode::F8 => NamedKey::F8,
        KeyCode::F9 => NamedKey::F9,
        KeyCode::F10 => NamedKey::F10,
        KeyCode::F11 => NamedKey::F11,
        KeyCode::F12 => NamedKey::F12,
        _ => return None,
    })
}

/// The key at a USB HID usage (page 7), which is where it is on the keyboard.
fn code(usage: isize) -> Option<KeyCode> {
    use KeyCode::*;
    #[rustfmt::skip]
    const LETTERS: [KeyCode; 26] = [
        KeyA, KeyB, KeyC, KeyD, KeyE, KeyF, KeyG, KeyH, KeyI, KeyJ, KeyK, KeyL, KeyM,
        KeyN, KeyO, KeyP, KeyQ, KeyR, KeyS, KeyT, KeyU, KeyV, KeyW, KeyX, KeyY, KeyZ,
    ];
    #[rustfmt::skip]
    const FROM_ONE: [KeyCode; 41] = [
        Digit1, Digit2, Digit3, Digit4, Digit5, Digit6, Digit7, Digit8, Digit9, Digit0,
        Enter, Escape, Backspace, Tab, Space, Minus, Equal, BracketLeft, BracketRight,
        Backslash, Backslash, Semicolon, Quote, Backquote, Comma, Period, Slash, CapsLock,
        F1, F2, F3, F4, F5, F6, F7, F8, F9, F10, F11, F12, PrintScreen,
    ];
    #[rustfmt::skip]
    const FROM_INSERT: [KeyCode; 28] = [
        Insert, Home, PageUp, Delete, End, PageDown, ArrowRight, ArrowLeft, ArrowDown, ArrowUp,
        NumLock, NumpadDivide, NumpadMultiply, NumpadSubtract, NumpadAdd, NumpadEnter,
        Numpad1, Numpad2, Numpad3, Numpad4, Numpad5, Numpad6, Numpad7, Numpad8, Numpad9, Numpad0,
        NumpadDecimal, IntlBackslash,
    ];
    #[rustfmt::skip]
    const MODIFIERS: [KeyCode; 8] = [
        ControlLeft, ShiftLeft, AltLeft, MetaLeft, ControlRight, ShiftRight, AltRight, MetaRight,
    ];
    let row: (UIKeyboardHIDUsage, &[KeyCode]) = match usage {
        0x04..=0x1D => (UIKeyboardHIDUsage::KeyboardA, &LETTERS),
        0x1E..=0x46 => (UIKeyboardHIDUsage::Keyboard1, &FROM_ONE),
        0x49..=0x64 => (UIKeyboardHIDUsage::KeyboardInsert, &FROM_INSERT),
        0x67 => return Some(NumpadEqual),
        0xE0..=0xE7 => (UIKeyboardHIDUsage::KeyboardLeftControl, &MODIFIERS),
        _ => return None,
    };
    let (first, keys) = row;
    keys.get(usize::try_from(usage - first.0 as isize).ok()?).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pressed(usage: UIKeyboardHIDUsage, typed: (&str, &str), modifiers: ModifiersState) -> Pressed {
        Pressed {
            usage: usage.0 as isize,
            characters: typed.0.to_owned(),
            plain: typed.1.to_owned(),
            modifiers,
        }
    }

    #[test]
    fn each_row_s_ends_are_the_keys_uikit_names() {
        use UIKeyboardHIDUsage as Usage;
        for (usage, key) in [
            (Usage::KeyboardA, KeyCode::KeyA),
            (Usage::KeyboardZ, KeyCode::KeyZ),
            (Usage::Keyboard1, KeyCode::Digit1),
            (Usage::Keyboard0, KeyCode::Digit0),
            (Usage::KeyboardSpacebar, KeyCode::Space),
            (Usage::KeyboardSlash, KeyCode::Slash),
            (Usage::KeyboardF12, KeyCode::F12),
            (Usage::KeyboardInsert, KeyCode::Insert),
            (Usage::KeyboardDeleteForward, KeyCode::Delete),
            (Usage::KeyboardUpArrow, KeyCode::ArrowUp),
            (Usage::KeypadEnter, KeyCode::NumpadEnter),
            (Usage::Keypad0, KeyCode::Numpad0),
            (Usage::KeyboardNonUSBackslash, KeyCode::IntlBackslash),
            (Usage::KeypadEqualSign, KeyCode::NumpadEqual),
            (Usage::KeyboardLeftControl, KeyCode::ControlLeft),
            (Usage::KeyboardRightGUI, KeyCode::MetaRight),
        ] {
            assert_eq!(code(usage.0 as isize), Some(key));
        }
        assert_eq!(code(Usage::KeyboardErrorRollOver.0 as isize), None);
    }

    #[test]
    fn a_key_is_what_it_types_and_a_shortcut_is_the_key_itself() {
        let none = ModifiersState::empty();
        let question = pressed(UIKeyboardHIDUsage::KeyboardSlash, ("?", "/"), ModifiersState::SHIFT);
        let event = question.event(ElementState::Pressed);
        assert_eq!(event.logical_key, Key::Character("?".into()));
        assert_eq!(event.text.as_deref(), Some("?"));
        assert!(question.event(ElementState::Released).text.is_none());

        let control = ModifiersState::CONTROL;
        let redo = pressed(UIKeyboardHIDUsage::KeyboardZ, ("\u{1a}", "z"), control | ModifiersState::SHIFT);
        let event = redo.event(ElementState::Pressed);
        assert_eq!(event.logical_key, Key::Character("Z".into()));
        assert_eq!(event.text, None, "a shortcut types nothing");

        let up = pressed(UIKeyboardHIDUsage::KeyboardUpArrow, ("UIKeyInputUpArrow", "UIKeyInputUpArrow"), none);
        let event = up.event(ElementState::Pressed);
        assert_eq!(event.logical_key, Key::Named(NamedKey::ArrowUp));
        assert_eq!(event.text, None);
    }

    #[test]
    fn an_open_field_types_its_text_and_leaves_the_rest() {
        let none = ModifiersState::empty();
        let a = pressed(UIKeyboardHIDUsage::KeyboardA, ("a", "a"), none);
        assert!(a.typed());
        assert!(!Pressed { modifiers: ModifiersState::META, ..a }.typed());
        for (usage, typed) in [
            (UIKeyboardHIDUsage::KeyboardReturnOrEnter, true),
            (UIKeyboardHIDUsage::KeyboardDeleteOrBackspace, true),
            (UIKeyboardHIDUsage::KeyboardSpacebar, true),
            (UIKeyboardHIDUsage::KeyboardEscape, false),
            (UIKeyboardHIDUsage::KeyboardLeftArrow, false),
            (UIKeyboardHIDUsage::KeyboardDeleteForward, false),
        ] {
            assert_eq!(pressed(usage, ("", ""), none).typed(), typed, "{usage:?}");
        }
    }
}
