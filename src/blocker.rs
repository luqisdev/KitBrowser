use std::collections::HashSet;

pub const BLOCKER_RULES_TEXT: &str = include_str!("../assets/legal/kitbrowser-blocklist-v1.txt");
#[allow(dead_code)]
pub const BLOCKER_RULES_VERSION: &str = "1.0.0";
#[allow(dead_code)]
pub const BLOCKER_RULES_LICENSE: &str = "GPL-3.0-only";

#[derive(Debug, Clone)]
pub struct BlockerRuleSet {
    blocked_domains: HashSet<String>,
    exception_domains: HashSet<String>,
    path_substrings: Vec<String>,
}

impl BlockerRuleSet {
    pub fn from_filter_text(text: &str) -> Self {
        let mut blocked_domains = HashSet::new();
        let mut exception_domains = HashSet::new();
        let mut path_substrings = Vec::new();

        for raw_line in text.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('!') || line.starts_with('[') {
                continue;
            }
            if let Some(rest) = line.strip_prefix("@@||") {
                if let Some(dom) = rest.strip_suffix('^') {
                    let clean = dom.trim().to_ascii_lowercase();
                    if !clean.is_empty() {
                        exception_domains.insert(clean);
                    }
                }
                continue;
            }
            if let Some(rest) = line.strip_prefix("||") {
                if let Some(dom) = rest.strip_suffix('^') {
                    let clean = dom.trim().to_ascii_lowercase();
                    if !clean.is_empty() {
                        blocked_domains.insert(clean);
                    }
                }
                continue;
            }
            if line.starts_with('/') && line.len() > 1 {
                path_substrings.push(line.to_ascii_lowercase());
            }
        }

        Self {
            blocked_domains,
            exception_domains,
            path_substrings,
        }
    }

    pub fn bundled() -> Self {
        Self::from_filter_text(BLOCKER_RULES_TEXT)
    }

    #[allow(dead_code)]
    pub fn rule_count(&self) -> usize {
        self.blocked_domains.len() + self.exception_domains.len() + self.path_substrings.len()
    }

    pub fn matches_request(&self, request_url: &str) -> bool {
        let Some((host, path_and_query)) = split_host_and_path(request_url) else {
            return false;
        };
        if host_matches_set(&host, &self.exception_domains) {
            return false;
        }
        if host_matches_set(&host, &self.blocked_domains) {
            return true;
        }
        let lower_pq = path_and_query.to_ascii_lowercase();
        self.path_substrings.iter().any(|p| lower_pq.contains(p))
    }
}

#[derive(Debug, Clone)]
pub struct BlockerEngine {
    pub enabled: bool,
    pub site_exceptions: HashSet<String>,
    pub rules: BlockerRuleSet,
}

impl BlockerEngine {
    pub fn new(enabled: bool, exceptions: &[String]) -> Self {
        let site_exceptions = exceptions
            .iter()
            .filter_map(|s| normalize_site_key(s))
            .collect();
        Self {
            enabled,
            site_exceptions,
            rules: BlockerRuleSet::bundled(),
        }
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    pub fn set_exceptions(&mut self, exceptions: &[String]) {
        self.site_exceptions = exceptions
            .iter()
            .filter_map(|s| normalize_site_key(s))
            .collect();
    }

    pub fn is_site_excepted(&self, page_url_or_origin: &str) -> bool {
        normalize_site_key(page_url_or_origin)
            .is_some_and(|key| self.site_exceptions.contains(&key))
    }

    pub fn should_block_request(
        &self,
        active_page_url: Option<&str>,
        request_url: &str,
        is_document: bool,
    ) -> bool {
        if !self.enabled || is_document {
            return false;
        }
        let lower = request_url.trim().to_ascii_lowercase();
        if !(lower.starts_with("http://") || lower.starts_with("https://")) {
            return false;
        }
        if let Some(page) = active_page_url
            && self.is_site_excepted(page)
        {
            return false;
        }
        self.rules.matches_request(request_url)
    }
}

pub fn normalize_site_key(url_or_origin: &str) -> Option<String> {
    let trimmed = url_or_origin.trim();
    let lower = trimmed.to_ascii_lowercase();
    let rest = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"))
        .unwrap_or(lower.as_str());
    let host_port = rest.split('/').next().unwrap_or("");
    let host = if host_port.starts_with('[') {
        host_port
            .split(']')
            .next()
            .map(|h| format!("{h}]"))
            .unwrap_or_default()
    } else {
        host_port.split(':').next().unwrap_or("").to_string()
    };
    if host.is_empty() { None } else { Some(host) }
}

fn split_host_and_path(url: &str) -> Option<(String, &str)> {
    let trimmed = url.trim();
    let lower = trimmed.to_ascii_lowercase();
    let offset = if lower.starts_with("https://") {
        8
    } else if lower.starts_with("http://") {
        7
    } else {
        return None;
    };
    let rest = &trimmed[offset..];
    let (host_port, pq) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    let host = host_port
        .split(':')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if host.is_empty() {
        None
    } else {
        Some((host, pq))
    }
}

fn host_matches_set(host: &str, set: &HashSet<String>) -> bool {
    let mut cur = host;
    loop {
        if set.contains(cur) {
            return true;
        }
        match cur.find('.') {
            Some(dot) => cur = &cur[dot + 1..],
            None => return false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_blocker_rules_exceptions_and_site_bypass() {
        let mut engine = BlockerEngine::new(true, &[]);
        assert!(engine.rules.rule_count() > 20);

        // Domain & subdomain blocking
        assert!(engine.should_block_request(
            Some("https://example.com/article"),
            "https://sub.doubleclick.net/ad.js",
            false
        ));
        // Path substring blocking
        assert!(engine.should_block_request(
            Some("https://example.com/article"),
            "http://127.0.0.1:8080/ads/telemetry.js?v=1",
            false
        ));
        // Top-level document is never blocked
        assert!(!engine.should_block_request(
            Some("https://example.com/"),
            "https://doubleclick.net/",
            true
        ));
        // Normal page resources are allowed
        assert!(!engine.should_block_request(
            Some("https://example.com/"),
            "https://example.com/app.js",
            false
        ));

        // Site-specific exception bypasses blocking for that site only
        engine.set_exceptions(&["example.com".to_string()]);
        assert!(!engine.should_block_request(
            Some("https://example.com/article"),
            "https://sub.doubleclick.net/ad.js",
            false
        ));
        assert!(engine.should_block_request(
            Some("https://other.org/article"),
            "https://sub.doubleclick.net/ad.js",
            false
        ));
    }
}
