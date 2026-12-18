//! What a remapped key turns into. Pure: no devices, so it can be tested.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use serde::Deserialize;

pub const EV_KEY: u16 = 0x01;
/// The scan code the keyboard sent with a key. It belongs to the original key, so it is dropped
/// along with a remapped one.
pub const EV_MSC: u16 = 0x04;
pub const MSC_SCAN: u16 = 0x04;
pub const EV_REL: u16 = 0x02;
pub const REL_WHEEL: u16 = 0x08;
/// The same turn in 120ths of a notch, for mice with a smooth wheel
pub const REL_WHEEL_HI_RES: u16 = 0x0b;

/// A scroll button held down scrolls again after this long, then at this pace
pub const SCROLL_REPEAT_DELAY: Duration = Duration::from_millis(400);
pub const SCROLL_REPEAT_EVERY: Duration = Duration::from_millis(60);
/// Most notches one press may turn the wheel, either way
const MAX_SCROLL: i32 = 10;

/// What a remapped key does. Codes are Linux key codes (`input-event-codes.h`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Action {
    /// Press these keys instead, in this order, and release them in reverse
    Keys { codes: Vec<u16> },
    /// Nothing for the desktop: the user's `wasld` is told, and runs a command as the user
    Signal,
    /// Nothing at all: the key or button is turned off
    Nothing,
    /// Turn the scroll wheel this many notches, up when positive. Held, it keeps scrolling.
    Scroll { amount: i32 },
}

/// The left mouse button is never remapped or turned off: there would be no way left to click.
const BTN_LEFT: u16 = 0x110;

/// Remaps of one device, by the code of the key or button that is remapped.
pub type Remaps = HashMap<u16, Action>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Out {
    Event { type_: u16, code: u16, value: i32 },
    Signal(u16),
}

/// Key codes the actions send: the virtual device must be able to send them.
pub fn output_codes(remaps: &Remaps) -> impl Iterator<Item = u16> + '_ {
    remaps.values().flat_map(|action| match action {
        Action::Keys { codes } => codes.as_slice(),
        Action::Signal | Action::Nothing | Action::Scroll { .. } => &[],
    }).copied()
}

/// Whether a button scrolls: the virtual device then needs a scroll wheel.
pub fn scrolls(remaps: &Remaps) -> bool {
    remaps.values().any(|action| matches!(action, Action::Scroll { .. }))
}

/// One turn of the wheel. The smooth one only reaches the desktop if the device has it.
fn wheel(amount: i32) -> [Out; 2] {
    [
        Out::Event { type_: EV_REL, code: REL_WHEEL, value: amount },
        Out::Event { type_: EV_REL, code: REL_WHEEL_HI_RES, value: amount * 120 },
    ]
}

/// What one event from the device becomes. Everything that is not remapped passes unchanged.
/// `value` of a key: 1 pressed, 0 released, 2 held (repeat).
pub fn translate(remaps: &Remaps, type_: u16, code: u16, value: i32) -> Vec<Out> {
    let key = |code, value| Out::Event { type_: EV_KEY, code, value };
    match (type_, remaps.get(&code)) {
        (EV_KEY, Some(Action::Keys { codes })) => match value {
            1 => codes.iter().map(|&c| key(c, 1)).collect(),
            0 => codes.iter().rev().map(|&c| key(c, 0)).collect(),
            // Holding Ctrl+C repeats the C, with Ctrl still down
            _ => codes.last().map(|&c| key(c, value)).into_iter().collect(),
        },
        (EV_KEY, Some(Action::Nothing)) => Vec::new(),
        // Held, it scrolls on through `HeldScrolls`
        (EV_KEY, Some(Action::Scroll { amount })) => {
            if value == 1 {
                wheel(*amount).to_vec()
            } else {
                Vec::new()
            }
        }
        (EV_KEY, Some(Action::Signal)) => {
            if value == 1 {
                vec![Out::Signal(code)]
            } else {
                Vec::new()
            }
        }
        _ => vec![Out::Event { type_, code, value }],
    }
}

