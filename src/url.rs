use std::fmt::Write;

use crate::settings::{CustomSearchEngine, SearchEngine};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NavigationAction {
    BlankNewTab,
    NavigateUrl(String),
    SearchQuery { query: String, url: String },
    RejectedScheme(String),
}

/// Percent-encodes a query string per RFC 3986 unreserved characters (or `+` for space).
pub fn encode_query_component(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 8);
    for byte in input.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            b' ' => out.push('+'),
            _ => {
                let _ = write!(out, "%{byte:02X}");
            }
        }
    }
    out
}

/// Classifies raw user input from the address bar or new-tab search box using the default search provider.
#[cfg(test)]
pub fn classify_user_input(raw: &str, prefer_search: bool) -> NavigationAction {
    classify_user_input_with_engine(raw, prefer_search, SearchEngine::default())
}

/// Classifies raw user input from the address bar or new-tab search box using the selected `SearchEngine`.
/// - `prefer_search`: when true (from the centered new-tab search box unless an explicit `http(s)://` URL is entered),
///   treats bare domain-like text as a search query for `search_engine`.
///   Explicit `http://` and `https://` URLs navigate directly as before, bare domains/localhost/IPs without spaces
///   navigate directly when `prefer_search` is false, and all other text is encoded into `search_engine.query_url_template()`.
pub fn classify_user_input_with_engine(
    raw: &str,
    prefer_search: bool,
    search_engine: SearchEngine,
) -> NavigationAction {
    classify_user_input_with_engines(raw, prefer_search, search_engine, &[])
}

pub fn format_custom_search_url(url_template: &str, query: &str) -> String {
    let encoded = encode_query_component(query);
    url_template
        .replace("{query}", &encoded)
        .replace("%s", &encoded)
}

pub fn is_safe_local_preview_file_url(url: &str) -> bool {
    let trimmed = url.trim();
    let lower = trimmed.to_ascii_lowercase();
    if !lower.starts_with("file:///") {
        return false;
    }
    let path_part = lower.split(['?', '#']).next().unwrap_or("");
    const SAFE_EXTS: [&str; 20] = [
        ".pdf", ".png", ".jpg", ".jpeg", ".webp", ".gif", ".svg", ".bmp", ".ico", ".txt", ".md",
        ".json", ".xml", ".html", ".htm", ".mp4", ".webm", ".mp3", ".wav", ".ogg",
    ];
    SAFE_EXTS.iter().any(|ext| path_part.ends_with(ext))
}

