use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use dgpl_permission_manager_core::types::{AccessDecision, AppIdentity, SensorStatus};
use dgpl_permission_manager_core::{DirectDeviceInterceptor, PermissionEngine, PipeWireBroker};
use crate::prompt_ui::{PromptDialog, UserPromptChoice};

pub struct PermissionDaemon {
    engine: PermissionEngine,
    running: Arc<AtomicBool>,
}

impl PermissionDaemon {
    pub fn new() -> Self {
        Self {
            engine: PermissionEngine::new(),
            running: Arc::new(AtomicBool::new(true)),
        }
    }

    pub fn run(&self) {
        println!("🛡️ DGPL Permission Manager Daemon starting...");
        println!("🔒 Android-style 2-level runtime permission gating active.");

        let running = self.running.clone();
        ctrlc::set_handler(move || {
            println!("\n🛑 Received shutdown signal. Terminating daemon cleanly...");
            running.store(false, Ordering::SeqCst);
        }).expect("Error setting Ctrl-C handler");

        let mut seen_nodes: HashSet<u32> = HashSet::new();

        while self.running.load(Ordering::SeqCst) {
            let active_streams = PipeWireBroker::scan_active_streams();
            let direct_accesses = DirectDeviceInterceptor::scan_direct_device_accesses();

            let mut current_node_ids: HashSet<u32> = active_streams.iter().map(|s| s.node_id).collect();
            for dev in &direct_accesses {
                current_node_ids.insert(1_000_000 + dev.pid);
            }

            // 1. Process active PipeWire streams
            for stream in &active_streams {
                if !seen_nodes.contains(&stream.node_id) {
                    let app = AppIdentity::from_pid(stream.pid);
                    let decision = self.engine.evaluate_request(stream.pid, stream.sensor);

                    match decision {
                        AccessDecision::Allowed => {
                            let _ = PipeWireBroker::mute_stream_node(stream.node_id, false);
                            self.engine.record_stream_start(stream.node_id, stream.pid, stream.sensor, "While using app / Always");
                            seen_nodes.insert(stream.node_id);
                        }
                        AccessDecision::OneTimeAllowed { .. } => {
                            let _ = PipeWireBroker::mute_stream_node(stream.node_id, false);
                            self.engine.record_stream_start(stream.node_id, stream.pid, stream.sensor, "Only this time");
                            seen_nodes.insert(stream.node_id);
                        }
                        AccessDecision::Denied { ref reason } => {
                            let _ = PipeWireBroker::mute_stream_node(stream.node_id, true);
                            println!("⛔ Blocked stream node {} for App ID [{}] ({}): {}", stream.node_id, app.app_id, app.display_name, reason);
                            seen_nodes.insert(stream.node_id);
                        }
                        AccessDecision::NeedsSensorEnablePrompt { sensor, ref app } => {
                            let _ = PipeWireBroker::mute_stream_node(stream.node_id, true);
                            println!("⚠️ Sensor {:?} is turned off. App ID [{}] ({}) requested it.", sensor, app.app_id, app.display_name);

                            let last_used_text = if let Some(meta) = self.engine.get_app_last_used(&app.app_id, sensor) {
                                format!("Last accessed: {}", meta.relative_time_string(chrono::Local::now().timestamp()))
                            } else {
                                "Last accessed: Never used".to_string()
                            };

                            let choice = PromptDialog::show_sensor_disabled_prompt(app, sensor, &last_used_text);
                            match choice {
                                UserPromptChoice::TurnOnAlways => {
                                    let _ = self.engine.set_sensor_hardware(sensor, SensorStatus::Enabled);
                                    let _ = PipeWireBroker::mute_stream_node(stream.node_id, false);
                                    self.engine.record_stream_start(stream.node_id, stream.pid, stream.sensor, "Sensor Enabled Always");
                                    seen_nodes.insert(stream.node_id);
                                }
                                UserPromptChoice::TurnOnOnce => {
                                    let _ = self.engine.set_sensor_hardware_this_time(sensor, SensorStatus::Enabled);
                                    let _ = self.engine.grant_one_time(stream.pid, sensor, 3600);
                                    let _ = PipeWireBroker::mute_stream_node(stream.node_id, false);
                                    self.engine.record_stream_start(stream.node_id, stream.pid, stream.sensor, "Enabled this time / One-time");
                                    seen_nodes.insert(stream.node_id);
                                }
                                _ => {
                                    let _ = PipeWireBroker::mute_stream_node(stream.node_id, true);
                                    seen_nodes.insert(stream.node_id);
                                }
                            }
                        }
                        AccessDecision::NeedsAppPermissionPrompt { sensor, ref app } => {
                            let _ = PipeWireBroker::mute_stream_node(stream.node_id, true);
                            println!("🔍 Prompting user for {} permission: App ID [{}] ({})", sensor, app.app_id, app.display_name);

                            let last_used_text = if let Some(meta) = self.engine.get_app_last_used(&app.app_id, sensor) {
                                format!("Last accessed: {}", meta.relative_time_string(chrono::Local::now().timestamp()))
                            } else {
                                "Last accessed: Never used".to_string()
                            };

                            let choice = PromptDialog::show_app_permission_prompt(app, sensor, &last_used_text);
                            match choice {
                                UserPromptChoice::WhileUsingApp => {
                                    self.engine.grant_while_using(stream.pid, sensor);
                                    let _ = PipeWireBroker::mute_stream_node(stream.node_id, false);
                                    self.engine.record_stream_start(stream.node_id, stream.pid, stream.sensor, "While using app");
                                    seen_nodes.insert(stream.node_id);
                                }
                                UserPromptChoice::OnlyThisTime => {
                                    self.engine.grant_one_time(stream.pid, sensor, 3600);
                                    let _ = PipeWireBroker::mute_stream_node(stream.node_id, false);
                                    self.engine.record_stream_start(stream.node_id, stream.pid, stream.sensor, "Only this time");
                                    seen_nodes.insert(stream.node_id);
                                }
                                UserPromptChoice::DontAllow => {
                                    self.engine.deny(stream.pid, sensor);
                                    let _ = PipeWireBroker::mute_stream_node(stream.node_id, true);
                                    seen_nodes.insert(stream.node_id);
                                }
                                _ => {
                                    let _ = PipeWireBroker::mute_stream_node(stream.node_id, true);
                                    seen_nodes.insert(stream.node_id);
                                }
                            }
                        }
                    }
                }
            }

            // 2. Process Direct Hardware Device Accesses (/dev/video* and /dev/snd/pcm*c)
            for dev in &direct_accesses {
                let fake_node_id = 1_000_000 + dev.pid;
                if !seen_nodes.contains(&fake_node_id) {
                    let app = AppIdentity::from_pid(dev.pid);
                    let decision = self.engine.evaluate_request(dev.pid, dev.sensor);

                    match decision {
                        AccessDecision::Allowed => {
                            self.engine.record_stream_start(fake_node_id, dev.pid, dev.sensor, "While using app / Always (Direct Device)");
                            seen_nodes.insert(fake_node_id);
                        }
                        AccessDecision::OneTimeAllowed { .. } => {
                            self.engine.record_stream_start(fake_node_id, dev.pid, dev.sensor, "Only this time (Direct Device)");
                            seen_nodes.insert(fake_node_id);
                        }
                        AccessDecision::Denied { ref reason } => {
                            DirectDeviceInterceptor::terminate_pid(dev.pid);
                            println!("⛔ Blocked direct access to {} for App ID [{}] ({}): {}", dev.device_path, app.app_id, app.display_name, reason);
                            seen_nodes.insert(fake_node_id);
                        }
                        AccessDecision::NeedsSensorEnablePrompt { sensor, ref app } => {
                            // Instant kernel freeze so zero frames/audio leak
                            DirectDeviceInterceptor::freeze_pid(dev.pid);
                            println!("⚠️ Sensor {:?} is turned off. Direct hardware [{}] opened by App ID [{}] ({}). Process FROZEN.", sensor, dev.device_path, app.app_id, app.display_name);

                            let last_used_text = if let Some(meta) = self.engine.get_app_last_used(&app.app_id, sensor) {
                                format!("Last accessed: {}", meta.relative_time_string(chrono::Local::now().timestamp()))
                            } else {
                                "Last accessed: Never used".to_string()
                            };

                            let choice = PromptDialog::show_sensor_disabled_prompt(app, sensor, &last_used_text);
                            match choice {
                                UserPromptChoice::TurnOnAlways => {
                                    let _ = self.engine.set_sensor_hardware(sensor, SensorStatus::Enabled);
                                    self.engine.grant_while_using(dev.pid, sensor);
                                    self.engine.record_stream_start(fake_node_id, dev.pid, dev.sensor, "Sensor Enabled Always (Direct Device)");
                                    DirectDeviceInterceptor::unfreeze_pid(dev.pid);
                                    seen_nodes.insert(fake_node_id);
                                }
                                UserPromptChoice::TurnOnOnce => {
                                    let _ = self.engine.set_sensor_hardware_this_time(sensor, SensorStatus::Enabled);
                                    let _ = self.engine.grant_one_time(dev.pid, sensor, 3600);
                                    self.engine.record_stream_start(fake_node_id, dev.pid, dev.sensor, "Enabled this time / One-time (Direct Device)");
                                    DirectDeviceInterceptor::unfreeze_pid(dev.pid);
                                    seen_nodes.insert(fake_node_id);
                                }
                                _ => {
                                    DirectDeviceInterceptor::terminate_pid(dev.pid);
                                    seen_nodes.insert(fake_node_id);
                                }
                            }
                        }
                        AccessDecision::NeedsAppPermissionPrompt { sensor, ref app } => {
                            // Instant kernel freeze so zero frames/audio leak
                            DirectDeviceInterceptor::freeze_pid(dev.pid);
                            println!("🔍 Prompting user for {} permission: Direct hardware [{}] opened by App ID [{}] ({}). Process FROZEN.", sensor, dev.device_path, app.app_id, app.display_name);

                            let last_used_text = if let Some(meta) = self.engine.get_app_last_used(&app.app_id, sensor) {
                                format!("Last accessed: {}", meta.relative_time_string(chrono::Local::now().timestamp()))
                            } else {
                                "Last accessed: Never used".to_string()
                            };

                            let choice = PromptDialog::show_app_permission_prompt(app, sensor, &last_used_text);
                            match choice {
                                UserPromptChoice::WhileUsingApp => {
                                    self.engine.grant_while_using(dev.pid, sensor);
                                    self.engine.record_stream_start(fake_node_id, dev.pid, dev.sensor, "While using app (Direct Device)");
                                    DirectDeviceInterceptor::unfreeze_pid(dev.pid);
                                    seen_nodes.insert(fake_node_id);
                                }
                                UserPromptChoice::OnlyThisTime => {
                                    self.engine.grant_one_time(dev.pid, sensor, 3600);
                                    self.engine.record_stream_start(fake_node_id, dev.pid, dev.sensor, "Only this time (Direct Device)");
                                    DirectDeviceInterceptor::unfreeze_pid(dev.pid);
                                    seen_nodes.insert(fake_node_id);
                                }
                                UserPromptChoice::DontAllow => {
                                    self.engine.deny(dev.pid, sensor);
                                    DirectDeviceInterceptor::terminate_pid(dev.pid);
                                    seen_nodes.insert(fake_node_id);
                                }
                                _ => {
                                    DirectDeviceInterceptor::terminate_pid(dev.pid);
                                    seen_nodes.insert(fake_node_id);
                                }
                            }
                        }
                    }
                }
            }

            // 3. Remove dead streams and record session end
            for dead_node in seen_nodes.difference(&current_node_ids) {
                if let Some(record) = self.engine.record_stream_end(*dead_node) {
                    println!(
                        "⏹️ Stream closed: Node {} | App [{}] ({}) finished {} access (Duration: {}s)",
                        *dead_node,
                        record.app_id,
                        record.display_name,
                        record.sensor,
                        record.duration_seconds.unwrap_or(0),
                    );
                }
            }
            seen_nodes.retain(|id| current_node_ids.contains(id));

            // 4. Cleanup expired tokens & dead process sessions
            self.engine.lifecycle.cleanup_dead_and_expired();

            std::thread::sleep(Duration::from_millis(100));
        }

        println!("👋 DGPL Permission Daemon shutdown complete.");
    }
}
