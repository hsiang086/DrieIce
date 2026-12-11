use std::net::{Ipv4Addr, Ipv6Addr};
use url::Url;

use crate::core::config::{SearchEngine, DEFAULT_SEARCH_TEMPLATE};

/// Result of matching a leading `@engine` search bang against configured engines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EngineMatch<'a> {
    pub engine: &'a SearchEngine,
    pub query: &'a str,
}

/// Matches a leading `@trigger` or `@alias` token (case-insensitive) against `engines`.
///
/// Requires `'@'` at index 0 after trimming leading whitespace so email addresses
/// like `alice@example.com` are never treated as search bangs.
pub fn match_search_engine<'a>(
    input: &'a str,
    engines: &'a [SearchEngine],
) -> Option<EngineMatch<'a>> {
    let trimmed = input.trim_start();
    let rest = trimmed.strip_prefix('@')?;
    let (token, query) = match rest.find(char::is_whitespace) {
        Some(idx) => (&rest[..idx], rest[idx..].trim()),
        None => (rest, ""),
    };
    if token.is_empty() {
        return None;
    }

    let engine = engines.iter().find(|eng| {
        eng.trigger.eq_ignore_ascii_case(token)
            || eng
                .aliases
                .iter()
                .any(|alias| alias.eq_ignore_ascii_case(token))
    })?;

    Some(EngineMatch { engine, query })
}

/// Resolves user omnibar input with `@engine` bang expansion before falling back to
/// standard URL/search resolution (`resolve_input`).
pub fn resolve_input_with_engines(
    input: &str,
    default_search_template: &str,
    engines: &[SearchEngine],
) -> String {
    if let Some(matched) = match_search_engine(input, engines) {
        let q = matched.query.trim();
        if q.is_empty() {
            if !matched.engine.home_url.trim().is_empty() {
                return matched.engine.home_url.clone();
            }
            return resolve_input(input, default_search_template);
        }
        return build_search_url(q, &matched.engine.url_template);
    }
    resolve_input(input, default_search_template)
}

const DIRECT_COLON_SCHEMES: &[&str] = &[
    "about:",
    "data:",
    "mailto:",
    "tel:",
    "javascript:",
    "blob:",
    "view-source:",
];

/// Resolves user omnibar input into a navigable URL string.
///
/// Handles:
/// - Explicit URL schemes (`https://`, `http://`, `file://`, `about:`, `data:`, etc.)
/// - `localhost` and `localhost:port/path` -> `http://...`
/// - IPv4 and bracketed IPv6 addresses (with optional `:port` and path) -> `http://...`
/// - Bare domain names (e.g. `example.com`, `docs.rs/objc2`) -> `https://...`
/// - Free-text search queries -> percent-encoded into `search_template`
pub fn resolve_input(input: &str, search_template: &str) -> String {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return "about:blank".to_string();
    }

    let lower = trimmed.to_ascii_lowercase();

    // 1. Direct non-hierarchical schemes (e.g. about:blank, data:..., mailto:...).
    if DIRECT_COLON_SCHEMES.iter().any(|s| lower.starts_with(s)) {
        return trimmed.to_string();
    }

    // 2. Explicit scheme with `://` (http://, https://, file://, ftp://, ws://, etc.).
    if trimmed.contains("://") && !trimmed.chars().any(char::is_whitespace) {
        if let Ok(parsed) = Url::parse(trimmed) {
            return parsed.to_string();
        }
    }

    // Any remaining whitespace means this is a search query, not a host/domain.
    if trimmed.chars().any(char::is_whitespace) {
        return build_search_url(trimmed, search_template);
    }

    // 3. Extract authority (host[:port]) before path/query/fragment.
    let authority = extract_authority(trimmed);
    if authority.is_empty() {
        return build_search_url(trimmed, search_template);
    }

    // 4. Localhost (`localhost`, `localhost:3000`, `localhost:8080/api`).
    if is_localhost_authority(authority) {
        let candidate = format!("http://{trimmed}");
        if Url::parse(&candidate).is_ok() {
            return candidate;
        }
    }

    // 5. IPv4 or bracketed IPv6 (`127.0.0.1`, `192.168.1.1:8080/x`, `[::1]:8000`).
    if is_ip_authority(authority) {
        let candidate = format!("http://{trimmed}");
        if Url::parse(&candidate).is_ok() {
            return candidate;
        }
    }

    // 6. Bare domain (`example.com`, `sub.domain.co.uk/path`, `rust-lang.org:443`).
    if is_bare_domain_authority(authority) {
        let candidate = format!("https://{trimmed}");
        if Url::parse(&candidate).is_ok() {
            return candidate;
        }
    }

    // 7. Fallback to search query.
    build_search_url(trimmed, search_template)
}

