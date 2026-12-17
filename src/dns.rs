use std::collections::HashMap;
use std::ffi::c_void;
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use crate::settings::DnsMode;

pub const CLOUDFLARE_DOH_URL: &str = "https://cloudflare-dns.com/dns-query";
pub const MAX_ACTIVE_SOCKS5_CONNS: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DnsRuntimeStatus {
    System,
    Enabling,
    Active,
    Failed { host: String, reason: String },
}

#[derive(Debug, Clone)]
struct CachedDnsEntry {
    ips: Vec<IpAddr>,
    expires_at: Instant,
}

#[derive(Debug, Default)]
pub struct DnsSharedState {
    cache: HashMap<String, CachedDnsEntry>,
    pub verified_browsing_doh: bool,
    pub last_error: Option<(String, String)>,
    pub resolved_count: u64,
}

pub struct DnsManager {
    pub mode: DnsMode,
    pub status: DnsRuntimeStatus,
    pub shared: Arc<Mutex<DnsSharedState>>,
    stop_flag: Option<Arc<AtomicBool>>,
    listen_port: Option<u16>,
    notify_hwnd: isize,
    notify_msg: u32,
}

impl DnsManager {
    pub fn new(mode: DnsMode, notify_hwnd: HWND, notify_msg: u32) -> Self {
        let status = match mode {
            DnsMode::System => DnsRuntimeStatus::System,
            DnsMode::Cloudflare => DnsRuntimeStatus::Enabling,
        };
        Self {
            mode,
            status,
            shared: Arc::new(Mutex::new(DnsSharedState::default())),
            stop_flag: None,
            listen_port: None,
            notify_hwnd: notify_hwnd.0 as isize,
            notify_msg,
        }
    }

    pub fn set_notify_hwnd(&mut self, hwnd: HWND) {
        self.notify_hwnd = hwnd.0 as isize;
    }

    pub fn ensure_started_if_cloudflare(&mut self) -> Result<Option<u16>, String> {
        if self.mode != DnsMode::Cloudflare {
            self.stop_forwarder();
            self.status = DnsRuntimeStatus::System;
            return Ok(None);
        }
        if let Some(port) = self.listen_port {
            return Ok(Some(port));
        }
        let listener = TcpListener::bind("127.0.0.1:0")
            .map_err(|e| format!("Failed to start local Secure DNS forwarder: {e}"))?;
        let port = listener
            .local_addr()
            .map_err(|e| format!("Failed to read local Secure DNS port: {e}"))?
            .port();
        let _ = listener.set_nonblocking(true);

        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);
        let active_conns = Arc::new(AtomicUsize::new(0));
        let shared = Arc::clone(&self.shared);
        let hwnd_raw = self.notify_hwnd;
        let msg_id = self.notify_msg;

