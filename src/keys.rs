//! Shortcuts on keyboard layouts that do not type them.
//!
//! The window matches a shortcut against the character a key types, which is
//! right for every Latin layout, where C is wherever the reader's own C is.
//! A Cyrillic or Greek layout types no C at all, though, and some Latin ones
//! type their digits only with Shift. Other applications then go by the place
//! of the key on a US keyboard, which is also where such keyboards print
//! their Latin letters, and winit tells it apart from what the key types.

use icu_properties::props::{GeneralCategory, Script};
use icu_properties::{CodePointMapData, CodePointMapDataBorrowed};
use slint::winit_030::winit;
use winit::event::KeyEvent;
use winit::keyboard::{Key, KeyCode, ModifiersState, PhysicalKey};
use winit::platform::modifier_supplement::KeyEventExtModifierSupplement;

const SCRIPT: CodePointMapDataBorrowed<'static, Script> = CodePointMapData::<Script>::new();
const CATEGORY: CodePointMapDataBorrowed<'static, GeneralCategory> =
    CodePointMapData::<GeneralCategory>::new();

/// Whether the modifier of the shortcuts is held: Cmd on macOS and Ctrl
/// elsewhere.
pub(crate) fn command_held(modifiers: ModifiersState) -> bool {
    if cfg!(target_os = "macos") { modifiers.super_key() } else { modifiers.control_key() }
}

/// The press of the key a shortcut is matched against, where that is not the
/// one `event` would be taken for. `command` is whether [`command_held`], and
/// `typing` whether the cursor is in a text field, which wants every key as
/// it is typed but for the shortcuts with that modifier. Releases are left as
/// they are, since nothing in the window waits for one.
pub(crate) fn shortcut_press(
    event: &KeyEvent,
    command: bool,
    typing: bool,
) -> Option<slint::platform::WindowEvent> {
    if !event.state.is_pressed() || (typing && !command) {
        return None;
    }
    let bare = event.key_without_modifiers();
    let text = shortcut_key(&event.logical_key, &bare, event.physical_key, command)?.into();
    Some(if event.repeat {
        slint::platform::WindowEvent::KeyPressRepeated { text }
    } else {
        slint::platform::WindowEvent::KeyPressed { text }
    })
}

/// The letter or digit of the key at `physical` on a US keyboard, where the
/// layout keeps the reader from typing it: `typed` is what the key types with
/// the modifiers held, and `bare` what it types alone. `None` where the key
/// is to be taken as it is. The letter is always a small one, as the window
/// goes by whether Shift is held.
fn shortcut_key(
    typed: &Key,
    bare: &Key,
    physical: PhysicalKey,
    command: bool,
) -> Option<&'static str> {
    let (Key::Character(typed), Key::Character(bare), PhysicalKey::Code(code)) =
        (typed, bare, physical)
    else {
        return None;
    };
    let key = us_key(code)?;
    // The bare key tells the layout, since on a Latin one AltGr or Option can
    // type a Greek letter too. A symbol typed on such a layout may be one of
    // the shortcuts itself, as the slash is with Shift+L on an Arabic one.
    if bare.chars().all(is_foreign) && (command || !typed.is_ascii()) {
        return Some(key);
    }
    // The Hebrew layout has an apostrophe where a US keyboard has its W, and
    // no Latin one does: Dvorak's is on the Q key.
    if command && bare == "'" && code == KeyCode::KeyW {
        return Some(key);
    }
    // The top row of a French or Czech keyboard types a digit only with
    // Shift. A plus or minus on it is left to the zoom, which is on no other
    // key of the letters' block there, and Shift still reaches that digit.
    let digit = key.starts_with(|c: char| c.is_ascii_digit());
    let alone = typed.to_lowercase() == bare.as_str();
    (command && digit && alone && !is_shortcut_symbol(bare)).then_some(key)
}

