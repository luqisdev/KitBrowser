use std::cmp::Ordering;
use std::ffi::c_void;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::{Arc, Mutex};

pub const CURRENT_APP_VERSION: &str = env!("CARGO_PKG_VERSION");
/// Official stable GitHub Releases API endpoint for KitBrowser.
pub const DEFAULT_UPDATE_FEED_URL: Option<&str> =
    Some("https://api.github.com/repos/luqisdev/KitBrowser/releases/latest");
pub const UPDATE_MANIFEST_ASSET_NAME: &str = "kitbrowser-update-manifest-v1.json";
pub const EXPECTED_UPDATE_ARCH: &str = "win-x64";

/// Embedded trusted ECDSA P-256 public key (64-byte X || Y). Private signing key is never stored in this repo.
pub const TRUSTED_UPDATE_PUBKEY_XY: [u8; 64] = [
    0x89, 0x39, 0x38, 0x8f, 0x63, 0xfa, 0xb9, 0x8b, 0xad, 0xde, 0xe3, 0x51, 0xce, 0x3a, 0x62, 0x6f,
    0x9f, 0x4f, 0x62, 0xd0, 0xd8, 0x4c, 0x07, 0xa9, 0xbc, 0x7e, 0x02, 0xb7, 0xdf, 0xbb, 0xb6, 0x13,
    0xce, 0xb5, 0x69, 0x45, 0x66, 0x94, 0x18, 0xfb, 0xdb, 0xba, 0x86, 0x31, 0x49, 0x17, 0x8c, 0x2f,
    0xe7, 0x44, 0x75, 0xa9, 0x97, 0xae, 0xd4, 0x54, 0xf6, 0x82, 0x12, 0xd9, 0x08, 0x16, 0x3f, 0x5b,
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateCheckOutcome {
    NotConfigured,
    UpToDate {
        current_version: String,
    },
    UpdateAvailable {
        latest_version: String,
        download_url: String,
        notes: String,
        manifest_url: Option<String>,
    },
    OfflineOrNetworkError {
        detail: String,
    },
    InvalidResponse {
        detail: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignedUpdateManifest {
    pub version: String,
    pub arch: String,
    pub installer_name: String,
    pub installer_url: String,
    pub installer_sha256: String,
    pub signature_hex: String,
    pub portable_name: Option<String>,
    pub portable_url: Option<String>,
    pub portable_sha256: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateDownloadState {
    Idle,
    Downloading {
        version: String,
        downloaded_bytes: u64,
        total_bytes: u64,
    },
    ReadyToInstall {
        version: String,
        installer_path: PathBuf,
        download_url: String,
        notes: String,
    },
    Failed {
        version: String,
        detail: String,
        download_url: String,
        manifest_url: Option<String>,
    },
}

pub fn resolve_update_feed_url() -> Option<String> {
    if let Ok(env_url) = std::env::var("KITBW_UPDATE_FEED_URL") {
        let trimmed = env_url.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    DEFAULT_UPDATE_FEED_URL.map(str::to_string)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PreId {
    Numeric(u64),
    AlphaNum(String),
}

impl Ord for PreId {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Self::Numeric(a), Self::Numeric(b)) => a.cmp(b),
            (Self::Numeric(_), Self::AlphaNum(_)) => Ordering::Less,
            (Self::AlphaNum(_), Self::Numeric(_)) => Ordering::Greater,
            (Self::AlphaNum(a), Self::AlphaNum(b)) => a.cmp(b),
        }
    }
}

impl PartialOrd for PreId {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemVer {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
    pub pre: Vec<PreId>,
}

impl Ord for SemVer {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self.major, self.minor, self.patch).cmp(&(other.major, other.minor, other.patch)) {
            Ordering::Equal => {}
            non_eq => return non_eq,
        }
        match (self.pre.is_empty(), other.pre.is_empty()) {
            (true, true) => Ordering::Equal,
            (true, false) => Ordering::Greater,
            (false, true) => Ordering::Less,
            (false, false) => {
                for (a, b) in self.pre.iter().zip(other.pre.iter()) {
                    match a.cmp(b) {
                        Ordering::Equal => continue,
                        non_eq => return non_eq,
                    }
                }
                self.pre.len().cmp(&other.pre.len())
            }
        }
    }
}

impl PartialOrd for SemVer {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

pub fn parse_semver(raw: &str) -> Option<SemVer> {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    let without_build = trimmed.split('+').next()?;
    let (core, pre_str) = match without_build.split_once('-') {
        Some((c, p)) => (c, Some(p)),
        None => (without_build, None),
    };
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u32>().ok()?;
    let minor = parts.next()?.parse::<u32>().ok()?;
    let patch = parts.next()?.parse::<u32>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    let mut pre = Vec::new();
    if let Some(p) = pre_str {
        if p.is_empty() {
            return None;
        }
        for seg in p.split('.') {
            if seg.is_empty() {
                return None;
            }
            if seg.bytes().all(|b| b.is_ascii_digit()) {
                pre.push(PreId::Numeric(seg.parse::<u64>().ok()?));
            } else {
                pre.push(PreId::AlphaNum(seg.to_string()));
            }
        }
    }
    Some(SemVer {
        major,
        minor,
        patch,
        pre,
    })
}

pub fn is_newer_version(current: &str, candidate: &str) -> Option<bool> {
    let cur = parse_semver(current)?;
    let cand = parse_semver(candidate)?;
    Some(cand > cur)
}

pub fn is_loopback_feed_url(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    lower.starts_with("http://127.0.0.1:")
        || lower.starts_with("http://127.0.0.1/")
        || lower.starts_with("http://localhost:")
        || lower.starts_with("http://localhost/")
}

pub fn is_allowed_feed_url(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    lower.starts_with("https://") || is_loopback_feed_url(&lower)
}

pub fn is_allowed_download_url_for_feed(url: &str, allow_loopback: bool) -> bool {
    let trimmed = url.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_whitespace) || trimmed.contains('@') {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    lower.starts_with("https://github.com/luqisdev/kitbrowser/releases/")
        || (allow_loopback && is_loopback_feed_url(&lower))
}

#[cfg(test)]
pub fn parse_update_manifest(body: &str, current_version: &str) -> UpdateCheckOutcome {
    parse_update_manifest_for_feed(body, current_version, false)
}

pub fn parse_update_manifest_for_feed(
    body: &str,
    current_version: &str,
    allow_loopback_download: bool,
) -> UpdateCheckOutcome {
    let trimmed = body.trim();
    if trimmed.is_empty() {
        return UpdateCheckOutcome::InvalidResponse {
            detail: "Empty update manifest response.".to_string(),
        };
    }

    let mut version_val: Option<String> = None;
    let mut url_val: Option<String> = None;
    let mut notes_val = String::new();
    let mut manifest_url_val: Option<String> = None;

    if trimmed.starts_with('{') {
        version_val = extract_top_level_json_string_field(trimmed, "tag_name")
            .or_else(|| extract_top_level_json_string_field(trimmed, "version"));
        url_val = extract_top_level_json_string_field(trimmed, "html_url")
            .or_else(|| extract_top_level_json_string_field(trimmed, "url"));
        notes_val = extract_top_level_json_string_field(trimmed, "body")
            .or_else(|| extract_top_level_json_string_field(trimmed, "notes"))
            .unwrap_or_default();
        manifest_url_val = extract_top_level_json_string_field(trimmed, "manifest_url")
            .or_else(|| extract_release_asset_download_url(trimmed, UPDATE_MANIFEST_ASSET_NAME));
    } else {
        for line in trimmed.lines() {
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            match k.trim() {
                "version" => version_val = Some(v.trim().to_string()),
                "url" => url_val = Some(v.trim().to_string()),
                "notes" => notes_val = v.trim().to_string(),
                _ => {}
            }
        }
    }

    let Some(latest_version) = version_val else {
        return UpdateCheckOutcome::InvalidResponse {
            detail: "Missing version field in machine-readable update manifest.".to_string(),
        };
    };
    let Some(newer) = is_newer_version(current_version, &latest_version) else {
        return UpdateCheckOutcome::InvalidResponse {
            detail: format!("Invalid version format '{latest_version}'."),
        };
    };

    if !newer {
        return UpdateCheckOutcome::UpToDate {
            current_version: current_version.to_string(),
        };
    }

    let Some(download_url) = url_val.filter(|s| !s.trim().is_empty()) else {
        return UpdateCheckOutcome::InvalidResponse {
            detail: "Missing download page URL in update manifest.".to_string(),
        };
    };
    if !is_allowed_download_url_for_feed(&download_url, allow_loopback_download) {
        return UpdateCheckOutcome::InvalidResponse {
            detail: "Update download URL must be an HTTPS release page under github.com/luqisdev/KitBrowser/releases/.".to_string(),
        };
    }

    let valid_manifest_url = manifest_url_val
        .map(|s| s.trim().to_string())
        .filter(|s| is_allowed_download_url_for_feed(s, allow_loopback_download));

    UpdateCheckOutcome::UpdateAvailable {
        latest_version,
        download_url,
        notes: notes_val,
        manifest_url: valid_manifest_url,
    }
}

fn parse_json_string_at(bytes: &[u8], start_quote: usize) -> Option<(String, usize)> {
    if bytes.get(start_quote).copied() != Some(b'"') {
        return None;
    }
    let mut i = start_quote + 1;
    let mut out = String::new();
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\\' {
            i += 1;
            if i >= bytes.len() {
                return None;
            }
            match bytes[i] {
                b'"' => out.push('"'),
                b'\\' => out.push('\\'),
                b'/' => out.push('/'),
                b'n' => out.push('\n'),
                b'r' => out.push('\r'),
                b't' => out.push('\t'),
                other => out.push(other as char),
            }
            i += 1;
        } else if b == b'"' {
            return Some((out, i + 1));
        } else {
            let rest = std::str::from_utf8(&bytes[i..]).ok()?;
            let ch = rest.chars().next()?;
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    None
}

fn extract_top_level_json_string_field(json: &str, key: &str) -> Option<String> {
    let bytes = json.as_bytes();
    let mut i = 0;
    let mut obj_depth = 0i32;
    let mut arr_depth = 0i32;
    while i < bytes.len() {
        match bytes[i] {
            b'{' => {
                obj_depth += 1;
                i += 1;
            }
            b'}' => {
                obj_depth -= 1;
                i += 1;
            }
            b'[' => {
                arr_depth += 1;
                i += 1;
            }
            b']' => {
                arr_depth -= 1;
                i += 1;
            }
            b'"' => {
                let (s, next_i) = parse_json_string_at(bytes, i)?;
                i = next_i;
                if obj_depth == 1 && arr_depth == 0 {
                    let mut j = i;
                    while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                        j += 1;
                    }
                    if bytes.get(j).copied() == Some(b':') {
                        j += 1;
                        while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                            j += 1;
                        }
                        if s == key && bytes.get(j).copied() == Some(b'"') {
                            let (val, _) = parse_json_string_at(bytes, j)?;
                            return Some(val);
                        }
                    }
                }
            }
            _ => {
                i += 1;
            }
        }
    }
    None
}

pub fn check_for_updates_blocking(
    feed_url: Option<&str>,
    current_version: &str,
) -> UpdateCheckOutcome {
    let Some(url) = feed_url.map(str::trim).filter(|s| !s.is_empty()) else {
        return UpdateCheckOutcome::NotConfigured;
    };
    if !is_allowed_feed_url(url) {
        return UpdateCheckOutcome::InvalidResponse {
            detail: "Configured update feed URL must use HTTPS.".to_string(),
        };
    }
    let allow_loopback = is_loopback_feed_url(url);
    match fetch_url_via_winhttp(url) {
        Ok(body) => parse_update_manifest_for_feed(&body, current_version, allow_loopback),
        Err(detail) => UpdateCheckOutcome::OfflineOrNetworkError { detail },
    }
}

fn parse_winhttp_url(url: &str) -> Result<(bool, &str, u16, &str), String> {
    let trimmed = url.trim();
    let (is_https, rest) = if let Some(r) = trimmed.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = trimmed.strip_prefix("http://") {
        (false, r)
    } else {
        return Err("Unsupported URL scheme.".to_string());
    };
    let (host_port, path_part) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let (host, port) = if let Some((h, p)) = host_port.rsplit_once(':') {
        let parsed = p.parse::<u16>().map_err(|_| "Invalid port.".to_string())?;
        (h, parsed)
    } else {
        (host_port, if is_https { 443 } else { 80 })
    };
    if host.is_empty() {
        return Err("Missing host.".to_string());
    }
    Ok((is_https, host, port, path_part))
}

fn is_loopback_host(host: &str) -> bool {
    host.eq_ignore_ascii_case("127.0.0.1")
        || host.eq_ignore_ascii_case("localhost")
        || host == "[::1]"
}

fn validate_report_endpoint_url(url: &str) -> Result<(bool, &str, u16, &str), String> {
    let (is_https, host, port, path_part) = parse_winhttp_url(url)?;
    if !is_https && !is_loopback_host(host) {
        return Err("Report endpoint must use HTTPS.".to_string());
    }
    Ok((is_https, host, port, path_part))
}

pub fn post_json_to_endpoint(endpoint_url: &str, json_body: &str) -> Result<u16, String> {
    let (is_https, host, port, path_part) = validate_report_endpoint_url(endpoint_url)?;

    #[link(name = "winhttp")]
    unsafe extern "system" {
        fn WinHttpOpen(
            pszagentw: *const u16,
            dwaccesstype: u32,
            pszproxyw: *const u16,
            pszproxybypassw: *const u16,
            dwflags: u32,
        ) -> *mut c_void;
        fn WinHttpConnect(
            hsession: *mut c_void,
            pswzservername: *const u16,
            nserverport: u16,
            dwreserved: u32,
        ) -> *mut c_void;
        fn WinHttpOpenRequest(
            hconnect: *mut c_void,
            pwszverb: *const u16,
            pwszobjectname: *const u16,
            pwszversion: *const u16,
            pwszreferrer: *const u16,
            ppwszaccepttypes: *const *const u16,
            dwflags: u32,
        ) -> *mut c_void;
        fn WinHttpSendRequest(
            hrequest: *mut c_void,
            lpszheaders: *const u16,
            dwheaderslength: u32,
            lpoptional: *const c_void,
            dwoptionallength: u32,
            dwtotallength: u32,
            dwcontext: usize,
        ) -> i32;
        fn WinHttpReceiveResponse(hrequest: *mut c_void, lpreserved: *mut c_void) -> i32;
        fn WinHttpQueryHeaders(
            hrequest: *mut c_void,
            dwinfolevel: u32,
            pwszname: *const u16,
            lpbuffer: *mut c_void,
            lpdwbufferlength: *mut u32,
            lpdwindex: *mut u32,
        ) -> i32;
        fn WinHttpSetTimeouts(
            hinternet: *mut c_void,
            nresolvetimeout: i32,
            nconnecttimeout: i32,
            nsendtimeout: i32,
            nreceivetimeout: i32,
        ) -> i32;
        fn WinHttpCloseHandle(hinternet: *mut c_void) -> i32;
    }

    let to_w = |s: &str| -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() };
    let agent_w = to_w("KitBrowser-Report/1.0");
    let host_w = to_w(host);
    let path_w = to_w(path_part);
    let post_w = to_w("POST");
    let hdr_w = to_w("Content-Type: application/json\r\n");
    let hdr_len = (hdr_w.len() - 1) as u32;
    let body_bytes = json_body.as_bytes();

    unsafe {
        let session = WinHttpOpen(agent_w.as_ptr(), 0, ptr::null(), ptr::null(), 0);
        if session.is_null() {
            return Err("WinHttpOpen failed.".to_string());
        }
        let _ = WinHttpSetTimeouts(session, 4000, 5000, 5000, 8000);
        let connect = WinHttpConnect(session, host_w.as_ptr(), port, 0);
        if connect.is_null() {
            WinHttpCloseHandle(session);
            return Err("Unable to connect to report relay.".to_string());
        }
        let flags = if is_https { 0x0080_0000 } else { 0 };
        let req = WinHttpOpenRequest(
            connect,
            post_w.as_ptr(),
            path_w.as_ptr(),
            ptr::null(),
            ptr::null(),
            ptr::null(),
            flags,
        );
        if req.is_null() {
            WinHttpCloseHandle(connect);
            WinHttpCloseHandle(session);
            return Err("WinHttpOpenRequest failed.".to_string());
        }
        let sent = WinHttpSendRequest(
            req,
            hdr_w.as_ptr(),
            hdr_len,
            body_bytes.as_ptr().cast(),
            body_bytes.len() as u32,
            body_bytes.len() as u32,
            0,
        );
        if sent == 0 || WinHttpReceiveResponse(req, ptr::null_mut()) == 0 {
            WinHttpCloseHandle(req);
            WinHttpCloseHandle(connect);
            WinHttpCloseHandle(session);
            return Err("Report relay unreachable or timed out.".to_string());
        }
        let mut status: u32 = 0;
        let mut status_len: u32 = std::mem::size_of::<u32>() as u32;
        let _ = WinHttpQueryHeaders(
            req,
            19 | 0x2000_0000,
            ptr::null(),
            (&mut status as *mut u32).cast(),
            &mut status_len,
            ptr::null_mut(),
        );
        WinHttpCloseHandle(req);
        WinHttpCloseHandle(connect);
        WinHttpCloseHandle(session);
        if (200..=299).contains(&status) {
            Ok(status as u16)
        } else {
            Err(format!("Report relay returned HTTP {status}."))
        }
    }
}