        std::thread::spawn(move || {
            while !stop_bg.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        if active_conns.load(Ordering::Relaxed) >= MAX_ACTIVE_SOCKS5_CONNS {
                            let _ = stream.write_all(&[0x05, 0x01, 0x00, 0x01, 0, 0, 0, 0, 0, 0]);
                            let _ = stream.shutdown(Shutdown::Both);
                            continue;
                        }
                        let _ = stream.set_nonblocking(false);
                        let sh = Arc::clone(&shared);
                        let st = Arc::clone(&stop_bg);
                        let ac = Arc::clone(&active_conns);
                        ac.fetch_add(1, Ordering::Relaxed);
                        std::thread::spawn(move || {
                            struct ConnGuard(Arc<AtomicUsize>);
                            impl Drop for ConnGuard {
                                fn drop(&mut self) {
                                    self.0.fetch_sub(1, Ordering::Relaxed);
                                }
                            }
                            let _guard = ConnGuard(ac);
                            handle_socks5_client(stream, sh, st, hwnd_raw, msg_id);
                        });
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(15));
                    }
                    Err(_) => break,
                }
            }
        });

        self.stop_flag = Some(stop);
        self.listen_port = Some(port);
        Ok(Some(port))
    }

    pub fn stop_forwarder(&mut self) {
        if let Some(flag) = self.stop_flag.take() {
            flag.store(true, Ordering::Relaxed);
        }
        if let Some(port) = self.listen_port.take() {
            let _ = TcpStream::connect_timeout(
                &SocketAddr::from(([127, 0, 0, 1], port)),
                Duration::from_millis(50),
            );
        }
    }

    pub fn set_mode(&mut self, mode: DnsMode) {
        self.mode = mode;
        if let Ok(mut g) = self.shared.lock() {
            g.cache.clear();
            g.last_error = None;
            g.verified_browsing_doh = false;
        }
        match mode {
            DnsMode::System => {
                self.stop_forwarder();
                self.status = DnsRuntimeStatus::System;
            }
            DnsMode::Cloudflare => {
                self.status = DnsRuntimeStatus::Enabling;
                if let Err(err) = self.ensure_started_if_cloudflare() {
                    self.status = DnsRuntimeStatus::Failed {
                        host: "localhost".to_string(),
                        reason: err,
                    };
                }
            }
        }
    }

    pub fn clear_error_and_cache_for_retry(&mut self) {
        if let Ok(mut g) = self.shared.lock() {
            g.cache.clear();
            g.last_error = None;
        }
        if self.mode == DnsMode::Cloudflare {
            self.status = DnsRuntimeStatus::Enabling;
            let _ = self.ensure_started_if_cloudflare();
        }
    }

    pub fn sync_from_shared(&mut self) {
        if self.mode != DnsMode::Cloudflare {
            self.status = DnsRuntimeStatus::System;
            return;
        }
        if let Ok(g) = self.shared.lock() {
            if let Some((host, reason)) = &g.last_error {
                self.status = DnsRuntimeStatus::Failed {
                    host: host.clone(),
                    reason: reason.clone(),
                };
            } else if g.verified_browsing_doh {
                self.status = DnsRuntimeStatus::Active;
            } else {
                self.status = DnsRuntimeStatus::Enabling;
            }
        }
    }

    pub fn additional_browser_arguments(&mut self) -> Option<String> {
        if self.mode != DnsMode::Cloudflare {
            return None;
        }
        let port = self.ensure_started_if_cloudflare().ok().flatten()?;
        Some(format!(
            "--proxy-server=socks5://127.0.0.1:{port} --host-resolver-rules=\"MAP * ~NOTFOUND , EXCLUDE 127.0.0.1\" --webrtc-ip-handling-policy=disable_non_proxied_udp --force-webrtc-ip-handling-policy"
        ))
    }

    pub fn status_title(&self) -> &'static str {
        match &self.status {
            DnsRuntimeStatus::System => "System DNS",
            DnsRuntimeStatus::Enabling => "Cloudflare (1.1.1.1)",
            DnsRuntimeStatus::Active => "Cloudflare (1.1.1.1) · Active",
            DnsRuntimeStatus::Failed { .. } => "Secure DNS lookup failed",
        }
    }

    pub fn status_detail(&self) -> String {
        match &self.status {
            DnsRuntimeStatus::System => "Using Windows default DNS resolver".to_string(),
            DnsRuntimeStatus::Enabling => {
                "Ready · waiting for first browsing lookup via Cloudflare DoH".to_string()
            }
            DnsRuntimeStatus::Active => {
                "Browsing lookups verified via https://cloudflare-dns.com/dns-query".to_string()
            }
            DnsRuntimeStatus::Failed { host, reason } => {
                format!("Lookup failed for {host}: {reason}")
            }
        }
    }
}

impl Drop for DnsManager {
    fn drop(&mut self) {
        self.stop_forwarder();
    }
}

pub fn effective_doh_url() -> String {
    if let Ok(val) = std::env::var("KITBW_DOH_URL") {
        let trimmed = val.trim();
        let lower = trimmed.to_ascii_lowercase();
        if lower.starts_with("https://")
            || lower.starts_with("http://127.0.0.1:")
            || lower.starts_with("http://localhost:")
        {
            return trimmed.to_string();
        }
    }
    CLOUDFLARE_DOH_URL.to_string()
}

