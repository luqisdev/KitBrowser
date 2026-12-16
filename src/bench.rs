use std::ffi::OsString;
use std::fs::OpenOptions;
use std::io::Write;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::time::Instant;

use windows::Win32::Foundation::{CloseHandle, MAX_PATH};
use windows::Win32::System::ProcessStatus::{
    GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentProcessId, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_VM_READ, QueryFullProcessImageNameW,
};

use crate::profile::ProfileMode;

#[derive(Debug, Clone)]
pub struct BenchOptions {
    pub initial_url: Option<String>,
    pub parked_count: usize,
    pub parked_url: Option<String>,
    pub visit_urls: Vec<String>,
    pub visit_timeout_ms: u64,
    pub reopen_after_visit_ms: Option<u64>,
    pub reuse_env: bool,
    pub scroll_restore_enabled: bool,
    pub verify_scroll_base_url: Option<String>,
    pub bench_tall_restore_url: Option<String>,
    pub first_nav_delay_ms: Option<u64>,
    pub early_nav_dispatch: bool,
    pub profile_mode: ProfileMode,
    pub headless_profile_error: bool,
    pub exit_on_persist_message: bool,
    pub verify_history_base_url: Option<String>,
    pub stress_history_entries: Option<usize>,
    pub auto_restore_session: bool,
    pub verify_session_base_url: Option<String>,
    pub verify_phase8_base_url: Option<String>,
    pub stress_closed_tabs: Option<usize>,
    pub verify_bookmarks_spec: Option<String>,
    pub open_bookmarks_panel_on_start: bool,
    pub verify_browsing_history_spec: Option<String>,
    pub open_history_panel_on_start: bool,
    pub downloads_dir_override: Option<PathBuf>,
    pub verify_downloads_spec: Option<String>,
    pub open_downloads_panel_on_start: bool,
    pub verify_settings_spec: Option<String>,
    pub open_settings_panel_on_start: bool,
    pub verify_phase13_ui_spec: Option<String>,
    pub open_browser_menu_on_start: bool,
    pub private_mode: bool,
    pub window_size_override: Option<(i32, i32)>,
    pub log_path: Option<String>,
    pub screenshot_bmp_path: Option<String>,
    pub auto_reopen_parked_ms: Option<u64>,
    pub auto_verify_suite: bool,
    pub auto_exit_ms: Option<u64>,
    pub simulate_no_webview2: bool,
    pub nav_stall_timeout_ms: u64,
    pub disable_animations: bool,
    pub force_animations: bool,
}