pub(crate) fn fetch_url_via_winhttp(url: &str) -> Result<String, String> {
    let (is_https, host, port, path_part) = parse_winhttp_url(url)?;

    #[link(name = "winhttp")]
    unsafe extern "system" {
        fn WinHttpOpen(
            pszagentw: *const u16,
            dwaccesstype: u32,
            pszproxyw: *const u16,
            pszproxybypassw: *const u16,
            dwflags: u32,
        ) -> *mut c_void;
        fn WinHttpConnect(
            hsession: *mut c_void,
            pswzservername: *const u16,
            nserverport: u16,
            dwreserved: u32,
        ) -> *mut c_void;
        fn WinHttpOpenRequest(
            hconnect: *mut c_void,
            pwszverb: *const u16,
            pwszobjectname: *const u16,
            pwszversion: *const u16,
            pwszreferrer: *const u16,
            ppwszaccepttypes: *const *const u16,
            dwflags: u32,
        ) -> *mut c_void;
        fn WinHttpSendRequest(
            hrequest: *mut c_void,
            lpszheaders: *const u16,
            dwheaderslength: u32,
            lpoptional: *const c_void,
            dwoptionallength: u32,
            dwtotallength: u32,
            dwcontext: usize,
        ) -> i32;
        fn WinHttpReceiveResponse(hrequest: *mut c_void, lpreserved: *mut c_void) -> i32;
        fn WinHttpQueryHeaders(
            hrequest: *mut c_void,
            dwinfolevel: u32,
            pwszname: *const u16,
            lpbuffer: *mut c_void,
            lpdwbufferlength: *mut u32,
            lpdwindex: *mut u32,
        ) -> i32;
        fn WinHttpReadData(
            hrequest: *mut c_void,
            lpbuffer: *mut c_void,
            dwnumberofbytestoread: u32,
            lpdwnumberofbytesread: *mut u32,
        ) -> i32;
        fn WinHttpSetTimeouts(
            hinternet: *mut c_void,
            nresolvetimeout: i32,
            nconnecttimeout: i32,
            nsendtimeout: i32,
            nreceivetimeout: i32,
        ) -> i32;
        fn WinHttpCloseHandle(hinternet: *mut c_void) -> i32;
    }

    let to_w = |s: &str| -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() };
    let agent_w = to_w("KitBrowser-Updater/1.0");
    let host_w = to_w(host);
    let path_w = to_w(path_part);
    let get_w = to_w("GET");

    unsafe {
        let session = WinHttpOpen(agent_w.as_ptr(), 0, ptr::null(), ptr::null(), 0);
        if session.is_null() {
            return Err("WinHttpOpen failed.".to_string());
        }
        let _ = WinHttpSetTimeouts(session, 4000, 4000, 4000, 5000);
        let connect = WinHttpConnect(session, host_w.as_ptr(), port, 0);
        if connect.is_null() {
            WinHttpCloseHandle(session);
            return Err("Unable to connect to update server.".to_string());
        }
        let flags = if is_https { 0x0080_0000 } else { 0 };
        let req = WinHttpOpenRequest(
            connect,
            get_w.as_ptr(),
            path_w.as_ptr(),
            ptr::null(),
            ptr::null(),
            ptr::null(),
            flags,
        );
        if req.is_null() {
            WinHttpCloseHandle(connect);
            WinHttpCloseHandle(session);
            return Err("WinHttpOpenRequest failed.".to_string());
        }
        let sent = WinHttpSendRequest(req, ptr::null(), 0, ptr::null(), 0, 0, 0);
        if sent == 0 || WinHttpReceiveResponse(req, ptr::null_mut()) == 0 {
            WinHttpCloseHandle(req);
            WinHttpCloseHandle(connect);
            WinHttpCloseHandle(session);
            return Err("Update server unreachable or timed out.".to_string());
        }
        let mut status: u32 = 0;
        let mut status_len: u32 = std::mem::size_of::<u32>() as u32;
        let _ = WinHttpQueryHeaders(
            req,
            19 | 0x2000_0000,
            ptr::null(),
            (&mut status as *mut u32).cast(),
            &mut status_len,
            ptr::null_mut(),
        );
        if status == 403 || status == 429 {
            WinHttpCloseHandle(req);
            WinHttpCloseHandle(connect);
            WinHttpCloseHandle(session);
            return Err(format!(
                "GitHub API rate limit exceeded (HTTP {status}). Please try again later."
            ));
        }
        if status != 200 {
            WinHttpCloseHandle(req);
            WinHttpCloseHandle(connect);
            WinHttpCloseHandle(session);
            return Err(format!("Update server returned HTTP {status}."));
        }
        let mut bytes = Vec::new();
        let mut buf = [0u8; 4096];
        loop {
            let mut read: u32 = 0;
            if WinHttpReadData(req, buf.as_mut_ptr().cast(), buf.len() as u32, &mut read) == 0 {
                break;
            }
            if read == 0 || bytes.len() + (read as usize) > 262_144 {
                break;
            }
            bytes.extend_from_slice(&buf[..read as usize]);
        }
        WinHttpCloseHandle(req);
        WinHttpCloseHandle(connect);
        WinHttpCloseHandle(session);
        String::from_utf8(bytes).map_err(|_| "Invalid UTF-8 in update response.".to_string())
    }
}

