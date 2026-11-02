# DGPL Permission Manager Runtime (Tier 2)

Standalone production runtime and user-space daemon for the DGPL Permission Manager architecture.

## Overview
- **Binary**: `dgpl-perm`
- **Architecture**: Liquid-Glass Slint UI + StatusNotifierItem System Tray + PipeWire & Direct Hardware Interceptor (`/proc/*/fd` + `SIGSTOP`).
- **Canonical Entity**: Durbhasi Gurukulam Private Limited (DGPL)

## Components
1. `src/main.rs`: CLI dispatcher and subcommand handler (`daemon`, `status`, `list`, `enable`, `disable`, `allow`, `deny`, `audit`, `reset`).
2. `src/daemon.rs`: Core daemon loop intercepting PipeWire stream requests and direct V4L2/ALSA device opens.
3. `src/tray.rs` & `src/tray_icons.rs`: StatusNotifierItem tray icon (Dynamic Shield, Green Privacy Dot, Red Warning Dot) with 1-click active stream blocking.
4. `src/prompt_ui.rs` & `ui/prompt.slint`: Android 14+ liquid-glass modal permission prompt dialog.
5. `systemd/dgpl-permission-manager.service`: Systemd user service unit.

## Installation & Running
```bash
cargo build --release
sudo install -m 755 ../target/release/dgpl-perm /usr/local/bin/dgpl-perm
systemctl --user enable --now dgpl-permission-manager.service
```

