#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod apps;
mod single_instance;

use std::collections::HashSet;
use std::future::Future;
use std::sync::{Mutex, OnceLock};

use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use tauri::{
    menu::{Menu, MenuItem},
    tray::TrayIconBuilder,
    AppHandle, Emitter, Manager, WindowEvent,
};
use zbus::{proxy, zvariant::Type};

use wasl_hidpp::{detect_conflicting_daemons, discover_hidraw_devices};
use wasl_hidpp::devices::{self, DeviceKey, ScannedDevice};
use wasl_hidpp::history::{self, BatteryPoint, Trend};
use wasl_hidpp::profiles::{
    read_profile, update_profile, AppProfileRule, DeviceProfile, GestureMappings, ProfileSettings,
    RemapAction,
};
use wasl_hidpp::settings::{ControlInfo, DeviceSettingsSnapshot};

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct FeatureView {
    pub index: u8,
    pub id: u16,
    pub name: String,
    pub version: u8,
    pub hidden: bool,
    pub obsolete: bool,
    pub engineering: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct DeviceView {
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
    pub features: Vec<FeatureView>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct ConflictView {
    pub pid: u32,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DashboardPayload {
    pub daemon_connected: bool,
    pub devices: Vec<DeviceView>,
    pub conflicts: Vec<ConflictView>,
    /// Connected devices we may not open, because the udev rule is missing.
    pub inaccessible: Vec<String>,
    /// Why keyboards and mice of other brands are missing, or "" when the root helper answers.
    pub input_helper_error: String,
    pub light: Vec<LightReading>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LightReading {
    device_id: String,
    lux: u16,
    seconds_ago: u64,
}

#[proxy(
    interface = "org.wasl.Daemon",
    default_service = "org.wasl.Daemon",
    default_path = "/org/wasl/Daemon"
)]
trait WaslDaemon {
    async fn list_devices(&self) -> zbus::Result<Vec<DeviceView>>;
    async fn get_conflicts(&self) -> zbus::Result<Vec<ConflictView>>;
    async fn get_input_helper_error(&self) -> zbus::Result<String>;
    async fn refresh(&self) -> zbus::Result<Vec<DeviceView>>;
    async fn get_light_readings(&self) -> zbus::Result<Vec<(String, u16, u64)>>;
    async fn get_device_settings(&self, device_id: &str) -> zbus::Result<String>;
    async fn set_dpi(&self, device_id: &str, dpi: u16) -> zbus::Result<()>;
    async fn set_smart_shift(&self, device_id: &str, ratchet: bool, threshold: u8) -> zbus::Result<()>;
    async fn set_hires_wheel(&self, device_id: &str, hires: bool, invert: bool) -> zbus::Result<()>;
    async fn set_thumb_wheel(&self, device_id: &str, divert: bool, invert: bool) -> zbus::Result<()>;
    async fn set_gesture_mappings(&self, device_id: &str, gestures_json: &str) -> zbus::Result<()>;
    async fn set_fn_inversion(&self, device_id: &str, inverted: bool) -> zbus::Result<()>;
    async fn set_os_platform(&self, device_id: &str, platform_idx: u8) -> zbus::Result<()>;
    async fn set_current_host(&self, device_id: &str, host_idx: u8) -> zbus::Result<()>;
    async fn set_control_remap(&self, device_id: &str, cid: u16, action_json: &str) -> zbus::Result<()>;
    async fn get_input_profile(&self, device_id: &str) -> zbus::Result<String>;
    async fn set_input_remap(&self, device_id: &str, code: u16, action_json: &str) -> zbus::Result<()>;
    async fn capture_input_key(&self, device_id: &str) -> zbus::Result<u16>;
    async fn list_input_buttons(&self, device_id: &str) -> zbus::Result<Vec<u16>>;
    async fn get_ratbag_settings(&self, device_id: &str) -> zbus::Result<String>;
    async fn set_ratbag(&self, device_id: &str, change_json: &str) -> zbus::Result<()>;
    #[zbus(signal)]
    fn devices_changed(&self) -> zbus::Result<()>;
}

impl From<&ScannedDevice> for DeviceView {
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
                .map(|f| FeatureView {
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

/// Scan without the daemon, applying the saved profile to each new connection.
fn direct_scan_devices() -> Vec<DeviceView> {
    static APPLIED: OnceLock<Mutex<HashSet<DeviceKey>>> = OnceLock::new();
    let mut applied = APPLIED.get_or_init(Default::default).lock().unwrap();

    let devices = devices::scan().devices;
    applied.retain(|key| devices.iter().any(|d| d.key == *key));
    for device in &devices {
        if !applied.contains(&device.key) && devices::apply_saved_profile(device).is_ok() {
            applied.insert(device.key.clone());
        }
    }
    devices.iter().map(Into::into).collect()
}

fn direct_scan_conflicts() -> Vec<ConflictView> {
    detect_conflicting_daemons()
        .into_iter()
        .map(|c| ConflictView {
            pid: c.pid,
            name: c.name,
        })
        .collect()
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|e| e.to_string())?
}

/// Whether the call failed because no (recent enough) daemon is running, not because it said no.
fn daemon_is_missing(error: &zbus::Error) -> bool {
    use zbus::fdo;
    let name = match error {
        zbus::Error::MethodError(name, _, _) => name.as_str(),
        zbus::Error::FDO(e) => {
            return matches!(
                **e,
                fdo::Error::ServiceUnknown(_)
                    | fdo::Error::NameHasNoOwner(_)
                    | fdo::Error::UnknownMethod(_)
                    | fdo::Error::NoReply(_)
                    // D-Bus tried to start it, and that failed
                    | fdo::Error::SpawnChildExited(_)
                    | fdo::Error::SpawnFailed(_)
                    | fdo::Error::SpawnExecFailed(_)
                    | fdo::Error::SpawnServiceNotFound(_)
                    | fdo::Error::TimedOut(_)
                    | fdo::Error::Timeout(_)
            )
        }
        zbus::Error::InputOutput(_) => return true,
        _ => return false,
    };
    name.starts_with("org.freedesktop.DBus.Error.Spawn.")
        || [
            "org.freedesktop.DBus.Error.ServiceUnknown",
            "org.freedesktop.DBus.Error.NameHasNoOwner",
            "org.freedesktop.DBus.Error.UnknownMethod",
            "org.freedesktop.DBus.Error.NoReply",
            "org.freedesktop.DBus.Error.TimedOut",
        ]
        .contains(&name)
}

/// Let the daemon do it, or do it ourselves when there is no daemon.
async fn via_daemon<T, C, F>(
    call: C,
    direct: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String>
where
    T: Send + 'static,
    C: FnOnce(WaslDaemonProxy<'static>) -> F,
    F: Future<Output = zbus::Result<T>>,
{
    if let Ok(conn) = zbus::Connection::session().await {
        if let Ok(proxy) = WaslDaemonProxy::new(&conn).await {
            match call(proxy).await {
                Err(e) if daemon_is_missing(&e) => {}
                result => return result.map_err(|e| e.to_string()),
            }
        }
    }
    blocking(direct).await
}

async fn load_dashboard(rescan: bool) -> Result<DashboardPayload, String> {
    let (daemon_connected, devices, conflicts, light, input_helper_error) = via_daemon(
        |daemon| async move {
            let devices = if rescan {
                daemon.refresh().await?
            } else {
                daemon.list_devices().await?
            };
            let conflicts = daemon.get_conflicts().await?;
            // Not worth failing for: a daemon from before this existed does not have it
            let light = daemon.get_light_readings().await.unwrap_or_default();
            let input_helper_error = daemon.get_input_helper_error().await.unwrap_or_default();
            Ok((true, devices, conflicts, light, input_helper_error))
        },
        || Ok((false, direct_scan_devices(), direct_scan_conflicts(), Vec::new(), String::new())),
    )
    .await?;
    let inaccessible = blocking(|| Ok(devices::inaccessible_devices())).await?;

    Ok(DashboardPayload {
        daemon_connected,
        devices,
        conflicts,
        inaccessible,
        input_helper_error,
        light: light
            .into_iter()
            .map(|(device_id, lux, seconds_ago)| LightReading {
                device_id,
                lux,
                seconds_ago,
            })
            .collect(),
    })
}

#[tauri::command]
async fn get_dashboard_state() -> Result<DashboardPayload, String> {
    load_dashboard(false).await
}

#[tauri::command]
async fn refresh_dashboard() -> Result<DashboardPayload, String> {
    load_dashboard(true).await
}

#[tauri::command]
async fn get_device_settings(device_id: String) -> Result<DeviceSettingsSnapshot, String> {
    let id = device_id.clone();
    let json = via_daemon(
        |daemon| async move { daemon.get_device_settings(&id).await },
        move || {
            let settings = devices::read_settings(&device_id)?;
            serde_json::to_string(&settings).map_err(|e| e.to_string())
        },
    )
    .await?;
    serde_json::from_str(&json).map_err(|e| e.to_string())
}

#[tauri::command]
async fn get_device_controls(device_id: String) -> Result<Vec<ControlInfo>, String> {
    blocking(move || devices::read_controls(&device_id)).await
}

#[tauri::command]
async fn set_dpi(device_id: String, dpi: u16) -> Result<(), String> {
    let id = device_id.clone();
    via_daemon(
        |daemon| async move { daemon.set_dpi(&id, dpi).await },
        move || devices::set_dpi(&device_id, dpi),
    )
    .await
}

#[tauri::command]
async fn set_smart_shift(device_id: String, ratchet: bool, threshold: u8) -> Result<(), String> {
    let id = device_id.clone();
    via_daemon(
        |daemon| async move { daemon.set_smart_shift(&id, ratchet, threshold).await },
        move || devices::set_smart_shift(&device_id, ratchet, threshold),
    )
    .await
}

#[tauri::command]
async fn set_hires_wheel(device_id: String, hires: bool, invert: bool) -> Result<(), String> {
    let id = device_id.clone();
    via_daemon(
        |daemon| async move { daemon.set_hires_wheel(&id, hires, invert).await },
        move || devices::set_hires_wheel(&device_id, hires, invert),
    )
    .await
}

#[tauri::command]
async fn set_thumb_wheel(device_id: String, divert: bool, invert: bool) -> Result<(), String> {
    let id = device_id.clone();
    via_daemon(
        |daemon| async move { daemon.set_thumb_wheel(&id, divert, invert).await },
        move || devices::set_thumb_wheel(&device_id, divert, invert),
    )
    .await
}

#[tauri::command]
async fn set_gesture_mappings(
    device_id: String,
    gestures: GestureMappings,
) -> Result<(), String> {
    let json = serde_json::to_string(&gestures).map_err(|e| e.to_string())?;
    let id = device_id.clone();
    via_daemon(
        |daemon| async move { daemon.set_gesture_mappings(&id, &json).await },
        move || devices::set_gesture_mappings(&device_id, gestures),
    )
    .await
}

#[tauri::command]
async fn set_fn_inversion(device_id: String, inverted: bool) -> Result<(), String> {
    let id = device_id.clone();
    via_daemon(
        |daemon| async move { daemon.set_fn_inversion(&id, inverted).await },
        move || devices::set_fn_inversion(&device_id, inverted),
    )
    .await
}

#[tauri::command]
async fn set_os_platform(device_id: String, platform_idx: u8) -> Result<(), String> {
    let id = device_id.clone();
    via_daemon(
        |daemon| async move { daemon.set_os_platform(&id, platform_idx).await },
        move || devices::set_os_platform(&device_id, platform_idx),
    )
    .await
}

#[tauri::command]
async fn set_current_host(device_id: String, host_idx: u8) -> Result<(), String> {
    let id = device_id.clone();
    via_daemon(
        |daemon| async move { daemon.set_current_host(&id, host_idx).await },
        move || devices::set_current_host(&device_id, host_idx),
    )
    .await
}

#[tauri::command]
async fn set_control_remap(
    device_id: String,
    cid: u16,
    action: RemapAction,
) -> Result<(), String> {
    let json = serde_json::to_string(&action).map_err(|e| e.to_string())?;
    let id = device_id.clone();
    via_daemon(
        |daemon| async move { daemon.set_control_remap(&id, cid, &json).await },
        move || devices::set_control_remap(&device_id, cid, action),
    )
    .await
}

/// Keyboards and mice of any brand: only through the daemon, which talks to the root helper.
async fn daemon() -> Result<WaslDaemonProxy<'static>, String> {
    let conn = zbus::Connection::session().await.map_err(|e| e.to_string())?;
    WaslDaemonProxy::new(&conn).await.map_err(|e| e.to_string())
}

#[tauri::command]
async fn get_input_profile(device_id: String) -> Result<serde_json::Value, String> {
    let json = daemon().await?.get_input_profile(&device_id).await.map_err(|e| e.to_string())?;
    serde_json::from_str(&json).map_err(|e| e.to_string())
}

#[tauri::command]
async fn set_input_remap(device_id: String, code: u16, action: RemapAction) -> Result<(), String> {
    let json = serde_json::to_string(&action).map_err(|e| e.to_string())?;
    daemon().await?.set_input_remap(&device_id, code, &json).await.map_err(|e| e.to_string())
}

/// The buttons a mouse of any brand says it has, except the left one.
#[tauri::command]
async fn list_input_buttons(device_id: String) -> Result<Vec<u16>, String> {
    daemon().await?.list_input_buttons(&device_id).await.map_err(|e| e.to_string())
}

/// What a gaming mouse stores in itself (DPI steps, report rate, lights); None when ratbagd does not
/// know it.
#[tauri::command]
async fn get_ratbag_settings(device_id: String) -> Result<Option<serde_json::Value>, String> {
    let json = daemon().await?.get_ratbag_settings(&device_id).await.map_err(|e| e.to_string())?;
    if json.is_empty() {
        return Ok(None);
    }
    serde_json::from_str(&json).map(Some).map_err(|e| e.to_string())
}

#[tauri::command]
async fn set_ratbag(device_id: String, change: serde_json::Value) -> Result<(), String> {
    daemon().await?.set_ratbag(&device_id, &change.to_string()).await.map_err(|e| e.to_string())
}

#[tauri::command]
async fn capture_input_key(device_id: String) -> Result<u16, String> {
    daemon().await?.capture_input_key(&device_id).await.map_err(|e| e.to_string())
}

#[tauri::command]
async fn get_device_profile(device_name: String) -> Result<DeviceProfile, String> {
    let profile = read_profile(&device_name).map_err(|e| e.to_string())?;
    Ok(profile.unwrap_or_else(|| DeviceProfile::blank(&device_name)))
}

#[tauri::command]
async fn add_app_rule(
    device_name: String,
    app_match: String,
    dpi: Option<u16>,
    fn_inverted: Option<bool>,
) -> Result<DeviceProfile, String> {
    update_profile(&device_name, |p| {
        p.app_rules.retain(|r| r.app_match != app_match);
        p.app_rules.push(AppProfileRule {
            app_match,
            settings: ProfileSettings {
                dpi,
                fn_inverted,
                ..Default::default()
            },
        });
    })
    .map_err(|e| e.to_string())
}

#[tauri::command]
async fn remove_app_rule(device_name: String, app_match: String) -> Result<DeviceProfile, String> {
    update_profile(&device_name, |p| {
        p.app_rules.retain(|r| r.app_match != app_match);
    })
    .map_err(|e| e.to_string())
}

#[derive(Serialize)]
struct BatteryHistory {
    points: Vec<BatteryPoint>,
    trend: Option<Trend>,
}

#[tauri::command]
async fn battery_history(
    device_id: String,
    device_name: String,
    days: u64,
) -> Result<BatteryHistory, String> {
    blocking(move || {
        // Other brands come from UPower, with their Bluetooth address in the ID
        let bluetooth = |address: &str| address.len() >= 17 && address[..17].split(':').count() == 6;
        let uniq = match device_id.strip_prefix("bluetooth:") {
            Some(address) => address.to_string(),
            // A keyboard or mouse of any brand: its Bluetooth address starts its ID, if it has one
            None if device_id.starts_with("input:") => {
                let place = &device_id["input:".len()..];
                if bluetooth(place) { place[..17].to_string() } else { String::new() }
            }
            None => {
                let (path, _) = devices::parse_device_id(&device_id)?;
                // Devices behind a receiver share its address, so that cannot tell them apart
                discover_hidraw_devices()
                    .unwrap_or_default()
                    .into_iter()
                    .find(|ep| ep.path == path && !ep.is_receiver)
                    .map(|ep| ep.uniq)
                    .unwrap_or_default()
            }
        };
        let all = history::read(&device_name, &uniq);
        let now = std::time::UNIX_EPOCH
            .elapsed()
            .map_err(|e| e.to_string())?
            .as_secs();
        Ok(BatteryHistory {
            points: history::for_graph(&all, now, days),
            trend: history::trend(&all, now),
        })
    })
    .await
}

#[tauri::command]
async fn list_apps() -> Result<Vec<apps::InstalledApp>, String> {
    blocking(|| Ok(apps::installed_apps())).await
}

#[tauri::command]
async fn app_detection() -> &'static str {
    apps::detection().await
}

#[tauri::command]
async fn enable_app_detection() -> Result<&'static str, String> {
    blocking(apps::enable_extension).await?;
    Ok(apps::detection().await)
}

#[tauri::command]
async fn backup_device_config(device_id: String) -> Result<String, String> {
    blocking(move || devices::backup(&device_id).map(|path| path.display().to_string())).await
}

#[tauri::command]
async fn restore_device_backup(device_id: String) -> Result<(), String> {
    blocking(move || devices::restore(&device_id)).await
}

/// Tell the window right away when the daemon reports a change. Also works when the daemon starts
/// or restarts later.
async fn forward_device_changes(app: AppHandle) -> zbus::Result<()> {
    let conn = zbus::Connection::session().await?;
    let daemon = WaslDaemonProxy::new(&conn).await?;
    let mut changes = daemon.receive_devices_changed().await?;
    while changes.next().await.is_some() {
        let _ = app.emit("devices-changed", ());
    }
    Ok(())
}

fn main() {
    if tauri::async_runtime::block_on(single_instance::show_running_app()) {
        return;
    }
    // Before anything reads settings: the daemon may not have started yet
    wasl_hidpp::profiles::take_over_logilinux_files();

    tauri::Builder::default()
        .setup(|app| {
            let show_item = MenuItem::with_id(app, "show", "Show / Hide Wasl", true, None::<&str>)?;
            let quit_item = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show_item, &quit_item])?;

            let mut tray_builder = TrayIconBuilder::new()
                .menu(&menu)
                .tooltip("Wasl")
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "show" => {
                        if let Some(win) = app.get_webview_window("main") {
                            if win.is_visible().unwrap_or(false) {
                                let _ = win.hide();
                            } else {
                                single_instance::show_window(app);
                            }
                        }
                    }
                    "quit" => {
                        app.exit(0);
                    }
                    _ => {}
                });

            if let Some(icon) = app.default_window_icon().cloned() {
                tray_builder = tray_builder.icon(icon);
            }
            let _tray = tray_builder.build(app)?;

            match tauri::async_runtime::block_on(single_instance::listen(app.handle().clone())) {
                Ok(connection) => {
                    app.manage(connection);
                }
                Err(e) => eprintln!("a second copy can be started: {e}"),
            }

            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                if let Err(e) = forward_device_changes(handle).await {
                    eprintln!("no live updates from the daemon: {e}");
                }
            });
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                let _ = window.hide();
                api.prevent_close();
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_dashboard_state,
            refresh_dashboard,
            get_device_settings,
            get_device_controls,
            set_dpi,
            set_smart_shift,
            set_hires_wheel,
            set_thumb_wheel,
            set_gesture_mappings,
            set_fn_inversion,
            set_os_platform,
            set_current_host,
            set_control_remap,
            get_input_profile,
            get_ratbag_settings,
            list_input_buttons,
            set_ratbag,
            set_input_remap,
            capture_input_key,
            get_device_profile,
            add_app_rule,
            remove_app_rule,
            battery_history,
            list_apps,
            app_detection,
            enable_app_detection,
            backup_device_config,
            restore_device_backup
        ])
        .run(tauri::generate_context!())
        .expect("error while running Wasl");
}
