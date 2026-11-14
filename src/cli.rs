use std::env;
use ksni::blocking::TrayMethods;
use dgpl_permission_manager_core::types::{AppIdentity, PermissionState, SensorStatus, SensorType};
use dgpl_permission_manager_core::PermissionEngine;
use crate::daemon::PermissionDaemon;
use crate::prompt_ui::PromptDialog;
use crate::tray::PrivacyTray;

pub struct CliHandler;

impl CliHandler {
    pub fn run() {
        let args: Vec<String> = env::args().collect();
        if args.len() < 2 {
            Self::print_help();
            return;
        }

        let cmd = args[1].to_lowercase();
        match cmd.as_str() {
            "status" => Self::cmd_status(),
            "probe" | "hardware" => Self::cmd_probe(&args[2..]),
            "sensor" => Self::cmd_sensor(&args[2..]),
            "clipboard" | "clip" => Self::cmd_clipboard(&args[2..]),
            "storage" | "store" | "disk" | "fs" => Self::cmd_storage(&args[2..]),
            "list" | "apps" => Self::cmd_list(),
            "history" | "timeline" => Self::cmd_history(&args[2..]),
            "grant" => Self::cmd_grant(&args[2..]),
            "revoke" => Self::cmd_revoke(&args[2..]),
            "audit" => Self::cmd_audit(),
            "manage" | "gui" => {
                let engine = PermissionEngine::new();
                crate::manager_ui::ManagerDialog::show(engine);
            }
            "prompt" => crate::prompt_ui::PromptDialog::run_prompt_cli(&args[2..]),
            "test-prompt" => Self::cmd_test_prompt(&args[2..]),
            "daemon" | "service" => {
                Self::run_daemon();
            }
            "tray" => {
                let engine = PermissionEngine::new();
                let tray = PrivacyTray::new(engine);
                println!("🛡️ DGPL Privacy Tray active with live Green Privacy Dot.");
                let handle = tray
                    .assume_sni_available(true)
                    .spawn()
                    .expect("Failed to spawn StatusNotifierItem tray");
                PrivacyTray::start_monitor_thread(handle.clone());
                while !handle.is_closed() {
                    std::thread::sleep(std::time::Duration::from_millis(1000));
                }
            }
            "-h" | "--help" | "help" => Self::print_help(),
            _ => {
                eprintln!("Unknown command: '{}'", cmd);
                Self::print_help();
            }
        }
    }

    fn print_help() {
        println!("🛡️ DGPL PERMISSION MANAGER — Android-Style Runtime Permissions for Linux");
        println!("Usage: dgpl-perm <command> [options]\n");
        println!("COMMANDS:");
        println!("  status                                Show live sensor states, session overrides, privacy dot, & active streams");
        println!("  probe | hardware                      Empirically probe physical cameras, microphones, location, and backends");
        println!("  sensor <name> <on|off|toggle> [--session|--this-time] Toggle hardware sensor killswitches (camera/mic/location/clipboard/storage)");
        println!("  clipboard [status|wipe|on|off|timeout <dur>] Manage Clipboard Privacy Shield & Sensitive Auto-Wipe");
        println!("  storage [status|protect|unprotect|on|off] Manage Scoped Storage & Dotfile Defense");
        println!("  list | apps                           List all apps, permissions, and last-used access history");
        println!("  manage | gui                          Open visual Slint liquid-glass App Permission Manager");
        println!("  history | timeline [limit]            Show Android Privacy Dashboard chronological sensor usage timeline");
        println!("  grant <app_id> <sensor> <mode>        Grant permission (mode: always, while-using, ask, one-time, deny)");
        println!("  revoke <app_id> <sensor>              Revoke an app's sensor permission");
        println!("  audit                                 View raw security access audit log");
        println!("  daemon                                Run background stream broker & permission monitor");
        println!("  tray                                  Run KDE StatusNotifierItem tray with live Green Privacy Dot");
        println!("  test-prompt <app_id> <sensor>         Test launch Android-style Slint liquid-glass prompt");
    }

