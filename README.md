# KitBrowser

**KitBrowser** (`kitbw.exe`) is a lightweight, low-memory native Windows x64 web browser built with Rust, Win32, and Microsoft Edge WebView2. It defers WebView2 initialization until navigation, enforces at most one live WebView2 controller per browsing window, and parks background tabs to keep memory usage low.

> [!IMPORTANT]
> **Release Review Status:** KitBrowser `1.0.0` packages are staged for final review under `GPL-3.0-only` with a narrow GPLv3 Section 7 additional permission ([ADDITIONAL-PERMISSIONS.md](ADDITIONAL-PERMISSIONS.md)) for `WebView2Loader.dll` (`1.0.3800.47`). Public release publication remains pending final review.

## Why KitBrowser?

KitBrowser is built for Windows x64 users who want a lightweight, open-source (`GPL-3.0-only`) browser with a native Win32 interface and predictable memory behavior:

- **Native Windows interface & GPLv3 source access:** Tabs, toolbar, settings, bookmarks, history, downloads, and permission prompts are rendered natively in Rust + Win32 with full `GPL-3.0-only` source code available for inspection and building.
- **Deferred WebView2 startup:** Cold blank launches start **0** attributable WebView2 processes; the Microsoft Edge WebView2 engine is only initialized when you navigate to a web page.
- **Lightweight handling of inactive tabs:** At most one live WebView2 controller runs per browsing window. Inactive tabs are parked to compact in-memory metadata (URL, title, navigation history, scroll offset, and supported media playback position) rather than keeping a live renderer per background tab.
- **Browsing & privacy features:** Address-bar suggestions, tab search (`Ctrl+Shift+A`), reopen closed tab (`Ctrl+Shift+T`), pin/duplicate/copy-link tab actions, per-site zoom & `F11` full screen, `Ctrl+P` print / Save as PDF, HTML bookmark import/export & bookmarks bar, Private Windows, per-origin site permissions, targeted site-data clearing, and manual or automatic signed background HTTPS update checking.
- **Current limitations:** Because inactive tabs are parked, background audio/video and background scripts stop when you switch away, and returning to a parked tab reloads the page. While any web tab remains open, KitBrowser keeps the WebView2 browser environment alive so session-only `HttpOnly` logins survive tab switching (releasing it once the final web tab closes). The manual update feed remains unconfigured until the official `OWNER/KitBrowser` GitHub repository is confirmed, and public Windows binary distribution remains pending while the `WebView2Loader.dll` GPLv3 review is open.

## KitBrowser vs. Google Chrome

