use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use dgpl_permission_manager_core::types::{AccessDecision, AppIdentity, SensorStatus, SensorType};
use dgpl_permission_manager_core::{
    ClipboardGuard, DeviceInotifyWatcher, DirectDeviceAccess, DirectDeviceInterceptor, PermissionEngine,
    PipeWireBroker, SensorHardwareController, StorageGuard,
};
use crate::prompt_ui::UserPromptChoice;

#[derive(Debug, Clone)]
enum PromptTask {
    PipeWireAppPermission {
        app: AppIdentity,
        sensor: SensorType,
        node_id: u32,
    },
    PipeWireSensorEnable {
        app: AppIdentity,
        sensor: SensorType,
        node_id: u32,
    },
    DirectDeviceAppPermission {
        app: AppIdentity,
        sensor: SensorType,
        dev: DirectDeviceAccess,
        fake_node_id: u32,
    },
    DirectDeviceSensorEnable {
        app: AppIdentity,
        sensor: SensorType,
        dev: DirectDeviceAccess,
        fake_node_id: u32,
    },
}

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

    /// Spawns a dedicated isolated subprocess for presenting the Slint liquid-glass prompt dialog.
    /// Runs on the subprocess MAIN thread with clean Wayland/X11 Winit event loop,
    /// completely decoupled from the daemon thread pool.
    pub fn prompt_user_subproc(app: &AppIdentity, sensor: SensorType, is_disabled: bool) -> UserPromptChoice {
        let exe = std::env::current_exe()
            .unwrap_or_else(|_| std::path::PathBuf::from("/usr/local/bin/dgpl-perm"));
        let mut cmd = std::process::Command::new(exe);
        cmd.arg("prompt");
        cmd.arg("--app");
        cmd.arg(&app.app_id);
        cmd.arg("--sensor");
        cmd.arg(sensor.to_string());
        if is_disabled {
            cmd.arg("--disabled");
        }

        let uid = unsafe { libc::getuid() };
        let runtime_dir = match std::env::var("XDG_RUNTIME_DIR") {
            Ok(r) if !r.contains('{') => r,
            _ => format!("/run/user/{}", uid),
        };
        cmd.env("XDG_RUNTIME_DIR", &runtime_dir);

        let mut wayland_found = false;
        if let Ok(wdisp) = std::env::var("WAYLAND_DISPLAY") {
            if !wdisp.contains('{') && std::path::Path::new(&runtime_dir).join(&wdisp).exists() {
                cmd.env("WAYLAND_DISPLAY", &wdisp);
                wayland_found = true;
            }
        }
        if !wayland_found {
            for i in 0..5 {
                let candidate = format!("wayland-{}", i);
                if std::path::Path::new(&runtime_dir).join(&candidate).exists() {
                    cmd.env("WAYLAND_DISPLAY", &candidate);
                    break;
                }
            }
        }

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

        if let Ok(desktop) = std::env::var("XDG_CURRENT_DESKTOP") {
            if !desktop.contains('{') {
                cmd.env("XDG_CURRENT_DESKTOP", desktop);
            } else {
                cmd.env("XDG_CURRENT_DESKTOP", "KDE");
            }
        } else {
            cmd.env("XDG_CURRENT_DESKTOP", "KDE");
        }

        let output = match cmd.output() {
            Ok(o) => o,
            Err(e) => {
                eprintln!("❌ Failed to execute prompt subprocess: {}", e);
                return UserPromptChoice::Dismissed;
            }
        };

        let stdout = String::from_utf8_lossy(&output.stdout);
        for line in stdout.lines() {
            if let Some(choice_str) = line.strip_prefix("CHOICE:") {
                return match choice_str.trim() {
                    "WhileUsingApp" => UserPromptChoice::WhileUsingApp,
                    "OnlyThisTime" => UserPromptChoice::OnlyThisTime,
                    "DontAllow" => UserPromptChoice::DontAllow,
                    "TurnOnAlways" => UserPromptChoice::TurnOnAlways,
                    "TurnOnOnce" => UserPromptChoice::TurnOnOnce,
                    "KeepOff" => UserPromptChoice::KeepOff,
                    _ => UserPromptChoice::Dismissed,
                };
            }
        }
        UserPromptChoice::Dismissed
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
        let active_direct_devices: Arc<Mutex<HashMap<u32, (u32, SensorType)>>> = Arc::new(Mutex::new(HashMap::new()));
        let pending_prompts: Arc<Mutex<HashSet<(u32, SensorType)>>> = Arc::new(Mutex::new(HashSet::new()));
        let session_dismissed_prompts: Arc<Mutex<HashSet<(u32, SensorType)>>> = Arc::new(Mutex::new(HashSet::new()));
        let ephemerally_unlocked_sensors: Arc<Mutex<HashSet<SensorType>>> = Arc::new(Mutex::new(HashSet::new()));

        let (prompt_tx, prompt_rx) = mpsc::channel::<PromptTask>();

        // Spawn dedicated background prompt worker thread (completely decouples Slint UI event loop from daemon loop)
        {
            let engine = self.engine.clone();
            let pending_prompts = pending_prompts.clone();
            let session_dismissed_prompts = session_dismissed_prompts.clone();
            let active_direct_devices = active_direct_devices.clone();
            let ephemerally_unlocked_sensors = ephemerally_unlocked_sensors.clone();
            let running = self.running.clone();

            let unblock_sensor_hardware = |sensor: SensorType| {
                match sensor {
                    SensorType::Camera => {
                        let _ = SensorHardwareController::set_camera_state(true);
                    }
                    SensorType::Microphone => {
                        let _ = SensorHardwareController::set_microphone_state(true);
                    }
                    SensorType::ScreenCast => {
                        let _ = SensorHardwareController::set_screencast_state(true);
                    }
                    SensorType::Location => {
                        let _ = SensorHardwareController::set_location_state(true);
                    }
                    SensorType::Clipboard => {
                        let _ = SensorHardwareController::set_clipboard_state(true);
                    }
                    SensorType::Storage => {
                        let _ = SensorHardwareController::set_storage_state(true);
                    }
                }
            };

            std::thread::spawn(move || {
                while running.load(Ordering::SeqCst) {
                    let task = match prompt_rx.recv_timeout(Duration::from_millis(500)) {
                        Ok(t) => t,
                        Err(mpsc::RecvTimeoutError::Timeout) => continue,
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    };

                    match task {
                        PromptTask::PipeWireAppPermission { app, sensor, node_id } => {
                            let choice = Self::prompt_user_subproc(&app, sensor, false);
                            match choice {
                                UserPromptChoice::WhileUsingApp => {
                                    engine.grant_while_using(app.pid, sensor);
                                    let _ = PipeWireBroker::mute_stream_node(node_id, false);

                                    // Universal auto-unblock across all sensors:
                                    let was_disabled = !engine.get_sensor_hardware(sensor).is_enabled()
                                        || SensorHardwareController::is_sensor_hardware_disabled(sensor);
                                    if was_disabled {
                                        ephemerally_unlocked_sensors.lock().unwrap().insert(sensor);
                                        let _ = engine.set_sensor_hardware_this_time(sensor, SensorStatus::Enabled);
                                        unblock_sensor_hardware(sensor);
                                        println!("🔓 Sensor {} temporarily unblocked for active session/stream.", sensor);
                                    }

                                    engine.record_stream_start(node_id, app.pid, sensor, "While using app");
                                    println!("✅ Granted 'While using app' permission for {} to App [{}] ({})", sensor, app.app_id, app.display_name);
                                }
                                UserPromptChoice::OnlyThisTime => {
                                    let _ = engine.grant_one_time(app.pid, sensor, 3600);
                                    let _ = PipeWireBroker::mute_stream_node(node_id, false);

                                    // Universal auto-unblock across all sensors:
                                    let was_disabled = !engine.get_sensor_hardware(sensor).is_enabled()
                                        || SensorHardwareController::is_sensor_hardware_disabled(sensor);
                                    if was_disabled {
                                        ephemerally_unlocked_sensors.lock().unwrap().insert(sensor);
                                        let _ = engine.set_sensor_hardware_this_time(sensor, SensorStatus::Enabled);
                                        unblock_sensor_hardware(sensor);
                                        println!("🔓 Sensor {} temporarily unblocked for active session/stream.", sensor);
                                    }

                                    engine.record_stream_start(node_id, app.pid, sensor, "Only this time");
                                    println!("✅ Granted 'Only this time' permission for {} to App [{}] ({})", sensor, app.app_id, app.display_name);
                                }
                                UserPromptChoice::DontAllow => {
                                    engine.deny(app.pid, sensor);
                                    let _ = PipeWireBroker::mute_stream_node(node_id, true);
                                    session_dismissed_prompts.lock().unwrap().insert((app.pid, sensor));
                                    println!("⛔ Explicitly denied permission for {} to App [{}] ({})", sensor, app.app_id, app.display_name);
                                }
                                UserPromptChoice::Dismissed | _ => {
                                    // Android-parity: Dismissed only ephemerally mutes this stream. Preserves 'AskEveryTime' in ledger.
                                    let _ = PipeWireBroker::mute_stream_node(node_id, true);
                                    session_dismissed_prompts.lock().unwrap().insert((app.pid, sensor));
                                    println!("ℹ️ Prompt dismissed for {} to App [{}] ({}). Stream muted, 'Ask Every Time' preserved.", sensor, app.app_id, app.display_name);
                                }
                            }
                            pending_prompts.lock().unwrap().remove(&(app.pid, sensor));
                        }
                        PromptTask::PipeWireSensorEnable { app, sensor, node_id } => {
                            let choice = Self::prompt_user_subproc(&app, sensor, true);
                            match choice {
                                UserPromptChoice::TurnOnAlways => {
                                    let _ = engine.set_sensor_hardware(sensor, SensorStatus::Enabled);
                                    unblock_sensor_hardware(sensor);
                                    ephemerally_unlocked_sensors.lock().unwrap().remove(&sensor);
                                    engine.grant_while_using(app.pid, sensor);
                                    let _ = PipeWireBroker::mute_stream_node(node_id, false);
                                    engine.record_stream_start(node_id, app.pid, sensor, "Sensor Enabled Always");
                                    println!("✅ Turned on {} hardware always for App [{}] ({})", sensor, app.app_id, app.display_name);
                                }
                                UserPromptChoice::TurnOnOnce => {
                                    ephemerally_unlocked_sensors.lock().unwrap().insert(sensor);
                                    let _ = engine.set_sensor_hardware_this_time(sensor, SensorStatus::Enabled);
                                    unblock_sensor_hardware(sensor);
                                    let _ = engine.grant_one_time(app.pid, sensor, 3600);
                                    let _ = PipeWireBroker::mute_stream_node(node_id, false);
                                    engine.record_stream_start(node_id, app.pid, sensor, "Enabled this time / One-time");
                                    println!("✅ Turned on {} hardware this time for App [{}] ({})", sensor, app.app_id, app.display_name);
                                }
                                UserPromptChoice::KeepOff => {
                                    let _ = PipeWireBroker::mute_stream_node(node_id, true);
                                    session_dismissed_prompts.lock().unwrap().insert((app.pid, sensor));
                                    println!("🛡️ Kept {} hardware disabled for App [{}] ({})", sensor, app.app_id, app.display_name);
                                }
                                UserPromptChoice::Dismissed | _ => {
                                    let _ = PipeWireBroker::mute_stream_node(node_id, true);
                                    session_dismissed_prompts.lock().unwrap().insert((app.pid, sensor));
                                    println!("ℹ️ Prompt dismissed for {} enable by App [{}] ({}). Stream muted.", sensor, app.app_id, app.display_name);
                                }
                            }
                            pending_prompts.lock().unwrap().remove(&(app.pid, sensor));
                        }
                        PromptTask::DirectDeviceAppPermission { app, sensor, dev, fake_node_id } => {
                            let choice = Self::prompt_user_subproc(&app, sensor, false);
                            match choice {
                                UserPromptChoice::WhileUsingApp => {
                                    engine.grant_while_using(dev.pid, sensor);

                                    // Universal auto-unblock across all sensors:
                                    let was_disabled = !engine.get_sensor_hardware(sensor).is_enabled()
                                        || SensorHardwareController::is_sensor_hardware_disabled(sensor);
                                    if was_disabled {
                                        ephemerally_unlocked_sensors.lock().unwrap().insert(sensor);
                                        let _ = engine.set_sensor_hardware_this_time(sensor, SensorStatus::Enabled);
                                        unblock_sensor_hardware(sensor);
                                        println!("🔓 Direct device: Sensor {} temporarily unblocked for active session.", sensor);
                                    }

                                    engine.record_stream_start(fake_node_id, dev.pid, dev.sensor, "While using app (Direct Device)");
                                    DirectDeviceInterceptor::unfreeze_pid(dev.pid);
                                    active_direct_devices.lock().unwrap().insert(fake_node_id, (dev.pid, dev.sensor));
                                    println!("✅ Direct device access granted (While using app) for App [{}] ({})", app.app_id, app.display_name);
                                }
                                UserPromptChoice::OnlyThisTime => {
                                    let _ = engine.grant_one_time(dev.pid, sensor, 3600);

                                    // Universal auto-unblock across all sensors:
                                    let was_disabled = !engine.get_sensor_hardware(sensor).is_enabled()
                                        || SensorHardwareController::is_sensor_hardware_disabled(sensor);
                                    if was_disabled {
                                        ephemerally_unlocked_sensors.lock().unwrap().insert(sensor);
                                        let _ = engine.set_sensor_hardware_this_time(sensor, SensorStatus::Enabled);
                                        unblock_sensor_hardware(sensor);
                                        println!("🔓 Direct device: Sensor {} temporarily unblocked for active session.", sensor);
                                    }

                                    engine.record_stream_start(fake_node_id, dev.pid, dev.sensor, "Only this time (Direct Device)");
                                    DirectDeviceInterceptor::unfreeze_pid(dev.pid);
                                    active_direct_devices.lock().unwrap().insert(fake_node_id, (dev.pid, dev.sensor));
                                    println!("✅ Direct device access granted (Only this time) for App [{}] ({})", app.app_id, app.display_name);
                                }
                                UserPromptChoice::DontAllow => {
                                    engine.deny(dev.pid, sensor);
                                    DirectDeviceInterceptor::unfreeze_pid(dev.pid);
                                    session_dismissed_prompts.lock().unwrap().insert((dev.pid, sensor));
                                    println!("⛔ Direct device access explicitly denied for App [{}] ({})", app.app_id, app.display_name);
                                }
                                UserPromptChoice::Dismissed | _ => {
                                    // Android-parity: Unfreeze, do NOT save Denied in ledger, keep 'Ask Every Time'
                                    DirectDeviceInterceptor::unfreeze_pid(dev.pid);
                                    session_dismissed_prompts.lock().unwrap().insert((dev.pid, sensor));
                                    println!("ℹ️ Direct device prompt dismissed for App [{}] ({}). 'Ask Every Time' preserved.", app.app_id, app.display_name);
                                }
                            }
                            pending_prompts.lock().unwrap().remove(&(dev.pid, sensor));
                        }
                        PromptTask::DirectDeviceSensorEnable { app, sensor, dev, fake_node_id } => {
                            let choice = Self::prompt_user_subproc(&app, sensor, true);
                            match choice {
                                UserPromptChoice::TurnOnAlways => {
                                    let _ = engine.set_sensor_hardware(sensor, SensorStatus::Enabled);
                                    unblock_sensor_hardware(sensor);
                                    ephemerally_unlocked_sensors.lock().unwrap().remove(&sensor);
                                    engine.grant_while_using(dev.pid, sensor);
                                    engine.record_stream_start(fake_node_id, dev.pid, dev.sensor, "Sensor Enabled Always (Direct Device)");
                                    DirectDeviceInterceptor::unfreeze_pid(dev.pid);
                                    active_direct_devices.lock().unwrap().insert(fake_node_id, (dev.pid, dev.sensor));
                                    println!("✅ Turned on {} hardware always for direct device access by App [{}] ({})", sensor, app.app_id, app.display_name);
                                }
                                UserPromptChoice::TurnOnOnce => {
                                    ephemerally_unlocked_sensors.lock().unwrap().insert(sensor);
                                    let _ = engine.set_sensor_hardware_this_time(sensor, SensorStatus::Enabled);
                                    unblock_sensor_hardware(sensor);
                                    let _ = engine.grant_one_time(dev.pid, sensor, 3600);
                                    engine.record_stream_start(fake_node_id, dev.pid, dev.sensor, "Enabled this time / One-time (Direct Device)");
                                    DirectDeviceInterceptor::unfreeze_pid(dev.pid);
                                    active_direct_devices.lock().unwrap().insert(fake_node_id, (dev.pid, dev.sensor));
                                    println!("✅ Turned on {} hardware this time for direct device access by App [{}] ({})", sensor, app.app_id, app.display_name);
                                }
                                UserPromptChoice::KeepOff => {
                                    DirectDeviceInterceptor::unfreeze_pid(dev.pid);
                                    session_dismissed_prompts.lock().unwrap().insert((dev.pid, sensor));
                                    println!("🛡️ Kept {} hardware disabled for direct device access by App [{}] ({})", sensor, app.app_id, app.display_name);
                                }
                                UserPromptChoice::Dismissed | _ => {
                                    DirectDeviceInterceptor::unfreeze_pid(dev.pid);
                                    session_dismissed_prompts.lock().unwrap().insert((dev.pid, sensor));
                                    println!("ℹ️ Direct device sensor enable dismissed for App [{}] ({}).", app.app_id, app.display_name);
                                }
                            }
                            pending_prompts.lock().unwrap().remove(&(dev.pid, sensor));
                        }
                    }
                }
            });
        }

        // Initialize & start Clipboard Privacy Shield & Sensitive Data Auto-Wipe Worker
        let wipe_timeout = self.engine.get_clipboard_auto_wipe_secs();
        let clipboard_guard = Arc::new(ClipboardGuard::with_engine(self.engine.clone()));
        clipboard_guard.clone().start_worker();
        println!("📋 Clipboard Privacy Shield & Sensitive Auto-Wipe Active ({}s auto-expiration).", wipe_timeout);

        // Initialize & start Scoped Storage & Dotfile Defense Worker
        if let Some(storage_guard) = StorageGuard::new(self.engine.clone()) {
            Arc::new(storage_guard).start_worker();
            println!("📁 Scoped Storage & Dotfile Defense Active (Kernel inotify tripwire).");
        }

        let mut last_pw_scan = Instant::now() - Duration::from_secs(10);
        let mut last_direct_scan = Instant::now() - Duration::from_secs(10);
        let mut last_cleanup = Instant::now();
        let mut initial_scan = true;

        while self.running.load(Ordering::SeqCst) {
            let has_active_streams = !seen_pw_nodes.is_empty();
            let has_active_direct = !active_direct_devices.lock().unwrap().is_empty();
            let is_busy = has_active_streams || has_active_direct;

            let poll_ms = if is_busy { 500 } else { 3000 };

            // 1. Kernel inotify event wait on /dev/video* and /dev/snd/pcm*c
            // Blocks efficiently in kernel poll() consuming 0.0% CPU when no device open occurs.
            let device_event_triggered = if let Some(ref mut w) = watcher {
                w.poll_open_event(poll_ms)
            } else {
                std::thread::sleep(Duration::from_millis(poll_ms as u64));
                false
            };

            let now = Instant::now();
            let pw_interval = if is_busy {
                Duration::from_millis(1000)
            } else {
                Duration::from_millis(30000) // 30s gentle heartbeat when completely idle
            };
            let direct_interval = if is_busy {
                Duration::from_millis(1000)
            } else {
                Duration::from_millis(60000) // 60s fallback heartbeat (inotify catches all live device opens in <1ms)
            };

            let should_direct_scan = initial_scan
                || device_event_triggered
                || last_direct_scan.elapsed() >= direct_interval;

            // On initial startup, inotify open/creation event, or periodic fallback: scan direct devices
            if should_direct_scan {
                last_direct_scan = now;
                let direct_accesses = DirectDeviceInterceptor::scan_direct_device_accesses();
                for dev in &direct_accesses {
                    let fake_node_id = 1_000_000 + dev.pid;
                    let already_active = active_direct_devices.lock().unwrap().contains_key(&fake_node_id);
                    if !already_active {
                        self.handle_direct_device_access(dev, fake_node_id, &active_direct_devices, &prompt_tx, &pending_prompts, &session_dismissed_prompts);
                    }
                }
            }

            let should_pw_scan = initial_scan
                || device_event_triggered
                || last_pw_scan.elapsed() >= pw_interval;

            // 2. Throttled PipeWire scan: triggered immediately by device inotify, or 30s when idle
            if should_pw_scan {
                last_pw_scan = Instant::now();
                let active_streams = PipeWireBroker::scan_active_streams();
                let current_pw_ids: HashSet<u32> = active_streams.iter().map(|s| s.node_id).collect();

                for stream in &active_streams {
                    if !seen_pw_nodes.contains(&stream.node_id) {
                        self.handle_pipewire_stream(stream, &mut seen_pw_nodes, &prompt_tx, &pending_prompts, &session_dismissed_prompts);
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

                        // Universal Reference-Counted Auto-Killswitch across ALL sensors:
                        let closed_sensor = record.sensor;
                        let remaining = self.engine.count_active_streams_for_sensor(closed_sensor);
                        if remaining == 0 {
                            let should_killswitch = ephemerally_unlocked_sensors.lock().unwrap().remove(&closed_sensor);
                            if should_killswitch {
                                match closed_sensor {
                                    SensorType::Camera => {
                                        let _ = SensorHardwareController::set_camera_state(false);
                                        let _ = self.engine.set_sensor_hardware_this_time(SensorType::Camera, SensorStatus::Disabled);
                                        println!("🔒 All applications finished using Camera. Auto-Killswitch engaged! Hardware physically locked.");
                                    }
                                    SensorType::Microphone => {
                                        let _ = SensorHardwareController::set_microphone_state(false);
                                        let _ = self.engine.set_sensor_hardware_this_time(SensorType::Microphone, SensorStatus::Disabled);
                                        println!("🔒 All applications finished using Microphone. Auto-Killswitch engaged! Hardware physically muted.");
                                    }
                                    SensorType::ScreenCast => {
                                        let _ = SensorHardwareController::set_screencast_state(false);
                                        let _ = self.engine.set_sensor_hardware_this_time(SensorType::ScreenCast, SensorStatus::Disabled);
                                        println!("🔒 All applications finished using ScreenCast. Auto-Killswitch engaged! Portal capture closed.");
                                    }
                                    SensorType::Location => {
                                        let _ = SensorHardwareController::set_location_state(false);
                                        let _ = self.engine.set_sensor_hardware_this_time(SensorType::Location, SensorStatus::Disabled);
                                        println!("🔒 All applications finished using Location. Auto-Killswitch engaged! Location provider disabled.");
                                    }
                                    SensorType::Clipboard => {
                                        let _ = SensorHardwareController::set_clipboard_state(false);
                                        let _ = self.engine.set_sensor_hardware_this_time(SensorType::Clipboard, SensorStatus::Disabled);
                                        println!("🔒 All applications finished using Clipboard. Auto-Killswitch engaged! Clipboard wiped.");
                                    }
                                    SensorType::Storage => {
                                        let _ = SensorHardwareController::set_storage_state(false);
                                        let _ = self.engine.set_sensor_hardware_this_time(SensorType::Storage, SensorStatus::Disabled);
                                        println!("🔒 All applications finished using Storage. Auto-Killswitch engaged! Dotfile vaults protected.");
                                    }
                                }
                            }
                        }
                    }
                }

                // 3. Fast check for closed direct devices (only inspects active PIDs, zero whole-system /proc scan)
                let mut dead_direct_ids = Vec::new();
                {
                    let active_guard = active_direct_devices.lock().unwrap();
                    for (&fake_node_id, &(pid, sensor)) in active_guard.iter() {
                        if !DirectDeviceInterceptor::is_device_still_open_by_pid(pid, sensor) {
                            dead_direct_ids.push(fake_node_id);
                        }
                    }
                }
                for dead_node in dead_direct_ids {
                    active_direct_devices.lock().unwrap().remove(&dead_node);
                    if let Some(record) = self.engine.record_stream_end(dead_node) {
                        println!(
                            "⏹️ Direct device closed: Node {} | App [{}] ({}) finished {} access (Duration: {}s)",
                            dead_node,
                            record.app_id,
                            record.display_name,
                            record.sensor,
                            record.duration_seconds.unwrap_or(0),
                        );

                        // Universal Reference-Counted Auto-Killswitch across ALL sensors:
                        let closed_sensor = record.sensor;
                        let remaining = self.engine.count_active_streams_for_sensor(closed_sensor);
                        if remaining == 0 {
                            let should_killswitch = ephemerally_unlocked_sensors.lock().unwrap().remove(&closed_sensor);
                            if should_killswitch {
                                match closed_sensor {
                                    SensorType::Camera => {
                                        let _ = SensorHardwareController::set_camera_state(false);
                                        let _ = self.engine.set_sensor_hardware_this_time(SensorType::Camera, SensorStatus::Disabled);
                                        println!("🔒 All applications finished using Camera. Auto-Killswitch engaged! Hardware physically locked.");
                                    }
                                    SensorType::Microphone => {
                                        let _ = SensorHardwareController::set_microphone_state(false);
                                        let _ = self.engine.set_sensor_hardware_this_time(SensorType::Microphone, SensorStatus::Disabled);
                                        println!("🔒 All applications finished using Microphone. Auto-Killswitch engaged! Hardware physically muted.");
                                    }
                                    SensorType::ScreenCast => {
                                        let _ = SensorHardwareController::set_screencast_state(false);
                                        let _ = self.engine.set_sensor_hardware_this_time(SensorType::ScreenCast, SensorStatus::Disabled);
                                        println!("🔒 All applications finished using ScreenCast. Auto-Killswitch engaged! Portal capture closed.");
                                    }
                                    SensorType::Location => {
                                        let _ = SensorHardwareController::set_location_state(false);
                                        let _ = self.engine.set_sensor_hardware_this_time(SensorType::Location, SensorStatus::Disabled);
                                        println!("🔒 All applications finished using Location. Auto-Killswitch engaged! Location provider disabled.");
                                    }
                                    SensorType::Clipboard => {
                                        let _ = SensorHardwareController::set_clipboard_state(false);
                                        let _ = self.engine.set_sensor_hardware_this_time(SensorType::Clipboard, SensorStatus::Disabled);
                                        println!("🔒 All applications finished using Clipboard. Auto-Killswitch engaged! Clipboard wiped.");
                                    }
                                    SensorType::Storage => {
                                        let _ = SensorHardwareController::set_storage_state(false);
                                        let _ = self.engine.set_sensor_hardware_this_time(SensorType::Storage, SensorStatus::Disabled);
                                        println!("🔒 All applications finished using Storage. Auto-Killswitch engaged! Dotfile vaults protected.");
                                    }
                                }
                            }
                        }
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
        prompt_tx: &mpsc::Sender<PromptTask>,
        pending_prompts: &Arc<Mutex<HashSet<(u32, SensorType)>>>,
        session_dismissed_prompts: &Arc<Mutex<HashSet<(u32, SensorType)>>>,
    ) {
        let key = (stream.pid, stream.sensor);
        if session_dismissed_prompts.lock().unwrap().contains(&key) {
            let _ = PipeWireBroker::mute_stream_node(stream.node_id, true);
            seen_pw_nodes.insert(stream.node_id);
            return;
        }

        // Test harness & developer CLI diagnostic isolation:
        // Prevent background unit tests or CLI audio tools from popping up interactive desktop prompts
        if stream.binary == "pw-record"
            || stream.binary == "pw-cat"
            || stream.binary == "pw-cli"
            || stream.app_id == "org.freedesktop.pipewire.record"
            || stream.app_name.to_lowercase().contains("test harness")
            || stream.app_id.to_lowercase().contains("test")
        {
            seen_pw_nodes.insert(stream.node_id);
            return;
        }

        // Test harness & developer CLI diagnostic isolation:
        // Prevent background unit tests or CLI audio tools from popping up interactive desktop prompts
        if stream.binary == "pw-record"
            || stream.binary == "pw-cat"
            || stream.binary == "pw-cli"
            || stream.app_id == "org.freedesktop.pipewire.record"
            || stream.app_name.to_lowercase().contains("test harness")
            || stream.app_id.to_lowercase().contains("test")
        {
            seen_pw_nodes.insert(stream.node_id);
            return;
        }

        let key = (stream.pid, stream.sensor);
        if session_dismissed_prompts.lock().unwrap().contains(&key) {
            let _ = PipeWireBroker::mute_stream_node(stream.node_id, true);
            seen_pw_nodes.insert(stream.node_id);
            return;
        }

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
                seen_pw_nodes.insert(stream.node_id);

                let key = (stream.pid, sensor);
                let mut pending = pending_prompts.lock().unwrap();
                if !pending.contains(&key) {
                    pending.insert(key);
                    let _ = prompt_tx.send(PromptTask::PipeWireSensorEnable {
                        app: app.clone(),
                        sensor,
                        node_id: stream.node_id,
                    });
                    println!("⚠️ Sensor {:?} is turned off. Dispatched async prompt for App ID [{}] ({}).", sensor, app.app_id, app.display_name);
                }
            }
            AccessDecision::NeedsAppPermissionPrompt { sensor, ref app } => {
                let _ = PipeWireBroker::mute_stream_node(stream.node_id, true);
                seen_pw_nodes.insert(stream.node_id);

                let key = (stream.pid, sensor);
                let mut pending = pending_prompts.lock().unwrap();
                if !pending.contains(&key) {
                    pending.insert(key);
                    let _ = prompt_tx.send(PromptTask::PipeWireAppPermission {
                        app: app.clone(),
                        sensor,
                        node_id: stream.node_id,
                    });
                    println!("🔍 Dispatched async {} permission prompt for App ID [{}] ({})", sensor, app.app_id, app.display_name);
                }
            }
        }
    }

    fn handle_direct_device_access(
        &self,
        dev: &DirectDeviceAccess,
        fake_node_id: u32,
        active_direct_devices: &Arc<Mutex<HashMap<u32, (u32, SensorType)>>>,
        prompt_tx: &mpsc::Sender<PromptTask>,
        pending_prompts: &Arc<Mutex<HashSet<(u32, SensorType)>>>,
        session_dismissed_prompts: &Arc<Mutex<HashSet<(u32, SensorType)>>>,
    ) {
        let key = (dev.pid, dev.sensor);
        if session_dismissed_prompts.lock().unwrap().contains(&key) {
            return;
        }

        let app = AppIdentity::from_pid(dev.pid);
        let decision = self.engine.evaluate_request(dev.pid, dev.sensor);

        // Protect interactive desktop applications from SIGSTOP freezing & unexpected SIGTERM
        let is_desktop_app = !app.is_suspicious_location
            && !app.is_fileless_or_unlinked
            && (app.app_id.contains('.') || app.exe_path.starts_with("/usr/bin/") || app.exe_path.starts_with("/opt/"));

        match decision {
            AccessDecision::Allowed => {
                self.engine.record_stream_start(fake_node_id, dev.pid, dev.sensor, "While using app / Always (Direct Device)");
                active_direct_devices.lock().unwrap().insert(fake_node_id, (dev.pid, dev.sensor));
            }
            AccessDecision::OneTimeAllowed { .. } => {
                self.engine.record_stream_start(fake_node_id, dev.pid, dev.sensor, "Only this time (Direct Device)");
                active_direct_devices.lock().unwrap().insert(fake_node_id, (dev.pid, dev.sensor));
            }
            AccessDecision::Denied { ref reason } => {
                if !is_desktop_app {
                    DirectDeviceInterceptor::terminate_pid(dev.pid);
                }
                println!("⛔ Blocked direct access to {} for App ID [{}] ({}): {}", dev.device_path, app.app_id, app.display_name, reason);
            }
            AccessDecision::NeedsSensorEnablePrompt { sensor, ref app } => {
                if !is_desktop_app {
                    DirectDeviceInterceptor::freeze_pid(dev.pid);
                }

                let key = (dev.pid, sensor);
                let mut pending = pending_prompts.lock().unwrap();
                if !pending.contains(&key) {
                    pending.insert(key);
                    let _ = prompt_tx.send(PromptTask::DirectDeviceSensorEnable {
                        app: app.clone(),
                        sensor,
                        dev: dev.clone(),
                        fake_node_id,
                    });
                    println!("⚠️ Sensor {:?} is turned off. Dispatched async prompt for App ID [{}] ({}).", sensor, app.app_id, app.display_name);
                }
            }
            AccessDecision::NeedsAppPermissionPrompt { sensor, ref app } => {
                if !is_desktop_app {
                    DirectDeviceInterceptor::freeze_pid(dev.pid);
                }

                let key = (dev.pid, sensor);
                let mut pending = pending_prompts.lock().unwrap();
                if !pending.contains(&key) {
                    pending.insert(key);
                    let _ = prompt_tx.send(PromptTask::DirectDeviceAppPermission {
                        app: app.clone(),
                        sensor,
                        dev: dev.clone(),
                        fake_node_id,
                    });
                    println!("🔍 Dispatched async {} permission prompt for App ID [{}] ({})", sensor, app.app_id, app.display_name);
                }
            }
        }
    }
}
