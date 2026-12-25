// SPDX-License-Identifier: GPL-3.0-only
//! Keyboard translation. Key codes are Android's `KeyEvent.KEYCODE_*`.
use std::collections::BTreeSet;

pub mod code {
    pub const BACK: i32 = 4;
    pub const DIGIT_2: i32 = 9;
    pub const DIGIT_3: i32 = 10;
    pub const DIGIT_8: i32 = 15;
    pub const STAR: i32 = 17;
    pub const POUND: i32 = 18;
    pub const DPAD_UP: i32 = 19;
    pub const DPAD_DOWN: i32 = 20;
    pub const DPAD_LEFT: i32 = 21;
    pub const DPAD_RIGHT: i32 = 22;
    pub const VOLUME_UP: i32 = 24;
    pub const VOLUME_DOWN: i32 = 25;
    pub const ALT_LEFT: i32 = 57;
    pub const ALT_RIGHT: i32 = 58;
    pub const SHIFT_LEFT: i32 = 59;
    pub const SHIFT_RIGHT: i32 = 60;
    pub const TAB: i32 = 61;
    pub const ENTER: i32 = 66;
    pub const DEL: i32 = 67;
    pub const EQUALS: i32 = 70;
    pub const AT: i32 = 77;
    pub const PLUS: i32 = 81;
    pub const PAGE_UP: i32 = 92;
    pub const PAGE_DOWN: i32 = 93;
    pub const ESCAPE: i32 = 111;
    pub const FORWARD_DEL: i32 = 112;
    pub const CTRL_LEFT: i32 = 113;
    pub const CTRL_RIGHT: i32 = 114;
    pub const META_LEFT: i32 = 117;
    pub const META_RIGHT: i32 = 118;
    pub const MOVE_HOME: i32 = 122;
    pub const MOVE_END: i32 = 123;
}
use code::*;

pub const META_SHIFT: i32 = 0x1;
pub const META_ALT: i32 = 0x2;
pub const META_ALT_RIGHT: i32 = 0x20;
pub const META_CTRL: i32 = 0x1000;
pub const META_META: i32 = 0x10000;

#[derive(Clone, Debug, PartialEq)]
pub enum KeyAction {
    Key {
        scan: i32,
        code: i32,
        down: bool,
    },
    /// Committed text; the X server maps it to key symbols.
    Text(String),
}

fn key(code: i32, down: bool) -> KeyAction {
    KeyAction::Key {
        scan: 0,
        code,
        down,
    }
}

/// Fields of an Android `KeyEvent` that matter.
#[derive(Clone, Copy, Debug, Default)]
pub struct KeyInput {
    pub code: i32,
    pub scan: i32,
    pub down: bool,
    pub meta: i32,
    pub repeat: i32,
    /// `getUnicodeChar()`, 0 when the key produces no character.
    pub unicode: u32,
    /// A real device rather than the on-screen keyboard.
    pub hardware: bool,
}

#[derive(Debug, PartialEq)]
pub enum KeyResult {
    Send(Vec<KeyAction>),
    /// Let Android handle it: navigation, volume and media keys.
    System,
}

/// Tracks pressed keys so that releases always match their presses.
#[derive(Default)]
pub struct Keyboard {
    text_keys: BTreeSet<i32>,
    pressed: BTreeSet<i32>,
}

