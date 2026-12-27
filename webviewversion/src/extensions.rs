use std::fs;
use std::path::{Path, PathBuf};

const EXT_DIR_NAME: &str = "kitbw_extensions";
const EXT_INDEX_FILE: &str = "extensions_v1.dat";
const MAX_EXTENSION_FILE_BYTES: usize = 512 * 1024;
const MAX_EXTENSIONS: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledExtension {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub enabled: bool,
    pub matches: Vec<String>,
    pub js_code: String,
    pub css_code: String,
}

#[derive(Debug, Clone, Default)]
pub struct ExtensionStore {
    extensions: Vec<InstalledExtension>,
    loaded_profile: Option<PathBuf>,
}

impl ExtensionStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn extensions(&self) -> &[InstalledExtension] {
        &self.extensions
    }

    pub fn ensure_loaded(&mut self, profile_dir: &Path) {
        if self.loaded_profile.as_deref() == Some(profile_dir) {
            return;
        }
        self.loaded_profile = Some(profile_dir.to_path_buf());
        self.extensions = load_extensions_from_disk(profile_dir);
    }

    pub fn toggle_enabled(&mut self, profile_dir: &Path, id: &str) -> Result<bool, String> {
        self.ensure_loaded(profile_dir);
        let Some(ext) = self.extensions.iter_mut().find(|e| e.id == id) else {
            return Err("Extension not found.".to_string());
        };
        ext.enabled = !ext.enabled;
        let new_state = ext.enabled;
        save_extensions_index(profile_dir, &self.extensions)?;
        Ok(new_state)
    }

    pub fn remove(&mut self, profile_dir: &Path, id: &str) -> Result<(), String> {
        self.ensure_loaded(profile_dir);
        let before = self.extensions.len();
        self.extensions.retain(|e| e.id != id);
        if self.extensions.len() == before {
            return Err("Extension not found.".to_string());
        }
        let dir = extensions_dir(profile_dir);
        let _ = fs::remove_file(dir.join(format!("{id}.js")));
        let _ = fs::remove_file(dir.join(format!("{id}.css")));
        save_extensions_index(profile_dir, &self.extensions)?;
        Ok(())
    }

    pub fn install_or_replace(
        &mut self,
        profile_dir: &Path,
        ext: InstalledExtension,
    ) -> Result<(), String> {
        self.ensure_loaded(profile_dir);
        if self.extensions.len() >= MAX_EXTENSIONS
            && !self.extensions.iter().any(|e| e.id == ext.id)
        {
            return Err(format!("Maximum {MAX_EXTENSIONS} extensions reached."));
        }
        let dir = extensions_dir(profile_dir);
        fs::create_dir_all(&dir).map_err(|e| format!("Failed to create extensions dir: {e}"))?;
        if !ext.js_code.is_empty() {
            fs::write(dir.join(format!("{}.js", ext.id)), ext.js_code.as_bytes())
                .map_err(|e| format!("Failed to write extension JS: {e}"))?;
        } else {
            let _ = fs::remove_file(dir.join(format!("{}.js", ext.id)));
        }
        if !ext.css_code.is_empty() {
            fs::write(dir.join(format!("{}.css", ext.id)), ext.css_code.as_bytes())
                .map_err(|e| format!("Failed to write extension CSS: {e}"))?;
        } else {
            let _ = fs::remove_file(dir.join(format!("{}.css", ext.id)));
        }
        if let Some(slot) = self.extensions.iter_mut().find(|e| e.id == ext.id) {
            *slot = ext;
        } else {
            self.extensions.push(ext);
        }
        save_extensions_index(profile_dir, &self.extensions)?;
        Ok(())
    }

    pub fn build_injection_script_for_url(&self, url: &str) -> Option<String> {
        if !url.starts_with("http://") && !url.starts_with("https://") {
            return None;
        }
        let mut combined = String::new();
        for ext in &self.extensions {
            if !ext.enabled || !extension_matches_url(&ext.matches, url) {
                continue;
            }
            if !ext.css_code.is_empty() {
                let css_json = json_escape_string(&ext.css_code);
                let style_id = json_escape_string(&format!("__kitbw_ext_css_{}", ext.id));
                combined.push_str(&format!(
                    "(function(){{var id={style_id};if(!document.getElementById(id)){{var s=document.createElement('style');s.id=id;s.textContent={css_json};(document.head||document.documentElement).appendChild(s);}}}})();\n"
                ));
            }
            if !ext.js_code.is_empty() {
                let marker = json_escape_string(&format!("__kitbw_ext_ran_{}", ext.id));
                combined.push_str(&format!(
                    "(function(){{if(window[{marker}])return;window[{marker}]=true;try{{\n{}\n}}catch(e){{console.warn('KitBrowser extension error:',e);}}}})();\n",
                    ext.js_code
                ));
            }
        }
        if combined.is_empty() {
            None
        } else {
            Some(combined)
        }
    }
}

