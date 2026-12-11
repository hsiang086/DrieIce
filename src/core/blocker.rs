use serde::Serialize;
use std::collections::HashSet;
use std::fs;
use std::path::Path;

/// High-signal, zero-breakage starter blocklist (third-party requests only).
/// Covers major ad networks, analytics/telemetry beacons, session replay scripts,
/// and cross-site tracking pixels without blocking CDNs, OAuth, or payment gateways.
const BUILTIN_THIRD_PARTY_DOMAINS: &[&str] = &[
    // Ad networks & exchanges (18)
    "doubleclick.net",
    "googlesyndication.com",
    "googleadservices.com",
    "adservice.google.com",
    "amazon-adsystem.com",
    "adnxs.com",
    "rubiconproject.com",
    "pubmatic.com",
    "openx.net",
    "criteo.com",
    "criteo.net",
    "taboola.com",
    "outbrain.com",
    "casalemedia.com",
    "indexww.com",
    "adsrvr.org",
    "smartadserver.com",
    "media.net",
    // Analytics & telemetry beacons (14)
    "google-analytics.com",
    "googletagmanager.com",
    "stats.g.doubleclick.net",
    "analytics.google.com",
    "mixpanel.com",
    "segment.io",
    "segment.com",
    "amplitude.com",
    "heap.io",
    "heapanalytics.com",
    "newrelic.com",
    "nr-data.net",
    "chartbeat.com",
    "scorecardresearch.com",
    // Session replay & heatmaps (8)
    "hotjar.com",
    "hotjar.io",
    "fullstory.com",
    "mouseflow.com",
    "crazyegg.com",
    "luckyorange.com",
    "clarity.ms",
    "logrocket.io",
    // Tracking pixels & cross-site social trackers (12)
    "connect.facebook.net",
    "pixel.facebook.com",
    "analytics.tiktok.com",
    "ads-twitter.com",
    "static.ads-twitter.com",
    "px.ads.linkedin.com",
    "snap.licdn.com",
    "bat.bing.com",
    "quantserve.com",
    "branch.io",
    "demdex.net",
    "omtrdc.net",
];

/// Compiled WebKit Content Blocker rule JSON paired with its deterministic cache identifier.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompiledRuleBundle {
    /// Deterministic cache key formatted as `drieice-rules-<fnv1a64hex>`.
    pub identifier: String,
    /// WebKit `WKContentRuleList` JSON payload.
    pub json: String,
    /// Total number of rules encoded in `json`.
    pub rule_count: usize,
}

#[derive(Serialize)]
struct ContentBlockerRule {
    trigger: RuleTrigger,
    action: RuleAction,
}

#[derive(Serialize)]
struct RuleTrigger {
    #[serde(rename = "url-filter")]
    url_filter: String,
    #[serde(rename = "load-type")]
    load_type: Vec<&'static str>,
}

#[derive(Serialize)]
struct RuleAction {
    #[serde(rename = "type")]
    action_type: &'static str,
}

/// Apple WebKit Content Blocker enforces a maximum of 50,000 rules per rule list.
const MAX_WEBKIT_RULES: usize = 50_000;

/// Compiles built-in third-party blocker rules merged with an optional user `blocklist.txt`.
pub fn compile_rules_json(custom_blocklist_path: Option<&Path>) -> CompiledRuleBundle {
    let mut seen = HashSet::new();
    let mut domains: Vec<String> = Vec::with_capacity(BUILTIN_THIRD_PARTY_DOMAINS.len() + 16);

    for &domain in BUILTIN_THIRD_PARTY_DOMAINS {
        if seen.insert(domain.to_string()) {
            domains.push(domain.to_string());
        }
    }

    if let Some(path) = custom_blocklist_path {
        if let Ok(contents) = fs::read_to_string(path) {
            for domain in parse_blocklist(&contents) {
                if domains.len() >= MAX_WEBKIT_RULES {
                    break;
                }
                if seen.insert(domain.clone()) {
                    domains.push(domain);
                }
            }
        }
    }

    let rules: Vec<ContentBlockerRule> = domains
        .iter()
        .map(|domain| ContentBlockerRule {
            trigger: RuleTrigger {
                url_filter: domain_to_webkit_regex(domain),
                load_type: vec!["third-party"],
            },
            action: RuleAction {
                action_type: "block",
            },
        })
        .collect();

    let rule_count = rules.len();
    let json = serde_json::to_string(&rules).unwrap_or_else(|_| "[]".to_string());
    let hash = fnv1a_64(json.as_bytes());
    let identifier = format!("drieice-rules-{hash:016x}");

    CompiledRuleBundle {
        identifier,
        json,
        rule_count,
    }
}