impl BenchOptions {
    pub fn from_env() -> Self {
        let mut opts = Self {
            initial_url: None,
            parked_count: 0,
            parked_url: None,
            visit_urls: Vec::new(),
            visit_timeout_ms: 15_000,
            reopen_after_visit_ms: None,
            reuse_env: true,
            scroll_restore_enabled: true,
            verify_scroll_base_url: None,
            bench_tall_restore_url: None,
            first_nav_delay_ms: None,
            early_nav_dispatch: true,
            profile_mode: ProfileMode::PersistentDefault,
            headless_profile_error: false,
            exit_on_persist_message: false,
            verify_history_base_url: None,
            stress_history_entries: None,
            auto_restore_session: false,
            verify_session_base_url: None,
            verify_phase8_base_url: None,
            stress_closed_tabs: None,
            verify_bookmarks_spec: None,
            open_bookmarks_panel_on_start: false,
            verify_browsing_history_spec: None,
            open_history_panel_on_start: false,
            downloads_dir_override: None,
            verify_downloads_spec: None,
            open_downloads_panel_on_start: false,
            verify_settings_spec: None,
            open_settings_panel_on_start: false,
            verify_phase13_ui_spec: None,
            open_browser_menu_on_start: false,
            private_mode: false,
            window_size_override: None,
            log_path: None,
            screenshot_bmp_path: None,
            auto_reopen_parked_ms: None,
            auto_verify_suite: false,
            auto_exit_ms: None,
            simulate_no_webview2: false,
            nav_stall_timeout_ms: 12_000,
            disable_animations: false,
            force_animations: false,
        };

        let args: Vec<String> = std::env::args().skip(1).collect();
        let mut i = 0;
        while i < args.len() {
            match args[i].as_str() {
                "--url" if i + 1 < args.len() => {
                    opts.initial_url = Some(args[i + 1].clone());
                    i += 2;
                }
                "--parked-tabs" if i + 1 < args.len() => {
                    opts.parked_count = args[i + 1].parse().unwrap_or(0);
                    i += 2;
                }
                "--parked-url" if i + 1 < args.len() => {
                    opts.parked_url = Some(args[i + 1].clone());
                    i += 2;
                }
                "--visit-urls" if i + 1 < args.len() => {
                    opts.visit_urls = args[i + 1]
                        .split(',')
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                        .collect();
                    i += 2;
                }
                "--visit-timeout-ms" | "--visit-step-ms" if i + 1 < args.len() => {
                    opts.visit_timeout_ms = args[i + 1].parse::<u64>().unwrap_or(15_000).max(500);
                    i += 2;
                }
                "--reopen-after-visit-ms" if i + 1 < args.len() => {
                    opts.reopen_after_visit_ms = args[i + 1].parse::<u64>().ok();
                    i += 2;
                }
                "--reuse-env" => {
                    opts.reuse_env = true;
                    i += 1;
                }
                "--no-reuse-env" => {
                    opts.reuse_env = false;
                    i += 1;
                }
                "--no-scroll-restore" => {
                    opts.scroll_restore_enabled = false;
                    i += 1;
                }
                "--scroll-restore" => {
                    opts.scroll_restore_enabled = true;
                    i += 1;
                }
                "--verify-scroll-suite" if i + 1 < args.len() => {
                    opts.verify_scroll_base_url = Some(args[i + 1].clone());
                    i += 2;
                }
                "--bench-tall-restore" if i + 1 < args.len() => {
                    opts.bench_tall_restore_url = Some(args[i + 1].clone());
                    i += 2;
                }
                "--first-nav-delay-ms" if i + 1 < args.len() => {
                    opts.first_nav_delay_ms = args[i + 1].parse::<u64>().ok();
                    i += 2;
                }
                "--candidate-early-nav" => {
                    opts.early_nav_dispatch = true;
                    i += 1;
                }
                "--baseline-nav-order" => {
                    opts.early_nav_dispatch = false;
                    i += 1;
                }
                "--profile-dir" | "--user-data-dir" if i + 1 < args.len() => {
                    opts.profile_mode = ProfileMode::ExplicitDir(PathBuf::from(&args[i + 1]));
                    i += 2;
                }
                "--ephemeral-profile" => {
                    opts.profile_mode = ProfileMode::EphemeralPerProcess;
                    i += 1;
                }
                "--persistent-profile" => {
                    opts.profile_mode = ProfileMode::PersistentDefault;
                    i += 1;
                }
                "--headless-profile-error" => {
                    opts.headless_profile_error = true;
                    i += 1;
                }
                "--exit-on-persist-message" => {
                    opts.exit_on_persist_message = true;
                    i += 1;
                }
                "--verify-history-suite" if i + 1 < args.len() => {
                    opts.verify_history_base_url = Some(args[i + 1].clone());
                    i += 2;
                }
                "--stress-history-entries" if i + 1 < args.len() => {
                    opts.stress_history_entries = args[i + 1].parse::<usize>().ok();
                    i += 2;
                }
                "--auto-restore-session" => {
                    opts.auto_restore_session = true;
                    i += 1;
                }
                "--verify-session-suite" if i + 1 < args.len() => {
                    opts.verify_session_base_url = Some(args[i + 1].clone());
                    i += 2;
                }
                "--verify-phase8-suite" if i + 1 < args.len() => {
                    opts.verify_phase8_base_url = Some(args[i + 1].clone());
                    i += 2;
                }
                "--stress-closed-tabs" if i + 1 < args.len() => {
                    opts.stress_closed_tabs = args[i + 1].parse::<usize>().ok();
                    i += 2;
                }
                "--verify-bookmarks-suite" if i + 1 < args.len() => {
                    opts.verify_bookmarks_spec = Some(args[i + 1].clone());
                    i += 2;
                }
                "--open-bookmarks-panel" => {
                    opts.open_bookmarks_panel_on_start = true;
                    i += 1;
                }
                "--verify-browsing-history-suite" if i + 1 < args.len() => {
                    opts.verify_browsing_history_spec = Some(args[i + 1].clone());
                    i += 2;
                }
                "--open-history-panel" => {
                    opts.open_history_panel_on_start = true;
                    i += 1;
                }
                "--downloads-dir" if i + 1 < args.len() => {
                    opts.downloads_dir_override = Some(PathBuf::from(&args[i + 1]));
                    i += 2;
                }
                "--verify-downloads-suite" if i + 1 < args.len() => {
                    opts.verify_downloads_spec = Some(args[i + 1].clone());
                    i += 2;
                }
                "--open-downloads-panel" => {
                    opts.open_downloads_panel_on_start = true;
                    i += 1;
                }
                "--private" => {
                    opts.private_mode = true;
                    i += 1;
                }
                "--verify-settings-suite" if i + 1 < args.len() => {
                    opts.verify_settings_spec = Some(args[i + 1].clone());
                    i += 2;
                }
                "--open-settings-panel" => {
                    opts.open_settings_panel_on_start = true;
                    i += 1;
                }
                "--verify-phase13-ui-suite" if i + 1 < args.len() => {
                    opts.verify_phase13_ui_spec = Some(args[i + 1].clone());
                    i += 2;
                }
                "--open-browser-menu" => {
                    opts.open_browser_menu_on_start = true;
                    i += 1;
                }
                "--disable-animations" => {
                    opts.disable_animations = true;
                    i += 1;
                }
                "--force-animations" => {
                    opts.force_animations = true;
                    i += 1;
                }
                "--window-size" if i + 1 < args.len() => {
                    if let Some((w_s, h_s)) = args[i + 1].split_once('x')
                        && let (Ok(w), Ok(h)) =
                            (w_s.trim().parse::<i32>(), h_s.trim().parse::<i32>())
                    {
                        opts.window_size_override = Some((w.max(360), h.max(300)));
                    }
                    i += 2;
                }
                "--bench-log" if i + 1 < args.len() => {
                    opts.log_path = Some(args[i + 1].clone());
                    i += 2;
                }
                "--screenshot-bmp" if i + 1 < args.len() => {
                    opts.screenshot_bmp_path = Some(args[i + 1].clone());
                    i += 2;
                }
                "--auto-reopen-parked-ms" if i + 1 < args.len() => {
                    opts.auto_reopen_parked_ms = args[i + 1].parse().ok();
                    i += 2;
                }
                "--auto-verify-suite" => {
                    opts.auto_verify_suite = true;
                    i += 1;
                }
                "--auto-exit-ms" if i + 1 < args.len() => {
                    opts.auto_exit_ms = args[i + 1].parse().ok();
                    i += 2;
                }
                "--simulate-no-webview2" => {
                    opts.simulate_no_webview2 = true;
                    i += 1;
                }
                "--nav-timeout-ms" if i + 1 < args.len() => {
                    opts.nav_stall_timeout_ms =
                        args[i + 1].parse::<u64>().unwrap_or(12_000).max(400);
                    i += 2;
                }
                _ => {
                    i += 1;
                }
            }
        }
        opts
    }
}