/// Whether `text` is itself among the keys the window takes with Ctrl or Cmd
/// off the top row.
fn is_shortcut_symbol(text: &str) -> bool {
    matches!(text, "+" | "-" | "=") || text.starts_with(|c: char| c.is_ascii_digit())
}

/// Whether `c` is a letter, mark or digit of a script other than Latin. What
/// scripts share, such as the micro sign on many Latin layouts, is not.
fn is_foreign(c: char) -> bool {
    !c.is_ascii()
        && (CATEGORY.get(c) == GeneralCategory::DecimalNumber
            || !matches!(
                SCRIPT.get(c),
                Script::Latin | Script::Common | Script::Inherited | Script::Unknown
            ))
}

/// What the letter or digit key at `code` types on a US keyboard.
fn us_key(code: KeyCode) -> Option<&'static str> {
    Some(match code {
        KeyCode::KeyA => "a",
        KeyCode::KeyB => "b",
        KeyCode::KeyC => "c",
        KeyCode::KeyD => "d",
        KeyCode::KeyE => "e",
        KeyCode::KeyF => "f",
        KeyCode::KeyG => "g",
        KeyCode::KeyH => "h",
        KeyCode::KeyI => "i",
        KeyCode::KeyJ => "j",
        KeyCode::KeyK => "k",
        KeyCode::KeyL => "l",
        KeyCode::KeyM => "m",
        KeyCode::KeyN => "n",
        KeyCode::KeyO => "o",
        KeyCode::KeyP => "p",
        KeyCode::KeyQ => "q",
        KeyCode::KeyR => "r",
        KeyCode::KeyS => "s",
        KeyCode::KeyT => "t",
        KeyCode::KeyU => "u",
        KeyCode::KeyV => "v",
        KeyCode::KeyW => "w",
        KeyCode::KeyX => "x",
        KeyCode::KeyY => "y",
        KeyCode::KeyZ => "z",
        KeyCode::Digit0 => "0",
        KeyCode::Digit1 => "1",
        KeyCode::Digit2 => "2",
        KeyCode::Digit3 => "3",
        KeyCode::Digit4 => "4",
        KeyCode::Digit5 => "5",
        KeyCode::Digit6 => "6",
        KeyCode::Digit7 => "7",
        KeyCode::Digit8 => "8",
        KeyCode::Digit9 => "9",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The key taken for a shortcut when the key at `code` types `typed`, and
    /// `bare` with no modifiers held.
    fn key(typed: &str, bare: &str, code: KeyCode, command: bool) -> Option<&'static str> {
        let character = |text: &str| Key::Character(text.into());
        shortcut_key(&character(typed), &character(bare), PhysicalKey::Code(code), command)
    }

    #[test]
    fn a_non_latin_letter_becomes_the_latin_one_of_its_key() {
        // Russian, alone, with Shift or Caps Lock, and with Ctrl or Cmd.
        assert_eq!(key("с", "с", KeyCode::KeyC, false), Some("c"));
        assert_eq!(key("Т", "т", KeyCode::KeyN, false), Some("n"));
        assert_eq!(key("а", "а", KeyCode::KeyF, true), Some("f"));
        // Greek, Hebrew, and a Thai vowel sign, which is a mark.
        assert_eq!(key("ψ", "ψ", KeyCode::KeyC, true), Some("c"));
        assert_eq!(key("ב", "ב", KeyCode::KeyC, true), Some("c"));
        assert_eq!(key("\u{e34}", "\u{e34}", KeyCode::KeyB, false), Some("b"));
        // The Arabic key that types two letters at once.
        assert_eq!(key("لا", "لا", KeyCode::KeyB, false), Some("b"));
        // Persian digits, and the mark Shift types on a Persian letter key.
        assert_eq!(key("۲", "۲", KeyCode::Digit2, false), Some("2"));
        assert_eq!(key("\u{654}", "د", KeyCode::KeyN, false), Some("n"));
    }

    #[test]
    fn a_latin_layout_keeps_its_own_letters() {
        for command in [false, true] {
            assert_eq!(key("c", "c", KeyCode::KeyC, command), None);
            assert_eq!(key("C", "c", KeyCode::KeyC, command), None);
            // Dvorak types J on the C key, and a comma on the W key.
            assert_eq!(key("j", "j", KeyCode::KeyC, command), None);
            assert_eq!(key(",", ",", KeyCode::KeyW, command), None);
            // AZERTY types Z on the W key, and Turkish a letter of its own on
            // the I key.
            assert_eq!(key("z", "z", KeyCode::KeyW, command), None);
            assert_eq!(key("ı", "ı", KeyCode::KeyI, command), None);
            // AltGr or Option types the micro sign and Greek letters.
            assert_eq!(key("µ", "m", KeyCode::KeyM, command), None);
            assert_eq!(key("Ω", "q", KeyCode::KeyQ, command), None);
        }
    }

    #[test]
    fn the_hebrew_apostrophe_is_the_w_of_ctrl_w() {
        assert_eq!(key("'", "'", KeyCode::KeyW, true), Some("w"));
        assert_eq!(key("'", "'", KeyCode::KeyW, false), None);
        // Dvorak types its own on the Q key.
        assert_eq!(key("'", "'", KeyCode::KeyQ, true), None);
    }

    #[test]
    fn a_symbol_of_a_non_latin_layout_is_a_letter_only_with_command() {
        // Shift+L types the slash on an Arabic layout, and Shift+F a bracket.
        assert_eq!(key("/", "م", KeyCode::KeyL, false), None);
        assert_eq!(key("[", "ب", KeyCode::KeyF, true), Some("f"));
        // A letter on a key that has none on a US keyboard stays.
        assert_eq!(key("ж", "ж", KeyCode::Semicolon, true), None);
    }

    #[test]
    fn the_top_row_types_digits_with_command_held() {
        // AZERTY, and Czech, where the first key types the plus sign.
        assert_eq!(key("&", "&", KeyCode::Digit1, true), Some("1"));
        assert_eq!(key("é", "é", KeyCode::Digit2, true), Some("2"));
        assert_eq!(key("É", "é", KeyCode::Digit2, true), Some("2"));
        assert_eq!(key("à", "à", KeyCode::Digit0, true), Some("0"));
        assert_eq!(key("ě", "ě", KeyCode::Digit2, true), Some("2"));
        // The zoom's own symbols stay, as does what the layout already types
        // as a digit, and what Shift makes of one.
        assert_eq!(key("-", "-", KeyCode::Digit6, true), None);
        assert_eq!(key("+", "+", KeyCode::Digit1, true), None);
        assert_eq!(key("2", "é", KeyCode::Digit2, true), None);
        assert_eq!(key("1", "1", KeyCode::Digit1, true), None);
        assert_eq!(key("=", "0", KeyCode::Digit0, true), None);
        // Without Ctrl or Cmd the key is what it types.
        assert_eq!(key("&", "&", KeyCode::Digit1, false), None);
    }

    #[test]
    fn keys_that_type_no_character_are_left_alone() {
        let tab = Key::Named(winit::keyboard::NamedKey::Tab);
        assert_eq!(shortcut_key(&tab, &tab, PhysicalKey::Code(KeyCode::Tab), true), None);
    }

    #[test]
    fn command_is_the_modifier_of_the_platform() {
        let command =
            if cfg!(target_os = "macos") { ModifiersState::SUPER } else { ModifiersState::CONTROL };
        assert!(command_held(command | ModifiersState::SHIFT));
        assert!(!command_held(ModifiersState::ALT));
        assert!(!command_held(ModifiersState::empty()));
        // Ctrl is no more than Ctrl on macOS, nor Super elsewhere.
        assert!(!command_held((ModifiersState::SUPER | ModifiersState::CONTROL) - command));
    }
}
