/**
 * Self-contained scripts injected into the WKWebView. Each function is
 * stringified and evaluated by the Tauri Playwright bridge, so it must not
 * reference anything outside its own body.
 */

// The real serializer is defined separately to keep the stringification clean.
function domSerializer(options) {
  var selector = options.selector || "body";
  var maxDepth = options.depth == null ? 4 : options.depth;
  var maxNodes = options.maxNodes || 400;
  var count = 0;

  function implicitRole(el) {
    var tag = el.tagName.toLowerCase();
    if (tag === "button") return "button";
    if (tag === "a" && el.hasAttribute("href")) return "link";
    if (tag === "nav") return "navigation";
    if (tag === "main") return "main";
    if (tag === "aside") return "complementary";
    if (tag === "header") return "banner";
    if (tag === "footer") return "contentinfo";
    if (tag === "dialog") return "dialog";
    if (/^h[1-6]$/.test(tag)) return "heading";
    if (tag === "ul" || tag === "ol") return "list";
    if (tag === "li") return "listitem";
    if (tag === "select") return "combobox";
    if (tag === "textarea") return "textbox";
    if (tag === "summary") return "button";
    if (tag === "input") {
      var type = (el.getAttribute("type") || "text").toLowerCase();
      if (type === "checkbox") return "checkbox";
      if (type === "radio") return "radio";
      if (type === "search") return "searchbox";
      if (type === "range") return "slider";
      if (type === "button" || type === "submit" || type === "reset")
        return "button";
      return "textbox";
    }
    return null;
  }

  function labelText(el) {
    var ids = el.getAttribute("aria-labelledby");
    if (!ids) return "";
    return ids
      .split(/\s+/)
      .map(function (id) {
        var target = document.getElementById(id);
        return target
          ? (target.innerText || target.textContent || "").trim()
          : "";
      })
      .filter(Boolean)
      .join(" ");
  }

  function accessibleName(el) {
    var label = el.getAttribute("aria-label");
    if (label && label.trim()) return label.trim();
    var labelled = labelText(el);
    if (labelled) return labelled;
    var alt = el.getAttribute("alt");
    if (alt && alt.trim()) return alt.trim();
    var title = el.getAttribute("title");
    if (title && title.trim()) return title.trim();
    var placeholder = el.getAttribute("placeholder");
    if (placeholder && placeholder.trim()) return placeholder.trim();
    var text = (el.innerText || el.textContent || "")
      .replace(/\s+/g, " ")
      .trim();
    return text ? text.slice(0, 80) : "";
  }

  function cssPath(el) {
    if (el === document.body) return "body";
    if (el === document.documentElement) return "html";
    var parts = [];
    var node = el;
    while (
      node &&
      node.nodeType === 1 &&
      node !== document.body &&
      parts.length < 5
    ) {
      var part = node.tagName.toLowerCase();
      if (node.id) {
        parts.unshift(part + "#" + node.id);
        break;
      }
      var classes = (node.getAttribute("class") || "")
        .split(/\s+/)
        .filter(function (name) {
          return name && name.indexOf("is-") !== 0;
        })
        .slice(0, 2);
      if (classes.length) part += "." + classes.join(".");
      var parent = node.parentElement;
      if (parent && parent.children.length > 1) {
        var index = 1;
        for (var i = 0; i < parent.children.length; i++) {
          if (parent.children[i] === node) break;
          if (parent.children[i].tagName === node.tagName) index++;
        }
        part += ":nth-of-type(" + index + ")";
      }
      parts.unshift(part);
      node = node.parentElement;
    }
    return parts.join(" > ");
  }

  function round(value) {
    var n = parseFloat(value);
    return Number.isFinite(n) ? Math.round(n * 10) / 10 : value;
  }

  function walk(el, level) {
    if (count >= maxNodes) return null;
    var tag = el.tagName.toLowerCase();
    if (
      ["script", "style", "link", "meta", "noscript", "template"].indexOf(
        tag,
      ) >= 0
    )
      return null;
    if (el.closest("#__ui_probe_highlights")) return null;

    var rect = el.getBoundingClientRect();
    var cs = getComputedStyle(el);
    if (
      tag !== "body" &&
      tag !== "html" &&
      rect.width === 0 &&
      rect.height === 0
    )
      return null;

    count += 1;
    var node = {
      tag: tag,
      path: cssPath(el),
      role: el.getAttribute("role") || implicitRole(el),
      name: accessibleName(el),
      bbox: {
        x: round(rect.left),
        y: round(rect.top),
        width: round(rect.width),
        height: round(rect.height),
      },
      styles: {
        userSelect: cs.userSelect || cs.getPropertyValue("-webkit-user-select"),
        cursor: cs.cursor,
        overscrollBehavior:
          cs.overscrollBehavior || cs.getPropertyValue("overscroll-behavior"),
        overscrollBehaviorY:
          cs.overscrollBehaviorY ||
          cs.getPropertyValue("overscroll-behavior-y"),
        webkitUserDrag: cs.getPropertyValue("-webkit-user-drag"),
        position: cs.position,
        zIndex: cs.zIndex,
        display: cs.display,
        visibility: cs.visibility,
        backdropFilter:
          cs.backdropFilter || cs.getPropertyValue("-webkit-backdrop-filter"),
        fontSmoothing: cs.getPropertyValue("-webkit-font-smoothing"),
        animationName: cs.animationName,
        paddingBlockStart: cs.paddingBlockStart || cs.paddingTop,
        fontSize: cs.fontSize,
        borderRadius: cs.borderRadius,
        backgroundColor: cs.backgroundColor,
        color: cs.color,
      },
      attrs: {},
      text: "",
      children: [],
    };

    [
      "data-tauri-drag-region",
      "data-platform",
      "data-material",
      "data-theme",
      "aria-label",
      "aria-labelledby",
      "aria-controls",
      "aria-selected",
      "aria-activedescendant",
      "aria-expanded",
      "aria-hidden",
      "tabindex",
      "title",
      "role",
    ].forEach(function (name) {
      if (el.hasAttribute(name)) node.attrs[name] = el.getAttribute(name);
    });

    if (level < maxDepth) {
      for (var i = 0; i < el.children.length; i++) {
        var child = walk(el.children[i], level + 1);
        if (child) node.children.push(child);
      }
    } else if (el.children.length) {
      node.childCount = el.children.length;
    }

    if (!node.name) {
      var text = (el.textContent || "").replace(/\s+/g, " ").trim();
      if (text) node.text = text.slice(0, 80);
    }
    return node;
  }

  var root = document.querySelector(selector);
  if (!root) return { error: "not found: " + selector };
  var tree = walk(root, 0);
  return {
    selector: selector,
    url: location.hash || location.href,
    viewport: {
      width: window.innerWidth,
      height: window.innerHeight,
      dpr: window.devicePixelRatio,
    },
    nodeCount: count,
    root: tree,
  };
}