    fn run_daemon() {
        // Single-instance guard using flock on /tmp/dgpl-perm.lock
        let lock_path = "/tmp/dgpl-perm.lock";
        let lock_file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .open(lock_path)
            .expect("Failed to open daemon lock file");

        let fd = std::os::unix::io::AsRawFd::as_raw_fd(&lock_file);
        let flock_res = unsafe { libc::flock(fd, libc::LOCK_EX | libc::LOCK_NB) };
        if flock_res != 0 {
            eprintln!("⚠️ DGPL Permission Daemon is already running (PID lock acquired by active instance). Exiting cleanly.");
            return;
        }

        let engine = PermissionEngine::new();

        // Spawn resilient background tray supervisor thread
        // Automatically retries if D-Bus StatusNotifierWatcher is not yet active at boot
        // and reconnects automatically if the desktop session or panel restarts
        let engine_for_tray = engine.clone();
        std::thread::spawn(move || {
            loop {
                let tray = PrivacyTray::new(engine_for_tray.clone());
                match tray.assume_sni_available(true).spawn() {
                    Ok(handle) => {
                        println!("🛡️ DGPL Privacy Tray attached to system tray with live Green Privacy Dot.");
                        PrivacyTray::start_monitor_thread(handle.clone());
                        while !handle.is_closed() {
                            std::thread::sleep(std::time::Duration::from_millis(1000));
                        }
                        eprintln!("⚠️ DGPL Privacy Tray connection closed. Will attempt reconnect in 2s...");
                    }
                    Err(_) => {
                        // Desktop panel / SNI watcher not ready yet during boot (e.g. Plasma starting)
                        // Sleep and retry smoothly in background without blocking daemon
                        std::thread::sleep(std::time::Duration::from_millis(1500));
                    }
                }
                std::thread::sleep(std::time::Duration::from_millis(1000));
            }
        });

        let daemon = PermissionDaemon::with_engine(engine);
        daemon.run();
    }

    fn cmd_probe(args: &[String]) {
        let is_json = args.iter().any(|a| a == "--json");
        let engine = PermissionEngine::new();
        let hw = engine.probe_sensor_hardware();

        if is_json {
            println!("{}", serde_json::to_string_pretty(&hw).unwrap());
            return;
        }

        println!("════════════════════════════════════════════════════════════════");
        println!("🛡️ DGPL PERMISSION MANAGER: HARDWARE SENSOR PROBE");
        println!("════════════════════════════════════════════════════════════════");
        println!("Active OS User   : {}", hw.active_user);
        println!("Display Server   : {}", hw.display_server);
        println!("----------------------------------------------------------------");
        println!("📷 Camera Sensor :");
        println!("  • Physically Present: {}", if hw.has_camera { "\x1b[32mYes\x1b[0m" } else { "\x1b[33mNo (Not Installed)\x1b[0m" });
        println!("  • Model Name        : {}", hw.camera_model);
        println!("  • Discovered Nodes  : {:?}", hw.camera_devices);
        println!("----------------------------------------------------------------");
        println!("🎙️ Microphone    :");
        println!("  • Physically Present: {}", if hw.has_microphone { "\x1b[32mYes\x1b[0m" } else { "\x1b[33mNo (Not Installed)\x1b[0m" });
        println!("  • Model Name        : {}", hw.mic_model);
        println!("  • Discovered Nodes  : {:?}", hw.mic_devices);
        println!("----------------------------------------------------------------");
        println!("📍 Location       :");
        println!("  • Available Provider: {}", if hw.has_location { "\x1b[32mYes\x1b[0m" } else { "\x1b[33mNo (Inactive)\x1b[0m" });
        println!("  • Provider Detail   : {}", hw.location_provider);
        println!("----------------------------------------------------------------");
        println!("🖥️ ScreenCast     :");
        println!("  • Available Backend : {}", if hw.has_screencast { "\x1b[32mYes\x1b[0m" } else { "\x1b[33mNo\x1b[0m" });
        println!("  • Backend Detail    : {}", hw.screencast_backend);
        println!("----------------------------------------------------------------");
        println!("📁 Storage Vaults :");
        println!("  • Available Backend : {}", if hw.has_storage { "\x1b[32mYes\x1b[0m" } else { "\x1b[33mNo\x1b[0m" });
        println!("  • Backend Detail    : {}", hw.storage_backend);
        println!("════════════════════════════════════════════════════════════════");
    }

