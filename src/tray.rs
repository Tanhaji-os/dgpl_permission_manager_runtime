use std::collections::HashSet;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use ksni::{menu::*, Icon, MenuItem, ToolTip, Tray};

use dgpl_permission_manager_core::types::{ActiveStreamInfo, PermissionState, SensorStatus, SensorType};
use dgpl_permission_manager_core::{PermissionEngine, PipeWireBroker};
use crate::tray_icons;

static LAST_GUI_LAUNCH_MS: AtomicU64 = AtomicU64::new(0);

pub struct PrivacyTray {
    engine: PermissionEngine,
    privacy_active: bool,
    active_summary: String,
    active_streams: Vec<ActiveStreamInfo>,
    session_override_mode: bool,
}

impl PrivacyTray {
    pub fn launch_gui() {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        let last = LAST_GUI_LAUNCH_MS.load(Ordering::Relaxed);
        if now.saturating_sub(last) < 1000 {
            return;
        }
        LAST_GUI_LAUNCH_MS.store(now, Ordering::Relaxed);

        let exe = std::env::current_exe()
            .unwrap_or_else(|_| PathBuf::from("/usr/local/bin/dgpl-perm"));
        let mut cmd = Command::new(exe);
        cmd.arg("manage");

        // Forward graphical environment with robust socket & display auto-discovery
        let uid = unsafe { libc::getuid() };
        let runtime_dir = match std::env::var("XDG_RUNTIME_DIR") {
            Ok(r) if !r.contains('{') => r,
            _ => format!("/run/user/{}", uid),
        };
        cmd.env("XDG_RUNTIME_DIR", &runtime_dir);

        // 1. Wayland display detection: verify socket actually exists on disk
        let mut wayland_found = false;
        if let Ok(wdisp) = std::env::var("WAYLAND_DISPLAY") {
            if !wdisp.contains('{') && std::path::Path::new(&runtime_dir).join(&wdisp).exists() {
                cmd.env("WAYLAND_DISPLAY", &wdisp);
                wayland_found = true;
            }
        }
        if !wayland_found {
            // Scan for active wayland socket (wayland-0, wayland-1, etc.)
            for i in 0..5 {
                let candidate = format!("wayland-{}", i);
                if std::path::Path::new(&runtime_dir).join(&candidate).exists() {
                    cmd.env("WAYLAND_DISPLAY", &candidate);
                    break;
                }
            }
        }

        // 2. X11 display detection
        if let Ok(disp) = std::env::var("DISPLAY") {
            if !disp.contains('{') {
                cmd.env("DISPLAY", &disp);
            } else if std::path::Path::new("/tmp/.X11-unix/X1").exists() {
                cmd.env("DISPLAY", ":1");
            } else if std::path::Path::new("/tmp/.X11-unix/X0").exists() {
                cmd.env("DISPLAY", ":0");
            }
        } else if std::path::Path::new("/tmp/.X11-unix/X1").exists() {
            cmd.env("DISPLAY", ":1");
        } else if std::path::Path::new("/tmp/.X11-unix/X0").exists() {
            cmd.env("DISPLAY", ":0");
        }

        // 3. Desktop hint
        if let Ok(desktop) = std::env::var("XDG_CURRENT_DESKTOP") {
            if !desktop.contains('{') {
                cmd.env("XDG_CURRENT_DESKTOP", desktop);
            } else {
                cmd.env("XDG_CURRENT_DESKTOP", "KDE");
            }
        } else {
            cmd.env("XDG_CURRENT_DESKTOP", "KDE");
        }

        match cmd.spawn() {
            Ok(mut child) => {
                let cid = child.id();
                println!("👑 Launched OP Permission Control Center GUI (PID {})", cid);
                std::thread::spawn(move || {
                    let _ = child.wait();
                });
            }
            Err(e) => {
                eprintln!("❌ Failed to spawn GUI from tray: {}", e);
            }
        }
    }
    pub fn new(engine: PermissionEngine) -> Self {
        let (active, streams) = engine.get_privacy_dot_active();
        let summary = if active {
            let mut unique_entries = HashSet::new();
            let mut names = Vec::new();
            for s in &streams {
                let entry = format!("{} ({})", s.app_name, s.sensor);
                if unique_entries.insert(entry.clone()) {
                    names.push(entry);
                }
            }
            format!("In use by: {}", names.join(", "))
        } else {
            "Zero sensors active (Protected)".to_string()
        };

        Self {
            engine,
            privacy_active: active,
            active_summary: summary,
            active_streams: streams,
            session_override_mode: false,
        }
    }

