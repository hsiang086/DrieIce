(function () {
  "use strict";

  if (globalThis.__drieiceHints) {
    return;
  }

  var ALPHABET = "sadfjklewcmpgh";
  var MAX_HINTS = 200;
  var MODES = ["CLICK", "BG TAB", "COPY"];
  var TARGET_SELECTOR = [
    "a[href]",
    "button",
    'input:not([type="hidden"])',
    "textarea",
    "select",
    "summary",
    '[role="button"]',
    '[role="link"]',
    '[role="tab"]',
    '[role="menuitem"]',
    '[role="checkbox"]',
    '[role="radio"]',
    '[contenteditable="true"]',
    '[tabindex]:not([tabindex="-1"])',
    "[onclick]"
  ].join(",");

  var active = false;
  var currentTheme = "parchment";
  var modeIndex = 0;
  var typed = "";
  var overlayEl = null;
  var hudEl = null;
  var hudTextEl = null;
  var entries = [];

  function postClient(payload) {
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

  function paletteFor(theme) {
    if (theme === "obsidian") {
      return {
        accent: "#3847FF",
        fg: "#FFFFFF",
        dimFg: "rgba(255, 255, 255, 0.45)",
        border: "#F5F3EE",
        hudBg: "#101014",
        hudFg: "#F5F3EE",
        hudBorder: "#3847FF"
      };
    }
    return {
      accent: "#0022FF",
      fg: "#FFFFFF",
      dimFg: "rgba(255, 255, 255, 0.45)",
      border: "#0A0A0A",
      hudBg: "#0A0A0A",
      hudFg: "#F7F5F0",
      hudBorder: "#0022FF"
    };
  }

  function generateLabels(count) {
    var labels = [];
    if (count <= 0) return labels;
    var base = ALPHABET.length;

    if (count <= base) {
      for (var i = 0; i < count; i += 1) {
        labels.push(ALPHABET.charAt(i));
      }
      return labels;
    }

    if (count <= base * base) {
      for (var a = 0; a < base && labels.length < count; a += 1) {
        for (var b = 0; b < base && labels.length < count; b += 1) {
          labels.push(ALPHABET.charAt(a) + ALPHABET.charAt(b));
        }
      }
      return labels;
    }

    for (var x = 0; x < base && labels.length < count; x += 1) {
      for (var y = 0; y < base && labels.length < count; y += 1) {
        for (var z = 0; z < base && labels.length < count; z += 1) {
          labels.push(
            ALPHABET.charAt(x) + ALPHABET.charAt(y) + ALPHABET.charAt(z)
          );
        }
      }
    }
    return labels;
  }

  function getVisibleRect(el, vwW, vwH) {
    var rects = el.getClientRects ? el.getClientRects() : null;
    if (rects && rects.length > 0) {
      for (var i = 0; i < rects.length; i += 1) {
        var r = rects[i];
        if (
          r.width >= 4 &&
          r.height >= 4 &&
          r.bottom > 0 &&
          r.top < vwH &&
          r.right > 0 &&
          r.left < vwW
        ) {
          return r;
        }
      }
    }
    var box = el.getBoundingClientRect();
    if (
      box.width >= 4 &&
      box.height >= 4 &&
      box.bottom > 0 &&
      box.top < vwH &&
      box.right > 0 &&
      box.left < vwW
    ) {
      return box;
    }
    return null;
  }

  function elementPriority(el) {
    var tag = el.tagName;
    if (tag === "A" && el.hasAttribute("href")) return 4;
    if (tag === "BUTTON" || tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT") {
      return 3;
    }
    if (tag === "SUMMARY") return 2;
    return 1;
  }

  function rectsOverlapStrongly(a, b) {
    if (Math.abs(a.left - b.left) < 10 && Math.abs(a.top - b.top) < 10) {
      return true;
    }
    var xOverlap = Math.max(0, Math.min(a.right, b.right) - Math.max(a.left, b.left));
    var yOverlap = Math.max(0, Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top));
    var inter = xOverlap * yOverlap;
    if (inter <= 0) return false;
    var minArea = Math.min(a.width * a.height, b.width * b.height);
    return minArea > 0 && inter / minArea > 0.75;
  }

  function collectTargets() {
    var vwW = window.innerWidth || document.documentElement.clientWidth || 0;
    var vwH = window.innerHeight || document.documentElement.clientHeight || 0;
    if (vwW <= 0 || vwH <= 0) return [];

    var nodes = document.querySelectorAll(TARGET_SELECTOR);
    var accepted = [];

    for (var i = 0; i < nodes.length; i += 1) {
      var el = nodes[i];
      if (!el || el.disabled) continue;
      if (el.getAttribute("aria-disabled") === "true") continue;
      if (overlayEl && overlayEl.contains(el)) continue;

      var cs = window.getComputedStyle(el);
      if (
        !cs ||
        cs.display === "none" ||
        cs.visibility === "hidden" ||
        cs.pointerEvents === "none" ||
        parseFloat(cs.opacity) === 0
      ) {
        continue;
      }

      var rect = getVisibleRect(el, vwW, vwH);
      if (!rect) continue;

      var prio = elementPriority(el);
      var duplicateIdx = -1;

      for (var j = 0; j < accepted.length; j += 1) {
        var existing = accepted[j];
        var nested = existing.el.contains(el) || el.contains(existing.el);
        var closeOverlap = rectsOverlapStrongly(existing.rect, rect);
        if (closeOverlap || (nested && Math.abs(existing.rect.top - rect.top) < 18 && Math.abs(existing.rect.left - rect.left) < 24)) {
          duplicateIdx = j;
          break;
        }
      }

      if (duplicateIdx !== -1) {
        if (prio > accepted[duplicateIdx].prio) {
          accepted[duplicateIdx] = { el: el, rect: rect, prio: prio };
        }
      } else {
        accepted.push({ el: el, rect: rect, prio: prio });
      }
    }

    accepted.sort(function (a, b) {
      var rowDiff = Math.round(a.rect.top / 8) - Math.round(b.rect.top / 8);
      if (rowDiff !== 0) return rowDiff;
      return a.rect.left - b.rect.left;
    });

    if (accepted.length > MAX_HINTS) {
      accepted.length = MAX_HINTS;
    }

    return accepted;
  }

  function updateHud() {
    if (!hudTextEl) return;
    var modeLabel = MODES[modeIndex];
    var prefix = typed ? " · " + typed.toUpperCase() : "";
    hudTextEl.textContent =
      "HINTS // [" +
      modeLabel +
      "]" +
      prefix +
      " · ⇧ BG TAB · ⌃ COPY · TAB MODE · ESC";
  }

  function updateBadges() {
    for (var i = 0; i < entries.length; i += 1) {
      var item = entries[i];
      if (!typed) {
        item.badge.style.display = "inline-block";
        item.prefixSpan.textContent = "";
        item.restSpan.textContent = item.label.toUpperCase();
      } else if (item.label.indexOf(typed) === 0) {
        item.badge.style.display = "inline-block";
        item.prefixSpan.textContent = typed.toUpperCase();
        item.restSpan.textContent = item.label.slice(typed.length).toUpperCase();
      } else {
        item.badge.style.display = "none";
      }
    }
    updateHud();
  }

  function extractTargetUrl(el) {
    if (!el) return null;
    var anchor = el.tagName === "A" ? el : el.closest ? el.closest("a[href]") : null;
    var raw = anchor ? anchor.getAttribute("href") : el.getAttribute("data-href");
    if (!raw) return null;
    try {
      var parsed = new URL(raw, document.baseURI || location.href);
      if (parsed.protocol === "http:" || parsed.protocol === "https:") {
        return parsed.href;
      }
    } catch (_) {
      // Invalid URL.
    }
    return null;
  }

  function isTextEditable(el) {
    if (!el) return false;
    if (el.isContentEditable) return true;
    var tag = el.tagName;
    if (tag === "TEXTAREA" || tag === "SELECT") return true;
    if (tag === "INPUT") {
      var type = (el.getAttribute("type") || "text").toLowerCase();
      return (
        type !== "button" &&
        type !== "submit" &&
        type !== "reset" &&
        type !== "checkbox" &&
        type !== "radio" &&
        type !== "file" &&
        type !== "image"
      );
    }
    return false;
  }

  function activateTarget(el, forceBg, forceCopy) {
    var mode = MODES[modeIndex];
    var effectiveMode = forceCopy
      ? "COPY"
      : forceBg
        ? "BG TAB"
        : mode;

    var url = extractTargetUrl(el);

    if (effectiveMode === "COPY") {
      if (url) {
        postClient({ action: "hint_copy", url: url });
        postClient({ action: "hint_toast", message: "Copied link URL" });
      } else {
        postClient({
          action: "hint_toast",
          message: "Target has no URL to copy"
        });
      }
      return;
    }

    if (effectiveMode === "BG TAB") {
      if (url) {
        postClient({ action: "hint_open_tab", url: url, background: true });
        return;
      }
      postClient({
        action: "hint_toast",
        message: "Target has no link URL — clicking instead"
      });
    }

    if (isTextEditable(el)) {
      try {
        el.focus();
        if (typeof el.select === "function" && el.tagName === "INPUT") {
          el.select();
        }
      } catch (_) {
        // Ignore focus failures.
      }
      return;
    }

    try {
      if (typeof el.focus === "function") {
        el.focus({ preventScroll: true });
      }
    } catch (_) {
      // Ignore focus errors.
    }

    try {
      el.click();
    } catch (_) {
      var clickEvent = new MouseEvent("click", {
        bubbles: true,
        cancelable: true,
        view: window
      });
      el.dispatchEvent(clickEvent);
    }
  }

  function onKeyDown(ev) {
    if (!active) return;

    // Always let macOS Command (⌘) shortcuts through untouched.
    if (ev.metaKey) return;

    if (ev.key === "Escape") {
      ev.preventDefault();
      ev.stopPropagation();
      dismiss();
      return;
    }

    if (ev.key === "Tab") {
      ev.preventDefault();
      ev.stopPropagation();
      modeIndex = (modeIndex + 1) % MODES.length;
      updateHud();
      return;
    }

    if (ev.key === "Backspace") {
      ev.preventDefault();
      ev.stopPropagation();
      if (typed.length > 0) {
        typed = typed.slice(0, -1);
        updateBadges();
      }
      return;
    }

    // Use ev.code (KeyA-KeyZ) so Shift/Ctrl/Option modifiers produce reliable letters on macOS.
    var codeMatch = /^Key([A-Z])$/.exec(ev.code || "");
    if (!codeMatch) return;

    ev.preventDefault();
    ev.stopPropagation();

    var ch = codeMatch[1].toLowerCase();
    if (ALPHABET.indexOf(ch) === -1) return;

    var nextTyped = typed + ch;
    var matches = [];
    for (var i = 0; i < entries.length; i += 1) {
      if (entries[i].label.indexOf(nextTyped) === 0) {
        matches.push(entries[i]);
      }
    }

    if (matches.length === 0) {
      return;
    }

    typed = nextTyped;
    updateBadges();

    if (matches.length === 1 && matches[0].label === typed) {
      var targetEl = matches[0].el;
      var forceBg = Boolean(ev.shiftKey);
      var forceCopy = Boolean(ev.ctrlKey);
      dismiss();
      activateTarget(targetEl, forceBg, forceCopy);
    }
  }

  function onViewportChange() {
    if (active) {
      dismiss();
    }
  }

  function mountOverlay(targets, theme) {
    var palette = paletteFor(theme);
    var labels = generateLabels(targets.length);
    var vwW = window.innerWidth || document.documentElement.clientWidth || 1200;
    var vwH = window.innerHeight || document.documentElement.clientHeight || 800;

    overlayEl = document.createElement("div");
    overlayEl.setAttribute("data-drieice-hints", "overlay");
    overlayEl.style.position = "fixed";
    overlayEl.style.left = "0px";
    overlayEl.style.top = "0px";
    overlayEl.style.width = "0px";
    overlayEl.style.height = "0px";
    overlayEl.style.overflow = "visible";
    overlayEl.style.pointerEvents = "none";
    overlayEl.style.zIndex = "2147483647";
    overlayEl.style.margin = "0px";
    overlayEl.style.padding = "0px";
    overlayEl.style.border = "0px";

    entries = [];

    for (var i = 0; i < targets.length; i += 1) {
      var t = targets[i];
      var label = labels[i];

      var badge = document.createElement("div");
      var left = Math.max(2, Math.min(vwW - 38, Math.round(t.rect.left)));
      var top = Math.max(2, Math.min(vwH - 22, Math.round(t.rect.top)));

      badge.style.position = "fixed";
      badge.style.left = left + "px";
      badge.style.top = top + "px";
      badge.style.display = "inline-block";
      badge.style.boxSizing = "border-box";
      badge.style.padding = "3px 5px";
      badge.style.margin = "0px";
      badge.style.backgroundColor = palette.accent;
      badge.style.color = palette.fg;
      badge.style.border = "1px solid " + palette.border;
      badge.style.borderRadius = "0px";
      badge.style.boxShadow = "none";
      badge.style.fontFamily = '"JetBrains Mono", "SF Mono", Menlo, monospace';
      badge.style.fontSize = "11px";
      badge.style.fontWeight = "600";
      badge.style.lineHeight = "1";
      badge.style.letterSpacing = "0.08em";
      badge.style.textTransform = "uppercase";
      badge.style.whiteSpace = "nowrap";
      badge.style.pointerEvents = "none";
      badge.style.userSelect = "none";
      badge.style.zIndex = "2147483647";

      var prefixSpan = document.createElement("span");
      prefixSpan.style.color = palette.dimFg;
      prefixSpan.textContent = "";

      var restSpan = document.createElement("span");
      restSpan.style.color = palette.fg;
      restSpan.textContent = label.toUpperCase();

      badge.appendChild(prefixSpan);
      badge.appendChild(restSpan);
      overlayEl.appendChild(badge);

      entries.push({
        el: t.el,
        label: label,
        badge: badge,
        prefixSpan: prefixSpan,
        restSpan: restSpan
      });
    }

    hudEl = document.createElement("div");
    hudEl.setAttribute("data-drieice-hints", "hud");
    hudEl.style.position = "fixed";
    hudEl.style.right = "16px";
    hudEl.style.bottom = "16px";
    hudEl.style.display = "inline-flex";
    hudEl.style.alignItems = "center";
    hudEl.style.boxSizing = "border-box";
    hudEl.style.padding = "7px 11px";
    hudEl.style.margin = "0px";
    hudEl.style.backgroundColor = palette.hudBg;
    hudEl.style.color = palette.hudFg;
    hudEl.style.border = "1px solid " + palette.hudBorder;
    hudEl.style.borderRadius = "0px";
    hudEl.style.boxShadow = "none";
    hudEl.style.fontFamily = '"JetBrains Mono", "SF Mono", Menlo, monospace';
    hudEl.style.fontSize = "11px";
    hudEl.style.fontWeight = "500";
    hudEl.style.lineHeight = "1.2";
    hudEl.style.letterSpacing = "0.08em";
    hudEl.style.textTransform = "uppercase";
    hudEl.style.whiteSpace = "nowrap";
    hudEl.style.pointerEvents = "none";
    hudEl.style.userSelect = "none";
    hudEl.style.zIndex = "2147483647";

    hudTextEl = document.createElement("span");
    hudEl.appendChild(hudTextEl);
    overlayEl.appendChild(hudEl);

    var mountRoot = document.documentElement || document.body;
    if (mountRoot) {
      mountRoot.appendChild(overlayEl);
    }

    updateHud();
  }

  function dismiss() {
    var wasActive = active;
    active = false;
    typed = "";
    modeIndex = 0;
    entries = [];

    window.removeEventListener("keydown", onKeyDown, true);
    window.removeEventListener("scroll", onViewportChange, true);
    window.removeEventListener("resize", onViewportChange, false);

    if (overlayEl && overlayEl.parentNode) {
      overlayEl.parentNode.removeChild(overlayEl);
    }
    overlayEl = null;
    hudEl = null;
    hudTextEl = null;

    if (wasActive) {
      postClient({ action: "hint_state", active: false, count: 0 });
    }
  }

  function toggle(theme) {
    if (active) {
      dismiss();
      return;
    }

    currentTheme = theme === "obsidian" ? "obsidian" : "parchment";
    typed = "";
    modeIndex = 0;

    var targets = collectTargets();
    if (targets.length === 0) {
      postClient({ action: "hint_toast", message: "No clickable links in view" });
      postClient({ action: "hint_state", active: false, count: 0 });
      return;
    }

    active = true;
    mountOverlay(targets, currentTheme);

    window.addEventListener("keydown", onKeyDown, true);
    window.addEventListener("scroll", onViewportChange, true);
    window.addEventListener("resize", onViewportChange, false);

    postClient({ action: "hint_state", active: true, count: targets.length });
  }

  globalThis.__drieiceHints = {
    toggle: toggle,
    dismiss: dismiss,
    isActive: function () {
      return active;
    }
  };
})();
