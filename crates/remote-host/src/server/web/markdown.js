// Zero-dependency streaming-safe Markdown -> DOM renderer (strictly no innerHTML).

import { highlightToFragment } from "/mobile/highlight.js";
import { icon } from "/mobile/icons.js";

const COLLAPSE_THRESHOLD_LINES = 24;

function el(tag, attrs, ...children) {
  const node = document.createElement(tag);
  if (attrs) {
    for (const [k, v] of Object.entries(attrs)) {
      if (v === null || v === undefined || v === false) continue;
      if (k === "class") node.className = v;
      else if (k === "onClick") node.addEventListener("click", v);
      else if (k === "text") node.textContent = v;
      else node.setAttribute(k, v === true ? "" : String(v));
    }
  }
  for (const ch of children) {
    if (ch === null || ch === undefined || ch === false) continue;
    node.appendChild(typeof ch === "string" ? document.createTextNode(ch) : ch);
  }
  return node;
}

function safeHref(raw) {
  const s = String(raw || "").trim();
  if (/^(https?:\/\/|mailto:)/i.test(s)) return s;
  return null;
}

async function copyText(text, btn) {
  try {
    if (navigator.clipboard && window.isSecureContext) {
      await navigator.clipboard.writeText(text);
    } else {
      const ta = document.createElement("textarea");
      ta.value = text;
      ta.className = "sr-only";
      document.body.appendChild(ta);
      ta.select();
      document.execCommand("copy");
      ta.remove();
    }
    btn.classList.add("copied");
    btn.replaceChildren(icon("check"), el("span", { class: "copy-label", text: "已复制" }));
    setTimeout(() => {
      btn.classList.remove("copied");
      btn.replaceChildren(icon("copy"), el("span", { class: "copy-label", text: "复制" }));
    }, 1500);
  } catch (_) {
    btn.replaceChildren(el("span", { class: "copy-label", text: "请手动复制" }));
  }
}

function buildCodeBlock(lang, code) {
  const cleanCode = code.replace(/\n$/, "");
  const linesCount = cleanCode ? cleanCode.split("\n").length : 0;
  const collapsible = linesCount > COLLAPSE_THRESHOLD_LINES;

  const shell = el("div", { class: `codeblock-shell${collapsible ? " collapsed" : ""}` });
  const copyBtn = el(
    "button",
    { class: "code-act-btn", type: "button", title: "复制代码", onClick: () => copyText(cleanCode, copyBtn) },
    icon("copy"),
    el("span", { class: "copy-label", text: "复制" })
  );

  const actions = el("div", { class: "codeblock-actions" });
  if (collapsible) {
    const toggleBtn = el("button", {
      class: "code-act-btn",
      type: "button",
      text: `展开 (${linesCount} 行)`,
      onClick: () => {
        const nextCollapsed = !shell.classList.contains("collapsed");
        shell.classList.toggle("collapsed", nextCollapsed);
        toggleBtn.textContent = nextCollapsed ? `展开 (${linesCount} 行)` : "收起";
      },
    });
    actions.appendChild(toggleBtn);
  }
  actions.appendChild(copyBtn);

  shell.appendChild(
    el("div", { class: "codeblock-toolbar" },
      el("span", { class: "codeblock-lang", text: lang || "text" }),
      actions
    )
  );
  const codeEl = document.createElement("code");
  codeEl.appendChild(highlightToFragment(cleanCode, lang));
  shell.appendChild(el("pre", { class: "codeblock-pre" }, codeEl));
  return shell;
}

