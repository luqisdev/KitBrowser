# KitBrowser Public Benchmarks & Regression Harness

This directory contains the reproducible performance harness, local fixture, session-preservation regression test, and sanitized comparison results referenced in the root [README.md](../README.md).

## Prerequisites

1. Build the release binary from the repository root:
   ```powershell
   cargo build --release
   ```
2. Python 3 on Windows x64 (uses standard library + Win32 `ctypes` + PowerShell `Get-CimInstance` / `Get-Process`).

## 1. Unit & Regression Tests (Rust)

Run the 37 unit and regression tests built into the crate:

```powershell
cargo test
```

## 2. Simple-Page Process Memory Breakdown

Measures host (`kitbw.exe`) and attributable WebView2 Private Working Set (`browser`, `gpu-process`, `renderer`, and `utility`/other) across three stages over 5 runs using [fixtures/simple.html](public/fixtures/simple.html):
1. **Loaded simple page** (single tab loaded over `127.0.0.1`)
2. **Settled parked blank tab** (after opening a blank tab and waiting 4.0 s)
3. **After closing final web tab** (verifies WebView2 process teardown)

```powershell
python benchmarks/public/measure_process_breakdown.py --exe target/release/kitbw.exe --runs 5
```

Sanitized comparison results for `KitBW 1.0.0-prerelease.2`, `1.0.0-prerelease.3`, and `1.0.0-prerelease.4` are saved in [public/results/prerelease_v2_v3_v4_simple_page.json](public/results/prerelease_v2_v3_v4_simple_page.json). The historical Phase 2 20-tab comparison (`KitBW 0.1.0` vs. `Chrome for Testing 156.0.8078.4`) is saved in [public/results/historical_phase2_20tab_comparison.json](public/results/historical_phase2_20tab_comparison.json).

## 3. Session-Only `HttpOnly` Login Preservation Regression

Verifies that a session-only `HttpOnly` cookie (without `Max-Age` or `Expires`) survives tab parking across:
1. Switching to a blank tab and returning
2. Switching to another loaded origin (`localhost`) and returning
3. Opening Settings (`Menu -> Settings`) and returning

```powershell
python benchmarks/public/test_session_login.py --exe target/release/kitbw.exe
```
