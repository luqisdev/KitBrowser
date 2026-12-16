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
    url_template.replace("{query}", &encoded)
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
}