/// Formats a URL for minimal omnibar display.
///
/// - Returns `""` for empty input, `about:blank`, or `drieice://newtab` (`/`).
/// - Displays `drieice://system` and other non-HTTP(S) schemes as-is.
/// - Strips `https://` / `http://`, optional leading `www.` (when subdomains exist),
///   and a trailing `/` on root URLs with no query or fragment.
pub fn display_url(url: &str) -> String {
    let trimmed = url.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("about:blank") {
        return String::new();
    }

    let Ok(parsed) = Url::parse(trimmed) else {
        return trimmed.to_string();
    };

    let scheme = parsed.scheme();
    if scheme.eq_ignore_ascii_case("drieice")
        && parsed
            .host_str()
            .is_some_and(|h| h.eq_ignore_ascii_case("newtab"))
        && (parsed.path().is_empty() || parsed.path() == "/")
    {
        return String::new();
    }
    if scheme != "http" && scheme != "https" {
        return trimmed.to_string();
    }

    let Some(host) = parsed.host_str() else {
        return trimmed.to_string();
    };

    let clean_host = strip_www(host);
    let mut out = String::with_capacity(trimmed.len());
    out.push_str(clean_host);

    if let Some(port) = parsed.port() {
        out.push(':');
        out.push_str(&port.to_string());
    }

    let path = parsed.path();
    let has_query_or_frag = parsed.query().is_some() || parsed.fragment().is_some();
    if path != "/" || has_query_or_frag {
        out.push_str(path);
    }

    if let Some(q) = parsed.query() {
        out.push('?');
        out.push_str(q);
    }
    if let Some(f) = parsed.fragment() {
        out.push('#');
        out.push_str(f);
    }

    out
}

fn strip_www(host: &str) -> &str {
    if let Some(rest) = host.strip_prefix("www.") {
        // Keep `www.com` intact; only strip `www.` when at least one dot remains.
        if rest.contains('.') {
            return rest;
        }
    }
    host
}

fn extract_authority(input: &str) -> &str {
    let end = input
        .find(['/', '?', '#'])
        .unwrap_or(input.len());
    &input[..end]
}

fn split_host_port(authority: &str) -> Option<(&str, Option<u16>)> {
    if authority.starts_with('[') {
        let close = authority.find(']')?;
        let host = &authority[..=close];
        let rest = &authority[close + 1..];
        if rest.is_empty() {
            return Some((host, None));
        }
        let port_str = rest.strip_prefix(':')?;
        let port = port_str.parse::<u16>().ok()?;
        return Some((host, Some(port)));
    }

    match authority.rsplit_once(':') {
        Some((host, port_str)) if !host.contains(':') => {
            let port = port_str.parse::<u16>().ok()?;
            Some((host, Some(port)))
        }
        Some(_) => None,
        None => Some((authority, None)),
    }
}

fn is_localhost_authority(authority: &str) -> bool {
    let Some((host, _port)) = split_host_port(authority) else {
        return false;
    };
    host.eq_ignore_ascii_case("localhost")
}

fn is_ip_authority(authority: &str) -> bool {
    let Some((host, _port)) = split_host_port(authority) else {
        return false;
    };
    if host.starts_with('[') && host.ends_with(']') {
        let inner = &host[1..host.len() - 1];
        return inner.parse::<Ipv6Addr>().is_ok();
    }
    host.parse::<Ipv4Addr>().is_ok()
}

fn is_bare_domain_authority(authority: &str) -> bool {
    let Some((host, _port)) = split_host_port(authority) else {
        return false;
    };
    if host.is_empty() || host.starts_with('.') || host.ends_with('.') || !host.contains('.') {
        return false;
    }

    let labels: Vec<&str> = host.split('.').collect();
    if labels.len() < 2 {
        return false;
    }

    for label in &labels {
        if label.is_empty()
            || label.len() > 63
            || label.starts_with('-')
            || label.ends_with('-')
            || !label
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-')
        {
            return false;
        }
    }

    let tld = labels[labels.len() - 1];
    let is_alpha_tld = tld.len() >= 2 && tld.chars().all(|c| c.is_ascii_alphabetic());
    let is_punycode_tld = tld.len() > 4 && tld.to_ascii_lowercase().starts_with("xn--");
    is_alpha_tld || is_punycode_tld
}

