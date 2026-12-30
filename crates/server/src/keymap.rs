//! `bratan_proto` input → libghostty-vt key/mouse types.
use libghostty_vt::key::{self, Key};
use bratan_proto::{KeyAction, KeyCode, KeyEvent, Mods};

/// libghostty does not expose ConPTY's DEC private mode 9001. Track it
/// across output chunks, separately from the active screen's Kitty flags.
#[derive(Clone, Copy, Default)]
pub(crate) struct InputMode {
    records: bool,
    modify_other_keys_2: bool,
}

impl vte::Perform for InputMode {
    fn csi_dispatch(
        &mut self,
        params: &vte::Params,
        intermediates: &[u8],
        ignore: bool,
        action: char,
    ) {
        if ignore {
            return;
        }
        if intermediates == b"?"
            && matches!(action, 'h' | 'l')
            && params.iter().any(|p| p == [9001])
        {
            self.records = action == 'h';
        }
        if intermediates == b">" && action == 'm' {
            let mut args = params.iter();
            match args.next() {
                Some([4]) => self.modify_other_keys_2 = args.next() == Some(&[2][..]),
                Some([0]) | None => self.modify_other_keys_2 = false,
                _ => {}
            }
        }
    }

    fn esc_dispatch(&mut self, intermediates: &[u8], ignore: bool, byte: u8) {
        // RIS resets application modes, but the ConPTY transport survives.
        if !ignore && intermediates.is_empty() && byte == b'c' {
            self.modify_other_keys_2 = false;
        }
    }
}

impl InputMode {
    /// None delegates to libghostty, including Kitty and synthetic events.
    pub fn encode(&self, term: &libghostty_vt::Terminal<'_, '_>, e: &KeyEvent) -> Option<Vec<u8>> {
        use std::io::Write;
        if e.composing || !term.kitty_keyboard_flags().ok()?.is_empty() {
            return None;
        }
        if !self.records {
            // Older conhost drops xterm's modified Enter. Preserve Enter
            // unless the application explicitly requested modifyOtherKeys 2.
            return (matches!(e.code, KeyCode::Enter | KeyCode::NumpadEnter)
                && e.mods.0 & !(Mods::CAPS | Mods::NUM) == Mods::SHIFT
                && e.action != KeyAction::Release
                && !self.modify_other_keys_2)
                .then(|| vec![b'\r'; repeat_count(e)]);
        }
        let r = e.win32.as_ref()?;
        let down = u8::from(e.action != KeyAction::Release);
        let mut bytes = Vec::with_capacity(32);
        // ConPTY expects one KEY_EVENT_RECORD per UTF-16 unit, including
        // a zero unit for non-text keys such as arrows and modifiers.
        let units = if r.units.is_empty() {
            &[0][..]
        } else {
            &r.units
        };
        for unit in units {
            write!(
                bytes,
                "\x1b[{};{};{};{};{};{}_",
                r.vk,
                r.scan,
                unit,
                down,
                r.control_state,
                repeat_count(e)
            )
            .unwrap();
        }
        Some(bytes)
    }
}

fn repeat_count(e: &KeyEvent) -> usize {
    if e.action == KeyAction::Release || e.composing {
        return 1;
    }
    e.win32
        .as_ref()
        .map_or(1, |r| usize::from(r.repeat_count.max(1)))
}

/// Encode a Windows key message using the current VT or Kitty options.
pub fn encode_vt_key(
    keys: &mut key::Encoder<'_>,
    ev: &mut key::Event<'_>,
    e: &KeyEvent,
) -> Option<Vec<u8>> {
    to_ghostty_key(e, ev);
    let mut out = Vec::new();
    keys.encode_to_vec(ev, &mut out).ok()?;
    let count = repeat_count(e);
    if count > 1 {
        // Kitty can report distinct press and repeat events. Encode each kind
        // once and send the whole message in one PTY write.
        if e.action == KeyAction::Repeat {
            return Some(out.repeat(count));
        }
        let mut repeat = Vec::new();
        keys.encode_to_vec(ev.set_action(key::Action::Repeat), &mut repeat)
            .ok()?;
        out.reserve(repeat.len() * (count - 1));
        for _ in 1..count {
            out.extend_from_slice(&repeat);
        }
    }
    Some(out)
}