pub struct TelemetryLogger {
    pub start_instant: Instant,
    pub nav_start_instant: Option<Instant>,
    pub reopen_start_instant: Option<Instant>,
    pub log_path: Option<String>,
}

impl TelemetryLogger {
    pub fn new(start_instant: Instant, log_path: Option<String>) -> Self {
        Self {
            start_instant,
            nav_start_instant: None,
            reopen_start_instant: None,
            log_path,
        }
    }

    pub fn nav_elapsed_ms(&self) -> f64 {
        self.nav_start_instant
            .map(|t| t.elapsed().as_secs_f64() * 1000.0)
            .unwrap_or(0.0)
    }

    pub fn log_event(&self, event: &str, details: &str) {
        let elapsed_ms = self.start_instant.elapsed().as_secs_f64() * 1000.0;
        let pid = unsafe { GetCurrentProcessId() };
        let app_ws_bytes = current_process_working_set_bytes();
        let line = format!(
            "{{\"ts_ms\":{elapsed_ms:.3},\"pid\":{pid},\"event\":\"{event}\",\"app_ws_bytes\":{app_ws_bytes},{details}}}\n"
        );
        if let Some(path) = &self.log_path
            && let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path)
        {
            let _ = file.write_all(line.as_bytes());
        }
    }
}

