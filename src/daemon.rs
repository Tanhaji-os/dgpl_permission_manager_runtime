use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use dgpl_permission_manager_core::types::{AccessDecision, AppIdentity, SensorStatus, SensorType};
use dgpl_permission_manager_core::{
    DeviceInotifyWatcher, DirectDeviceAccess, DirectDeviceInterceptor, PermissionEngine,
    PipeWireBroker, SensorHardwareController,
};
use crate::prompt_ui::{PromptDialog, UserPromptChoice};

pub struct PermissionDaemon {
    engine: PermissionEngine,
    running: Arc<AtomicBool>,
}

impl PermissionDaemon {
    #[allow(dead_code)]
    pub fn new() -> Self {
        Self::with_engine(PermissionEngine::new())
    }

    pub fn with_engine(engine: PermissionEngine) -> Self {
        Self {
            engine,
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

        let mut watcher = DeviceInotifyWatcher::new();
        if watcher.is_some() {
            println!("⚡ Kernel inotify device watcher initialized (0.0% idle CPU).");
        } else {
            eprintln!("⚠️ Warning: Inotify initialization failed, falling back to throttled polling.");
        }

        let mut seen_pw_nodes: HashSet<u32> = HashSet::new();
        let mut active_direct_devices: HashMap<u32, (u32, SensorType)> = HashMap::new();

        let mut last_pw_scan = Instant::now() - Duration::from_secs(10);
        let mut last_direct_scan = Instant::now() - Duration::from_secs(10);
        let mut last_cleanup = Instant::now();
        let mut initial_scan = true;

        while self.running.load(Ordering::SeqCst) {
            // 1. Kernel inotify event wait on /dev/video* and /dev/snd/pcm*c
            // Blocks in kernel poll() consuming 0.0% CPU when no device open occurs.
            let device_event_triggered = if let Some(ref mut w) = watcher {
                w.poll_open_event(250)
            } else {
                std::thread::sleep(Duration::from_millis(250));
                false
            };

            let now = Instant::now();
            let should_direct_scan = initial_scan
                || device_event_triggered
                || last_direct_scan.elapsed() >= Duration::from_millis(1000);

            // On initial startup, inotify open/creation event, or periodic 1000ms fallback: scan direct devices
            if should_direct_scan {
                last_direct_scan = now;
                let direct_accesses = DirectDeviceInterceptor::scan_direct_device_accesses();
                for dev in &direct_accesses {
                    let fake_node_id = 1_000_000 + dev.pid;
                    if !active_direct_devices.contains_key(&fake_node_id) {
                        self.handle_direct_device_access(dev, fake_node_id, &mut active_direct_devices);
                    }
                }
            }

            // 2. Throttled PipeWire scan (every 1000ms, not 100ms)
            if initial_scan || last_pw_scan.elapsed() >= Duration::from_millis(1000) {
                last_pw_scan = Instant::now();
                let active_streams = PipeWireBroker::scan_active_streams();
                let current_pw_ids: HashSet<u32> = active_streams.iter().map(|s| s.node_id).collect();

                for stream in &active_streams {
                    if !seen_pw_nodes.contains(&stream.node_id) {
                        self.handle_pipewire_stream(stream, &mut seen_pw_nodes);
                    }
                }

                // Remove dead PipeWire streams
                let dead_pw: Vec<u32> = seen_pw_nodes.difference(&current_pw_ids).cloned().collect();
                for dead_node in dead_pw {
                    seen_pw_nodes.remove(&dead_node);
                    if let Some(record) = self.engine.record_stream_end(dead_node) {
                        println!(
                            "⏹️ Stream closed: Node {} | App [{}] ({}) finished {} access (Duration: {}s)",
                            dead_node,
                            record.app_id,
                            record.display_name,
                            record.sensor,
                            record.duration_seconds.unwrap_or(0),
                        );
                    }
                }

                // 3. Fast check for closed direct devices (only inspects active PIDs, zero whole-system /proc scan)
                let mut dead_direct_ids = Vec::new();
                for (&fake_node_id, &(pid, sensor)) in &active_direct_devices {
                    if !DirectDeviceInterceptor::is_device_still_open_by_pid(pid, sensor) {
                        dead_direct_ids.push(fake_node_id);
                    }
                }
                for dead_node in dead_direct_ids {
                    active_direct_devices.remove(&dead_node);
                    if let Some(record) = self.engine.record_stream_end(dead_node) {
                        println!(
                            "⏹️ Direct device closed: Node {} | App [{}] ({}) finished {} access (Duration: {}s)",
                            dead_node,
                            record.app_id,
                            record.display_name,
                            record.sensor,
                            record.duration_seconds.unwrap_or(0),
                        );
                    }
                }

                initial_scan = false;
            }

            // 4. Cleanup dead & expired tokens (every 5 seconds)
            if last_cleanup.elapsed() >= Duration::from_secs(5) {
                self.engine.lifecycle.cleanup_dead_and_expired();
                last_cleanup = Instant::now();
            }
        }

        println!("👋 DGPL Permission Daemon shutdown complete.");
    }

    fn handle_pipewire_stream(
        &self,
        stream: &dgpl_permission_manager_core::pipewire_broker::DetectedStream,
        seen_pw_nodes: &mut HashSet<u32>,
    ) {
        let app = AppIdentity::from_pid(stream.pid);
        let decision = self.engine.evaluate_request(stream.pid, stream.sensor);

        match decision {
            AccessDecision::Allowed => {
                let _ = PipeWireBroker::mute_stream_node(stream.node_id, false);
                if stream.sensor == SensorType::Microphone && SensorHardwareController::is_microphone_muted() {
                    let _ = SensorHardwareController::set_microphone_state(true);
                }
                self.engine.record_stream_start(stream.node_id, stream.pid, stream.sensor, "While using app / Always");
                seen_pw_nodes.insert(stream.node_id);
            }
            AccessDecision::OneTimeAllowed { .. } => {
                let _ = PipeWireBroker::mute_stream_node(stream.node_id, false);
                if stream.sensor == SensorType::Microphone && SensorHardwareController::is_microphone_muted() {
                    let _ = SensorHardwareController::set_microphone_state(true);
                }
                self.engine.record_stream_start(stream.node_id, stream.pid, stream.sensor, "Only this time");
                seen_pw_nodes.insert(stream.node_id);
            }
            AccessDecision::Denied { ref reason } => {
                let _ = PipeWireBroker::mute_stream_node(stream.node_id, true);
                println!("⛔ Blocked stream node {} for App ID [{}] ({}): {}", stream.node_id, app.app_id, app.display_name, reason);
                seen_pw_nodes.insert(stream.node_id);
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
                        if sensor == SensorType::Microphone && SensorHardwareController::is_microphone_muted() {
                            let _ = SensorHardwareController::set_microphone_state(true);
                        }
                        self.engine.record_stream_start(stream.node_id, stream.pid, stream.sensor, "Sensor Enabled Always");
                        seen_pw_nodes.insert(stream.node_id);
                    }
                    UserPromptChoice::TurnOnOnce => {
                        let _ = self.engine.set_sensor_hardware_this_time(sensor, SensorStatus::Enabled);
                        let _ = self.engine.grant_one_time(stream.pid, sensor, 3600);
                        let _ = PipeWireBroker::mute_stream_node(stream.node_id, false);
                        if sensor == SensorType::Microphone && SensorHardwareController::is_microphone_muted() {
                            let _ = SensorHardwareController::set_microphone_state(true);
                        }
                        self.engine.record_stream_start(stream.node_id, stream.pid, stream.sensor, "Enabled this time / One-time");
                        seen_pw_nodes.insert(stream.node_id);
                    }
                    _ => {
                        let _ = PipeWireBroker::mute_stream_node(stream.node_id, true);
                        seen_pw_nodes.insert(stream.node_id);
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
                        if sensor == SensorType::Microphone && SensorHardwareController::is_microphone_muted() {
                            let _ = SensorHardwareController::set_microphone_state(true);
                        }
                        self.engine.record_stream_start(stream.node_id, stream.pid, stream.sensor, "While using app");
                        seen_pw_nodes.insert(stream.node_id);
                    }
                    UserPromptChoice::OnlyThisTime => {
                        self.engine.grant_one_time(stream.pid, sensor, 3600);
                        let _ = PipeWireBroker::mute_stream_node(stream.node_id, false);
                        if sensor == SensorType::Microphone && SensorHardwareController::is_microphone_muted() {
                            let _ = SensorHardwareController::set_microphone_state(true);
                        }
                        self.engine.record_stream_start(stream.node_id, stream.pid, stream.sensor, "Only this time");
                        seen_pw_nodes.insert(stream.node_id);
                    }
                    UserPromptChoice::DontAllow => {
                        self.engine.deny(stream.pid, sensor);
                        let _ = PipeWireBroker::mute_stream_node(stream.node_id, true);
                        seen_pw_nodes.insert(stream.node_id);
                    }
                    _ => {
                        let _ = PipeWireBroker::mute_stream_node(stream.node_id, true);
                        seen_pw_nodes.insert(stream.node_id);
                    }
                }
            }
        }
    }

    fn handle_direct_device_access(
        &self,
        dev: &DirectDeviceAccess,
        fake_node_id: u32,
        active_direct_devices: &mut HashMap<u32, (u32, SensorType)>,
    ) {
        let app = AppIdentity::from_pid(dev.pid);
        let decision = self.engine.evaluate_request(dev.pid, dev.sensor);

        match decision {
            AccessDecision::Allowed => {
                self.engine.record_stream_start(fake_node_id, dev.pid, dev.sensor, "While using app / Always (Direct Device)");
                active_direct_devices.insert(fake_node_id, (dev.pid, dev.sensor));
            }
            AccessDecision::OneTimeAllowed { .. } => {
                self.engine.record_stream_start(fake_node_id, dev.pid, dev.sensor, "Only this time (Direct Device)");
                active_direct_devices.insert(fake_node_id, (dev.pid, dev.sensor));
            }
            AccessDecision::Denied { ref reason } => {
                DirectDeviceInterceptor::terminate_pid(dev.pid);
                println!("⛔ Blocked direct access to {} for App ID [{}] ({}): {}", dev.device_path, app.app_id, app.display_name, reason);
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
                        active_direct_devices.insert(fake_node_id, (dev.pid, dev.sensor));
                    }
                    UserPromptChoice::TurnOnOnce => {
                        let _ = self.engine.set_sensor_hardware_this_time(sensor, SensorStatus::Enabled);
                        let _ = self.engine.grant_one_time(dev.pid, sensor, 3600);
                        self.engine.record_stream_start(fake_node_id, dev.pid, dev.sensor, "Enabled this time / One-time (Direct Device)");
                        DirectDeviceInterceptor::unfreeze_pid(dev.pid);
                        active_direct_devices.insert(fake_node_id, (dev.pid, dev.sensor));
                    }
                    _ => {
                        DirectDeviceInterceptor::terminate_pid(dev.pid);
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
                        active_direct_devices.insert(fake_node_id, (dev.pid, dev.sensor));
                    }
                    UserPromptChoice::OnlyThisTime => {
                        self.engine.grant_one_time(dev.pid, sensor, 3600);
                        self.engine.record_stream_start(fake_node_id, dev.pid, dev.sensor, "Only this time (Direct Device)");
                        DirectDeviceInterceptor::unfreeze_pid(dev.pid);
                        active_direct_devices.insert(fake_node_id, (dev.pid, dev.sensor));
                    }
                    UserPromptChoice::DontAllow => {
                        self.engine.deny(dev.pid, sensor);
                        DirectDeviceInterceptor::terminate_pid(dev.pid);
                    }
                    _ => {
                        DirectDeviceInterceptor::terminate_pid(dev.pid);
                    }
                }
            }
        }
    }
}