// A compact, human-readable accessibility view built from the same DOM.
function ariaSerializer(options) {
  var selector = options.selector || "body";
  var maxNodes = options.maxNodes || 300;
  var count = 0;
  var lines = [];

  function implicitRole(el) {
    var tag = el.tagName.toLowerCase();
    if (tag === "button") return "button";
    if (tag === "a" && el.hasAttribute("href")) return "link";
    if (tag === "nav") return "navigation";
    if (tag === "main") return "main";
    if (tag === "aside") return "complementary";
    if (tag === "header") return "banner";
    if (tag === "footer") return "contentinfo";
    if (tag === "dialog") return "dialog";
    if (/^h[1-6]$/.test(tag)) return "heading";
    if (tag === "ul" || tag === "ol") return "list";
    if (tag === "li") return "listitem";
    if (tag === "select") return "combobox";
    if (tag === "textarea") return "textbox";
    if (tag === "input") {
      var type = (el.getAttribute("type") || "text").toLowerCase();
      if (type === "checkbox") return "checkbox";
      if (type === "radio") return "radio";
      if (type === "search") return "searchbox";
      if (type === "button" || type === "submit" || type === "reset")
        return "button";
      return "textbox";
    }
    return null;
  }

  function nameOf(el) {
    return (
      el.getAttribute("aria-label") ||
      (el.getAttribute("aria-labelledby") &&
        el
          .getAttribute("aria-labelledby")
          .split(/\s+/)
          .map(function (id) {
            var target = document.getElementById(id);
            return target ? (target.innerText || "").trim() : "";
          })
          .filter(Boolean)
          .join(" ")) ||
      el.getAttribute("alt") ||
      el.getAttribute("title") ||
      el.getAttribute("placeholder") ||
      (el.innerText || el.textContent || "")
        .replace(/\s+/g, " ")
        .trim()
        .slice(0, 60) ||
      ""
    );
  }

  function walk(el, level) {
    if (count >= maxNodes) return;
    var tag = el.tagName.toLowerCase();
    if (
      ["script", "style", "link", "meta", "noscript", "template"].indexOf(
        tag,
      ) >= 0
    )
      return;
    if (el.closest("#__ui_probe_highlights")) return;
    var role = el.getAttribute("role") || implicitRole(el);
    var name = nameOf(el);
    var isFocusable =
      el.hasAttribute("tabindex") ||
      ["button", "a", "input", "select", "textarea", "summary"].indexOf(tag) >=
        0;
    if (role || isFocusable) {
      count += 1;
      var bits = ["-".repeat(level) + (role || tag)];
      if (name) bits.push(JSON.stringify(name));
      if (el.getAttribute("aria-selected"))
        bits.push("selected=" + el.getAttribute("aria-selected"));
      if (el.getAttribute("aria-expanded"))
        bits.push("expanded=" + el.getAttribute("aria-expanded"));
      if (el.getAttribute("aria-controls"))
        bits.push("controls=" + el.getAttribute("aria-controls"));
      if (el.getAttribute("aria-activedescendant"))
        bits.push(
          "activedescendant=" + el.getAttribute("aria-activedescendant"),
        );
      if (el.getAttribute("aria-hidden") === "true") bits.push("[aria-hidden]");
      if (
        el.getAttribute("role") === "tab" &&
        !el.getAttribute("aria-controls")
      )
        bits.push("[tab-without-controls]");
      if (el.getAttribute("role") === "option") {
        var nested = el.querySelectorAll(
          "button, a, input, select, textarea, [tabindex]",
        );
        if (nested.length)
          bits.push("[nested-interactive x" + nested.length + "]");
      }
      if (isFocusable && !name) bits.push("[unnamed]");
      lines.push(bits.join(" "));
    }
    for (var i = 0; i < el.children.length; i++)
      walk(el.children[i], level + (role ? 1 : 0));
  }

  var root = document.querySelector(selector);
  if (!root) return { error: "not found: " + selector };
  walk(root, 0);
  return { selector: selector, count: count, tree: lines.join("\n") };
}

