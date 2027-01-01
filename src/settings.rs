use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use windows::Win32::Storage::FileSystem::{
    MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
};
use windows_core::PCWSTR;

/// Magic header and schema version for the profile-scoped settings file.
pub const SETTINGS_MAGIC: &str = "KITBW_SETTINGS";
pub const SETTINGS_FORMAT_VERSION: u32 = 1;
/// Maximum accepted settings file size on disk (`16 KiB`) to reject oversized/malformed files cleanly.
pub const MAX_SETTINGS_FILE_BYTES: u64 = 16 * 1024;
pub const SETTINGS_FILE_NAME: &str = "kitbw_settings_v1.dat";
pub const SETTINGS_TMP_FILE_NAME: &str = "kitbw_settings_v1.dat.tmp";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SearchEngine {
    DuckDuckGo,
    Google,
    #[default]
    Bing,
}

impl SearchEngine {
    pub fn as_tag(self) -> &'static str {
        match self {
            Self::DuckDuckGo => "duckduckgo",
            Self::Google => "google",
            Self::Bing => "bing",
        }
    }

    pub fn from_tag(tag: &str) -> Option<Self> {
        match tag.trim() {
            "duckduckgo" => Some(Self::DuckDuckGo),
            "google" => Some(Self::Google),
            "bing" => Some(Self::Bing),
            _ => None,
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::DuckDuckGo => "DuckDuckGo",
            Self::Google => "Google",
            Self::Bing => "Bing",
        }
    }

    pub fn query_url_template(self) -> &'static str {
        match self {
            Self::DuckDuckGo => "https://duckduckgo.com/?q=",
            Self::Google => "https://www.google.com/search?q=",
            Self::Bing => "https://www.bing.com/search?q=",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::DuckDuckGo => Self::Google,
            Self::Google => Self::Bing,
            Self::Bing => Self::DuckDuckGo,
        }
    }

    pub fn prev(self) -> Self {
        match self {
            Self::DuckDuckGo => Self::Bing,
            Self::Google => Self::DuckDuckGo,
            Self::Bing => Self::Google,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DnsMode {
    #[default]
    System,
    Cloudflare,
}

impl DnsMode {
    pub fn as_tag(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Cloudflare => "cloudflare",
        }
    }

    pub fn from_tag(tag: &str) -> Option<Self> {
        match tag.trim().to_ascii_lowercase().as_str() {
            "system" | "default" => Some(Self::System),
            "cloudflare" | "1.1.1.1" => Some(Self::Cloudflare),
            _ => None,
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::System => "System DNS",
            Self::Cloudflare => "Cloudflare (1.1.1.1)",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BrowserTheme {
    #[default]
    Graphite,
    Midnight,
    Custom,
}

impl BrowserTheme {
    pub fn as_tag(self) -> &'static str {
        match self {
            Self::Graphite => "graphite",
            Self::Midnight => "midnight",
            Self::Custom => "custom",
        }
    }

    pub fn from_tag(tag: &str) -> Option<Self> {
        match tag.trim() {
            "graphite" => Some(Self::Graphite),
            "midnight" => Some(Self::Midnight),
            "custom" => Some(Self::Custom),
            _ => None,
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Graphite => "Graphite",
            Self::Midnight => "Midnight",
            Self::Custom => "Custom",
        }
    }

    pub fn toggle(self) -> Self {
        match self {
            Self::Graphite => Self::Midnight,
            Self::Midnight => Self::Custom,
            Self::Custom => Self::Graphite,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CustomThemeColors {
    pub bg_base: u32,
    pub bg_surface: u32,
    pub accent: u32,
    pub text_primary: u32,
    pub text_secondary: u32,
}

impl Default for CustomThemeColors {
    fn default() -> Self {
        Self {
            bg_base: 0x16161E,
            bg_surface: 0x222230,
            accent: 0x9B87F5,
            text_primary: 0xF1F1F7,
            text_secondary: 0xA6A6C0,
        }
    }
}

impl CustomThemeColors {
    pub fn to_tag(self) -> String {
        format!(
            "{:06x},{:06x},{:06x},{:06x},{:06x}",
            self.bg_base & 0xFFFFFF,
            self.bg_surface & 0xFFFFFF,
            self.accent & 0xFFFFFF,
            self.text_primary & 0xFFFFFF,
            self.text_secondary & 0xFFFFFF
        )
    }

    pub fn from_tag(raw: &str) -> Option<Self> {
        let parts: Vec<&str> = raw.trim().split(',').collect();
        if parts.len() != 5 {
            return None;
        }
        let parse_hex = |s: &str| u32::from_str_radix(s.trim().trim_start_matches('#'), 16).ok();
        Some(Self {
            bg_base: parse_hex(parts[0])? & 0xFFFFFF,
            bg_surface: parse_hex(parts[1])? & 0xFFFFFF,
            accent: parse_hex(parts[2])? & 0xFFFFFF,
            text_primary: parse_hex(parts[3])? & 0xFFFFFF,
            text_secondary: parse_hex(parts[4])? & 0xFFFFFF,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AnimationMode {
    #[default]
    System,
    On,
    Off,
}

impl AnimationMode {
    pub fn as_tag(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::On => "on",
            Self::Off => "off",
        }
    }

    pub fn from_tag(tag: &str) -> Option<Self> {
        match tag.trim() {
            "system" => Some(Self::System),
            "on" => Some(Self::On),
            "off" => Some(Self::Off),
            _ => None,
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::System => "System",
            Self::On => "On",
            Self::Off => "Off",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::System => Self::On,
            Self::On => Self::Off,
            Self::Off => Self::System,
        }
    }

    pub fn prev(self) -> Self {
        match self {
            Self::System => Self::Off,
            Self::On => Self::System,
            Self::Off => Self::On,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutoParkDelay {
    Immediate,
    FiveMinutes,
    FifteenMinutes,
}

impl AutoParkDelay {
    pub fn as_tag(self) -> &'static str {
        match self {
            Self::Immediate => "immediate",
            Self::FiveMinutes => "5m",
            Self::FifteenMinutes => "15m",
        }
    }

    pub fn from_tag(tag: &str) -> Option<Self> {
        match tag.trim() {
            "immediate" => Some(Self::Immediate),
            "5m" => Some(Self::FiveMinutes),
            "15m" => Some(Self::FifteenMinutes),
            _ => None,
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Immediate => "Immediate",
            Self::FiveMinutes => "5 min",
            Self::FifteenMinutes => "15 min",
        }
    }

    pub fn delay_secs(self) -> Option<u64> {
        match self {
            Self::Immediate => None,
            Self::FiveMinutes => Some(300),
            Self::FifteenMinutes => Some(900),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrowserSettings {
    /// Built-in search engine for both address bar and new-tab search box (Default: `Bing`).
    pub search_engine: SearchEngine,
    /// Whether to offer to restore a saved session at startup (Default: `true`).
    /// When `false`, KitBW starts with a blank tab and hides the startup restore banner without deleting `kitbw_session_v1.dat`.
    pub offer_restore_tabs_at_startup: bool,
    /// Whether to prompt with the native Save As bar when a download starts (Default: `false`, matching Phase 11 auto-save to Windows Downloads).
    pub ask_where_to_save_each_download: bool,
    /// Active browser UI theme (Default: `Graphite`).
    pub theme: BrowserTheme,
    /// Interface animation preference (Default: `System`).
    pub animations: AnimationMode,
    /// Whether the persistent bookmarks bar is visible below the navigation toolbar (Default: `false`).
    pub show_bookmarks_bar: bool,
    /// Opt-in tracker & ad blocking via WebView2 request filtering (Default: `false`).
    pub blocker_enabled: bool,
    /// Host/origin exceptions where tracker & ad blocking is disabled.
    pub blocker_exceptions: Vec<String>,
    /// Automatic background update checks and verified installer downloads (Default: `true`).
    pub auto_update_enabled: bool,
    /// User-configured custom search engines with keyword shortcuts (e.g., `yt`, `wiki`).
    pub custom_engines: Vec<CustomSearchEngine>,
    /// Browser-only Secure DNS mode (Default: `System`).
    pub dns_mode: DnsMode,
    /// Delay before background tabs are parked (Default: `Immediate`).
    pub auto_park_delay: AutoParkDelay,
    /// User-defined custom theme colors when `theme == BrowserTheme::Custom`.
    pub custom_theme_colors: CustomThemeColors,
    /// Optional custom download folder path (empty = Windows Downloads folder).
    pub custom_download_dir: String,
    /// Hostnames whose tabs are kept awake automatically when switching tabs.
    pub never_park_hosts: Vec<String>,
}

pub fn extract_host_lower(url: &str) -> Option<String> {
    let trimmed = url.trim();
    let after_scheme = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .or_else(|| trimmed.strip_prefix("HTTPS://"))
        .or_else(|| trimmed.strip_prefix("HTTP://"))?;
    let host_port = after_scheme.split(['/', '?', '#']).next()?;
    let host_no_auth = host_port.rsplit('@').next()?;
    let host = if host_no_auth.starts_with('[') {
        host_no_auth.split(']').next()?.trim_start_matches('[')
    } else {
        host_no_auth.split(':').next()?
    };
    let clean = host.trim().to_ascii_lowercase();
    if clean.is_empty() { None } else { Some(clean) }
}

impl BrowserSettings {
    pub fn is_host_never_parked(&self, url: &str) -> bool {
        let Some(host) = extract_host_lower(url) else {
            return false;
        };
        self.never_park_hosts.iter().any(|entry| {
            let e = entry.trim().to_ascii_lowercase();
            !e.is_empty() && (host == e || host.ends_with(&format!(".{e}")))
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomSearchEngine {
    pub name: String,
    pub keyword: String,
    pub url_template: String,
}

pub const MAX_CUSTOM_SEARCH_ENGINES: usize = 32;

pub fn validate_custom_search_engine(
    name: &str,
    keyword: &str,
    url_template: &str,
) -> Result<CustomSearchEngine, String> {
    let clean_name = name.trim();
    if clean_name.is_empty() || clean_name.len() > 64 {
        return Err("Name must be 1–64 characters.".to_string());
    }
    if clean_name.chars().any(char::is_control) {
        return Err("Name cannot contain control characters.".to_string());
    }

    let clean_kw = keyword.trim().to_ascii_lowercase();
    if clean_kw.is_empty() || clean_kw.len() > 24 {
        return Err("Shortcut must be 1–24 characters.".to_string());
    }
    if !clean_kw
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err("Shortcut may only use letters, digits, '-' or '_'.".to_string());
    }

    let clean_tpl = url_template.trim();
    let lower_tpl = clean_tpl.to_ascii_lowercase();
    if !(lower_tpl.starts_with("https://") || lower_tpl.starts_with("http://")) {
        return Err("URL template must start with https:// or http://.".to_string());
    }
    if !clean_tpl.contains("{query}") && !clean_tpl.contains("%s") {
        return Err("URL template must include {query} or %s.".to_string());
    }
    if clean_tpl.len() > 512
        || clean_tpl
            .chars()
            .any(|c| c.is_whitespace() || c.is_control())
    {
        return Err("URL template cannot contain spaces or control characters.".to_string());
    }

    Ok(CustomSearchEngine {
        name: clean_name.to_string(),
        keyword: clean_kw,
        url_template: clean_tpl.to_string(),
    })
}

fn encode_custom_engine_field(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '%' => out.push_str("%25"),
            '|' => out.push_str("%7C"),
            ';' => out.push_str("%3B"),
            '\t' | '\r' | '\n' => out.push(' '),
            _ => out.push(ch),
        }
    }
    out
}

fn decode_custom_engine_field(s: &str) -> String {
    s.replace("%3B", ";")
        .replace("%7C", "|")
        .replace("%25", "%")
}

impl Default for BrowserSettings {
    fn default() -> Self {
        Self {
            search_engine: SearchEngine::Bing,
            offer_restore_tabs_at_startup: true,
            ask_where_to_save_each_download: false,
            theme: BrowserTheme::Graphite,
            animations: AnimationMode::System,
            show_bookmarks_bar: false,
            blocker_enabled: false,
            blocker_exceptions: Vec::new(),
            auto_update_enabled: true,
            custom_engines: Vec::new(),
            dns_mode: DnsMode::System,
            auto_park_delay: AutoParkDelay::FifteenMinutes,
            custom_theme_colors: CustomThemeColors::default(),
            custom_download_dir: String::new(),
            never_park_hosts: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingsLoadOutcome {
    /// No settings file exists in the profile yet; defaults are active.
    NoSettingsFile,
    /// Loaded valid persisted settings from `<profile_dir>\kitbw_settings_v1.dat`.
    Loaded(BrowserSettings),
    /// File was malformed, oversized, corrupted, or had an unsupported version/value; defaults are used cleanly.
    InvalidOrIncompatible { reason: String },
}

pub fn settings_file_path(profile_dir: &Path) -> PathBuf {
    profile_dir.join(SETTINGS_FILE_NAME)
}

pub fn settings_tmp_file_path(profile_dir: &Path) -> PathBuf {
    profile_dir.join(SETTINGS_TMP_FILE_NAME)
}

/// Serializes `BrowserSettings` into the versioned line-based UTF-8 format with an FNV-1a 64-bit integrity footer.
pub fn serialize_settings(settings: &BrowserSettings) -> String {
    let mut body = String::with_capacity(192);
    body.push_str(&format!("{SETTINGS_MAGIC}\t{SETTINGS_FORMAT_VERSION}\n"));
    body.push_str(&format!(
        "PREF\tsearch_engine\t{}\n",
        settings.search_engine.as_tag()
    ));
    body.push_str(&format!(
        "PREF\toffer_restore_tabs_at_startup\t{}\n",
        if settings.offer_restore_tabs_at_startup {
            1
        } else {
            0
        }
    ));
    body.push_str(&format!(
        "PREF\task_where_to_save_each_download\t{}\n",
        if settings.ask_where_to_save_each_download {
            1
        } else {
            0
        }
    ));
    body.push_str(&format!("PREF\ttheme\t{}\n", settings.theme.as_tag()));
    body.push_str(&format!(
        "PREF\tanimations\t{}\n",
        settings.animations.as_tag()
    ));
    body.push_str(&format!(
        "PREF\tauto_park_delay\t{}\n",
        settings.auto_park_delay.as_tag()
    ));
    body.push_str(&format!(
        "PREF\tcustom_theme_colors\t{}\n",
        settings.custom_theme_colors.to_tag()
    ));
    if !settings.custom_download_dir.trim().is_empty() {
        let clean_dl: String = settings
            .custom_download_dir
            .trim()
            .chars()
            .filter(|c| !c.is_control())
            .collect();
        if !clean_dl.is_empty() {
            body.push_str(&format!("PREF\tcustom_download_dir\t{clean_dl}\n"));
        }
    }
    body.push_str(&format!(
        "PREF\tshow_bookmarks_bar\t{}\n",
        if settings.show_bookmarks_bar { 1 } else { 0 }
    ));
    body.push_str(&format!(
        "PREF\tblocker_enabled\t{}\n",
        if settings.blocker_enabled { 1 } else { 0 }
    ));
    if !settings.blocker_exceptions.is_empty() {
        let joined = settings
            .blocker_exceptions
            .iter()
            .take(128)
            .map(|s| s.trim())
            .filter(|s| {
                !s.is_empty() && !s.contains('\n') && !s.contains('\r') && !s.contains('\t')
            })
            .collect::<Vec<_>>()
            .join(",");
        if !joined.is_empty() {
            body.push_str(&format!("PREF\tblocker_exceptions\t{joined}\n"));
        }
    }
    if !settings.never_park_hosts.is_empty() {
        let joined = settings
            .never_park_hosts
            .iter()
            .take(128)
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| {
                !s.is_empty() && !s.contains('\n') && !s.contains('\r') && !s.contains('\t')
            })
            .collect::<Vec<_>>()
            .join(",");
        if !joined.is_empty() {
            body.push_str(&format!("PREF\tnever_park_hosts\t{joined}\n"));
        }
    }
    body.push_str(&format!(
        "PREF\tauto_update_enabled\t{}\n",
        if settings.auto_update_enabled { 1 } else { 0 }
    ));
    body.push_str(&format!("PREF\tdns_mode\t{}\n", settings.dns_mode.as_tag()));
    if !settings.custom_engines.is_empty() {
        let joined = settings
            .custom_engines
            .iter()
            .take(MAX_CUSTOM_SEARCH_ENGINES)
            .map(|e| {
                format!(
                    "{}|{}|{}",
                    encode_custom_engine_field(&e.name),
                    encode_custom_engine_field(&e.keyword),
                    encode_custom_engine_field(&e.url_template)
                )
            })
            .collect::<Vec<_>>()
            .join(";");
        if !joined.is_empty() {
            body.push_str(&format!("PREF\tcustom_engines\t{joined}\n"));
        }
    }
    let checksum = fnv1a_64(body.as_bytes());
    body.push_str(&format!("END\t{checksum:016X}\n"));
    body
}

/// Atomically writes `settings` to `<profile_dir>\kitbw_settings_v1.dat` via `kitbw_settings_v1.dat.tmp`,
/// flushing to disk before calling `MoveFileExW(..., MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH)`.
pub fn save_settings_atomic(profile_dir: &Path, settings: &BrowserSettings) -> Result<(), String> {
    let final_path = settings_file_path(profile_dir);
    let tmp_path = settings_tmp_file_path(profile_dir);

    let serialized = serialize_settings(settings);
    if serialized.len() as u64 > MAX_SETTINGS_FILE_BYTES {
        return Err(format!(
            "Serialized settings size ({} bytes) exceeds maximum allowed ({MAX_SETTINGS_FILE_BYTES} bytes)",
            serialized.len()
        ));
    }

    {
        let mut tmp_file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(&tmp_path)
            .map_err(|e| {
                format!(
                    "Failed to open temporary settings file '{}': {e}",
                    tmp_path.display()
                )
            })?;
        tmp_file
            .write_all(serialized.as_bytes())
            .map_err(|e| format!("Failed to write temporary settings file: {e}"))?;
        tmp_file
            .sync_all()
            .map_err(|e| format!("Failed to flush temporary settings file: {e}"))?;
    }

    atomic_replace_file(&tmp_path, &final_path)
}

fn atomic_replace_file(src_tmp: &Path, dst_final: &Path) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    let mut src_wide: Vec<u16> = src_tmp.as_os_str().encode_wide().collect();
    src_wide.push(0);
    let mut dst_wide: Vec<u16> = dst_final.as_os_str().encode_wide().collect();
    dst_wide.push(0);

    unsafe {
        MoveFileExW(
            PCWSTR(src_wide.as_ptr()),
            PCWSTR(dst_wide.as_ptr()),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
        .map_err(|e| {
            format!(
                "MoveFileExW atomic replacement failed ('{}' -> '{}'): {e}",
                src_tmp.display(),
                dst_final.display()
            )
        })
    }
}

/// Loads and validates `<profile_dir>\kitbw_settings_v1.dat`.
/// - Cleans up any leftover `.tmp` file from an interrupted update while keeping the last committed file intact.
/// - Rejects oversized (`> 16 KiB`), corrupted, or incompatible files cleanly without preventing the browser from opening.
pub fn load_settings_from_disk(profile_dir: &Path) -> SettingsLoadOutcome {
    let tmp_path = settings_tmp_file_path(profile_dir);
    if tmp_path.exists()
        && let Ok(meta) = fs::metadata(&tmp_path)
        && meta.is_file()
    {
        let _ = fs::remove_file(&tmp_path);
    }

    let final_path = settings_file_path(profile_dir);
    let meta = match fs::metadata(&final_path) {
        Ok(m) => m,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return SettingsLoadOutcome::NoSettingsFile;
        }
        Err(err) => {
            return SettingsLoadOutcome::InvalidOrIncompatible {
                reason: format!("metadata_error: {err}"),
            };
        }
    };

    if !meta.is_file() {
        return SettingsLoadOutcome::InvalidOrIncompatible {
            reason: "settings_path_not_a_regular_file".to_string(),
        };
    }

    if meta.len() > MAX_SETTINGS_FILE_BYTES {
        return SettingsLoadOutcome::InvalidOrIncompatible {
            reason: format!(
                "oversized_settings_file ({} bytes > {MAX_SETTINGS_FILE_BYTES} max)",
                meta.len()
            ),
        };
    }

    let mut file = match File::open(&final_path) {
        Ok(f) => f,
        Err(err) => {
            return SettingsLoadOutcome::InvalidOrIncompatible {
                reason: format!("open_error: {err}"),
            };
        }
    };

    let mut raw_bytes = Vec::with_capacity(meta.len() as usize);
    if let Err(err) = file.read_to_end(&mut raw_bytes) {
        return SettingsLoadOutcome::InvalidOrIncompatible {
            reason: format!("read_error: {err}"),
        };
    }

    let content = match String::from_utf8(raw_bytes) {
        Ok(s) => s,
        Err(_) => {
            return SettingsLoadOutcome::InvalidOrIncompatible {
                reason: "invalid_utf8_encoding".to_string(),
            };
        }
    };

    parse_settings_str(&content)
}

pub fn parse_settings_str(content: &str) -> SettingsLoadOutcome {
    if content.len() as u64 > MAX_SETTINGS_FILE_BYTES {
        return SettingsLoadOutcome::InvalidOrIncompatible {
            reason: format!(
                "oversized_settings_payload ({} bytes > {MAX_SETTINGS_FILE_BYTES} max)",
                content.len()
            ),
        };
    }

    let Some(end_pos) = content.rfind("END\t") else {
        return SettingsLoadOutcome::InvalidOrIncompatible {
            reason: "missing_end_checksum_record".to_string(),
        };
    };

    let body_part = &content[..end_pos];
    let end_line = content[end_pos..].trim();
    let Some(hex_checksum) = end_line.strip_prefix("END\t") else {
        return SettingsLoadOutcome::InvalidOrIncompatible {
            reason: "malformed_end_record".to_string(),
        };
    };

    let expected_sum = match u64::from_str_radix(hex_checksum.trim(), 16) {
        Ok(v) => v,
        Err(_) => {
            return SettingsLoadOutcome::InvalidOrIncompatible {
                reason: "invalid_checksum_hex".to_string(),
            };
        }
    };

    let actual_sum = fnv1a_64(body_part.as_bytes());
    if actual_sum != expected_sum {
        return SettingsLoadOutcome::InvalidOrIncompatible {
            reason: format!(
                "checksum_mismatch (expected {expected_sum:016X}, actual {actual_sum:016X})"
            ),
        };
    }

    let mut lines = body_part.lines();
    let Some(header_line) = lines.next() else {
        return SettingsLoadOutcome::InvalidOrIncompatible {
            reason: "empty_settings_file".to_string(),
        };
    };

    let Some((magic, ver_str)) = header_line.split_once('\t') else {
        return SettingsLoadOutcome::InvalidOrIncompatible {
            reason: "malformed_magic_header".to_string(),
        };
    };

    if magic != SETTINGS_MAGIC {
        return SettingsLoadOutcome::InvalidOrIncompatible {
            reason: format!("unrecognized_magic_header '{magic}'"),
        };
    }

    let version = match ver_str.trim().parse::<u32>() {
        Ok(v) => v,
        Err(_) => {
            return SettingsLoadOutcome::InvalidOrIncompatible {
                reason: format!("invalid_version_number '{ver_str}'"),
            };
        }
    };

    if version != SETTINGS_FORMAT_VERSION {
        return SettingsLoadOutcome::InvalidOrIncompatible {
            reason: format!(
                "incompatible_settings_version (found v{version}, supported v{SETTINGS_FORMAT_VERSION})"
            ),
        };
    }

    let mut parsed = BrowserSettings::default();
    let mut saw_any_pref = false;

    for line in lines {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut parts = trimmed.splitn(3, '\t');
        let tag = parts.next().unwrap_or("");
        if tag != "PREF" {
            return SettingsLoadOutcome::InvalidOrIncompatible {
                reason: format!("unrecognized_record_tag '{tag}'"),
            };
        }
        let Some(key) = parts.next() else {
            return SettingsLoadOutcome::InvalidOrIncompatible {
                reason: "missing_pref_key".to_string(),
            };
        };
        let Some(val) = parts.next() else {
            return SettingsLoadOutcome::InvalidOrIncompatible {
                reason: format!("missing_pref_value_for '{key}'"),
            };
        };

        match key.trim() {
            "search_engine" => {
                let Some(engine) = SearchEngine::from_tag(val) else {
                    return SettingsLoadOutcome::InvalidOrIncompatible {
                        reason: format!("unsupported_search_engine '{val}'"),
                    };
                };
                parsed.search_engine = engine;
                saw_any_pref = true;
            }
            "offer_restore_tabs_at_startup" => {
                let Some(flag) = parse_bool_flag(val) else {
                    return SettingsLoadOutcome::InvalidOrIncompatible {
                        reason: format!("invalid_bool_for_offer_restore_tabs_at_startup '{val}'"),
                    };
                };
                parsed.offer_restore_tabs_at_startup = flag;
                saw_any_pref = true;
            }
            "ask_where_to_save_each_download" => {
                let Some(flag) = parse_bool_flag(val) else {
                    return SettingsLoadOutcome::InvalidOrIncompatible {
                        reason: format!("invalid_bool_for_ask_where_to_save_each_download '{val}'"),
                    };
                };
                parsed.ask_where_to_save_each_download = flag;
                saw_any_pref = true;
            }
            "theme" => {
                let Some(theme) = BrowserTheme::from_tag(val) else {
                    return SettingsLoadOutcome::InvalidOrIncompatible {
                        reason: format!("unsupported_theme '{val}'"),
                    };
                };
                parsed.theme = theme;
                saw_any_pref = true;
            }
            "animations" => {
                let Some(mode) = AnimationMode::from_tag(val) else {
                    return SettingsLoadOutcome::InvalidOrIncompatible {
                        reason: format!("unsupported_animation_mode '{val}'"),
                    };
                };
                parsed.animations = mode;
                saw_any_pref = true;
            }
            "auto_park_delay" => {
                let Some(delay) = AutoParkDelay::from_tag(val) else {
                    return SettingsLoadOutcome::InvalidOrIncompatible {
                        reason: format!("unsupported_auto_park_delay '{val}'"),
                    };
                };
                parsed.auto_park_delay = delay;
                saw_any_pref = true;
            }
            "custom_theme_colors" => {
                if let Some(colors) = CustomThemeColors::from_tag(val) {
                    parsed.custom_theme_colors = colors;
                    saw_any_pref = true;
                }
            }
            "custom_download_dir" => {
                let clean: String = val.trim().chars().filter(|c| !c.is_control()).collect();
                if !clean.is_empty() {
                    parsed.custom_download_dir = clean;
                    saw_any_pref = true;
                }
            }
            "show_bookmarks_bar" => {
                let Some(flag) = parse_bool_flag(val) else {
                    return SettingsLoadOutcome::InvalidOrIncompatible {
                        reason: format!("invalid_bool_for_show_bookmarks_bar '{val}'"),
                    };
                };
                parsed.show_bookmarks_bar = flag;
                saw_any_pref = true;
            }
            "blocker_enabled" => {
                let Some(flag) = parse_bool_flag(val) else {
                    return SettingsLoadOutcome::InvalidOrIncompatible {
                        reason: format!("invalid_bool_for_blocker_enabled '{val}'"),
                    };
                };
                parsed.blocker_enabled = flag;
                saw_any_pref = true;
            }
            "blocker_exceptions" => {
                parsed.blocker_exceptions = val
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .take(128)
                    .map(str::to_string)
                    .collect();
                saw_any_pref = true;
            }
            "never_park_hosts" => {
                parsed.never_park_hosts = val
                    .split(',')
                    .map(|s| s.trim().to_ascii_lowercase())
                    .filter(|s| !s.is_empty())
                    .take(128)
                    .collect();
                saw_any_pref = true;
            }
            "auto_update_enabled" => {
                let Some(flag) = parse_bool_flag(val) else {
                    return SettingsLoadOutcome::InvalidOrIncompatible {
                        reason: format!("invalid_bool_for_auto_update_enabled '{val}'"),
                    };
                };
                parsed.auto_update_enabled = flag;
                saw_any_pref = true;
            }
            "dns_mode" => {
                let Some(mode) = DnsMode::from_tag(val) else {
                    return SettingsLoadOutcome::InvalidOrIncompatible {
                        reason: format!("invalid_dns_mode '{val}'"),
                    };
                };
                parsed.dns_mode = mode;
                saw_any_pref = true;
            }
            "custom_engines" => {
                let mut loaded_engines = Vec::new();
                for item in val
                    .split(';')
                    .filter(|s| !s.trim().is_empty())
                    .take(MAX_CUSTOM_SEARCH_ENGINES)
                {
                    let mut cols = item.splitn(3, '|');
                    if let (Some(n), Some(k), Some(t)) = (cols.next(), cols.next(), cols.next())
                        && let Ok(valid) = validate_custom_search_engine(
                            &decode_custom_engine_field(n),
                            &decode_custom_engine_field(k),
                            &decode_custom_engine_field(t),
                        )
                    {
                        loaded_engines.push(valid);
                    }
                }
                parsed.custom_engines = loaded_engines;
                saw_any_pref = true;
            }
            unknown => {
                return SettingsLoadOutcome::InvalidOrIncompatible {
                    reason: format!("unsupported_preference_key '{unknown}'"),
                };
            }
        }
    }

    if !saw_any_pref {
        return SettingsLoadOutcome::InvalidOrIncompatible {
            reason: "no_preference_records_found".to_string(),
        };
    }

    SettingsLoadOutcome::Loaded(parsed)
}

fn parse_bool_flag(raw: &str) -> Option<bool> {
    match raw.trim() {
        "1" | "true" => Some(true),
        "0" | "false" => Some(false),
        _ => None,
    }
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

/// Profile-scoped settings store that holds effective preferences in a fixed-size stack struct (`0` heap allocations)
/// and applies changes only after a successful atomic save to `<profile_dir>\kitbw_settings_v1.dat`.
pub struct SettingsStore {
    effective: BrowserSettings,
}

impl SettingsStore {
    pub fn new_default() -> Self {
        Self {
            effective: BrowserSettings::default(),
        }
    }

    /// Loads `<profile_dir>\kitbw_settings_v1.dat` if it exists; otherwise keeps defaults.
    pub fn load_for_profile(&mut self, profile_dir: &Path) -> SettingsLoadOutcome {
        let outcome = load_settings_from_disk(profile_dir);
        match &outcome {
            SettingsLoadOutcome::Loaded(loaded) => {
                self.effective = loaded.clone();
            }
            SettingsLoadOutcome::NoSettingsFile
            | SettingsLoadOutcome::InvalidOrIncompatible { .. } => {
                self.effective = BrowserSettings::default();
            }
        }
        outcome
    }

    pub fn effective(&self) -> BrowserSettings {
        self.effective.clone()
    }

    /// Saves `candidate` atomically to `<profile_dir>\kitbw_settings_v1.dat` and updates `self.effective`
    /// ONLY if the disk write succeeds. If saving fails, `self.effective` and the last valid file on disk remain unchanged.
    pub fn apply_and_save(
        &mut self,
        profile_dir: &Path,
        candidate: BrowserSettings,
    ) -> Result<BrowserSettings, String> {
        save_settings_atomic(profile_dir, &candidate)?;
        self.effective = candidate;
        Ok(self.effective.clone())
    }

    /// Restores all preferences to `BrowserSettings::default()` and persists them atomically.
    /// If saving fails, retains the current `self.effective` settings and the last valid file on disk.
    pub fn restore_defaults_and_save(
        &mut self,
        profile_dir: &Path,
    ) -> Result<BrowserSettings, String> {
        let defaults = BrowserSettings::default();
        self.apply_and_save(profile_dir, defaults)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_settings_defaults_roundtrip_and_restore_defaults() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "kitbw_unit_settings_roundtrip_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&tmp_dir);
        fs::create_dir_all(&tmp_dir).expect("create temp settings dir");

        let mut store = SettingsStore::new_default();
        let initial_outcome = store.load_for_profile(&tmp_dir);
        assert_eq!(initial_outcome, SettingsLoadOutcome::NoSettingsFile);
        assert_eq!(store.effective(), BrowserSettings::default());
        assert_eq!(store.effective().search_engine, SearchEngine::Bing);
        assert!(store.effective().offer_restore_tabs_at_startup);
        assert!(!store.effective().ask_where_to_save_each_download);
        assert_eq!(store.effective().theme, BrowserTheme::Graphite);
        assert_eq!(store.effective().animations, AnimationMode::System);
        assert_eq!(
            store.effective().auto_park_delay,
            AutoParkDelay::FifteenMinutes
        );

        // Update all preferences and persist atomically
        let custom = BrowserSettings {
            search_engine: SearchEngine::Google,
            offer_restore_tabs_at_startup: false,
            ask_where_to_save_each_download: true,
            theme: BrowserTheme::Midnight,
            animations: AnimationMode::On,
            show_bookmarks_bar: true,
            blocker_enabled: true,
            blocker_exceptions: vec!["example.com".to_string()],
            auto_update_enabled: false,
            custom_engines: Vec::new(),
            dns_mode: DnsMode::Cloudflare,
            auto_park_delay: AutoParkDelay::FiveMinutes,
            custom_theme_colors: CustomThemeColors::default(),
            custom_download_dir: String::new(),
            never_park_hosts: vec!["example.com".to_string()],
        };
        store
            .apply_and_save(&tmp_dir, custom.clone())
            .expect("atomic settings save should succeed");
        assert_eq!(store.effective(), custom);

        // Reload in a second store instance
        let mut store2 = SettingsStore::new_default();
        let reload_outcome = store2.load_for_profile(&tmp_dir);
        assert_eq!(reload_outcome, SettingsLoadOutcome::Loaded(custom.clone()));
        assert_eq!(store2.effective(), custom);

        // Restore defaults
        let restored = store2
            .restore_defaults_and_save(&tmp_dir)
            .expect("restore defaults should succeed");
        assert_eq!(restored, BrowserSettings::default());

        let mut store3 = SettingsStore::new_default();
        assert_eq!(
            store3.load_for_profile(&tmp_dir),
            SettingsLoadOutcome::Loaded(BrowserSettings::default())
        );

        let _ = fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn test_settings_failed_write_retains_effective_and_valid_file_and_rejects_malformed() {
        let tmp_dir =
            std::env::temp_dir().join(format!("kitbw_unit_settings_faults_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp_dir);
        fs::create_dir_all(&tmp_dir).expect("create temp settings dir");

        let mut store = SettingsStore::new_default();
        let saved_initial = BrowserSettings {
            search_engine: SearchEngine::Bing,
            offer_restore_tabs_at_startup: false,
            ask_where_to_save_each_download: true,
            theme: BrowserTheme::Graphite,
            animations: AnimationMode::System,
            show_bookmarks_bar: false,
            blocker_enabled: false,
            blocker_exceptions: Vec::new(),
            auto_update_enabled: true,
            custom_engines: Vec::new(),
            dns_mode: DnsMode::System,
            auto_park_delay: AutoParkDelay::FifteenMinutes,
            custom_theme_colors: CustomThemeColors::default(),
            custom_download_dir: String::new(),
            never_park_hosts: Vec::new(),
        };
        store
            .apply_and_save(&tmp_dir, saved_initial.clone())
            .expect("save initial settings");

        let disk_bytes_before =
            fs::read(settings_file_path(&tmp_dir)).expect("read valid settings file");

        // Block the .tmp path with a directory so save_settings_atomic fails
        let tmp_blocker = settings_tmp_file_path(&tmp_dir);
        fs::create_dir_all(&tmp_blocker).expect("create directory blocking .tmp");

        let failed_attempt = BrowserSettings {
            search_engine: SearchEngine::Google,
            offer_restore_tabs_at_startup: true,
            ask_where_to_save_each_download: false,
            theme: BrowserTheme::Midnight,
            animations: AnimationMode::Off,
            show_bookmarks_bar: false,
            blocker_enabled: true,
            blocker_exceptions: Vec::new(),
            auto_update_enabled: false,
            custom_engines: Vec::new(),
            dns_mode: DnsMode::Cloudflare,
            auto_park_delay: AutoParkDelay::FifteenMinutes,
            custom_theme_colors: CustomThemeColors::default(),
            custom_download_dir: String::new(),
            never_park_hosts: Vec::new(),
        };
        let res = store.apply_and_save(&tmp_dir, failed_attempt);
        assert!(res.is_err(), "save should fail when .tmp is blocked");

        // Effective in-memory settings and on-disk file must remain unchanged
        assert_eq!(store.effective(), saved_initial);
        let disk_bytes_after =
            fs::read(settings_file_path(&tmp_dir)).expect("read valid settings file after failure");
        assert_eq!(disk_bytes_before, disk_bytes_after);

        let _ = fs::remove_dir_all(&tmp_blocker);

        // Test malformed / unsupported / oversized files fall back cleanly to defaults
        fs::write(
            settings_file_path(&tmp_dir),
            b"KITBW_SETTINGS\t1\nPREF\tsearch_engine\tinvalid_engine\nEND\t0000000000000000\n",
        )
        .expect("write corrupted file");
        let mut corrupt_store = SettingsStore::new_default();
        let corrupt_outcome = corrupt_store.load_for_profile(&tmp_dir);
        assert!(matches!(
            corrupt_outcome,
            SettingsLoadOutcome::InvalidOrIncompatible { .. }
        ));
        assert_eq!(corrupt_store.effective(), BrowserSettings::default());

        // Oversized file (> 16 KiB)
        let oversized = vec![b'A'; (MAX_SETTINGS_FILE_BYTES as usize) + 128];
        fs::write(settings_file_path(&tmp_dir), &oversized).expect("write oversized file");
        let oversized_outcome = corrupt_store.load_for_profile(&tmp_dir);
        assert!(matches!(
            oversized_outcome,
            SettingsLoadOutcome::InvalidOrIncompatible { .. }
        ));
        assert_eq!(corrupt_store.effective(), BrowserSettings::default());

        let _ = fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn test_settings_legacy_profile_loads_graphite_and_system_defaults() {
        let mut legacy = String::from(
            "KITBW_SETTINGS\t1\nPREF\tsearch_engine\tgoogle\nPREF\toffer_restore_tabs_at_startup\t0\nPREF\task_where_to_save_each_download\t1\n",
        );
        let sum = fnv1a_64(legacy.as_bytes());
        legacy.push_str(&format!("END\t{sum:016X}\n"));
        match parse_settings_str(&legacy) {
            SettingsLoadOutcome::Loaded(s) => {
                assert_eq!(s.search_engine, SearchEngine::Google);
                assert!(!s.offer_restore_tabs_at_startup);
                assert!(s.ask_where_to_save_each_download);
                assert_eq!(s.theme, BrowserTheme::Graphite);
                assert_eq!(s.animations, AnimationMode::System);
            }
            other => panic!("expected legacy settings to load cleanly, got {other:?}"),
        }
    }

    #[test]
    fn test_custom_search_engines_validation_and_roundtrip() {
        assert!(
            validate_custom_search_engine(
                "",
                "yt",
                "https://youtube.com/results?search_query={query}"
            )
            .is_err()
        );
        assert!(
            validate_custom_search_engine(
                "YouTube",
                "y t",
                "https://youtube.com/results?search_query={query}"
            )
            .is_err()
        );
        assert!(
            validate_custom_search_engine("YouTube", "yt", "javascript:alert('{query}')").is_err()
        );
        assert!(
            validate_custom_search_engine("YouTube", "yt", "https://youtube.com/results").is_err()
        );

        let yt = validate_custom_search_engine(
            "YouTube",
            "YT",
            "https://www.youtube.com/results?search_query={query}",
        )
        .unwrap();
        assert_eq!(yt.keyword, "yt");
        let wiki = validate_custom_search_engine(
            "Wikipedia",
            "wiki",
            "https://en.wikipedia.org/w/index.php?search={query}",
        )
        .unwrap();

        let s = BrowserSettings {
            custom_engines: vec![yt.clone(), wiki.clone()],
            ..BrowserSettings::default()
        };
        let serialized = serialize_settings(&s);
        match parse_settings_str(&serialized) {
            SettingsLoadOutcome::Loaded(loaded) => {
                assert_eq!(loaded.custom_engines, vec![yt, wiki]);
            }
            other => panic!("expected Loaded, got {other:?}"),
        }
    }

    #[test]
    fn test_never_park_hosts_matching_and_roundtrip() {
        let s = BrowserSettings {
            never_park_hosts: vec!["whatsapp.com".to_string(), "example.org".to_string()],
            ..BrowserSettings::default()
        };
        assert!(s.is_host_never_parked("https://web.whatsapp.com/chat"));
        assert!(s.is_host_never_parked("https://example.org:8443/app"));
        assert!(!s.is_host_never_parked("https://notwhatsapp.com/"));
        assert!(!s.is_host_never_parked("about:blank"));

        let serialized = serialize_settings(&s);
        match parse_settings_str(&serialized) {
            SettingsLoadOutcome::Loaded(loaded) => {
                assert_eq!(loaded.never_park_hosts, s.never_park_hosts);
            }
            other => panic!("expected Loaded, got {other:?}"),
        }
    }
}
