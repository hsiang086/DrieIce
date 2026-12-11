use serde::Deserialize;
use std::fmt::Write as _;

use crate::core::config::ThemePreference;

/// Maximum number of structured content blocks retained in a parsed reader document.
pub const MAX_BLOCKS: usize = 2_000;
/// Maximum cumulative UTF-8 text byte budget retained across a parsed reader document.
pub const MAX_TEXT_BYTES: usize = 512_000;
/// Hard cap on raw incoming JSON payload size before deserialization (8 MiB).
const MAX_JSON_BYTES: usize = 8 * 1024 * 1024;
/// Average editorial reading speed used for `N MIN READ` estimates.
const WORDS_PER_MINUTE: usize = 225;

/// Inline formatted text span inside a paragraph, blockquote, or list item.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct InlineRun {
    pub text: String,
    #[serde(default)]
    pub bold: bool,
    #[serde(default)]
    pub italic: bool,
    #[serde(default)]
    pub code: bool,
    #[serde(default)]
    pub href: Option<String>,
}

/// Structured content block extracted from an article DOM in the client world.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ReaderBlock {
    Heading {
        level: u8,
        text: String,
    },
    Paragraph {
        runs: Vec<InlineRun>,
    },
    Quote {
        runs: Vec<InlineRun>,
    },
    Code {
        #[serde(default)]
        lang: String,
        text: String,
    },
    List {
        ordered: bool,
        items: Vec<Vec<InlineRun>>,
    },
    Figure {
        src: String,
        #[serde(default)]
        alt: String,
        #[serde(default)]
        caption: String,
    },
    Table {
        headers: Vec<String>,
        rows: Vec<Vec<String>>,
    },
    Rule,
}

/// Sanitized, structured editorial article document for `drieice://reader`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ReaderDocument {
    pub title: String,
    #[serde(default)]
    pub byline: String,
    #[serde(default)]
    pub published: String,
    #[serde(default)]
    pub site_name: String,
    pub source_url: String,
    #[serde(default)]
    pub word_count: usize,
    pub blocks: Vec<ReaderBlock>,
}

/// Returns `true` strictly for valid `http://` or `https://` URLs with a host.
pub fn is_safe_reader_url(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return false;
    }
    match url::Url::parse(trimmed) {
        Ok(parsed) => {
            let scheme = parsed.scheme();
            (scheme == "http" || scheme == "https") && parsed.host_str().is_some()
        }
        Err(_) => false,
    }
}

/// Escapes all HTML text and attribute-breaking characters (`&`, `<`, `>`, `"`, `'`).
pub fn html_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

/// Estimates reading duration in minutes (minimum 1 minute).
pub fn reading_time_minutes(word_count: usize) -> usize {
    (word_count.saturating_add(WORDS_PER_MINUTE - 1) / WORDS_PER_MINUTE).max(1)
}

/// Parses, sanitizes, and caps a reader extraction JSON payload into a `ReaderDocument`.
///
/// Enforces `MAX_BLOCKS`, `MAX_TEXT_BYTES`, and strict `http://`/`https://` URL filtering.
pub fn parse_reader_document(json: &str) -> Result<ReaderDocument, String> {
    if json.len() > MAX_JSON_BYTES {
        return Err("Reader payload exceeds maximum JSON size".to_string());
    }
    let mut doc: ReaderDocument =
        serde_json::from_str(json).map_err(|e| format!("Invalid reader document JSON: {e}"))?;

    if !is_safe_reader_url(&doc.source_url) {
        doc.source_url.clear();
    } else {
        doc.source_url = doc.source_url.trim().to_string();
    }

    let mut remaining_bytes = MAX_TEXT_BYTES;
    truncate_to_budget(&mut doc.title, &mut remaining_bytes);
    truncate_to_budget(&mut doc.byline, &mut remaining_bytes);
    truncate_to_budget(&mut doc.published, &mut remaining_bytes);
    truncate_to_budget(&mut doc.site_name, &mut remaining_bytes);

    let mut sanitized_blocks = Vec::with_capacity(doc.blocks.len().min(MAX_BLOCKS));
    for block in doc.blocks.into_iter().take(MAX_BLOCKS) {
        if remaining_bytes == 0 && !matches!(block, ReaderBlock::Rule) {
            break;
        }
        match sanitize_block(block, &mut remaining_bytes) {
            Some(clean) => sanitized_blocks.push(clean),
            None => continue,
        }
    }

    if sanitized_blocks.is_empty() {
        return Err("Reader document contains no readable content blocks".to_string());
    }

    doc.blocks = sanitized_blocks;
    if doc.word_count == 0 {
        doc.word_count = count_document_words(&doc);
    }

    Ok(doc)
}