pub fn extract_release_asset_download_url(json: &str, target_name: &str) -> Option<String> {
    let bytes = json.as_bytes();
    let mut i = 0;
    let mut obj_depth = 0i32;
    let mut arr_depth = 0i32;
    let mut in_assets_arr = false;
    let mut assets_arr_depth = 0i32;
    let mut cur_name: Option<String> = None;
    let mut cur_url: Option<String> = None;

    while i < bytes.len() {
        match bytes[i] {
            b'{' => {
                obj_depth += 1;
                if in_assets_arr && arr_depth == assets_arr_depth && obj_depth == 2 {
                    cur_name = None;
                    cur_url = None;
                }
                i += 1;
            }
            b'}' => {
                if in_assets_arr
                    && arr_depth == assets_arr_depth
                    && obj_depth == 2
                    && cur_name.as_deref() == Some(target_name)
                    && let Some(u) = cur_url.take()
                {
                    return Some(u);
                }
                obj_depth -= 1;
                i += 1;
            }
            b'[' => {
                arr_depth += 1;
                i += 1;
            }
            b']' => {
                if in_assets_arr && arr_depth == assets_arr_depth {
                    in_assets_arr = false;
                }
                arr_depth -= 1;
                i += 1;
            }
            b'"' => {
                let (s, next_i) = parse_json_string_at(bytes, i)?;
                i = next_i;
                let mut j = i;
                while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                    j += 1;
                }
                if bytes.get(j).copied() == Some(b':') {
                    j += 1;
                    while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                        j += 1;
                    }
                    if obj_depth == 1
                        && arr_depth == 0
                        && s == "assets"
                        && bytes.get(j).copied() == Some(b'[')
                    {
                        in_assets_arr = true;
                        assets_arr_depth = 1;
                    } else if in_assets_arr
                        && arr_depth == assets_arr_depth
                        && obj_depth == 2
                        && bytes.get(j).copied() == Some(b'"')
                    {
                        let (val, val_next) = parse_json_string_at(bytes, j)?;
                        i = val_next;
                        if s == "name" {
                            cur_name = Some(val);
                        } else if s == "browser_download_url" {
                            cur_url = Some(val);
                        }
                    }
                }
            }
            _ => i += 1,
        }
    }
    None
}

