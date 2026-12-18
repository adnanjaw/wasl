use std::fs;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConflictingProcess {
    pub pid: u32,
    pub name: String,
}

/// Not `ratbagd`: the .deb installs it for gaming mice, it starts when Wasl asks it for one, and it
/// changes a mouse only when a program asks it to.
const CONFLICTING_NAMES: &[&str] = &["solaar", "logid"];

/// Scan `/proc` for running Logitech/input daemons that may contend for `/dev/hidraw*`.
pub fn detect_conflicting_daemons() -> Vec<ConflictingProcess> {
    let Ok(entries) = fs::read_dir(Path::new("/proc")) else {
        return Vec::new();
    };

    let mut found = Vec::new();
    for entry in entries.flatten() {
        let fname = entry.file_name();
        let Ok(pid) = fname.to_string_lossy().parse::<u32>() else {
            continue;
        };

        let comm_path = entry.path().join("comm");
        if let Ok(comm) = fs::read_to_string(&comm_path) {
            let name = comm.trim();
            if CONFLICTING_NAMES.contains(&name) {
                found.push(ConflictingProcess {
                    pid,
                    name: name.to_string(),
                });
                continue;
            }
        }

        if let Ok(raw) = fs::read(entry.path().join("cmdline")) {
            if let Some(name) = conflicting_program(&raw) {
                found.push(ConflictingProcess {
                    pid,
                    name: name.to_string(),
                });
            }
        }
    }

    found
}

/// Solaar is a Python script, so its process is called `python3` and `solaar` is the first argument.
/// Other arguments do not count: `vim solaar.py` is not a conflict.
fn conflicting_program(cmdline: &[u8]) -> Option<&'static str> {
    cmdline
        .split(|&b| b == 0)
        .take(2)
        .filter_map(|arg| arg.rsplit(|&b| b == b'/').next())
        .find_map(|program| {
            CONFLICTING_NAMES
                .iter()
                .copied()
                .find(|name| name.as_bytes() == program)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_the_program_and_not_mere_mentions() {
        assert_eq!(conflicting_program(b"/usr/bin/python3\0/usr/bin/solaar\0-w\0"), Some("solaar"));
        assert_eq!(conflicting_program(b"/usr/bin/logid\0"), Some("logid"));
        assert_eq!(conflicting_program(b"vim\0/usr/share/solaar/keys.py\0"), None);
        assert_eq!(conflicting_program(b"sh\0-c\0grep solaar x\0"), None);
        assert_eq!(conflicting_program(b"/usr/bin/ratbagd\0"), None);
    }
}
