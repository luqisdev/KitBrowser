use std::cmp::Ordering;
use std::ffi::c_void;
use std::ptr;

pub const CURRENT_APP_VERSION: &str = env!("CARGO_PKG_VERSION");
/// Production update feed is intentionally unconfigured until an official machine-readable HTTPS host is chosen.
pub const DEFAULT_UPDATE_FEED_URL: Option<&str> = None;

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
    },
    OfflineOrNetworkError {
        detail: String,
    },
    InvalidResponse {
        detail: String,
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

pub fn is_allowed_feed_url(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    lower.starts_with("https://")
        || lower.starts_with("http://127.0.0.1:")
        || lower.starts_with("http://127.0.0.1/")
        || lower.starts_with("http://localhost:")
        || lower.starts_with("http://localhost/")
}

pub fn parse_update_manifest(body: &str, current_version: &str) -> UpdateCheckOutcome {
    let trimmed = body.trim();
    if trimmed.is_empty() {
        return UpdateCheckOutcome::InvalidResponse {
            detail: "Empty update manifest response.".to_string(),
        };
    }

    let mut version_val: Option<String> = None;
    let mut url_val: Option<String> = None;
    let mut notes_val = String::new();

    if trimmed.starts_with('{') {
        version_val = extract_json_string_field(trimmed, "version")
            .or_else(|| extract_json_string_field(trimmed, "tag_name"));
        url_val = extract_json_string_field(trimmed, "url")
            .or_else(|| extract_json_string_field(trimmed, "html_url"));
        notes_val = extract_json_string_field(trimmed, "notes").unwrap_or_default();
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
    if !is_allowed_feed_url(&download_url) {
        return UpdateCheckOutcome::InvalidResponse {
            detail: "Update download URL must use HTTPS.".to_string(),
        };
    }

    UpdateCheckOutcome::UpdateAvailable {
        latest_version,
        download_url,
        notes: notes_val,
    }
}

fn extract_json_string_field(json: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\"");
    let idx = json.find(&needle)?;
    let mut rest = json[idx + needle.len()..].trim_start();
    if !rest.starts_with(':') {
        return None;
    }
    rest = rest[1..].trim_start();
    if !rest.starts_with('"') {
        return None;
    }
    rest = &rest[1..];
    let mut out = String::new();
    let mut chars = rest.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            if let Some(esc) = chars.next() {
                match esc {
                    '"' => out.push('"'),
                    '\\' => out.push('\\'),
                    '/' => out.push('/'),
                    'n' => out.push('\n'),
                    _ => out.push(esc),
                }
            }
        } else if c == '"' {
            return Some(out);
        } else {
            out.push(c);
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
    match fetch_url_via_winhttp(url) {
        Ok(body) => parse_update_manifest(&body, current_version),
        Err(detail) => UpdateCheckOutcome::OfflineOrNetworkError { detail },
    }
}

fn fetch_url_via_winhttp(url: &str) -> Result<String, String> {
    let trimmed = url.trim();
    let (is_https, rest) = if let Some(r) = trimmed.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = trimmed.strip_prefix("http://") {
        (false, r)
    } else {
        return Err("Unsupported update feed URL scheme.".to_string());
    };
    let (host_port, path_part) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let (host, port) = if let Some((h, p)) = host_port.rsplit_once(':') {
        let parsed = p
            .parse::<u16>()
            .map_err(|_| "Invalid feed port.".to_string())?;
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
            if read == 0 || bytes.len() + (read as usize) > 65536 {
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
        assert_eq!(DEFAULT_UPDATE_FEED_URL, None);
        assert_eq!(
            check_for_updates_blocking(None, "1.0.0-prerelease.2"),
            UpdateCheckOutcome::NotConfigured
        );

        let listener = TcpListener::bind("127.0.0.1:0").expect("bind local feed");
        let port = listener.local_addr().unwrap().port();
        let handle = std::thread::spawn(move || {
            for body in [
                r#"{"version":"1.0.0-rc3","url":"https://kitbw.example/rc3"}"#,
                r#"{"version":"1.0.0-rc4","url":"https://kitbw.example/rc4","notes":"RC4"}"#,
                r#"{"version":"1.0.0","url":"https://kitbw.example/1.0.0","notes":"Stable"}"#,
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
}