fn build_search_url(query: &str, search_template: &str) -> String {
    let encoded = percent_encode_query(query);
    let template = if search_template.trim().is_empty() {
        DEFAULT_SEARCH_TEMPLATE
    } else {
        search_template.trim()
    };

    if template.contains("{query}") {
        template.replace("{query}", &encoded)
    } else {
        format!("{template}{encoded}")
    }
}

/// RFC 3986 percent-encoding for search query terms.
pub fn percent_encode_query(input: &str) -> String {
    let mut out = String::with_capacity(input.len() * 2);
    for &b in input.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            use std::fmt::Write;
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const DDG: &str = "https://duckduckgo.com/?q={query}";

    #[test]
    fn resolves_empty_and_schemes() {
        assert_eq!(resolve_input("", DDG), "about:blank");
        assert_eq!(resolve_input("   ", DDG), "about:blank");
        assert_eq!(resolve_input("about:blank", DDG), "about:blank");
        assert_eq!(resolve_input("https://example.com/a?b=1", DDG), "https://example.com/a?b=1");
        assert_eq!(resolve_input("http://example.com", DDG), "http://example.com/");
        assert_eq!(resolve_input("file:///Users/test/index.html", DDG), "file:///Users/test/index.html");
        assert_eq!(resolve_input("drieice://newtab", DDG), "drieice://newtab");
        assert_eq!(resolve_input("drieice://system", DDG), "drieice://system");
        assert_eq!(resolve_input("mailto:hello@example.com", DDG), "mailto:hello@example.com");
        assert_eq!(resolve_input("data:text/plain;base64,SGVsbG8=", DDG), "data:text/plain;base64,SGVsbG8=");
    }

    #[test]
    fn resolves_localhost_and_ips() {
        assert_eq!(resolve_input("localhost", DDG), "http://localhost");
        assert_eq!(resolve_input("localhost:3000", DDG), "http://localhost:3000");
        assert_eq!(resolve_input("localhost:8080/api?v=1", DDG), "http://localhost:8080/api?v=1");
        assert_eq!(resolve_input("127.0.0.1", DDG), "http://127.0.0.1");
        assert_eq!(resolve_input("192.168.1.10:9000/status", DDG), "http://192.168.1.10:9000/status");
        assert_eq!(resolve_input("[::1]:8000/test", DDG), "http://[::1]:8000/test");
        assert_eq!(resolve_input("[2001:db8::1]", DDG), "http://[2001:db8::1]");
    }

    #[test]
    fn resolves_bare_domains() {
        assert_eq!(resolve_input("example.com", DDG), "https://example.com");
        assert_eq!(resolve_input("docs.rs/objc2/latest", DDG), "https://docs.rs/objc2/latest");
        assert_eq!(resolve_input("sub.domain.co.uk/path?x=1#top", DDG), "https://sub.domain.co.uk/path?x=1#top");
        assert_eq!(resolve_input("my-server.local:8443", DDG), "https://my-server.local:8443");
    }

    #[test]
    fn resolves_search_queries_with_percent_encoding() {
        assert_eq!(
            resolve_input("rust webkit browser", DDG),
            "https://duckduckgo.com/?q=rust%20webkit%20browser"
        );
        assert_eq!(
            resolve_input("c++ & rust?", DDG),
            "https://duckduckgo.com/?q=c%2B%2B%20%26%20rust%3F"
        );
        assert_eq!(
            resolve_input("singleword", DDG),
            "https://duckduckgo.com/?q=singleword"
        );
        // Numeric decimals must not be treated as domains.
        assert_eq!(
            resolve_input("3.14", DDG),
            "https://duckduckgo.com/?q=3.14"
        );
        assert_eq!(
            resolve_input("v1.2.3", DDG),
            "https://duckduckgo.com/?q=v1.2.3"
        );
        // Invalid port falls back to search.
        assert_eq!(
            resolve_input("localhost:notaport", DDG),
            "https://duckduckgo.com/?q=localhost%3Anotaport"
        );
        // Unicode query percent-encodes UTF-8 bytes cleanly.
        assert_eq!(
            resolve_input("café", DDG),
            "https://duckduckgo.com/?q=caf%C3%A9"
        );
    }

    #[test]
    fn displays_minimal_urls() {
        assert_eq!(display_url(""), "");
        assert_eq!(display_url("about:blank"), "");
        assert_eq!(display_url("drieice://newtab"), "");
        assert_eq!(display_url("drieice://newtab/"), "");
        assert_eq!(display_url("DRIEICE://NEWTAB/"), "");
        assert_eq!(display_url("drieice://newtab?foo=1"), "");
        assert_eq!(display_url("drieice://newtab#top"), "");
        assert_eq!(display_url("drieice://newtab/?a=b#top"), "");
        assert_eq!(display_url("drieice://system"), "drieice://system");
        assert_eq!(display_url("drieice://system#concordance"), "drieice://system#concordance");
        assert_eq!(display_url("https://www.example.com/"), "example.com");
        assert_eq!(display_url("https://example.com/"), "example.com");
        assert_eq!(display_url("https://www.com/"), "www.com");
        assert_eq!(display_url("https://docs.rs/objc2/latest?q=1#sec"), "docs.rs/objc2/latest?q=1#sec");
        assert_eq!(display_url("http://localhost:3000/"), "localhost:3000");
        assert_eq!(display_url("http://localhost:3000/app"), "localhost:3000/app");
        assert_eq!(display_url("file:///tmp/test.html"), "file:///tmp/test.html");
    }

    #[test]
    fn matches_and_resolves_search_engine_bangs() {
        let engines = crate::core::config::default_search_engines();

        // Direct trigger + multi-word query.
        let m = match_search_engine("@google rust objc2", &engines).unwrap();
        assert_eq!(m.engine.name, "Google");
        assert_eq!(m.query, "rust objc2");
        assert_eq!(
            resolve_input_with_engines("@google rust objc2", DDG, &engines),
            "https://www.google.com/search?q=rust%20objc2"
        );

        // Short alias with empty query -> home_url.
        let m_home = match_search_engine("@g", &engines).unwrap();
        assert_eq!(m_home.engine.trigger, "google");
        assert_eq!(m_home.query, "");
        assert_eq!(
            resolve_input_with_engines("@g", DDG, &engines),
            "https://www.google.com/"
        );

        // Case-insensitive aliases.
        assert_eq!(
            resolve_input_with_engines("@GH tokio", DDG, &engines),
            "https://github.com/search?q=tokio"
        );
        assert_eq!(
            resolve_input_with_engines("@RS serde", DDG, &engines),
            "https://crates.io/search?q=serde"
        );
        assert_eq!(
            resolve_input_with_engines("  @yt lofi beats", DDG, &engines),
            "https://www.youtube.com/results?search_query=lofi%20beats"
        );
        assert_eq!(
            resolve_input_with_engines("@maps tokyo station", DDG, &engines),
            "https://www.google.com/maps/search/tokyo%20station"
        );

        // Unknown @bang falls back to default search template.
        assert!(match_search_engine("@nope query", &engines).is_none());
        assert_eq!(
            resolve_input_with_engines("@nope query", DDG, &engines),
            "https://duckduckgo.com/?q=%40nope%20query"
        );

        // Bare `@` is not matched.
        assert!(match_search_engine("@", &engines).is_none());

        // Email address must NOT be matched as a search bang.
        assert!(match_search_engine("alice@example.com", &engines).is_none());
        assert!(match_search_engine("alice@google.com", &engines).is_none());
        assert_eq!(
            resolve_input_with_engines("alice@example.com", DDG, &engines),
            "https://duckduckgo.com/?q=alice%40example.com"
        );

        // Trailing spaces, tabs, newlines, Unicode NBSP (macOS Option+Space), and multi-space queries.
        assert_eq!(
            resolve_input_with_engines("@google   ", DDG, &engines),
            "https://www.google.com/"
        );
        assert_eq!(
            resolve_input_with_engines("@g\t\n", DDG, &engines),
            "https://www.google.com/"
        );
        assert_eq!(
            resolve_input_with_engines("@g\u{00A0}rust   async", DDG, &engines),
            "https://www.google.com/search?q=rust%20%20%20async"
        );
        // Special characters & percent-encoding: +, &, #, %, Unicode.
        assert_eq!(
            resolve_input_with_engines("@gh c++ & #1 100% café", DDG, &engines),
            "https://github.com/search?q=c%2B%2B%20%26%20%231%20100%25%20caf%C3%A9"
        );
    }
}
