// Workspace (breadcrumb files, numbered highlighted viewer/editor, search highlights, grouped Git diffs)
// and real VT/ANSI PTY terminal controller.

import { copyToClipboard, el } from "/mobile/chat_items.js";
import { highlightLines } from "/mobile/highlight.js";
import { icon, iconForFilename, langFromFilename } from "/mobile/icons.js";
import { createTerminalScreen } from "/mobile/terminal.js";

function bytesToBase64(bytes) {
  let bin = "";
  for (let i = 0; i < bytes.length; i += 1) bin += String.fromCharCode(bytes[i]);
  return btoa(bin);
}

function base64ToBytes(b64) {
  const bin = atob(b64);
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i += 1) out[i] = bin.charCodeAt(i);
  return out;
}

function fmtSize(bytes) {
  const n = Number(bytes);
  if (!Number.isFinite(n) || n < 0) return "";
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`;
  return `${(n / (1024 * 1024)).toFixed(1)} MB`;
}

function highlightMatchNode(text, query) {
  const s = String(text || "");
  const q = String(query || "").trim();
  const frag = document.createDocumentFragment();
  if (!q) { frag.appendChild(document.createTextNode(s)); return frag; }
  const lowS = s.toLowerCase();
  const lowQ = q.toLowerCase();
  let pos = 0;
  while (pos < s.length) {
    const idx = lowS.indexOf(lowQ, pos);
    if (idx === -1) { frag.appendChild(document.createTextNode(s.slice(pos))); break; }
    if (idx > pos) frag.appendChild(document.createTextNode(s.slice(pos, idx)));
    frag.appendChild(el("mark", { class: "search-mark", text: s.slice(idx, idx + q.length) }));
    pos = idx + q.length;
  }
  return frag;
}

function splitDiffByFile(rawDiff) {
  const text = String(rawDiff || "").replace(/\r\n/g, "\n");
  if (!text.trim()) return [];
  const chunks = [];
  let cur = null;
  for (const line of text.split("\n")) {
    if (line.startsWith("diff --git ")) {
      if (cur) chunks.push(cur);
      const m = line.match(/\s+b\/(.+)$/);
      cur = { file: m ? m[1] : line.slice(11), lines: [line], add: 0, del: 0 };
    } else {
      if (!cur) cur = { file: "工作区变更", lines: [], add: 0, del: 0 };
      cur.lines.push(line);
      if (line.startsWith("+") && !line.startsWith("+++")) cur.add += 1;
      else if (line.startsWith("-") && !line.startsWith("---")) cur.del += 1;
    }
  }
  if (cur) chunks.push(cur);
  return chunks;
}

export function createWorkspaceAndTerminal(ctx) {
  let curRel = "";
  let editingFile = null;
  let originalContent = "";
  let ptyWs = null;
  let termFontPx = 12.5;
  let termRaf = null;
  const termScreen = createTerminalScreen(800);
  let utf8Dec = new TextDecoder("utf-8", { fatal: false });
  const utf8Enc = new TextEncoder();
  let lastWs = "";
  let dirLoadSeq = 0;

  function resetUtf8Dec() {
    utf8Dec = new TextDecoder("utf-8", { fatal: false });
  }

  const $ = (id) => document.getElementById(id);

  function setTermFont(pxVal) {
    termFontPx = Math.max(10, Math.min(18, pxVal));
    document.documentElement.style.setProperty("--term-fs", `${termFontPx}px`);
    sendPtyResize();
  }

  function measureTermSize() {
    const out = $("pty-output");
    const probe = el("span", { class: "term-probe", text: "MMMMMMMMMM" });
    document.body.appendChild(probe);
    const charW = Math.max(5.5, probe.getBoundingClientRect().width / 10);
    probe.remove();
    const usableW = Math.max(240, (out.clientWidth || window.innerWidth) - 24);
    const lineH = Math.max(14, termFontPx * 1.48);
    const cols = Math.max(36, Math.floor(usableW / charW));
    const rows = Math.max(12, Math.floor((out.clientHeight || 420) / lineH));
    return { cols, rows };
  }

  function sendPtyResize() {
    if (!ptyWs || ptyWs.readyState !== WebSocket.OPEN) return;
    const { cols, rows } = measureTermSize();
    ptyWs.send(JSON.stringify({ type: "resize", cols, rows }));
    $("pty-status").textContent = `已连接 · ${cols}×${rows}`;
  }

  function setSubtab(name) {
    document.querySelectorAll(".subtab").forEach((b) => {
      b.classList.toggle("active", b.dataset.subtab === name);
    });
    document.querySelectorAll(".subview").forEach((s) => {
      s.classList.toggle("active", s.id === `subview-${name}`);
    });
    if (name === "files") loadDir(curRel);
    else if (name === "git") loadGit();
  }

  function renderBreadcrumbs() {
    const bar = $("fs-breadcrumbs");
    const ws = ctx.getWorkspace();
    const rootName = ws ? (ws.split(/[\\/]/).filter(Boolean).pop() || ws) : "工作区";
    const parts = curRel ? curRel.replace(/\\/g, "/").split("/").filter(Boolean) : [];
    const nodes = [
      el("button", {
        class: `crumb${!parts.length ? " current" : ""}`,
        type: "button",
        text: rootName,
        onClick: () => loadDir(""),
      }),
    ];
    let acc = "";
    parts.forEach((seg, idx) => {
      acc = acc ? `${acc}/${seg}` : seg;
      const target = acc;
      nodes.push(icon("chevronRight", "ico-sm"));
      nodes.push(
        el("button", {
          class: `crumb${idx === parts.length - 1 ? " current" : ""}`,
          type: "button",
          text: seg,
          onClick: () => loadDir(target),
        })
      );
    });
    bar.replaceChildren(...nodes);
  }

  function refreshWorkspaceView() {
    const ws = ctx.getWorkspace();
    if (ws !== lastWs) {
      // 切换工作区时重置相对路径，防止沿用旧工作区目录导致越界或错误刷新。
      curRel = "";
      editingFile = null;
      lastWs = ws || "";
    }
    $("ws-label").textContent = ws ? ws.split(/[\\/]/).filter(Boolean).pop() || ws : "未选择工作区";
    $("ws-label").title = ws || "";
    const writable = ctx.canWrite();
    $("git-commit-box").classList.toggle("hidden", !writable || !ws);
    $("pty-readonly-banner").classList.toggle("hidden", ctx.canWrite() && ctx.canShare());
    if (!ws) {
      $("fs-list").replaceChildren(
        el("div", { class: "empty-state" }, icon("workspace"), el("span", { text: "请先选择一个共享工作区" }))
      );
      return;
    }
    const active = document.querySelector(".subtab.active")?.dataset.subtab || "files";
    if (active === "files") loadDir(curRel);
    else if (active === "git") loadGit();
  }

  async function loadDir(relPath) {
    const ws = ctx.getWorkspace();
    if (!ws) return;
    const reqSeq = ++dirLoadSeq;
    const reqWs = ws;
    curRel = relPath || "";
    renderBreadcrumbs();
    try {
      const data = await ctx.apiPost("/v1/fs/list", { workspace: reqWs, path: curRel || null, max_depth: 1 });
      // 丢弃过期或已切换工作区的目录响应，防止 DOM 被旧结果覆盖。
      if (reqSeq !== dirLoadSeq || ctx.getWorkspace() !== reqWs) return;
      const items = Array.isArray(data) ? data : (data.entries || data.items || []);
      if (!items.length) {
        $("fs-list").replaceChildren(el("div", { class: "empty-state" }, icon("folderOpen"), el("span", { text: "目录为空" })));
        return;
      }
      items.sort((a, b) => {
        const ad = Boolean(a.is_dir || a.isDir || a.kind === "dir");
        const bd = Boolean(b.is_dir || b.isDir || b.kind === "dir");
        if (ad !== bd) return ad ? -1 : 1;
        return String(a.path || a.name).localeCompare(String(b.path || b.name));
      });
      const nodes = items.map((item) => {
        const isDir = Boolean(item.is_dir || item.isDir || item.kind === "dir");
        const p = item.path || item.name || "";
        const label = p.split(/[\\/]/).pop() || p;
        const rowIcon = isDir ? icon("workspace", "ico-dir") : icon(iconForFilename(p), "ico-file");
        return el(
          "button",
          {
            class: `fs-row${editingFile === p ? " active" : ""}`,
            type: "button",
            onClick: () => (isDir ? loadDir(p) : openFile(p)),
          },
          el("span", { class: "fs-row-left" }, rowIcon, el("span", { class: "fs-row-name", text: label })),
          isDir ? icon("chevronRight", "ico-sm ico-file") : el("span", { class: "fs-row-meta", text: fmtSize(item.size) })
        );
      });
      $("fs-list").replaceChildren(...nodes);
    } catch (e) {
      if (reqSeq !== dirLoadSeq || ctx.getWorkspace() !== reqWs) return;
      ctx.toast(`读取目录失败：${e.message}`, "err");
    }
  }

  function renderNumberedCode(content, path) {
    const box = $("file-viewer-code");
    const lang = langFromFilename(path);
    const frags = highlightLines(content, lang);
    const wrap = el("div", { class: "code-numbered" });
    const limit = Math.min(frags.length, 3000);
    for (let i = 0; i < limit; i += 1) {
      const txt = el("span", { class: "code-txt" });
      txt.appendChild(frags[i]);
      wrap.appendChild(el("div", { class: "code-ln-row" }, el("span", { class: "code-ln", text: String(i + 1) }), txt));
    }
    if (frags.length > limit) {
      wrap.appendChild(el("div", { class: "code-ln-row" }, el("span", { class: "code-ln", text: "…" }), el("span", { class: "code-txt", text: `仅预览前 ${limit} 行` })));
    }
    box.replaceChildren(wrap);
  }

  function closeFileViewer() {
    $("file-viewer").classList.add("hidden");
    $("file-viewer-placeholder").classList.remove("hidden");
  }

  async function openFile(relPath) {
    const ws = ctx.getWorkspace();
    if (!ws) return;
    try {
      const data = await ctx.apiPost("/v1/fs/read", { workspace: ws, path: relPath });
      const content = typeof data === "string" ? data : (data.content ?? "");
      editingFile = relPath;
      originalContent = content;

      $("file-viewer-path").textContent = relPath;
      if (data?.binary) {
        $("file-viewer-code").replaceChildren(
          el("div", { class: "empty-state" }, icon("file"), el("span", { text: `二进制文件（${fmtSize(data.size)}），暂不支持在线编辑` }))
        );
      } else {
        renderNumberedCode(content, relPath);
      }
      $("file-viewer-code").classList.remove("hidden");
      $("file-viewer-edit").classList.add("hidden");
      $("file-viewer-edit").value = content;
      const canEditHere = ctx.canWrite() && !data?.binary && !data?.truncated;
      $("btn-file-edit").classList.toggle("hidden", !canEditHere);
      $("btn-file-save").classList.add("hidden");
      $("btn-file-cancel").classList.add("hidden");
      if (data?.truncated) ctx.toast("文件已截断，仅支持只读预览");

      $("file-viewer-placeholder").classList.add("hidden");
      $("file-viewer").classList.remove("hidden");
    } catch (e) {
      ctx.toast(`读取文件失败：${e.message}`, "err");
    }
  }

  async function saveFile() {
    const ws = ctx.getWorkspace();
    if (!ws || !editingFile) return;
    try {
      const next = $("file-viewer-edit").value;
      await ctx.apiPost("/v1/fs/write", { workspace: ws, path: editingFile, content: next });
      originalContent = next;
      renderNumberedCode(next, editingFile);
      $("file-viewer-code").classList.remove("hidden");
      $("file-viewer-edit").classList.add("hidden");
      $("btn-file-save").classList.add("hidden");
      $("btn-file-cancel").classList.add("hidden");
      $("btn-file-edit").classList.toggle("hidden", !ctx.canWrite());
      ctx.toast("已保存文件", "ok");
    } catch (e) {
      ctx.toast(`保存失败：${e.message}`, "err");
    }
  }

  async function runSearch(query) {
    const ws = ctx.getWorkspace();
    const q = query.trim();
    if (!ws || !q) return;
    try {
      const data = await ctx.apiPost("/v1/search", { workspace: ws, query: q, max_results: 60 });
      const hits = Array.isArray(data) ? data : (data.matches || data.results || []);
      $("search-count").textContent = hits.length ? `共 ${hits.length} 处匹配` : "";
      if (!hits.length) {
        $("search-results").replaceChildren(el("div", { class: "empty-state" }, icon("search"), el("span", { text: "没有找到匹配结果" })));
        return;
      }
      const nodes = hits.map((h) => {
        const p = h.path || h.file || "";
        const line = h.line ?? h.line_number ?? "";
        const preview = h.snippet || h.preview || h.text || "";
        const prevNode = el("div", { class: "mono-sm truncate" });
        prevNode.appendChild(highlightMatchNode(preview, q));
        return el(
          "button",
          {
            class: "search-hit",
            type: "button",
            onClick: () => { setSubtab("files"); openFile(p); },
          },
          el("div", { class: "row-gap" }, icon(iconForFilename(p), "ico-sm ico-file"), el("span", { class: "session-title mono", text: line ? `${p}:${line}` : p })),
          preview ? prevNode : null
        );
      });
      $("search-results").replaceChildren(...nodes);
    } catch (e) {
      ctx.toast(`搜索失败：${e.message}`, "err");
    }
  }

  function renderDiffCards(rawDiff) {
    const box = $("git-diff-list");
    const files = splitDiffByFile(rawDiff);
    if (!files.length) {
      box.replaceChildren(el("div", { class: "empty-state" }, icon("gitBranch"), el("span", { text: "工作区无未提交变更" })));
      return;
    }
    const nodes = files.map((fileObj, idx) => {
      const scroll = el("div", { class: "diff-scroll" });
      let oldLn = 0;
      let newLn = 0;
      for (const line of fileObj.lines.slice(0, 600)) {
        if (line.startsWith("@@")) {
          const hm = line.match(/@@ -(\d+)(?:,\d+)? \+(\d+)/);
          if (hm) { oldLn = Number(hm[1]); newLn = Number(hm[2]); }
          scroll.appendChild(el("div", { class: "diff-line diff-hunk" }, el("span", { class: "diff-ln", text: "" }), el("span", { class: "diff-txt", text: line })));
        } else if (line.startsWith("+") && !line.startsWith("+++")) {
          scroll.appendChild(el("div", { class: "diff-line diff-add" }, el("span", { class: "diff-ln", text: String(newLn || "") }), el("span", { class: "diff-sig", text: "+" }), el("span", { class: "diff-txt", text: line.slice(1) })));
          newLn += 1;
        } else if (line.startsWith("-") && !line.startsWith("---")) {
          scroll.appendChild(el("div", { class: "diff-line diff-del" }, el("span", { class: "diff-ln", text: String(oldLn || "") }), el("span", { class: "diff-sig", text: "-" }), el("span", { class: "diff-txt", text: line.slice(1) })));
          oldLn += 1;
        } else if (
          line.startsWith("diff --git") ||
          line.startsWith("index ") ||
          line.startsWith("new file mode ") ||
          line.startsWith("deleted file mode ") ||
          line.startsWith("similarity index ") ||
          line.startsWith("rename from ") ||
          line.startsWith("rename to ") ||
          line.startsWith("---") ||
          line.startsWith("+++")
        ) {
          continue;
        } else {
          scroll.appendChild(el("div", { class: "diff-line" }, el("span", { class: "diff-ln", text: String(newLn || oldLn || "") }), el("span", { class: "diff-sig", text: " " }), el("span", { class: "diff-txt", text: line.startsWith(" ") ? line.slice(1) : line })));
          if (oldLn) oldLn += 1;
          if (newLn) newLn += 1;
        }
      }
      const totalLines = (fileObj.add || 0) + (fileObj.del || 0);
      let ratioBar = null;
      if (totalLines > 0) {
        const ns = "http://www.w3.org/2000/svg";
        const svg = document.createElementNS(ns, "svg");
        svg.setAttribute("class", "diff-ratio-bar");
        svg.setAttribute("viewBox", "0 0 38 4");
        svg.setAttribute("preserveAspectRatio", "none");
        svg.setAttribute("aria-hidden", "true");
        const addW = Math.round(((fileObj.add || 0) / totalLines) * 38);
        if (addW > 0) {
          const r1 = document.createElementNS(ns, "rect");
          r1.setAttribute("class", "diff-ratio-add-svg");
          r1.setAttribute("x", "0");
          r1.setAttribute("y", "0");
          r1.setAttribute("width", String(addW));
          r1.setAttribute("height", "4");
          svg.appendChild(r1);
        }
        if (38 - addW > 0) {
          const r2 = document.createElementNS(ns, "rect");
          r2.setAttribute("class", "diff-ratio-del-svg");
          r2.setAttribute("x", String(addW));
          r2.setAttribute("y", "0");
          r2.setAttribute("width", String(38 - addW));
          r2.setAttribute("height", "4");
          svg.appendChild(r2);
        }
        ratioBar = svg;
      }
      return el(
        "details",
        { class: "diff-card", open: idx < 3 },
        el("summary", null,
          el("span", { class: "truncate", text: fileObj.file }),
          el("span", { class: "row-gap" },
            ratioBar,
            fileObj.add ? el("span", { class: "stat-add", text: `+${fileObj.add}` }) : null,
            fileObj.del ? el("span", { class: "stat-del", text: `-${fileObj.del}` }) : null,
            icon("chevronDown", "ico-sm")
          )
        ),
        scroll
      );
    });
    box.replaceChildren(...nodes);
  }

  async function loadGit() {
    const ws = ctx.getWorkspace();
    if (!ws) return;
    $("git-commit-box").classList.toggle("hidden", !ctx.canWrite());
    try {
      const [status, diff] = await Promise.all([
        ctx.apiPost("/v1/git/status", { workspace: ws }),
        ctx.apiPost("/v1/git/working-diff", { workspace: ws }),
      ]);
      $("git-branch").textContent = status.branch || "HEAD";
      const entries = status.entries || status.files || [];
      const listBox = $("git-status-list");
      if (!entries.length) {
        listBox.replaceChildren(el("div", { class: "empty-state" }, icon("check"), el("span", { text: "工作区干净，没有未提交修改" })));
      } else {
        const writable = ctx.canWrite();
        const staged = entries.filter((e) => e.staged);
        const unstaged = entries.filter((e) => !e.staged);
        const renderGroup = (title, arr) => {
          if (!arr.length) return null;
          return el(
            "div",
            null,
            el("div", { class: "section-head" }, el("span", { class: "section-label", text: `${title} (${arr.length})` })),
            el("div", { class: "session-list" },
              ...arr.map((f) => {
                const p = f.path || "";
                const codeRaw = (String(f.status || "M").trim()[0] || "M").toUpperCase();
                const codeCls = "MADRU".includes(codeRaw) ? `git-code-${codeRaw}` : "git-code-M";
                return el(
                  "div",
                  { class: "git-file-card" },
                  el("div", { class: "git-file-head" },
                    el("div", { class: "row-gap" },
                      el("span", { class: `git-code-badge ${codeCls}`, text: codeRaw === "?" ? "U" : codeRaw }),
                      el("span", { class: "mono-sm truncate", text: p })
                    ),
                    el("div", { class: "row-gap" },
                      f.added ? el("span", { class: "stat-add", text: `+${f.added}` }) : null,
                      f.removed ? el("span", { class: "stat-del", text: `-${f.removed}` }) : null,
                      writable
                        ? el("button", {
                            class: "btn btn-sm",
                            type: "button",
                            text: f.staged ? "取消暂存" : "暂存",
                            onClick: async () => {
                              try {
                                await ctx.apiPost(f.staged ? "/v1/git/unstage" : "/v1/git/stage", { workspace: ws, paths: [p] });
                                loadGit();
                              } catch (err) { ctx.toast(err.message, "err"); }
                            },
                          })
                        : null
                    )
                  )
                );
              })
            )
          );
        };
        listBox.replaceChildren(...[renderGroup("已暂存", staged), renderGroup("未暂存", unstaged)].filter(Boolean));
      }
      renderDiffCards(typeof diff === "string" ? diff : (diff.diff || diff.output || ""));
    } catch (e) {
      ctx.toast(`读取 Git 失败：${e.message}`, "err");
    }
  }

  async function commitGit() {
    const ws = ctx.getWorkspace();
    const msg = $("git-commit-msg").value.trim();
    if (!ws || !msg) return;
    try {
      await ctx.apiPost("/v1/git/commit", { workspace: ws, message: msg });
      $("git-commit-msg").value = "";
      ctx.toast("Git 提交完成", "ok");
      loadGit();
    } catch (e) {
      ctx.toast(`提交失败：${e.message}`, "err");
    }
  }

  function scheduleTermRender() {
    if (termRaf) return;
    termRaf = requestAnimationFrame(() => {
      termRaf = null;
      const out = $("pty-output");
      termScreen.renderInto(out);
      out.scrollTop = out.scrollHeight;
    });
  }

  function sendPtyInput(text) {
    if (!ptyWs || ptyWs.readyState !== WebSocket.OPEN) return;
    ptyWs.send(JSON.stringify({ type: "input", data_b64: bytesToBase64(utf8Enc.encode(text)) }));
  }

  function closePty() {
    if (ptyWs) {
      try { ptyWs.close(); } catch (_) {}
      ptyWs = null;
    }
    resetUtf8Dec();
    $("pty-status").textContent = "已断开";
    $("pty-status").className = "badge";
    $("btn-pty-connect").classList.remove("hidden");
    $("btn-pty-close").classList.add("hidden");
  }

  function connectPty() {
    const ws = ctx.getWorkspace();
    if (!ws) { ctx.toast("请先选择工作区"); return; }
    if (!ctx.canWrite() || !ctx.canShare()) { ctx.toast("当前桌面端未开启远程终端写入权限", "err"); return; }
    closePty();
    resetUtf8Dec();
    termScreen.clear();
    $("pty-output").replaceChildren();
    const proto = location.protocol === "https:" ? "wss:" : "ws:";
    const { cols, rows } = measureTermSize();
    const sock = new WebSocket(`${proto}//${location.host}/v1/ws/pty?workspace=${encodeURIComponent(ws)}&cols=${cols}&rows=${rows}`);
    ptyWs = sock;
    $("pty-status").textContent = "连接中…";
    $("pty-status").className = "badge badge-warn";
    sock.onopen = () => {
      $("pty-status").textContent = `已连接 · ${cols}×${rows}`;
      $("pty-status").className = "badge badge-ok";
      $("btn-pty-connect").classList.add("hidden");
      $("btn-pty-close").classList.remove("hidden");
    };
    sock.onmessage = (ev) => {
      try {
        const frame = JSON.parse(ev.data);
        if (frame.type === "output" && frame.data_b64) {
          // 流式 UTF-8 解码，避免跨 WS 帧切分多字节字符时出现乱码替换符。
          termScreen.push(utf8Dec.decode(base64ToBytes(frame.data_b64), { stream: true }));
          scheduleTermRender();
        } else if (frame.type === "error") {
          termScreen.push(`\r\n\x1b[31m[错误] ${frame.msg || "pty error"}\x1b[0m\r\n`);
          scheduleTermRender();
        } else if (frame.type === "exit") {
          termScreen.push(`\r\n\x1b[33m[进程已退出 code=${frame.code ?? 0}]\x1b[0m\r\n`);
          scheduleTermRender();
          closePty();
        }
      } catch (_) {}
    };
    sock.onclose = () => { if (ptyWs === sock) closePty(); };
    sock.onerror = () => ctx.toast("终端连接失败", "err");
  }

  function bindEvents() {
    document.querySelectorAll(".subtab").forEach((b) => {
      b.addEventListener("click", () => setSubtab(b.dataset.subtab));
    });
    $("btn-fs-up").addEventListener("click", () => {
      if (!curRel) return;
      const parts = curRel.replace(/\\/g, "/").split("/").filter(Boolean);
      parts.pop();
      loadDir(parts.join("/"));
    });
    $("btn-fs-reload").addEventListener("click", () => loadDir(curRel));
    $("btn-file-close").addEventListener("click", closeFileViewer);
    $("btn-file-copy").addEventListener("click", () => copyToClipboard(originalContent, ctx.toast));
    $("btn-file-edit").addEventListener("click", () => {
      $("file-viewer-code").classList.add("hidden");
      $("file-viewer-edit").value = originalContent;
      $("file-viewer-edit").classList.remove("hidden");
      $("btn-file-edit").classList.add("hidden");
      $("btn-file-save").classList.remove("hidden");
      $("btn-file-cancel").classList.remove("hidden");
    });
    $("btn-file-cancel").addEventListener("click", () => {
      $("file-viewer-edit").classList.add("hidden");
      $("file-viewer-code").classList.remove("hidden");
      $("btn-file-save").classList.add("hidden");
      $("btn-file-cancel").classList.add("hidden");
      $("btn-file-edit").classList.toggle("hidden", !ctx.canWrite());
    });
    $("btn-file-save").addEventListener("click", saveFile);
    $("search-form").addEventListener("submit", (e) => { e.preventDefault(); runSearch($("search-input").value); });
    $("btn-git-refresh").addEventListener("click", loadGit);
    $("btn-git-commit").addEventListener("click", commitGit);
    $("btn-pty-connect").addEventListener("click", connectPty);
    $("btn-pty-close").addEventListener("click", closePty);
    $("btn-pty-clear").addEventListener("click", () => { resetUtf8Dec(); termScreen.clear(); $("pty-output").replaceChildren(); });
    $("btn-pty-copy").addEventListener("click", () => copyToClipboard(termScreen.getPlainText(), ctx.toast));
    $("btn-pty-zoom-in").addEventListener("click", () => setTermFont(termFontPx + 1));
    $("btn-pty-zoom-out").addEventListener("click", () => setTermFont(termFontPx - 1));
    window.addEventListener("resize", sendPtyResize);
    $("pty-form").addEventListener("submit", (e) => {
      e.preventDefault();
      const input = $("pty-input");
      sendPtyInput(`${input.value}\r`);
      input.value = "";
    });
    document.querySelectorAll(".key-btn[data-key]").forEach((btn) => {
      btn.addEventListener("click", () => {
        const raw = btn.dataset.key
          .replace("\\u0003", "\u0003")
          .replace("\\u0004", "\u0004")
          .replace("\\u001b[A", "\u001b[A")
          .replace("\\u001b[B", "\u001b[B")
          .replace("\\u001b[C", "\u001b[C")
          .replace("\\u001b[D", "\u001b[D")
          .replace("\\u001b", "\u001b")
          .replace("\\t", "\t");
        sendPtyInput(raw);
      });
    });
  }

  bindEvents();
  return { refreshWorkspaceView, closePty };
}