pub fn path_to_file_url(path: &std::path::Path) -> Option<String> {
    let abs = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let s = abs.to_string_lossy();
    let clean = s.strip_prefix(r"\\?\").unwrap_or(&s).replace('\\', "/");
    let encoded: String = clean
        .chars()
        .map(|c| match c {
            ' ' => "%20".to_string(),
            '#' => "%23".to_string(),
            '?' => "%3F".to_string(),
            '%' => "%25".to_string(),
            _ => c.to_string(),
        })
        .collect();
    let url = if encoded.starts_with('/') {
        format!("file://{encoded}")
    } else {
        format!("file:///{encoded}")
    };
    if is_safe_local_preview_file_url(&url) {
        Some(url)
    } else {
        None
    }
}

pub fn classify_user_input_with_engines(
    raw: &str,
    prefer_search: bool,
    search_engine: SearchEngine,
    custom_engines: &[CustomSearchEngine],
) -> NavigationAction {
    let search_template = search_engine.query_url_template();
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("about:newtab") {
        return NavigationAction::BlankNewTab;
    }

    if let Some(inner) = trimmed
        .strip_prefix("view-source:")
        .or_else(|| trimmed.strip_prefix("VIEW-SOURCE:"))
    {
        let inner_trimmed = inner.trim();
        let lower_inner = inner_trimmed.to_ascii_lowercase();
        if (lower_inner.starts_with("http://") || lower_inner.starts_with("https://"))
            && inner_trimmed
                .split_once("://")
                .is_some_and(|(_, r)| !r.trim().is_empty())
        {
            return NavigationAction::NavigateUrl(format!("view-source:{inner_trimmed}"));
        }
        return NavigationAction::RejectedScheme("view-source".to_string());
    }

    if let Some((scheme, rest)) = trimmed.split_once("://") {
        let lower_scheme = scheme.to_ascii_lowercase();
        if lower_scheme == "http" || lower_scheme == "https" {
            if rest.trim().is_empty() {
                return NavigationAction::SearchQuery {
                    query: trimmed.to_string(),
                    url: format!("{search_template}{}", encode_query_component(trimmed)),
                };
            }
            return NavigationAction::NavigateUrl(trimmed.to_string());
        }
        if lower_scheme == "file" && is_safe_local_preview_file_url(trimmed) {
            return NavigationAction::NavigateUrl(trimmed.to_string());
        }
        if !trimmed.contains(char::is_whitespace)
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
        {
            return NavigationAction::RejectedScheme(lower_scheme);
        }
    }

    let lower = trimmed.to_ascii_lowercase();
    for forbidden in ["javascript:", "file:", "data:", "vbscript:", "ms-appx:"] {
        if lower.starts_with(forbidden) {
            let scheme = forbidden.trim_end_matches(':').to_string();
            return NavigationAction::RejectedScheme(scheme);
        }
    }

    if !prefer_search && looks_like_bare_host_or_url(trimmed) {
        return NavigationAction::NavigateUrl(format!("https://{trimmed}"));
    }

    if let Some((first_word, rest)) = trimmed.split_once(char::is_whitespace) {
        let query_rest = rest.trim();
        if !query_rest.is_empty()
            && let Some(engine) = custom_engines
                .iter()
                .find(|e| e.keyword.eq_ignore_ascii_case(first_word))
        {
            return NavigationAction::SearchQuery {
                query: query_rest.to_string(),
                url: format_custom_search_url(&engine.url_template, query_rest),
            };
        }
    }

    NavigationAction::SearchQuery {
        query: trimmed.to_string(),
        url: format!("{search_template}{}", encode_query_component(trimmed)),
    }
}

fn looks_like_bare_host_or_url(text: &str) -> bool {
    if text.contains(char::is_whitespace) {
        return false;
    }
    let host_port = text.split(['/', '?', '#']).next().unwrap_or(text);
    if host_port.is_empty() {
        return false;
    }
    let host = host_port.split(':').next().unwrap_or(host_port);
    if host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    if host.contains('.')
        && !host.starts_with('.')
        && !host.ends_with('.')
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'))
    {
        let tld = host.rsplit('.').next().unwrap_or("");
        return tld.len() >= 2 && tld.chars().all(|c| c.is_ascii_alphabetic())
            || host.chars().all(|c| c.is_ascii_digit() || c == '.');
    }
    false
}

/// Derives a concise tab title from a URL before the document title arrives.
pub fn fallback_title_for_url(url: &str) -> String {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return "New Tab".to_string();
    }
    let without_scheme = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .unwrap_or(trimmed);
    let host = without_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or(without_scheme);
    if host.is_empty() {
        trimmed.to_string()
    } else {
        host.to_string()
    }
}

pub fn should_fetch_live_search_suggestions(query: &str, is_private: bool) -> bool {
    if is_private {
        return false;
    }
    let trimmed = query.trim();
    if trimmed.chars().count() < 2 {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.contains("://")
        || lower.contains('/')
        || lower.contains('\\')
        || lower.contains('@')
        || lower.starts_with("localhost")
        || lower.starts_with("127.")
        || lower.starts_with("[::1]")
        || lower.starts_with("kitbw:")
        || lower.starts_with("about:")
    {
        return false;
    }
    true
}

pub fn build_search_suggest_url(query: &str, engine: SearchEngine) -> String {
    let encoded = encode_query_component(query.trim());
    match engine {
        SearchEngine::Google => {
            format!("https://suggestqueries.google.com/complete/search?client=firefox&q={encoded}")
        }
        SearchEngine::DuckDuckGo => format!("https://duckduckgo.com/ac/?q={encoded}&type=list"),
        SearchEngine::Bing => format!("https://api.bing.com/osjson.aspx?query={encoded}"),
    }
}

pub fn decode_query_component(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
        } else if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(h), Some(l)) = (
                (bytes[i + 1] as char).to_digit(16),
                (bytes[i + 2] as char).to_digit(16),
            )
        {
            out.push(((h << 4) | l) as u8);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).to_string()
}

pub fn extract_search_query_from_url(url: &str) -> Option<String> {
    let lower = url.to_ascii_lowercase();
    let is_search_host = lower.contains("google.")
        || lower.contains("duckduckgo.com")
        || lower.contains("bing.com")
        || lower.contains("search.brave.com")
        || lower.contains("ecosia.org");
    if !is_search_host {
        return None;
    }
    let (_, query_part) = url.split_once('?')?;
    let query_part = query_part.split('#').next().unwrap_or(query_part);
    for pair in query_part.split('&') {
        if let Some((k, v)) = pair.split_once('=')
            && k.eq_ignore_ascii_case("q")
        {
            let decoded = decode_query_component(v).trim().to_string();
            if !decoded.is_empty() {
                return Some(decoded);
            }
        }
    }
    None
}