    fn cmd_status() {
        let engine = PermissionEngine::new();
        let now = chrono::Local::now().timestamp();
        let hw = engine.probe_sensor_hardware();

        println!("════════════════════════════════════════════════════════════════");
        println!("🛡️ DGPL PERMISSION MANAGER: SENSOR & PRIVACY STATUS");
        println!("════════════════════════════════════════════════════════════════");

        let sensors = [
            SensorType::Camera,
            SensorType::Microphone,
            SensorType::Location,
            SensorType::ScreenCast,
            SensorType::Clipboard,
            SensorType::Storage,
        ];

        let (sensor_statuses, history) = {
            let ledger = engine.ledger.lock().unwrap();
            let mut list = Vec::new();
            for s in &sensors {
                let (status, is_override) = ledger.get_sensor_status_details(*s);
                list.push((*s, status, is_override));
            }
            let history = ledger.list_usage_history(5);
            (list, history)
        };

        println!("⚡ LEVEL 1: HARDWARE SENSOR KILLSWITCHES:");
        for (s, status, is_override) in sensor_statuses {
            let icon = s.icon();
            let override_badge = if is_override {
                " \x1b[33m[TEMPORARY: OVERRIDDEN THIS TIME]\x1b[0m"
            } else {
                ""
            };
            let (status_str, model_info) = match s {
                SensorType::Camera => {
                    if !hw.has_camera {
                        ("\x1b[33m[ NOT INSTALLED / NO WEBCAM ]\x1b[0m".to_string(), format!(" · {}", hw.camera_model))
                    } else if status.is_enabled() {
                        (format!("\x1b[32m[ ENABLED / AVAILABLE ]\x1b[0m{}", override_badge), format!(" · {}", hw.camera_model))
                    } else {
                        (format!("\x1b[31m[ DISABLED / KILLSWITCHED ]\x1b[0m{}", override_badge), format!(" · {}", hw.camera_model))
                    }
                }
                SensorType::Microphone => {
                    if !hw.has_microphone {
                        ("\x1b[33m[ NOT INSTALLED / NO MIC ]\x1b[0m".to_string(), format!(" · {}", hw.mic_model))
                    } else if status.is_enabled() {
                        (format!("\x1b[32m[ ENABLED / AVAILABLE ]\x1b[0m{}", override_badge), format!(" · {}", hw.mic_model))
                    } else {
                        (format!("\x1b[31m[ DISABLED / KILLSWITCHED ]\x1b[0m{}", override_badge), format!(" · {}", hw.mic_model))
                    }
                }
                SensorType::Location => {
                    if !hw.has_location {
                        ("\x1b[33m[ INACTIVE / NO PROVIDER ]\x1b[0m".to_string(), format!(" · {}", hw.location_provider))
                    } else if status.is_enabled() {
                        (format!("\x1b[32m[ ENABLED / AVAILABLE ]\x1b[0m{}", override_badge), format!(" · {}", hw.location_provider))
                    } else {
                        (format!("\x1b[31m[ DISABLED / BLOCKED ]\x1b[0m{}", override_badge), format!(" · {}", hw.location_provider))
                    }
                }
                SensorType::ScreenCast => {
                    if status.is_enabled() {
                        (format!("\x1b[32m[ ENABLED / AVAILABLE ]\x1b[0m{}", override_badge), format!(" · {}", hw.screencast_backend))
                    } else {
                        (format!("\x1b[31m[ DISABLED / BLOCKED ]\x1b[0m{}", override_badge), format!(" · {}", hw.screencast_backend))
                    }
                }
                SensorType::Clipboard => {
                    let cur_to = engine.get_clipboard_auto_wipe_secs();
                    let dur_to = dgpl_permission_manager_core::clipboard_guard::format_duration_friendly(cur_to);
                    if status.is_enabled() {
                        (format!("\x1b[32m[ ENABLED / PROTECTED ]\x1b[0m{}", override_badge), format!(" · Klipper D-Bus Shield ({} Auto-Wipe)", dur_to))
                    } else {
                        (format!("\x1b[31m[ DISABLED / WIPED ]\x1b[0m{}", override_badge), " · Clipboard Disabled".to_string())
                    }
                }
                SensorType::Storage => {
                    let paths = engine.get_protected_storage_paths();
                    if status.is_enabled() {
                        (format!("\x1b[32m[ ENABLED / PROTECTED ]\x1b[0m{}", override_badge), format!(" · Inotify Dotfile Vaults ({} Protected Vaults)", paths.len()))
                    } else {
                        (format!("\x1b[31m[ DISABLED / BLOCKED ]\x1b[0m{}", override_badge), " · Storage Vaults Blocked".to_string())
                    }
                }
            };
            println!("  {} {:<12} : {}{}", icon, s.to_string(), status_str, model_info);
        }

        println!("\n🟢 ANDROID PRIVACY INDICATOR:");
        let (dot_active, streams) = engine.get_privacy_dot_active();
        if dot_active {
            println!("  Status: \x1b[32m● ACTIVE GREEN DOT (Sensors currently streaming!)\x1b[0m");
            for stream in &streams {
                println!("    → Node {}: {} (PID: {}) using {}", stream.node_id, stream.app_name, stream.pid, stream.sensor);
            }
        } else {
            println!("  Status: ⚪ Idle (Zero sensors active, hardware quiet)");
        }

        println!("\n🕒 RECENT PRIVACY ACCESS HISTORY:");
        if history.is_empty() {
            println!("  (No recent sensor stream sessions recorded)");
        } else {
            for rec in &history {
                let status_icon = if rec.active { "🟢 Streaming" } else { "⏹️ Closed" };
                println!("  [{}] {} {:<10} | App ID: {:<22} | Duration: {:<6} | Mode: {} ({})",
                    rec.started_at_ist,
                    rec.sensor.icon(),
                    rec.sensor.to_string(),
                    rec.app_id,
                    rec.formatted_duration(now),
                    rec.permission_mode,
                    status_icon,
                );
            }
        }

        println!("════════════════════════════════════════════════════════════════");
    }

