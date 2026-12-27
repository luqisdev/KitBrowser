use std::fs;
use std::path::{Path, PathBuf};

const PASSWORDS_FILE_NAME: &str = "kitbw_passwords_v1.dpapi";
const MAX_SAVED_PASSWORDS: usize = 2000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedPassword {
    pub origin: String,
    pub name: String,
    pub username: String,
    pub password: String,
}

#[derive(Debug, Clone, Default)]
pub struct PasswordStore {
    entries: Vec<SavedPassword>,
    loaded_profile: Option<PathBuf>,
}

impl PasswordStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn entries(&self) -> &[SavedPassword] {
        &self.entries
    }

    pub fn ensure_loaded(&mut self, profile_dir: &Path) {
        if self.loaded_profile.as_deref() == Some(profile_dir) {
            return;
        }
        self.loaded_profile = Some(profile_dir.to_path_buf());
        self.entries = load_passwords_dpapi(profile_dir).unwrap_or_default();
    }

    pub fn import_csv(&mut self, profile_dir: &Path, csv_raw: &str) -> Result<usize, String> {
        self.ensure_loaded(profile_dir);
        let parsed = parse_passwords_csv(csv_raw)?;
        let mut added_or_updated = 0usize;
        for item in parsed {
            if self.entries.len() >= MAX_SAVED_PASSWORDS
                && !self
                    .entries
                    .iter()
                    .any(|e| e.origin == item.origin && e.username == item.username)
            {
                break;
            }
            if let Some(existing) = self
                .entries
                .iter_mut()
                .find(|e| e.origin == item.origin && e.username == item.username)
            {
                if existing.password != item.password || existing.name != item.name {
                    existing.password = item.password;
                    existing.name = item.name;
                    added_or_updated += 1;
                }
            } else {
                self.entries.push(item);
                added_or_updated += 1;
            }
        }
        save_passwords_dpapi(profile_dir, &self.entries)?;
        Ok(added_or_updated)
    }

    pub fn clear_all(&mut self, profile_dir: &Path) -> Result<(), String> {
        self.loaded_profile = Some(profile_dir.to_path_buf());
        self.entries.clear();
        let path = profile_dir.join(PASSWORDS_FILE_NAME);
        if path.exists() {
            fs::remove_file(&path).map_err(|e| format!("Failed to remove passwords file: {e}"))?;
        }
        Ok(())
    }

    pub fn matching_for_url(&self, url: &str) -> Vec<&SavedPassword> {
        let Some(host) = crate::settings::extract_host_lower(url) else {
            return Vec::new();
        };
        self.entries
            .iter()
            .filter(|e| {
                let Some(ehost) = crate::settings::extract_host_lower(&e.origin) else {
                    return false;
                };
                host == ehost
                    || host.ends_with(&format!(".{ehost}"))
                    || ehost.ends_with(&format!(".{host}"))
            })
            .take(5)
            .collect()
    }

    pub fn build_autofill_script_for_url(&self, url: &str) -> Option<String> {
        let matches = self.matching_for_url(url);
        if matches.is_empty() {
            return None;
        }
        let mut arr = String::from("[");
        for (i, item) in matches.iter().enumerate() {
            if i > 0 {
                arr.push(',');
            }
            arr.push_str(&format!(
                "{{\"u\":{},\"p\":{}}}",
                json_escape(&item.username),
                json_escape(&item.password)
            ));
        }
        arr.push(']');
        Some(format!(
            r#"(function(){{
var creds={arr};
if(!creds.length)return;
var pill=null;
function setVal(el,val){{
  if(!el)return;
  var d=Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype,'value');
  if(d&&d.set)d.set.call(el,val);else el.value=val;
  el.dispatchEvent(new Event('input',{{bubbles:true}}));
  el.dispatchEvent(new Event('change',{{bubbles:true}}));
}}
function findUserInput(pw){{
  var form=pw.form||document;
  var inputs=Array.prototype.slice.call(form.querySelectorAll('input:not([type=hidden]):not([type=password]):not([type=submit]):not([type=button]):not([type=checkbox])'));
  var idx=inputs.indexOf(pw);
  for(var i=inputs.length-1;i>=0;i--){{
    var t=(inputs[i].type||'text').toLowerCase();
    if(t==='email'||t==='text'||t==='tel'||!t)return inputs[i];
  }}
  return null;
}}
function showFillPill(target,pw){{
  if(pill)pill.remove();
  pill=document.createElement('div');
  pill.style.cssText='position:fixed;z-index:2147483647;background:#181B24;color:#EEF1F8;border:1px solid #82AAFF;border-radius:8px;padding:6px 10px;font:12px/1.3 "Segoe UI",system-ui,sans-serif;box-shadow:0 6px 20px rgba(0,0,0,0.45);display:flex;gap:6px;flex-wrap:wrap;';
  var r=target.getBoundingClientRect();
  pill.style.left=Math.max(8,Math.min(window.innerWidth-260,r.left))+'px';
  pill.style.top=Math.max(8,Math.min(window.innerHeight-48,r.bottom+4))+'px';
  creds.forEach(function(c){{
    var b=document.createElement('button');
    b.type='button';
    b.textContent='Fill: '+(c.u||'(saved)');
    b.style.cssText='background:#252A38;color:#EEF1F8;border:1px solid rgba(255,255,255,0.14);border-radius:6px;padding:4px 8px;cursor:pointer;font:inherit;';
    b.onmousedown=function(ev){{
      ev.preventDefault();
      var uEl=(target.type==='password')?findUserInput(target):target;
      var pEl=pw||((target.type==='password')?target:(target.form?target.form.querySelector('input[type=password]'):document.querySelector('input[type=password]')));
      if(uEl&&c.u)setVal(uEl,c.u);
      if(pEl&&c.p)setVal(pEl,c.p);
      if(pill){{pill.remove();pill=null;}}
    }};
    pill.appendChild(b);
  }});
  document.documentElement.appendChild(pill);
}}
document.addEventListener('focusin',function(e){{
  var el=e.target;
  if(!el||el.tagName!=='INPUT')return;
  var t=(el.type||'text').toLowerCase();
  if(t==='password'){{showFillPill(el,el);return;}}
  if(t==='email'||t==='text'){{
    var pw=el.form?el.form.querySelector('input[type=password]'):document.querySelector('input[type=password]');
    if(pw)showFillPill(el,pw);
  }}
}},true);
document.addEventListener('mousedown',function(e){{
  if(pill&&!pill.contains(e.target)&&e.target.tagName!=='INPUT'){{pill.remove();pill=null;}}
}},true);
}})();"#
        ))
    }
}