fn post_status_changed(hwnd_raw: isize, msg_id: u32) {
    if hwnd_raw == 0 || msg_id == 0 {
        return;
    }
    let hwnd = HWND(hwnd_raw as *mut c_void);
    unsafe {
        let _ = PostMessageW(Some(hwnd), msg_id, WPARAM(0), LPARAM(0));
    }
}

fn handle_socks5_client(
    mut client: TcpStream,
    shared: Arc<Mutex<DnsSharedState>>,
    stop_flag: Arc<AtomicBool>,
    hwnd_raw: isize,
    msg_id: u32,
) {
    let _ = client.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = client.set_write_timeout(Some(Duration::from_secs(10)));

    // 1. SOCKS5 greeting
    let mut hdr = [0u8; 2];
    if client.read_exact(&mut hdr).is_err() || hdr[0] != 0x05 {
        return;
    }
    let nmethods = hdr[1] as usize;
    let mut methods = vec![0u8; nmethods];
    if nmethods > 0 && client.read_exact(&mut methods).is_err() {
        return;
    }
    if client.write_all(&[0x05, 0x00]).is_err() {
        return;
    }

    // 2. SOCKS5 CONNECT request
    let mut req = [0u8; 4];
    if client.read_exact(&mut req).is_err() || req[0] != 0x05 || req[1] != 0x01 {
        let _ = client.write_all(&[0x05, 0x07, 0x00, 0x01, 0, 0, 0, 0, 0, 0]);
        return;
    }
    let target_addrs: Vec<SocketAddr> = match req[3] {
        0x01 => {
            let mut ip4 = [0u8; 4];
            let mut port_b = [0u8; 2];
            if client.read_exact(&mut ip4).is_err() || client.read_exact(&mut port_b).is_err() {
                return;
            }
            let port = u16::from_be_bytes(port_b);
            vec![SocketAddr::new(IpAddr::V4(Ipv4Addr::from(ip4)), port)]
        }
        0x04 => {
            let mut ip6 = [0u8; 16];
            let mut port_b = [0u8; 2];
            if client.read_exact(&mut ip6).is_err() || client.read_exact(&mut port_b).is_err() {
                return;
            }
            let port = u16::from_be_bytes(port_b);
            vec![SocketAddr::new(IpAddr::V6(Ipv6Addr::from(ip6)), port)]
        }
        0x03 => {
            let mut len_b = [0u8; 1];
            if client.read_exact(&mut len_b).is_err() {
                return;
            }
            let mut host_b = vec![0u8; len_b[0] as usize];
            let mut port_b = [0u8; 2];
            if client.read_exact(&mut host_b).is_err() || client.read_exact(&mut port_b).is_err() {
                return;
            }
            let port = u16::from_be_bytes(port_b);
            let host = String::from_utf8_lossy(&host_b).trim().to_string();
            if host.eq_ignore_ascii_case("localhost") {
                vec![SocketAddr::from(([127, 0, 0, 1], port))]
            } else if let Ok(ip) = host.parse::<IpAddr>() {
                vec![SocketAddr::new(ip, port)]
            } else {
                match resolve_host_with_cache(&host, &shared) {
                    Ok(ips) => {
                        if let Ok(mut g) = shared.lock() {
                            g.verified_browsing_doh = true;
                            g.last_error = None;
                            g.resolved_count = g.resolved_count.saturating_add(1);
                        }
                        post_status_changed(hwnd_raw, msg_id);
                        ips.into_iter()
                            .map(|ip| SocketAddr::new(ip, port))
                            .collect()
                    }
                    Err(reason) => {
                        if let Ok(mut g) = shared.lock() {
                            g.last_error = Some((host, reason));
                        }
                        post_status_changed(hwnd_raw, msg_id);
                        let _ = client.write_all(&[0x05, 0x04, 0x00, 0x01, 0, 0, 0, 0, 0, 0]);
                        return;
                    }
                }
            }
        }
        _ => {
            let _ = client.write_all(&[0x05, 0x08, 0x00, 0x01, 0, 0, 0, 0, 0, 0]);
            return;
        }
    };

    // 3. Direct TCP connection to destination IP (end-to-end TLS preserved in WebView2)
    let mut remote_opt = None;
    for addr in target_addrs {
        if let Ok(stream) = TcpStream::connect_timeout(&addr, Duration::from_secs(6)) {
            remote_opt = Some(stream);
            break;
        }
    }
    let Some(remote) = remote_opt else {
        let _ = client.write_all(&[0x05, 0x04, 0x00, 0x01, 0, 0, 0, 0, 0, 0]);
        return;
    };

    if client
        .write_all(&[0x05, 0x00, 0x00, 0x01, 0, 0, 0, 0, 0, 0])
        .is_err()
    {
        return;
    }

    let _ = client.set_read_timeout(Some(Duration::from_secs(60)));
    let _ = client.set_write_timeout(Some(Duration::from_secs(15)));
    let _ = remote.set_read_timeout(Some(Duration::from_secs(60)));
    let _ = remote.set_write_timeout(Some(Duration::from_secs(15)));

    let Ok(mut c_read) = client.try_clone() else {
        return;
    };
    let Ok(mut r_write) = remote.try_clone() else {
        return;
    };
    let mut r_read = remote;
    let mut c_write = client;

    let stop_u = Arc::clone(&stop_flag);
    let up = std::thread::spawn(move || {
        let mut buf = [0u8; 16384];
        while !stop_u.load(Ordering::Relaxed) {
            match c_read.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if r_write.write_all(&buf[..n]).is_err() {
                        break;
                    }
                }
            }
        }
        let _ = r_write.shutdown(Shutdown::Both);
    });

    let mut buf = [0u8; 16384];
    while !stop_flag.load(Ordering::Relaxed) {
        match r_read.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                if c_write.write_all(&buf[..n]).is_err() {
                    break;
                }
            }
        }
    }
    let _ = c_write.shutdown(Shutdown::Both);
    let _ = up.join();
}