fn hex_decode(raw: &str) -> Option<Vec<u8>> {
    let trimmed = raw.trim();
    if !trimmed.len().is_multiple_of(2) {
        return None;
    }
    let mut out = Vec::with_capacity(trimmed.len() / 2);
    let b = trimmed.as_bytes();
    for idx in (0..b.len()).step_by(2) {
        let hi = (b[idx] as char).to_digit(16)?;
        let lo = (b[idx + 1] as char).to_digit(16)?;
        out.push(((hi << 4) | lo) as u8);
    }
    Some(out)
}

fn hex_encode_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        s.push(HEX[(b >> 4) as usize] as char);
        s.push(HEX[(b & 0x0F) as usize] as char);
    }
    s
}

#[link(name = "bcrypt")]
unsafe extern "system" {
    fn BCryptOpenAlgorithmProvider(
        phalgorithm: *mut *mut c_void,
        pszalgid: *const u16,
        pszimplementation: *const u16,
        dwflags: u32,
    ) -> i32;
    fn BCryptCloseAlgorithmProvider(halgorithm: *mut c_void, dwflags: u32) -> i32;
    fn BCryptCreateHash(
        halgorithm: *mut c_void,
        phhash: *mut *mut c_void,
        pbhashobject: *mut u8,
        cbhashobject: u32,
        pbsecret: *const u8,
        cbsecret: u32,
        dwflags: u32,
    ) -> i32;
    fn BCryptHashData(hhash: *mut c_void, pbinput: *const u8, cbinput: u32, dwflags: u32) -> i32;
    fn BCryptFinishHash(hhash: *mut c_void, pboutput: *mut u8, cboutput: u32, dwflags: u32) -> i32;
    fn BCryptDestroyHash(hhash: *mut c_void) -> i32;
    fn BCryptImportKeyPair(
        halgorithm: *mut c_void,
        himportkey: *mut c_void,
        pszblobtype: *const u16,
        phkey: *mut *mut c_void,
        pbinput: *const u8,
        cbinput: u32,
        dwflags: u32,
    ) -> i32;
    fn BCryptDestroyKey(hkey: *mut c_void) -> i32;
    fn BCryptVerifySignature(
        hkey: *mut c_void,
        ppaddinginfo: *const c_void,
        pbhash: *const u8,
        cbhash: u32,
        pbsignature: *const u8,
        cbsignature: u32,
        dwflags: u32,
    ) -> i32;
}

pub fn sha256_bytes(data: &[u8]) -> Result<[u8; 32], String> {
    let alg_w: Vec<u16> = "SHA256".encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let mut alg: *mut c_void = ptr::null_mut();
        if BCryptOpenAlgorithmProvider(&mut alg, alg_w.as_ptr(), ptr::null(), 0) != 0
            || alg.is_null()
        {
            return Err("BCryptOpenAlgorithmProvider(SHA256) failed.".to_string());
        }
        let mut hash: *mut c_void = ptr::null_mut();
        let st = BCryptCreateHash(alg, &mut hash, ptr::null_mut(), 0, ptr::null(), 0, 0);
        if st != 0 || hash.is_null() {
            BCryptCloseAlgorithmProvider(alg, 0);
            return Err("BCryptCreateHash failed.".to_string());
        }
        let st2 = if data.is_empty() {
            0
        } else {
            BCryptHashData(hash, data.as_ptr(), data.len() as u32, 0)
        };
        let mut out = [0u8; 32];
        let st3 = if st2 == 0 {
            BCryptFinishHash(hash, out.as_mut_ptr(), 32, 0)
        } else {
            st2
        };
        BCryptDestroyHash(hash);
        BCryptCloseAlgorithmProvider(alg, 0);
        if st3 != 0 {
            return Err(format!("BCrypt SHA-256 failed (0x{st3:08x})."));
        }
        Ok(out)
    }
}

pub fn sha256_file_hex(path: &Path) -> Result<String, String> {
    let bytes = fs::read(path).map_err(|e| format!("Failed reading downloaded package: {e}"))?;
    let digest = sha256_bytes(&bytes)?;
    Ok(hex_encode_lower(&digest))
}