fn json_escape(s: &str) -> String {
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

fn normalize_origin(raw_url: &str) -> Option<String> {
    let trimmed = raw_url.trim();
    let lower = trimmed.to_ascii_lowercase();
    let (scheme, rest) = if let Some(r) = lower.strip_prefix("https://") {
        ("https", r)
    } else {
        let r = lower.strip_prefix("http://")?;
        ("http", r)
    };
    let host_port = rest.split(['/', '?', '#']).next()?.trim();
    if host_port.is_empty() {
        return None;
    }
    Some(format!("{scheme}://{host_port}"))
}

pub fn parse_passwords_csv(raw: &str) -> Result<Vec<SavedPassword>, String> {
    let clean = raw.trim_start_matches('\u{FEFF}');
    let rows = parse_csv_rows(clean);
    if rows.is_empty() {
        return Err("CSV file is empty.".to_string());
    }
    let header: Vec<String> = rows[0]
        .iter()
        .map(|s| s.trim().to_ascii_lowercase())
        .collect();
    let url_col = header
        .iter()
        .position(|h| h == "url" || h == "origin" || h == "website");
    let user_col = header
        .iter()
        .position(|h| h == "username" || h == "user" || h == "login");
    let pass_col = header.iter().position(|h| h == "password" || h == "pass");
    let name_col = header.iter().position(|h| h == "name" || h == "title");

    let (Some(u_i), Some(usr_i), Some(pw_i)) = (url_col, user_col, pass_col) else {
        return Err(
            "CSV header must include url, username, and password columns (Brave/Chrome/Edge export format)."
                .to_string(),
        );
    };

    let mut out = Vec::new();
    for row in rows.iter().skip(1) {
        let raw_url = row.get(u_i).map(String::as_str).unwrap_or("");
        let Some(origin) = normalize_origin(raw_url) else {
            continue;
        };
        let username = row
            .get(usr_i)
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        let password = row.get(pw_i).cloned().unwrap_or_default();
        if password.is_empty() {
            continue;
        }
        let name = name_col
            .and_then(|idx| row.get(idx))
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| origin.clone());
        out.push(SavedPassword {
            origin,
            name,
            username,
            password,
        });
    }
    Ok(out)
}