fn resolve_host_with_cache(
    host: &str,
    shared: &Arc<Mutex<DnsSharedState>>,
) -> Result<Vec<IpAddr>, String> {
    let key = host.to_ascii_lowercase();
    let now = Instant::now();
    if let Ok(g) = shared.lock()
        && let Some(entry) = g.cache.get(&key)
        && entry.expires_at > now
    {
        return Ok(entry.ips.clone());
    }

    let doh_url = effective_doh_url();
    let mut ips = Vec::new();
    let mut last_err = None;

    match resolve_via_doh_winhttp(&doh_url, &key, 1) {
        Ok(v4) => ips.extend(v4),
        Err(e) => last_err = Some(e),
    }
    if ips.is_empty() {
        match resolve_via_doh_winhttp(&doh_url, &key, 28) {
            Ok(v6) => ips.extend(v6),
            Err(e) => {
                if last_err.is_none() {
                    last_err = Some(e);
                }
            }
        }
    }
    if ips.is_empty() {
        return Err(last_err.unwrap_or_else(|| "No DNS records returned by Cloudflare DoH.".into()));
    }

    if let Ok(mut g) = shared.lock() {
        if g.cache.len() >= 256 {
            g.cache.clear();
        }
        g.cache.insert(
            key,
            CachedDnsEntry {
                ips: ips.clone(),
                expires_at: Instant::now() + Duration::from_secs(60),
            },
        );
    }
    Ok(ips)
}

