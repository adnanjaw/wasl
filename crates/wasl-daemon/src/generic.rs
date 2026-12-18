//! Keyboards and mice of any brand, through the root helper `wasl-input` on the system bus.
//! Wasl keeps their remaps here, per user; the helper only applies them.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use futures_util::StreamExt;
use tokio::sync::RwLock;

use serde::{Deserialize, Serialize};
use serde_json::json;
use zbus::Connection;

use wasl_hidpp::profiles::{file_slug, profiles_dir, write_atomic, RemapAction};

use crate::uinput::{key_name_to_code, run_command};
use crate::DaemonState;

/// Starts the ID of every device from the helper.
pub const ID_PREFIX: &str = "input:";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputDevice {
    pub id: String,
    pub name: String,
    pub kind: String,
    /// Bluetooth address, or "" for wired and built-in devices
    pub uniq: String,
    /// Whether the helper applies remaps to it right now
    pub remapped: bool,
}

impl InputDevice {
    /// Inside the computer: no Bluetooth address and not on USB.
    pub fn is_built_in(&self) -> bool {
        self.uniq.is_empty() && !self.id.contains("usb-")
    }

    /// Worth showing: built-in mice are the touchpad's spare mouse mode and the PS/2 port,
    /// with odd names ("PS/2 Generic Mouse") and nothing to set.
    pub fn is_shown(&self) -> bool {
        !(self.is_built_in() && self.kind == "Mouse")
    }
}

/// Remaps of one keyboard or mouse, by Linux key code.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputProfile {
    pub device_name: String,
    #[serde(default)]
    pub remaps: BTreeMap<u16, RemapAction>,
}

impl InputProfile {
    /// The remaps as the helper takes them. Commands stay here: the helper only signals.
    pub fn helper_json(&self) -> String {
        let remaps: serde_json::Map<String, serde_json::Value> = self
            .remaps
            .iter()
            // Never the left button, also from a profile saved before that was refused
            .filter(|(code, _)| **code != BTN_LEFT)
            .filter_map(|(code, action)| {
                let action = match action {
                    RemapAction::Default => return None,
                    RemapAction::Command { .. } => json!({"type": "signal"}),
                    RemapAction::Disabled => json!({"type": "nothing"}),
                    // Not a size the helper refuses, also from an edited profile: it would refuse every remap
                    RemapAction::Scroll { amount } if !scroll_size_ok(*amount) => return None,
                    RemapAction::Scroll { amount } => json!({"type": "scroll", "amount": amount}),
                    RemapAction::KeyCombo { keys } => {
                        let codes: Vec<u16> = keys.iter().filter_map(|k| key_name_to_code(k)).collect();
                        if codes.is_empty() || codes.len() != keys.len() {
                            return None;
                        }
                        json!({"type": "keys", "codes": codes})
                    }
                };
                Some((code.to_string(), action))
            })
            .collect();
        serde_json::Value::Object(remaps).to_string()
    }

    pub fn has_remaps(&self) -> bool {
        self.remaps.values().any(|a| !matches!(a, RemapAction::Default))
    }
}

/// The left mouse button. It keeps clicking: turned off or remapped, there would be no way left to click.
pub const BTN_LEFT: u16 = 0x110;

/// Most notches one press may turn the wheel, either way: the helper's limit (wasl-input remap.rs).
const MAX_SCROLL: i32 = 10;

fn scroll_size_ok(amount: i32) -> bool {
    amount != 0 && amount.abs() <= MAX_SCROLL
}

/// Whether a key or button may get this action. Default is always allowed: it gives the key back.
pub fn check(code: u16, action: &RemapAction) -> Result<(), String> {
    if code == BTN_LEFT && *action != RemapAction::Default {
        return Err("the left mouse button cannot be changed: there would be no way left to click".into());
    }
    if let RemapAction::Scroll { amount } = action {
        if !scroll_size_ok(*amount) {
            return Err(format!("cannot scroll {amount} notches at once"));
        }
    }
    Ok(())
}

fn profile_path(device_name: &str) -> Option<PathBuf> {
    Some(profiles_dir().parent()?.join("input").join(format!("{}.json", file_slug(device_name))))
}

pub fn load(device_name: &str) -> InputProfile {
    profile_path(device_name)
        .and_then(|path| std::fs::read_to_string(path).ok())
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_else(|| InputProfile {
            device_name: device_name.to_string(),
            ..Default::default()
        })
}

pub fn save(profile: &InputProfile) -> std::io::Result<()> {
    let path = profile_path(&profile.device_name).ok_or(std::io::ErrorKind::NotFound)?;
    std::fs::create_dir_all(path.parent().unwrap_or(&path))?;
    let text = serde_json::to_string_pretty(profile).map_err(std::io::Error::other)?;
    write_atomic(&path, &text)
}

async fn helper(bus: &Connection) -> zbus::Result<zbus::Proxy<'static>> {
    zbus::Proxy::new(bus, "org.wasl.Input", "/org/wasl/Input", "org.wasl.Input").await
}