    pub fn update_stream_state(&mut self) {
        let (active, streams) = self.engine.get_privacy_dot_active();
        self.privacy_active = active;
        self.active_streams = streams.clone();
        if active {
            let mut unique_entries = HashSet::new();
            let mut names = Vec::new();
            for s in &streams {
                let entry = format!("{} ({})", s.app_name, s.sensor);
                if unique_entries.insert(entry.clone()) {
                    names.push(entry);
                }
            }
            self.active_summary = format!("In use by: {}", names.join(", "));
        } else {
            self.active_summary = "Zero sensors active (Protected)".to_string();
        }
    }

    pub fn start_monitor_thread(handle: ksni::blocking::Handle<PrivacyTray>) {
        let handle_clone = handle.clone();
        std::thread::spawn(move || {
            while !handle_clone.is_closed() {
                std::thread::sleep(Duration::from_millis(1000));
                handle_clone.update(|t| {
                    t.update_stream_state();
                });
            }
        });
    }
}

impl Tray for PrivacyTray {
    fn id(&self) -> String {
        "dgpl-permission-manager".to_string()
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        Self::launch_gui();
    }

    fn secondary_activate(&mut self, _x: i32, _y: i32) {
        Self::launch_gui();
    }

    fn title(&self) -> String {
        "DGPL Permission Manager".to_string()
    }

    fn icon_name(&self) -> String {
        if self.privacy_active {
            "camera-video-symbolic".to_string()
        } else {
            "security-high".to_string()
        }
    }

    fn icon_pixmap(&self) -> Vec<Icon> {
        if self.privacy_active {
            vec![tray_icons::generate_green_privacy_dot_icon()]
        } else {
            vec![tray_icons::generate_shield_icon()]
        }
    }