pub fn extensions_dir(profile_dir: &Path) -> PathBuf {
    profile_dir.join(EXT_DIR_NAME)
}

fn sanitize_id(raw: &str) -> String {
    let mut out = String::new();
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if (ch == '-' || ch == '_' || ch == ' ') && !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() {
        "extension".to_string()
    } else {
        out.chars().take(48).collect()
    }
}

fn clean_field(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c == '\t' || c == '\r' || c == '\n' {
                ' '
            } else {
                c
            }
        })
        .collect::<String>()
        .trim()
        .to_string()
}

fn json_escape_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn save_extensions_index(profile_dir: &Path, items: &[InstalledExtension]) -> Result<(), String> {
    let dir = extensions_dir(profile_dir);
    fs::create_dir_all(&dir).map_err(|e| format!("Create dir failed: {e}"))?;
    let mut out = String::from("KITBW_EXT_V1\n");
    for ext in items {
        let matches_joined = ext
            .matches
            .iter()
            .map(|m| clean_field(m))
            .filter(|m| !m.is_empty())
            .collect::<Vec<_>>()
            .join(",");
        out.push_str(&format!(
            "{}\t{}\t{}\t{}\t{}\t{}\n",
            clean_field(&ext.id),
            if ext.enabled { 1 } else { 0 },
            clean_field(&ext.name),
            clean_field(&ext.version),
            clean_field(&ext.description),
            matches_joined
        ));
    }
    fs::write(dir.join(EXT_INDEX_FILE), out.as_bytes())
        .map_err(|e| format!("Failed to save extensions index: {e}"))
}

fn load_extensions_from_disk(profile_dir: &Path) -> Vec<InstalledExtension> {
    let dir = extensions_dir(profile_dir);
    let Ok(raw) = fs::read_to_string(dir.join(EXT_INDEX_FILE)) else {
        return Vec::new();
    };
    let mut lines = raw.lines();
    if lines.next() != Some("KITBW_EXT_V1") {
        return Vec::new();
    }
    let mut list = Vec::new();
    for line in lines.take(MAX_EXTENSIONS) {
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() < 6 {
            continue;
        }
        let id = sanitize_id(cols[0]);
        let enabled = cols[1] == "1";
        let name = cols[2].to_string();
        let version = cols[3].to_string();
        let description = cols[4].to_string();
        let matches: Vec<String> = cols[5]
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect();
        let js_code = fs::read_to_string(dir.join(format!("{id}.js"))).unwrap_or_default();
        let css_code = fs::read_to_string(dir.join(format!("{id}.css"))).unwrap_or_default();
        if js_code.is_empty() && css_code.is_empty() {
            continue;
        }
        list.push(InstalledExtension {
            id,
            name,
            version,
            description,
            enabled,
            matches,
            js_code,
            css_code,
        });
    }
    list
}

pub fn convert_userscript(raw: &str, fallback_name: &str) -> Result<InstalledExtension, String> {
    if raw.len() > MAX_EXTENSION_FILE_BYTES {
        return Err("Userscript exceeds 512 KiB limit.".to_string());
    }
    let mut name = fallback_name.trim().to_string();
    let mut version = "1.0.0".to_string();
    let mut description = "Imported Userscript".to_string();
    let mut matches = Vec::new();

    let mut in_meta = false;
    for line in raw.lines() {
        let t = line.trim();
        if t.starts_with("// ==UserScript==") {
            in_meta = true;
            continue;
        }
        if t.starts_with("// ==/UserScript==") {
            break;
        }
        if !in_meta {
            continue;
        }
        if let Some(rest) = t.strip_prefix("//") {
            let rest = rest.trim();
            if let Some(v) = rest.strip_prefix("@name") {
                let v = v.trim();
                if !v.is_empty() {
                    name = v.to_string();
                }
            } else if let Some(v) = rest.strip_prefix("@version") {
                let v = v.trim();
                if !v.is_empty() {
                    version = v.to_string();
                }
            } else if let Some(v) = rest.strip_prefix("@description") {
                let v = v.trim();
                if !v.is_empty() {
                    description = v.to_string();
                }
            } else if let Some(v) = rest
                .strip_prefix("@match")
                .or_else(|| rest.strip_prefix("@include"))
            {
                let v = v.trim();
                if !v.is_empty() {
                    matches.push(v.to_string());
                }
            }
        }
    }
    if name.is_empty() {
        name = "Userscript".to_string();
    }
    if matches.is_empty() {
        matches.push("<all_urls>".to_string());
    }
    Ok(InstalledExtension {
        id: sanitize_id(&name),
        name,
        version,
        description,
        enabled: true,
        matches,
        js_code: raw.to_string(),
        css_code: String::new(),
    })
}

