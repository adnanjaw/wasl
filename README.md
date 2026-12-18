<p align="center"><img src="apps/wasl-ui/src-tauri/icons/wasl.svg" width="128" alt="Wasl logo: the Arabic letter waw with a signal"></p>

# Wasl

**Wasl** (وصل, "connection") connects your mice, keyboards and headsets to Linux: battery for every Bluetooth device, buttons and settings for Logitech (more brands coming). It talks HID++ 2.0 directly to `/dev/hidraw*`, so it does not need Solaar, `logiops` or `ratbagd`.

## Install

For Ubuntu 22.04 or newer, Debian 12 or newer, and Linux Mint, Pop!_OS and others based on them (64-bit PCs):

```bash
wget https://github.com/adnanjaw/wasl/releases/latest/download/wasl_amd64.deb
sudo apt install ./wasl_amd64.deb
```

Then open **Wasl** from your apps menu. No need to log out: the background service starts right away. Closing the window keeps Wasl in the tray.

- **Update:** run the same two lines again. Your settings stay.
- **Remove:** `sudo apt remove wasl`. Your settings stay in `~/.config/wasl`.
- **Using Solaar or logiops?** Close them first: they change the same settings.
- **A notice about `_apt` while installing** is harmless.

All versions are on the [Releases](https://github.com/adnanjaw/wasl/releases) page.

## Build from source

```bash
make udev      # once: access without root (asks for your password)
make install   # Wasl in your apps menu, and the background daemon
```

Run `make install` again to update, or `make uninstall` to remove it (your settings stay). `make deb` builds the .deb in a Ubuntu 22.04 container (needs Docker).

`make start` runs the app from this folder without installing it, for development.

| Part | What it does |
|---|---|
| App | Change settings, back up and restore |
| Daemon | Remapped buttons, gestures and per-app rules; applies your settings again when a device reconnects; battery of Bluetooth devices of other brands |
| CLI | Inspect devices |

The app also works without the daemon, but then remapped buttons, gestures and app rules do nothing, and other brands are not shown.

**Other brands:**
- **Keyboards and mice of any brand**, also your laptop's: remap their keys and buttons to a shortcut, a command or scrolling (handy for a trackball without a wheel, like the Marble Mouse). A small root helper (`wasl-input`) does this; your other programs still cannot read what you type. See [docs/ROADMAP.md](docs/ROADMAP.md).
- **Gaming mice** (SteelSeries, Roccat, ASUS, Glorious and more): DPI steps, report rate and lights, through libratbag's `ratbagd`, which the package installs.
- **Every connected Bluetooth device** (headsets, mice, keyboards, phones), with its battery and history when it reports one.

## Per-app rules

| Desktop | Works for |
|---|---|
| X11 | All apps (needs `xprop`) |
| GNOME on Wayland | All apps, with the extension below. Without it: X11 apps only |
| Other Wayland desktops | X11 apps only |

To install the extension, click **Turn on** in the app (Buttons & Apps), then log out and in once. It shares only the name of the focused app, never window titles.

## Packages

```bash
make bundle   # .deb and .AppImage in apps/wasl-ui/src-tauri/target/release/bundle/
```

Building needs `libayatana-appindicator3-dev` (tray icon).

- **.deb**: includes the app, daemon, CLI, udev rule and GNOME extension. The daemon starts at the next login.
- **AppImage**: app only. Run `make udev` once, and `make install` for the daemon.
- **AUR** (`packaging/aur`): enable the daemon with `systemctl --user enable --now wasld`.

## Files

| Path in `~/.config/wasl/` | Content |
|---|---|
| `profiles/<device>.json` | Saved settings. A damaged file is reported, never overwritten |
| `backups/<device>.backup.json` | Your last backup |
| `backups/<device>.before-restore.json` | State just before the last restore |

The battery history is in `~/.local/share/wasl/battery/<device>.csv` (time, %, charging, lux). Older history comes from UPower. It stays on your computer.

## CLI and tests

```bash
make test
cargo run -p wasl-cli -- list       # connected devices
cargo run -p wasl-cli -- features   # HID++ feature table
cargo run -p wasl-cli -- battery    # battery status
journalctl --user -u wasld -f       # what the daemon is doing
```