/// Renders a sanitized `ReaderDocument` into a complete, strict-CSP Cyber-Classical Editorial HTML folio.
pub fn render_reader_folio(doc: &ReaderDocument, theme: ThemePreference) -> String {
    let theme_str = theme.as_str();
    let next_theme_label = match theme {
        ThemePreference::Parchment => "[ OBSIDIAN ]",
        ThemePreference::Obsidian => "[ PARCHMENT ]",
    };

    let safe_source_url = if is_safe_reader_url(&doc.source_url) {
        doc.source_url.trim()
    } else {
        ""
    };
    let source_host = extract_source_host(safe_source_url, &doc.site_name);
    let display_title = {
        let trimmed = doc.title.trim();
        if trimmed.is_empty() {
            "Untitled Article"
        } else {
            trimmed
        }
    };

    let word_count = if doc.word_count > 0 {
        doc.word_count
    } else {
        count_document_words(doc)
    };
    let mins = reading_time_minutes(word_count);

    let escaped_title = html_escape(display_title);
    let escaped_host = html_escape(&source_host);
    let escaped_source_url = html_escape(safe_source_url);
    let escaped_byline = html_escape(doc.byline.trim());
    let escaped_published = html_escape(doc.published.trim());

    let mut out = String::with_capacity(8192);
    out.push_str("<!DOCTYPE html>\n");
    let _ = writeln!(out, "<html lang=\"en\" data-theme=\"{theme_str}\">");
    out.push_str("<head>\n");
    out.push_str("  <meta charset=\"utf-8\">\n");
    out.push_str("  <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n");
    out.push_str(
        "  <meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'self'; img-src https: http:; style-src 'self' 'unsafe-inline'; script-src 'self'; object-src 'none'; frame-src 'none';\">\n",
    );
    let _ = writeln!(out, "  <title>{escaped_title} — DrieIce Reader</title>");
    out.push_str(READER_BASELINE_STYLE);
    out.push_str("  <link rel=\"stylesheet\" href=\"/styles/editorial.css\">\n");
    out.push_str("  <script src=\"/scripts/reader_view.js\" defer></script>\n");
    out.push_str("</head>\n");
    out.push_str("<body class=\"reader-page\">\n");
    out.push_str("  <div class=\"archival-grain\" aria-hidden=\"true\"></div>\n");

    // Editorial Masthead
    out.push_str("  <header class=\"masthead reader-masthead\" role=\"banner\">\n");
    out.push_str("    <div class=\"masthead__brand\">\n");
    out.push_str("      <span class=\"masthead__wordmark\">DRIEICE</span>\n");
    out.push_str("      <span class=\"micro masthead__folio\">FOLIO // EDITORIAL READER</span>\n");
    out.push_str("    </div>\n");

    out.push_str("    <div class=\"masthead__telemetry\" aria-label=\"Article telemetry\">\n");
    let _ = writeln!(
        out,
        "      <div class=\"telemetry-cell micro\"><span>{escaped_host}</span></div>"
    );
    let _ = writeln!(
        out,
        "      <div class=\"telemetry-cell micro\"><span>{mins} MIN READ</span></div>"
    );
    let _ = writeln!(
        out,
        "      <div class=\"telemetry-cell micro\"><span>{word_count} WORDS</span></div>"
    );
    out.push_str("    </div>\n");

    out.push_str("    <div class=\"masthead__actions reader-controls\">\n");
    out.push_str(
        "      <button type=\"button\" class=\"masthead__btn micro\" id=\"reader-font-dec\" title=\"Decrease font size\">A-</button>\n",
    );
    out.push_str(
        "      <button type=\"button\" class=\"masthead__btn micro\" id=\"reader-font-inc\" title=\"Increase font size\">A+</button>\n",
    );
    out.push_str(
        "      <button type=\"button\" class=\"masthead__btn micro\" id=\"reader-measure\" title=\"Toggle column measure\">65CH</button>\n",
    );
    let _ = writeln!(
        out,
        "      <button type=\"button\" class=\"masthead__btn micro\" id=\"reader-theme\" title=\"Toggle Parchment / Obsidian Theme\">{next_theme_label}</button>"
    );
    let _ = writeln!(
        out,
        "      <button type=\"button\" class=\"masthead__btn micro\" id=\"reader-original\" data-url=\"{escaped_source_url}\" title=\"View original page\">[ ORIGINAL &#x2197; ]</button>"
    );
    out.push_str(
        "      <button type=\"button\" class=\"masthead__btn masthead__btn--accent micro\" id=\"reader-exit\" title=\"Exit Reader Mode (⌥⌘R)\">[ EXIT READER ]</button>\n",
    );
    out.push_str("    </div>\n");
    out.push_str("  </header>\n");

    // Reader Article
    out.push_str("  <main class=\"reader-shell\">\n");
    out.push_str("    <article class=\"reader-article\">\n");
    out.push_str("      <header class=\"reader-header\">\n");
    out.push_str("        <div class=\"reader-kicker micro\">\n");
    let _ = writeln!(out, "          <span>{escaped_host}</span>");
    if !escaped_published.is_empty() {
        let _ = writeln!(
            out,
            "          <span class=\"micro-muted\">{escaped_published}</span>"
        );
    }
    out.push_str("        </div>\n");
    let _ = writeln!(out, "        <h1 class=\"reader-title\">{escaped_title}</h1>");
    if !escaped_byline.is_empty() {
        let _ = writeln!(out, "        <p class=\"reader-byline\">{escaped_byline}</p>");
    }
    let _ = writeln!(
        out,
        "        <div class=\"reader-meta micro micro-muted\">{mins} MIN READ &middot; {word_count} WORDS</div>"
    );
    out.push_str("      </header>\n");

    out.push_str("      <div class=\"reader-body\">\n");
    for block in &doc.blocks {
        render_block(&mut out, block);
    }
    out.push_str("      </div>\n");
    out.push_str("    </article>\n");
    out.push_str("  </main>\n");
    out.push_str("</body>\n");
    out.push_str("</html>\n");
    out
}