    fn cmd_sensor(args: &[String]) {
        if args.is_empty() {
            eprintln!("Usage: dgpl-perm sensor <camera|mic|location|screen> <on|off|toggle|clear-override> [--session|--this-time]");
            return;
        }

        let sensor_opt = SensorType::from_str_loose(&args[0]);
        if sensor_opt.is_none() {
            eprintln!("Unknown sensor: '{}'. Supported: camera, mic, location, screen", args[0]);
            return;
        }
        let sensor = sensor_opt.unwrap();

        let action = if args.len() > 1 { args[1].to_lowercase() } else { "toggle".to_string() };
        let is_session_override = args.iter().any(|a| a == "--session" || a == "--this-time" || a == "-s");

        let engine = PermissionEngine::new();

        match action.as_str() {
            "on" | "enable" => {
                if is_session_override {
                    let _ = engine.set_sensor_hardware_this_time(sensor, SensorStatus::Enabled);
                    println!("✅ Sensor {} is now ENABLED [THIS TIME ONLY (Session)].", sensor);
                } else {
                    let _ = engine.set_sensor_hardware(sensor, SensorStatus::Enabled);
                    println!("✅ Sensor {} is now ENABLED (Permanent).", sensor);
                }
            }
            "off" | "disable" => {
                if is_session_override {
                    let _ = engine.set_sensor_hardware_this_time(sensor, SensorStatus::Disabled);
                    println!("🛑 Sensor {} is now DISABLED [THIS TIME ONLY (Session Killswitch)].", sensor);
                } else {
                    let _ = engine.set_sensor_hardware(sensor, SensorStatus::Disabled);
                    println!("🛑 Sensor {} is now DISABLED (Permanent Hardware Killswitch).", sensor);
                }
            }
            "clear-override" | "reset" => {
                let mut ledger = engine.ledger.lock().unwrap();
                ledger.clear_session_sensor_override(sensor);
                let _ = ledger.save();
                println!("🔄 Cleared session override for {}. Reverted to permanent state.", sensor);
            }
            "toggle" => {
                if is_session_override {
                    let current = engine.get_sensor_hardware(sensor);
                    let new_st = if current.is_enabled() { SensorStatus::Disabled } else { SensorStatus::Enabled };
                    let _ = engine.set_sensor_hardware_this_time(sensor, new_st);
                    println!("🔄 Sensor {} toggled to: {:?} [THIS TIME ONLY (Session)]", sensor, new_st);
                } else {
                    match engine.toggle_sensor_hardware(sensor) {
                        Ok(new_st) => println!("🔄 Sensor {} toggled to: {:?}", sensor, new_st),
                        Err(e) => eprintln!("Failed to toggle sensor: {}", e),
                    }
                }
            }
            _ => eprintln!("Unknown action '{}'. Use on, off, toggle, or clear-override", action),
        }
    }