pub fn encode_dns_query(host: &str, qtype: u16, txid: u16) -> Result<Vec<u8>, String> {
    let clean = host.trim().trim_end_matches('.');
    if clean.is_empty() || clean.len() > 253 {
        return Err("Invalid hostname.".to_string());
    }
    let mut out = Vec::with_capacity(clean.len() + 18);
    out.extend_from_slice(&txid.to_be_bytes());
    out.extend_from_slice(&0x0100u16.to_be_bytes()); // RD=1
    out.extend_from_slice(&1u16.to_be_bytes()); // QDCOUNT=1
    out.extend_from_slice(&0u16.to_be_bytes()); // ANCOUNT=0
    out.extend_from_slice(&0u16.to_be_bytes()); // NSCOUNT=0
    out.extend_from_slice(&0u16.to_be_bytes()); // ARCOUNT=0
    for label in clean.split('.') {
        let lb = label.as_bytes();
        if lb.is_empty() || lb.len() > 63 {
            return Err("Invalid DNS label.".to_string());
        }
        out.push(lb.len() as u8);
        out.extend_from_slice(lb);
    }
    out.push(0);
    out.extend_from_slice(&qtype.to_be_bytes());
    out.extend_from_slice(&1u16.to_be_bytes()); // IN
    Ok(out)
}

fn skip_dns_name(buf: &[u8], mut pos: usize) -> Result<usize, String> {
    let mut steps = 0usize;
    while pos < buf.len() && steps < 128 {
        steps += 1;
        let b = buf[pos];
        if b == 0 {
            return Ok(pos + 1);
        }
        if (b & 0xC0) == 0xC0 {
            if pos + 1 >= buf.len() {
                return Err("Truncated DNS compression pointer.".to_string());
            }
            return Ok(pos + 2);
        }
        if (b & 0xC0) != 0 {
            return Err("Unsupported DNS label flag.".to_string());
        }
        pos += 1 + (b as usize);
    }
    Err("Malformed DNS name.".to_string())
}

pub fn parse_dns_response(buf: &[u8], expected_txid: u16) -> Result<Vec<IpAddr>, String> {
    if buf.len() < 12 {
        return Err("Truncated DNS response header.".to_string());
    }
    let txid = u16::from_be_bytes([buf[0], buf[1]]);
    if txid != expected_txid {
        return Err("DNS transaction ID mismatch.".to_string());
    }
    let flags = u16::from_be_bytes([buf[2], buf[3]]);
    let rcode = flags & 0x000F;
    if rcode == 3 {
        return Err("Domain not found (NXDOMAIN).".to_string());
    }
    if rcode != 0 {
        return Err(format!("DoH resolver error (RCODE {rcode})."));
    }
    let qdcount = u16::from_be_bytes([buf[4], buf[5]]) as usize;
    let ancount = u16::from_be_bytes([buf[6], buf[7]]) as usize;

    let mut pos = 12usize;
    for _ in 0..qdcount {
        pos = skip_dns_name(buf, pos)?;
        if pos + 4 > buf.len() {
            return Err("Truncated DNS question.".to_string());
        }
        pos += 4;
    }

    let mut ips = Vec::new();
    for _ in 0..ancount {
        pos = skip_dns_name(buf, pos)?;
        if pos + 10 > buf.len() {
            return Err("Truncated DNS answer.".to_string());
        }
        let rtype = u16::from_be_bytes([buf[pos], buf[pos + 1]]);
        let rclass = u16::from_be_bytes([buf[pos + 2], buf[pos + 3]]);
        let rdlen = u16::from_be_bytes([buf[pos + 8], buf[pos + 9]]) as usize;
        pos += 10;
        if pos + rdlen > buf.len() {
            return Err("Truncated DNS RDATA.".to_string());
        }
        if rclass == 1 {
            if rtype == 1 && rdlen == 4 {
                ips.push(IpAddr::V4(Ipv4Addr::new(
                    buf[pos],
                    buf[pos + 1],
                    buf[pos + 2],
                    buf[pos + 3],
                )));
            } else if rtype == 28 && rdlen == 16 {
                let mut oct = [0u8; 16];
                oct.copy_from_slice(&buf[pos..pos + 16]);
                ips.push(IpAddr::V6(Ipv6Addr::from(oct)));
            }
        }
        pos += rdlen;
    }
    Ok(ips)
}