function scanScrollbar() {
  var hits = [];
  for (var i = 0; i < document.styleSheets.length; i++) {
    try {
      var rules = document.styleSheets[i].cssRules;
      for (var j = 0; j < rules.length; j++) {
        var rule = rules[j];
        if (
          rule.selectorText &&
          rule.selectorText.indexOf("::-webkit-scrollbar") >= 0
        ) {
          hits.push(rule.cssText.slice(0, 180));
        }
        if (rule.cssRules) {
          for (var k = 0; k < rule.cssRules.length; k++) {
            var nested = rule.cssRules[k];
            if (
              nested.selectorText &&
              nested.selectorText.indexOf("::-webkit-scrollbar") >= 0
            ) {
              hits.push(nested.cssText.slice(0, 180));
            }
          }
        }
      }
    } catch {
      // cross-origin stylesheets are not inspectable
    }
  }
  var body = getComputedStyle(document.body);
  var root = getComputedStyle(document.documentElement);
  return {
    rules: hits.slice(0, 20),
    bodyScrollbarWidth: body.scrollbarWidth,
    rootScrollbarWidth: root.scrollbarWidth,
  };
}

function drawHighlights(selectors) {
  var previous = document.getElementById("__ui_probe_highlights");
  if (previous) previous.remove();
  var layer = document.createElement("div");
  layer.id = "__ui_probe_highlights";
  layer.setAttribute("data-ui-probe-highlight", "1");
  layer.style.cssText =
    "position:fixed;inset:0;pointer-events:none;z-index:2147483647;font-family:ui-monospace,monospace";
  var boxes = [];
  var index = 0;
  selectors.forEach(function (selector) {
    var nodes = document.querySelectorAll(selector);
    for (var i = 0; i < nodes.length; i++) {
      var el = nodes[i];
      el.scrollIntoView({ block: "nearest", inline: "nearest" });
      var rect = el.getBoundingClientRect();
      if (rect.width === 0 && rect.height === 0) continue;
      index += 1;
      var box = document.createElement("div");
      box.style.cssText =
        "position:fixed;left:" +
        rect.left +
        "px;top:" +
        rect.top +
        "px;width:" +
        rect.width +
        "px;height:" +
        rect.height +
        "px;outline:2px solid #ff2d95;outline-offset:-2px;background:rgba(255,45,149,0.08);box-sizing:border-box";
      var tag = document.createElement("div");
      tag.textContent =
        index +
        " " +
        selector +
        " " +
        Math.round(rect.width) +
        "×" +
        Math.round(rect.height);
      tag.style.cssText =
        "position:absolute;left:0;top:" +
        (rect.top < 20 ? "2px" : "-18px") +
        ";background:#ff2d95;color:#fff;font:10px/1.4 ui-monospace,monospace;padding:1px 4px;border-radius:2px;white-space:nowrap";
      box.appendChild(tag);
      layer.appendChild(box);
      boxes.push({
        index: index,
        selector: selector,
        x: rect.left,
        y: rect.top,
        width: rect.width,
        height: rect.height,
      });
    }
  });
  document.documentElement.appendChild(layer);
  return boxes;
}