    fn cmd_clipboard(args: &[String]) {
        let action = if !args.is_empty() {
            args[0].to_lowercase()
        } else {
            "status".to_string()
        };

        let engine = PermissionEngine::new();
        match action.as_str() {
            "wipe" | "clear" => {
                dgpl_permission_manager_core::wipe_clipboard();
                println!("🔒 Clipboard buffer, Wayland selections, and Klipper history wiped.");
            }
            "on" | "enable" => {
                let _ = engine.set_sensor_hardware(SensorType::Clipboard, SensorStatus::Enabled);
                println!("✅ Clipboard Privacy Shield & Auto-Wipe ENABLED.");
            }
            "off" | "disable" => {
                let _ = engine.set_sensor_hardware(SensorType::Clipboard, SensorStatus::Disabled);
                dgpl_permission_manager_core::wipe_clipboard();
                println!("🛑 Clipboard DISABLED and wiped.");
            }
            "timeout" | "time" => {
                if args.len() < 2 {
                    let cur = engine.get_clipboard_auto_wipe_secs();
                    println!("⏱️ Current Clipboard Auto-Wipe Timeout: {} ({} seconds)", 
                        dgpl_permission_manager_core::clipboard_guard::format_duration_friendly(cur),
                        cur
                    );
                    println!("Usage: dgpl-perm clipboard timeout <30s|1m|5m|15m|30m|1h|seconds>");
                    return;
                }
                let input = &args[1];
                if let Some(secs) = dgpl_permission_manager_core::clipboard_guard::parse_duration_friendly(input) {
                    if secs < 5 {
                        eprintln!("⚠️ Timeout must be at least 5 seconds.");
                        return;
                    }
                    if let Err(e) = engine.set_clipboard_auto_wipe_secs(secs) {
                        eprintln!("Failed to save timeout to ledger: {}", e);
                    } else {
                        println!("✅ Clipboard Auto-Wipe Timeout updated to: {} ({} seconds).",
                            dgpl_permission_manager_core::clipboard_guard::format_duration_friendly(secs),
                            secs
                        );
                    }
                } else {
                    eprintln!("Invalid duration '{}'. Examples: 45s, 5m, 15m, 30m, 1h, 1800", input);
                }
            }
            "status" | _ => {
                let status = engine.get_sensor_hardware(SensorType::Clipboard);
                let cur = engine.get_clipboard_auto_wipe_secs();
                let dur_str = dgpl_permission_manager_core::clipboard_guard::format_duration_friendly(cur);
                println!("📋 CLIPBOARD PRIVACY SHIELD & SENSITIVE DATA AUTO-WIPE:");
                println!("  Status         : {:?}", status);
                println!("  Monitoring     : Event-Driven D-Bus Klipper (Zero-Wake, <0.1% CPU)");
                println!("  Auto-Wipe      : {} ({} seconds) on Sensitive Credential Copy", dur_str, cur);
                println!("  Protected Keys : SSH Private Keys, AWS Keys, GitHub PATs, JWTs, Slack, Stripe");
                println!("  Buffer Erasure : KDE Klipper History, Wayland CLIPBOARD & PRIMARY, X11");
            }
        }
    }