/// Fill `ev` (a reusable libghostty event) from `e`.
pub fn to_ghostty_key(e: &KeyEvent, ev: &mut key::Event<'_>) {
    ev.set_key(code(e.code))
        .set_mods(mods(e.mods))
        .set_action(match e.action {
            KeyAction::Press => key::Action::Press,
            KeyAction::Repeat => key::Action::Repeat,
            KeyAction::Release => key::Action::Release,
        })
        .set_composing(e.composing)
        // Always set: `ev` is reused, and '\0' means none.
        .set_unshifted_codepoint(e.unshifted.unwrap_or('\0'))
        // Control characters must not be passed as text; the encoder derives them from key + mods.
        .set_utf8(
            e.text
                .as_deref()
                .filter(|t| !t.chars().any(char::is_control)),
        );
}

pub fn mods(m: Mods) -> key::Mods {
    let mut out = key::Mods::empty();
    for (bit, flag) in [
        (Mods::SHIFT, key::Mods::SHIFT),
        (Mods::CTRL, key::Mods::CTRL),
        (Mods::ALT, key::Mods::ALT),
        (Mods::SUPER, key::Mods::SUPER),
        (Mods::CAPS, key::Mods::CAPS_LOCK),
        (Mods::NUM, key::Mods::NUM_LOCK),
    ] {
        if m.has(bit) {
            out |= flag;
        }
    }
    out
}

pub fn code(c: KeyCode) -> Key {
    use KeyCode as K;
    match c {
        K::KeyA => Key::A,
        K::KeyB => Key::B,
        K::KeyC => Key::C,
        K::KeyD => Key::D,
        K::KeyE => Key::E,
        K::KeyF => Key::F,
        K::KeyG => Key::G,
        K::KeyH => Key::H,
        K::KeyI => Key::I,
        K::KeyJ => Key::J,
        K::KeyK => Key::K,
        K::KeyL => Key::L,
        K::KeyM => Key::M,
        K::KeyN => Key::N,
        K::KeyO => Key::O,
        K::KeyP => Key::P,
        K::KeyQ => Key::Q,
        K::KeyR => Key::R,
        K::KeyS => Key::S,
        K::KeyT => Key::T,
        K::KeyU => Key::U,
        K::KeyV => Key::V,
        K::KeyW => Key::W,
        K::KeyX => Key::X,
        K::KeyY => Key::Y,
        K::KeyZ => Key::Z,
        K::Digit0 => Key::Digit0,
        K::Digit1 => Key::Digit1,
        K::Digit2 => Key::Digit2,
        K::Digit3 => Key::Digit3,
        K::Digit4 => Key::Digit4,
        K::Digit5 => Key::Digit5,
        K::Digit6 => Key::Digit6,
        K::Digit7 => Key::Digit7,
        K::Digit8 => Key::Digit8,
        K::Digit9 => Key::Digit9,
        K::Enter => Key::Enter,
        K::Escape => Key::Escape,
        K::Backspace => Key::Backspace,
        K::Tab => Key::Tab,
        K::Space => Key::Space,
        K::ArrowUp => Key::ArrowUp,
        K::ArrowDown => Key::ArrowDown,
        K::ArrowLeft => Key::ArrowLeft,
        K::ArrowRight => Key::ArrowRight,
        K::Home => Key::Home,
        K::End => Key::End,
        K::PageUp => Key::PageUp,
        K::PageDown => Key::PageDown,
        K::Insert => Key::Insert,
        K::Delete => Key::Delete,
        K::F1 => Key::F1,
        K::F2 => Key::F2,
        K::F3 => Key::F3,
        K::F4 => Key::F4,
        K::F5 => Key::F5,
        K::F6 => Key::F6,
        K::F7 => Key::F7,
        K::F8 => Key::F8,
        K::F9 => Key::F9,
        K::F10 => Key::F10,
        K::F11 => Key::F11,
        K::F12 => Key::F12,
        K::F13 => Key::F13,
        K::F14 => Key::F14,
        K::F15 => Key::F15,
        K::F16 => Key::F16,
        K::F17 => Key::F17,
        K::F18 => Key::F18,
        K::F19 => Key::F19,
        K::F20 => Key::F20,
        K::F21 => Key::F21,
        K::F22 => Key::F22,
        K::F23 => Key::F23,
        K::F24 => Key::F24,
        K::Numpad0 => Key::Numpad0,
        K::Numpad1 => Key::Numpad1,
        K::Numpad2 => Key::Numpad2,
        K::Numpad3 => Key::Numpad3,
        K::Numpad4 => Key::Numpad4,
        K::Numpad5 => Key::Numpad5,
        K::Numpad6 => Key::Numpad6,
        K::Numpad7 => Key::Numpad7,
        K::Numpad8 => Key::Numpad8,
        K::Numpad9 => Key::Numpad9,
        K::NumpadEnter => Key::NumpadEnter,
        K::NumpadAdd => Key::NumpadAdd,
        K::NumpadSubtract => Key::NumpadSubtract,
        K::NumpadMultiply => Key::NumpadMultiply,
        K::NumpadDivide => Key::NumpadDivide,
        K::NumpadDecimal => Key::NumpadDecimal,
        K::Minus => Key::Minus,
        K::Equal => Key::Equal,
        K::BracketLeft => Key::BracketLeft,
        K::BracketRight => Key::BracketRight,
        K::Backslash => Key::Backslash,
        K::Semicolon => Key::Semicolon,
        K::Quote => Key::Quote,
        K::Backquote => Key::Backquote,
        K::Comma => Key::Comma,
        K::Period => Key::Period,
        K::Slash => Key::Slash,
        K::IntlBackslash => Key::IntlBackslash,
        K::ShiftLeft => Key::ShiftLeft,
        K::ShiftRight => Key::ShiftRight,
        K::ControlLeft => Key::ControlLeft,
        K::ControlRight => Key::ControlRight,
        K::AltLeft => Key::AltLeft,
        K::AltRight => Key::AltRight,
        K::MetaLeft => Key::MetaLeft,
        K::MetaRight => Key::MetaRight,
        K::CapsLock => Key::CapsLock,
        K::NumLock => Key::NumLock,
        K::ContextMenu => Key::ContextMenu,
        K::Unidentified => Key::Unidentified,
    }
}