pub fn resolve_via_doh_winhttp(
    doh_url: &str,
    host: &str,
    qtype: u16,
) -> Result<Vec<IpAddr>, String> {
    let txid = ((std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .subsec_nanos()
        ^ (qtype as u32))
        & 0xFFFF) as u16;
    let query = encode_dns_query(host, qtype, txid)?;

    let is_https = doh_url.to_ascii_lowercase().starts_with("https://");
    let without_scheme = doh_url
        .strip_prefix("https://")
        .or_else(|| doh_url.strip_prefix("http://"))
        .ok_or_else(|| "Unsupported DoH URL scheme.".to_string())?;
    let (host_port, path) = match without_scheme.find('/') {
        Some(i) => (&without_scheme[..i], &without_scheme[i..]),
        None => (without_scheme, "/"),
    };
    let (srv_host, srv_port) = match host_port.rsplit_once(':') {
        Some((h, p)) => (
            h,
            p.parse::<u16>().unwrap_or(if is_https { 443 } else { 80 }),
        ),
        None => (host_port, if is_https { 443 } else { 80 }),
    };

    let agent_w = utf16_null("KitBrowser-DoH/1.4");
    let h_session =
        unsafe { WinHttpOpen(agent_w.as_ptr(), 0, std::ptr::null(), std::ptr::null(), 0) };
    if h_session.is_null() {
        return Err("Failed to initialize DoH HTTP session.".to_string());
    }
    struct Guard(*mut c_void);
    impl Drop for Guard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    let _ = WinHttpCloseHandle(self.0);
                }
            }
        }
    }
    let _g_sess = Guard(h_session);
    unsafe {
        let _ = WinHttpSetTimeouts(h_session, 3000, 3000, 4000, 4000);
    }

    let srv_w = utf16_null(srv_host);
    let h_conn = unsafe { WinHttpConnect(h_session, srv_w.as_ptr(), srv_port, 0) };
    if h_conn.is_null() {
        return Err("Failed to connect to DoH resolver.".to_string());
    }
    let _g_conn = Guard(h_conn);

    let verb_w = utf16_null("POST");
    let path_w = utf16_null(path);
    let flags = if is_https { 0x0080_0000 } else { 0 };
    let h_req = unsafe {
        WinHttpOpenRequest(
            h_conn,
            verb_w.as_ptr(),
            path_w.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            flags,
        )
    };
    if h_req.is_null() {
        return Err("Failed to open DoH request.".to_string());
    }
    let _g_req = Guard(h_req);

    let hdrs_w =
        utf16_null("Content-Type: application/dns-message\r\nAccept: application/dns-message\r\n");
    let ok = unsafe {
        WinHttpSendRequest(
            h_req,
            hdrs_w.as_ptr(),
            u32::MAX,
            query.as_ptr().cast(),
            query.len() as u32,
            query.len() as u32,
            0,
        )
    };
    if ok == 0 {
        return Err("DoH request failed (resolver unreachable).".to_string());
    }
    if unsafe { WinHttpReceiveResponse(h_req, std::ptr::null_mut()) } == 0 {
        return Err("DoH resolver did not respond.".to_string());
    }

    let mut status_code: u32 = 0;
    let mut size: u32 = std::mem::size_of::<u32>() as u32;
    if unsafe {
        WinHttpQueryHeaders(
            h_req,
            0x2000_0000 | 19,
            std::ptr::null(),
            (&raw mut status_code).cast(),
            &raw mut size,
            std::ptr::null_mut(),
        )
    } == 0
        || status_code != 200
    {
        return Err(format!("DoH resolver returned HTTP {status_code}."));
    }

    let mut body = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        let mut avail: u32 = 0;
        if unsafe { WinHttpQueryDataAvailable(h_req, &raw mut avail) } == 0 || avail == 0 {
            break;
        }
        let to_read = (avail as usize).min(chunk.len()) as u32;
        let mut read_n: u32 = 0;
        if unsafe { WinHttpReadData(h_req, chunk.as_mut_ptr().cast(), to_read, &raw mut read_n) }
            == 0
            || read_n == 0
        {
            break;
        }
        body.extend_from_slice(&chunk[..read_n as usize]);
        if body.len() > 65536 {
            break;
        }
    }

    parse_dns_response(&body, txid)
}