/// Keyboards and mice the helper sees. Asking starts the helper if it is not running.
pub async fn list(bus: &Connection) -> zbus::Result<Vec<InputDevice>> {
    let raw: Vec<(String, String, String, String, bool)> = helper(bus).await?.call("ListDevices", &()).await?;
    Ok(raw
        .into_iter()
        .map(|(id, name, kind, uniq, remapped)| InputDevice { id, name, kind, uniq, remapped })
        .collect())
}

pub async fn apply(bus: &Connection, device_id: &str, profile: &InputProfile) -> zbus::Result<()> {
    helper(bus).await?.call::<_, _, ()>("SetRemaps", &(device_id, profile.helper_json())).await
}

/// The next key pressed on a device, or `None` after 15 seconds without one.
/// Every input node in sysfs, under the helper's ID for it (wasl-input devices::id_of).
fn sysfs_nodes() -> Vec<(String, PathBuf)> {
    let Ok(dir) = std::fs::read_dir("/sys/class/input") else {
        return Vec::new();
    };
    dir.flatten()
        .filter(|entry| entry.file_name().to_string_lossy().starts_with("input"))
        .map(|entry| {
            let node = entry.path();
            let (name, uniq, phys) = (read_sysfs(&node, "name"), read_sysfs(&node, "uniq"), read_sysfs(&node, "phys"));
            let place = if uniq.is_empty() { phys } else { uniq };
            (format!("{ID_PREFIX}{place}:{name}"), node)
        })
        .collect()
}

fn read_sysfs(node: &std::path::Path, file: &str) -> String {
    std::fs::read_to_string(node.join(file)).map(|s| s.trim().to_string()).unwrap_or_default()
}

/// Vendor and product of each keyboard and mouse node, under the helper's ID for it. From sysfs, so
/// a mouse can be matched with what ratbagd knows of it.
pub fn usb_ids() -> HashMap<String, (u16, u16)> {
    sysfs_nodes()
        .into_iter()
        .filter_map(|(id, node)| {
            let vendor = u16::from_str_radix(&read_sysfs(&node, "id/vendor"), 16).ok()?;
            let product = u16::from_str_radix(&read_sysfs(&node, "id/product"), 16).ok()?;
            Some((id, (vendor, product)))
        })
        .collect()
}

/// Right, middle, side and the other mouse buttons a mouse says it has, so the app can list them
/// like it lists a Logitech mouse's buttons. Many mice name a few more than they really have. Never
/// the left button: nobody should lose clicking by accident. Nothing for keyboards: they name every
/// key there is, so you press the one you want instead.
pub fn mouse_buttons(device_id: &str) -> Vec<u16> {
    let Some((_, node)) = sysfs_nodes().into_iter().find(|(id, _)| id == device_id) else {
        return Vec::new();
    };
    let rel = parse_bitmap(&read_sysfs(&node, "capabilities/rel"));
    if !has_bit(&rel, 0) {
        return Vec::new(); // no REL_X: not a mouse
    }
    let keys = parse_bitmap(&read_sysfs(&node, "capabilities/key"));
    (BTN_RIGHT..=BTN_TASK).filter(|&code| has_bit(&keys, code)).collect()
}

const BTN_RIGHT: u16 = 0x111;
const BTN_TASK: u16 = 0x117;

/// A sysfs capability bitmap: 64-bit words in hex, the highest first ("70000 0 0 0 0").
fn parse_bitmap(text: &str) -> Vec<u64> {
    text.split_whitespace().rev().map(|word| u64::from_str_radix(word, 16).unwrap_or(0)).collect()
}

fn has_bit(words: &[u64], bit: u16) -> bool {
    words.get(usize::from(bit / 64)).is_some_and(|word| word & (1 << (bit % 64)) != 0)
}

pub async fn capture(bus: &Connection, device_id: &str) -> zbus::Result<Option<u16>> {
    let code: u16 = helper(bus).await?.call("CaptureKey", &(device_id,)).await?;
    Ok((code != 0).then_some(code))
}

/// Runs the command of a key remapped to one, as this user. The helper, running as root, only
/// says which key was pressed: it is sent to this connection alone.
pub async fn run_commands(bus: Connection, state: Arc<RwLock<DaemonState>>) {
    loop {
        if let Err(e) = listen_for_commands(&bus, &state).await {
            eprintln!("input helper signals: {e}");
        }
        tokio::time::sleep(Duration::from_secs(30)).await;
    }
}