function fireContextMenu(selector) {
  var el = document.querySelector(selector);
  if (!el) return { error: "not found: " + selector };
  el.scrollIntoView({ block: "center" });
  var rect = el.getBoundingClientRect();
  var x = rect.left + Math.min(20, rect.width / 2);
  var y = rect.top + Math.min(20, rect.height / 2);
  var event = new MouseEvent("contextmenu", {
    bubbles: true,
    cancelable: true,
    clientX: x,
    clientY: y,
    button: 2,
  });
  el.dispatchEvent(event);
  return {
    defaultPrevented: event.defaultPrevented,
    x: x,
    y: y,
    rect: { x: rect.left, y: rect.top, width: rect.width, height: rect.height },
  };
}

function readActiveElement() {
  var el = document.activeElement;
  if (!el) return null;
  return {
    tag: el.tagName.toLowerCase(),
    role: el.getAttribute("role"),
    className: el.getAttribute("class"),
    id: el.id || null,
    name:
      el.getAttribute("aria-label") ||
      (el.innerText || "").replace(/\s+/g, " ").trim().slice(0, 80) ||
      el.id ||
      null,
    selected: el.getAttribute("aria-selected"),
    controls: el.getAttribute("aria-controls"),
  };
}

function readStyleMap(selectors) {
  var out = {};
  selectors.forEach(function (selector) {
    var el = document.querySelector(selector);
    if (!el) {
      out[selector] = null;
      return;
    }
    var cs = getComputedStyle(el);
    var rect = el.getBoundingClientRect();
    out[selector] = {
      tag: el.tagName.toLowerCase(),
      bbox: {
        x: Math.round(rect.left),
        y: Math.round(rect.top),
        width: Math.round(rect.width),
        height: Math.round(rect.height),
      },
      userSelect: cs.userSelect || cs.getPropertyValue("-webkit-user-select"),
      cursor: cs.cursor,
      overscrollBehavior:
        cs.overscrollBehaviorY || cs.getPropertyValue("overscroll-behavior-y"),
      webkitUserDrag: cs.getPropertyValue("-webkit-user-drag"),
      webkitFontSmoothing: cs.getPropertyValue("-webkit-font-smoothing"),
      backdropFilter:
        cs.backdropFilter || cs.getPropertyValue("-webkit-backdrop-filter"),
      animationName: cs.animationName,
      fontSize: cs.fontSize,
      borderRadius: cs.borderRadius,
      paddingBlockStart: cs.paddingBlockStart || cs.paddingTop,
      backgroundColor: cs.backgroundColor,
      color: cs.color,
      display: cs.display,
      visibility: cs.visibility,
      position: cs.position,
      zIndex: cs.zIndex,
    };
  });
  return out;
}

export function domTreeScript(options = {}) {
  return `(${domSerializer.toString()})(${JSON.stringify({
    selector: options.selector || "body",
    depth: options.depth ?? 4,
    maxNodes: options.maxNodes ?? 400,
  })})`;
}

export function ariaTreeScript(options = {}) {
  return `(${ariaSerializer.toString()})(${JSON.stringify({
    selector: options.selector || "body",
    maxNodes: options.maxNodes ?? 300,
  })})`;
}

export function scrollbarScript() {
  return `(${scanScrollbar.toString()})()`;
}

export function highlightScript(selectors) {
  return `(${drawHighlights.toString()})(${JSON.stringify(selectors)})`;
}

export function clearHighlightScript() {
  return `(function(){ var el = document.getElementById("__ui_probe_highlights"); if (el) el.remove(); return true; })()`;
}

export function contextMenuScript(selector) {
  return `(${fireContextMenu.toString()})(${JSON.stringify(selector)})`;
}

export function activeElementScript() {
  return `(${readActiveElement.toString()})()`;
}

export function styleMapScript(selectors) {
  return `(${readStyleMap.toString()})(${JSON.stringify(selectors)})`;
}