impl Keyboard {
    pub fn handle(&mut self, e: KeyInput) -> KeyResult {
        // Media keys, 79 = headset hook, 85..=91 and 126/127.
        if matches!(
            e.code,
            BACK | VOLUME_UP | VOLUME_DOWN | 79 | 85..=91 | 126 | 127
        ) {
            return KeyResult::System;
        }
        let mut out = vec![];
        if e.hardware {
            self.release_stuck(e.meta, &mut out);
        }
        let alt_gr = e.meta & META_ALT_RIGHT != 0 && e.unicode != 0;
        let plain = e.meta & (META_ALT | META_CTRL | META_META) == 0 || alt_gr;
        // Bit 31 marks a dead key (COMBINING_ACCENT); those are not characters yet.
        let character = if e.code == ENTER || e.unicode & 0x8000_0000 != 0 {
            None
        } else {
            char::from_u32(e.unicode).filter(|c| *c != '\0' && !c.is_control())
        };
        if e.down && plain {
            if let Some(c) = character {
                self.text_keys.insert(e.code);
                if alt_gr {
                    out.push(key(ALT_RIGHT, false));
                }
                out.push(KeyAction::Text(c.to_string()));
                if alt_gr {
                    out.push(key(ALT_RIGHT, true));
                }
                return KeyResult::Send(out);
            }
        }
        if !e.down && self.text_keys.remove(&e.code) {
            return KeyResult::Send(out);
        }
        // Keys that exist on phones but not on a PC keyboard.
        for (code, character, base) in [
            (AT, '@', DIGIT_2),
            (POUND, '#', DIGIT_3),
            (STAR, '*', DIGIT_8),
            (PLUS, '+', EQUALS),
        ] {
            if e.code == code && e.unicode == character as u32 {
                if e.down {
                    out.extend([key(SHIFT_LEFT, true), key(base, true)]);
                } else {
                    out.extend([key(base, false), key(SHIFT_LEFT, false)]);
                }
                return KeyResult::Send(out);
            }
        }
        if e.down {
            // The X server repeats keys on its own.
            if !self.pressed.insert(e.code) && e.repeat > 0 {
                return KeyResult::Send(out);
            }
        } else {
            self.pressed.remove(&e.code);
        }
        let scan = if plain { 0 } else { e.scan };
        out.push(KeyAction::Key {
            scan,
            code: e.code,
            down: e.down,
        });
        KeyResult::Send(out)
    }

    /// Releases modifiers whose key-up went to another window.
    fn release_stuck(&mut self, meta: i32, out: &mut Vec<KeyAction>) {
        for (mask, codes) in [
            (META_SHIFT, [SHIFT_LEFT, SHIFT_RIGHT]),
            (META_CTRL, [CTRL_LEFT, CTRL_RIGHT]),
            (META_ALT, [ALT_LEFT, ALT_RIGHT]),
            (META_META, [META_LEFT, META_RIGHT]),
        ] {
            if meta & mask == 0 {
                out.extend(
                    codes
                        .into_iter()
                        .filter(|c| self.pressed.remove(c))
                        .map(|c| key(c, false)),
                );
            }
        }
    }