pub fn convert_chrome_extension_dir(dir: &Path) -> Result<InstalledExtension, String> {
    let manifest_path = dir.join("manifest.json");
    let manifest_raw = fs::read_to_string(&manifest_path)
        .map_err(|_| "manifest.json not found in extension folder.".to_string())?;
    let name = extract_json_string(&manifest_raw, "name")
        .filter(|s| !s.starts_with("__MSG_"))
        .unwrap_or_else(|| {
            dir.file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("Chrome Extension")
                .to_string()
        });
    let version =
        extract_json_string(&manifest_raw, "version").unwrap_or_else(|| "1.0".to_string());
    let description = extract_json_string(&manifest_raw, "description")
        .filter(|s| !s.starts_with("__MSG_"))
        .unwrap_or_else(|| "Converted content-script extension".to_string());

    let Some(cs_block) = extract_json_array_block(&manifest_raw, "content_scripts") else {
        return Err(
            "Incompatible: extension has no content_scripts (Chrome background/API-only extensions are not supported by WebView2)."
                .to_string(),
        );
    };

    let matches = extract_string_array_in_block(&cs_block, "matches");
    let js_files = extract_string_array_in_block(&cs_block, "js");
    let css_files = extract_string_array_in_block(&cs_block, "css");

    if js_files.is_empty() && css_files.is_empty() {
        return Err("No JS or CSS files listed in manifest content_scripts.".to_string());
    }

    let mut js_code = String::new();
    for rel in &js_files {
        let p = safe_join_relative(dir, rel)?;
        let content = fs::read_to_string(&p)
            .map_err(|e| format!("Failed to read content script '{rel}': {e}"))?;
        if let Some(api) = detect_unsupported_chrome_api(&content) {
            return Err(format!(
                "Incompatible: '{rel}' uses unsupported Chrome API ({api}). Only page-level JS/CSS extensions can be converted."
            ));
        }
        js_code.push_str(&content);
        js_code.push('\n');
    }

    let mut css_code = String::new();
    for rel in &css_files {
        let p = safe_join_relative(dir, rel)?;
        let content = fs::read_to_string(&p)
            .map_err(|e| format!("Failed to read content CSS '{rel}': {e}"))?;
        css_code.push_str(&content);
        css_code.push('\n');
    }

    if js_code.len() + css_code.len() > MAX_EXTENSION_FILE_BYTES {
        return Err("Converted extension exceeds 512 KiB limit.".to_string());
    }

    Ok(InstalledExtension {
        id: sanitize_id(&name),
        name,
        version,
        description,
        enabled: true,
        matches: if matches.is_empty() {
            vec!["<all_urls>".to_string()]
        } else {
            matches
        },
        js_code,
        css_code,
    })
}

fn safe_join_relative(base: &Path, rel: &str) -> Result<PathBuf, String> {
    let clean = rel.trim().trim_start_matches(['/', '\\']);
    if clean.contains("..") {
        return Err("Invalid relative path in manifest.".to_string());
    }
    Ok(base.join(clean))
}

fn detect_unsupported_chrome_api(js: &str) -> Option<&'static str> {
    const UNSUPPORTED: [&str; 7] = [
        "chrome.webRequest",
        "chrome.declarativeNetRequest",
        "chrome.tabs",
        "chrome.proxy",
        "chrome.cookies",
        "chrome.runtime.sendMessage",
        "chrome.storage",
    ];
    UNSUPPORTED.into_iter().find(|api| js.contains(api))
}

pub fn extension_matches_url(patterns: &[String], url: &str) -> bool {
    let url_low = url.trim().to_ascii_lowercase();
    for pat in patterns {
        let p = pat.trim().to_ascii_lowercase();
        if p == "<all_urls>"
            || p == "*"
            || p == "*://*/*"
            || p == "http://*/*"
            || p == "https://*/*"
        {
            return true;
        }
        if wildcard_match(&p, &url_low) {
            return true;
        }
    }
    false
}