pub fn verify_ecdsa_p256_sha256(
    pubkey_xy: &[u8; 64],
    message: &[u8],
    sig_rs: &[u8; 64],
) -> Result<bool, String> {
    let digest = sha256_bytes(message)?;
    let alg_w: Vec<u16> = "ECDSA_P256"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let blob_type_w: Vec<u16> = "ECCPUBLICBLOB"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();

    // BCRYPT_ECCKEY_BLOB header: dwMagic = 0x31534345 ("ECS1"), cbKey = 32
    let mut key_blob = [0u8; 72];
    key_blob[0..4].copy_from_slice(&0x3153_4345u32.to_le_bytes());
    key_blob[4..8].copy_from_slice(&32u32.to_le_bytes());
    key_blob[8..72].copy_from_slice(pubkey_xy);

    unsafe {
        let mut alg: *mut c_void = ptr::null_mut();
        if BCryptOpenAlgorithmProvider(&mut alg, alg_w.as_ptr(), ptr::null(), 0) != 0
            || alg.is_null()
        {
            return Err("BCryptOpenAlgorithmProvider(ECDSA_P256) failed.".to_string());
        }
        let mut key: *mut c_void = ptr::null_mut();
        let st_imp = BCryptImportKeyPair(
            alg,
            ptr::null_mut(),
            blob_type_w.as_ptr(),
            &mut key,
            key_blob.as_ptr(),
            key_blob.len() as u32,
            0,
        );
        if st_imp != 0 || key.is_null() {
            BCryptCloseAlgorithmProvider(alg, 0);
            return Err(format!("BCryptImportKeyPair failed (0x{st_imp:08x})."));
        }
        let st_ver = BCryptVerifySignature(
            key,
            ptr::null(),
            digest.as_ptr(),
            digest.len() as u32,
            sig_rs.as_ptr(),
            sig_rs.len() as u32,
            0,
        );
        BCryptDestroyKey(key);
        BCryptCloseAlgorithmProvider(alg, 0);
        Ok(st_ver == 0)
    }
}

pub fn canonical_manifest_payload(
    version: &str,
    arch: &str,
    installer_name: &str,
    installer_url: &str,
    installer_sha256: &str,
) -> String {
    format!(
        "KITBROWSER_UPDATE_MANIFEST_V1\nversion={version}\narch={arch}\ninstaller_name={installer_name}\ninstaller_url={installer_url}\ninstaller_sha256={installer_sha256}\n"
    )
}

pub fn canonical_portable_manifest_payload(
    version: &str,
    arch: &str,
    portable_name: &str,
    portable_url: &str,
    portable_sha256: &str,
) -> String {
    format!(
        "KITBROWSER_PORTABLE_MANIFEST_V1\nversion={version}\narch={arch}\nportable_name={portable_name}\nportable_url={portable_url}\nportable_sha256={portable_sha256}\n"
    )
}

pub fn parse_and_verify_signed_manifest(
    body: &str,
    expected_version: &str,
    pubkey_xy: &[u8; 64],
    allow_loopback: bool,
) -> Result<SignedUpdateManifest, String> {
    let trimmed = body.trim();
    if !trimmed.starts_with('{') {
        return Err("Update manifest must be JSON.".to_string());
    }
    let version = extract_top_level_json_string_field(trimmed, "version")
        .ok_or_else(|| "Manifest missing 'version'.".to_string())?;
    let arch = extract_top_level_json_string_field(trimmed, "arch")
        .ok_or_else(|| "Manifest missing 'arch'.".to_string())?;
    let installer_name = extract_top_level_json_string_field(trimmed, "installer_name")
        .ok_or_else(|| "Manifest missing 'installer_name'.".to_string())?;
    let installer_url = extract_top_level_json_string_field(trimmed, "installer_url")
        .ok_or_else(|| "Manifest missing 'installer_url'.".to_string())?;
    let installer_sha256 = extract_top_level_json_string_field(trimmed, "installer_sha256")
        .ok_or_else(|| "Manifest missing 'installer_sha256'.".to_string())?
        .to_ascii_lowercase();
    let signature_hex = extract_top_level_json_string_field(trimmed, "signature")
        .ok_or_else(|| "Manifest missing 'signature'.".to_string())?;

    if arch != EXPECTED_UPDATE_ARCH {
        return Err(format!(
            "Manifest architecture '{arch}' does not match '{EXPECTED_UPDATE_ARCH}'."
        ));
    }
    let exp_sv =
        parse_semver(expected_version).ok_or_else(|| "Invalid expected version.".to_string())?;
    let man_sv = parse_semver(&version).ok_or_else(|| "Invalid manifest version.".to_string())?;
    if exp_sv != man_sv {
        return Err(format!(
            "Manifest version '{version}' does not match release '{expected_version}'."
        ));
    }
    if installer_name.trim().is_empty()
        || !installer_name.ends_with(".exe")
        || installer_name.contains(['/', '\\', ':', '"'])
    {
        return Err("Invalid installer filename in manifest.".to_string());
    }
    if !is_allowed_download_url_for_feed(&installer_url, allow_loopback) {
        return Err("Installer URL in manifest is not from an allowed origin.".to_string());
    }
    if installer_sha256.len() != 64 || !installer_sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("Manifest installer_sha256 must be 64 hex characters.".to_string());
    }
    let sig_vec = hex_decode(&signature_hex)
        .ok_or_else(|| "Invalid hex encoding in manifest signature.".to_string())?;
    let sig_rs: [u8; 64] = sig_vec
        .try_into()
        .map_err(|_| "Manifest signature must be 64-byte ECDSA P-256 r||s.".to_string())?;

    let payload = canonical_manifest_payload(
        &version,
        &arch,
        &installer_name,
        &installer_url,
        &installer_sha256,
    );
    if !verify_ecdsa_p256_sha256(pubkey_xy, payload.as_bytes(), &sig_rs)? {
        return Err("Update manifest signature verification failed.".to_string());
    }

    let (portable_name, portable_url, portable_sha256) =
        if let (Some(p_name), Some(p_url), Some(p_sha), Some(p_sig_hex)) = (
            extract_top_level_json_string_field(trimmed, "portable_name"),
            extract_top_level_json_string_field(trimmed, "portable_url"),
            extract_top_level_json_string_field(trimmed, "portable_sha256"),
            extract_top_level_json_string_field(trimmed, "portable_signature"),
        ) {
            if !p_name.starts_with("KitBrowser-Portable-x64-") || !p_name.ends_with(".zip") {
                return Err("Manifest portable_name is invalid.".to_string());
            }
            if !is_allowed_download_url_for_feed(&p_url, allow_loopback) {
                return Err(
                    "Manifest portable_url is not an allowed release asset URL.".to_string()
                );
            }
            let p_sha_low = p_sha.trim().to_ascii_lowercase();
            if p_sha_low.len() != 64 || !p_sha_low.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err("Manifest portable_sha256 must be 64 hex chars.".to_string());
            }
            let p_sig_vec = hex_decode(&p_sig_hex).ok_or_else(|| {
                "Invalid hex encoding in manifest portable_signature.".to_string()
            })?;
            let p_sig_rs: [u8; 64] = p_sig_vec.try_into().map_err(|_| {
                "Manifest portable_signature must be 64-byte raw P-256 r||s.".to_string()
            })?;
            let p_payload =
                canonical_portable_manifest_payload(&version, &arch, &p_name, &p_url, &p_sha_low);
            if !verify_ecdsa_p256_sha256(pubkey_xy, p_payload.as_bytes(), &p_sig_rs)? {
                return Err("Update manifest portable_signature verification failed.".to_string());
            }
            (Some(p_name), Some(p_url), Some(p_sha_low))
        } else {
            (None, None, None)
        };

    Ok(SignedUpdateManifest {
        version,
        arch,
        installer_name,
        installer_url,
        installer_sha256,
        signature_hex,
        portable_name,
        portable_url,
        portable_sha256,
    })
}

pub fn is_installed_copy() -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let Some(exe_dir) = exe.parent() else {
        return false;
    };
    let exe_canon = fs::canonicalize(exe_dir).unwrap_or_else(|_| exe_dir.to_path_buf());
    if exe_canon.join("unins000.exe").is_file() {
        return true;
    }
    if let Ok(local_app) = std::env::var("LOCALAPPDATA") {
        let default_dir = PathBuf::from(local_app).join("Programs").join("KitBW");
        let def_canon = fs::canonicalize(&default_dir).unwrap_or(default_dir);
        if exe_canon == def_canon {
            return true;
        }
    }
    false
}