    fn cmd_storage(args: &[String]) {
        let action = if !args.is_empty() {
            args[0].to_lowercase()
        } else {
            "status".to_string()
        };

        let engine = PermissionEngine::new();
        match action.as_str() {
            "on" | "enable" => {
                let _ = engine.set_sensor_hardware(SensorType::Storage, SensorStatus::Enabled);
                println!("✅ Scoped Storage Guard & Dotfile Tripwires ENABLED.");
            }
            "off" | "disable" => {
                let _ = engine.set_sensor_hardware(SensorType::Storage, SensorStatus::Disabled);
                println!("🛑 Scoped Storage Guard DISABLED.");
            }
            "protect" | "add" => {
                if args.len() < 2 {
                    eprintln!("Usage: dgpl-perm storage protect <path>");
                    return;
                }
                let raw_path = &args[1];
                if let Err(e) = engine.add_protected_storage_path(raw_path) {
                    eprintln!("Failed to add protected path: {}", e);
                } else {
                    println!("🛡️ Added '{}' to protected storage vaults.", raw_path);
                }
            }
            "unprotect" | "remove" | "rm" => {
                if args.len() < 2 {
                    eprintln!("Usage: dgpl-perm storage unprotect <path>");
                    return;
                }
                let raw_path = &args[1];
                if let Err(e) = engine.remove_protected_storage_path(raw_path) {
                    eprintln!("Failed to remove protected path: {}", e);
                } else {
                    println!("🔓 Removed '{}' from protected storage vaults.", raw_path);
                }
            }
            "status" | _ => {
                let status = engine.get_sensor_hardware(SensorType::Storage);
                let paths = engine.get_protected_storage_paths();
                println!("📁 SCOPED STORAGE & DOTFILE DEFENSE (ZERO-WAKE INOTIFY TRIPWIRES):");
                println!("  Status         : {:?}", status);
                println!("  Mechanism      : Kernel Inotify (IN_OPEN | IN_ACCESS | IN_MODIFY) & /proc/*/fd Accessor Correlation");
                println!("  CPU Overhead   : Zero-Wake Event Loop (<0.1% CPU at idle)");
                println!("  Exempt Tools   : Developer Shells (bash, zsh), Git, OpenSSH, Editors, Desktop Compositor");
                println!("  Protected Vaults ({} configured):", paths.len());
                for p in &paths {
                    let expanded = dgpl_permission_manager_core::storage_guard::expand_home_path(p);
                    let exists = expanded.exists();
                    let exist_badge = if exists {
                        "\x1b[32m[Active On Disk]\x1b[0m"
                    } else {
                        "\x1b[33m[Pending Creation]\x1b[0m"
                    };
                    println!("    • {:<24} -> {:<38} {}", p, expanded.display(), exist_badge);
                }
            }
        }
    }

