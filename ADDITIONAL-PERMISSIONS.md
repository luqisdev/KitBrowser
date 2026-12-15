# Additional Permissions Under GPLv3 Section 7

This file grants a narrow additional permission under **Section 7 of the GNU General Public License, version 3 (`GPL-3.0-only`)**, supplementing [LICENSE](LICENSE) for **KitBrowser**.

## Scope of Permission

For all KitBrowser source code for which the KitBrowser copyright holders hold the necessary authorization to grant additional permissions, you are granted permission to link, combine, and distribute KitBrowser in binary form with **Microsoft `WebView2Loader.dll`** from the **Microsoft Edge WebView2 SDK** (verified `1.0.3800.47` x64 `SHA-256: 86545B66CDB0603BC26B626FB9AD610CB6E71F28D468F5EA66DF23B03DDA96D5`), without being required to provide C/C++ source code for `WebView2Loader.dll` under Sections 1 and 6 of the GNU General Public License, version 3.

## Conditions and Preserved Obligations

1. **KitBrowser Corresponding Source:** All obligations of the GNU General Public License, version 3 remain in full force for KitBrowser's own source code (`src/`, `build.rs`, `assets/`, `installer/`, `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml`, `LICENSE`, `ADDITIONAL-PERMISSIONS.md`, and `README.md`). Anyone distributing KitBrowser binaries must still provide the complete matching Corresponding Source for KitBrowser under `GPL-3.0-only`.
2. **Microsoft SDK Terms & Notices:** Redistribution of `WebView2Loader.dll` remains subject to Microsoft's license and third-party notice terms shipped with `Microsoft.Web.WebView2` `1.0.3800.47`, reproduced in [WEBVIEW2-LICENSE.txt](assets/legal/WEBVIEW2-LICENSE.txt) and [WEBVIEW2-NOTICE.txt](assets/legal/WEBVIEW2-NOTICE.txt).
3. **No Extension to Other Components:** This permission applies solely to `WebView2Loader.dll` as used to interface with the system Microsoft Edge WebView2 Runtime. It does not apply to any other proprietary library or component, and may be removed by downstream modifiers for their own contributions as permitted by GPLv3 Section 7.