fn parse_csv_rows(input: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut cell = String::new();
    let mut in_quotes = false;
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if in_quotes {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    cell.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                cell.push(ch);
            }
        } else {
            match ch {
                '"' => in_quotes = true,
                ',' => {
                    row.push(std::mem::take(&mut cell));
                }
                '\r' => {
                    if chars.peek() == Some(&'\n') {
                        chars.next();
                    }
                    row.push(std::mem::take(&mut cell));
                    if row.iter().any(|c| !c.is_empty()) {
                        rows.push(std::mem::take(&mut row));
                    } else {
                        row.clear();
                    }
                }
                '\n' => {
                    row.push(std::mem::take(&mut cell));
                    if row.iter().any(|c| !c.is_empty()) {
                        rows.push(std::mem::take(&mut row));
                    } else {
                        row.clear();
                    }
                }
                _ => cell.push(ch),
            }
        }
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        if row.iter().any(|c| !c.is_empty()) {
            rows.push(row);
        }
    }
    rows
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
        .collect()
}

fn serialize_passwords(entries: &[SavedPassword]) -> String {
    let mut out = String::from("KITBW_PASSWORDS_V1\n");
    for e in entries {
        out.push_str(&format!(
            "{}\t{}\t{}\t{}\n",
            clean_field(&e.origin),
            clean_field(&e.name),
            clean_field(&e.username),
            clean_field(&e.password)
        ));
    }
    out
}

fn deserialize_passwords(raw: &str) -> Vec<SavedPassword> {
    let mut lines = raw.lines();
    if lines.next() != Some("KITBW_PASSWORDS_V1") {
        return Vec::new();
    }
    let mut out = Vec::new();
    for line in lines.take(MAX_SAVED_PASSWORDS) {
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() < 4 {
            continue;
        }
        out.push(SavedPassword {
            origin: cols[0].to_string(),
            name: cols[1].to_string(),
            username: cols[2].to_string(),
            password: cols[3].to_string(),
        });
    }
    out
}

#[repr(C)]
struct CryptoapiBlob {
    cb_data: u32,
    pb_data: *mut u8,
}

#[link(name = "crypt32")]
unsafe extern "system" {
    fn CryptProtectData(
        p_data_in: *const CryptoapiBlob,
        sz_data_descr: *const u16,
        p_optional_entropy: *const CryptoapiBlob,
        pv_reserved: *mut core::ffi::c_void,
        p_prompt_struct: *mut core::ffi::c_void,
        dw_flags: u32,
        p_data_out: *mut CryptoapiBlob,
    ) -> i32;
    fn CryptUnprotectData(
        p_data_in: *const CryptoapiBlob,
        ppsz_data_descr: *mut *mut u16,
        p_optional_entropy: *const CryptoapiBlob,
        pv_reserved: *mut core::ffi::c_void,
        p_prompt_struct: *mut core::ffi::c_void,
        dw_flags: u32,
        p_data_out: *mut CryptoapiBlob,
    ) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LocalFree(hmem: *mut core::ffi::c_void) -> *mut core::ffi::c_void;
}

