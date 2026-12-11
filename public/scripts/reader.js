(function () {
  "use strict";

  var MAX_BLOCKS = 2000;
  var MIN_READABLE_CHARS = 120;

  var STRIP_SELECTORS = [
    "script",
    "style",
    "noscript",
    "iframe",
    "nav",
    "aside",
    "footer",
    "header",
    "form",
    "button",
    "svg",
    "canvas",
    "template",
    "dialog",
    '[role="navigation"]',
    '[role="banner"]',
    '[role="complementary"]',
    '[role="search"]',
    '[role="dialog"]',
    '[aria-hidden="true"]',
    "[hidden]"
  ].join(",");

  var BOILERPLATE_RE =
    /(?:^|[\s_-])(ad|ads|advert|advertisement|adunit|sponsor|sponsored|promo|promoted|cookie|cookies|consent|gdpr|banner|newsletter|subscribe|subscription|signup|sign-up|share|sharing|social|comment|comments|disqus|related|recommended|outbrain|taboola|sidebar|menu|breadcrumb|breadcrumbs|pagination|pager|modal|popup|overlay|paywall|toolbar|widget|masthead|navbar|footer)(?:$|[\s_-])/i;

  var POSITIVE_RE =
    /(?:^|[\s_-])(article|body|content|entry|main|markdown|page|post|prose|read|story|text|blog)(?:$|[\s_-])/i;

  function postResult(payload) {
    try {
      if (
        window.webkit &&
        window.webkit.messageHandlers &&
        window.webkit.messageHandlers.drieiceClient
      ) {
        window.webkit.messageHandlers.drieiceClient.postMessage(
          JSON.stringify(payload)
        );
      }
    } catch (_) {
      // Ignore outside WKWebView client world.
    }
  }

  function fail(reason) {
    postResult({
      action: "reader_extracted",
      ok: false,
      reason: reason || "No readable article found"
    });
  }

  function normalizeSpace(text) {
    return String(text || "")
      .replace(/[\t\r\n\f\u00a0]+/g, " ")
      .replace(/ {2,}/g, " ")
      .trim();
  }

  function resolveSafeUrl(raw) {
    if (!raw || typeof raw !== "string") return null;
    var trimmed = raw.trim();
    if (!trimmed || trimmed.charAt(0) === "#") return null;
    try {
      var parsed = new URL(trimmed, document.baseURI || location.href);
      if (parsed.protocol === "http:" || parsed.protocol === "https:") {
        return parsed.href;
      }
    } catch (_) {
      // Invalid URL.
    }
    return null;
  }

  function metaContent(selectors) {
    for (var i = 0; i < selectors.length; i += 1) {
      var el = document.querySelector(selectors[i]);
      if (!el) continue;
      var val = normalizeSpace(el.getAttribute("content") || el.textContent);
      if (val) return val;
    }
    return "";
  }

  function extractJsonLdMeta() {
    var result = { title: "", byline: "", published: "", site_name: "" };
    var scripts = document.querySelectorAll('script[type="application/ld+json"]');
    for (var i = 0; i < scripts.length; i += 1) {
      try {
        var data = JSON.parse(scripts[i].textContent || "");
        var nodes = Array.isArray(data)
          ? data
          : data && Array.isArray(data["@graph"])
            ? data["@graph"]
            : [data];
        for (var j = 0; j < nodes.length; j += 1) {
          var item = nodes[j];
          if (!item || typeof item !== "object") continue;
          if (!result.title && typeof item.headline === "string") {
            result.title = normalizeSpace(item.headline);
          }
          if (!result.published && typeof item.datePublished === "string") {
            result.published = normalizeSpace(item.datePublished);
          }
          if (!result.byline && item.author) {
            if (typeof item.author === "string") {
              result.byline = normalizeSpace(item.author);
            } else if (Array.isArray(item.author)) {
              var names = [];
              for (var a = 0; a < item.author.length; a += 1) {
                var entry = item.author[a];
                if (typeof entry === "string") names.push(normalizeSpace(entry));
                else if (entry && typeof entry.name === "string") {
                  names.push(normalizeSpace(entry.name));
                }
              }
              result.byline = names.filter(Boolean).join(", ");
            } else if (typeof item.author.name === "string") {
              result.byline = normalizeSpace(item.author.name);
            }
          }
          if (
            !result.site_name &&
            item.publisher &&
            typeof item.publisher.name === "string"
          ) {
            result.site_name = normalizeSpace(item.publisher.name);
          }
        }
      } catch (_) {
        // Ignore malformed JSON-LD blocks.
      }
    }
    return result;
  }

  function extractMetadata() {
    var ld = extractJsonLdMeta();

    var h1El =
      document.querySelector("article h1") ||
      document.querySelector("main h1") ||
      document.querySelector('[role="main"] h1') ||
      document.querySelector("h1");
    var h1Text = h1El ? normalizeSpace(h1El.textContent) : "";

    var title =
      (h1Text.length >= 4 && h1Text.length <= 220 ? h1Text : "") ||
      metaContent([
        'meta[property="og:title"]',
        'meta[name="twitter:title"]',
        'meta[name="title"]'
      ]) ||
      ld.title ||
      normalizeSpace(document.title) ||
      location.hostname ||
      "Untitled Folio";

    var byline =
      metaContent([
        'meta[name="author"]',
        'meta[property="article:author"]',
        'meta[name="byl"]',
        'meta[name="dc.creator"]',
        'meta[name="DC.creator"]'
      ]) || ld.byline;

    if (!byline) {
      var authorEl = document.querySelector(
        '[rel="author"], [itemprop="author"], .byline, .author-name, .author'
      );
      if (authorEl) {
        var candidateByline = normalizeSpace(authorEl.textContent);
        if (candidateByline && candidateByline.length <= 120) {
          byline = candidateByline;
        }
      }
    }

    var published =
      metaContent([
        'meta[property="article:published_time"]',
        'meta[name="article:published_time"]',
        'meta[name="pubdate"]',
        'meta[name="publishdate"]',
        'meta[name="date"]',
        'meta[name="dc.date"]',
        'meta[name="DC.date.issued"]'
      ]) || ld.published;

    if (!published) {
      var timeEl = document.querySelector(
        "article time[datetime], main time[datetime], time[datetime], time"
      );
      if (timeEl) {
        var dt = normalizeSpace(
          timeEl.getAttribute("datetime") || timeEl.textContent
        );
        if (dt && dt.length <= 64) {
          published = dt;
        }
      }
    }

    // Format ISO date prefixes cleanly (e.g. 2026-03-14T12:00:00Z -> 2026-03-14).
    if (/^\d{4}-\d{2}-\d{2}T/.test(published)) {
      published = published.slice(0, 10);
    }

    var siteName =
      metaContent([
        'meta[property="og:site_name"]',
        'meta[name="application-name"]',
        'meta[name="twitter:site"]'
      ]) ||
      ld.site_name ||
      String(location.hostname || "").replace(/^www\./i, "");

    return {
      title: title,
      byline: byline,
      published: published,
      site_name: siteName
    };
  }

  function isHiddenInline(el) {
    var style = el.getAttribute("style");
    if (!style) return false;
    return /display\s*:\s*none|visibility\s*:\s*hidden/i.test(style);
  }

  function stripBoilerplate(root) {
    var toRemove = root.querySelectorAll(STRIP_SELECTORS);
    for (var i = 0; i < toRemove.length; i += 1) {
      var node = toRemove[i];
      if (node && node.parentNode && node !== root) {
        node.parentNode.removeChild(node);
      }
    }

    var all = root.querySelectorAll("*");
    var removeList = [];
    for (var j = 0; j < all.length; j += 1) {
      var el = all[j];
      if (!el || el === root) continue;
      if (isHiddenInline(el)) {
        removeList.push(el);
        continue;
      }
      var tag = el.tagName;
      if (tag === "ARTICLE" || tag === "MAIN" || tag === "BODY") continue;

      var ident =
        (typeof el.id === "string" ? el.id : "") +
        " " +
        (typeof el.className === "string" ? el.className : "");
      if (
        ident.trim() &&
        BOILERPLATE_RE.test(ident) &&
        !POSITIVE_RE.test(ident)
      ) {
        removeList.push(el);
      }
    }

    for (var k = 0; k < removeList.length; k += 1) {
      var target = removeList[k];
      if (target && target.parentNode) {
        target.parentNode.removeChild(target);
      }
    }
  }

  function countCommas(text) {
    var matches = text.match(/[,，]/g);
    return matches ? matches.length : 0;
  }

  function linkDensity(el, totalLen) {
    if (totalLen <= 0) return 1;
    var links = el.querySelectorAll("a");
    var linkLen = 0;
    for (var i = 0; i < links.length; i += 1) {
      linkLen += normalizeSpace(links[i].textContent).length;
    }
    return Math.min(1, linkLen / totalLen);
  }

  function scoreCandidate(el) {
    var fullText = normalizeSpace(el.textContent);
    var totalLen = fullText.length;
    if (totalLen < 80) return -1;

    var paragraphs = el.querySelectorAll("p");
    var pTextLen = 0;
    var commas = 0;
    var goodParagraphs = 0;

    for (var i = 0; i < paragraphs.length; i += 1) {
      var pText = normalizeSpace(paragraphs[i].textContent);
      if (pText.length >= 25) {
        pTextLen += pText.length;
        commas += countCommas(pText);
        goodParagraphs += 1;
      } else if (pText.length > 0) {
        pTextLen += Math.floor(pText.length * 0.4);
      }
    }

    // Fallback credit for technical/documentation pages heavy in <pre>/<li>/<blockquote>.
    if (pTextLen < 120) {
      var extraNodes = el.querySelectorAll("blockquote, pre, li");
      for (var e = 0; e < extraNodes.length; e += 1) {
        var eText = normalizeSpace(extraNodes[e].textContent);
        if (eText.length >= 25) {
          pTextLen += Math.floor(eText.length * 0.55);
          commas += countCommas(eText);
        }
      }
    }

    if (pTextLen < 60 && totalLen < 160) return -1;

    var headings = el.querySelectorAll("h1, h2, h3, h4").length;
    var headingBonus = Math.min(headings, 6) * 28;

    var tag = el.tagName;
    var semanticBonus = 0;
    if (tag === "ARTICLE") semanticBonus += 240;
    else if (tag === "MAIN" || el.getAttribute("role") === "main") {
      semanticBonus += 180;
    }

    var ident =
      (typeof el.id === "string" ? el.id : "") +
      " " +
      (typeof el.className === "string" ? el.className : "");
    if (POSITIVE_RE.test(ident)) semanticBonus += 120;
    if (BOILERPLATE_RE.test(ident)) semanticBonus -= 200;

    var rawScore =
      pTextLen +
      goodParagraphs * 24 +
      commas * 14 +
      headingBonus +
      semanticBonus;

    var ld = linkDensity(el, totalLen);
    var densityFactor = Math.max(0.05, 1 - ld * 1.15);

    // Slight depth preference prevents outer layout wrappers from beating the inner article.
    var depth = 0;
    var cur = el.parentNode;
    while (cur && depth < 24) {
      depth += 1;
      cur = cur.parentNode;
    }

    return rawScore * densityFactor + depth * 4;
  }

  function selectBestContainer(root) {
    var candidates = root.querySelectorAll(
      'article, main, [role="main"], section, div'
    );
    var bestEl = root;
    var bestScore = scoreCandidate(root);

    for (var i = 0; i < candidates.length; i += 1) {
      var el = candidates[i];
      var sc = scoreCandidate(el);
      if (sc > bestScore) {
        bestScore = sc;
        bestEl = el;
      }
    }

    return bestEl;
  }

  function pushInlineRun(runs, text, style) {
    if (!text) return;
    var normalized = style.code
      ? text.replace(/[\r\n\t]+/g, " ")
      : text.replace(/[\t\r\n\f\u00a0]+/g, " ").replace(/ {2,}/g, " ");
    if (!normalized) return;

    if (runs.length > 0) {
      var prev = runs[runs.length - 1];
      if (
        prev.bold === style.bold &&
        prev.italic === style.italic &&
        prev.code === style.code &&
        prev.href === style.href
      ) {
        var joined = prev.text + normalized;
        prev.text = style.code ? joined : joined.replace(/ {2,}/g, " ");
        return;
      }
    }

    runs.push({
      text: normalized,
      bold: Boolean(style.bold),
      italic: Boolean(style.italic),
      code: Boolean(style.code),
      href: style.href || null
    });
  }

  function collectInlineRuns(node, style, runs) {
    if (!node) return;
    if (node.nodeType === 3) {
      pushInlineRun(runs, node.nodeValue || "", style);
      return;
    }
    if (node.nodeType !== 1) return;

    var tag = node.tagName;
    if (tag === "BR") {
      pushInlineRun(runs, " ", style);
      return;
    }
    if (
      tag === "SCRIPT" ||
      tag === "STYLE" ||
      tag === "NOSCRIPT" ||
      tag === "SVG" ||
      tag === "IMG" ||
      tag === "FIGURE"
    ) {
      return;
    }

    var nextStyle = {
      bold: style.bold || tag === "STRONG" || tag === "B",
      italic:
        style.italic ||
        tag === "EM" ||
        tag === "I" ||
        tag === "CITE" ||
        tag === "DFN",
      code:
        style.code ||
        tag === "CODE" ||
        tag === "KBD" ||
        tag === "SAMP" ||
        tag === "TT",
      href: style.href
    };

    if (tag === "A") {
      var resolved = resolveSafeUrl(node.getAttribute("href"));
      if (resolved) {
        nextStyle.href = resolved;
      }
    }

    var child = node.firstChild;
    while (child) {
      collectInlineRuns(child, nextStyle, runs);
      child = child.nextSibling;
    }
  }

  function trimRuns(runs) {
    while (runs.length > 0) {
      runs[0].text = runs[0].text.replace(/^ +/, "");
      if (runs[0].text.length === 0) runs.shift();
      else break;
    }
    while (runs.length > 0) {
      var last = runs[runs.length - 1];
      last.text = last.text.replace(/ +$/, "");
      if (last.text.length === 0) runs.pop();
      else break;
    }
    return runs;
  }

  function extractInlineRunsFromElement(el) {
    var runs = [];
    collectInlineRuns(
      el,
      { bold: false, italic: false, code: false, href: null },
      runs
    );
    return trimRuns(runs);
  }

  function bestImageSrc(img) {
    if (!img) return null;
    var wAttr = parseInt(img.getAttribute("width") || "", 10);
    var hAttr = parseInt(img.getAttribute("height") || "", 10);
    if ((wAttr > 0 && wAttr <= 32) || (hAttr > 0 && hAttr <= 32)) {
      return null;
    }

    var candidates = [
      img.getAttribute("src"),
      img.getAttribute("data-src"),
      img.getAttribute("data-original"),
      img.getAttribute("data-lazy-src")
    ];

    var srcset = img.getAttribute("srcset") || img.getAttribute("data-srcset");
    if (srcset) {
      var parts = srcset.split(",");
      var bestUrl = null;
      var bestWidth = -1;
      for (var i = 0; i < parts.length; i += 1) {
        var seg = parts[i].trim().split(/\s+/);
        if (!seg[0]) continue;
        var descriptor = seg[1] || "";
        var widthVal = parseInt(descriptor, 10);
        if (!isFinite(widthVal)) widthVal = 0;
        if (widthVal >= bestWidth) {
          bestWidth = widthVal;
          bestUrl = seg[0];
        }
      }
      if (bestUrl) candidates.unshift(bestUrl);
    }

    for (var j = 0; j < candidates.length; j += 1) {
      var resolved = resolveSafeUrl(candidates[j]);
      if (resolved) return resolved;
    }
    return null;
  }

  function detectCodeLang(preEl, codeEl) {
    var sources = [
      codeEl ? codeEl.className : "",
      preEl ? preEl.className : "",
      codeEl ? codeEl.getAttribute("data-lang") || "" : "",
      preEl ? preEl.getAttribute("data-lang") || "" : ""
    ].join(" ");

    var m = sources.match(/(?:language-|lang-)([a-z0-9_+#.-]+)/i);
    if (m && m[1]) return m[1].toLowerCase();
    var d = codeEl && codeEl.getAttribute("data-lang");
    if (d) return normalizeSpace(d).toLowerCase();
    return "";
  }

  var BLOCK_TAGS = {
    ADDRESS: 1,
    ARTICLE: 1,
    ASIDE: 1,
    BLOCKQUOTE: 1,
    DETAILS: 1,
    DIV: 1,
    DL: 1,
    FIELDSET: 1,
    FIGCAPTION: 1,
    FIGURE: 1,
    H1: 1,
    H2: 1,
    H3: 1,
    H4: 1,
    H5: 1,
    H6: 1,
    HR: 1,
    LI: 1,
    MAIN: 1,
    OL: 1,
    P: 1,
    PRE: 1,
    SECTION: 1,
    TABLE: 1,
    UL: 1
  };

  function hasBlockChild(el) {
    var child = el.firstElementChild;
    while (child) {
      if (BLOCK_TAGS[child.tagName] || child.tagName === "IMG") return true;
      child = child.nextElementSibling;
    }
    return false;
  }

  function extractBlocks(container, docTitle) {
    var blocks = [];
    var normalizedTitle = normalizeSpace(docTitle).toLowerCase();

    function pushBlock(block) {
      if (blocks.length < MAX_BLOCKS) {
        blocks.push(block);
      }
    }

    function pushFigureFromImg(img, captionText) {
      var src = bestImageSrc(img);
      if (!src) return;
      pushBlock({
        kind: "figure",
        src: src,
        alt: normalizeSpace(img.getAttribute("alt") || ""),
        caption: normalizeSpace(captionText || img.getAttribute("title") || "")
      });
    }

    function extractTable(tableEl) {
      var headers = [];
      var rows = [];

      var theadRows = tableEl.querySelectorAll("thead tr");
      var firstRowConsumed = false;
      if (theadRows.length > 0) {
        var ths = theadRows[0].querySelectorAll("th, td");
        for (var i = 0; i < ths.length; i += 1) {
          headers.push(normalizeSpace(ths[i].textContent));
        }
      }

      var allRows = tableEl.querySelectorAll("tbody tr");
      if (allRows.length === 0) {
        allRows = tableEl.querySelectorAll("tr");
      }

      for (var r = 0; r < allRows.length; r += 1) {
        var tr = allRows[r];
        if (tr.parentNode && tr.parentNode.tagName === "THEAD") continue;
        var cells = tr.querySelectorAll("th, td");
        if (cells.length === 0) continue;

        var values = [];
        var allTh = true;
        var hasContent = false;
        for (var c = 0; c < cells.length; c += 1) {
          if (cells[c].tagName !== "TH") allTh = false;
          var txt = normalizeSpace(cells[c].textContent);
          if (txt) hasContent = true;
          values.push(txt);
        }
        if (!hasContent) continue;

        if (headers.length === 0 && !firstRowConsumed && allTh) {
          headers = values;
          firstRowConsumed = true;
        } else {
          rows.push(values);
        }
      }

      if (headers.length > 0 || rows.length > 0) {
        pushBlock({ kind: "table", headers: headers, rows: rows });
      }
    }

    function extractList(listEl) {
      var items = [];
      var children = listEl.children;
      for (var i = 0; i < children.length; i += 1) {
        var li = children[i];
        if (li.tagName !== "LI") continue;
        var runs = extractInlineRunsFromElement(li);
        if (runs.length > 0) {
          items.push(runs);
        }
      }
      if (items.length > 0) {
        pushBlock({
          kind: "list",
          ordered: listEl.tagName === "OL",
          items: items
        });
      }
    }

    function walk(node) {
      if (!node || blocks.length >= MAX_BLOCKS) return;

      if (node.nodeType !== 1) return;
      var tag = node.tagName;

      if (/^H[1-6]$/.test(tag)) {
        var level = parseInt(tag.charAt(1), 10);
        var text = normalizeSpace(node.textContent);
        if (!text) return;
        // Avoid repeating the document title as an initial H1 heading.
        if (
          level === 1 &&
          blocks.length === 0 &&
          text.toLowerCase() === normalizedTitle
        ) {
          return;
        }
        pushBlock({ kind: "heading", level: level, text: text });
        return;
      }

      if (tag === "P") {
        var pRuns = extractInlineRunsFromElement(node);
        if (pRuns.length > 0) {
          pushBlock({ kind: "paragraph", runs: pRuns });
        }
        var pImgs = node.querySelectorAll("img");
        for (var pi = 0; pi < pImgs.length; pi += 1) {
          pushFigureFromImg(pImgs[pi], "");
        }
        return;
      }

      if (tag === "BLOCKQUOTE") {
        var qRuns = extractInlineRunsFromElement(node);
        if (qRuns.length > 0) {
          pushBlock({ kind: "quote", runs: qRuns });
        }
        return;
      }

      if (tag === "PRE") {
        var codeEl = node.querySelector("code");
        var rawCode = String((codeEl || node).textContent || "").replace(
          /^\n+|\n+$/g,
          ""
        );
        if (rawCode.trim()) {
          pushBlock({
            kind: "code",
            lang: detectCodeLang(node, codeEl),
            text: rawCode
          });
        }
        return;
      }

      if (tag === "UL" || tag === "OL") {
        extractList(node);
        return;
      }

      if (tag === "FIGURE") {
        var figImg = node.querySelector("img");
        var figCap = node.querySelector("figcaption");
        var capText = figCap ? normalizeSpace(figCap.textContent) : "";
        if (figImg) {
          pushFigureFromImg(figImg, capText);
        } else if (capText) {
          pushBlock({
            kind: "paragraph",
            runs: [
              {
                text: capText,
                bold: false,
                italic: true,
                code: false,
                href: null
              }
            ]
          });
        }
        return;
      }

      if (tag === "IMG") {
        pushFigureFromImg(node, "");
        return;
      }

      if (tag === "TABLE") {
        extractTable(node);
        return;
      }

      if (tag === "HR") {
        if (blocks.length > 0 && blocks[blocks.length - 1].kind !== "rule") {
          pushBlock({ kind: "rule" });
        }
        return;
      }

      // Container element: recurse into children, grouping loose inline runs into paragraphs.
      if (!hasBlockChild(node)) {
        var directRuns = extractInlineRunsFromElement(node);
        if (directRuns.length > 0) {
          pushBlock({ kind: "paragraph", runs: directRuns });
        }
        return;
      }

      var pendingInline = [];
      function flushPending() {
        var trimmed = trimRuns(pendingInline);
        if (trimmed.length > 0) {
          pushBlock({ kind: "paragraph", runs: trimmed });
        }
        pendingInline = [];
      }

      var child = node.firstChild;
      while (child && blocks.length < MAX_BLOCKS) {
        if (
          child.nodeType === 1 &&
          (BLOCK_TAGS[child.tagName] || child.tagName === "IMG")
        ) {
          flushPending();
          walk(child);
        } else {
          collectInlineRuns(
            child,
            { bold: false, italic: false, code: false, href: null },
            pendingInline
          );
        }
        child = child.nextSibling;
      }
      flushPending();
    }

    walk(container);
    return blocks;
  }

  function measureBlocks(blocks) {
    var totalChars = 0;
    var wordCount = 0;
    var meaningfulBlocks = 0;

    function addText(str) {
      var clean = normalizeSpace(str);
      if (!clean) return;
      totalChars += clean.length;
      wordCount += clean.split(/\s+/).length;
    }

    function addRuns(runs) {
      if (!Array.isArray(runs)) return;
      var combined = "";
      for (var i = 0; i < runs.length; i += 1) {
        combined += runs[i].text || "";
      }
      addText(combined);
    }

    for (var i = 0; i < blocks.length; i += 1) {
      var b = blocks[i];
      if (!b || b.kind === "rule") continue;
      meaningfulBlocks += 1;
      if (b.kind === "heading") {
        addText(b.text);
      } else if (b.kind === "paragraph" || b.kind === "quote") {
        addRuns(b.runs);
      } else if (b.kind === "code") {
        addText(b.text);
      } else if (b.kind === "list" && Array.isArray(b.items)) {
        for (var j = 0; j < b.items.length; j += 1) {
          addRuns(b.items[j]);
        }
      } else if (b.kind === "figure") {
        addText(b.caption || b.alt);
      } else if (b.kind === "table") {
        if (Array.isArray(b.headers)) {
          addText(b.headers.join(" "));
        }
        if (Array.isArray(b.rows)) {
          for (var r = 0; r < b.rows.length; r += 1) {
            addText(b.rows[r].join(" "));
          }
        }
      }
    }

    return {
      totalChars: totalChars,
      wordCount: wordCount,
      meaningfulBlocks: meaningfulBlocks
    };
  }

  try {
    if (!document || !document.body) {
      fail("No readable article found");
      return;
    }

    var meta = extractMetadata();
    var clonedBody = document.body.cloneNode(true);
    stripBoilerplate(clonedBody);

    var bestContainer = selectBestContainer(clonedBody);
    var blocks = extractBlocks(bestContainer, meta.title);
    var stats = measureBlocks(blocks);

    // Fallback to entire cleaned body if a sub-container was too narrow.
    if (
      (stats.totalChars < MIN_READABLE_CHARS || stats.meaningfulBlocks === 0) &&
      bestContainer !== clonedBody
    ) {
      blocks = extractBlocks(clonedBody, meta.title);
      stats = measureBlocks(blocks);
    }

    if (stats.totalChars < MIN_READABLE_CHARS || stats.meaningfulBlocks === 0) {
      fail("No readable article found");
      return;
    }

    postResult({
      action: "reader_extracted",
      ok: true,
      document: {
        title: meta.title,
        byline: meta.byline,
        published: meta.published,
        site_name: meta.site_name,
        source_url: location.href,
        word_count: stats.wordCount,
        blocks: blocks
      }
    });
  } catch (_) {
    fail("No readable article found");
  }
})();