const READER_BASELINE_STYLE: &str = r#"  <style>
    :root {
      --reader-font-size: 18px;
      --reader-measure: 65ch;
    }
    .reader-shell {
      padding: 48px 24px 96px;
    }
    .reader-article {
      max-width: var(--reader-measure, 65ch);
      margin: 0 auto;
      font-family: var(--font-sans, "Inter", -apple-system, sans-serif);
      font-size: var(--reader-font-size, 18px);
      line-height: 1.72;
      color: var(--ink-primary, #0A0A0A);
    }
    .reader-header {
      padding-bottom: 24px;
      margin-bottom: 32px;
      border-bottom: 1px solid var(--rule-strong, #0A0A0A);
    }
    .reader-title,
    .reader-body h1,
    .reader-body h2,
    .reader-body h3,
    .reader-body h4 {
      font-family: var(--font-display, "Instrument Serif", Georgia, serif);
      font-weight: 400;
      line-height: 1.15;
    }
    .reader-body blockquote {
      margin: 24px 0;
      padding: 4px 0 4px 20px;
      border-left: 2px solid var(--accent-cobalt, #0022FF);
      color: var(--ink-muted, #5A5852);
    }
    .reader-body pre,
    .reader-body code {
      font-family: var(--font-mono, "JetBrains Mono", monospace);
    }
    .reader-body pre {
      padding: 16px;
      overflow-x: auto;
      background: var(--bg-recessed, #EDEAE2);
      border: 1px solid var(--rule-hairline, #C8C3B8);
    }
    .reader-rule {
      border: 0;
      border-top: 1px solid var(--rule-hairline, #C8C3B8);
      margin: 32px 0;
    }
    .reader-table {
      width: 100%;
      border-collapse: collapse;
      border-top: 1px solid var(--rule-strong, #0A0A0A);
      border-bottom: 1px solid var(--rule-strong, #0A0A0A);
    }
    .reader-table th,
    .reader-table td {
      padding: 8px 12px;
      border-bottom: 1px solid var(--rule-hairline, #C8C3B8);
      text-align: left;
    }
  </style>
"#;

fn render_block(out: &mut String, block: &ReaderBlock) {
    match block {
        ReaderBlock::Heading { level, text } => {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                return;
            }
            let lvl = (*level).clamp(1, 6);
            let escaped = html_escape(trimmed);
            let _ = writeln!(out, "        <h{lvl}>{escaped}</h{lvl}>");
        }
        ReaderBlock::Paragraph { runs } => {
            let rendered = render_inline_runs(runs);
            if !rendered.is_empty() {
                let _ = writeln!(out, "        <p>{rendered}</p>");
            }
        }
        ReaderBlock::Quote { runs } => {
            let rendered = render_inline_runs(runs);
            if !rendered.is_empty() {
                let _ = writeln!(out, "        <blockquote><p>{rendered}</p></blockquote>");
            }
        }
        ReaderBlock::Code { lang, text } => {
            let escaped_code = html_escape(text);
            let clean_lang = sanitize_code_lang(lang);
            if clean_lang.is_empty() {
                let _ = writeln!(
                    out,
                    "        <pre class=\"reader-code\"><code>{escaped_code}</code></pre>"
                );
            } else {
                let escaped_lang = html_escape(&clean_lang);
                let _ = writeln!(
                    out,
                    "        <pre class=\"reader-code\"><code class=\"language-{escaped_lang}\">{escaped_code}</code></pre>"
                );
            }
        }
        ReaderBlock::List { ordered, items } => {
            let rendered_items: Vec<String> = items
                .iter()
                .map(|runs| render_inline_runs(runs))
                .filter(|s| !s.is_empty())
                .collect();
            if rendered_items.is_empty() {
                return;
            }
            let tag = if *ordered { "ol" } else { "ul" };
            let _ = writeln!(out, "        <{tag} class=\"reader-list\">");
            for item in rendered_items {
                let _ = writeln!(out, "          <li>{item}</li>");
            }
            let _ = writeln!(out, "        </{tag}>");
        }
        ReaderBlock::Figure { src, alt, caption } => {
            if !is_safe_reader_url(src) {
                return;
            }
            let escaped_src = html_escape(src.trim());
            let escaped_alt = html_escape(alt.trim());
            out.push_str("        <figure class=\"reader-figure\">\n");
            let _ = writeln!(
                out,
                "          <img src=\"{escaped_src}\" alt=\"{escaped_alt}\" loading=\"lazy\" referrerpolicy=\"no-referrer\">"
            );
            let trimmed_caption = caption.trim();
            if !trimmed_caption.is_empty() {
                let escaped_caption = html_escape(trimmed_caption);
                let _ = writeln!(out, "          <figcaption>{escaped_caption}</figcaption>");
            }
            out.push_str("        </figure>\n");
        }
        ReaderBlock::Table { headers, rows } => {
            if headers.is_empty() && rows.is_empty() {
                return;
            }
            out.push_str("        <div class=\"reader-table-wrap\">\n");
            out.push_str("          <table class=\"reader-table\">\n");
            if !headers.is_empty() {
                out.push_str("            <thead><tr>");
                for h in headers {
                    let _ = write!(out, "<th>{}</th>", html_escape(h.trim()));
                }
                out.push_str("</tr></thead>\n");
            }
            if !rows.is_empty() {
                out.push_str("            <tbody>\n");
                for row in rows {
                    out.push_str("              <tr>");
                    for cell in row {
                        let _ = write!(out, "<td>{}</td>", html_escape(cell.trim()));
                    }
                    out.push_str("</tr>\n");
                }
                out.push_str("            </tbody>\n");
            }
            out.push_str("          </table>\n");
            out.push_str("        </div>\n");
        }
        ReaderBlock::Rule => {
            out.push_str("        <hr class=\"reader-rule\">\n");
        }
    }
}

fn render_inline_runs(runs: &[InlineRun]) -> String {
    let mut out = String::new();
    for run in runs {
        if run.text.is_empty() {
            continue;
        }
        let mut chunk = html_escape(&run.text);
        if run.code {
            chunk = format!("<code>{chunk}</code>");
        }
        if run.italic {
            chunk = format!("<em>{chunk}</em>");
        }
        if run.bold {
            chunk = format!("<strong>{chunk}</strong>");
        }
        if let Some(href) = run.href.as_deref() {
            if is_safe_reader_url(href) {
                let escaped_href = html_escape(href.trim());
                chunk = format!("<a href=\"{escaped_href}\" rel=\"noopener noreferrer\">{chunk}</a>");
            }
        }
        out.push_str(&chunk);
    }
    out
}

fn sanitize_code_lang(raw: &str) -> String {
    raw.trim()
        .chars()
        .take(32)
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '+' | '#' | '.'))
        .collect()
}

fn extract_source_host(safe_source_url: &str, site_name: &str) -> String {
    if !safe_source_url.is_empty() {
        if let Ok(parsed) = url::Url::parse(safe_source_url) {
            if let Some(host) = parsed.host_str() {
                let clean = host.strip_prefix("www.").unwrap_or(host);
                if !clean.is_empty() {
                    return clean.to_ascii_uppercase();
                }
            }
        }
    }
    let trimmed_site = site_name.trim();
    if !trimmed_site.is_empty() {
        trimmed_site.to_ascii_uppercase()
    } else {
        "ARTICLE".to_string()
    }
}

fn sanitize_runs(runs: Vec<InlineRun>, remaining_bytes: &mut usize) -> Vec<InlineRun> {
    let mut clean = Vec::with_capacity(runs.len());
    for mut run in runs {
        if *remaining_bytes == 0 {
            break;
        }
        truncate_to_budget(&mut run.text, remaining_bytes);
        if run.text.is_empty() {
            continue;
        }
        run.href = run
            .href
            .filter(|u| is_safe_reader_url(u))
            .map(|u| u.trim().to_string());
        clean.push(run);
    }
    clean
}

fn sanitize_block(block: ReaderBlock, remaining_bytes: &mut usize) -> Option<ReaderBlock> {
    match block {
        ReaderBlock::Heading { level, mut text } => {
            truncate_to_budget(&mut text, remaining_bytes);
            if text.trim().is_empty() {
                return None;
            }
            Some(ReaderBlock::Heading {
                level: level.clamp(1, 6),
                text,
            })
        }
        ReaderBlock::Paragraph { runs } => {
            let clean = sanitize_runs(runs, remaining_bytes);
            if clean.is_empty() {
                None
            } else {
                Some(ReaderBlock::Paragraph { runs: clean })
            }
        }
        ReaderBlock::Quote { runs } => {
            let clean = sanitize_runs(runs, remaining_bytes);
            if clean.is_empty() {
                None
            } else {
                Some(ReaderBlock::Quote { runs: clean })
            }
        }
        ReaderBlock::Code { lang, mut text } => {
            truncate_to_budget(&mut text, remaining_bytes);
            if text.is_empty() {
                return None;
            }
            Some(ReaderBlock::Code {
                lang: sanitize_code_lang(&lang),
                text,
            })
        }
        ReaderBlock::List { ordered, items } => {
            let mut clean_items = Vec::with_capacity(items.len());
            for item in items {
                if *remaining_bytes == 0 {
                    break;
                }
                let clean = sanitize_runs(item, remaining_bytes);
                if !clean.is_empty() {
                    clean_items.push(clean);
                }
            }
            if clean_items.is_empty() {
                None
            } else {
                Some(ReaderBlock::List {
                    ordered,
                    items: clean_items,
                })
            }
        }
        ReaderBlock::Figure {
            src,
            mut alt,
            mut caption,
        } => {
            if !is_safe_reader_url(&src) {
                return None;
            }
            truncate_to_budget(&mut alt, remaining_bytes);
            truncate_to_budget(&mut caption, remaining_bytes);
            Some(ReaderBlock::Figure {
                src: src.trim().to_string(),
                alt,
                caption,
            })
        }
        ReaderBlock::Table { headers, rows } => {
            let mut clean_headers = Vec::with_capacity(headers.len());
            for mut h in headers {
                if *remaining_bytes == 0 {
                    break;
                }
                truncate_to_budget(&mut h, remaining_bytes);
                clean_headers.push(h);
            }
            let mut clean_rows = Vec::with_capacity(rows.len());
            for row in rows {
                if *remaining_bytes == 0 {
                    break;
                }
                let mut clean_row = Vec::with_capacity(row.len());
                for mut cell in row {
                    if *remaining_bytes == 0 {
                        break;
                    }
                    truncate_to_budget(&mut cell, remaining_bytes);
                    clean_row.push(cell);
                }
                if !clean_row.is_empty() {
                    clean_rows.push(clean_row);
                }
            }
            if clean_headers.is_empty() && clean_rows.is_empty() {
                None
            } else {
                Some(ReaderBlock::Table {
                    headers: clean_headers,
                    rows: clean_rows,
                })
            }
        }
        ReaderBlock::Rule => Some(ReaderBlock::Rule),
    }
}

fn truncate_to_budget(s: &mut String, remaining_bytes: &mut usize) {
    if s.len() <= *remaining_bytes {
        *remaining_bytes -= s.len();
        return;
    }
    let mut boundary = *remaining_bytes;
    while boundary > 0 && !s.is_char_boundary(boundary) {
        boundary -= 1;
    }
    s.truncate(boundary);
    *remaining_bytes = 0;
}

fn count_document_words(doc: &ReaderDocument) -> usize {
    let mut total = 0usize;
    for block in &doc.blocks {
        match block {
            ReaderBlock::Heading { text, .. } | ReaderBlock::Code { text, .. } => {
                total += text.split_whitespace().count();
            }
            ReaderBlock::Paragraph { runs } | ReaderBlock::Quote { runs } => {
                for r in runs {
                    total += r.text.split_whitespace().count();
                }
            }
            ReaderBlock::List { items, .. } => {
                for item in items {
                    for r in item {
                        total += r.text.split_whitespace().count();
                    }
                }
            }
            ReaderBlock::Figure { caption, .. } => {
                total += caption.split_whitespace().count();
            }
            ReaderBlock::Table { headers, rows } => {
                for h in headers {
                    total += h.split_whitespace().count();
                }
                for row in rows {
                    for cell in row {
                        total += cell.split_whitespace().count();
                    }
                }
            }
            ReaderBlock::Rule => {}
        }
    }
    total
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_sanitizer_allows_only_http_and_https() {
        assert!(is_safe_reader_url("https://example.com/article"));
        assert!(is_safe_reader_url("http://example.com/page?a=1&b=2"));
        assert!(is_safe_reader_url("  https://docs.rs/serde  "));

        assert!(!is_safe_reader_url("javascript:alert(1)"));
        assert!(!is_safe_reader_url("JAVASCRIPT:alert(1)"));
        assert!(!is_safe_reader_url("data:text/html,<script>alert(1)</script>"));
        assert!(!is_safe_reader_url("file:///etc/passwd"));
        assert!(!is_safe_reader_url("drieice://system"));
        assert!(!is_safe_reader_url("vbscript:msgbox(1)"));
        assert!(!is_safe_reader_url(""));
        assert!(!is_safe_reader_url("   "));
        assert!(!is_safe_reader_url("/relative/path"));
    }

    #[test]
    fn reading_time_calculation_edges() {
        assert_eq!(reading_time_minutes(0), 1);
        assert_eq!(reading_time_minutes(1), 1);
        assert_eq!(reading_time_minutes(225), 1);
        assert_eq!(reading_time_minutes(226), 2);
        assert_eq!(reading_time_minutes(450), 2);
        assert_eq!(reading_time_minutes(901), 5);
    }

    #[test]
    fn xss_script_attribute_and_javascript_urls_are_strictly_neutralized() {
        let malicious_json = r#"{
            "title": "Hello <script>alert(1)</script> \"World\" 'Test'",
            "byline": "<img src=x onerror=alert(1)>",
            "published": "2026-01-01\" onmouseover=\"alert(1)",
            "site_name": "Evil<b>Site</b>",
            "source_url": "javascript:alert(1)",
            "blocks": [
                {
                    "kind": "heading",
                    "level": 9,
                    "text": "Heading <script>evil()</script>"
                },
                {
                    "kind": "paragraph",
                    "runs": [
                        { "text": "Click me", "href": "javascript:alert('xss')", "bold": true },
                        { "text": " Safe link ", "href": "https://example.com/a?x=1&y=\"2\"", "italic": true },
                        { "text": "<svg onload=alert(1)>", "code": true }
                    ]
                },
                {
                    "kind": "figure",
                    "src": "javascript:alert(2)",
                    "alt": "bad",
                    "caption": "dropped"
                },
                {
                    "kind": "figure",
                    "src": "https://cdn.example.com/img.png?a=1&b=2",
                    "alt": "\" onclick=\"alert(3)",
                    "caption": "Caption <b>bold</b>"
                },
                {
                    "kind": "code",
                    "lang": "rust\" onclick=\"alert(4)",
                    "text": "fn main() { println!(\"<script>\"); }"
                },
                {
                    "kind": "table",
                    "headers": ["<th-xss>"],
                    "rows": [["<td-xss>"]]
                },
                {
                    "kind": "quote",
                    "runs": [{ "text": "A & B < C > D" }]
                },
                {
                    "kind": "list",
                    "ordered": true,
                    "items": [[{ "text": "Item 1 <script>" }]]
                },
                { "kind": "rule" }
            ]
        }"#;

        let doc = parse_reader_document(malicious_json).expect("should parse and sanitize");
        assert!(doc.source_url.is_empty());

        let html = render_reader_folio(&doc, ThemePreference::Parchment);

        // Strict CSP and expected external assets.
        assert!(html.contains("<html lang=\"en\" data-theme=\"parchment\">"));
        assert!(html.contains("default-src 'self'; img-src https: http:; style-src 'self' 'unsafe-inline'; script-src 'self'; object-src 'none'; frame-src 'none';"));
        assert!(html.contains("<link rel=\"stylesheet\" href=\"/styles/editorial.css\">"));
        assert!(html.contains("<script src=\"/scripts/reader_view.js\" defer></script>"));
        assert!(html.contains("FOLIO // EDITORIAL READER"));

        // Zero raw injected tags or javascript: URLs anywhere in rendered HTML.
        assert!(!html.contains("<script>alert(1)"));
        assert!(!html.contains("<script>evil()"));
        assert!(!html.contains("<svg onload"));
        assert!(!html.contains("<img src=x"));
        assert!(!html.contains("javascript:"));
        assert!(!html.contains("onclick=\"alert"));
        assert!(!html.contains("onmouseover=\"alert"));

        // Escaped content is safely preserved.
        assert!(html.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
        assert!(html.contains("<strong>Click me</strong>"));
        assert!(html.contains("href=\"https://example.com/a?x=1&amp;y=&quot;2&quot;\""));
        assert!(html.contains("alt=\"&quot; onclick=&quot;alert(3)\""));
        assert!(html.contains("<h6>Heading &lt;script&gt;evil()&lt;/script&gt;</h6>"));
        assert!(html.contains("class=\"language-rustonclickalert4\""));
    }

    #[test]
    fn caps_enforce_max_blocks_and_max_text_bytes() {
        // Test MAX_BLOCKS cap (2,500 input blocks -> truncated to 2,000).
        let mut blocks_json = String::from(
            r#"{"title":"Many Blocks","source_url":"https://example.com/long","blocks":["#,
        );
        for i in 0..(MAX_BLOCKS + 500) {
            if i > 0 {
                blocks_json.push(',');
            }
            let _ = write!(
                blocks_json,
                r#"{{"kind":"paragraph","runs":[{{"text":"Paragraph {i}"}}]}}"#
            );
        }
        blocks_json.push_str("]}");

        let parsed = parse_reader_document(&blocks_json).expect("should cap blocks cleanly");
        assert_eq!(parsed.blocks.len(), MAX_BLOCKS);

        // Test MAX_TEXT_BYTES cap (oversized single paragraph truncated safely on UTF-8 boundary).
        let big_text = "é".repeat(MAX_TEXT_BYTES); // 2 bytes per char -> 2 * MAX_TEXT_BYTES bytes
        let big_json = serde_json::json!({
            "title": "Big",
            "source_url": "https://example.com/big",
            "blocks": [
                { "kind": "paragraph", "runs": [{ "text": big_text }] },
                { "kind": "paragraph", "runs": [{ "text": "Should not fit" }] }
            ]
        })
        .to_string();

        let parsed_big = parse_reader_document(&big_json).expect("should cap text bytes cleanly");
        assert_eq!(parsed_big.blocks.len(), 1);
        let total_text_len = match &parsed_big.blocks[0] {
            ReaderBlock::Paragraph { runs } => runs.iter().map(|r| r.text.len()).sum::<usize>(),
            _ => panic!("expected paragraph"),
        };
        assert!(total_text_len + parsed_big.title.len() <= MAX_TEXT_BYTES);
    }

    #[test]
    fn theme_output_and_required_control_ids() {
        let doc = ReaderDocument {
            title: "Cyber-Classical Typography".to_string(),
            byline: "Aldus Manutius".to_string(),
            published: "1499".to_string(),
            site_name: "Venice Press".to_string(),
            source_url: "https://www.example.org/essay".to_string(),
            word_count: 675,
            blocks: vec![ReaderBlock::Paragraph {
                runs: vec![InlineRun {
                    text: "Printed ink meets native WebKit.".to_string(),
                    bold: false,
                    italic: false,
                    code: false,
                    href: None,
                }],
            }],
        };

        let parchment = render_reader_folio(&doc, ThemePreference::Parchment);
        assert!(parchment.contains("<html lang=\"en\" data-theme=\"parchment\">"));
        assert!(parchment.contains("id=\"reader-font-dec\""));
        assert!(parchment.contains("id=\"reader-font-inc\""));
        assert!(parchment.contains("id=\"reader-measure\""));
        assert!(parchment.contains("id=\"reader-theme\""));
        assert!(parchment.contains("[ OBSIDIAN ]"));
        assert!(parchment.contains("id=\"reader-original\" data-url=\"https://www.example.org/essay\""));
        assert!(parchment.contains("id=\"reader-exit\""));
        assert!(parchment.contains("3 MIN READ"));
        assert!(parchment.contains("675 WORDS"));
        assert!(parchment.contains("EXAMPLE.ORG"));
        assert!(parchment.contains("<article class=\"reader-article\">"));
        assert!(parchment.contains("Instrument Serif"));
        assert!(parchment.contains("JetBrains Mono"));
        assert!(parchment.contains("65ch"));

        let obsidian = render_reader_folio(&doc, ThemePreference::Obsidian);
        assert!(obsidian.contains("<html lang=\"en\" data-theme=\"obsidian\">"));
        assert!(obsidian.contains("[ PARCHMENT ]"));
    }

    #[test]
    fn empty_blocks_or_invalid_json_returns_error() {
        assert!(parse_reader_document("not json").is_err());
        assert!(
            parse_reader_document(
                r#"{"title":"Empty","source_url":"https://example.com","blocks":[]}"#
            )
            .is_err()
        );
    }
}