pub fn parse_opensearch_suggestions(body: &str, max: usize) -> Vec<String> {
    let mut out = Vec::new();
    let Some(first_arr) = body.find('[') else {
        return out;
    };
    let rest = &body[first_arr + 1..];
    let Some(second_arr) = rest.find('[') else {
        return out;
    };
    let mut chars = rest[second_arr + 1..].chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == ']' {
            break;
        }
        if ch == '"' {
            let mut item = String::new();
            while let Some(c) = chars.next() {
                if c == '\\' {
                    if let Some(esc) = chars.next() {
                        match esc {
                            '"' => item.push('"'),
                            '\\' => item.push('\\'),
                            '/' => item.push('/'),
                            'n' => item.push(' '),
                            't' => item.push(' '),
                            'u' => {
                                let mut hex = String::new();
                                for _ in 0..4 {
                                    if let Some(hc) = chars.next() {
                                        hex.push(hc);
                                    }
                                }
                                if let Ok(code) = u32::from_str_radix(&hex, 16)
                                    && let Some(uc) = char::from_u32(code)
                                {
                                    item.push(uc);
                                }
                            }
                            other => item.push(other),
                        }
                    }
                } else if c == '"' {
                    break;
                } else {
                    item.push(c);
                }
            }
            let clean = item.trim().to_string();
            if !clean.is_empty() && !out.iter().any(|e: &String| e.eq_ignore_ascii_case(&clean)) {
                out.push(clean);
                if out.len() >= max {
                    break;
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_explicit_http_and_https() {
        assert_eq!(
            classify_user_input("https://example.com/path?a=1", false),
            NavigationAction::NavigateUrl("https://example.com/path?a=1".to_string())
        );
        assert_eq!(
            classify_user_input("http://localhost:8080/test", true),
            NavigationAction::NavigateUrl("http://localhost:8080/test".to_string())
        );
    }

    #[test]
    fn test_bare_domain_vs_search() {
        assert_eq!(
            classify_user_input("example.com", false),
            NavigationAction::NavigateUrl("https://example.com".to_string())
        );
        assert_eq!(
            classify_user_input("rust windows crate tutorial", false),
            NavigationAction::SearchQuery {
                query: "rust windows crate tutorial".to_string(),
                url: "https://www.bing.com/search?q=rust+windows+crate+tutorial".to_string(),
            }
        );
    }

    #[test]
    fn test_query_encoding_special_characters() {
        assert_eq!(
            classify_user_input("c++ & rust 100% fast?", true),
            NavigationAction::SearchQuery {
                query: "c++ & rust 100% fast?".to_string(),
                url: "https://www.bing.com/search?q=c%2B%2B+%26+rust+100%25+fast%3F".to_string(),
            }
        );
    }

    #[test]
    fn test_rejected_schemes() {
        assert_eq!(
            classify_user_input("javascript:alert(1)", false),
            NavigationAction::RejectedScheme("javascript".to_string())
        );
        assert_eq!(
            classify_user_input("file:///C:/Windows/System32", false),
            NavigationAction::RejectedScheme("file".to_string())
        );
    }

    #[test]
    fn test_search_engines_and_unicode_encoding() {
        let query = "KitBW Türkçe & 日本語 検索";
        let expected_encoded =
            "KitBW+T%C3%BCrk%C3%A7e+%26+%E6%97%A5%E6%9C%AC%E8%AA%9E+%E6%A4%9C%E7%B4%A2";

        assert_eq!(
            classify_user_input_with_engine(query, false, SearchEngine::DuckDuckGo),
            NavigationAction::SearchQuery {
                query: query.to_string(),
                url: format!("https://duckduckgo.com/?q={expected_encoded}"),
            }
        );
        assert_eq!(
            classify_user_input_with_engine(query, true, SearchEngine::Google),
            NavigationAction::SearchQuery {
                query: query.to_string(),
                url: format!("https://www.google.com/search?q={expected_encoded}"),
            }
        );
        assert_eq!(
            classify_user_input_with_engine(query, false, SearchEngine::Bing),
            NavigationAction::SearchQuery {
                query: query.to_string(),
                url: format!("https://www.bing.com/search?q={expected_encoded}"),
            }
        );
        // Direct HTTP(S) navigation works identically across all selected search engines
        assert_eq!(
            classify_user_input_with_engine(
                "https://example.org/docs?q=1",
                true,
                SearchEngine::Google
            ),
            NavigationAction::NavigateUrl("https://example.org/docs?q=1".to_string())
        );
    }

    #[test]
    fn test_custom_search_engine_keyword_matching() {
        let engines = vec![
            CustomSearchEngine {
                name: "YouTube".to_string(),
                keyword: "yt".to_string(),
                url_template: "https://www.youtube.com/results?search_query={query}".to_string(),
            },
            CustomSearchEngine {
                name: "Wikipedia".to_string(),
                keyword: "wiki".to_string(),
                url_template: "https://en.wikipedia.org/w/index.php?search={query}".to_string(),
            },
        ];

        assert_eq!(
            classify_user_input_with_engines("yt rust lang", false, SearchEngine::Bing, &engines),
            NavigationAction::SearchQuery {
                query: "rust lang".to_string(),
                url: "https://www.youtube.com/results?search_query=rust+lang".to_string(),
            }
        );
        assert_eq!(
            classify_user_input_with_engines("WIKI   WebView2", true, SearchEngine::Bing, &engines),
            NavigationAction::SearchQuery {
                query: "WebView2".to_string(),
                url: "https://en.wikipedia.org/w/index.php?search=WebView2".to_string(),
            }
        );
        // Normal query without keyword still uses default engine
        assert_eq!(
            classify_user_input_with_engines("rust lang", false, SearchEngine::Bing, &engines),
            NavigationAction::SearchQuery {
                query: "rust lang".to_string(),
                url: "https://www.bing.com/search?q=rust+lang".to_string(),
            }
        );
        // Direct URL still navigates directly
        assert_eq!(
            classify_user_input_with_engines(
                "https://yt.example.com",
                false,
                SearchEngine::Bing,
                &engines
            ),
            NavigationAction::NavigateUrl("https://yt.example.com".to_string())
        );
    }

    #[test]
    fn test_search_suggest_privacy_urls_and_opensearch_parser() {
        assert!(should_fetch_live_search_suggestions("te", false));
        assert!(!should_fetch_live_search_suggestions("t", false));
        assert!(!should_fetch_live_search_suggestions("te", true));
        assert!(!should_fetch_live_search_suggestions(
            "https://example.com",
            false
        ));
        assert!(!should_fetch_live_search_suggestions(
            "127.0.0.1:8080",
            false
        ));
        assert!(!should_fetch_live_search_suggestions("user@host", false));

        assert_eq!(
            build_search_suggest_url("te st", SearchEngine::Google),
            "https://suggestqueries.google.com/complete/search?client=firefox&q=te+st"
        );
        assert_eq!(
            build_search_suggest_url("rust", SearchEngine::DuckDuckGo),
            "https://duckduckgo.com/ac/?q=rust&type=list"
        );
        assert_eq!(
            build_search_suggest_url("rust", SearchEngine::Bing),
            "https://api.bing.com/osjson.aspx?query=rust"
        );

        let body = r#"["te",["technopat","temp mail","tesco \"uk\"","te\\st"]]"#;
        let parsed = parse_opensearch_suggestions(body, 6);
        assert_eq!(
            parsed,
            vec!["technopat", "temp mail", "tesco \"uk\"", "te\\st"]
        );

        assert_eq!(
            extract_search_query_from_url("https://www.google.com/search?q=temp+mail&oq=temp"),
            Some("temp mail".to_string())
        );
        assert_eq!(
            extract_search_query_from_url("https://duckduckgo.com/?q=kitbrowser%20win32"),
            Some("kitbrowser win32".to_string())
        );
        assert_eq!(
            extract_search_query_from_url("https://github.com/luqisdev/KitBrowser"),
            None
        );
    }

    #[test]
    fn test_view_source_scheme_handling() {
        assert_eq!(
            classify_user_input("view-source:https://example.com/page", false),
            NavigationAction::NavigateUrl("view-source:https://example.com/page".to_string())
        );
        assert_eq!(
            classify_user_input("view-source:http://127.0.0.1:8080/", true),
            NavigationAction::NavigateUrl("view-source:http://127.0.0.1:8080/".to_string())
        );
        assert_eq!(
            classify_user_input("view-source:file:///C:/secret.txt", false),
            NavigationAction::RejectedScheme("view-source".to_string())
        );
    }

    #[test]
    fn test_safe_local_preview_file_urls() {
        assert_eq!(
            classify_user_input("file:///C:/docs/manual.pdf", false),
            NavigationAction::NavigateUrl("file:///C:/docs/manual.pdf".to_string())
        );
        assert_eq!(
            classify_user_input("file:///C:/pics/photo.png", false),
            NavigationAction::NavigateUrl("file:///C:/pics/photo.png".to_string())
        );
        assert_eq!(
            classify_user_input("file:///C:/bin/app.exe", false),
            NavigationAction::RejectedScheme("file".to_string())
        );
        assert_eq!(
            path_to_file_url(std::path::Path::new(r"C:\docs\my file.pdf")),
            Some("file:///C:/docs/my%20file.pdf".to_string())
        );
        assert_eq!(
            path_to_file_url(std::path::Path::new(r"C:\bin\app.exe")),
            None
        );
    }

    #[test]
    fn test_custom_search_percent_s_and_query_placeholder() {
        assert_eq!(
            format_custom_search_url("https://example.com/search?q=%s", "rust lang"),
            "https://example.com/search?q=rust+lang"
        );
        assert_eq!(
            format_custom_search_url("https://example.com/search?q={query}", "rust lang"),
            "https://example.com/search?q=rust+lang"
        );
    }
}