function appendInline(parent, text) {
  let i = 0;
  let buf = "";
  const flush = () => {
    if (buf) {
      parent.appendChild(document.createTextNode(buf));
      buf = "";
    }
  };

  while (i < text.length) {
    const ch = text[i];

    // Escape
    if (ch === "\\" && i + 1 < text.length && "\\`*_~[]()!#".includes(text[i + 1])) {
      buf += text[i + 1];
      i += 2;
      continue;
    }

    // Inline code
    if (ch === "`") {
      let tickLen = 1;
      while (text[i + tickLen] === "`") tickLen += 1;
      const delim = "`".repeat(tickLen);
      const close = text.indexOf(delim, i + tickLen);
      if (close !== -1) {
        flush();
        parent.appendChild(el("code", { class: "md-inline-code", text: text.slice(i + tickLen, close) }));
        i = close + tickLen;
        continue;
      }
    }

    // Link [label](url)
    if (ch === "[") {
      const mid = text.indexOf("](", i + 1);
      if (mid !== -1) {
        const end = text.indexOf(")", mid + 2);
        if (end !== -1) {
          const label = text.slice(i + 1, mid);
          const url = safeHref(text.slice(mid + 2, end));
          if (url) {
            flush();
            const a = el("a", { href: url, target: "_blank", rel: "noopener noreferrer" });
            appendInline(a, label);
            parent.appendChild(a);
            i = end + 1;
            continue;
          }
        }
      }
    }

    // Bold **...** or __...__
    if ((ch === "*" && text[i + 1] === "*") || (ch === "_" && text[i + 1] === "_")) {
      const marker = ch + ch;
      const close = text.indexOf(marker, i + 2);
      if (close !== -1 && close > i + 2) {
        flush();
        const node = document.createElement("strong");
        appendInline(node, text.slice(i + 2, close));
        parent.appendChild(node);
        i = close + 2;
        continue;
      }
    }

    // Strikethrough ~~...~~
    if (ch === "~" && text[i + 1] === "~") {
      const close = text.indexOf("~~", i + 2);
      if (close !== -1 && close > i + 2) {
        flush();
        const node = document.createElement("del");
        appendInline(node, text.slice(i + 2, close));
        parent.appendChild(node);
        i = close + 2;
        continue;
      }
    }

    // Italic *...*
    if (ch === "*" && text[i + 1] !== " " && text[i + 1] !== "*") {
      const close = text.indexOf("*", i + 1);
      if (close !== -1 && close > i + 1 && text[close - 1] !== " ") {
        flush();
        const node = document.createElement("em");
        appendInline(node, text.slice(i + 1, close));
        parent.appendChild(node);
        i = close + 1;
        continue;
      }
    }

    // Auto-link http(s)://...
    if (ch === "h" && (text.startsWith("https://", i) || text.startsWith("http://", i))) {
      const m = text.slice(i).match(/^https?:\/\/[^\s<>()]+/);
      if (m) {
        const cleanUrl = m[0].replace(/[.,;:!?)]+$/, "");
        flush();
        parent.appendChild(el("a", { href: cleanUrl, target: "_blank", rel: "noopener noreferrer", text: cleanUrl }));
        i += cleanUrl.length;
        continue;
      }
    }

    buf += ch;
    i += 1;
  }
  flush();
}

function splitTableRow(line) {
  let s = line.trim();
  if (s.startsWith("|")) s = s.slice(1);
  if (s.endsWith("|")) s = s.slice(0, -1);
  return s.split("|").map((c) => c.trim());
}

function isTableSep(line) {
  const s = line.trim();
  return /^\|?[\s:-]+\|[\s|:-]*$/.test(s) && s.includes("-");
}

