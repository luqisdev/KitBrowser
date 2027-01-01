# KitBrowser

**KitBrowser** (`kitbw.exe`) is a lightweight native Windows x64 browser built with **Rust**, **Win32**, and **Microsoft Edge WebView2**. It defers WebView2 startup until navigation, runs one live WebView2 controller per window by default, and parks background tabs to keep memory low.

- **Website & Download:** https://luqis.live/kite
- **Releases:** https://github.com/luqisdev/KitBrowser/releases
- **License:** `GPL-3.0-only` with Section 7 permission for `WebView2Loader.dll` ([LICENSE](LICENSE), [ADDITIONAL-PERMISSIONS.md](ADDITIONAL-PERMISSIONS.md))

---

## Core Architecture

- **Native Win32 UI:** Tabs, toolbar, address bar, menus, Settings, Bookmarks, History, and Downloads are rendered natively in Rust + Win32.
- **0 WebView2 Processes on Cold Start:** Opening to a blank tab or Settings launches **0** WebView2 processes; WebView2 initializes only on web navigation.
- **Low-Memory Tab Parking:** Inactive tabs park to compact metadata (URL, title, history, scroll offset, and media position) with configurable delay (`Immediate`, `5 min`, `15 min`) or **Keep this tab awake**.
- **Session Preservation:** The shared WebView2 environment stays alive while any web tab is open so session-only `HttpOnly` logins survive tab switches and parking.

## Features

- **Appearance:** Graphite, Midnight, and **Custom** theme editor (5 customizable colors with HEX preview), frame-paced animations, and tab hover previews.
- **Productivity:** **Workspaces**, collapsible **Tab Groups**, **Split View** (`Alt+V`), **Reader Mode** (`Alt+R`), **Command Palette** (`Ctrl+Shift+P`), **Tab Search** (`Ctrl+Shift+A`), and **Tab & Memory** panel (`Ctrl+Shift+M`).
- **Tools & Downloads:** Smart address-bar autocomplete, custom search engines, **QR Code** sharing, **Save Page As** (`Ctrl+S`), **Capture Screenshot** (`Ctrl+Shift+S`), **Force Dark Mode**, **Export Portable Backup**, direct Brave/Chrome/Edge bookmark, history & **DPAPI + AES-256-GCM password import**, **Custom download location**, and Pause/Resume downloads.
- **Privacy & Updates:** Isolated **Private Window**, browser-only **Cloudflare Secure DNS (DoH)**, opt-in **Tracker & Ad Blocker**, **Report an issue**, and **signed in-app auto-updater** (ECDSA P-256 + SHA-256).

## KitBrowser vs. Google Chrome

| Dimension | KitBrowser | Google Chrome |
|---|---|---|
| **Inactive tabs** | Parks to metadata and closes controller by default | Live background renderers (until Memory Saver discards) |
| **Background media** | Pauses on park unless **Keep this tab awake** is set | Continues running in background |
| **Tab return** | Recreates controller and restores URL, scroll, and media time | Instant while in RAM; reloads if discarded |
| **Platform** | Windows x64 (`Win32` + system WebView2 Runtime) | Cross-platform |

## Benchmarks & Tests (`v1.5.1`)

- **Unit & Regression Tests:** `cargo test` passes **66/66 tests**; `test_session_login.py` passes **7/7** session checks (`env_create_count: 1`).
- **Cold Blank Startup & Settings:** **0** attributable WebView2 processes.

### Live 4-Browser Memory Comparison (3-Run Medians, Windows x64)

Measured on the same Windows x64 workstation with isolated profiles using **Private Memory (`PrivateMemorySize64`, MiB)** across each browser's full process tree on [simple.html](benchmarks/public/fixtures/simple.html):

| Browser (3-Run Median) | Cold Blank Startup | 1 Loaded Tab | 5 Open Tabs |
|---|---|---|---|
| **KitBrowser `v1.5.1`** | **3.80 MiB** (1 proc) | **150.16 MiB** (7 procs) | **157.09 MiB** (7 procs) |
| **Brave `159.1.101.68`** | 191.29 MiB (7 procs) | 201.88 MiB (7 procs) | 285.66 MiB (11 procs) |
| **Google Chrome `159.0.8154.112`** | 351.74 MiB (13 procs) | 305.86 MiB (12 procs) | 402.41 MiB (16 procs) |
| **Microsoft Edge `159.0.4402.78`** | 382.69 MiB (16 procs) | 396.07 MiB (16 procs) | 488.82 MiB (20 procs) |

### Simple-Page Process Breakdown (`v1.5.1`, 5-Run Medians)

Measured via [measure_process_breakdown.py](benchmarks/public/measure_process_breakdown.py) on [simple.html](benchmarks/public/fixtures/simple.html) (Private Working Set, MiB):

| Stage (5-Run Median) | Host (`kitbw.exe`) | Browser | GPU | Renderer (1) | Other WV2 | Total PWS (WV2 Count) |
|---|---|---|---|---|---|---|
| **Loaded Simple Page** | **4.76 MiB** | 30.05 MiB | 73.86 MiB | 20.29 MiB | 21.07 MiB | **151.60 MiB** (6 WV2) |
| **Blank Tab (Web Tab Open, 4.0 s)** | **4.76 MiB** | 29.87 MiB | 73.86 MiB | 20.30 MiB | 21.07 MiB | **151.52 MiB** (6 WV2) |

See [benchmarks/README.md](benchmarks/README.md) for the reproducible harness.

## Building from Source (Windows x64)

Requires the Rust toolchain in [rust-toolchain.toml](rust-toolchain.toml) (`stable-x86_64-pc-windows-gnu`) and Inno Setup 6 (`ISCC.exe`) for the installer.

```powershell
$env:CARGO_NET_OFFLINE="true"
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo build --release --locked
```

## License & Notices

KitBrowser source code is licensed under **`GPL-3.0-only`** with a Section 7 permission for `WebView2Loader.dll` ([LICENSE](LICENSE), [ADDITIONAL-PERMISSIONS.md](ADDITIONAL-PERMISSIONS.md)). Third-party notices: [WEBVIEW2-LICENSE.txt](assets/legal/WEBVIEW2-LICENSE.txt), [WEBVIEW2-NOTICE.txt](assets/legal/WEBVIEW2-NOTICE.txt), and [TRACKER-LIST-NOTICE.txt](assets/legal/TRACKER-LIST-NOTICE.txt).
