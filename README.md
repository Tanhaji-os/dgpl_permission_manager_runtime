# DGPL Permission Manager Runtime (Tier 2)

Standalone production runtime and user-space daemon for the DGPL Permission Manager architecture.

## Overview
- **Binary**: `dgpl-perm` (installed to `~/.local/bin/dgpl-perm` or `/usr/local/bin/dgpl-perm`)
- **Architecture**: OP Workstation Control Center Liquid-Glass Slint UI + StatusNotifierItem System Tray + Kernel Inotify & PipeWire Interceptor (`/dev/video*`, `/dev/snd/pcm*c` + `SIGSTOP`).
- **Resource Footprint**: **0.0% Idle CPU** via kernel inotify device character node gating (`libc::poll`), with <1ms reaction time.
- **Async UI Worker**: Decoupled asynchronous Slint prompt worker thread communicating via `mpsc::channel` with instant stream pre-muting.
- **4-Sensor Coverage**: Microphone, Camera, Location, and ScreenCast across Level 1 hardware killswitches and Level 2 app-level permission cards.
- **Storage**: SQLite in Write-Ahead Logging (WAL) Mode (`~/.config/dgpl/permissions.db`).
- **Canonical Corporate Entity**: Durbhasi Gurukulam Private Limited (DGPL).

---

## Components
1. `src/main.rs`: CLI dispatcher and subcommand handler (`status`, `probe`, `sensor`, `apps`, `manage`, `history`, `grant`, `revoke`, `audit`, `daemon`, `tray`).
2. `src/manager_ui.rs` & `ui/prompt.slint`: OP Workstation Control Center liquid-glass dashboard with `GlassCard` layout, dual-state color coding (`PREF-UI-002`), 1-click sensor controls across all 4 sensors, asynchronous re-detect button, and active stream monitoring.
3. `src/tray.rs` & `src/tray_icons.rs`: StatusNotifierItem tray icon (Dynamic Shield, Green Privacy Dot, Amber/Red Alert) with 1-click stream cut, app permission submenu, and GUI launcher.
4. `src/daemon.rs`: Core daemon loop intercepting PipeWire stream requests, kernel inotify device node watchers (`/dev/video*`, `/dev/snd/pcm*c`) with 0.0% idle CPU, asynchronous prompt worker with pre-muting and hardware audio un-mute interlock, and non-blocking single-instance lock (`/tmp/dgpl-perm.lock`).
5. `systemd/dgpl-permission-manager.service`: Systemd user service unit with graphical session target integration.
6. `~/.config/autostart/dgpl-permission-manager.desktop`: Graphical desktop login autostart entry.

---

## CLI & GUI Usage
```bash
# Open OP Permission Control Center (Liquid-Glass Slint GUI)
dgpl-perm manage
# or
dgpl-perm gui

# Empirically probe physical privacy sensor hardware across the host
dgpl-perm probe
# or JSON format
dgpl-perm probe --json

# Check live privacy indicator, active streams, and hardware switch status
dgpl-perm status

# List registered apps and their granular permissions in SQLite
dgpl-perm apps

# Toggle hardware sensor killswitches (Camera, Mic, Location, ScreenCast)
dgpl-perm sensor mic toggle
dgpl-perm sensor camera toggle --session

# Grant or revoke permissions (supports microphone, camera, location, screencast)
dgpl-perm grant com.brave.Browser microphone while-using
dgpl-perm grant org.gnome.cheese camera deny
dgpl-perm grant org.kde.qrca.wifi location ask
dgpl-perm revoke com.brave.Browser camera

# View privacy access timeline
dgpl-perm history 20
```

---

## Installation & Service Management
```bash
# Build production release binary
cargo build --release

# Install to system path
sudo install -m 755 ../target/release/dgpl-perm /usr/local/bin/dgpl-perm

# Start and enable user service
systemctl --user daemon-reload
systemctl --user enable --now dgpl-permission-manager.service
```