function renderBlocks(container, text) {
  const lines = String(text || "").replace(/\r\n/g, "\n").split("\n");
  let i = 0;

  while (i < lines.length) {
    const line = lines[i];
    const trimmed = line.trim();

    if (!trimmed) { i += 1; continue; }

    // Fenced code block (tolerates unclosed fence during streaming)
    const fence = line.match(/^ {0,3}(`{3,}|~{3,})\s*([^\s`]*)/);
    if (fence) {
      const marker = fence[1];
      const lang = fence[2];
      const buf = [];
      i += 1;
      while (i < lines.length && !lines[i].match(new RegExp(`^ {0,3}${marker[0]}{${marker.length},}\\s*$`))) {
        buf.push(lines[i]);
        i += 1;
      }
      if (i < lines.length) i += 1;
      container.appendChild(buildCodeBlock(lang, buf.join("\n")));
      continue;
    }

    // Heading
    const hm = line.match(/^ {0,3}(#{1,6})\s+(.*)$/);
    if (hm) {
      const lvl = hm[1].length;
      const h = document.createElement(`h${lvl}`);
      appendInline(h, hm[2].replace(/\s+#+\s*$/, ""));
      container.appendChild(h);
      i += 1;
      continue;
    }

    // Horizontal rule
    if (/^ {0,3}([-*_])(?:\s*\1){2,}\s*$/.test(line)) {
      container.appendChild(document.createElement("hr"));
      i += 1;
      continue;
    }

    // GFM Table
    if (line.includes("|") && i + 1 < lines.length && isTableSep(lines[i + 1])) {
      const headers = splitTableRow(line);
      const tbody = document.createElement("tbody");
      const theadRow = document.createElement("tr");
      headers.forEach((h) => {
        const th = document.createElement("th");
        appendInline(th, h);
        theadRow.appendChild(th);
      });
      i += 2;
      while (i < lines.length && lines[i].trim() && lines[i].includes("|")) {
        const cells = splitTableRow(lines[i]);
        const tr = document.createElement("tr");
        headers.forEach((_, ci) => {
          const td = document.createElement("td");
          appendInline(td, cells[ci] ?? "");
          tr.appendChild(td);
        });
        tbody.appendChild(tr);
        i += 1;
      }
      container.appendChild(
        el("div", { class: "md-table-wrap" },
          el("table", null, el("thead", null, theadRow), tbody)
        )
      );
      continue;
    }

    // Blockquote
    if (/^ {0,3}>\s?/.test(line)) {
      const quoteLines = [];
      while (i < lines.length && /^ {0,3}>\s?/.test(lines[i])) {
        quoteLines.push(lines[i].replace(/^ {0,3}>\s?/, ""));
        i += 1;
      }
      const bq = document.createElement("blockquote");
      renderBlocks(bq, quoteLines.join("\n"));
      container.appendChild(bq);
      continue;
    }

    // Unordered / Task list
    if (/^ {0,3}[-*+]\s+/.test(line)) {
      const ul = document.createElement("ul");
      while (i < lines.length && /^ {0,3}[-*+]\s+/.test(lines[i])) {
        const raw = lines[i].replace(/^ {0,3}[-*+]\s+/, "");
        const tm = raw.match(/^\[( |x|X)\]\s+(.*)$/);
        if (tm) {
          const checked = tm[1] !== " ";
          const li = el("li", { class: "md-task" });
          const box = el("span", { class: `md-task-box${checked ? " checked" : ""}` });
          if (checked) box.appendChild(icon("check", "ico-sm"));
          const body = document.createElement("span");
          appendInline(body, tm[2]);
          li.appendChild(box);
          li.appendChild(body);
          ul.appendChild(li);
        } else {
          const li = document.createElement("li");
          appendInline(li, raw);
          ul.appendChild(li);
        }
        i += 1;
      }
      container.appendChild(ul);
      continue;
    }

    // Ordered list
    if (/^ {0,3}\d+[.)]\s+/.test(line)) {
      const ol = document.createElement("ol");
      const startMatch = line.match(/^ {0,3}(\d+)[.)]\s+/);
      if (startMatch && Number(startMatch[1]) !== 1) ol.setAttribute("start", startMatch[1]);
      while (i < lines.length && /^ {0,3}\d+[.)]\s+/.test(lines[i])) {
        const li = document.createElement("li");
        appendInline(li, lines[i].replace(/^ {0,3}\d+[.)]\s+/, ""));
        ol.appendChild(li);
        i += 1;
      }
      container.appendChild(ol);
      continue;
    }

    // Paragraph (join contiguous plain lines)
    const paraLines = [];
    while (
      i < lines.length &&
      lines[i].trim() &&
      !/^ {0,3}(`{3,}|~{3,}|#{1,6}\s+|>\s?|[-*+]\s+|\d+[.)]\s+)/.test(lines[i]) &&
      !(lines[i].includes("|") && i + 1 < lines.length && isTableSep(lines[i + 1]))
    ) {
      paraLines.push(lines[i]);
      i += 1;
    }
    const p = document.createElement("p");
    paraLines.forEach((pl, idx) => {
      appendInline(p, pl);
      if (idx < paraLines.length - 1) p.appendChild(document.createElement("br"));
    });
    container.appendChild(p);
  }
}

export function renderMarkdownInto(node, text) {
  node.replaceChildren();
  node.classList.add("md-body");
  renderBlocks(node, text);
  return node;
}