/// One frame: the events up to a `SYN_REPORT`. The scan code of a remapped key goes with it.
pub fn translate_frame(remaps: &Remaps, frame: &[(u16, u16, i32)]) -> Vec<Out> {
    let remapped = frame.iter().any(|&(t, c, _)| t == EV_KEY && remaps.contains_key(&c));
    frame
        .iter()
        .filter(|&&(t, c, _)| !(remapped && t == EV_MSC && c == MSC_SCAN))
        .flat_map(|&(t, c, v)| translate(remaps, t, c, v))
        .collect()
}

/// Parse remaps as `wasld` sends them: `{"58": {"type": "keys", "codes": [29, 46]}}`.
pub fn parse(json: &str) -> Result<Remaps, String> {
    // "" clears, like "{}"
    if json.trim().is_empty() {
        return Ok(Remaps::new());
    }
    let raw: HashMap<String, Action> = serde_json::from_str(json).map_err(|e| e.to_string())?;
    raw.into_iter()
        .map(|(code, action)| {
            let code = code.parse::<u16>().map_err(|_| format!("not a key code: {code}"))?;
            if code == BTN_LEFT {
                return Err("the left mouse button cannot be changed".into());
            }
            if let Action::Scroll { amount } = action {
                if amount == 0 || amount.abs() > MAX_SCROLL {
                    return Err(format!("cannot scroll {amount} notches at once"));
                }
            }
            Ok((code, action))
        })
        .collect()
}

/// Scroll buttons held down: they keep scrolling, like a held key repeats. A mouse button sends
/// no repeats of its own, so this keeps the time.
#[derive(Debug, Default)]
pub struct HeldScrolls {
    /// Button, notches, when it scrolls next
    held: Vec<(u16, i32, Instant)>,
}

impl HeldScrolls {
    /// Notes the scroll buttons a frame presses and releases.
    pub fn update(&mut self, remaps: &Remaps, frame: &[(u16, u16, i32)], now: Instant) {
        for &(type_, code, value) in frame {
            let (EV_KEY, Some(Action::Scroll { amount })) = (type_, remaps.get(&code)) else {
                continue;
            };
            if value == 2 {
                continue; // a keyboard's own repeat: the key is still held
            }
            self.held.retain(|&(held, ..)| held != code);
            if value == 1 {
                self.held.push((code, *amount, now + SCROLL_REPEAT_DELAY));
            }
        }
    }

    /// The scrolling that is due now.
    pub fn due(&mut self, now: Instant) -> Vec<Out> {
        let mut out = Vec::new();
        for (_, amount, next) in &mut self.held {
            if *next <= now {
                out.extend(wheel(*amount));
                *next = now + SCROLL_REPEAT_EVERY;
            }
        }
        out
    }

