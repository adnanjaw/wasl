use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::lock::FileLock;

/// Control ID of the MX gesture button. It is driven by `GestureMappings`, not by `remaps`.
pub const GESTURE_BUTTON_CID: u16 = 195;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RemapAction {
    Default,
    KeyCombo { keys: Vec<String> },
    Command { cmd: String },
    /// The key or button does nothing at all
    Disabled,
    /// Turns the scroll wheel this many notches: up when positive. Held, it keeps scrolling.
    /// Only keyboards and mice of any brand do this, through their helper.
    Scroll { amount: i32 },
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GestureMappings {
    pub tap: Option<RemapAction>,
    pub up: Option<RemapAction>,
    pub down: Option<RemapAction>,
    pub left: Option<RemapAction>,
    pub right: Option<RemapAction>,
}

impl GestureMappings {
    pub fn is_active(&self) -> bool {
        [&self.tap, &self.up, &self.down, &self.left, &self.right]
            .iter()
            .any(|a| a.is_some())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileSettings {
    pub dpi: Option<u16>,
    pub smart_shift_ratchet: Option<bool>,
    pub smart_shift_threshold: Option<u8>,
    pub hires_wheel: Option<bool>,
    pub invert_scroll: Option<bool>,
    pub invert_thumb_wheel: Option<bool>,
    pub fn_inverted: Option<bool>,
    pub os_platform: Option<u8>,
    #[serde(default)]
    pub remaps: HashMap<u16, RemapAction>,
    #[serde(default)]
    pub gestures: GestureMappings,
}

impl ProfileSettings {
    /// Whether the daemon must receive this control's events instead of the OS.
    pub fn diverts(&self, cid: u16) -> bool {
        if cid == GESTURE_BUTTON_CID {
            return self.gestures.is_active();
        }
        self.remaps
            .get(&cid)
            .is_some_and(|a| !matches!(a, RemapAction::Default))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppProfileRule {
    pub app_match: String,
    pub settings: ProfileSettings,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceProfile {
    pub device_name: String,
    pub default_settings: ProfileSettings,
    #[serde(default)]
    pub app_rules: Vec<AppProfileRule>,
}

impl DeviceProfile {
    pub fn blank(device_name: &str) -> Self {
        Self {
            device_name: device_name.to_string(),
            ..Default::default()
        }
    }
}

#[derive(Debug, Error)]
pub enum ProfileError {
    #[error("Profile file {path} is damaged and was left untouched, fix or delete it: {source}")]
    Damaged {
        path: String,
        #[source]
        source: serde_json::Error,
    },
    #[error("Cannot access profile {path}: {source}")]
    Io {
        path: String,
        #[source]
        source: std::io::Error,
    },
}

fn io_error(path: &Path, source: std::io::Error) -> ProfileError {
    ProfileError::Io {
        path: path.display().to_string(),
        source,
    }
}

fn config_home() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(|| PathBuf::from("/tmp"))
}

fn data_home() -> Option<PathBuf> {
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
}

fn config_dir() -> PathBuf {
    config_home().join("wasl")
}

/// Where the battery history is kept.
pub fn data_dir() -> Option<PathBuf> {
    Some(data_home()?.join("wasl"))
}

/// Wasl was called LogiLinux before 0.3.0. Takes over its settings, backups and battery history,
/// once: nothing is moved where Wasl already has files.
pub fn take_over_logilinux_files() {
    let mut moves = vec![(config_home().join("logilinux"), config_dir())];
    if let Some(data) = data_home() {
        moves.push((data.join("logilinux"), data.join("wasl")));
    }
    for (old, new) in moves {
        match move_once(&old, &new) {
            Ok(true) => eprintln!("moved {} to {}", old.display(), new.display()),
            Ok(false) => {}
            Err(e) => eprintln!("cannot move {} to {}: {e}", old.display(), new.display()),
        }
    }
}

fn move_once(old: &Path, new: &Path) -> std::io::Result<bool> {
    if !old.is_dir() || new.exists() {
        return Ok(false);
    }
    fs::rename(old, new)?;
    Ok(true)
}

pub fn profiles_dir() -> PathBuf {
    config_dir().join("profiles")
}

pub fn backups_dir() -> PathBuf {
    config_dir().join("backups")
}

/// File name (without extension) for a device's profile and backup.
pub fn file_slug(device_name: &str) -> String {
    device_name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' })
        .collect()
}

/// Replace `path` in one step, so a reader or a crash never sees a half-written file.
pub fn write_atomic(path: &Path, contents: &str) -> std::io::Result<()> {
    let dir = path.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(dir)?;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let tmp = dir.join(format!(".{name}.{}.tmp", std::process::id()));

    let result = File::create(&tmp)
        .and_then(|mut f| {
            f.write_all(contents.as_bytes())?;
            f.sync_all()
        })
        .and_then(|()| fs::rename(&tmp, path));
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

fn read_profile_in(dir: &Path, device_name: &str) -> Result<Option<DeviceProfile>, ProfileError> {
    let path = dir.join(format!("{}.json", file_slug(device_name)));
    let data = match fs::read_to_string(&path) {
        Ok(data) => data,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(io_error(&path, e)),
    };
    serde_json::from_str(&data)
        .map(Some)
        .map_err(|source| ProfileError::Damaged {
            path: path.display().to_string(),
            source,
        })
}

fn update_profile_in(
    dir: &Path,
    device_name: &str,
    change: impl FnOnce(&mut DeviceProfile),
) -> Result<DeviceProfile, ProfileError> {
    fs::create_dir_all(dir).map_err(|e| io_error(dir, e))?;

    // The app and the daemon both write profiles: hold the lock from read to write.
    let lock_path = dir.join(".lock");
    let lock_file = File::create(&lock_path).map_err(|e| io_error(&lock_path, e))?;
    let _lock = FileLock::acquire(&lock_file, Duration::from_secs(5))
        .ok_or_else(|| io_error(&lock_path, ErrorKind::TimedOut.into()))?;

    let mut profile =
        read_profile_in(dir, device_name)?.unwrap_or_else(|| DeviceProfile::blank(device_name));
    change(&mut profile);

    let path = dir.join(format!("{}.json", file_slug(device_name)));
    let json = serde_json::to_string_pretty(&profile).map_err(|e| io_error(&path, e.into()))?;
    write_atomic(&path, &json).map_err(|e| io_error(&path, e))?;
    Ok(profile)
}

/// Read a saved profile. `Ok(None)` means there is none yet; a damaged file is an error.
pub fn read_profile(device_name: &str) -> Result<Option<DeviceProfile>, ProfileError> {
    read_profile_in(&profiles_dir(), device_name)
}

/// Read a saved profile for use at runtime, logging (not hiding) a damaged file.
pub fn load_profile(device_name: &str) -> Option<DeviceProfile> {
    read_profile(device_name).unwrap_or_else(|e| {
        eprintln!("{e}");
        None
    })
}

/// Change a saved profile, creating it if needed. Refuses to overwrite a damaged file.
pub fn update_profile(
    device_name: &str,
    change: impl FnOnce(&mut DeviceProfile),
) -> Result<DeviceProfile, ProfileError> {
    update_profile_in(&profiles_dir(), device_name, change)
}

#[cfg(test)]
mod tests {
    #[test]
    fn takes_over_old_files_once_and_never_overwrites() {
        let dir = std::env::temp_dir().join(format!("wasl-move-{}", std::process::id()));
        let (old, new) = (dir.join("logilinux"), dir.join("wasl"));
        std::fs::create_dir_all(old.join("profiles")).unwrap();
        std::fs::write(old.join("profiles/k980.json"), "{}").unwrap();

        assert!(super::move_once(&old, &new).unwrap());
        assert!(new.join("profiles/k980.json").exists() && !old.exists());
        assert!(!super::move_once(&old, &new).unwrap(), "nothing left to move");

        std::fs::create_dir_all(&old).unwrap();
        assert!(!super::move_once(&old, &new).unwrap(), "Wasl's own files win");
        assert!(old.exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("wasl-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn damaged_profile_is_never_overwritten() {
        let dir = temp_dir("damaged");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("mx_master.json");
        fs::write(&path, "{ \"device_name\": \"MX Mas").unwrap();

        let err = update_profile_in(&dir, "MX Master", |p| p.default_settings.dpi = Some(800));
        assert!(matches!(err, Err(ProfileError::Damaged { .. })));
        assert_eq!(fs::read_to_string(&path).unwrap(), "{ \"device_name\": \"MX Mas");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn parallel_updates_keep_each_others_changes() {
        let dir = temp_dir("parallel");
        std::thread::scope(|s| {
            for cid in 0..16u16 {
                let dir = &dir;
                s.spawn(move || {
                    update_profile_in(dir, "MX Master", |p| {
                        p.default_settings.remaps.insert(cid, RemapAction::Default);
                    })
                    .unwrap();
                });
            }
        });
        let saved = read_profile_in(&dir, "MX Master").unwrap().unwrap();
        assert_eq!(saved.default_settings.remaps.len(), 16);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn gesture_button_diverts_only_for_gestures() {
        let mut s = ProfileSettings::default();
        let copy = RemapAction::KeyCombo {
            keys: vec!["Ctrl".into(), "C".into()],
        };
        s.remaps.insert(82, RemapAction::Default);
        s.remaps.insert(83, copy.clone());
        s.remaps.insert(GESTURE_BUTTON_CID, copy.clone());
        assert!(!s.diverts(82));
        assert!(s.diverts(83));
        assert!(!s.diverts(GESTURE_BUTTON_CID));
        s.gestures.up = Some(copy);
        assert!(s.diverts(GESTURE_BUTTON_CID));
    }
}