pub fn fetch_and_verify_manifest_blocking(
    manifest_url: &str,
    expected_version: &str,
    allow_loopback: bool,
) -> Result<SignedUpdateManifest, String> {
    if !is_allowed_download_url_for_feed(manifest_url, allow_loopback) {
        return Err("Update manifest URL is not from an allowed origin.".to_string());
    }
    let body = fetch_url_via_winhttp(manifest_url)?;
    parse_and_verify_signed_manifest(
        &body,
        expected_version,
        &TRUSTED_UPDATE_PUBKEY_XY,
        allow_loopback,
    )
}

pub fn download_verified_update_package_blocking(
    manifest: &SignedUpdateManifest,
    updates_dir: &Path,
    is_installed: bool,
    progress_slot: &Arc<Mutex<UpdateDownloadState>>,
) -> Result<PathBuf, String> {
    if !is_installed
        && let (Some(p_name), Some(p_url), Some(p_sha)) = (
            manifest.portable_name.as_ref(),
            manifest.portable_url.as_ref(),
            manifest.portable_sha256.as_ref(),
        )
    {
        return download_verified_package_file_blocking(
            &manifest.version,
            p_name,
            p_url,
            p_sha,
            updates_dir,
            progress_slot,
        );
    }
    download_verified_installer_blocking(manifest, updates_dir, progress_slot)
}

pub fn download_verified_installer_blocking(
    manifest: &SignedUpdateManifest,
    updates_dir: &Path,
    progress_slot: &Arc<Mutex<UpdateDownloadState>>,
) -> Result<PathBuf, String> {
    download_verified_package_file_blocking(
        &manifest.version,
        &manifest.installer_name,
        &manifest.installer_url,
        &manifest.installer_sha256,
        updates_dir,
        progress_slot,
    )
}

fn download_verified_package_file_blocking(
    version: &str,
    pkg_name: &str,
    pkg_url: &str,
    pkg_sha256: &str,
    updates_dir: &Path,
    progress_slot: &Arc<Mutex<UpdateDownloadState>>,
) -> Result<PathBuf, String> {
    fs::create_dir_all(updates_dir)
        .map_err(|e| format!("Failed creating updates directory: {e}"))?;
    let final_path = updates_dir.join(pkg_name);
    if final_path.is_file() && sha256_file_hex(&final_path).is_ok_and(|h| h == pkg_sha256) {
        return Ok(final_path);
    }
    let part_path = updates_dir.join(format!("{pkg_name}.part"));
    let _ = fs::remove_file(&part_path);

    let trimmed = pkg_url.trim();
    let (is_https, rest) = if let Some(r) = trimmed.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = trimmed.strip_prefix("http://") {
        (false, r)
    } else {
        return Err("Unsupported installer URL scheme.".to_string());
    };
    let (host_port, path_part) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let (host, port) = if let Some((h, p)) = host_port.rsplit_once(':') {
        let parsed = p
            .parse::<u16>()
            .map_err(|_| "Invalid installer port.".to_string())?;
        (h, parsed)
    } else {
        (host_port, if is_https { 443 } else { 80 })
    };

    #[link(name = "winhttp")]
    unsafe extern "system" {
        fn WinHttpOpen(
            pszagentw: *const u16,
            dwaccesstype: u32,
            pszproxyw: *const u16,
            pszproxybypassw: *const u16,
            dwflags: u32,
        ) -> *mut c_void;
        fn WinHttpConnect(
            hsession: *mut c_void,
            pswzservername: *const u16,
            nserverport: u16,
            dwreserved: u32,
        ) -> *mut c_void;
        fn WinHttpOpenRequest(
            hconnect: *mut c_void,
            pwszverb: *const u16,
            pwszobjectname: *const u16,
            pwszversion: *const u16,
            pwszreferrer: *const u16,
            ppwszaccepttypes: *const *const u16,
            dwflags: u32,
        ) -> *mut c_void;
        fn WinHttpSendRequest(
            hrequest: *mut c_void,
            lpszheaders: *const u16,
            dwheaderslength: u32,
            lpoptional: *const c_void,
            dwoptionallength: u32,
            dwtotallength: u32,
            dwcontext: usize,
        ) -> i32;
        fn WinHttpReceiveResponse(hrequest: *mut c_void, lpreserved: *mut c_void) -> i32;
        fn WinHttpQueryHeaders(
            hrequest: *mut c_void,
            dwinfolevel: u32,
            pwszname: *const u16,
            lpbuffer: *mut c_void,
            lpdwbufferlength: *mut u32,
            lpdwindex: *mut u32,
        ) -> i32;
        fn WinHttpReadData(
            hrequest: *mut c_void,
            lpbuffer: *mut c_void,
            dwnumberofbytestoread: u32,
            lpdwnumberofbytesread: *mut u32,
        ) -> i32;
        fn WinHttpSetTimeouts(
            hinternet: *mut c_void,
            nresolvetimeout: i32,
            nconnecttimeout: i32,
            nsendtimeout: i32,
            nreceivetimeout: i32,
        ) -> i32;
        fn WinHttpCloseHandle(hinternet: *mut c_void) -> i32;
    }

    let to_w = |s: &str| -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() };
    let agent_w = to_w("KitBrowser-Updater/1.0");
    let host_w = to_w(host);
    let path_w = to_w(path_part);
    let get_w = to_w("GET");

    let dl_res: Result<(), String> = unsafe {
        let session = WinHttpOpen(agent_w.as_ptr(), 0, ptr::null(), ptr::null(), 0);
        if session.is_null() {
            return Err("WinHttpOpen failed.".to_string());
        }
        let _ = WinHttpSetTimeouts(session, 5000, 8000, 8000, 15000);
        let connect = WinHttpConnect(session, host_w.as_ptr(), port, 0);
        if connect.is_null() {
            WinHttpCloseHandle(session);
            return Err("Unable to connect to update download server.".to_string());
        }
        let flags = if is_https { 0x0080_0000 } else { 0 };
        let req = WinHttpOpenRequest(
            connect,
            get_w.as_ptr(),
            path_w.as_ptr(),
            ptr::null(),
            ptr::null(),
            ptr::null(),
            flags,
        );
        if req.is_null() {
            WinHttpCloseHandle(connect);
            WinHttpCloseHandle(session);
            return Err("WinHttpOpenRequest failed.".to_string());
        }
        let sent = WinHttpSendRequest(req, ptr::null(), 0, ptr::null(), 0, 0, 0);
        if sent == 0 || WinHttpReceiveResponse(req, ptr::null_mut()) == 0 {
            WinHttpCloseHandle(req);
            WinHttpCloseHandle(connect);
            WinHttpCloseHandle(session);
            return Err("Update download server unreachable or timed out.".to_string());
        }
        let mut status: u32 = 0;
        let mut status_len: u32 = std::mem::size_of::<u32>() as u32;
        let _ = WinHttpQueryHeaders(
            req,
            19 | 0x2000_0000,
            ptr::null(),
            (&mut status as *mut u32).cast(),
            &mut status_len,
            ptr::null_mut(),
        );
        if status != 200 {
            WinHttpCloseHandle(req);
            WinHttpCloseHandle(connect);
            WinHttpCloseHandle(session);
            return Err(format!("Installer download returned HTTP {status}."));
        }
        let mut content_len: u32 = 0;
        let mut cl_len: u32 = std::mem::size_of::<u32>() as u32;
        let has_cl = WinHttpQueryHeaders(
            req,
            5 | 0x2000_0000,
            ptr::null(),
            (&mut content_len as *mut u32).cast(),
            &mut cl_len,
            ptr::null_mut(),
        ) != 0;
        let total_bytes = if has_cl { content_len as u64 } else { 0 };

        let mut file = fs::File::create(&part_path)
            .map_err(|e| format!("Failed creating partial installer file: {e}"))?;
        let mut buf = [0u8; 16384];
        let mut downloaded: u64 = 0;
        let mut read_err: Option<String> = None;
        loop {
            let mut read: u32 = 0;
            if WinHttpReadData(req, buf.as_mut_ptr().cast(), buf.len() as u32, &mut read) == 0 {
                read_err = Some("Download interrupted before completion.".to_string());
                break;
            }
            if read == 0 {
                break;
            }
            if let Err(e) = file.write_all(&buf[..read as usize]) {
                read_err = Some(format!("Failed writing installer file: {e}"));
                break;
            }
            downloaded += read as u64;
            if downloaded > 64 * 1024 * 1024 {
                read_err = Some("Downloaded installer exceeded 64 MiB limit.".to_string());
                break;
            }
            if let Ok(mut g) = progress_slot.lock() {
                *g = UpdateDownloadState::Downloading {
                    version: version.to_string(),
                    downloaded_bytes: downloaded,
                    total_bytes,
                };
            }
        }
        let _ = file.flush();
        drop(file);
        WinHttpCloseHandle(req);
        WinHttpCloseHandle(connect);
        WinHttpCloseHandle(session);
        if let Some(err) = read_err {
            Err(err)
        } else if total_bytes > 0 && downloaded < total_bytes {
            Err(format!(
                "Download interrupted ({downloaded} of {total_bytes} bytes received)."
            ))
        } else if downloaded == 0 {
            Err("Downloaded installer file was empty.".to_string())
        } else {
            Ok(())
        }
    };

    if let Err(e) = dl_res {
        let _ = fs::remove_file(&part_path);
        return Err(e);
    }

    let actual_sha = match sha256_file_hex(&part_path) {
        Ok(h) => h,
        Err(e) => {
            let _ = fs::remove_file(&part_path);
            return Err(e);
        }
    };
    if actual_sha != pkg_sha256 {
        let _ = fs::remove_file(&part_path);
        return Err(format!(
            "Downloaded package failed SHA-256 verification (expected {pkg_sha256}, got {actual_sha})."
        ));
    }

    if final_path.exists() {
        let _ = fs::remove_file(&final_path);
    }
    fs::rename(&part_path, &final_path)
        .map_err(|e| format!("Failed finalizing verified installer: {e}"))?;
    Ok(final_path)
}