fn dpapi_protect(plain: &[u8]) -> Result<Vec<u8>, String> {
    let mut in_buf = plain.to_vec();
    let in_blob = CryptoapiBlob {
        cb_data: in_buf.len() as u32,
        pb_data: in_buf.as_mut_ptr(),
    };
    let mut out_blob = CryptoapiBlob {
        cb_data: 0,
        pb_data: std::ptr::null_mut(),
    };
    let ok = unsafe {
        CryptProtectData(
            &in_blob,
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            0x01, // CRYPTPROTECT_UI_FORBIDDEN
            &mut out_blob,
        )
    };
    if ok == 0 || out_blob.pb_data.is_null() {
        return Err("CryptProtectData failed.".to_string());
    }
    let slice = unsafe { std::slice::from_raw_parts(out_blob.pb_data, out_blob.cb_data as usize) };
    let res = slice.to_vec();
    unsafe {
        LocalFree(out_blob.pb_data.cast());
    }
    Ok(res)
}

fn dpapi_unprotect(cipher: &[u8]) -> Result<Vec<u8>, String> {
    let mut in_buf = cipher.to_vec();
    let in_blob = CryptoapiBlob {
        cb_data: in_buf.len() as u32,
        pb_data: in_buf.as_mut_ptr(),
    };
    let mut out_blob = CryptoapiBlob {
        cb_data: 0,
        pb_data: std::ptr::null_mut(),
    };
    let ok = unsafe {
        CryptUnprotectData(
            &in_blob,
            std::ptr::null_mut(),
            std::ptr::null(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            0x01,
            &mut out_blob,
        )
    };
    if ok == 0 || out_blob.pb_data.is_null() {
        return Err("CryptUnprotectData failed.".to_string());
    }
    let slice = unsafe { std::slice::from_raw_parts(out_blob.pb_data, out_blob.cb_data as usize) };
    let res = slice.to_vec();
    unsafe {
        LocalFree(out_blob.pb_data.cast());
    }
    Ok(res)
}

fn save_passwords_dpapi(profile_dir: &Path, entries: &[SavedPassword]) -> Result<(), String> {
    fs::create_dir_all(profile_dir).map_err(|e| format!("Failed to create profile dir: {e}"))?;
    let plain = serialize_passwords(entries);
    let cipher = dpapi_protect(plain.as_bytes())?;
    let tmp = profile_dir.join("kitbw_passwords_v1.dpapi.tmp");
    let dst = profile_dir.join(PASSWORDS_FILE_NAME);
    fs::write(&tmp, &cipher).map_err(|e| format!("Failed to write temp passwords: {e}"))?;
    fs::rename(&tmp, &dst).map_err(|e| format!("Failed to commit passwords: {e}"))?;
    Ok(())
}

fn load_passwords_dpapi(profile_dir: &Path) -> Result<Vec<SavedPassword>, String> {
    let path = profile_dir.join(PASSWORDS_FILE_NAME);
    let cipher = fs::read(&path).map_err(|e| e.to_string())?;
    let plain = dpapi_unprotect(&cipher)?;
    let text = String::from_utf8(plain).map_err(|e| e.to_string())?;
    Ok(deserialize_passwords(&text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_csv_password_import_and_dpapi_roundtrip() {
        let csv = "\u{FEFF}name,url,username,password,note\nGitHub,https://github.com/login,alice,\"s3cr,et\"\"1\",work\nExample,http://example.com:8080/,bob,pass123,\nBad,ftp://files.local,x,y,\n";
        let tmp = std::env::temp_dir().join("kitbw_pw_test_roundtrip");
        let _ = fs::remove_dir_all(&tmp);

        let mut store = PasswordStore::new();
        let count = store.import_csv(&tmp, csv).expect("import csv ok");
        assert_eq!(count, 2);
        assert_eq!(store.entries().len(), 2);
        assert_eq!(store.entries()[0].origin, "https://github.com");
        assert_eq!(store.entries()[0].password, "s3cr,et\"1");

        let mut store2 = PasswordStore::new();
        store2.ensure_loaded(&tmp);
        assert_eq!(store2.entries(), store.entries());
        assert!(
            store2
                .build_autofill_script_for_url("https://gist.github.com/auth")
                .is_some()
        );
        assert!(
            store2
                .build_autofill_script_for_url("https://unrelated.org/")
                .is_none()
        );
        let _ = fs::remove_dir_all(&tmp);
    }
}
