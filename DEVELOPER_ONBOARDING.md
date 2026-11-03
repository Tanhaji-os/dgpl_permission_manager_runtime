# 🛡️ DGPL Permission Manager — Developer Onboarding & Architecture Guide

Welcome to the **DGPL Permission Manager** ecosystem. This guide provides complete end-to-end instructions for onboarding, building, running, and testing the system across **any Linux distribution and desktop environment**.

---

## 🏛️ 1. Architecture Overview (2-Tier Decoupled)

```
┌─────────────────────────────────────────────────────────────┐
│ Tier 2: dgpl_permission_manager_runtime                    │
│   • Binary: dgpl-perm (installed to /usr/local/bin)         │
│   • Slint Liquid-Glass Desktop GUI (dgpl-perm manage)       │
│   • StatusNotifierItem System Tray Applet                   │
│   • Background Privacy Daemon (PipeWire & inotify broker)   │
└──────────────────────────────┬──────────────────────────────┘
                               │ Imports via path / crates.io
┌──────────────────────────────▼──────────────────────────────┐
│ Tier 1: dgpl_permission_manager_core                       │
│   • SQLite WAL Audit & Token Ledger (permissions.db)        │
│   • Hardware Sensor Killswitches (Camera/Mic ACLs)          │
│   • GeoClue2 D-Bus Authorization Agent                      │
│   • One-Time Dynamic Token Generator & Expiry Engine        │
└─────────────────────────────────────────────────────────────┘
```

---

## 🚀 2. Quickstart Installation (1-Command)

### Automated Install:
```bash
# Clone both repositories side-by-side
git clone git@github.com:vk-alto-none/dgpl_permission_manager_core.git
git clone git@github.com:vk-alto-none/dgpl_permission_manager_runtime.git

cd dgpl_permission_manager_runtime

# 1-Command Universal Install (Auto-detects Arch, Ubuntu, Fedora, openSUSE)
./install.sh

# Or install in user-space only (Zero sudo, installs to ~/.local/bin)
./install.sh --user
```

---

## 📦 3. Manual Build & Distribution Prerequisites

If you prefer building manually without `./install.sh`:

### Arch Linux / Manjaro:
```bash
sudo pacman -S --needed base-devel fontconfig libxkbcommon wayland pkgconf pipewire
```

### Ubuntu / Debian / Linux Mint:
```bash
sudo apt-get update && sudo apt-get install -y build-essential pkg-config libfontconfig1-dev libxkbcommon-dev libwayland-dev libpipewire-0.3-dev
```

### Fedora / RHEL:
```bash
sudo dnf install -y gcc gcc-c++ fontconfig-devel libxkbcommon-devel wayland-devel pipewire-devel pkgconf-pkg-config
```

### Build Command:
```bash
cd dgpl_permission_manager_runtime
cargo build --release
sudo install -m 755 target/release/dgpl-perm /usr/local/bin/dgpl-perm
```

---

## 🖥️ 4. Running the System

### Open Permission Control Center (Liquid-Glass GUI):
```bash
dgpl-perm manage
# or
dgpl-perm gui
```

### Check Live Status in Terminal:
```bash
dgpl-perm status
```

### List App Permissions:
```bash
dgpl-perm apps
```

### Toggle Hardware Sensor Killswitches:
```bash
dgpl-perm sensor mic toggle
dgpl-perm sensor camera toggle
```

### Run Background Daemon Manually (Debug Mode):
```bash
dgpl-perm daemon
```

### Inspect Daemon Logs:
```bash
journalctl --user -u dgpl-permission-manager.service -f
```

---

## 🧪 5. Running Test Suites

Verify all 12-dimension edge-case tests in core:
```bash
cd ../dgpl_permission_manager_core
cargo test
```

---

## 🛡️ 6. Multi-DE & Multi-Backend Compatibility Notes

- **KDE Plasma**: Native StatusNotifierItem tray with dynamic privacy dot and 1-click stream cut.
- **GNOME**: Ensure AppIndicator/KStatusNotifierItem extension is enabled for tray icons; otherwise desktop notifications (`notify-send`) are used.
- **Wayland (wlroots: Hyprland, Sway)**: Uses Waybar or tray host via StatusNotifierItem protocol.
- **X11**: Fully supported via Slint software or OpenGL renderer and X11 tray.
- **Audio Server**: Optimized for PipeWire (`WirePlumber`). Falls back gracefully on PulseAudio systems.