pub fn build_installer_handoff_script(
    pid: u32,
    installer_path: &Path,
    exe_path: &Path,
    profile_dir_override: Option<&Path>,
    portable_target_dir: Option<&Path>,
) -> String {
    let inst_q = installer_path.to_string_lossy().replace('\'', "''");
    let exe_q = exe_path.to_string_lossy().replace('\'', "''");
    let prof_arg = if let Some(p) = profile_dir_override {
        let pq = p.to_string_lossy().replace('\'', "''");
        format!("@('--profile-dir', '{pq}', '--reopen-session')")
    } else {
        "@('--reopen-session')".to_string()
    };
    let is_zip = installer_path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("zip"));
    if is_zip && let Some(dir) = portable_target_dir {
        let dq = dir.to_string_lossy().replace('\'', "''");
        return format!(
            "Wait-Process -Id {pid} -ErrorAction SilentlyContinue; \
             Expand-Archive -LiteralPath '{inst_q}' -DestinationPath '{dq}' -Force; \
             Remove-Item -LiteralPath '{inst_q}' -Force -ErrorAction SilentlyContinue; \
             Start-Process -FilePath '{exe_q}' -ArgumentList {prof_arg}"
        );
    }
    let inst_args = if let Some(dir) = portable_target_dir {
        let dq = dir.to_string_lossy().replace('\'', "''");
        format!("'/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART','/NOICONS','/DIR={dq}'")
    } else {
        "'/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART'".to_string()
    };
    format!(
        "Wait-Process -Id {pid} -ErrorAction SilentlyContinue; \
         $p = Start-Process -FilePath '{inst_q}' -ArgumentList {inst_args} -Wait -PassThru; \
         if ($p.ExitCode -eq 0) {{ Remove-Item -LiteralPath '{inst_q}' -Force -ErrorAction SilentlyContinue; Start-Process -FilePath '{exe_q}' -ArgumentList {prof_arg} }}"
    )
}