/// Parses a plain-text custom blocklist (one domain per line, `#` comments ignored).
/// Also tolerates UTF-8 BOMs, hosts-file prefixes (`0.0.0.0` / `127.0.0.1`),
/// adblock `||domain^` syntax, and pasted URLs with schemes, ports, or paths.
pub fn parse_blocklist(contents: &str) -> Vec<String> {
    let stripped = contents.strip_prefix('\u{feff}').unwrap_or(contents);
    let mut out = Vec::new();
    for raw_line in stripped.lines() {
        // Strip inline comments and surrounding whitespace.
        let without_comment = match raw_line.find('#') {
            Some(idx) => &raw_line[..idx],
            None => raw_line,
        };
        let trimmed = without_comment.trim();
        if trimmed.is_empty() {
            continue;
        }

        // Support hosts-file format (`0.0.0.0 tracker.com` / `127.0.0.1 tracker.com`).
        let token = if let Some((first, rest)) = trimmed.split_once(char::is_whitespace) {
            if first == "0.0.0.0" || first == "127.0.0.1" {
                rest.split_whitespace().next().unwrap_or("")
            } else {
                // Reject arbitrary multi-word non-hosts lines (e.g. `not a domain!`).
                continue;
            }
        } else {
            trimmed
        };

        let mut entry = token.to_ascii_lowercase();
        if entry.is_empty() {
            continue;
        }

        // Support uBlock/EasyList syntax (`||tracker.com^`).
        if let Some(rest) = entry.strip_prefix("||") {
            entry = rest.to_string();
        }
        if let Some(caret) = entry.find('^') {
            entry.truncate(caret);
        }

        // Normalize pasted URLs or wildcard prefixes like `*.tracker.com`.
        if let Some(rest) = entry.strip_prefix("https://") {
            entry = rest.to_string();
        } else if let Some(rest) = entry.strip_prefix("http://") {
            entry = rest.to_string();
        }
        if let Some(slash) = entry.find(['/', '?', '#']) {
            entry.truncate(slash);
        }
        // Strip optional `:port` from pasted URLs (e.g. `tracker.com:8443`).
        if let Some((host_part, port_part)) = entry.rsplit_once(':') {
            if !port_part.is_empty() && port_part.bytes().all(|b| b.is_ascii_digit()) {
                entry = host_part.to_string();
            }
        }
        while let Some(rest) = entry.strip_prefix("*.") {
            entry = rest.to_string();
        }
        let entry = entry.trim_matches('.').to_string();

        if is_valid_ascii_domain(&entry) {
            out.push(entry);
        }
    }
    out
}

/// Converts a validated ASCII domain into a WebKit-safe content blocker regex.
///
/// Uses only WebKit's guaranteed ASCII regex subset (no `$` inside alternation).
fn domain_to_webkit_regex(domain: &str) -> String {
    let escaped = escape_regex_ascii(domain);
    format!("^https?://([^/]+\\.)?{escaped}[:/?#]")
}

