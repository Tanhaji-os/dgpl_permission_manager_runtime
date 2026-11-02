use std::sync::{Arc, Mutex};
use std::time::Duration;
use ksni::{menu::*, Icon, MenuItem, ToolTip, Tray};

use dgpl_permission_manager_core::types::{ActiveStreamInfo, SensorStatus, SensorType};
use dgpl_permission_manager_core::{PermissionEngine, PipeWireBroker};
use crate::tray_icons;

pub struct PrivacyTray {
    engine: PermissionEngine,
    privacy_active: Arc<Mutex<bool>>,
    active_summary: Arc<Mutex<String>>,
    active_streams: Arc<Mutex<Vec<ActiveStreamInfo>>>,
    session_override_mode: Arc<Mutex<bool>>,
}

impl PrivacyTray {
    pub fn new(engine: PermissionEngine) -> Self {
        Self {
            engine,
            privacy_active: Arc::new(Mutex::new(false)),
            active_summary: Arc::new(Mutex::new("Zero sensors active".to_string())),
            active_streams: Arc::new(Mutex::new(Vec::new())),
            session_override_mode: Arc::new(Mutex::new(false)),
        }
    }

    pub fn start_monitor_thread(&self) {
        let engine = self.engine.clone();
        let privacy_active = self.privacy_active.clone();
        let active_summary = self.active_summary.clone();
        let active_streams = self.active_streams.clone();

        std::thread::spawn(move || {
            loop {
                let (active, streams) = engine.get_privacy_dot_active();
                {
                    let mut a_lock = privacy_active.lock().unwrap();
                    *a_lock = active;
                }
                {
                    let mut st_lock = active_streams.lock().unwrap();
                    *st_lock = streams.clone();
                }
                {
                    let mut s_lock = active_summary.lock().unwrap();
                    if active {
                        let mut unique_entries = std::collections::HashSet::new();
                        let mut names = Vec::new();
                        for s in &streams {
                            let entry = format!("{} ({})", s.app_name, s.sensor);
                            if unique_entries.insert(entry.clone()) {
                                names.push(entry);
                            }
                        }
                        *s_lock = format!("In use by: {}", names.join(", "));
                    } else {
                        *s_lock = "Zero sensors active (Protected)".to_string();
                    }
                }

                std::thread::sleep(Duration::from_millis(1000));
            }
        });
    }
}

impl Tray for PrivacyTray {
    fn id(&self) -> String {
        "dgpl-permission-manager".to_string()
    }

    fn title(&self) -> String {
        "DGPL Permission Manager".to_string()
    }

    fn icon_name(&self) -> String {
        let is_active = *self.privacy_active.lock().unwrap();
        if is_active {
            "camera-video-symbolic".to_string()
        } else {
            "security-high".to_string()
        }
    }

    fn icon_pixmap(&self) -> Vec<Icon> {
        let is_active = *self.privacy_active.lock().unwrap();
        if is_active {
            vec![tray_icons::generate_green_privacy_dot_icon()]
        } else {
            vec![tray_icons::generate_shield_icon()]
        }
    }

    fn tool_tip(&self) -> ToolTip {
        let is_active = *self.privacy_active.lock().unwrap();
        let summary = self.active_summary.lock().unwrap().clone();

        let title = if is_active {
            "🟢 DGPL Privacy Dot: SENSORS IN USE".to_string()
        } else {
            "🛡️ DGPL Privacy: Sensors Protected".to_string()
        };

        ToolTip {
            title,
            description: summary,
            icon_name: self.icon_name(),
            icon_pixmap: self.icon_pixmap(),
        }
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let is_active = *self.privacy_active.lock().unwrap();
        let summary = self.active_summary.lock().unwrap().clone();
        let streams = self.active_streams.lock().unwrap().clone();
        let is_session_mode = *self.session_override_mode.lock().unwrap();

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
                    label: "🔴 ACTIVE SENSORS IN USE (CLICK TO BLOCK):".to_string(),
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

                menu_items.push(
                    StandardItem {
                        label: format!("    ⛔ Block {} & Cut Stream", app_name),
                        activate: Box::new(move |this: &mut Self| {
                            let _ = PipeWireBroker::mute_stream_node(node_id, true);
                            this.engine.record_stream_end(node_id);
                            this.engine.deny(pid, sensor);
                            println!("⛔ Instantly blocked stream node {} for [{}] ({}) via tray click", node_id, app_name, sensor);
                        }),
                        ..Default::default()
                    }.into()
                );
            }
        }

        // 3. Section: Level 1 Hardware Killswitches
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
                    let mut m = this.session_override_mode.lock().unwrap();
                    *m = !*m;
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
                    let sess = *this.session_override_mode.lock().unwrap();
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
                    let sess = *this.session_override_mode.lock().unwrap();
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
                    let sess = *this.session_override_mode.lock().unwrap();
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

        // 4. Section: Privacy Dashboard & Management
        menu_items.push(MenuItem::Separator);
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