    fn cmd_list() {
        let engine = PermissionEngine::new();
        let ledger = engine.ledger.lock().unwrap();
        let apps = ledger.list_apps();
        let now = chrono::Local::now().timestamp();

        println!("════════════════════════════════════════════════════════════════");
        println!("📱 DGPL REGISTERED APPS & RUNTIME PERMISSIONS (LEVEL 2)");
        println!("════════════════════════════════════════════════════════════════");

        if apps.is_empty() {
            println!("(No application permissions recorded yet. Prompts will appear on first use)");
        }

        for (app_key, rec) in apps {
            println!("\n📦 App ID: \x1b[33m{}\x1b[0m", rec.app_id);
            println!("   Display Name: {}", rec.display_name);
            let binary_name = std::path::Path::new(&rec.exe_path)
                .file_name()
                .map(|f| f.to_string_lossy().to_string())
                .unwrap_or_else(|| rec.display_name.clone());
            println!("   Binary: {}", binary_name);
            println!("   Path: {}", rec.exe_path);
            println!("   Ledger Key: {}", app_key);
            println!("   Last Updated: {}", rec.updated_at_ist);

            let all_sensors = [
                SensorType::Microphone,
                SensorType::Camera,
                SensorType::Location,
                SensorType::ScreenCast,
            ];

            for sensor in all_sensors {
                let (badge, is_default) = if let Some(state) = rec.permissions.get(&sensor) {
                    (state.status_badge(now), false)
                } else {
                    ("Ask every time (Default)".to_string(), true)
                };

                let last_used_str = if let Some(meta) = rec.last_used.get(&sensor) {
                    format!("🕒 Last accessed: {} (Total: {} times, {}s)",
                        meta.relative_time_string(now),
                        meta.total_access_count,
                        meta.total_duration_seconds,
                    )
                } else {
                    "🕒 Last accessed: Never used".to_string()
                };

                let badge_color = if is_default { "\x1b[33m" } else { "\x1b[36m" };
                println!("     {} {:<12} -> {}{}\x1b[0m | {}", sensor.icon(), sensor.to_string(), badge_color, badge, last_used_str);
            }
        }
        println!("════════════════════════════════════════════════════════════════");
    }

    fn cmd_history(args: &[String]) {
        let limit: usize = args.get(0).and_then(|s| s.parse().ok()).unwrap_or(30);
        let engine = PermissionEngine::new();
        let ledger = engine.ledger.lock().unwrap();
        let history = ledger.list_usage_history(limit);
        let now = chrono::Local::now().timestamp();

        println!("════════════════════════════════════════════════════════════════");
        println!("🛡️ DGPL PRIVACY DASHBOARD: SENSOR ACCESS TIMELINE (Last {} events)", limit);
        println!("════════════════════════════════════════════════════════════════");

        if history.is_empty() {
            println!("(No sensor streaming sessions recorded yet)");
        } else {
            for rec in &history {
                let status_icon = if rec.active {
                    "\x1b[32m● STREAMING\x1b[0m"
                } else {
                    "\x1b[90m⏹ CLOSED\x1b[0m"
                };
                let dur = rec.formatted_duration(now);
                let app_display = format!("{:<24}", rec.app_id);

                println!("[{}] {} {:<10} | App ID: {} | Duration: {:<7} | Mode: {:<18} | {}",
                    rec.started_at_ist,
                    rec.sensor.icon(),
                    rec.sensor.to_string(),
                    app_display,
                    dur,
                    rec.permission_mode,
                    status_icon,
                );
            }
        }
        println!("════════════════════════════════════════════════════════════════");
    }