async fn listen_for_commands(bus: &Connection, state: &RwLock<DaemonState>) -> zbus::Result<()> {
    let mut pressed = helper(bus).await?.receive_signal("Triggered").await?;
    while let Some(message) = pressed.next().await {
        let (device_id, code): (String, u16) = message.body().deserialize()?;
        let name = state.read().await.inputs.iter().find(|d| d.id == device_id).map(|d| d.name.clone());
        let Some(name) = name else { continue };
        if let Some(RemapAction::Command { cmd }) = load(&name).remaps.get(&code) {
            eprintln!("{name}: key {code}: running {cmd}");
            run_command(cmd);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_helper_gets_key_codes_and_never_the_command() {
        let mut p = InputProfile { device_name: "AT keyboard".into(), ..Default::default() };
        p.remaps.insert(58, RemapAction::KeyCombo { keys: vec!["Ctrl".into(), "C".into()] });
        p.remaps.insert(275, RemapAction::Command { cmd: "flameshot gui".into() });
        p.remaps.insert(30, RemapAction::Default);
        let sent: serde_json::Value = serde_json::from_str(&p.helper_json()).unwrap();
        assert_eq!(sent, json!({"58": {"type": "keys", "codes": [29, 46]}, "275": {"type": "signal"}}));
        assert!(!p.helper_json().contains("flameshot"));
        assert!(p.has_remaps());
    }

    #[test]
    fn a_turned_off_button_reaches_the_helper_as_nothing() {
        let mut p = InputProfile::default();
        p.remaps.insert(274, RemapAction::Disabled);
        let sent: serde_json::Value = serde_json::from_str(&p.helper_json()).unwrap();
        assert_eq!(sent, json!({"274": {"type": "nothing"}}));
        assert!(p.has_remaps());
    }

    #[test]
    fn the_left_button_cannot_be_changed() {
        assert!(check(BTN_LEFT, &RemapAction::Disabled).is_err());
        assert!(check(BTN_LEFT, &RemapAction::KeyCombo { keys: vec!["Back".into()] }).is_err());
        assert!(check(BTN_LEFT, &RemapAction::Command { cmd: "true".into() }).is_err());
        assert!(check(BTN_LEFT, &RemapAction::Default).is_ok());
        assert!(check(274, &RemapAction::Disabled).is_ok());
        // A left-button remap saved before this was refused never reaches the helper
        let mut p = InputProfile::default();
        p.remaps.insert(BTN_LEFT, RemapAction::KeyCombo { keys: vec!["Ctrl".into(), "C".into()] });
        p.remaps.insert(274, RemapAction::Disabled);
        let sent: serde_json::Value = serde_json::from_str(&p.helper_json()).unwrap();
        assert_eq!(sent, json!({"274": {"type": "nothing"}}));
    }

    #[test]
    fn a_scroll_the_helper_would_refuse_is_never_saved_or_sent() {
        assert!(check(275, &RemapAction::Scroll { amount: 1 }).is_ok());
        assert!(check(275, &RemapAction::Scroll { amount: -10 }).is_ok());
        assert!(check(275, &RemapAction::Scroll { amount: 0 }).is_err());
        assert!(check(275, &RemapAction::Scroll { amount: 11 }).is_err());
        // One from an edited profile is left out, so the other remaps still work
        let mut p = InputProfile::default();
        p.remaps.insert(275, RemapAction::Scroll { amount: 500 });
        p.remaps.insert(276, RemapAction::Scroll { amount: -1 });
        let sent: serde_json::Value = serde_json::from_str(&p.helper_json()).unwrap();
        assert_eq!(sent, json!({"276": {"type": "scroll", "amount": -1}}));
    }

    #[test]
    fn a_shortcut_with_an_unknown_key_is_not_half_sent() {
        let mut p = InputProfile::default();
        p.remaps.insert(58, RemapAction::KeyCombo { keys: vec!["Ctrl".into(), "Nonsense".into()] });
        assert_eq!(p.helper_json(), "{}");
    }

    #[test]
    fn reads_which_buttons_a_mouse_names() {
        // A PS/2 mouse: left, right, middle
        let keys = parse_bitmap("70000 0 0 0 0");
        assert!(has_bit(&keys, 0x110) && has_bit(&keys, BTN_RIGHT) && has_bit(&keys, 0x112));
        assert!(!has_bit(&keys, 0x113) && !has_bit(&keys, 30));
        let rel = parse_bitmap("103");
        assert!(has_bit(&rel, 0) && has_bit(&rel, 1) && has_bit(&rel, 8));
        assert!(!has_bit(&parse_bitmap(""), 0));
    }

    /// Against this computer's mice: `cargo test -p wasl-daemon -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn lists_the_buttons_of_this_computers_mice() {
        for (id, _) in sysfs_nodes() {
            let buttons = mouse_buttons(&id);
            if !buttons.is_empty() {
                eprintln!("{id}: {buttons:?}");
            }
        }
    }

    #[test]
    fn built_in_mice_are_hidden_and_the_laptop_keyboard_is_not() {
        let device = |id: &str, kind: &str, uniq: &str| InputDevice {
            id: id.into(),
            name: String::new(),
            kind: kind.into(),
            uniq: uniq.into(),
            remapped: false,
        };
        assert!(device("input:isa0060/serio0/input0:AT Translated Set 2 keyboard", "Keyboard", "").is_shown());
        assert!(!device("input:isa0060/serio1/input0:PS/2 Generic Mouse", "Mouse", "").is_shown());
        assert!(!device("input:i2c-VEN_27C6:00:VEN_27C6:00 27C6:0F60 Mouse", "Mouse", "").is_shown());
        assert!(device("input:usb-0000:00:14.0-2/input0:Some Mouse", "Mouse", "").is_shown());
        assert!(device("input:aa:bb:cc:00:11:22:Some Mouse", "Mouse", "aa:bb:cc:00:11:22").is_shown());
    }
}
