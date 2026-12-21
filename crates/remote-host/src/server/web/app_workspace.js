// 工作区（文件浏览/编辑、搜索、Git 状态/Diff/暂存/提交）与远程 PTY 终端模块。
// 所有动态文本均通过 textContent 渲染，避免任何 XSS 风险。

export function el(tag, attrs, ...children) {
  const node = document.createElement(tag);
  if (attrs) {
    for (const [k, v] of Object.entries(attrs)) {
      if (v === null || v === undefined || v === false) continue;
      if (k === "class") node.className = v;
      else if (k === "onClick") node.addEventListener("click", v);
      else if (k === "onChange") node.addEventListener("change", v);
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

function createTermBuffer(maxLines = 600) {
  let lines = [""];
  let row = 0;
  let col = 0;
  let escBuf = "";

  function ensureRow(r) {
    while (lines.length <= r) lines.push("");
    if (lines.length > maxLines) {
      const drop = lines.length - maxLines;
      lines = lines.slice(drop);
      row = Math.max(0, row - drop);
    }
  }

  function writeChar(ch) {
    ensureRow(row);
    const cur = lines[row];
    if (col < cur.length) {
      lines[row] = cur.slice(0, col) + ch + cur.slice(col + 1);
    } else if (col > cur.length) {
      lines[row] = cur + " ".repeat(col - cur.length) + ch;
    } else {
      lines[row] = cur + ch;
    }
    col += 1;
  }

  function handleCsi(seq) {
    const cmd = seq[seq.length - 1];
    const param = seq.slice(0, -1);
    if (cmd === "K") {
      ensureRow(row);
      if (param === "2") lines[row] = "";
      else if (param === "1") lines[row] = " ".repeat(col) + lines[row].slice(col);
      else lines[row] = lines[row].slice(0, col);
    } else if (cmd === "J" && (param === "2" || param === "3")) {
      lines = [""];
      row = 0;
      col = 0;
    } else if (cmd === "G") {
      const target = Math.max(1, parseInt(param || "1", 10) || 1);
      col = target - 1;
    }
  }

  return {
    clear() { lines = [""]; row = 0; col = 0; escBuf = ""; },
    push(chunk) {
      const s = escBuf + chunk;
      escBuf = "";
      let i = 0;
      while (i < s.length) {
        const ch = s[i];
        if (ch === "\x1b") {
          const next = s[i + 1];
          if (next === undefined) { escBuf = "\x1b"; break; }
          if (next === "[") {
            let j = i + 2;
            while (j < s.length && !/[A-Za-z]/.test(s[j])) j += 1;
            if (j >= s.length) { escBuf = s.slice(i); break; }
            handleCsi(s.slice(i + 2, j + 1));
            i = j + 1;
            continue;
          }
          if (next === "]") {
            const end = s.indexOf("\x07", i + 2);
            if (end === -1) { escBuf = s.slice(i); break; }
            i = end + 1;
            continue;
          }
          i += 2;
          continue;
        }
        if (ch === "\r") col = 0;
        else if (ch === "\n") { row += 1; col = 0; ensureRow(row); }
        else if (ch === "\b") col = Math.max(0, col - 1);
        else if (ch === "\t") { const next = (Math.floor(col / 4) + 1) * 4; while (col < next) writeChar(" "); }
        else if (ch >= " ") writeChar(ch);
        i += 1;
      }
      return lines.map((l) => l.trimEnd()).join("\n");
    },
  };
}

export function createWorkspaceAndTerminal(ctx) {
  let curRel = "";
  let editingFile = null;
  let originalContent = "";
  let ptyWs = null;
  const termBuf = createTermBuffer(600);
  const utf8Dec = new TextDecoder("utf-8", { fatal: false });
  const utf8Enc = new TextEncoder();

  const $ = (id) => document.getElementById(id);

  function measureTermSize() {
    const out = $("pty-output");
    const probe = document.createElement("span");
    probe.textContent = "MMMMMMMMMM";
    probe.style.position = "absolute";
    probe.style.visibility = "hidden";
    probe.style.fontFamily = "ui-monospace, SFMono-Regular, Menlo, Consolas, monospace";
    probe.style.fontSize = "12px";
    document.body.appendChild(probe);
    const charW = Math.max(6, probe.getBoundingClientRect().width / 10);
    probe.remove();
    const usableW = Math.max(240, (out.clientWidth || window.innerWidth) - 24);
    const cols = Math.max(36, Math.floor(usableW / charW));
    const rows = Math.max(12, Math.floor((out.clientHeight || 420) / 18));
    return { cols, rows };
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

  function refreshWorkspaceView() {
    const ws = ctx.getWorkspace();
    $("ws-label").textContent = ws ? `工作区：${ws}` : "请先在「会话」页选择一个共享工作区";
    const writable = ctx.canWrite();
    $("git-commit-box").classList.toggle("hidden", !writable || !ws);
    $("pty-readonly-banner").classList.toggle("hidden", ctx.canWrite() && ctx.canShare());
    if (!ws) {
      $("fs-list").replaceChildren(el("div", { class: "empty-hint", text: "未选择工作区" }));
      return;
    }
    const active = document.querySelector(".subtab.active")?.dataset.subtab || "files";
    if (active === "files") loadDir(curRel);
    else if (active === "git") loadGit();
  }

  async function loadDir(relPath) {
    const ws = ctx.getWorkspace();
    if (!ws) return;
    curRel = relPath || "";
    $("fs-cur-path").textContent = curRel || ".";
    try {
      const data = await ctx.apiPost("/v1/fs/list", {
        workspace: ws,
        path: curRel || null,
        max_depth: 1,
      });
      const items = Array.isArray(data) ? data : (data.entries || data.items || []);
      if (!items.length) {
        $("fs-list").replaceChildren(el("div", { class: "empty-hint", text: "目录为空" }));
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
        return el(
          "div",
          {
            class: "card clickable",
            onClick: () => (isDir ? loadDir(p) : openFile(p)),
          },
          el("div", { class: "card-title", text: `${isDir ? "📁 " : "📄 "}${label}` }),
          item.size !== undefined ? el("div", { class: "card-sub", text: `${item.size} B` }) : null
        );
      });
      $("fs-list").replaceChildren(...nodes);
    } catch (e) {
      ctx.toast(`读取目录失败：${e.message}`);
    }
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
      $("file-viewer-pre").textContent = data?.binary
        ? `[二进制文件，大小 ${data.size} B，暂不支持在线文本编辑]`
        : content;
      $("file-viewer-pre").classList.remove("hidden");
      $("file-viewer-edit").classList.add("hidden");
      $("file-viewer-edit").value = content;
      const canEditHere = ctx.canWrite() && !data?.binary && !data?.truncated;
      $("btn-file-edit").classList.toggle("hidden", !canEditHere);
      if (data?.truncated) ctx.toast("文件已截断，仅支持只读预览");
      $("btn-file-save").classList.add("hidden");
      $("file-viewer").classList.remove("hidden");
    } catch (e) {
      ctx.toast(`读取文件失败：${e.message}`);
    }
  }

  async function saveFile() {
    const ws = ctx.getWorkspace();
    if (!ws || !editingFile) return;
    try {
      const next = $("file-viewer-edit").value;
      await ctx.apiPost("/v1/fs/write", { workspace: ws, path: editingFile, content: next });
      originalContent = next;
      $("file-viewer-pre").textContent = next;
      $("file-viewer-pre").classList.remove("hidden");
      $("file-viewer-edit").classList.add("hidden");
      $("btn-file-save").classList.add("hidden");
      $("btn-file-edit").classList.toggle("hidden", !ctx.canWrite());
      ctx.toast("已保存文件");
    } catch (e) {
      ctx.toast(`保存失败：${e.message}`);
    }
  }

  async function runSearch(query) {
    const ws = ctx.getWorkspace();
    if (!ws || !query.trim()) return;
    try {
      const data = await ctx.apiPost("/v1/search", {
        workspace: ws,
        query: query.trim(),
        max_results: 40,
      });
      const hits = Array.isArray(data) ? data : (data.matches || data.results || []);
      if (!hits.length) {
        $("search-results").replaceChildren(el("div", { class: "empty-hint", text: "无匹配结果" }));
        return;
      }
      const nodes = hits.map((h) => {
        const p = h.path || h.file || "";
        const line = h.line ?? h.line_number ?? "";
        const preview = h.snippet || h.preview || h.text || "";
        return el(
          "div",
          {
            class: "card clickable",
            onClick: () => {
              setSubtab("files");
              openFile(p);
            },
          },
          el("div", { class: "card-title", text: line ? `${p}:${line}` : p }),
          preview ? el("div", { class: "card-sub", text: String(preview) }) : null
        );
      });
      $("search-results").replaceChildren(...nodes);
    } catch (e) {
      ctx.toast(`搜索失败：${e.message}`);
    }
  }

  function renderDiff(diffText) {
    const box = $("git-diff-box");
    const lines = String(diffText || "").split("\n");
    if (!diffText || !lines.length) {
      box.textContent = "（工作区无未提交变更）";
      return;
    }
    const frag = document.createDocumentFragment();
    for (const line of lines.slice(0, 1200)) {
      let cls = "";
      if (line.startsWith("+") && !line.startsWith("+++")) cls = "diff-add";
      else if (line.startsWith("-") && !line.startsWith("---")) cls = "diff-del";
      else if (line.startsWith("@@") || line.startsWith("diff --git")) cls = "diff-hunk";
      frag.appendChild(el("span", { class: cls, text: `${line}\n` }));
    }
    box.replaceChildren(frag);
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
      if (!entries.length) {
        $("git-status-list").replaceChildren(el("div", { class: "empty-hint", text: "工作区干净" }));
      } else {
        const writable = ctx.canWrite();
        const nodes = entries.map((f) => {
          const p = f.path || "";
          const staged = Boolean(f.staged);
          const stat = `${f.status || "M"} ${f.added ? `+${f.added}` : ""} ${f.removed ? `-${f.removed}` : ""}`.trim();
          return el(
            "div",
            { class: "card" },
            el(
              "div",
              { class: "card-title-row" },
              el("span", { class: "mono-sm truncate", text: p }),
              el(
                "div",
                { class: "row-gap" },
                el("span", { class: `badge ${staged ? "badge-ok" : "badge-warn"}`, text: stat }),
                writable
                  ? el("button", {
                      class: "pill-btn",
                      type: "button",
                      text: staged ? "取消暂存" : "暂存",
                      onClick: async () => {
                        try {
                          await ctx.apiPost(staged ? "/v1/git/unstage" : "/v1/git/stage", {
                            workspace: ws,
                            paths: [p],
                          });
                          loadGit();
                        } catch (err) {
                          ctx.toast(err.message);
                        }
                      },
                    })
                  : null
              )
            )
          );
        });
        $("git-status-list").replaceChildren(...nodes);
      }
      renderDiff(typeof diff === "string" ? diff : (diff.diff || diff.output || ""));
    } catch (e) {
      ctx.toast(`读取 Git 失败：${e.message}`);
    }
  }

  async function commitGit() {
    const ws = ctx.getWorkspace();
    const msg = $("git-commit-msg").value.trim();
    if (!ws || !msg) return;
    try {
      await ctx.apiPost("/v1/git/commit", { workspace: ws, message: msg });
      $("git-commit-msg").value = "";
      ctx.toast("Git 提交完成");
      loadGit();
    } catch (e) {
      ctx.toast(`提交失败：${e.message}`);
    }
  }

  function sendPtyInput(text) {
    if (!ptyWs || ptyWs.readyState !== WebSocket.OPEN) return;
    const b64 = bytesToBase64(utf8Enc.encode(text));
    ptyWs.send(JSON.stringify({ type: "input", data_b64: b64 }));
  }

  function appendPtyText(text) {
    const out = $("pty-output");
    out.textContent = termBuf.push(text);
    out.scrollTop = out.scrollHeight;
  }

  function closePty() {
    if (ptyWs) {
      try { ptyWs.close(); } catch (_) {}
      ptyWs = null;
    }
    $("pty-status").textContent = "已断开";
    $("btn-pty-connect").classList.remove("hidden");
    $("btn-pty-close").classList.add("hidden");
  }

  function connectPty() {
    const ws = ctx.getWorkspace();
    if (!ws) {
      ctx.toast("请先在「会话」页选择工作区");
      return;
    }
    if (!ctx.canWrite() || !ctx.canShare()) {
      ctx.toast("当前桌面端未开启远程终端写入权限");
      return;
    }
    closePty();
    termBuf.clear();
    $("pty-output").textContent = "";
    const proto = location.protocol === "https:" ? "wss:" : "ws:";
    const { cols, rows } = measureTermSize();
    const url = `${proto}//${location.host}/v1/ws/pty?workspace=${encodeURIComponent(ws)}&cols=${cols}&rows=${rows}`;
    const sock = new WebSocket(url);
    ptyWs = sock;
    $("pty-status").textContent = "连接中…";
    sock.onopen = () => {
      $("pty-status").textContent = `已连接 (${cols}×${rows})`;
      $("btn-pty-connect").classList.add("hidden");
      $("btn-pty-close").classList.remove("hidden");
    };
    sock.onmessage = (ev) => {
      try {
        const frame = JSON.parse(ev.data);
        if (frame.type === "output" && frame.data_b64) {
          appendPtyText(utf8Dec.decode(base64ToBytes(frame.data_b64)));
        } else if (frame.type === "error") {
          appendPtyText(`\n[错误] ${frame.msg || "pty error"}\n`);
        } else if (frame.type === "exit") {
          appendPtyText(`\n[进程已退出 code=${frame.code ?? 0}]\n`);
          closePty();
        }
      } catch (_) {}
    };
    sock.onclose = () => {
      if (ptyWs === sock) closePty();
    };
    sock.onerror = () => ctx.toast("终端连接失败");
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
    $("btn-file-close").addEventListener("click", () => $("file-viewer").classList.add("hidden"));
    $("btn-file-edit").addEventListener("click", () => {
      $("file-viewer-pre").classList.add("hidden");
      $("file-viewer-edit").value = originalContent;
      $("file-viewer-edit").classList.remove("hidden");
      $("btn-file-edit").classList.add("hidden");
      $("btn-file-save").classList.remove("hidden");
    });
    $("btn-file-save").addEventListener("click", saveFile);
    $("search-form").addEventListener("submit", (e) => {
      e.preventDefault();
      runSearch($("search-input").value);
    });
    $("btn-git-refresh").addEventListener("click", loadGit);
    $("btn-git-commit").addEventListener("click", commitGit);
    $("btn-pty-connect").addEventListener("click", connectPty);
    $("btn-pty-close").addEventListener("click", closePty);
    $("btn-pty-clear").addEventListener("click", () => {
      termBuf.clear();
      $("pty-output").textContent = "";
    });
    window.addEventListener("resize", () => {
      if (ptyWs && ptyWs.readyState === WebSocket.OPEN) {
        const { cols, rows } = measureTermSize();
        ptyWs.send(JSON.stringify({ type: "resize", cols, rows }));
        $("pty-status").textContent = `已连接 (${cols}×${rows})`;
      }
    });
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
          .replace("\\u001b", "\u001b")
          .replace("\\t", "\t");
        sendPtyInput(raw);
      });
    });
  }

  bindEvents();
  return { refreshWorkspaceView, closePty };
}
