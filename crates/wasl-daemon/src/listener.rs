use std::collections::HashSet;
use std::fs::{File, OpenOptions};
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::io::AsRawFd;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::mpsc::UnboundedSender;

use wasl_hidpp::devices::{DeviceKey, ScannedDevice};
use wasl_hidpp::features::id as feat_id;
use wasl_hidpp::profiles::{load_profile, GestureMappings, RemapAction, GESTURE_BUTTON_CID};
use wasl_hidpp::HidppReport;

use crate::monitor::Event;
use crate::uinput::{run_command, VirtualInput};

const GESTURE_THRESHOLD: i32 = 40;

#[derive(Default)]
struct GestureState {
    active: bool,
    dx: i32,
    dy: i32,
}

fn pick_gesture_action(gestures: &GestureMappings, dx: i32, dy: i32) -> Option<&RemapAction> {
    if dx.abs() < GESTURE_THRESHOLD && dy.abs() < GESTURE_THRESHOLD {
        return gestures.tap.as_ref();
    }
    if dy.abs() >= dx.abs() {
        if dy < 0 {
            gestures.up.as_ref()
        } else {
            gestures.down.as_ref()
        }
    } else if dx < 0 {
        gestures.left.as_ref()
    } else {
        gestures.right.as_ref()
    }
}

/// What to listen to: one device on one connection, and the feature indexes that send events.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListenerSpec {
    key: DeviceKey,
    path: String,
    device_name: String,
    reprog_controls: Option<u8>,
    wireless_status: Option<u8>,
    battery: Option<u8>,
    solar: Option<u8>,
}

impl ListenerSpec {
    pub fn for_device(device: &ScannedDevice) -> Self {
        Self {
            key: device.key.clone(),
            path: device.endpoint.path.clone(),
            device_name: device.meta.name.clone(),
            reprog_controls: device.meta.feature_index(feat_id::REPROG_CONTROLS_V4),
            wireless_status: device.meta.feature_index(feat_id::WIRELESS_DEVICE_STATUS),
            battery: device.meta.battery_index(),
            solar: device.meta.feature_index(feat_id::SOLAR_POWER),
        }
    }
}

/// A background thread that handles a device's events. It ends when the device disconnects or
/// when the handle is dropped.
pub struct ListenerHandle {
    pub spec: ListenerSpec,
    stop: Arc<AtomicBool>,
    thread: std::thread::JoinHandle<()>,
}

impl ListenerHandle {
    pub fn spawn(spec: ListenerSpec, events: UnboundedSender<Event>) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let thread = std::thread::spawn({
            let (spec, stop) = (spec.clone(), Arc::clone(&stop));
            move || match OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_NONBLOCK)
                .open(&spec.path)
            {
                Ok(file) => {
                    eprintln!("listener: watching {} on {}", spec.device_name, spec.path);
                    listen(file, &spec, &stop, &events);
                    eprintln!("listener: stopped {} on {}", spec.device_name, spec.path);
                }
                Err(e) => eprintln!("listener: cannot open {}: {e}", spec.path),
            }
        });
        Self { spec, stop, thread }
    }

    pub fn is_running(&self) -> bool {
        !self.thread.is_finished()
    }
}

impl Drop for ListenerHandle {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Next HID++ report, `Ok(None)` if there was none within a second, `Err` once the device is gone.
fn next_report(file: &mut File) -> std::io::Result<Option<HidppReport>> {
    let mut pfd = libc::pollfd {
        fd: file.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    let rc = unsafe { libc::poll(&mut pfd, 1, 1000) };
    if rc < 0 {
        let err = std::io::Error::last_os_error();
        return if err.kind() == std::io::ErrorKind::Interrupted {
            Ok(None)
        } else {
            Err(err)
        };
    }
    if rc == 0 {
        return Ok(None);
    }
    if (pfd.revents & (libc::POLLERR | libc::POLLHUP)) != 0 {
        return Err(std::io::ErrorKind::NotConnected.into());
    }

    let mut buf = [0u8; 64];
    match file.read(&mut buf) {
        Ok(0) => Err(std::io::ErrorKind::UnexpectedEof.into()),
        Ok(n) => Ok(HidppReport::from_bytes(&buf[..n]).ok()),
        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => Ok(None),
        Err(e) => Err(e),
    }
}

fn listen(mut file: File, spec: &ListenerSpec, stop: &AtomicBool, events: &UnboundedSender<Event>) {
    let mut buttons = Buttons {
        device_name: &spec.device_name,
        vdev: VirtualInput::open().ok(),
        pressed: HashSet::new(),
        gesture: GestureState::default(),
    };

    while let Ok(report) = next_report(&mut file) {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        // Software ID 0 marks a notification; anything else is a reply to someone's request
        let Some(report) = report.filter(|r| r.device_idx == spec.key.device_idx && r.sw_id == 0)
        else {
            continue;
        };
        let source = Some(report.feature_idx);

        if source == spec.reprog_controls {
            match report.function_id {
                0 => buttons.on_pressed_changed(&pressed_controls(&report.params)),
                1 => buttons.on_moved(&report.params),
                _ => {}
            }
        } else if source == spec.wireless_status && report.function_id == 0 {
            let _ = events.send(Event::Reconnected(spec.key.clone()));
        } else if source == spec.battery && report.function_id == 0 {
            let _ = events.send(Event::BatteryChanged);
        } else if source == spec.solar && report.function_id == 0 {
            if let Some(light) = light_level(&report.params) {
                let _ = events.send(Event::Light(spec.key.clone(), light));
            }
        }
    }
}

/// Light on the solar panel. Logitech does not document this event (0x4303); it was worked out on a
/// K980: 527 to 1310 as the sun came out. It comes at most once a minute, but not always:
/// when the keyboard decides to measure is not known. Its predecessor (0x4301) sends lux in the same form, so this is taken to be lux too.
fn light_level(params: &[u8]) -> Option<u16> {
    Some(u16::from_be_bytes([*params.first()?, *params.get(1)?]))
}

/// divertedButtonsEvent: up to four u16 control IDs that are held down now
fn pressed_controls(params: &[u8]) -> HashSet<u16> {
    params
        .chunks_exact(2)
        .take(4)
        .map(|c| u16::from_be_bytes([c[0], c[1]]))
        .filter(|&cid| cid != 0)
        .collect()
}

struct Buttons<'a> {
    device_name: &'a str,
    vdev: Option<VirtualInput>,
    pressed: HashSet<u16>,
    gesture: GestureState,
}

impl Buttons<'_> {
    fn on_pressed_changed(&mut self, now: &HashSet<u16>) {
        let before = std::mem::replace(&mut self.pressed, now.clone());
        let settings = load_profile(self.device_name)
            .unwrap_or_default()
            .default_settings;

        for &cid in now.difference(&before) {
            if cid == GESTURE_BUTTON_CID {
                self.gesture = GestureState {
                    active: true,
                    ..Default::default()
                };
            } else if let Some(action) = settings.remaps.get(&cid) {
                self.perform(action);
            }
        }

        if self.gesture.active && !now.contains(&GESTURE_BUTTON_CID) {
            self.gesture.active = false;
            let GestureState { dx, dy, .. } = self.gesture;
            if let Some(action) = pick_gesture_action(&settings.gestures, dx, dy) {
                self.perform(action);
            }
        }
    }

