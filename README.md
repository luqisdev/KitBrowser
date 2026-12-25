# KitBrowser

**KitBrowser** (`kitbw.exe`) is a lightweight, low-memory native Windows x64 web browser built with **Rust**, **Win32**, and **Microsoft Edge WebView2**. It defers WebView2 initialization until navigation, enforces a single live WebView2 controller per browsing window by default, and parks background tabs to keep memory usage low.

- **Download & Overview:** https://luqis.live/kite
- **GitHub Releases:** https://github.com/luqisdev/KitBrowser/releases
- **License:** `GPL-3.0-only` with a narrow Section 7 permission for `WebView2Loader.dll` ([LICENSE](LICENSE), [ADDITIONAL-PERMISSIONS.md](ADDITIONAL-PERMISSIONS.md))

---

## Why KitBrowser?

- **Native Win32 interface & GPLv3 source:** Tabs, toolbar, address bar, menus, Settings, Bookmarks, History, Downloads, and permission prompts are rendered natively in Rust + Win32 with full `GPL-3.0-only` source code.
- **Zero WebView2 processes on cold blank startup:** Launching to a blank tab or Settings creates **0** attributable WebView2 processes; Microsoft Edge WebView2 is initialized only when you navigate to a web page.
- **Low-memory tab parking:** Inactive tabs park to compact in-memory metadata (URL, title, navigation history, scroll offset, and supported media playback checkpoints) rather than keeping a live renderer per background tab. You can also configure **Background tab parking** (`Immediate`, `5 min`, `15 min`) or mark specific tabs with **Keep this tab awake**.
- **Session preservation:** While any web tab remains open, KitBrowser keeps the shared WebView2 environment alive so session-only `HttpOnly` logins survive tab switching and parking, releasing WebView2 processes once the final web tab closes.

---

## Features

- **Appearance & Native Chrome:** Graphite, Midnight, and **Custom** themes (with 5 customizable color slots: Base, Surface, Accent, Text, Muted), unified header, slim left rail, custom vector icons, frame-paced animations (`System` / `On` / `Off`), tab hover preview cards, and a native Settings tab.
- **Tabs, Groups & Workspaces:** Named **Workspaces** with tab & group preservation, collapsible color-coded **Tab Groups**, **Pin Tab**, **Tab Audio Indicator & Mute**, **Duplicate**, **Close other tabs**, **Close tabs to the right**, **Open in new private window**, **MRU Tab Search** (`Ctrl+Shift+A`), **Command Palette** (`Ctrl+Shift+P`), **Reopen closed tab** (`Ctrl+Shift+T`), **Tab & Memory** panel (`Ctrl+Shift+M`), and unexpected-exit session recovery.
- **Browsing, Search & Tools:** Smart address-bar autocomplete (past searches, live OpenSearch suggestions in non-private windows, bookmarks & history), **Custom search engines** with keyword shortcuts, **Show QR code** for the current URL, **Save Page As** (`Ctrl+S`), **Find in page** (`Ctrl+F`), **Per-site zoom** (`Ctrl++` / `Ctrl+-` / `Ctrl+0` with an address-bar reset pill), `F11` full screen, and `Ctrl+P` print / Save as PDF.
- **Bookmarks & Downloads:** **Bookmarks Bar** (`Ctrl+Shift+B`), one-click **Google Chrome / Microsoft Edge / HTML bookmark import**, HTML export, configurable **Custom download location** (`Settings → Downloads`), **Pause / Resume** download controls, and a toolbar download-completion indicator with **Open** and **Show in Folder**.
- **Privacy, Networking & Updates:** Dedicated **Private Window** button beside `+` (isolated ephemeral profile), browser-only **Cloudflare Secure DNS (DoH)** toggle, opt-in **Tracker & Ad Blocker** with per-site exceptions, **Site Information & Permissions** popup, targeted site-data clearing, built-in **Report an issue** dialog, and a **signed in-app auto-updater** (`Settings → About KitBrowser → Check for updates` with ECDSA P-256 manifest + SHA-256 verification).
- **Upgrade Compatibility:** Preserves `%LOCALAPPDATA%\kitbw\User Data` and Inno Setup `AppId` (`{8F3B7D92-4C1E-4A6B-9E25-7C04A8D31F62}`) so upgrades keep existing bookmarks, history, sessions, and settings.

---

## KitBrowser vs. Google Chrome