pub fn current_process_working_set_bytes() -> u64 {
    unsafe {
        let mut pmc = PROCESS_MEMORY_COUNTERS_EX {
            cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
            ..Default::default()
        };
        if GetProcessMemoryInfo(
            GetCurrentProcess(),
            (&raw mut pmc).cast::<PROCESS_MEMORY_COUNTERS>(),
            pmc.cb,
        )
        .is_ok()
        {
            pmc.WorkingSetSize as u64
        } else {
            0
        }
    }
}

#[allow(dead_code)]
pub fn query_process_image_name(pid: u32) -> Option<String> {
    unsafe {
        let handle = OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ,
            false,
            pid,
        )
        .ok()?;
        let mut buf = [0u16; MAX_PATH as usize];
        let mut size = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            handle,
            Default::default(),
            windows_core::PWSTR(buf.as_mut_ptr()),
            &mut size,
        );
        let _ = CloseHandle(handle);
        ok.ok()?;
        Some(
            OsString::from_wide(&buf[..size as usize])
                .to_string_lossy()
                .into_owned(),
        )
    }
}

/// Samples private memory (PrivateUsage / commit charge) in bytes for KitBrowser host
/// and all descendant `msedgewebview2.exe` processes in its process tree.
/// Returns `(host_bytes, webview2_bytes, webview2_process_count)`.
pub fn sample_kitbrowser_and_webview2_memory() -> (u64, u64, usize) {
    use std::collections::{HashMap, HashSet};
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    use windows::Win32::System::Threading::GetCurrentProcessId;

    let mut host_bytes = 0u64;
    let mut wv2_bytes = 0u64;
    let mut wv2_count = 0usize;

    unsafe {
        let mut pmc = PROCESS_MEMORY_COUNTERS_EX {
            cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
            ..Default::default()
        };
        if GetProcessMemoryInfo(
            GetCurrentProcess(),
            (&raw mut pmc).cast::<PROCESS_MEMORY_COUNTERS>(),
            pmc.cb,
        )
        .is_ok()
        {
            host_bytes = (pmc.PrivateUsage as u64).max(pmc.WorkingSetSize as u64);
        }

        let self_pid = GetCurrentProcessId();
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return (host_bytes, 0, 0);
        };
        let mut children_map: HashMap<u32, Vec<(u32, String)>> = HashMap::new();
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(snap, &mut entry).is_ok() {
            loop {
                let end = entry
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szExeFile.len());
                let exe = String::from_utf16_lossy(&entry.szExeFile[..end]).to_ascii_lowercase();
                children_map
                    .entry(entry.th32ParentProcessID)
                    .or_default()
                    .push((entry.th32ProcessID, exe));
                if Process32NextW(snap, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);

        let mut stack = vec![self_pid];
        let mut visited = HashSet::new();
        visited.insert(self_pid);
        while let Some(pid) = stack.pop() {
            if let Some(kids) = children_map.get(&pid) {
                for (kid_pid, exe) in kids {
                    if !visited.insert(*kid_pid) {
                        continue;
                    }
                    stack.push(*kid_pid);
                    if exe == "msedgewebview2.exe"
                        && let Ok(h) = OpenProcess(
                            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ,
                            false,
                            *kid_pid,
                        )
                    {
                        let mut kpmc = PROCESS_MEMORY_COUNTERS_EX {
                            cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
                            ..Default::default()
                        };
                        if GetProcessMemoryInfo(
                            h,
                            (&raw mut kpmc).cast::<PROCESS_MEMORY_COUNTERS>(),
                            kpmc.cb,
                        )
                        .is_ok()
                        {
                            wv2_bytes += (kpmc.PrivateUsage as u64).max(kpmc.WorkingSetSize as u64);
                            wv2_count += 1;
                        }
                        let _ = CloseHandle(h);
                    }
                }
            }
        }
    }

    (host_bytes, wv2_bytes, wv2_count)
}
