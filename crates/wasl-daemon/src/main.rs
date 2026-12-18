mod active_window;
mod app_rules;
mod bluez;
mod generic;
mod hotplug;
mod listener;
mod monitor;
mod ratbag;
mod uinput;
mod upower;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::SystemTime;

use serde::{Deserialize, Serialize};
use tokio::sync::mpsc::{unbounded_channel, UnboundedSender};
use tokio::sync::RwLock;
use zbus::{fdo, interface, object_server::SignalEmitter, zvariant::Type};

use wasl_hidpp::detect_conflicting_daemons;
use wasl_hidpp::devices::{self, ScannedDevice};
use wasl_hidpp::profiles::{GestureMappings, RemapAction};

use monitor::{Event, Monitor};

const OBJECT_PATH: &str = "/org/wasl/Daemon";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct FeatureSnapshot {
    pub index: u8,
    pub id: u16,
    pub name: String,
    pub version: u8,
    pub hidden: bool,
    pub obsolete: bool,
    pub engineering: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct DeviceSnapshot {
    pub id: String,
    pub path: String,
    pub device_idx: u8,
    pub name: String,
    pub kind: String,
    pub bus: String,
    pub protocol: String,
    pub has_battery: bool,
    pub battery_percent: i32,
    pub battery_level: String,
    pub charging_status: String,
    pub external_power: bool,
    pub features: Vec<FeatureSnapshot>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct ConflictSnapshot {
    pub pid: u32,
    pub name: String,
}

#[derive(Default)]
pub struct DaemonState {
    pub devices: Vec<DeviceSnapshot>,
    pub conflicts: Vec<ConflictSnapshot>,
    /// Last light measurement of solar devices, by device ID. Clock time, because an `Instant` does
    /// not count the time the computer sleeps: yesterday's light would look recent.
    pub light: HashMap<String, (u16, SystemTime)>,
    /// Keyboards and mice of any brand, as the root helper last listed them.
    pub inputs: Vec<generic::InputDevice>,
    /// Why the root helper could not list them, or "" when it could
    pub input_helper_error: String,
    /// Gaming mice ratbagd knows, by the ID the app shows them under (a keyboard-and-mouse ID when
    /// the helper lists the same mouse)
    pub ratbag: HashMap<String, zbus::zvariant::OwnedObjectPath>,
}

impl From<&ScannedDevice> for DeviceSnapshot {
    fn from(d: &ScannedDevice) -> Self {
        let battery = d.battery.as_ref();
        Self {
            id: d.id.clone(),
            path: d.endpoint.path.clone(),
            device_idx: d.key.device_idx,
            name: d.meta.name.clone(),
            kind: d.meta.kind.clone(),
            bus: d.endpoint.bus.to_string(),
            protocol: d.meta.protocol.clone(),
            has_battery: battery.is_some(),
            battery_percent: battery
                .and_then(|b| b.percentage)
                .map_or(-1, i32::from),
            battery_level: battery
                .and_then(|b| b.level_label)
                .unwrap_or_default()
                .to_string(),
            charging_status: battery
                .map_or_else(|| "Unknown".into(), |b| b.charging.to_string()),
            external_power: battery.and_then(|b| b.external_power).unwrap_or(false),
            features: d
                .meta
                .features
                .iter()
                .map(|f| FeatureSnapshot {
                    index: f.index,
                    id: f.id,
                    name: f.name().to_string(),
                    version: f.version,
                    hidden: f.flags.is_hidden(),
                    obsolete: f.flags.is_obsolete(),
                    engineering: f.flags.is_engineering(),
                })
                .collect(),
        }
    }
}

impl DeviceSnapshot {
    /// A keyboard or mouse of any brand. Its battery, if UPower knows it, comes with it.
    fn for_input(d: &generic::InputDevice, battery: Option<&upower::BatteryDevice>) -> Self {
        let b = battery.filter(|b| b.has_battery()).map(|b| &b.battery);
        let bus = if !d.uniq.is_empty() {
            "Bluetooth"
        } else if d.is_built_in() {
            "Built-in"
        } else {
            "USB"
        };
        Self {
            id: d.id.clone(),
            path: String::new(),
            device_idx: 0,
            // UPower's name, if it has one: the battery history is kept under it
            name: battery.map_or_else(|| d.name.clone(), |b| b.name.clone()),
            kind: d.kind.clone(),
            bus: bus.into(),
            protocol: String::new(),
            has_battery: b.is_some(),
            battery_percent: b.and_then(|b| b.percentage).map_or(-1, i32::from),
            battery_level: b.and_then(|b| b.level_label).unwrap_or_default().to_string(),
            charging_status: b.map_or_else(|| "Unknown".into(), |b| b.charging.to_string()),
            external_power: false,
            features: Vec::new(),
        }
    }

    /// A gaming mouse only ratbagd knows: the helper does not list it.
    fn for_ratbag(d: &ratbag::RatbagDevice) -> Self {
        Self {
            id: d.id(),
            path: String::new(),
            device_idx: 0,
            name: d.name.clone(),
            kind: "Mouse".into(),
            bus: d.bus.into(),
            protocol: String::new(),
            has_battery: false,
            battery_percent: -1,
            battery_level: String::new(),
            charging_status: "Unknown".into(),
            external_power: false,
            features: Vec::new(),
        }
    }
}

/// A device of another brand: only its battery is known.
impl From<&upower::BatteryDevice> for DeviceSnapshot {
    fn from(d: &upower::BatteryDevice) -> Self {
        Self {
            id: d.id.clone(),
            path: String::new(),
            device_idx: 0,
            name: d.name.clone(),
            kind: d.kind.to_string(),
            bus: "Bluetooth".into(),
            protocol: String::new(),
            has_battery: d.has_battery(),
            battery_percent: d.battery.percentage.map_or(-1, i32::from),
            battery_level: d.battery.level_label.unwrap_or_default().to_string(),
            charging_status: d.battery.charging.to_string(),
            external_power: false,
            features: Vec::new(),
        }
    }
}

pub fn scan_conflicts() -> Vec<ConflictSnapshot> {
    detect_conflicting_daemons()
        .into_iter()
        .map(|c| ConflictSnapshot {
            pid: c.pid,
            name: c.name,
        })
        .collect()
}

pub struct WaslDbus {
    state: Arc<RwLock<DaemonState>>,
    events: UnboundedSender<Event>,
    /// The same connection the monitor uses for the root helper
    system_bus: Option<zbus::Connection>,
}

impl WaslDbus {
    async fn input_name(&self, device_id: &str) -> fdo::Result<String> {
        let state = self.state.read().await;
        let device = state.inputs.iter().find(|d| d.id == device_id);
        device
            .map(|d| d.name.clone())
            .ok_or_else(|| fdo::Error::InvalidArgs(format!("no such keyboard or mouse: {device_id}")))
    }

    async fn ratbag_path(&self, device_id: &str) -> Option<zbus::zvariant::OwnedObjectPath> {
        self.state.read().await.ratbag.get(device_id).cloned()
    }

    fn helper_bus(&self) -> fdo::Result<&zbus::Connection> {
        self.system_bus
            .as_ref()
            .ok_or_else(|| fdo::Error::Failed("no connection to the system bus".into()))
    }
}

/// Run device I/O off the async threads and turn its error into a D-Bus error.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> fdo::Result<T> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|e| fdo::Error::Failed(e.to_string()))?
        .map_err(fdo::Error::Failed)
}

fn from_json<T: serde::de::DeserializeOwned>(json: &str) -> fdo::Result<T> {
    serde_json::from_str(json).map_err(|e| fdo::Error::InvalidArgs(e.to_string()))
}

#[interface(name = "org.wasl.Daemon")]
impl WaslDbus {
    async fn list_devices(&self) -> Vec<DeviceSnapshot> {
        self.state.read().await.devices.clone()
    }

    async fn get_conflicts(&self) -> Vec<ConflictSnapshot> {
        self.state.read().await.conflicts.clone()
    }

    /// Why keyboards and mice of other brands are missing, or "" when the root helper answers.
    async fn get_input_helper_error(&self) -> String {
        self.state.read().await.input_helper_error.clone()
    }

    async fn refresh(
        &self,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> Vec<DeviceSnapshot> {
        let report = tokio::task::spawn_blocking(devices::scan)
            .await
            .unwrap_or_default();
        let conflicts = tokio::task::spawn_blocking(scan_conflicts)
            .await
            .unwrap_or_default();
        let mut devices: Vec<DeviceSnapshot> = report.devices.iter().map(Into::into).collect();

        {
            let mut guard = self.state.write().await;
            // This scan only looks for HID++ devices: keep the other brands until the monitor's next scan
            let others = guard
                .devices
                .iter()
                .filter(|d| d.id.starts_with(upower::ID_PREFIX) || d.id.starts_with(generic::ID_PREFIX));
            devices.extend(others.cloned());
            guard.devices = devices.clone();
            guard.conflicts = conflicts;
        }
        // The monitor sets up any device this scan found first
        let _ = self.events.send(Event::Rescan);
        let _ = Self::devices_changed(&emitter).await;
        devices
    }

    /// Light on solar devices: (device ID, lux, seconds since it was measured).
    async fn get_light_readings(&self) -> Vec<(String, u16, u64)> {
        let state = self.state.read().await;
        state
            .light
            .iter()
            .map(|(id, (lux, at))| (id.clone(), *lux, at.elapsed().unwrap_or_default().as_secs()))
            .collect()
    }

    async fn get_device_settings(&self, device_id: String) -> fdo::Result<String> {
        let settings = blocking(move || devices::read_settings(&device_id)).await?;
        serde_json::to_string(&settings).map_err(|e| fdo::Error::Failed(e.to_string()))
    }

    async fn set_dpi(&self, device_id: String, dpi: u16) -> fdo::Result<()> {
        blocking(move || devices::set_dpi(&device_id, dpi)).await
    }

    async fn set_smart_shift(
        &self,
        device_id: String,
        ratchet: bool,
        threshold: u8,
    ) -> fdo::Result<()> {
        blocking(move || devices::set_smart_shift(&device_id, ratchet, threshold)).await
    }

    async fn set_hires_wheel(
        &self,
        device_id: String,
        hires: bool,
        invert: bool,
    ) -> fdo::Result<()> {
        blocking(move || devices::set_hires_wheel(&device_id, hires, invert)).await
    }

    async fn set_thumb_wheel(
        &self,
        device_id: String,
        divert: bool,
        invert: bool,
    ) -> fdo::Result<()> {
        blocking(move || devices::set_thumb_wheel(&device_id, divert, invert)).await
    }

    async fn set_gesture_mappings(
        &self,
        device_id: String,
        gestures_json: String,
    ) -> fdo::Result<()> {
        let gestures: GestureMappings = from_json(&gestures_json)?;
        blocking(move || devices::set_gesture_mappings(&device_id, gestures)).await
    }

    async fn set_fn_inversion(&self, device_id: String, inverted: bool) -> fdo::Result<()> {
        blocking(move || devices::set_fn_inversion(&device_id, inverted)).await
    }

    async fn set_os_platform(&self, device_id: String, platform_idx: u8) -> fdo::Result<()> {
        blocking(move || devices::set_os_platform(&device_id, platform_idx)).await
    }

    async fn set_current_host(&self, device_id: String, host_idx: u8) -> fdo::Result<()> {
        blocking(move || devices::set_current_host(&device_id, host_idx)).await
    }

    async fn set_control_remap(
        &self,
        device_id: String,
        cid: u16,
        action_json: String,
    ) -> fdo::Result<()> {
        let action: RemapAction = from_json(&action_json)?;
        if matches!(action, RemapAction::Scroll { .. }) {
            return Err(fdo::Error::InvalidArgs("only keyboards and mice of any brand can scroll with a button".into()));
        }
        blocking(move || devices::set_control_remap(&device_id, cid, action)).await
    }

    /// Remaps of a keyboard or mouse of any brand, as JSON.
    async fn get_input_profile(&self, device_id: String) -> fdo::Result<String> {
        let name = self.input_name(&device_id).await?;
        serde_json::to_string(&generic::load(&name)).map_err(|e| fdo::Error::Failed(e.to_string()))
    }

    /// What a key or button of a keyboard or mouse of any brand does. `default` gives it back.
    async fn set_input_remap(&self, device_id: String, code: u16, action_json: String) -> fdo::Result<()> {
        let action: RemapAction = from_json(&action_json)?;
        generic::check(code, &action).map_err(fdo::Error::InvalidArgs)?;
        let name = self.input_name(&device_id).await?;
        let mut profile = generic::load(&name);
        if action == RemapAction::Default {
            profile.remaps.remove(&code);
        } else {
            profile.remaps.insert(code, action);
        }
        generic::save(&profile).map_err(|e| fdo::Error::Failed(format!("cannot save the profile file: {e}")))?;
        generic::apply(self.helper_bus()?, &device_id, &profile)
            .await
            .map_err(|e| fdo::Error::Failed(e.to_string()))
    }

    /// The buttons a mouse of any brand says it has, except the left one. Empty for keyboards.
    async fn list_input_buttons(&self, device_id: String) -> Vec<u16> {
        tokio::task::spawn_blocking(move || generic::mouse_buttons(&device_id)).await.unwrap_or_default()
    }

    /// The next key or button pressed on a keyboard or mouse of any brand; 0 after 15 seconds.
    async fn capture_input_key(&self, device_id: String) -> fdo::Result<u16> {
        let code = generic::capture(self.helper_bus()?, &device_id)
            .await
            .map_err(|e| fdo::Error::Failed(e.to_string()))?;
        Ok(code.unwrap_or(0))
    }

    /// What a gaming mouse stores in itself (DPI steps, report rate, lights), as JSON; "" when
    /// ratbagd does not know the device.
    async fn get_ratbag_settings(&self, device_id: String) -> fdo::Result<String> {
        let Some(path) = self.ratbag_path(&device_id).await else {
            return Ok(String::new());
        };
        let settings = ratbag::settings(self.helper_bus()?, &path.as_ref())
            .await
            .map_err(|e| fdo::Error::Failed(format!("cannot read the mouse's settings: {e}")))?;
        serde_json::to_string(&settings).map_err(|e| fdo::Error::Failed(e.to_string()))
    }

    /// Change one of them and write it to the mouse. JSON: a `ratbag::Change`.
    async fn set_ratbag(&self, device_id: String, change_json: String) -> fdo::Result<()> {
        let change: ratbag::Change = from_json(&change_json)?;
        let path = self
            .ratbag_path(&device_id)
            .await
            .ok_or_else(|| fdo::Error::InvalidArgs(format!("ratbagd does not know {device_id}")))?;
        ratbag::apply(self.helper_bus()?, &path.as_ref(), &change)
            .await
            .map_err(|e| fdo::Error::Failed(format!("cannot change the mouse's settings: {e}")))
    }

    async fn test_uinput_action(&self, action_json: String) -> fdo::Result<()> {
        let action: RemapAction = from_json(&action_json)?;
        blocking(move || {
            let mut vdev = uinput::VirtualInput::open().map_err(|e| e.to_string())?;
            vdev.execute_action(&action);
            Ok(())
        })
        .await
    }

    #[zbus(signal)]
    async fn devices_changed(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;
}

pub async fn emit_devices_changed(conn: &zbus::Connection) {
    if let Ok(iface) = conn
        .object_server()
        .interface::<_, WaslDbus>(OBJECT_PATH)
        .await
    {
        let _ = WaslDbus::devices_changed(iface.signal_emitter()).await;
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    wasl_hidpp::profiles::take_over_logilinux_files();
    let conflicts = scan_conflicts();
    if !conflicts.is_empty() {
        let names: Vec<String> = conflicts
            .iter()
            .map(|c| format!("{} ({})", c.name, c.pid))
            .collect();
        eprintln!("WARNING: Conflicting daemon(s) detected: {}", names.join(", "));
    }

    let state = Arc::new(RwLock::new(DaemonState {
        conflicts,
        ..Default::default()
    }));
    let (events, event_queue) = unbounded_channel();
    // For UPower and the root helper; without it, only the HID++ devices
    let system_bus = zbus::Connection::system().await.ok();

    // Claim the name first: a second daemon must stop here, before it touches any device
    let conn = zbus::connection::Builder::session()?
        .name("org.wasl.Daemon")?
        .allow_name_replacements(false)
        .replace_existing_names(false)
        .serve_at(
            OBJECT_PATH,
            WaslDbus {
                state: Arc::clone(&state),
                events: events.clone(),
                system_bus: system_bus.clone(),
            },
        )?
        .build()
        .await?;
    println!("wasld listening on session D-Bus (org.wasl.Daemon)");

    hotplug::spawn_hidraw_hotplug_monitor(events.clone());
    if let Some(bus) = system_bus.clone() {
        tokio::spawn(generic::run_commands(bus, Arc::clone(&state)));
    }
    Monitor::new(state, events, system_bus).run(conn, event_queue).await?;
    Ok(())
}