#[test]
fn win32_records_carry_the_count_once_and_release_once() {
    let t = libghostty_vt::Terminal::new(80, 24).unwrap();
    let mut mode = InputMode::default();
    vte::Parser::new().advance(&mut mode, b"\x1b[?9001h");
    for (code, vk, scan, unit, state) in [
        (KeyCode::KeyA, 65, 30, 97, 0),
        (KeyCode::ArrowUp, 38, 72, 0, 256),
    ] {
        for count in [1, 4] {
            let mut e = KeyEvent {
                code,
                mods: Mods(0),
                text: (unit != 0).then(|| "a".into()),
                action: KeyAction::Press,
                composing: false,
                unshifted: (unit != 0).then_some('a'),
                win32: Some(bratan_proto::Win32Key {
                    vk,
                    scan,
                    control_state: state,
                    repeat_count: count,
                    units: if unit == 0 { vec![] } else { vec![unit] },
                }),
            };
            for action in [KeyAction::Press, KeyAction::Repeat, KeyAction::Release] {
                e.action = action;
                let down = u8::from(action != KeyAction::Release);
                let n = if down == 1 { count } else { 1 };
                assert_eq!(
                    mode.encode(&t, &e).unwrap(),
                    format!("\x1b[{vk};{scan};{unit};{down};{state};{n}_").as_bytes()
                );
            }
        }
    }
}

#[test]
fn negotiated_keyboard_mode() {
    let mut t = libghostty_vt::Terminal::new(80, 24).unwrap();
    let mut mode = InputMode::default();
    let mut parser: vte::Parser = Default::default();
    let mut e = KeyEvent {
        code: KeyCode::Enter,
        mods: Mods(Mods::SHIFT),
        text: None,
        action: KeyAction::Press,
        composing: false,
        unshifted: None,
        win32: Some(bratan_proto::Win32Key {
            vk: 13,
            scan: 28,
            control_state: 16,
            repeat_count: 1,
            units: vec![13],
        }),
    };
    assert_eq!(mode.encode(&t, &e).unwrap(), b"\r");
    parser.advance(&mut mode, b"\x1b[>4;2m");
    assert_eq!(mode.encode(&t, &e), None);
    parser.advance(&mut mode, b"\x1b[?25;90");
    parser.advance(&mut mode, b"01h");
    assert_eq!(mode.encode(&t, &e).unwrap(), b"\x1b[13;28;13;1;16;1_");
    t.vt_write(b"\x1b[>1u");
    assert_eq!(mode.encode(&t, &e), None);
    t.vt_write(b"\x1b[<u");
    e.action = KeyAction::Release;
    assert_eq!(mode.encode(&t, &e).unwrap(), b"\x1b[13;28;13;0;16;1_");
    e.action = KeyAction::Repeat;
    e.win32.as_mut().unwrap().repeat_count = 3;
    assert_eq!(mode.encode(&t, &e).unwrap(), b"\x1b[13;28;13;1;16;3_");
    parser.advance(&mut mode, b"\x1b[?9001l\x1b[>4;0m");
    assert_eq!(mode.encode(&t, &e).unwrap(), b"\r\r\r");
}