fn utf16_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[link(name = "winhttp")]
unsafe extern "system" {
    fn WinHttpOpen(
        psz_agent: *const u16,
        dw_access_type: u32,
        psz_proxy: *const u16,
        psz_proxy_bypass: *const u16,
        dw_flags: u32,
    ) -> *mut c_void;
    fn WinHttpConnect(
        h_session: *mut c_void,
        pswz_server_name: *const u16,
        n_server_port: u16,
        dw_reserved: u32,
    ) -> *mut c_void;
    fn WinHttpOpenRequest(
        h_connect: *mut c_void,
        pwsz_verb: *const u16,
        pwsz_object_name: *const u16,
        pwsz_version: *const u16,
        pwsz_referrer: *const u16,
        ppwsz_accept_types: *const *const u16,
        dw_flags: u32,
    ) -> *mut c_void;
    fn WinHttpSetTimeouts(
        h_internet: *mut c_void,
        n_resolve_timeout: i32,
        n_connect_timeout: i32,
        n_send_timeout: i32,
        n_receive_timeout: i32,
    ) -> i32;
    fn WinHttpSendRequest(
        h_request: *mut c_void,
        lpsz_headers: *const u16,
        dw_headers_length: u32,
        lp_optional: *const c_void,
        dw_optional_length: u32,
        dw_total_length: u32,
        dw_context: usize,
    ) -> i32;
    fn WinHttpReceiveResponse(h_request: *mut c_void, lp_reserved: *mut c_void) -> i32;
    fn WinHttpQueryHeaders(
        h_request: *mut c_void,
        dw_info_level: u32,
        pwsz_name: *const u16,
        lp_buffer: *mut c_void,
        lpdw_buffer_length: *mut u32,
        lpdw_index: *mut u32,
    ) -> i32;
    fn WinHttpQueryDataAvailable(
        h_request: *mut c_void,
        lpdw_number_of_bytes_available: *mut u32,
    ) -> i32;
    fn WinHttpReadData(
        h_request: *mut c_void,
        lp_buffer: *mut c_void,
        dw_number_of_bytes_to_read: u32,
        lpdw_number_of_bytes_read: *mut u32,
    ) -> i32;
    fn WinHttpCloseHandle(h_internet: *mut c_void) -> i32;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_and_parse_dns_a_and_nxdomain() {
        let q = encode_dns_query("example.com", 1, 0xABCD).unwrap();
        assert_eq!(&q[0..2], &[0xAB, 0xCD]);

        // Build synthetic DNS response with 1 A record (93.184.216.34)
        let mut resp = q.clone();
        resp[2] = 0x81;
        resp[3] = 0x80; // QR=1, RCODE=0
        resp[6] = 0x00;
        resp[7] = 0x01; // ANCOUNT=1
        resp.extend_from_slice(&[
            0xC0, 0x0C, // Name ptr to offset 12
            0x00, 0x01, // TYPE A
            0x00, 0x01, // CLASS IN
            0x00, 0x00, 0x00, 0x3C, // TTL 60
            0x00, 0x04, // RDLEN 4
            93, 184, 216, 34,
        ]);
        let ips = parse_dns_response(&resp, 0xABCD).unwrap();
        assert_eq!(ips, vec![IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34))]);

        // NXDOMAIN (RCODE=3)
        resp[3] = 0x83;
        assert!(parse_dns_response(&resp, 0xABCD).is_err());
    }

    #[test]
    fn dns_manager_system_mode_starts_zero_listeners_and_args() {
        let mut mgr = DnsManager::new(DnsMode::System, HWND::default(), 0);
        assert_eq!(mgr.status, DnsRuntimeStatus::System);
        assert!(mgr.additional_browser_arguments().is_none());
    }
}
