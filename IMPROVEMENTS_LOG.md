# 🛡️ DGPL PERMISSION MANAGER RUNTIME — IMPROVEMENTS LOG
<!-- Continuous Architectural Improvement Log & Postmortem SSOT -->
<!-- Authority: DGPL-LAW-TRUTH-001 / Rule 08 / DGPL-LAW-DESK-001 -->

## [2026-11-04] Runtime v1.2: Dynamic Hardware Adaptation, Missing-Device UI Handling & Sensor Probe Engine

### 1. Problem & Operational Bottlenecks
1. **Misleading Hardware Indicators on Laptops/Desktops Without Webcams**:
   - The Slint UI and CLI `status` previously presented Webcam toggles as available even if no physical camera was attached to the workstation. Toggling missing hardware attempted unnecessary ACL manipulations.
2. **Missing Real-Time Hardware Re-Detection**:
   - Users plugging in external USB webcams, audio interfaces, or wireless headsets had no way to trigger a live hardware re-probe without completely restarting the daemon.
3. **Absence of Dedicated Hardware Diagnostic CLI**:
   - Diagnosing privacy device status required running multiple manual commands (`ls /dev/video*`, `wpctl status`, `aplay -l`, `systemctl status geoclue`).

---

### 2. Solutions & Architecture Delivered
1. **Adaptive Missing-Device Slint UI (`ui/prompt.slint` & `src/manager_ui.rs`)**:
   - Sensor cards dynamically display authentic hardware model names (e.g. `Ryzen HD Audio Controller Digital Microphone`, `V4L2 Video Capture Device`).
   - Missing or inactive sensors render amber warning badges (`⚠️ No Webcam Detected`, `⚠️ No Microphone Detected`, `⚠️ Location Inactive`) and disable interaction toggles with `"Not Present"` buttons.
   - Added `"🔄 Re-detect Sensors"` header button with debounced asynchronous thread execution and live probing state animation.
2. **Dedicated CLI Probe Command (`src/cli.rs`)**:
   - Added `dgpl-perm probe` and `dgpl-perm hardware` (supporting `--json`) outputting comprehensive hardware telemetry: active OS user, display server, camera, microphone, location provider, and screencast backend.
   - Enhanced `dgpl-perm status` with dynamic hardware model names and `[ NOT INSTALLED / NO WEBCAM ]` badges.
3. **Automated Post-Installation Hardware Probe (`install.sh`)**:
   - Added Step 4.5 in `install.sh` executing an empirical hardware probe immediately after binary installation.

---

## [2026-11-04] Runtime v1.1: Boot Tray Resiliency, Display Forwarding Sanitization & Desktop Integration

### 1. Problem & Operational Bottlenecks
1. **Systemd Boot Race Condition with KDE StatusNotifierWatcher**:
   - At system boot (10:38:38 IST), `systemd --user` started `dgpl-permission-manager.service` before KDE Plasma shell registered `org.kde.StatusNotifierWatcher` on D-Bus.
   - `ksni` synchronously returned `Watcher(ServiceUnknown("The name is not activatable"))`.
   - The daemon logged a notice and permanently collapsed into headless mode with zero retry attempts.
2. **Single-Instance Mutex Contention (`libc::flock`)**:
   - `~/.config/autostart/dgpl-permission-manager.desktop` was configured to run `dgpl-perm daemon` upon desktop login.
   - When executed, it collided with the lock file `/tmp/dgpl-perm.lock` already held by the systemd daemon process and instantly terminated.
   - Result: No tray icon was visible upon desktop boot.
3. **Systemd Environment Specifier Variable Corruption (`%E`)**:
   - `install.sh` and the systemd unit file specified:
     ```ini
     Environment=WAYLAND_DISPLAY=%E{WAYLAND_DISPLAY}
     Environment=DISPLAY=%E{DISPLAY}
     ```
   - In systemd user units, `%E` resolves to `~/.config`. Consequently, `WAYLAND_DISPLAY` was expanded to `$HOME/.config{WAYLAND_DISPLAY}` and `DISPLAY` to `$HOME/.config{DISPLAY}`.