    fn tool_tip(&self) -> ToolTip {
        let title = if self.privacy_active {
            "🟢 DGPL Privacy Dot: SENSORS IN USE".to_string()
        } else {
            "🛡️ DGPL Privacy: Sensors Protected".to_string()
        };

        ToolTip {
            title,
            description: self.active_summary.clone(),
            icon_name: self.icon_name(),
            icon_pixmap: self.icon_pixmap(),
        }
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let is_active = self.privacy_active;
        let summary = self.active_summary.clone();
        let streams = self.active_streams.clone();
        let is_session_mode = self.session_override_mode;

        let mut menu_items: Vec<MenuItem<Self>> = Vec::new();

        // 1. Header & Live Status
        menu_items.push(
            StandardItem {
                label: "🛡️ DGPL PERMISSION MANAGER".to_string(),
                enabled: false,
                ..Default::default()
            }.into()
        );

        let status_label = if is_active {
            format!("🟢 PRIVACY DOT ACTIVE: {}", summary)
        } else {
            "⚪ Standby (All Sensors Protected & Quiet)".to_string()
        };

        menu_items.push(
            StandardItem {
                label: status_label,
                enabled: false,
                ..Default::default()
            }.into()
        );

        // 2. Section: Live Active Apps & Interactive 1-Click Blocking
        if !streams.is_empty() {
            menu_items.push(MenuItem::Separator);
            menu_items.push(
                StandardItem {
                    label: "🔴 ACTIVE SENSORS IN USE:".to_string(),
                    enabled: false,
                    ..Default::default()
                }.into()
            );

            for stream in streams {
                let node_id = stream.node_id;
                let pid = stream.pid;
                let sensor = stream.sensor;
                let app_name = stream.app_name.clone();

                menu_items.push(
                    StandardItem {
                        label: format!("  {} {} [Node {}, PID {}]", sensor.icon(), app_name, node_id, pid),
                        enabled: false,
                        ..Default::default()
                    }.into()
                );

                // Option A: Temporary cut/mute (does NOT permanently deny app)
                let a_name1 = app_name.clone();
                menu_items.push(
                    StandardItem {
                        label: format!("    ⏹️ Mute & Cut Stream (Temporary)"),
                        activate: Box::new(move |this: &mut Self| {
                            let _ = PipeWireBroker::mute_stream_node(node_id, true);
                            this.engine.record_stream_end(node_id);
                            println!("⏹️ Muted active stream node {} for [{}] ({}) via tray click", node_id, a_name1, sensor);
                        }),
                        ..Default::default()
                    }.into()
                );

                // Option B: Permanent revocation/deny
                let a_name2 = app_name.clone();
                menu_items.push(
                    StandardItem {
                        label: format!("    ⛔ Block App & Deny {} (Permanent)", sensor),
                        activate: Box::new(move |this: &mut Self| {
                            let _ = PipeWireBroker::mute_stream_node(node_id, true);
                            this.engine.record_stream_end(node_id);
                            this.engine.deny(pid, sensor);
                            println!("⛔ Permanently revoked permission and blocked stream node {} for [{}] ({}) via tray click", node_id, a_name2, sensor);
                        }),
                        ..Default::default()
                    }.into()
                );
            }
        }

        // 3. Section: Manage App Permissions (1-click interactive toggles)
        let apps = {
            let ledger = self.engine.ledger.lock().unwrap();
            ledger.list_apps()
        };

        if !apps.is_empty() {
            let mut app_submenus: Vec<MenuItem<Self>> = Vec::new();

            for (_, app_rec) in &apps {
                let app_id = app_rec.app_id.clone();
                let app_display = app_rec.display_name.clone();

                let mut sensor_items: Vec<MenuItem<Self>> = Vec::new();
                for sensor in &[SensorType::Microphone, SensorType::Camera, SensorType::Location, SensorType::ScreenCast, SensorType::Clipboard, SensorType::Storage] {
                    let perm_state = app_rec.permissions.get(sensor).cloned();
                    let current_label = match &perm_state {
                        Some(p) => p.label(),
                        None => "Ask on use",
                    };

                    let s = *sensor;
                    let aid1 = app_id.clone();
                    let aid2 = app_id.clone();
                    let aid3 = app_id.clone();
                    let aid4 = app_id.clone();

                    sensor_items.push(
                        SubMenu {
                            label: format!("{} {}: [{}]", sensor.icon(), sensor, current_label),
                            submenu: vec![
                                StandardItem {
                                    label: "  🟢 Allow (While using the app)".to_string(),
                                    activate: Box::new(move |this: &mut Self| {
                                        let _ = this.engine.grant_by_app_id_or_query(&aid1, s, PermissionState::WhileUsingApp);
                                        for st in PipeWireBroker::scan_active_streams() {
                                            if st.app_id.eq_ignore_ascii_case(&aid1) && st.sensor == s {
                                                let _ = PipeWireBroker::mute_stream_node(st.node_id, false);
                                            }
                                        }
                                        println!("✅ Updated [{}] ({}) permission to WhileUsingApp", aid1, s);
                                    }),
                                    ..Default::default()
                                }.into(),
                                StandardItem {
                                    label: "  ⭐ Allow Always".to_string(),
                                    activate: Box::new(move |this: &mut Self| {
                                        let _ = this.engine.grant_by_app_id_or_query(&aid2, s, PermissionState::AllowAlways);
                                        for st in PipeWireBroker::scan_active_streams() {
                                            if st.app_id.eq_ignore_ascii_case(&aid2) && st.sensor == s {
                                                let _ = PipeWireBroker::mute_stream_node(st.node_id, false);
                                            }
                                        }
                                        println!("✅ Updated [{}] ({}) permission to AllowAlways", aid2, s);
                                    }),
                                    ..Default::default()
                                }.into(),
                                StandardItem {
                                    label: "  ❓ Ask Every Time".to_string(),
                                    activate: Box::new(move |this: &mut Self| {
                                        let _ = this.engine.grant_by_app_id_or_query(&aid4, s, PermissionState::AskEveryTime);
                                        println!("❓ Updated [{}] ({}) permission to AskEveryTime", aid4, s);
                                    }),
                                    ..Default::default()
                                }.into(),
                                StandardItem {
                                    label: "  ⛔ Deny / Block".to_string(),
                                    activate: Box::new(move |this: &mut Self| {
                                        let _ = this.engine.grant_by_app_id_or_query(&aid3, s, PermissionState::Denied);
                                        for st in PipeWireBroker::scan_active_streams() {
                                            if st.app_id.eq_ignore_ascii_case(&aid3) && st.sensor == s {
                                                let _ = PipeWireBroker::mute_stream_node(st.node_id, true);
                                                this.engine.record_stream_end(st.node_id);
                                            }
                                        }
                                        println!("⛔ Updated [{}] ({}) permission to Denied", aid3, s);
                                    }),
                                    ..Default::default()
                                }.into(),
                            ],
                            ..Default::default()
                        }.into()
                    );
                }

                app_submenus.push(
                    SubMenu {
                        label: format!("📦 {}", app_display),
                        submenu: sensor_items,
                        ..Default::default()
                    }.into()
                );
            }

            menu_items.push(MenuItem::Separator);
            menu_items.push(
                SubMenu {
                    label: "📱 Manage App Permissions".to_string(),
                    submenu: app_submenus,
                    ..Default::default()
                }.into()
            );
        }

        // 4. Section: Level 1 Hardware Killswitches
        menu_items.push(MenuItem::Separator);
        menu_items.push(
            StandardItem {
                label: "⚡ LEVEL 1: HARDWARE SENSOR KILLSWITCHES".to_string(),
                enabled: false,
                ..Default::default()
            }.into()
        );

        let mode_label = if is_session_mode {
            "⚙️ Mode: 🕒 Temporary [THIS TIME ONLY] (Click to switch to Permanent)"
        } else {
            "⚙️ Mode: 💾 Permanent [SAVED TO DISK] (Click to switch to Temporary)"
        };

        menu_items.push(
            StandardItem {
                label: mode_label.to_string(),
                activate: Box::new(move |this: &mut Self| {
                    this.session_override_mode = !this.session_override_mode;
                }),
                ..Default::default()
            }.into()
        );

        // Camera Switch
        let (cam_status, cam_override) = self.engine.get_sensor_status_details(SensorType::Camera);
        let cam_badge = if cam_override { " [THIS TIME]" } else { "" };
        let cam_label = format!("  📷 Camera: {}{}",
            if cam_status.is_enabled() { "ENABLED [ON]" } else { "DISABLED [KILLSWITCH]" },
            cam_badge,
        );
        menu_items.push(
            StandardItem {
                label: cam_label,
                activate: Box::new(move |this: &mut Self| {
                    let sess = this.session_override_mode;
                    let current = this.engine.get_sensor_hardware(SensorType::Camera);
                    let new_st = if current.is_enabled() { SensorStatus::Disabled } else { SensorStatus::Enabled };
                    if sess {
                        let _ = this.engine.set_sensor_hardware_this_time(SensorType::Camera, new_st);
                    } else {
                        let _ = this.engine.set_sensor_hardware(SensorType::Camera, new_st);
                    }
                }),
                ..Default::default()
            }.into()
        );

        // Microphone Switch
        let (mic_status, mic_override) = self.engine.get_sensor_status_details(SensorType::Microphone);
        let mic_badge = if mic_override { " [THIS TIME]" } else { "" };
        let mic_label = format!("  🎙️ Microphone: {}{}",
            if mic_status.is_enabled() { "ENABLED [ON]" } else { "DISABLED [MUTED]" },
            mic_badge,
        );
        menu_items.push(
            StandardItem {
                label: mic_label,
                activate: Box::new(move |this: &mut Self| {
                    let sess = this.session_override_mode;
                    let current = this.engine.get_sensor_hardware(SensorType::Microphone);
                    let new_st = if current.is_enabled() { SensorStatus::Disabled } else { SensorStatus::Enabled };
                    if sess {
                        let _ = this.engine.set_sensor_hardware_this_time(SensorType::Microphone, new_st);
                    } else {
                        let _ = this.engine.set_sensor_hardware(SensorType::Microphone, new_st);
                    }
                }),
                ..Default::default()
            }.into()
        );

        // Location Switch
        let (loc_status, loc_override) = self.engine.get_sensor_status_details(SensorType::Location);
        let loc_badge = if loc_override { " [THIS TIME]" } else { "" };
        let loc_label = format!("  📍 Location: {}{}",
            if loc_status.is_enabled() { "ENABLED [ON]" } else { "DISABLED [OFF]" },
            loc_badge,
        );
        menu_items.push(
            StandardItem {
                label: loc_label,
                activate: Box::new(move |this: &mut Self| {
                    let sess = this.session_override_mode;
                    let current = this.engine.get_sensor_hardware(SensorType::Location);
                    let new_st = if current.is_enabled() { SensorStatus::Disabled } else { SensorStatus::Enabled };
                    if sess {
                        let _ = this.engine.set_sensor_hardware_this_time(SensorType::Location, new_st);
                    } else {
                        let _ = this.engine.set_sensor_hardware(SensorType::Location, new_st);
                    }
                }),
                ..Default::default()
            }.into()
        );

        // Clipboard Switch & Privacy Shield
        let (clip_status, clip_override) = self.engine.get_sensor_status_details(SensorType::Clipboard);
        let clip_badge = if clip_override { " [THIS TIME]" } else { "" };
        let clip_label = format!("  📋 Clipboard Shield: {}{}",
            if clip_status.is_enabled() { "ENABLED [PROTECTED]" } else { "DISABLED [WIPED]" },
            clip_badge,
        );
        menu_items.push(
            StandardItem {
                label: clip_label,
                activate: Box::new(move |this: &mut Self| {
                    let sess = this.session_override_mode;
                    let current = this.engine.get_sensor_hardware(SensorType::Clipboard);
                    let new_st = if current.is_enabled() { SensorStatus::Disabled } else { SensorStatus::Enabled };
                    if sess {
                        let _ = this.engine.set_sensor_hardware_this_time(SensorType::Clipboard, new_st);
                    } else {
                        let _ = this.engine.set_sensor_hardware(SensorType::Clipboard, new_st);
                    }
                    if !new_st.is_enabled() {
                        dgpl_permission_manager_core::wipe_clipboard();
                    }
                }),
                ..Default::default()
            }.into()
        );

        // Immediate Wipe Action
        menu_items.push(
            StandardItem {
                label: "  🔒 Wipe Sensitive Clipboard Now".to_string(),
                activate: Box::new(|_| {
                    dgpl_permission_manager_core::wipe_clipboard();
                    println!("🔒 Clipboard wiped on demand via tray.");
                }),
                ..Default::default()
            }.into()
        );

        // Auto-Wipe Timeout Configuration Submenu
        let cur_timeout = self.engine.get_clipboard_auto_wipe_secs();
        let cur_dur_str = dgpl_permission_manager_core::clipboard_guard::format_duration_friendly(cur_timeout);

        menu_items.push(
            SubMenu {
                label: format!("  ⏱️ Auto-Wipe Timeout: [{}]", cur_dur_str),
                submenu: vec![
                    StandardItem {
                        label: format!("  {} 45 Seconds", if cur_timeout == 45 { "●" } else { " " }),
                        activate: Box::new(|this: &mut Self| {
                            let _ = this.engine.set_clipboard_auto_wipe_secs(45);
                            println!("⏱️ Clipboard auto-wipe timeout set to 45s");
                        }),
                        ..Default::default()
                    }.into(),
                    StandardItem {
                        label: format!("  {} 5 Minutes", if cur_timeout == 300 { "●" } else { " " }),
                        activate: Box::new(|this: &mut Self| {
                            let _ = this.engine.set_clipboard_auto_wipe_secs(300);
                            println!("⏱️ Clipboard auto-wipe timeout set to 5m");
                        }),
                        ..Default::default()
                    }.into(),
                    StandardItem {
                        label: format!("  {} 15 Minutes", if cur_timeout == 900 { "●" } else { " " }),
                        activate: Box::new(|this: &mut Self| {
                            let _ = this.engine.set_clipboard_auto_wipe_secs(900);
                            println!("⏱️ Clipboard auto-wipe timeout set to 15m");
                        }),
                        ..Default::default()
                    }.into(),
                    StandardItem {
                        label: format!("  {} ⭐ 30 Minutes (Default)", if cur_timeout == 1800 { "●" } else { " " }),
                        activate: Box::new(|this: &mut Self| {
                            let _ = this.engine.set_clipboard_auto_wipe_secs(1800);
                            println!("⏱️ Clipboard auto-wipe timeout set to 30m");
                        }),
                        ..Default::default()
                    }.into(),
                    StandardItem {
                        label: format!("  {} 1 Hour", if cur_timeout == 3600 { "●" } else { " " }),
                        activate: Box::new(|this: &mut Self| {
                            let _ = this.engine.set_clipboard_auto_wipe_secs(3600);
                            println!("⏱️ Clipboard auto-wipe timeout set to 1h");
                        }),
                        ..Default::default()
                    }.into(),
                ],
                ..Default::default()
            }.into()
        );

        // Storage Guard Switch & Dotfile Tripwires
        let (store_status, store_override) = self.engine.get_sensor_status_details(SensorType::Storage);
        let store_badge = if store_override { " [THIS TIME]" } else { "" };
        let store_paths_count = self.engine.get_protected_storage_paths().len();
        let store_label = format!("  📁 Storage Guard: {}{} ({} Vaults)",
            if store_status.is_enabled() { "ENABLED [ARMED]" } else { "DISABLED [BLOCKED]" },
            store_badge,
            store_paths_count,
        );
        menu_items.push(
            StandardItem {
                label: store_label,
                activate: Box::new(move |this: &mut Self| {
                    let sess = this.session_override_mode;
                    let current = this.engine.get_sensor_hardware(SensorType::Storage);
                    let new_st = if current.is_enabled() { SensorStatus::Disabled } else { SensorStatus::Enabled };
                    if sess {
                        let _ = this.engine.set_sensor_hardware_this_time(SensorType::Storage, new_st);
                    } else {
                        let _ = this.engine.set_sensor_hardware(SensorType::Storage, new_st);
                    }
                }),
                ..Default::default()
            }.into()
        );

        // 5. Section: Visual Dashboard & Privacy Timeline
        menu_items.push(MenuItem::Separator);
        menu_items.push(
            StandardItem {
                label: "⚙️ Open Permission Control Center (GUI)".to_string(),
                activate: Box::new(|_| {
                    Self::launch_gui();
                }),
                ..Default::default()
            }.into()
        );

        menu_items.push(
            StandardItem {
                label: "📜 Open Privacy Access History Timeline".to_string(),
                activate: Box::new(|_| {
                    std::process::Command::new("dgpl-perm")
                        .arg("history")
                        .spawn()
                        .ok();
                }),
                ..Default::default()
            }.into()
        );

        menu_items.push(
            StandardItem {
                label: "🚪 Exit Privacy Tray".to_string(),
                activate: Box::new(|_| {
                    std::process::exit(0);
                }),
                ..Default::default()
            }.into()
        );

        menu_items
    }
}
