#![cfg_attr(not(test), windows_subsystem = "windows")]

mod bench;
mod blocker;
mod bookmarks;
mod browsing_history;
mod dns;
mod downloads;
mod extensions;
mod passwords;
mod permissions;
mod profile;
mod qr;
mod session;
mod settings;
mod shortcuts;
mod tabs;
mod ui;
mod updater;
mod url;
mod webview;

use std::time::Instant;

use crate::bench::BenchOptions;
use crate::ui::BrowserApp;

fn main() {
    let start_instant = Instant::now();
    let bench_opts = BenchOptions::from_env();

    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(
            None,
            windows::Win32::System::Com::COINIT_APARTMENTTHREADED,
        );
    }

    let exit_code = match BrowserApp::run(start_instant, bench_opts) {
        Ok(()) => 0,
        Err(err) => {
            eprintln!("kitbw fatal error: {err}");
            1
        }
    };

    unsafe {
        windows::Win32::System::Com::CoUninitialize();
    }

    if exit_code != 0 {
        std::process::exit(exit_code);
    }
}
