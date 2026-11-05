slint::include_modules!();

use std::sync::{Arc, Mutex};
use dgpl_permission_manager_core::types::{AppIdentity, SensorType};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UserPromptChoice {
    WhileUsingApp,
    OnlyThisTime,
    DontAllow,
    TurnOnAlways,
    TurnOnOnce,
    KeepOff,
    Dismissed,
}

pub struct PromptDialog;

impl PromptDialog {
    pub fn show_app_permission_prompt(
        app: &AppIdentity,
        sensor: SensorType,
        last_used_text: &str,
    ) -> UserPromptChoice {
        let choice = Arc::new(Mutex::new(UserPromptChoice::Dismissed));
        let window = PermissionPromptWindow::new().unwrap();

        window.set_app_id(app.app_id.clone().into());
        window.set_app_name(app.display_name.clone().into());
        window.set_binary_name(app.binary_name.clone().into());
        window.set_sensor_name(sensor.to_string().into());
        window.set_sensor_icon(sensor.icon().into());
        let subtitle_extra = match sensor {
            SensorType::Camera => {
                let cameras = dgpl_permission_manager_core::SensorHardwareController::enumerate_camera_devices();
                let is_hw_off = dgpl_permission_manager_core::SensorHardwareController::is_camera_killswitched();
                let cam_str = if !cameras.is_empty() {
                    cameras.iter().map(|c| format!("{} ({})", c.card_name, c.video_nodes.join(","))).collect::<Vec<_>>().join(" · ")
                } else {
                    "Default Camera".to_string()
                };
                if is_hw_off {
                    format!("\n⚠️ Note: Camera hardware is currently off. Approving will automatically unblock {}.", cam_str)
                } else if cameras.len() > 1 {
                    format!("\n📹 Available Cameras: {}", cam_str)
                } else {
                    format!("\n📹 Device: {}", cam_str)
                }
            }
            SensorType::Microphone => {
                let is_muted = dgpl_permission_manager_core::SensorHardwareController::is_microphone_muted();
                let mic_model = dgpl_permission_manager_core::SensorHardwareController::probe_microphone_model();
                if is_muted {
                    format!("\n⚠️ Note: Microphone is currently hardware-muted. Approving will automatically unmute {}.", mic_model)
                } else {
                    format!("\n🎙️ Audio Source: {}", mic_model)
                }
            }
            SensorType::ScreenCast => {
                let (_, backend) = dgpl_permission_manager_core::SensorHardwareController::probe_screencast_status();
                format!("\n🖥️ Portal Backend: {}", backend)
            }
            SensorType::Location => {
                let (_, provider) = dgpl_permission_manager_core::SensorHardwareController::probe_location_status();
                format!("\n📍 Location Provider: {}", provider)
            }
            SensorType::Clipboard => {
                "\n📋 Clipboard Shield: 30m Sensitive Credential Auto-Wipe Active".to_string()
            }
            SensorType::Storage => {
                "\n📁 Sensitive Dotfile Vaults Protected (~/.ssh, ~/.aws, ~/.gnupg, ~/.bashrc)".to_string()
            }
        };

        window.set_prompt_title(format!("Allow {} to use your {}?", app.display_name, sensor).into());
        window.set_prompt_subtitle(format!("{} is requesting real-time {} hardware access.{}", app.display_name, sensor, subtitle_extra).into());
        window.set_last_used_text(last_used_text.into());
        window.set_is_sensor_disabled_mode(false);

        let c1 = choice.clone();
        let w1 = window.as_weak();
        window.on_choice_while_using(move || {
            *c1.lock().unwrap() = UserPromptChoice::WhileUsingApp;
            if let Some(w) = w1.upgrade() { let _ = w.hide(); }
        });

        let c2 = choice.clone();
        let w2 = window.as_weak();
        window.on_choice_only_this_time(move || {
            *c2.lock().unwrap() = UserPromptChoice::OnlyThisTime;
            if let Some(w) = w2.upgrade() { let _ = w.hide(); }
        });

        let c3 = choice.clone();
        let w3 = window.as_weak();
        window.on_choice_dont_allow(move || {
            *c3.lock().unwrap() = UserPromptChoice::DontAllow;
            if let Some(w) = w3.upgrade() { let _ = w.hide(); }
        });

        let _ = window.show();
        let _ = slint::run_event_loop();

        let res = *choice.lock().unwrap();
        res
    }

    pub fn show_sensor_disabled_prompt(
        app: &AppIdentity,
        sensor: SensorType,
        last_used_text: &str,
    ) -> UserPromptChoice {
        let choice = Arc::new(Mutex::new(UserPromptChoice::Dismissed));
        let window = PermissionPromptWindow::new().unwrap();

        window.set_app_id(app.app_id.clone().into());
        window.set_app_name(app.display_name.clone().into());
        window.set_binary_name(app.binary_name.clone().into());
        window.set_sensor_name(sensor.to_string().into());
        window.set_sensor_icon(sensor.icon().into());
        window.set_prompt_title(format!("{} is turned off", sensor).into());
        window.set_prompt_subtitle(format!("{} wants to use your {}. To use this feature, turn on {} access.", app.display_name, sensor, sensor).into());
        window.set_last_used_text(last_used_text.into());
        window.set_is_sensor_disabled_mode(true);

        let c1 = choice.clone();
        let w1 = window.as_weak();
        window.on_choice_turn_on_always(move || {
            *c1.lock().unwrap() = UserPromptChoice::TurnOnAlways;
            if let Some(w) = w1.upgrade() { let _ = w.hide(); }
        });

        let c2 = choice.clone();
        let w2 = window.as_weak();
        window.on_choice_turn_on_once(move || {
            *c2.lock().unwrap() = UserPromptChoice::TurnOnOnce;
            if let Some(w) = w2.upgrade() { let _ = w.hide(); }
        });

        let c3 = choice.clone();
        let w3 = window.as_weak();
        window.on_choice_keep_off(move || {
            *c3.lock().unwrap() = UserPromptChoice::KeepOff;
            if let Some(w) = w3.upgrade() { let _ = w.hide(); }
        });

        let _ = window.show();
        let _ = slint::run_event_loop();

        let res = *choice.lock().unwrap();
        res
    }
}