4. **Winit/Slint Fatal Panic on Tray Click**:
   - When the user clicked the StatusNotifierItem tray icon, the tray process invoked `Self::launch_gui()` to spawn `dgpl-perm manage`.
   - The spawned subprocess inherited `$HOME/.config{WAYLAND_DISPLAY}`.
   - Winit failed to locate the Wayland compositor at that non-existent socket path, and `PermissionManagerWindow::new().unwrap()` panicked with `Could not find wayland compositor / No backends configured`.
5. **Missing Desktop Application Menu Launcher**:
   - Kickoff / Application Menu entries (`.desktop`) were not installed to `~/.local/share/applications/` or `/usr/local/share/applications/`, preventing manual GUI launch from application menus.

---

### 2. Solutions & Architecture Delivered

1. **Resilient Background StatusNotifierItem Supervisor Thread (`src/cli.rs`)**:
   - Migrated synchronous tray spawning in `run_daemon()` into a dedicated background supervisor thread.
   - Enforced `.assume_sni_available(true)` so the daemon registers its SNI object on D-Bus even if the watcher isn't ready.
   - Implemented an asynchronous auto-retry loop: if connection drops or the desktop shell reloads, it reconnects every 1.5s without blocking the core permission daemon or PipeWire monitoring.
2. **Sanitized Systemd User Service & Desktop Launcher Separation (`install.sh`)**:
   - Removed corrupted `%E` specifiers from `dgpl-permission-manager.service`. Systemd user units naturally inherit clean environment variables imported by the graphical session.
   - Separated roles:
     - `systemd --user` runs `dgpl-perm daemon` (background daemon + embedded tray supervisor).
     - `~/.local/share/applications/dgpl-permission-manager.desktop` and `/usr/local/share/applications/` run `dgpl-perm manage` (direct 1-click launch of visual Slint control center).
     - Added autostart hint `X-KDE-autostart-after=panel`.
3. **Dynamic Wayland Socket & Display Auto-Discovery (`src/tray.rs`)**:
   - Replaced hardcoded `/run/user/1000` with dynamic `libc::getuid()`.
   - Added active disk socket verification in `launch_gui()`:
     - Validates `$XDG_RUNTIME_DIR/$WAYLAND_DISPLAY` actually exists on disk.
     - Scans `/run/user/<uid>/` for live sockets (`wayland-0` .. `wayland-4`).
     - Verifies X11 sockets in `/tmp/.X11-unix/X1` and `X0`.
     - Sanitizes any environment variables containing `{`.
4. **Graceful Slint Multi-Backend Failover (`src/manager_ui.rs`)**:
   - Replaced raw `.unwrap()` on `PermissionManagerWindow::new()` with match pattern:
     - If Wayland initialization encounters a `PlatformError`, it unsets `WAYLAND_DISPLAY` and retries against X11/XWayland (`DISPLAY`).
     - Prevents process termination on transient compositor disconnects.

---

### 3. Verification & Live Empirical Telemetry

| Metric / Check | Verification Command | Result |
|---|---|---|
| **Systemd Daemon State** | `systemctl --user status dgpl-permission-manager.service` | `Active: active (running)` (PID 297202) |
| **D-Bus SNI Registration** | `busctl --user list \| grep StatusNotifierItem` | `org.kde.StatusNotifierItem-297202-1` |
| **Daemon Display Env** | `cat /proc/297202/environ \| grep WAYLAND` | `WAYLAND_DISPLAY=wayland-0`, `DISPLAY=:1` |
| **Direct GUI Invocation** | `timeout 2s /usr/local/bin/dgpl-perm manage` | Clean window spawn, exit code 124 (timeout) |
| **Unit Test Pass Rate** | `cargo test` | 100% Passed (0 failures) |

---

### 4. Key Lessons & Engineering Invariants (`DGPL-LAW-DESK-001`)

1. **Systemd Specifier Boundary**: Never use `%E` for dynamic graphical session environment variables in systemd user services. `%E` is intended strictly for the configuration directory (`~/.config`).
2. **KDE Plasma Boot Lifecycle**: Desktop shell panels (`plasmashell`) start asynchronously. Always initialize StatusNotifierItem with `assume_sni_available(true)` and an auto-reconnecting background thread.
3. **Single Daemon Responsibility**: Avoid running identical daemon subcommands via both systemd and autostart. The single daemon process must supervise its own tray icon lifecycle.