pub fn spawn_installer_handoff_and_relaunch(
    pid: u32,
    installer_path: &Path,
    exe_path: &Path,
    profile_dir_override: Option<&Path>,
    portable_target_dir: Option<&Path>,
) -> Result<(), String> {
    let script = build_installer_handoff_script(
        pid,
        installer_path,
        exe_path,
        profile_dir_override,
        portable_target_dir,
    );
    let ps_path = std::env::var("WINDIR")
        .map(|w| format!("{w}\\System32\\WindowsPowerShell\\v1.0\\powershell.exe"))
        .unwrap_or_else(|_| "powershell.exe".to_string());
    let mut cmd = std::process::Command::new(ps_path);
    cmd.args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &script]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd.spawn()
        .map(|_| ())
        .map_err(|e| format!("Failed launching installer handoff: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    #[test]
    fn test_prerelease_semver_ordering() {
        // RC3 -> RC4
        assert_eq!(is_newer_version("1.0.0-rc3", "1.0.0-rc4"), Some(true));
        assert_eq!(is_newer_version("1.0.0-rc.3", "1.0.0-rc.4"), Some(true));
        assert_eq!(is_newer_version("1.0.0-rc.2", "1.0.0-rc.10"), Some(true));
        // Prerelease -> Stable
        assert_eq!(is_newer_version("1.0.0-prerelease.2", "1.0.0"), Some(true));
        assert_eq!(is_newer_version("1.0.0-rc4", "1.0.0"), Some(true));
        // Stable -> Prerelease is NOT newer
        assert_eq!(is_newer_version("1.0.0", "1.0.0-rc4"), Some(false));
        assert_eq!(
            is_newer_version("1.0.0-prerelease.2", "1.0.0-prerelease.2"),
            Some(false)
        );
    }

    #[test]
    fn test_unconfigured_feed_and_local_http_outcomes() {
        assert_eq!(
            DEFAULT_UPDATE_FEED_URL,
            Some("https://api.github.com/repos/luqisdev/KitBrowser/releases/latest")
        );
        assert_eq!(
            check_for_updates_blocking(None, "1.0.0-prerelease.2"),
            UpdateCheckOutcome::NotConfigured
        );

        let listener = TcpListener::bind("127.0.0.1:0").expect("bind local feed");
        let port = listener.local_addr().unwrap().port();
        let handle = std::thread::spawn(move || {
            for body in [
                r#"{"version":"1.0.0-rc3","url":"https://github.com/luqisdev/KitBrowser/releases/tag/v1.0.0-rc3"}"#,
                r#"{"version":"1.0.0-rc4","url":"https://github.com/luqisdev/KitBrowser/releases/tag/v1.0.0-rc4","notes":"RC4"}"#,
                r#"{"version":"1.0.0","url":"https://github.com/luqisdev/KitBrowser/releases/tag/v1.0.0","notes":"Stable"}"#,
                "<html>not json</html>",
            ] {
                if let Ok((mut stream, _)) = listener.accept() {
                    let mut req_buf = [0u8; 512];
                    let _ = stream.read(&mut req_buf);
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = stream.write_all(resp.as_bytes());
                }
            }
        });

        let base = format!("http://127.0.0.1:{port}/update.json");
        assert!(matches!(
            check_for_updates_blocking(Some(&base), "1.0.0-rc3"),
            UpdateCheckOutcome::UpToDate { .. }
        ));
        assert!(matches!(
            check_for_updates_blocking(Some(&base), "1.0.0-rc3"),
            UpdateCheckOutcome::UpdateAvailable { latest_version, .. } if latest_version == "1.0.0-rc4"
        ));
        assert!(matches!(
            check_for_updates_blocking(Some(&base), "1.0.0-prerelease.2"),
            UpdateCheckOutcome::UpdateAvailable { latest_version, .. } if latest_version == "1.0.0"
        ));
        assert!(matches!(
            check_for_updates_blocking(Some(&base), "1.0.0-prerelease.2"),
            UpdateCheckOutcome::InvalidResponse { .. }
        ));
        handle.join().unwrap();

        assert!(matches!(
            check_for_updates_blocking(Some(&base), "1.0.0-prerelease.2"),
            UpdateCheckOutcome::OfflineOrNetworkError { .. }
        ));
    }

    #[test]
    fn test_github_release_payload_prefers_html_url_and_handles_rate_limit() {
        let github_payload = r#"{
          "url": "https://api.github.com/repos/luqisdev/KitBrowser/releases/12345",
          "assets": [
            {
              "url": "https://api.github.com/repos/luqisdev/KitBrowser/releases/assets/99",
              "html_url": "https://github.com/luqisdev/KitBrowser/releases/download/v1.0.1/asset.zip"
            }
          ],
          "html_url": "https://github.com/luqisdev/KitBrowser/releases/tag/v1.0.1",
          "tag_name": "v1.0.1",
          "body": "Bug fixes and updater support."
        }"#;
        let parsed = parse_update_manifest(github_payload, "1.0.0");
        assert_eq!(
            parsed,
            UpdateCheckOutcome::UpdateAvailable {
                latest_version: "v1.0.1".to_string(),
                download_url: "https://github.com/luqisdev/KitBrowser/releases/tag/v1.0.1"
                    .to_string(),
                notes: "Bug fixes and updater support.".to_string(),
                manifest_url: None,
            }
        );

        let disallowed = r#"{"tag_name":"v1.0.1","html_url":"https://evil.example/releases/v1.0.1","body":"Bad"}"#;
        assert!(matches!(
            parse_update_manifest(disallowed, "1.0.0"),
            UpdateCheckOutcome::InvalidResponse { .. }
        ));

        let loopback_payload = r#"{"tag_name":"v1.0.1","html_url":"http://127.0.0.1:8080/release-page","body":"Local"}"#;
        assert!(matches!(
            parse_update_manifest(loopback_payload, "1.0.0"),
            UpdateCheckOutcome::InvalidResponse { .. }
        ));
        assert!(matches!(
            parse_update_manifest_for_feed(loopback_payload, "1.0.0", true),
            UpdateCheckOutcome::UpdateAvailable { download_url, .. } if download_url == "http://127.0.0.1:8080/release-page"
        ));

        let listener = TcpListener::bind("127.0.0.1:0").expect("bind rate limit mock");
        let port = listener.local_addr().unwrap().port();
        let handle = std::thread::spawn(move || {
            for code in [403u16, 429u16] {
                if let Ok((mut stream, _)) = listener.accept() {
                    let mut req_buf = [0u8; 512];
                    let _ = stream.read(&mut req_buf);
                    let body = r#"{"message":"API rate limit exceeded"}"#;
                    let resp = format!(
                        "HTTP/1.1 {code} Rate Limit\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = stream.write_all(resp.as_bytes());
                }
            }
        });
        let base = format!("http://127.0.0.1:{port}/releases/latest");
        for _ in 0..2 {
            assert!(matches!(
                check_for_updates_blocking(Some(&base), "1.0.0"),
                UpdateCheckOutcome::OfflineOrNetworkError { detail } if detail.contains("rate limit")
            ));
        }
        handle.join().unwrap();
    }

    #[test]
    fn test_sha256_and_signed_manifest_validation() {
        let abc = sha256_bytes(b"abc").expect("sha256 abc");
        assert_eq!(
            hex_encode_lower(&abc),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );

        let gh_with_manifest = r#"{
          "tag_name": "v1.2.0",
          "html_url": "https://github.com/luqisdev/KitBrowser/releases/tag/v1.2.0",
          "body": "Auto update",
          "assets": [
            {"name": "KitBrowser-Setup-x64-1.2.0.exe", "browser_download_url": "https://github.com/luqisdev/KitBrowser/releases/download/v1.2.0/KitBrowser-Setup-x64-1.2.0.exe"},
            {"name": "kitbrowser-update-manifest-v1.json", "browser_download_url": "https://github.com/luqisdev/KitBrowser/releases/download/v1.2.0/kitbrowser-update-manifest-v1.json"}
          ]
        }"#;
        let out = parse_update_manifest(gh_with_manifest, "1.1.0");
        assert!(matches!(
            out,
            UpdateCheckOutcome::UpdateAvailable {
                manifest_url: Some(ref m),
                ..
            } if m.ends_with("kitbrowser-update-manifest-v1.json")
        ));

        // Invalid signature must be rejected
        let bad_sig_manifest = r#"{
          "version": "1.2.0",
          "arch": "win-x64",
          "installer_name": "KitBrowser-Setup-x64-1.2.0.exe",
          "installer_url": "https://github.com/luqisdev/KitBrowser/releases/download/v1.2.0/KitBrowser-Setup-x64-1.2.0.exe",
          "installer_sha256": "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
          "signature": "00000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000"
        }"#;
        let err = parse_and_verify_signed_manifest(
            bad_sig_manifest,
            "v1.2.0",
            &TRUSTED_UPDATE_PUBKEY_XY,
            false,
        )
        .unwrap_err();
        assert!(err.contains("signature verification failed"), "{err}");
    }

    #[test]
    fn test_post_json_endpoint_validation() {
        assert!(
            validate_report_endpoint_url("https://kitbrowser-report.example.workers.dev/report")
                .is_ok()
        );
        assert!(validate_report_endpoint_url("http://127.0.0.1:8787/report").is_ok());
        assert!(validate_report_endpoint_url("http://example.com/report").is_err());
        assert!(validate_report_endpoint_url("ftp://example.com/report").is_err());
    }

    #[test]
    fn test_build_installer_handoff_script_installed_and_portable() {
        let inst = Path::new(r"C:\Temp\KitBrowser-Setup-x64-1.4.5.exe");
        let exe = Path::new(r"C:\Users\Test\KitBrowser\kitbw.exe");
        let installed_script = build_installer_handoff_script(42, inst, exe, None, None);
        assert!(installed_script.contains("'/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART'"));
        assert!(!installed_script.contains("/NOICONS"));
        assert!(installed_script.contains("@('--reopen-session')"));

        let port_dir = Path::new(r"C:\Users\Test\KitBrowser");
        let portable_script = build_installer_handoff_script(42, inst, exe, None, Some(port_dir));
        assert!(portable_script.contains("'/NOICONS'"));
        assert!(portable_script.contains("'/DIR=C:\\Users\\Test\\KitBrowser'"));

        let zip_pkg = Path::new(r"C:\Temp\KitBrowser-Portable-x64-1.5.0.zip");
        let zip_script = build_installer_handoff_script(42, zip_pkg, exe, None, Some(port_dir));
        assert!(zip_script.contains("Expand-Archive"));
        assert!(zip_script.contains("Remove-Item"));
    }
}
