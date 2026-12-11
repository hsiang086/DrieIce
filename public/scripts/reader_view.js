(function () {
  "use strict";

  var MIN_FONT_PX = 15;
  var MAX_FONT_PX = 24;
  var DEFAULT_FONT_PX = 18;
  var NARROW_MEASURE = "65ch";
  var WIDE_MEASURE = "78ch";

  var currentFontPx = DEFAULT_FONT_PX;
  var currentMeasure = NARROW_MEASURE;

  function postReader(payload) {
    try {
      if (
        window.webkit &&
        window.webkit.messageHandlers &&
        window.webkit.messageHandlers.drieice
      ) {
        window.webkit.messageHandlers.drieice.postMessage(
          JSON.stringify(payload)
        );
        return true;
      }
    } catch (_) {
      // Ignore outside WKWebView.
    }
    return false;
  }

  function applyTheme(theme) {
    var resolved = theme === "obsidian" ? "obsidian" : "parchment";
    document.documentElement.dataset.theme = resolved;
    var btn = document.getElementById("reader-theme");
    if (btn) {
      btn.textContent =
        resolved === "obsidian" ? "[ PARCHMENT ]" : "[ OBSIDIAN ]";
    }
  }

  function applyFontSize(px) {
    var clamped = Math.max(MIN_FONT_PX, Math.min(MAX_FONT_PX, Math.round(px)));
    currentFontPx = clamped;
    document.documentElement.style.setProperty(
      "--reader-font-size",
      clamped + "px"
    );

    var decBtn = document.getElementById("reader-font-dec");
    var incBtn = document.getElementById("reader-font-inc");
    if (decBtn) decBtn.disabled = clamped <= MIN_FONT_PX;
    if (incBtn) incBtn.disabled = clamped >= MAX_FONT_PX;
  }

  function applyMeasure(measure) {
    currentMeasure = measure === WIDE_MEASURE ? WIDE_MEASURE : NARROW_MEASURE;
    document.documentElement.style.setProperty(
      "--reader-measure",
      currentMeasure
    );
    var measureBtn = document.getElementById("reader-measure");
    if (measureBtn) {
      measureBtn.textContent =
        currentMeasure === WIDE_MEASURE ? "78CH" : "65CH";
      measureBtn.title =
        currentMeasure === WIDE_MEASURE
          ? "Switch to classic 65ch reading measure"
          : "Switch to wide 78ch reading measure";
    }
  }

  // Expose theme sync hook for native AppKit calls.
  window.__drieiceSetTheme = applyTheme;

  function init() {
    applyTheme(document.documentElement.dataset.theme || "parchment");
    applyFontSize(currentFontPx);
    applyMeasure(currentMeasure);

    var decBtn = document.getElementById("reader-font-dec");
    if (decBtn) {
      decBtn.addEventListener("click", function () {
        applyFontSize(currentFontPx - 1);
      });
    }

    var incBtn = document.getElementById("reader-font-inc");
    if (incBtn) {
      incBtn.addEventListener("click", function () {
        applyFontSize(currentFontPx + 1);
      });
    }

    var measureBtn = document.getElementById("reader-measure");
    if (measureBtn) {
      measureBtn.addEventListener("click", function () {
        applyMeasure(
          currentMeasure === WIDE_MEASURE ? NARROW_MEASURE : WIDE_MEASURE
        );
      });
    }

    var themeBtn = document.getElementById("reader-theme");
    if (themeBtn) {
      themeBtn.addEventListener("click", function () {
        if (!postReader({ action: "toggle_theme" })) {
          var next =
            document.documentElement.dataset.theme === "obsidian"
              ? "parchment"
              : "obsidian";
          applyTheme(next);
        }
      });
    }

    var exitBtn = document.getElementById("reader-exit");
    if (exitBtn) {
      exitBtn.addEventListener("click", function () {
        postReader({ action: "reader_exit" });
      });
    }

    var origBtn = document.getElementById("reader-original");
    if (origBtn) {
      origBtn.addEventListener("click", function (ev) {
        ev.preventDefault();
        postReader({ action: "reader_exit" });
      });
    }

    var article = document.querySelector(".reader-article");
    if (article) {
      article.addEventListener("click", function (ev) {
        var link = ev.target && ev.target.closest ? ev.target.closest("a[href]") : null;
        if (!link || !article.contains(link)) return;
        ev.preventDefault();
        var href = link.href;
        if (!href || !/^https?:\/\//i.test(href)) return;
        postReader({
          action: "reader_navigate",
          url: href,
          background: Boolean(ev.metaKey || ev.shiftKey)
        });
      });

      article.addEventListener("auxclick", function (ev) {
        if (ev.button !== 1) return;
        var link = ev.target && ev.target.closest ? ev.target.closest("a[href]") : null;
        if (!link || !article.contains(link)) return;
        ev.preventDefault();
        var href = link.href;
        if (!href || !/^https?:\/\//i.test(href)) return;
        postReader({
          action: "reader_navigate",
          url: href,
          background: true
        });
      });
    }
  }

  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", init);
  } else {
    init();
  }
})();