fn wildcard_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let (mut star_pi, mut star_ti) = (None, 0usize);
    while ti < t.len() {
        if pi < p.len() && (p[pi] == t[ti] || p[pi] == '?') {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star_pi = Some(pi);
            star_ti = ti;
            pi += 1;
        } else if let Some(sp) = star_pi {
            pi = sp + 1;
            star_ti += 1;
            ti = star_ti;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

fn extract_json_string(json: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\"");
    let pos = json.find(&needle)?;
    let after_key = &json[pos + needle.len()..];
    let colon = after_key.find(':')?;
    let rest = after_key[colon + 1..].trim_start();
    if !rest.starts_with('"') {
        return None;
    }
    parse_json_str_literal(&rest[1..]).map(|(s, _)| s)
}

fn extract_json_array_block(json: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\"");
    let pos = json.find(&needle)?;
    let after_key = &json[pos + needle.len()..];
    let colon = after_key.find(':')?;
    let rest = after_key[colon + 1..].trim_start();
    if !rest.starts_with('[') {
        return None;
    }
    let mut depth = 0i32;
    let mut in_str = false;
    let mut esc = false;
    for (idx, ch) in rest.char_indices() {
        if in_str {
            if esc {
                esc = false;
            } else if ch == '\\' {
                esc = true;
            } else if ch == '"' {
                in_str = false;
            }
            continue;
        }
        match ch {
            '"' => in_str = true,
            '[' => depth += 1,
            ']' => {
                depth -= 1;
                if depth == 0 {
                    return Some(rest[..=idx].to_string());
                }
            }
            _ => {}
        }
    }
    None
}

fn extract_string_array_in_block(block: &str, key: &str) -> Vec<String> {
    let mut out = Vec::new();
    let needle = format!("\"{key}\"");
    let mut search_from = 0usize;
    while let Some(rel) = block[search_from..].find(&needle) {
        let start = search_from + rel + needle.len();
        search_from = start;
        let after = &block[start..];
        let Some(colon) = after.find(':') else {
            continue;
        };
        let rest = after[colon + 1..].trim_start();
        if !rest.starts_with('[') {
            continue;
        }
        let mut cursor = &rest[1..];
        while !cursor.is_empty() {
            cursor = cursor.trim_start();
            if cursor.starts_with(']') {
                break;
            }
            if cursor.starts_with(',') {
                cursor = &cursor[1..];
                continue;
            }
            if let Some(stripped) = cursor.strip_prefix('"') {
                if let Some((val, consumed)) = parse_json_str_literal(stripped) {
                    out.push(val);
                    cursor = &stripped[consumed..];
                } else {
                    break;
                }
            } else {
                break;
            }
        }
    }
    out
}

fn parse_json_str_literal(s: &str) -> Option<(String, usize)> {
    let mut out = String::new();
    let mut esc = false;
    for (idx, ch) in s.char_indices() {
        if esc {
            match ch {
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                '"' => out.push('"'),
                '\\' => out.push('\\'),
                '/' => out.push('/'),
                other => out.push(other),
            }
            esc = false;
            continue;
        }
        if ch == '\\' {
            esc = true;
            continue;
        }
        if ch == '"' {
            return Some((out, idx + 1));
        }
        out.push(ch);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_userscript_parse_and_roundtrip() {
        let script = r#"// ==UserScript==
// @name         YouTube Clean Focus
// @version      1.2.0
// @description  Hides distracting sidebar
// @match        *://*.youtube.com/*
// ==/UserScript==
console.log('clean');
"#;
        let ext = convert_userscript(script, "fallback").expect("userscript parses");
        assert_eq!(ext.id, "youtube-clean-focus");
        assert_eq!(ext.version, "1.2.0");
        assert_eq!(ext.matches, vec!["*://*.youtube.com/*"]);

        let tmp = std::env::temp_dir().join("kitbw_ext_test_userscript");
        let _ = fs::remove_dir_all(&tmp);
        let mut store = ExtensionStore::new();
        store.install_or_replace(&tmp, ext).expect("install ok");
        assert!(
            store
                .build_injection_script_for_url("https://www.youtube.com/watch?v=1")
                .is_some()
        );
        assert!(
            store
                .build_injection_script_for_url("https://example.com/")
                .is_none()
        );
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_chrome_manifest_convert_and_reject_unsupported_apis() {
        let tmp = std::env::temp_dir().join("kitbw_ext_test_chrome");
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        fs::write(
            tmp.join("manifest.json"),
            r#"{"name":"Mini Dark","version":"0.9","content_scripts":[{"matches":["<all_urls>"],"css":["dark.css"],"js":["dark.js"]}]}"#,
        )
        .unwrap();
        fs::write(tmp.join("dark.css"), "body { background: #111; }").unwrap();
        fs::write(
            tmp.join("dark.js"),
            "document.documentElement.dataset.dark='1';",
        )
        .unwrap();

        let ext = convert_chrome_extension_dir(&tmp).expect("compatible extension converts");
        assert_eq!(ext.name, "Mini Dark");
        assert!(ext.css_code.contains("#111"));
        assert!(ext.js_code.contains("dataset.dark"));

        // Now add unsupported chrome.tabs call -> must reject cleanly
        fs::write(tmp.join("dark.js"), "chrome.tabs.query({}, ()=>{});").unwrap();
        let err = convert_chrome_extension_dir(&tmp).unwrap_err();
        assert!(err.contains("chrome.tabs"));
        let _ = fs::remove_dir_all(&tmp);
    }
}