    fn cmd_grant(args: &[String]) {
        if args.len() < 3 {
            eprintln!("Usage: dgpl-perm grant <app_id|binary> <sensor> <always|while-using|ask|one-time|deny>");
            return;
        }

        let query = &args[0];
        let sensor = match SensorType::from_str_loose(&args[1]) {
            Some(s) => s,
            None => {
                eprintln!("Unknown sensor: {}", args[1]);
                return;
            }
        };

        let mode = args[2].to_lowercase();
        let engine = PermissionEngine::new();

        let app = AppIdentity::from_query(query);

        let state = match mode.as_str() {
            "always" => PermissionState::AllowAlways,
            "while-using" | "whileusing" => PermissionState::WhileUsingApp,
            "ask" | "ask-everytime" | "askeverytime" => PermissionState::AskEveryTime,
            "deny" | "denied" | "block" => PermissionState::Denied,
            "one-time" | "onetime" => {
                let now = chrono::Local::now().timestamp();
                PermissionState::OneTime {
                    token: uuid::Uuid::new_v4().to_string(),
                    granted_at: now,
                    expires_at: now + 3600,
                }
            }
            _ => {
                eprintln!("Unknown mode '{}'. Use: always, while-using, ask, one-time, deny", mode);
                return;
            }
        };

        let mut ledger = engine.ledger.lock().unwrap();
        ledger.grant_permission(&app, sensor, state).unwrap();
        println!("✅ Granted {} permission to App ID [\x1b[33m{}\x1b[0m] ({}) for {}.", mode, app.app_id, app.display_name, sensor);
    }

    fn cmd_revoke(args: &[String]) {
        if args.len() < 2 {
            eprintln!("Usage: dgpl-perm revoke <app_id|binary> <sensor>");
            return;
        }

        let query = &args[0];
        let sensor = match SensorType::from_str_loose(&args[1]) {
            Some(s) => s,
            None => {
                eprintln!("Unknown sensor: {}", args[1]);
                return;
            }
        };

        let engine = PermissionEngine::new();
        let mut ledger = engine.ledger.lock().unwrap();
        match ledger.revoke_permission(query, sensor) {
            Ok(true) => println!("✅ Revoked {} permission from [{}].", sensor, query),
            Ok(false) => println!("⚠️ No active permission found for {} on [{}].", sensor, query),
            Err(e) => eprintln!("Error: {}", e),
        }
    }

    fn cmd_audit() {
        let engine = PermissionEngine::new();
        let ledger = engine.ledger.lock().unwrap();
        let audit = ledger.list_audit_log();

        println!("════════════════════════════════════════════════════════════════");
        println!("📋 DGPL PRIVACY ACCESS AUDIT TIMELINE");
        println!("════════════════════════════════════════════════════════════════");
        for entry in audit.iter().rev().take(30) {
            println!("[{}] {} {:<10} | App ID: {:<24} ({}) | Action: {}",
                entry.timestamp_ist, entry.sensor.icon(), entry.sensor.to_string(), entry.app_id, entry.app_name, entry.action);
        }
        println!("════════════════════════════════════════════════════════════════");
    }

    fn cmd_test_prompt(args: &[String]) {
        let app_query = args.get(0).cloned().unwrap_or_else(|| "brave".to_string());
        let sensor_str = args.get(1).cloned().unwrap_or_else(|| "mic".to_string());
        let is_disabled_mode = args.get(2).map(|s| s == "disabled" || s == "true").unwrap_or(false);

        let sensor = SensorType::from_str_loose(&sensor_str).unwrap_or(SensorType::Microphone);
        let mut app = AppIdentity::from_query(&app_query);
        app.pid = std::process::id();

        let engine = PermissionEngine::new();
        let last_used_text = if let Some(meta) = engine.get_app_last_used(&app.app_id, sensor) {
            format!("Last accessed: {}", meta.relative_time_string(chrono::Local::now().timestamp()))
        } else {
            "Last accessed: 2m ago (Demo)".to_string()
        };

        println!("🚀 Launching test Android-style Slint Liquid-Glass Prompt for App ID: {}...", app.app_id);
        let choice = if is_disabled_mode {
            PromptDialog::show_sensor_disabled_prompt(&app, sensor, &last_used_text)
        } else {
            PromptDialog::show_app_permission_prompt(&app, sensor, &last_used_text)
        };

        println!("🎯 User selection: {:?}", choice);
    }
}