    /// divertedRawXYEvent: dx (i16 BE), dy (i16 BE)
    fn on_moved(&mut self, params: &[u8]) {
        if let (true, [x1, x0, y1, y0, ..]) = (self.gesture.active, params) {
            self.gesture.dx += i32::from(i16::from_be_bytes([*x1, *x0]));
            self.gesture.dy += i32::from(i16::from_be_bytes([*y1, *y0]));
        }
    }

    fn perform(&mut self, action: &RemapAction) {
        eprintln!("listener: {}: {action:?}", self.device_name);
        match action {
            // Scroll is only offered for keyboards and mice of any brand: their helper scrolls
            RemapAction::Default | RemapAction::Disabled | RemapAction::Scroll { .. } => {}
            RemapAction::Command { cmd } => run_command(cmd),
            RemapAction::KeyCombo { keys } => {
                if self.vdev.is_none() {
                    // Permission may have come after the daemon started
                    self.vdev = VirtualInput::open().ok();
                    std::thread::sleep(Duration::from_millis(200)); // let the desktop pick it up
                }
                match &mut self.vdev {
                    Some(vdev) => {
                        if let Err(e) = vdev.send_combo(keys) {
                            eprintln!("listener: cannot send {keys:?}: {e}");
                        }
                    }
                    None => eprintln!("listener: no access to /dev/uinput, cannot send {keys:?}"),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_4way_and_tap_gestures() {
        let gestures = GestureMappings {
            tap: Some(RemapAction::KeyCombo {
                keys: vec!["Super".into()],
            }),
            up: Some(RemapAction::KeyCombo {
                keys: vec!["Ctrl".into(), "Up".into()],
            }),
            down: Some(RemapAction::KeyCombo {
                keys: vec!["Ctrl".into(), "Down".into()],
            }),
            left: Some(RemapAction::KeyCombo {
                keys: vec!["Ctrl".into(), "Left".into()],
            }),
            right: Some(RemapAction::KeyCombo {
                keys: vec!["Ctrl".into(), "Right".into()],
            }),
        };

        assert_eq!(pick_gesture_action(&gestures, 5, -10), gestures.tap.as_ref());
        assert_eq!(pick_gesture_action(&gestures, 10, -120), gestures.up.as_ref());
        assert_eq!(pick_gesture_action(&gestures, 10, 120), gestures.down.as_ref());
        assert_eq!(pick_gesture_action(&gestures, -120, 10), gestures.left.as_ref());
        assert_eq!(pick_gesture_action(&gestures, 120, 10), gestures.right.as_ref());
    }

    #[test]
    fn reads_light_as_sent_by_a_k980() {
        assert_eq!(light_level(&[0x02, 0x0F, 0, 0]), Some(527));
        assert_eq!(light_level(&[0x03, 0x8A, 0, 0]), Some(906));
        assert_eq!(light_level(&[0x03]), None);
    }

    #[test]
    fn reads_held_controls_from_the_event() {
        let params = [0x01, 0xAC, 0x00, 0xC3, 0, 0, 0, 0, 0xFF, 0xFF, 0, 0, 0, 0, 0, 0];
        assert_eq!(pressed_controls(&params), HashSet::from([428, 195]));
        assert!(pressed_controls(&[0; 16]).is_empty());
    }
}