| Dimension | KitBrowser | Google Chrome |
|---|---|---|
| **Inactive-tab behavior** | **Strict single-controller parking:** inactive tabs are parked and their WebView2 controller is closed; the WebView2 environment can remain open while another web tab is active to preserve login sessions | **Live background renderers** by default; inactive tabs can be snoozed/discarded based on [Google Chrome Memory Saver](https://support.google.com/chrome/answer/12929150) settings and heuristics |
| **Background media** | **Stops on switch:** parking closes the background controller, so background audio/video playback and timers stop until you return | **Continues in background:** background tabs can keep playing audio/video and running page scripts |
| **Returning to a parked tab** | Recreates the WebView2 controller, reloads the committed URL, and restores scroll position and supported HTML5/YouTube playback timestamps | **Instant** when the background renderer is still in RAM; reloads if Memory Saver discarded the tab |
| **Platform scope** | **Windows x64** (`Win32` + system Microsoft Edge WebView2 Runtime) | **Cross-platform** (Windows, macOS, Linux, Android, iOS) |

**Trade-offs:** KitBrowser is not universally faster or lower-memory in every situation. Retaining live background renderers lets Chrome switch back to an active tab without reloading, whereas KitBrowser trades background execution and reload-free return for lower multi-tab memory usage when many tabs sit idle. While a web tab remains open, KitBrowser retains the shared WebView2 processes to preserve session-only logins.

> [!NOTE]
> **Consumer Chrome Availability:** No standard consumer Google Chrome installation is available on the test workstation, so no current head-to-head Chrome benchmark is reported here. Historical `Chrome for Testing` measurements are preserved separately below.

## Features

- **Native Win32 Chrome:** Dark Graphite and Midnight themes, custom vector icon family, smooth frame-paced animations (`System` / `On` / `Off`), floating menu and library popups (Bookmarks, History, Downloads), and an integrated native Settings tab.
- **Low-Memory Lifecycle:** Zero attributable WebView2 processes on cold blank startup or restored standby; single live controller per window with parked-tab state, scroll position, and in-memory media playback checkpoint restoration, plus opt-in **Keep this tab awake** (up to 3 retained background tabs) and a **Tab & Memory** panel (`Ctrl+Shift+M`).
- **Browsing & Privacy:** Named **Workspaces** with tab & group preservation, **Custom search engines** & keyword shortcuts, **Pause / Resume** download controls, address-bar suggestions from bookmarks and history, collapsible color-coded tab groups, unexpected-exit session recovery, MRU tab search (`Ctrl+Shift+A`) with group and parked-status badges, reopen closed tab (`Ctrl+Shift+T`), pin/duplicate/copy-link/group tab context menu, download completion toolbar indicator with **Open** and **Show in Folder**, address-bar site information & permissions popup, opt-in tracker & ad blocking with per-site exceptions, site zoom & `F11` full screen, `Ctrl+P` print / Save as PDF, bookmark HTML import/export & bookmarks bar, new-tab shortcuts, Private Windows, per-origin site permissions, targeted site-data clearing, **Settings → Network** (Windows VPN & DNS shortcuts), and manual or automatic signed background HTTPS update checking.
- **Upgrade Compatibility:** Preserves the existing profile directory (`%LOCALAPPDATA%\kitbw\User Data`) and Inno Setup `AppId` (`{8F3B7D92-4C1E-4A6B-9E25-7C04A8D31F62}`) so existing installations upgrade without losing bookmarks, history, or settings.

## License

KitBrowser's own source code (`src/`, `build.rs`, build/installer scripts, and project documentation) is licensed under the **GNU General Public License v3.0 only (`GPL-3.0-only`)** with a narrow GPLv3 Section 7 additional permission for `WebView2Loader.dll`. See [LICENSE](LICENSE) for the complete official GPLv3 text and [ADDITIONAL-PERMISSIONS.md](ADDITIONAL-PERMISSIONS.md) for the Section 7 permission scope and conditions. Existing copyright and attribution notices are preserved.

### Third-Party Code, Bundled Libraries, and Artwork

- **Rust Dependencies (`Cargo.lock`):**
  - `webview2-com` (`0.39.1`), `webview2-com-macros` (`0.8.1`), `webview2-com-sys` (`0.39.1`): `MIT`
  - `windows` (`0.62.2`), `windows-core` (`0.62.2`), `windows-collections` (`0.3.2`), `windows-future` (`0.3.2`), `windows-implement` (`0.60.2`), `windows-interface` (`0.59.3`), `windows-link` (`0.2.1`), `windows-numerics` (`0.3.1`), `windows-result` (`0.4.1`), `windows-strings` (`0.5.1`), `windows-threading` (`0.2.1`): `MIT OR Apache-2.0`
  - `proc-macro2` (`1.0.107`), `quote` (`1.0.47`), `syn` (`2.0.119`, `3.0.10`), `thiserror` (`2.0.21`), `thiserror-impl` (`2.0.21`): `MIT OR Apache-2.0`
  - `unicode-ident` (`1.0.27`): `(MIT OR Apache-2.0) AND Unicode-3.0`
- **Project Artwork & Bundled Filter List:**
  - Original KitBrowser monogram, wordmark, icon files, and installer wizard graphics in `assets/brand/` and `installer/wizard_*.bmp` (including generator scripts `assets/brand/*.py` and `installer/generate_wizard_assets.py`) are original KitBrowser project assets.
  - Bundled opt-in tracker & ad filter list `assets/legal/kitbrowser-blocklist-v1.txt` (`v1.0.0`, `GPL-3.0-only`), documented in [TRACKER-LIST-NOTICE.txt](assets/legal/TRACKER-LIST-NOTICE.txt).
- **External / Proprietary Runtime Components:**
  - `WebView2Loader.dll` (`1.0.3800.47`, `SHA-256: 86545B66CDB0603BC26B626FB9AD610CB6E71F28D468F5EA66DF23B03DDA96D5`, bundled from `Microsoft.Web.WebView2` `1.0.3800.47` via `webview2-com-sys`) is licensed by Microsoft Corporation under the BSD 3-Clause terms and third-party notices in [WEBVIEW2-LICENSE.txt](assets/legal/WEBVIEW2-LICENSE.txt) and [WEBVIEW2-NOTICE.txt](assets/legal/WEBVIEW2-NOTICE.txt).
  - **Microsoft Edge WebView2 Runtime** is a separate system/user-installed Microsoft component (not bundled with KitBrowser).

## Windows Distribution Audit

Windows `1.0.0` binary packages (`KitBrowser-Setup-x64-1.0.0.exe` and `KitBrowser-Portable-x64-1.0.0.zip`) include:

1. **Rust Dependencies (Compatible):** All 21 crates in `Cargo.lock` are licensed under `MIT`, `MIT OR Apache-2.0`, or `(MIT OR Apache-2.0) AND Unicode-3.0`, which are compatible with `GPL-3.0-only`.
2. **Installer Assets & Scripts (Compatible):** `installer/KitBrowser-1.0.0.iss` and `installer/wizard_*.bmp` are KitBrowser project-owned; Inno Setup is only the installer compiler/wrapper.
3. **WebView2 Evergreen Runtime (Separate OS/User Dependency):** Not bundled in the portable ZIP or installer; invoked via standard COM/system runtime interfaces.
4. **`WebView2Loader.dll` (`1.0.3800.47`, Covered by Section 7 Permission + Microsoft Notices):** Distributed under Microsoft's BSD 3-Clause terms with [WEBVIEW2-LICENSE.txt](assets/legal/WEBVIEW2-LICENSE.txt) and [WEBVIEW2-NOTICE.txt](assets/legal/WEBVIEW2-NOTICE.txt) included in both the portable ZIP and installer, paired with KitBrowser's GPLv3 Section 7 additional permission in [ADDITIONAL-PERMISSIONS.md](ADDITIONAL-PERMISSIONS.md).

## Obtaining Matching Corresponding Source

The complete matching Corresponding Source for `1.0.0` (`src/`, `assets/`, `installer/`, `benchmarks/README.md`, `benchmarks/public/`, `Cargo.toml`, `Cargo.lock`, `build.rs`, `rust-toolchain.toml`, `.gitignore`, `LICENSE`, `ADDITIONAL-PERMISSIONS.md`, and `README.md`, excluding `target/` and `release/`) is archived as `KitBrowser-src-1.0.0.zip` and hosted in the public repository at https://github.com/luqisdev/KitBrowser.

## Building from Source (Windows x64)

Prerequisites:
- Rust toolchain pinned in `rust-toolchain.toml` (`stable-x86_64-pc-windows-gnu`)
- Inno Setup 6 (`ISCC.exe`) for building the Windows installer

```powershell
$env:CARGO_NET_OFFLINE="true"
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo build --release
```

To build the `1.0.0` installer after staging `release/kitbrowser-win-x64-1.0.0/`:

```powershell
& "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe" installer\KitBrowser-1.0.0.iss
```

## Testing and Performance

- **Verified Build & Unit Checks:** `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test` (**37 passed; 0 failed**), and `cargo build --release` all pass from a clean source checkout.
- **Reproducible Harness & Regression Tests:** See [benchmarks/README.md](benchmarks/README.md) for instructions to run [measure_process_breakdown.py](benchmarks/public/measure_process_breakdown.py) and the session-preservation regression [test_session_login.py](benchmarks/public/test_session_login.py).

### Simple-Page Memory Comparison (Pre-Rename `KitBW` Prereleases)

Measured over **5 matched runs** per build on the same local simple-page fixture ([simple.html](benchmarks/public/fixtures/simple.html)) using **Private Working Set (MiB)**, where totals include the host process plus all attributable Microsoft Edge WebView2 processes (`browser`, `gpu-process`, `renderer`, and utility/network):

| Build (5-run medians, MiB) | Loaded Simple Page | Blank Tab While Web Tab Open (Settled 4.0 s) | After Closing Final Web Tab |
|---|---|---|---|
| `KitBW 1.0.0-prerelease.2` | **137.14 MiB** (6 WV2) | **3.38 MiB** (0 WV2) | **3.46 MiB** (0 WV2) |
| `KitBW 1.0.0-prerelease.3` | **156.76 MiB** (7 WV2) | **133.94 MiB** (6 WV2) | — |
| `KitBW 1.0.0-prerelease.4` | **137.94 MiB** (6 WV2) | **133.40 MiB** (6 WV2) | **3.49 MiB** (0 WV2) |

Sanitized per-process data is stored in [prerelease_v2_v3_v4_simple_page.json](benchmarks/public/results/prerelease_v2_v3_v4_simple_page.json).

- **Cold blank launch vs. blank tab after visiting a site:** Launching directly to a blank window starts **0** attributable WebView2 processes (`2.54 MiB` median PWS on `KitBW 1.0.0-prerelease.4`; `0` WebView2 processes verified on `KitBrowser 1.0.0-prerelease.6`). Opening a blank tab while a web tab remains open keeps the WebView2 environment alive (`133.40 MiB` on `KitBW 1.0.0-prerelease.4`) so session-only `HttpOnly` logins survive tab parking and switching, and WebView2 processes are released once the final web tab closes (`3.49 MiB`, `0` WV2).

### Historical 20-Tab Memory Comparison (`KitBW 0.1.0` vs. `Chrome for Testing 156.0.8078.4`)

> [!IMPORTANT]
> **Historical Data:** This table records the Phase 2 baseline (`KitBW 0.1.0` vs. `Chrome for Testing 156.0.8078.4`). It does **not** measure current `KitBrowser` (`1.0.0-prerelease.6`) against consumer Google Chrome.

Measured sequentially across **20 tabs** over **5 runs per configuration** (4 s settle window, **all 20 pages reached readiness** in every run), reporting total **Private Working Set (MiB)** across attributable processes, process counts, and median tab-return readiness (`reopen_page_ready_ms`):

| Configuration (Historical, 5 Runs) | Total PWS Median (Min–Max) | Process Count Median (Min–Max) | Tab-Return Median (Min–Max) |
|---|---|---|---|
| `KitBW 0.1.0` control | **100.61 MiB** (90.89–101.87 MiB) | **7** (7–7) | **200.85 ms** (158.24–275.53 ms) |
| `Chrome for Testing 156.0.8078.4` (Memory Saver: normal) | **580.19 MiB** (567.74–589.38 MiB) | **32** (31–32) | **117.43 ms** (88.59–137.56 ms) |
| `Chrome for Testing 156.0.8078.4` (Memory Saver: off) | **575.82 MiB** (570.82–585.46 MiB) | **31** (31–32) | **100.74 ms** (89.98–125.26 ms) |

Alternative background-tab behavior directly affects this comparison: `Chrome for Testing` kept live background renderers in memory (`31–32` processes) and switched back faster (`100.74–117.43 ms`), whereas `KitBW 0.1.0` parked inactive tabs (`7` processes, `100.61 MiB`) and reloaded on return (`200.85 ms`). Sanitized aggregate data is in [historical_phase2_20tab_comparison.json](benchmarks/public/results/historical_phase2_20tab_comparison.json).