    /// How long until the next scroll, while a scroll button is held.
    pub fn wait(&self, now: Instant) -> Option<Duration> {
        self.held.iter().map(|&(.., next)| next.saturating_duration_since(now)).min()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_clears() {
        assert!(parse("").unwrap().is_empty());
        assert!(parse("{}").unwrap().is_empty());
        assert!(parse("{").is_err());
    }

    const KEY_CAPSLOCK: u16 = 58;
    const KEY_LEFTCTRL: u16 = 29;
    const KEY_C: u16 = 46;
    const KEY_A: u16 = 30;
    const BTN_SIDE: u16 = 0x113;
    const BTN_MIDDLE: u16 = 0x112;

    fn remaps() -> Remaps {
        parse(r#"{"58": {"type": "keys", "codes": [29, 46]}, "275": {"type": "signal"}}"#).unwrap()
    }

    fn keys(out: &[Out]) -> Vec<(u16, i32)> {
        out.iter()
            .map(|o| match *o {
                Out::Event { code, value, .. } => (code, value),
                Out::Signal(code) => (code, -1),
            })
            .collect()
    }

    #[test]
    fn a_key_becomes_a_shortcut_pressed_in_order_and_released_in_reverse() {
        let r = remaps();
        assert_eq!(keys(&translate(&r, EV_KEY, KEY_CAPSLOCK, 1)), [(KEY_LEFTCTRL, 1), (KEY_C, 1)]);
        assert_eq!(keys(&translate(&r, EV_KEY, KEY_CAPSLOCK, 2)), [(KEY_C, 2)]);
        assert_eq!(keys(&translate(&r, EV_KEY, KEY_CAPSLOCK, 0)), [(KEY_C, 0), (KEY_LEFTCTRL, 0)]);
    }

    #[test]
    fn a_button_for_a_command_only_signals_once() {
        let r = remaps();
        assert_eq!(translate(&r, EV_KEY, BTN_SIDE, 1), [Out::Signal(BTN_SIDE)]);
        assert!(translate(&r, EV_KEY, BTN_SIDE, 2).is_empty());
        assert!(translate(&r, EV_KEY, BTN_SIDE, 0).is_empty());
    }

    #[test]
    fn a_turned_off_button_sends_nothing_and_signals_nothing() {
        let r = parse(r#"{"274": {"type": "nothing"}}"#).unwrap();
        for value in [1, 2, 0] {
            assert!(translate(&r, EV_KEY, BTN_MIDDLE, value).is_empty());
        }
        // Its scan code goes too, the rest of the frame stays
        let frame = [(EV_MSC, MSC_SCAN, 0x90003), (EV_KEY, BTN_MIDDLE, 1), (0x02, 0x00, 4)];
        assert_eq!(translate_frame(&r, &frame), [Out::Event { type_: 0x02, code: 0x00, value: 4 }]);
        assert_eq!(output_codes(&r).count(), 0);
    }

    #[test]
    fn the_left_button_cannot_be_changed() {
        assert!(parse(r#"{"272": {"type": "nothing"}}"#).is_err());
        assert!(parse(r#"{"272": {"type": "signal"}}"#).is_err());
        assert!(parse(r#"{"272": {"type": "keys", "codes": [46]}}"#).is_err());
        assert!(parse(r#"{"273": {"type": "nothing"}}"#).is_ok());
    }

    #[test]
    fn a_scroll_button_turns_the_wheel_once_per_press() {
        let r = parse(r#"{"275": {"type": "scroll", "amount": -1}, "276": {"type": "scroll", "amount": 1}}"#).unwrap();
        let down = [Out::Event { type_: EV_REL, code: REL_WHEEL, value: -1 }, Out::Event { type_: EV_REL, code: REL_WHEEL_HI_RES, value: -120 }];
        assert_eq!(translate(&r, EV_KEY, BTN_SIDE, 1), down);
        assert!(translate(&r, EV_KEY, BTN_SIDE, 0).is_empty());
        assert_eq!(keys(&translate(&r, EV_KEY, 0x114, 1)), [(REL_WHEEL, 1), (REL_WHEEL_HI_RES, 120)]);
        // The button's scan code goes, and the virtual device needs a wheel
        let frame = [(EV_MSC, MSC_SCAN, 0x90004), (EV_KEY, BTN_SIDE, 1)];
        assert_eq!(translate_frame(&r, &frame), down);
        assert!(scrolls(&r));
        assert!(!scrolls(&remaps()));
        assert_eq!(output_codes(&r).count(), 0);
    }

    #[test]
    fn a_held_scroll_button_keeps_scrolling_until_released() {
        let r = parse(r#"{"275": {"type": "scroll", "amount": -1}}"#).unwrap();
        let mut held = HeldScrolls::default();
        let t0 = Instant::now();
        assert_eq!(held.wait(t0), None);
        held.update(&r, &[(EV_KEY, BTN_SIDE, 1)], t0);
        // The press itself scrolled once: nothing more until the delay is over
        assert!(held.due(t0 + SCROLL_REPEAT_DELAY / 2).is_empty());
        assert_eq!(held.wait(t0), Some(SCROLL_REPEAT_DELAY));
        let t1 = t0 + SCROLL_REPEAT_DELAY;
        assert_eq!(keys(&held.due(t1)), [(REL_WHEEL, -1), (REL_WHEEL_HI_RES, -120)]);
        assert!(held.due(t1).is_empty(), "not twice for the same moment");
        assert_eq!(held.due(t1 + SCROLL_REPEAT_EVERY).len(), 2);
        held.update(&r, &[(EV_KEY, BTN_SIDE, 0)], t1 + SCROLL_REPEAT_EVERY);
        assert_eq!(held.wait(t1), None);
        assert!(held.due(t1 + SCROLL_REPEAT_DELAY * 10).is_empty());
        // Other keys and buttons are not held scrolls
        held.update(&r, &[(EV_KEY, BTN_MIDDLE, 1), (0x02, BTN_SIDE, 1)], t1);
        assert_eq!(held.wait(t1), None);
    }

    #[test]
    fn a_held_key_keeps_scrolling_through_the_keyboards_own_repeats() {
        // Page Down set to Scroll Down: the kernel repeats a held key (value 2), after 250 ms by default
        let r = parse(r#"{"109": {"type": "scroll", "amount": -1}}"#).unwrap();
        let mut held = HeldScrolls::default();
        let t0 = Instant::now();
        held.update(&r, &[(EV_KEY, 109, 1)], t0);
        held.update(&r, &[(EV_KEY, 109, 2)], t0 + Duration::from_millis(250));
        assert_eq!(keys(&held.due(t0 + SCROLL_REPEAT_DELAY)), [(REL_WHEEL, -1), (REL_WHEEL_HI_RES, -120)]);
        held.update(&r, &[(EV_KEY, 109, 0)], t0 + SCROLL_REPEAT_DELAY);
        assert_eq!(held.wait(t0), None);
    }

    #[test]
    fn scrolling_has_a_sensible_size() {
        assert!(parse(r#"{"275": {"type": "scroll", "amount": 0}}"#).is_err());
        assert!(parse(r#"{"275": {"type": "scroll", "amount": 500}}"#).is_err());
        assert!(parse(r#"{"275": {"type": "scroll", "amount": -3}}"#).is_ok());
        assert!(parse(r#"{"272": {"type": "scroll", "amount": 1}}"#).is_err(), "not the left button");
    }

    #[test]
    fn everything_else_passes_unchanged() {
        let r = remaps();
        assert_eq!(keys(&translate(&r, EV_KEY, KEY_A, 1)), [(KEY_A, 1)]);
        // Mouse movement, and a key code number that only means something for EV_KEY
        let moved = translate(&r, 0x02, KEY_CAPSLOCK, -3);
        assert_eq!(moved, [Out::Event { type_: 0x02, code: KEY_CAPSLOCK, value: -3 }]);
    }

    #[test]
    fn drops_the_scan_code_of_a_remapped_key_only() {
        let r = remaps();
        let caps = [(EV_MSC, MSC_SCAN, 0x3a), (EV_KEY, KEY_CAPSLOCK, 1)];
        assert_eq!(keys(&translate_frame(&r, &caps)), [(KEY_LEFTCTRL, 1), (KEY_C, 1)]);
        let a = [(EV_MSC, MSC_SCAN, 0x1e), (EV_KEY, KEY_A, 1)];
        assert_eq!(translate_frame(&r, &a).len(), 2);
    }

    #[test]
    fn lists_the_keys_actions_send_and_rejects_bad_input() {
        let mut codes: Vec<u16> = output_codes(&remaps()).collect();
        codes.sort();
        assert_eq!(codes, [KEY_LEFTCTRL, KEY_C]);
        assert!(parse(r#"{"caps": {"type": "signal"}}"#).is_err());
        assert!(parse(r#"{"58": {"type": "run", "cmd": "rm"}}"#).is_err(), "no other action types");
    }
}
