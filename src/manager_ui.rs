use std::rc::Rc;
use slint::{Color, ComponentHandle, ModelRc, VecModel};
use dgpl_permission_manager_core::types::{PermissionState, SensorStatus, SensorType};
use dgpl_permission_manager_core::{PermissionEngine, PipeWireBroker};
use crate::prompt_ui::{AppPermissionItem, PermissionManagerWindow};

pub struct ManagerDialog;

impl ManagerDialog {
    pub fn show(engine: PermissionEngine) {
        let window = match PermissionManagerWindow::new() {
            Ok(w) => w,
            Err(e) => {
                eprintln!("⚠️ Slint backend init error ({:?}). Attempting X11 fallback...", e);
                std::env::remove_var("WAYLAND_DISPLAY");
                match PermissionManagerWindow::new() {
                    Ok(w) => w,
                    Err(e2) => {
                        eprintln!("❌ Failed to initialize Slint UI backend: {:?}", e2);
                        return;
                    }
                }
            }
        };
        Self::refresh_state(&window, &engine);

        // Hardware Sensor Toggle Callback
        let e1 = engine.clone();
        let w1 = window.as_weak();
        window.on_toggle_hardware_sensor(move |sensor_name| {
            if let Some(sensor) = SensorType::from_str_loose(&sensor_name) {
                let current = e1.get_sensor_hardware(sensor);
                let new_st = if current.is_enabled() {
                    SensorStatus::Disabled
                } else {
                    SensorStatus::Enabled
                };
                let _ = e1.set_sensor_hardware(sensor, new_st);
                if sensor == SensorType::Clipboard && !new_st.is_enabled() {
                    dgpl_permission_manager_core::wipe_clipboard();
                }
                if let Some(w) = w1.upgrade() {
                    Self::refresh_state(&w, &e1);
                }
            }
        });

        // Clipboard Auto-Wipe Timeout Setter Callback
        let e_clip = engine.clone();
        let w_clip = window.as_weak();
        window.on_set_clip_timeout_mins(move |mins| {
            let secs = (mins as u64) * 60;
            let _ = e_clip.set_clipboard_auto_wipe_secs(secs);
            if let Some(w) = w_clip.upgrade() {
                Self::refresh_state(&w, &e_clip);
            }
        });

        // Granular App Sensor Permission Setter Callback
        let e2 = engine.clone();
        let w2 = window.as_weak();
        window.on_set_app_sensor_perm(move |app_id, sensor_str, mode_str| {
            let app_id_str = app_id.as_str();
            let sensor_opt = SensorType::from_str_loose(&sensor_str);
            if let Some(sensor) = sensor_opt {
                let new_state = match mode_str.as_str() {
                    "always" => PermissionState::AllowAlways,
                    "ask" | "ask-everytime" | "ask_everytime" | "askeverytime" => PermissionState::AskEveryTime,
                    "deny" | "denied" | "dont_allow" => PermissionState::Denied,
                    _ => PermissionState::WhileUsingApp,
                };

                let _ = e2.grant_by_app_id_or_query(app_id_str, sensor, new_state.clone());

                // If newly allowed, dynamically un-mute any active PipeWire stream node for this app
                if matches!(new_state, PermissionState::WhileUsingApp | PermissionState::AllowAlways) {
                    for s in PipeWireBroker::scan_active_streams() {
                        if s.app_id.eq_ignore_ascii_case(app_id_str) && s.sensor == sensor {
                            let _ = PipeWireBroker::mute_stream_node(s.node_id, false);
                        }
                    }
                } else if matches!(new_state, PermissionState::Denied) {
                    // Mute immediately if denied
                    for s in PipeWireBroker::scan_active_streams() {
                        if s.app_id.eq_ignore_ascii_case(app_id_str) && s.sensor == sensor {
                            let _ = PipeWireBroker::mute_stream_node(s.node_id, true);
                        }
                    }
                }

                if let Some(w) = w2.upgrade() {
                    Self::refresh_state(&w, &e2);
                }
            }
        });

        // Mute & Cut Active Streams Callback
        let w3 = window.as_weak();
        let e3 = engine.clone();
        window.on_cut_all_streams(move || {
            let active = PipeWireBroker::scan_active_streams();
            for s in active {
                let _ = PipeWireBroker::mute_stream_node(s.node_id, true);
            }
            if let Some(w) = w3.upgrade() {
                Self::refresh_state(&w, &e3);
            }
        });

        // Refresh Callback
        let e4 = engine.clone();
        let w4 = window.as_weak();
        window.on_refresh_requested(move || {
            if let Some(w) = w4.upgrade() {
                Self::refresh_state(&w, &e4);
            }
        });

        // Realtime Hardware Sensor Re-detect Callback
        let e_redetect = engine.clone();
        let w_redetect = window.as_weak();
        window.on_redetect_hardware_requested(move || {
            if let Some(w) = w_redetect.upgrade() {
                w.set_is_probing_hardware(true);
            }
            let e = e_redetect.clone();
            let w_clone = w_redetect.clone();
            std::thread::spawn(move || {
                let _hw = e.probe_sensor_hardware();
                std::thread::sleep(std::time::Duration::from_millis(150));
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(w) = w_clone.upgrade() {
                        w.set_is_probing_hardware(false);
                        Self::refresh_state(&w, &e);
                    }
                });
            });
        });

        // Quick Deny All Callback
        let e_deny = engine.clone();
        let w_deny = window.as_weak();
        window.on_quick_deny_all(move |app_id| {
            let _ = e_deny.deny_all_permissions(app_id.as_str());
            if let Some(w) = w_deny.upgrade() {
                Self::refresh_state(&w, &e_deny);
            }
        });

        // Quick Reset to Ask Every Time Callback
        let e_reset = engine.clone();
        let w_reset = window.as_weak();
        window.on_quick_reset_ask(move |app_id| {
            let _ = e_reset.reset_all_permissions(app_id.as_str());
            if let Some(w) = w_reset.upgrade() {
                Self::refresh_state(&w, &e_reset);
            }
        });

        // Revoke / Remove App from Ledger Callback
        let e_rev = engine.clone();
        let w_rev = window.as_weak();
        window.on_revoke_app(move |app_id| {
            let _ = e_rev.remove_app(app_id.as_str());
            if let Some(w) = w_rev.upgrade() {
                Self::refresh_state(&w, &e_rev);
            }
        });

        // Search Query Update Callback
        let e_sq = engine.clone();
        let w_sq = window.as_weak();
        window.on_set_search_query(move |query| {
            if let Some(w) = w_sq.upgrade() {
                w.set_search_query(query);
                Self::refresh_state(&w, &e_sq);
            }
        });

        // Active Filter Tab Callback
        let e_af = engine.clone();
        let w_af = window.as_weak();
        window.on_set_active_filter(move |filter| {
            if let Some(w) = w_af.upgrade() {
                w.set_active_filter(filter);
                Self::refresh_state(&w, &e_af);
            }
        });

        // Close Callback
        let w5 = window.as_weak();
        window.on_close_window(move || {
            if let Some(w) = w5.upgrade() {
                let _ = w.hide();
            }
        });

        let _ = window.show();
        let _ = slint::run_event_loop();
    }

    fn refresh_state(window: &PermissionManagerWindow, engine: &PermissionEngine) {
        // Empirical hardware sensor probe
        let hw = engine.probe_sensor_hardware();
        window.set_has_camera(hw.has_camera);
        window.set_has_mic(hw.has_microphone);
        window.set_has_location(hw.has_location);
        window.set_has_screen(hw.has_screencast);
        window.set_camera_model_str(hw.camera_model.into());
        window.set_mic_model_str(hw.mic_model.into());
        window.set_location_status_str(hw.location_provider.into());
        window.set_screencast_backend_str(hw.screencast_backend.into());

        // Hardware sensor killswitches
        window.set_cam_enabled(engine.get_sensor_hardware(SensorType::Camera).is_enabled());
        window.set_mic_enabled(engine.get_sensor_hardware(SensorType::Microphone).is_enabled());
        window.set_loc_enabled(engine.get_sensor_hardware(SensorType::Location).is_enabled());
        window.set_screen_enabled(engine.get_sensor_hardware(SensorType::ScreenCast).is_enabled());
        window.set_clip_enabled(engine.get_sensor_hardware(SensorType::Clipboard).is_enabled());
        let wipe_secs = engine.get_clipboard_auto_wipe_secs();
        let wipe_mins = (wipe_secs / 60).max(1) as i32;
        window.set_clip_timeout_mins(wipe_mins);
        window.set_storage_enabled(engine.get_sensor_hardware(SensorType::Storage).is_enabled());
        window.set_protected_vaults_count(engine.get_protected_storage_paths().len() as i32);

        // Live active stream telemetry from PipeWire
        let active_streams = PipeWireBroker::scan_active_streams();
        let has_streams = !active_streams.is_empty();
        window.set_has_active_streams(has_streams);

        if has_streams {
            let mut summary_parts = Vec::new();
            for s in &active_streams {
                summary_parts.push(format!("{} (Node {}, {})", s.app_name, s.node_id, s.sensor));
            }
            window.set_privacy_status_text(format!("🟢 Sensors In Use ({} Active)", active_streams.len()).into());
            window.set_privacy_status_color(Color::from_rgb_u8(255, 171, 0)); // Amber Gold for live hardware
            window.set_active_streams_summary(format!("In use by: {}", summary_parts.join(" · ")).into());
        } else {
            window.set_privacy_status_text("⚪ Idle (Hardware Quiet · Protected)".into());
            window.set_privacy_status_color(Color::from_rgb_u8(0, 230, 118)); // Emerald Green for policy
            window.set_active_streams_summary("No applications currently accessing camera, mic, or screen.".into());
        }

        // Apps list from SQLite WAL ledger
        let ledger = engine.ledger.lock().unwrap();
        let apps = ledger.list_apps();

        let search_query = window.get_search_query().to_string().to_lowercase();
        let active_filter = window.get_active_filter().to_string();
        let total_apps = apps.len();
        window.set_total_apps_count(total_apps as i32);

        let mut items = Vec::new();
        for (_, rec) in apps {
            let mic_perm = rec.permissions.get(&SensorType::Microphone);
            let cam_perm = rec.permissions.get(&SensorType::Camera);
            let loc_perm = rec.permissions.get(&SensorType::Location);
            let screen_perm = rec.permissions.get(&SensorType::ScreenCast);
            let storage_perm = rec.permissions.get(&SensorType::Storage);

            // Default unconfigured/new sensors to AskEveryTime with (Active) amber highlight
            let resolve_perm_ui = |perm: Option<&PermissionState>| -> (bool, bool, bool, bool, String) {
                match perm {
                    Some(PermissionState::WhileUsingApp) => (true, false, false, false, "While using app".to_string()),
                    Some(PermissionState::AllowAlways) => (false, true, false, false, "Allow always".to_string()),
                    Some(PermissionState::AskEveryTime) => (false, false, true, false, "Ask every time".to_string()),
                    Some(PermissionState::Denied) => (false, false, false, true, "Blocked / Denied".to_string()),
                    Some(PermissionState::OneTime { .. }) => (false, false, true, false, "Only this time (Ask next time)".to_string()),
                    None => (false, false, true, false, "Ask every time (Default)".to_string()),
                }
            };

            let (mic_is_while_using, mic_is_always, mic_is_ask_everytime, mic_is_denied, mic_status_text) = resolve_perm_ui(mic_perm);
            let (cam_is_while_using, cam_is_always, cam_is_ask_everytime, cam_is_denied, cam_status_text) = resolve_perm_ui(cam_perm);
            let (loc_is_while_using, loc_is_always, loc_is_ask_everytime, loc_is_denied, loc_status_text) = resolve_perm_ui(loc_perm);
            let (screen_is_while_using, screen_is_always, screen_is_ask_everytime, screen_is_denied, screen_status_text) = resolve_perm_ui(screen_perm);
            let (storage_is_while_using, storage_is_always, storage_is_ask_everytime, storage_is_denied, storage_status_text) = resolve_perm_ui(storage_perm);

            let binary_name = std::path::Path::new(&rec.exe_path)
                .file_name()
                .map(|f| f.to_string_lossy().to_string())
                .unwrap_or_else(|| rec.display_name.clone());

            let is_streaming = active_streams
                .iter()
                .any(|s| s.app_id.eq_ignore_ascii_case(&rec.app_id));

            // Filtering 1: Search Query Filter
            if !search_query.is_empty() {
                let matches_name = rec.display_name.to_lowercase().contains(&search_query);
                let matches_id = rec.app_id.to_lowercase().contains(&search_query);
                let matches_bin = binary_name.to_lowercase().contains(&search_query);
                if !matches_name && !matches_id && !matches_bin {
                    continue;
                }
            }

            // Filtering 2: Tab Filter ("all" | "streaming" | "blocked")
            if active_filter == "streaming" && !is_streaming {
                continue;
            }
            if active_filter == "blocked" && !(mic_is_denied || cam_is_denied || loc_is_denied || screen_is_denied || storage_is_denied) {
                continue;
            }

            let last_accessed = rec
                .last_used
                .values()
                .max_by_key(|u| u.last_used_epoch)
                .map(|u| u.last_used_ist.clone())
                .unwrap_or_default();

            items.push(AppPermissionItem {
                app_id: rec.app_id.into(),
                display_name: rec.display_name.into(),
                binary_name: binary_name.into(),
                exe_path: rec.exe_path.into(),
                last_accessed: last_accessed.into(),
                mic_status_text: mic_status_text.into(),
                cam_status_text: cam_status_text.into(),
                loc_status_text: loc_status_text.into(),
                screen_status_text: screen_status_text.into(),
                storage_status_text: storage_status_text.into(),
                mic_is_while_using,
                mic_is_always,
                mic_is_ask_everytime,
                mic_is_denied,
                cam_is_while_using,
                cam_is_always,
                cam_is_ask_everytime,
                cam_is_denied,
                loc_is_while_using,
                loc_is_always,
                loc_is_ask_everytime,
                loc_is_denied,
                screen_is_while_using,
                screen_is_always,
                screen_is_ask_everytime,
                screen_is_denied,
                storage_is_while_using,
                storage_is_always,
                storage_is_ask_everytime,
                storage_is_denied,
                is_streaming,
            });
        }

        items.sort_by(|a, b| a.display_name.to_lowercase().cmp(&b.display_name.to_lowercase()));
        window.set_filtered_apps_count(items.len() as i32);
        let model: ModelRc<AppPermissionItem> = Rc::new(VecModel::from(items)).into();
        window.set_apps_model(model);
    }
}