| Dimension | KitBrowser | Google Chrome |
|---|---|---|
| **Inactive-tab behavior** | **Single-controller parking by default:** inactive tabs park and close their WebView2 controller (or follow the configured parking delay) while the shared WebView2 environment preserves login sessions | **Live background renderers** by default; inactive tabs can be snoozed/discarded based on [Google Chrome Memory Saver](https://support.google.com/chrome/answer/12929150) heuristics |
| **Background media** | **Stops on park:** unless **Keep this tab awake** is enabled, background playback and timers stop when parked | **Continues in background:** background tabs keep playing audio/video and running scripts |
| **Returning to a parked tab** | Recreates the WebView2 controller, reloads the committed URL, and restores scroll position and supported HTML5/YouTube playback timestamps | **Instant** while the background renderer remains in RAM; reloads if discarded |
| **Platform scope** | **Windows x64** (`Win32` + system Microsoft Edge WebView2 Runtime) | **Cross-platform** (Windows, macOS, Linux, Android, iOS) |

---

## License

KitBrowser's own source code (`src/`, `build.rs`, installer scripts, and project documentation) is licensed under the **GNU General Public License v3.0 only (`GPL-3.0-only`)** with a narrow GPLv3 Section 7 additional permission for `WebView2Loader.dll`. See [LICENSE](LICENSE) for the complete GPLv3 text and [ADDITIONAL-PERMISSIONS.md](ADDITIONAL-PERMISSIONS.md) for the Section 7 permission scope and conditions. This licensing applies to all KitBrowser releases.

### Third-Party Code, Bundled Libraries, and Artwork

- **Rust Dependencies (`Cargo.lock`):**
  - `webview2-com` (`0.39.1`), `webview2-com-macros` (`0.8.1`), `webview2-com-sys` (`0.39.1`): `MIT`
  - `windows` (`0.62.2`), `windows-core` (`0.62.2`), `windows-collections` (`0.3.2`), `windows-future` (`0.3.2`), `windows-implement` (`0.60.2`), `windows-interface` (`0.59.3`), `windows-link` (`0.2.1`), `windows-numerics` (`0.3.1`), `windows-result` (`0.4.1`), `windows-strings` (`0.5.1`), `windows-threading` (`0.2.1`): `MIT OR Apache-2.0`
  - `proc-macro2` (`1.0.107`), `quote` (`1.0.47`), `syn` (`2.0.119`, `3.0.10`), `thiserror` (`2.0.21`), `thiserror-impl` (`2.0.21`): `MIT OR Apache-2.0`
  - `unicode-ident` (`1.0.27`): `(MIT OR Apache-2.0) AND Unicode-3.0`
- **Project Artwork & Bundled Filter List:**
  - Original KitBrowser monogram, wordmark, icon files, and installer wizard graphics in `assets/brand/` and `installer/wizard_*.bmp` are original KitBrowser project assets.
  - Bundled opt-in tracker & ad filter list `assets/legal/kitbrowser-blocklist-v1.txt` (`v1.0.0`, `GPL-3.0-only`), documented in [TRACKER-LIST-NOTICE.txt](assets/legal/TRACKER-LIST-NOTICE.txt).
- **External / Proprietary Runtime Components:**
  - `WebView2Loader.dll` (`1.0.3800.47`, `SHA-256: 86545B66CDB0603BC26B626FB9AD610CB6E71F28D468F5EA66DF23B03DDA96D5`, bundled from `Microsoft.Web.WebView2` `1.0.3800.47` via `webview2-com-sys`) is licensed by Microsoft Corporation under the BSD 3-Clause terms and third-party notices in [WEBVIEW2-LICENSE.txt](assets/legal/WEBVIEW2-LICENSE.txt) and [WEBVIEW2-NOTICE.txt](assets/legal/WEBVIEW2-NOTICE.txt).
  - **Microsoft Edge WebView2 Runtime** is a separate system/user-installed Microsoft component (not bundled with KitBrowser).

---

## Building from Source (Windows x64)

Prerequisites:
- Rust toolchain pinned in [rust-toolchain.toml](rust-toolchain.toml) (`stable-x86_64-pc-windows-gnu`)
- Inno Setup 6 (`ISCC.exe`) for building the Windows installer

```powershell
$env:CARGO_NET_OFFLINE="true"
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo build --release --locked
```

Matching corresponding source archives (`KitBrowser-src-<version>.zip`) and release checksums (`SHA256SUMS.txt`) are published alongside each release at https://github.com/luqisdev/KitBrowser/releases.

---

## Testing and Benchmarks

- **Unit & Regression Checks:** `cargo test` runs **60 unit tests** (`60 passed; 0 failed`) covering tab lifecycle, parking, groups, session persistence, bookmarks (HTML & Chromium JSON import), downloads, settings, URL/search parsing, QR matrix encoding, blocker rules, DNS-over-HTTPS encoding, and signed manifest verification.
- **Cold Blank Startup & Session Preservation:** Verified on `target/release/kitbw.exe` with **0 attributable WebView2 processes** on cold blank startup and when opening Settings (`Ctrl+,`), and `test_session_login.py` passing (`7/7` authenticated checks, `env_create_count: 1`).
- **Reproducible Harness:** See [benchmarks/README.md](benchmarks/README.md) for running [measure_process_breakdown.py](benchmarks/public/measure_process_breakdown.py) and [test_session_login.py](benchmarks/public/test_session_login.py).

### Current Simple-Page Memory Breakdown (5-Run Medians)

Measured on the current `kitbw.exe` release build over **5 matched runs** on [simple.html](benchmarks/public/fixtures/simple.html) using **Private Working Set (MiB)** (`measure_process_breakdown.py --exe target/release/kitbw.exe --runs 5`):

| Stage (5-Run Median) | Host (`kitbw.exe`) | Browser | GPU | Renderer (1) | Other WV2 | Total PWS (WV2 Count) |
|---|---|---|---|---|---|---|
| **Loaded Simple Page** | **4.76 MiB** | 30.05 MiB | 73.86 MiB | 20.29 MiB | 21.07 MiB | **151.60 MiB** (6 WV2) |
| **Blank Tab While Web Tab Open (Settled 4.0 s)** | **4.76 MiB** | 29.87 MiB | 73.86 MiB | 20.30 MiB | 21.07 MiB | **151.52 MiB** (6 WV2) |

### Historical Simple-Page Memory Comparison (Pre-Rename `KitBW` Prereleases)

Measured over **5 matched runs** per build on [simple.html](benchmarks/public/fixtures/simple.html) using **Private Working Set (MiB)** across the host process and all attributable Microsoft Edge WebView2 processes (`browser`, `gpu-process`, `renderer`, and utility/network):

| Build (5-run medians, MiB) | Loaded Simple Page | Blank Tab While Web Tab Open (Settled 4.0 s) | After Closing Final Web Tab |
|---|---|---|---|
| `KitBW 1.0.0-prerelease.2` | **137.14 MiB** (6 WV2) | **3.38 MiB** (0 WV2) | **3.46 MiB** (0 WV2) |
| `KitBW 1.0.0-prerelease.3` | **156.76 MiB** (7 WV2) | **133.94 MiB** (6 WV2) | — |
| `KitBW 1.0.0-prerelease.4` | **137.94 MiB** (6 WV2) | **133.40 MiB** (6 WV2) | **3.49 MiB** (0 WV2) |

Sanitized per-process data is stored in [prerelease_v2_v3_v4_simple_page.json](benchmarks/public/results/prerelease_v2_v3_v4_simple_page.json).

### Historical 20-Tab Memory Comparison (`KitBW 0.1.0` vs. `Chrome for Testing 156.0.8078.4`)

> [!IMPORTANT]
> **Historical Data:** This table records the Phase 2 baseline (`KitBW 0.1.0` vs. `Chrome for Testing 156.0.8078.4`).

| Configuration (Historical, 5 Runs) | Total PWS Median (Min–Max) | Process Count Median (Min–Max) | Tab-Return Median (Min–Max) |
|---|---|---|---|
| `KitBW 0.1.0` control | **100.61 MiB** (90.89–101.87 MiB) | **7** (7–7) | **200.85 ms** (158.24–275.53 ms) |
| `Chrome for Testing 156.0.8078.4` (Memory Saver: normal) | **580.19 MiB** (567.74–589.38 MiB) | **32** (31–32) | **117.43 ms** (88.59–137.56 ms) |
| `Chrome for Testing 156.0.8078.4` (Memory Saver: off) | **575.82 MiB** (570.82–585.46 MiB) | **31** (31–32) | **100.74 ms** (89.98–125.26 ms) |

Sanitized aggregate data is in [historical_phase2_20tab_comparison.json](benchmarks/public/results/historical_phase2_20tab_comparison.json).
