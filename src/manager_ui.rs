use std::rc::Rc;
use slint::{ComponentHandle, ModelRc, VecModel};
use dgpl_permission_manager_core::types::{PermissionState, SensorStatus, SensorType};
use dgpl_permission_manager_core::PermissionEngine;
use crate::prompt_ui::{AppPermissionItem, PermissionManagerWindow};

pub struct ManagerDialog;

impl ManagerDialog {
    pub fn show(engine: PermissionEngine) {
        let window = PermissionManagerWindow::new().unwrap();
        Self::refresh_state(&window, &engine);

        // Callbacks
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
                if let Some(w) = w1.upgrade() {
                    Self::refresh_state(&w, &e1);
                }
            }
        });

        let e2 = engine.clone();
        let w2 = window.as_weak();
        window.on_toggle_app_mic(move |app_id| {
            let app_id_str = app_id.as_str();
            let mut is_allowed = false;
            {
                let ledger = e2.ledger.lock().unwrap();
                let apps = ledger.list_apps();
                if let Some(app) = apps.get(&app_id_str.to_lowercase()) {
                    if let Some(perm) = app.permissions.get(&SensorType::Microphone) {
                        is_allowed = perm.is_allowed(chrono::Local::now().timestamp());
                    }
                }
            }

            let new_state = if is_allowed {
                PermissionState::Denied
            } else {
                PermissionState::WhileUsingApp
            };

            let _ = e2.grant_by_app_id_or_query(app_id_str, SensorType::Microphone, new_state);

            // If newly allowed, unmute any active PipeWire stream node for this app
            if !is_allowed {
                for s in dgpl_permission_manager_core::PipeWireBroker::scan_active_streams() {
                    if s.app_id.eq_ignore_ascii_case(app_id_str) && s.sensor == SensorType::Microphone {
                        let _ = dgpl_permission_manager_core::PipeWireBroker::mute_stream_node(s.node_id, false);
                    }
                }
            }

            if let Some(w) = w2.upgrade() {
                Self::refresh_state(&w, &e2);
            }
        });

        let e3 = engine.clone();
        let w3 = window.as_weak();
        window.on_toggle_app_cam(move |app_id| {
            let app_id_str = app_id.as_str();
            let mut is_allowed = false;
            {
                let ledger = e3.ledger.lock().unwrap();
                let apps = ledger.list_apps();
                if let Some(app) = apps.get(&app_id_str.to_lowercase()) {
                    if let Some(perm) = app.permissions.get(&SensorType::Camera) {
                        is_allowed = perm.is_allowed(chrono::Local::now().timestamp());
                    }
                }
            }

            let new_state = if is_allowed {
                PermissionState::Denied
            } else {
                PermissionState::WhileUsingApp
            };

            let _ = e3.grant_by_app_id_or_query(app_id_str, SensorType::Camera, new_state);

            if let Some(w) = w3.upgrade() {
                Self::refresh_state(&w, &e3);
            }
        });

        let e4 = engine.clone();
        let w4 = window.as_weak();
        window.on_refresh_requested(move || {
            if let Some(w) = w4.upgrade() {
                Self::refresh_state(&w, &e4);
            }
        });

        let _ = window.show();
        let _ = slint::run_event_loop();
    }

    fn refresh_state(window: &PermissionManagerWindow, engine: &PermissionEngine) {
        window.set_cam_enabled(engine.get_sensor_hardware(SensorType::Camera).is_enabled());
        window.set_mic_enabled(engine.get_sensor_hardware(SensorType::Microphone).is_enabled());
        window.set_loc_enabled(engine.get_sensor_hardware(SensorType::Location).is_enabled());
        window.set_screen_enabled(engine.get_sensor_hardware(SensorType::ScreenCast).is_enabled());

        let ledger = engine.ledger.lock().unwrap();
        let apps = ledger.list_apps();
        let now = chrono::Local::now().timestamp();

        let mut items = Vec::new();
        for (_, rec) in apps {
            let mic_perm = rec.permissions.get(&SensorType::Microphone);
            let cam_perm = rec.permissions.get(&SensorType::Camera);

            let mic_is_allowed = mic_perm.map(|p| p.is_allowed(now)).unwrap_or(false);
            let cam_is_allowed = cam_perm.map(|p| p.is_allowed(now)).unwrap_or(false);

            let mic_status = if let Some(p) = mic_perm {
                p.label().to_string()
            } else {
                "Ask on use".to_string()
            };

            let cam_status = if let Some(p) = cam_perm {
                p.label().to_string()
            } else {
                "Ask on use".to_string()
            };

            let binary_name = std::path::Path::new(&rec.exe_path)
                .file_name()
                .map(|f| f.to_string_lossy().to_string())
                .unwrap_or_else(|| rec.display_name.clone());

            items.push(AppPermissionItem {
                app_id: rec.app_id.into(),
                display_name: rec.display_name.into(),
                binary_name: binary_name.into(),
                mic_status: mic_status.into(),
                cam_status: cam_status.into(),
                mic_is_allowed,
                cam_is_allowed,
            });
        }

        items.sort_by(|a, b| a.display_name.to_lowercase().cmp(&b.display_name.to_lowercase()));
        let model: ModelRc<AppPermissionItem> = Rc::new(VecModel::from(items)).into();
        window.set_apps_model(model);
    }
}