    /// Lets go of everything, e.g. when the desktop loses focus.
    pub fn release_all(&mut self) -> Vec<KeyAction> {
        self.text_keys.clear();
        std::mem::take(&mut self.pressed)
            .into_iter()
            .map(|c| key(c, false))
            .collect()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExtraKey {
    Code(&'static str, i32),
    Text(&'static str),
    Modifier(&'static str, usize),
}

impl ExtraKey {
    pub fn label(self) -> &'static str {
        match self {
            Self::Code(l, _) | Self::Text(l) | Self::Modifier(l, _) => l,
        }
    }
}

const CTRL: usize = 0;
const ALT: usize = 1;
const MODIFIER_CODES: [i32; 2] = [CTRL_LEFT, ALT_LEFT];

/// Row of keys a phone keyboard lacks.
pub const EXTRA_KEYS: &[ExtraKey] = &[
    ExtraKey::Code("ESC", ESCAPE),
    ExtraKey::Code("TAB", TAB),
    ExtraKey::Modifier("CTRL", CTRL),
    ExtraKey::Modifier("ALT", ALT),
    ExtraKey::Code("←", DPAD_LEFT),
    ExtraKey::Code("↓", DPAD_DOWN),
    ExtraKey::Code("↑", DPAD_UP),
    ExtraKey::Code("→", DPAD_RIGHT),
    ExtraKey::Code("HOME", MOVE_HOME),
    ExtraKey::Code("END", MOVE_END),
    ExtraKey::Code("PGUP", PAGE_UP),
    ExtraKey::Code("PGDN", PAGE_DOWN),
    ExtraKey::Text("-"),
    ExtraKey::Text("/"),
    ExtraKey::Text("|"),
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sticky {
    #[default]
    Off,
    /// Held for the next key only.
    Once,
    Locked,
}

/// Sticky Ctrl and Alt: one tap holds for the next key, a second locks, a third releases.
#[derive(Default)]
pub struct ExtraKeys {
    state: [Sticky; 2],
}

impl ExtraKeys {
    pub fn sticky(&self, modifier: usize) -> Sticky {
        self.state[modifier]
    }

    pub fn press(&mut self, k: ExtraKey) -> Vec<KeyAction> {
        match k {
            ExtraKey::Code(_, code) => vec![key(code, true)],
            ExtraKey::Text(text) => {
                let mut out = vec![KeyAction::Text(text.into())];
                out.extend(self.typed());
                out
            }
            ExtraKey::Modifier(_, m) => match self.state[m] {
                Sticky::Off => {
                    self.state[m] = Sticky::Once;
                    vec![key(MODIFIER_CODES[m], true)]
                }
                Sticky::Once => {
                    self.state[m] = Sticky::Locked;
                    vec![]
                }
                Sticky::Locked => {
                    self.state[m] = Sticky::Off;
                    vec![key(MODIFIER_CODES[m], false)]
                }
            },
        }
    }

    pub fn release(&mut self, k: ExtraKey) -> Vec<KeyAction> {
        let ExtraKey::Code(_, code) = k else {
            return vec![];
        };
        let mut out = vec![key(code, false)];
        out.extend(self.typed());
        out
    }

    /// The user typed something; one-shot modifiers have done their job.
    pub fn typed(&mut self) -> Vec<KeyAction> {
        self.drop_where(|s| s == Sticky::Once)
    }

    pub fn release_all(&mut self) -> Vec<KeyAction> {
        self.drop_where(|s| s != Sticky::Off)
    }

    fn drop_where(&mut self, which: impl Fn(Sticky) -> bool) -> Vec<KeyAction> {
        let mut out = vec![];
        for (state, code) in self.state.iter_mut().zip(MODIFIER_CODES) {
            if which(*state) {
                *state = Sticky::Off;
                out.push(key(code, false));
            }
        }
        out
    }

    /// Text from the on-screen keyboard. With Ctrl or Alt held it must arrive as real key
    /// presses, otherwise shortcuts such as Ctrl+C would insert a letter.
    pub fn commit(&mut self, text: &str) -> Vec<KeyAction> {
        let mut out = vec![];
        if self.state.iter().all(|s| *s == Sticky::Off) {
            for (i, part) in text.split('\n').enumerate() {
                if i > 0 {
                    out.extend([key(ENTER, true), key(ENTER, false)]);
                }
                if !part.is_empty() {
                    out.push(KeyAction::Text(part.to_owned()));
                }
            }
            return out;
        }
        for c in text.chars() {
            match key_for(c) {
                Some((code, shift)) => {
                    if shift {
                        out.push(key(SHIFT_LEFT, true));
                    }
                    out.extend([key(code, true), key(code, false)]);
                    if shift {
                        out.push(key(SHIFT_LEFT, false));
                    }
                }
                None => out.push(KeyAction::Text(c.to_string())),
            }
        }
        out.extend(self.typed());
        out
    }
}

/// Android key code (and Shift) that types `c` on a US keyboard.
pub fn key_for(c: char) -> Option<(i32, bool)> {
    Some(match c {
        'a'..='z' => (29 + (c as i32 - 'a' as i32), false),
        'A'..='Z' => (29 + (c as i32 - 'A' as i32), true),
        '0'..='9' => (7 + (c as i32 - '0' as i32), false),
        ' ' => (62, false),
        '\n' => (ENTER, false),
        '\t' => (TAB, false),
        ',' => (55, false),
        '.' => (56, false),
        '`' => (68, false),
        '-' => (69, false),
        '=' => (EQUALS, false),
        '[' => (71, false),
        ']' => (72, false),
        '\\' => (73, false),
        ';' => (74, false),
        '\'' => (75, false),
        '/' => (76, false),
        '+' => (EQUALS, true),
        '_' => (69, true),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(k: &mut Keyboard, e: KeyInput) -> Vec<KeyAction> {
        match k.handle(e) {
            KeyResult::Send(a) => a,
            KeyResult::System => panic!("went to the system"),
        }
    }

    #[test]
    fn characters_are_sent_as_text_and_not_released_twice() {
        let mut k = Keyboard::default();
        let a = KeyInput {
            code: 29,
            unicode: 'ä' as u32,
            down: true,
            ..Default::default()
        };
        assert_eq!(press(&mut k, a), [KeyAction::Text("ä".into())]);
        assert_eq!(press(&mut k, KeyInput { down: false, ..a }), []);
        assert_eq!(
            k.handle(KeyInput {
                code: BACK,
                down: true,
                ..Default::default()
            }),
            KeyResult::System
        );
    }

    #[test]
    fn shortcuts_are_sent_as_keys_and_repeats_dropped() {
        let mut k = Keyboard::default();
        let c = KeyInput {
            code: 31,
            scan: 46,
            unicode: 0,
            meta: META_CTRL,
            down: true,
            hardware: true,
            ..Default::default()
        };
        assert_eq!(
            press(&mut k, c),
            [KeyAction::Key {
                scan: 46,
                code: 31,
                down: true
            }]
        );
        assert_eq!(press(&mut k, KeyInput { repeat: 1, ..c }), []);
        assert_eq!(
            press(&mut k, KeyInput { down: false, ..c }),
            [KeyAction::Key {
                scan: 46,
                code: 31,
                down: false
            }]
        );
    }

    #[test]
    fn stuck_modifiers_are_released() {
        let mut k = Keyboard::default();
        press(
            &mut k,
            KeyInput {
                code: CTRL_LEFT,
                meta: META_CTRL,
                down: true,
                hardware: true,
                ..Default::default()
            },
        );
        let out = press(
            &mut k,
            KeyInput {
                code: 29,
                unicode: 'a' as u32,
                down: true,
                hardware: true,
                ..Default::default()
            },
        );
        assert_eq!(out, [key(CTRL_LEFT, false), KeyAction::Text("a".into())]);
        press(
            &mut k,
            KeyInput {
                code: ESCAPE,
                down: true,
                ..Default::default()
            },
        );
        assert_eq!(k.release_all(), [key(ESCAPE, false)]);
    }

    #[test]
    fn sticky_modifier_cycle() {
        let mut x = ExtraKeys::default();
        let ctrl = ExtraKey::Modifier("CTRL", CTRL);
        assert_eq!(x.press(ctrl), [key(CTRL_LEFT, true)]);
        assert_eq!(
            x.commit("c"),
            [key(31, true), key(31, false), key(CTRL_LEFT, false)]
        );
        assert_eq!(x.sticky(CTRL), Sticky::Off);
        x.press(ctrl);
        assert!(x.press(ctrl).is_empty());
        assert_eq!(x.sticky(CTRL), Sticky::Locked);
        assert_eq!(x.commit("c"), [key(31, true), key(31, false)]);
        assert_eq!(x.release_all(), [key(CTRL_LEFT, false)]);
        assert_eq!(
            x.commit("hi\nyou"),
            [
                KeyAction::Text("hi".into()),
                key(ENTER, true),
                key(ENTER, false),
                KeyAction::Text("you".into())
            ]
        );
    }

    #[test]
    fn extra_key_table_matches_key_codes() {
        let mut x = ExtraKeys::default();
        for k in EXTRA_KEYS {
            assert!(!k.label().is_empty());
            x.press(*k);
            x.release(*k);
        }
        assert_eq!(key_for('A'), Some((29, true)));
        assert_eq!(key_for('9'), Some((16, false)));
    }
}