fn escape_regex_ascii(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 8);
    for ch in input.chars() {
        if matches!(
            ch,
            '.' | '+' | '*' | '?' | '^' | '$' | '(' | ')' | '[' | ']' | '{' | '}' | '|' | '\\'
        ) {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

fn is_valid_ascii_domain(domain: &str) -> bool {
    if domain.is_empty() || domain.len() > 253 || !domain.contains('.') {
        return false;
    }
    domain.split('.').all(|label| {
        !label.is_empty()
            && label.len() <= 63
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    })
}

/// Deterministic 64-bit FNV-1a hash used for content-blocker rule cache identifiers.
pub fn fnv1a_64(bytes: &[u8]) -> u64 {
    const OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0100_0000_01b3;

    let mut hash = OFFSET_BASIS;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(PRIME);
    }
    hash
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn builtin_bundle_has_valid_webkit_json_schema() {
        let bundle = compile_rules_json(None);
        assert!(bundle.rule_count >= 40 && bundle.rule_count <= 60);
        assert!(bundle.identifier.starts_with("drieice-rules-"));
        assert_eq!(bundle.identifier.len(), "drieice-rules-".len() + 16);

        let parsed: serde_json::Value =
            serde_json::from_str(&bundle.json).expect("valid JSON array");
        let arr = parsed.as_array().expect("top-level array");
        assert_eq!(arr.len(), bundle.rule_count);

        for rule in arr {
            let trigger = rule.get("trigger").expect("trigger object");
            let filter = trigger
                .get("url-filter")
                .and_then(|v| v.as_str())
                .expect("url-filter string");
            assert!(filter.is_ascii(), "WebKit url-filter must be ASCII");
            assert!(filter.starts_with("^https?://"));
            assert!(!filter.contains("|$)"), "avoid unsupported $ in alternation");

            let load_types = trigger
                .get("load-type")
                .and_then(|v| v.as_array())
                .expect("load-type array");
            assert_eq!(load_types.len(), 1);
            assert_eq!(load_types[0].as_str(), Some("third-party"));

            let action_type = rule
                .get("action")
                .and_then(|a| a.get("type"))
                .and_then(|v| v.as_str());
            assert_eq!(action_type, Some("block"));
        }
    }

    #[test]
    fn fnv1a_and_bundle_identifier_are_deterministic() {
        // Known FNV-1a-64 test vectors.
        assert_eq!(fnv1a_64(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a_64(b"foobar"), 0x8594_4171_f739_67e8);

        let a = compile_rules_json(None);
        let b = compile_rules_json(None);
        assert_eq!(a, b);
    }

    #[test]
    fn parses_custom_blocklist_and_merges_without_duplicates() {
        let parsed = parse_blocklist(
            r#"
            # User tracker list
            tracker.example.com
            *.ads.foo-bar.io   # inline comment
            https://metrics.test.org/pixel.gif
            not a domain!
            invalid_underscore.com
            doubleclick.net
            "#,
        );
        assert_eq!(
            parsed,
            vec![
                "tracker.example.com",
                "ads.foo-bar.io",
                "metrics.test.org",
                "doubleclick.net"
            ]
        );

        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let tmp = std::env::temp_dir().join(format!("drieice-blocklist-{nanos}.txt"));
        fs::write(
            &tmp,
            "# custom\ntracker.example.com\ndoubleclick.net\n",
        )
        .unwrap();

        let base = compile_rules_json(None);
        let merged = compile_rules_json(Some(&tmp));
        // doubleclick.net was deduplicated; tracker.example.com was added.
        assert_eq!(merged.rule_count, base.rule_count + 1);
        assert_ne!(merged.identifier, base.identifier);
        assert!(merged.json.contains(r"tracker\\.example\\.com"));

        let parsed: serde_json::Value = serde_json::from_str(&merged.json).unwrap();
        let has_escaped = parsed
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|r| r["trigger"]["url-filter"].as_str())
            .any(|f| f.contains(r"tracker\.example\.com"));
        assert!(has_escaped);

        let _ = fs::remove_file(&tmp);
    }

    #[test]
    fn blocklist_handles_bom_hosts_adblock_ports_and_malformed_regex_chars() {
        let raw = "\u{feff}UPPER.TRACKER.COM\n\
            0.0.0.0 pihole.ads.net\n\
            127.0.0.1 local-block.org # comment\n\
            ||ublock.tracker.io^\n\
            http://port.tracker.dev:8443/pixel.gif?a=1\n\
            bad+plus.com\n\
            bad?query.com\n\
            bad*star.com\n\
            (evil).com\n\
            not_a_domain\n\
            \n";

        let parsed = parse_blocklist(raw);
        assert_eq!(
            parsed,
            vec![
                "upper.tracker.com",
                "pihole.ads.net",
                "local-block.org",
                "ublock.tracker.io",
                "port.tracker.dev",
            ]
        );

        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let empty_tmp = std::env::temp_dir().join(format!("drieice-empty-blocklist-{nanos}.txt"));
        fs::write(&empty_tmp, "   \n# only comments\n").unwrap();
        let base = compile_rules_json(None);
        let from_empty = compile_rules_json(Some(&empty_tmp));
        assert_eq!(from_empty, base);
        let _ = fs::remove_file(&empty_tmp);
    }
}
