import { createWorkspaceAndTerminal, el } from "/mobile/app_workspace.js";

const $ = (id) => document.getElementById(id);

const state = {
  bootstrap: null,
  workspaces: [],
  activeWorkspace: "",
  liveSessions: [],
  historySessions: [],
  activeSession: null, // { sid, workspace, title, slot, readonly }
  permissionMode: "auto",
  running: false,
  pending: new Map(), // request_id -> pending object
  ws: null,
  wsRetry: 0,
  wsTimer: null,
  streamMsgNode: null,
  streamThinkNode: null,
  toolNodes: new Map(),
  seenSubmissions: new Set(),
};

let toastTimer = null;
function toast(msg) {
  const node = $("toast");
  node.textContent = msg;
  node.classList.remove("hidden");
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => node.classList.add("hidden"), 2600);
}

function setConn(status, sub) {
  const dot = $("conn-dot");
  dot.className = `dot dot-${status}`;
  if (sub !== undefined) $("topbar-sub").textContent = sub;
}

function showAuthModal(show, errMsg) {
  $("auth-modal").classList.toggle("hidden", !show);
  const err = $("auth-error");
  if (errMsg) {
    err.textContent = errMsg;
    err.classList.remove("hidden");
  } else {
    err.classList.add("hidden");
  }
}

async function apiFetch(url, opts = {}) {
  const resp = await fetch(url, {
    credentials: "same-origin",
    headers: { "Content-Type": "application/json", ...(opts.headers || {}) },
    ...opts,
  });
  const text = await resp.text();
  let json = null;
  try { json = text ? JSON.parse(text) : null; } catch (_) {}
  if (resp.status === 401) {
    if (url === "/mobile/api/auth") {
      throw new Error(json?.error || "口令错误");
    }
    showAuthModal(true);
    throw new Error("需要访问口令");
  }
  if (!resp.ok) {
    throw new Error(json?.error || `HTTP ${resp.status}`);
  }
  return json ?? text;
}

const apiGet = (url) => apiFetch(url, { method: "GET" });
const apiPost = (url, body) => apiFetch(url, { method: "POST", body: JSON.stringify(body || {}) });

function canWrite() {
  return Boolean(state.bootstrap?.allow_remote_write) && !state.activeSession?.readonly;
}
function canShare() {
  return Boolean(state.bootstrap?.share_workspaces);
}

const wsCtrl = createWorkspaceAndTerminal({
  apiPost,
  toast,
  canWrite: () => Boolean(state.bootstrap?.allow_remote_write),
  canShare,
  getWorkspace: () => state.activeWorkspace,
});

function switchTab(name) {
  document.querySelectorAll(".tab-btn").forEach((b) => {
    b.classList.toggle("active", b.dataset.tab === name);
  });
  document.querySelectorAll(".view").forEach((v) => {
    v.classList.toggle("active", v.id === `view-${name}`);
  });
  if (name === "workspace" || name === "terminal") wsCtrl.refreshWorkspaceView();
  if (name === "chat") scrollChatBottom();
}

function scrollChatBottom() {
  const sc = $("chat-messages");
  sc.scrollTop = sc.scrollHeight;
}

function makeSubId() {
  return `mob-${Date.now()}-${Math.random().toString(36).slice(2, 8)}`;
}

function sendOp(op, customId) {
  if (!state.ws || state.ws.readyState !== WebSocket.OPEN) {
    toast("会话流尚未连接");
    return null;
  }
  const id = customId || makeSubId();
  state.ws.send(JSON.stringify({ id, op }));
  return id;
}

function updateChatChrome() {
  const s = state.activeSession;
  const writable = canWrite();
  $("chat-slot-badge").textContent = s
    ? ({ foreground: "Desktop 前台", background: "Desktop 后台", hosted: "独立会话", remote: "远端只读" }[s.slot] || s.slot)
    : "未选择";
  $("btn-perm-mode").textContent = `mode: ${state.permissionMode}`;
  $("chat-running-badge").classList.toggle("hidden", !state.running);
  $("readonly-banner").classList.toggle("hidden", writable || !s);
  $("btn-send").disabled = !writable || !s;
  $("composer-input").disabled = !writable || !s;
  $("btn-perm-mode").disabled = !writable || !s;
  $("btn-compact").disabled = !writable || !s;
  $("btn-rename").disabled = !writable || !s;
  $("btn-interrupt").classList.toggle("hidden", !(writable && state.running));
  $("btn-steer").classList.toggle("hidden", !(writable && state.running));
  if (s?.title) $("topbar-title").textContent = s.title;
}

function appendMsg(cls, text) {
  const node = el("div", { class: `msg ${cls}`, text });
  $("chat-messages").appendChild(node);
  scrollChatBottom();
  return node;
}

function extractTextFromContent(content) {
  if (typeof content === "string") return content;
  if (Array.isArray(content)) {
    return content.map((b) => (typeof b === "string" ? b : (b.text || (b.type === "image" ? "[图片]" : "")))).filter(Boolean).join("\n");
  }
  return content ? JSON.stringify(content, null, 2) : "";
}

function resetStreamBuffers() {
  state.streamMsgNode = null;
  state.streamThinkNode = null;
  state.toolNodes.clear();
}

function renderSnapshotRecords(records, inFlight) {
  const box = $("chat-messages");
  box.replaceChildren();
  resetStreamBuffers();
  for (const r of records || []) {
    if (r.type === "message") {
      const text = extractTextFromContent(r.content);
      if (!text.trim()) continue;
      if (r.role === "user") appendMsg("msg-user", text);
      else if (r.role === "assistant") appendMsg("msg-assistant", text);
      else if (r.role === "system") appendMsg("msg-system", text);
    } else if (r.type === "tool_execution") {
      const title = `工具: ${r.tool_name || r.name || "tool"} (${r.phase || "done"})`;
      box.appendChild(
        el("details", { class: "fold-card" },
          el("summary", { text: title }),
          el("pre", { text: extractTextFromContent(r.output || r.args || "") })
        )
      );
    } else if (r.type === "context_compacted") {
      appendMsg("msg-system", `上下文已压缩（移除 ${r.removed_messages || 0} 条）`);
    }
  }
  if (inFlight && (inFlight.thinking_text || inFlight.assistant_text || (inFlight.tool_calls || []).length)) {
    if (inFlight.user_text) appendMsg("msg-user", inFlight.user_text);
    if (inFlight.thinking_text) {
      const pre = el("pre", { text: inFlight.thinking_text });
      state.streamThinkNode = pre;
      box.appendChild(el("details", { class: "fold-card", open: true }, el("summary", { text: "思考中…" }), pre));
    }
    if (inFlight.assistant_text) {
      state.streamMsgNode = appendMsg("msg-assistant", inFlight.assistant_text);
    }
  }
  scrollChatBottom();
}

function renderPendingDock() {
  const dock = $("pending-dock");
  dock.replaceChildren();
  const writable = canWrite();
  for (const p of state.pending.values()) {
    const reqId = p.request_id;
    const kind = p.kind || {};
    const payload = p.payload || {};
    const card = el("div", { class: "pending-card" });

    if (kind.type === "tool" || kind.type === "hook") {
      const label = kind.type === "tool" ? `工具审批：${kind.tool_name}` : `Hook 审批：${kind.hook_name}`;
      const reasonInput = el("input", { type: "text", placeholder: "拒绝原因（可选）" });
      card.appendChild(el("div", { class: "pending-title", text: label }));
      card.appendChild(el("pre", { class: "pending-body", text: JSON.stringify(payload.args || payload.decision_preview || p.summary, null, 2) }));
      if (writable) {
        card.appendChild(reasonInput);
        const mkOp = (decision) => kind.type === "tool"
          ? { type: "tool_approval", id: reqId, decision }
          : { type: "hook_approval", id: reqId, decision };
        card.appendChild(el("div", { class: "pending-actions" },
          el("button", { class: "pill-btn primary", type: "button", text: "批准一次", onClick: () => sendOp(mkOp("approve")) }),
          el("button", { class: "pill-btn", type: "button", text: "本会话允许", onClick: () => sendOp(mkOp("approve_for_session")) }),
          el("button", { class: "pill-btn danger", type: "button", text: "拒绝", onClick: () => sendOp(mkOp({ deny: { reason: reasonInput.value.trim() || "用户在移动端拒绝" } })) })
        ));
      }
    } else if (kind.type === "plan") {
      const planId = kind.plan_id || reqId;
      card.appendChild(el("div", { class: "pending-title", text: "计划审批" }));
      card.appendChild(el("pre", { class: "pending-body", text: payload.markdown || payload.task || p.summary || "" }));
      if (writable) {
        card.appendChild(el("div", { class: "pending-actions" },
          el("button", { class: "pill-btn primary", type: "button", text: "自动模式执行", onClick: () => sendOp({ type: "plan_approval", id: planId, choice: "auto_mode" }) }),
          el("button", { class: "pill-btn", type: "button", text: "逐项确认", onClick: () => sendOp({ type: "plan_approval", id: planId, choice: "manual_approve" }) }),
          el("button", { class: "pill-btn warn", type: "button", text: "退回修订", onClick: () => sendOp({ type: "plan_approval", id: planId, choice: "revise" }) })
        ));
      }
    } else if (kind.type === "question") {
      const questions = payload.questions || [];
      const selections = questions.map((q) => ({ selected: new Set(), custom: "" }));
      card.appendChild(el("div", { class: "pending-title", text: "需要你确认选项" }));
      questions.forEach((q, qi) => {
        const g = el("div", { class: "q-group" }, el("div", { text: `${q.header ? `[${q.header}] ` : ""}${q.question || ""}` }));
        (q.options || []).forEach((opt, oi) => {
          const b = el("button", {
            class: "q-opt",
            type: "button",
            text: `${opt.label}${opt.description ? ` — ${opt.description}` : ""}`,
            onClick: () => {
              if (q.multi_select) {
                if (selections[qi].selected.has(oi)) selections[qi].selected.delete(oi);
                else selections[qi].selected.add(oi);
                b.classList.toggle("selected", selections[qi].selected.has(oi));
              } else {
                selections[qi].selected = new Set([oi]);
                g.querySelectorAll(".q-opt").forEach((n, idx) => n.classList.toggle("selected", idx === oi));
              }
            },
          });
          g.appendChild(b);
        });
        const customIn = el("input", { type: "text", placeholder: "自定义补充（可选）" });
        customIn.addEventListener("input", () => { selections[qi].custom = customIn.value; });
        g.appendChild(customIn);
        card.appendChild(g);
      });
      if (writable) {
        card.appendChild(el("div", { class: "pending-actions" },
          el("button", {
            class: "pill-btn primary", type: "button", text: "提交回答",
            onClick: () => sendOp({
              type: "ask_user_question_response",
              id: reqId,
              answers: {
                answers: selections.map((s) => ({
                  selected: Array.from(s.selected),
                  custom: s.custom.trim() ? s.custom.trim() : null,
                })),
              },
            }),
          }),
          el("button", {
            class: "pill-btn", type: "button", text: "跳过",
            onClick: () => sendOp({
              type: "ask_user_question_response",
              id: reqId,
              answers: { answers: questions.map(() => ({ selected: [], custom: null })) },
            }),
          })
        ));
      }
    } else if (kind.type === "ask_user") {
      const inp = el("input", { type: payload.secret ? "password" : "text", placeholder: payload.placeholder || "输入回复…" });
      card.appendChild(el("div", { class: "pending-title", text: "需要补充输入" }));
      card.appendChild(el("div", { class: "pending-body", text: payload.prompt || p.summary || "" }));
      if (writable) {
        card.appendChild(inp);
        card.appendChild(el("div", { class: "pending-actions" },
          el("button", { class: "pill-btn primary", type: "button", text: "发送", onClick: () => sendOp({ type: "ask_user_input_response", id: reqId, text: inp.value }) }),
          el("button", { class: "pill-btn", type: "button", text: "取消", onClick: () => sendOp({ type: "ask_user_input_response", id: reqId, text: "" }) })
        ));
      }
    } else if (kind.type === "mcp_elicitation") {
      card.appendChild(el("div", { class: "pending-title", text: `MCP 交互：${payload.server || ""}` }));
      card.appendChild(el("div", { class: "pending-body", text: payload.message || p.summary || "" }));
      if (writable) {
        card.appendChild(el("div", { class: "pending-actions" },
          el("button", { class: "pill-btn primary", type: "button", text: "同意", onClick: () => sendOp({ type: "mcp_elicitation_response", id: reqId, action: "accept", content: null }) }),
          el("button", { class: "pill-btn danger", type: "button", text: "拒绝", onClick: () => sendOp({ type: "mcp_elicitation_response", id: reqId, action: "decline", content: null }) })
        ));
      }
    }
    dock.appendChild(card);
  }
}

function handleEvent(ev) {
  const m = ev?.msg || {};
  switch (m.type) {
    case "session_configured":
      if (m.session_id && state.activeSession && !state.activeSession.sid) {
        state.activeSession.sid = m.session_id;
      }
      break;
    case "turn_started":
      state.running = true;
      resetStreamBuffers();
      updateChatChrome();
      break;
    case "turn_complete":
      state.running = false;
      resetStreamBuffers();
      updateChatChrome();
      break;
    case "turn_aborted":
      state.running = false;
      resetStreamBuffers();
      appendMsg("msg-system", `回合已中止：${m.reason || "stopped"}`);
      updateChatChrome();
      break;
    case "agent_message_reset":
      if (state.streamMsgNode) state.streamMsgNode.textContent = "";
      if (state.streamThinkNode) state.streamThinkNode.textContent = "";
      break;
    case "thinking_delta":
      if (!state.streamThinkNode) {
        const pre = el("pre", { text: "" });
        state.streamThinkNode = pre;
        $("chat-messages").appendChild(el("details", { class: "fold-card", open: true }, el("summary", { text: "思考过程" }), pre));
      }
      state.streamThinkNode.textContent += m.delta || "";
      scrollChatBottom();
      break;
    case "agent_message_delta":
      if (!state.streamMsgNode) state.streamMsgNode = appendMsg("msg-assistant", "");
      state.streamMsgNode.textContent += m.delta || "";
      scrollChatBottom();
      break;
    case "agent_message":
      if (state.streamMsgNode) state.streamMsgNode.textContent = m.text || "";
      else appendMsg("msg-assistant", m.text || "");
      state.streamMsgNode = null;
      break;
    case "tool_call_begin": {
      const pre = el("pre", { text: JSON.stringify(m.args || {}, null, 2) });
      const sum = el("summary", { text: `工具调用中：${m.tool_name}` });
      const card = el("details", { class: "fold-card" }, sum, pre);
      state.toolNodes.set(m.call_id, { sum, pre });
      $("chat-messages").appendChild(card);
      scrollChatBottom();
      break;
    }
    case "tool_call_output_delta": {
      const slot = state.toolNodes.get(m.call_id);
      if (slot) slot.pre.textContent += m.delta || "";
      break;
    }
    case "tool_call_end": {
      const slot = state.toolNodes.get(m.call_id);
      const out = extractTextFromContent(m.output?.content || "");
      if (slot) {
        slot.sum.textContent = `${m.is_error ? "✗" : "✓"} 工具完成 (${m.elapsed_ms || 0}ms)`;
        slot.pre.textContent = out;
      }
      state.streamMsgNode = null;
      break;
    }
    case "approval_request":
      state.pending.set(m.request_id, { request_id: m.request_id, kind: m.kind, summary: "", payload: m.kind });
      renderPendingDock();
      break;
    case "plan_request":
      state.pending.set(m.plan_id, { request_id: m.plan_id, kind: { type: "plan", plan_id: m.plan_id }, summary: m.task, payload: { task: m.task } });
      renderPendingDock();
      break;
    case "plan_ready":
      state.pending.set(m.plan_id, { request_id: m.plan_id, kind: { type: "plan", plan_id: m.plan_id }, summary: m.markdown, payload: { markdown: m.markdown } });
      renderPendingDock();
      break;
    case "ask_user_question":
      state.pending.set(m.request_id, { request_id: m.request_id, kind: { type: "question" }, summary: "", payload: { questions: m.questions || [] } });
      renderPendingDock();
      break;
    case "ask_user_input":
      state.pending.set(m.request_id, { request_id: m.request_id, kind: { type: "ask_user" }, summary: m.prompt, payload: m });
      renderPendingDock();
      break;
    case "mcp_elicitation":
      state.pending.set(m.request_id, { request_id: m.request_id, kind: { type: "mcp_elicitation" }, summary: m.message, payload: m });
      renderPendingDock();
      break;
    case "interaction_resolved":
      state.pending.delete(m.request_id);
      renderPendingDock();
      break;
    case "pending_interactions":
      state.pending.clear();
      for (const it of m.interactions || []) state.pending.set(it.request_id, it);
      renderPendingDock();
      break;
    case "permission_mode_changed":
      state.permissionMode = m.to || state.permissionMode;
      updateChatChrome();
      break;
    case "session_title_updated":
      if (state.activeSession && m.title) state.activeSession.title = m.title;
      updateChatChrome();
      break;
    case "context_compacted":
      appendMsg("msg-system", `上下文已压缩（移除 ${m.removed_messages || 0} 条）`);
      break;
    case "custom":
      if (m.kind === "zhuye.remote_user_input" && m.payload?.text) {
        const subId = m.payload.submission_id;
        if (!subId || !state.seenSubmissions.has(subId)) {
          if (subId) state.seenSubmissions.add(subId);
          appendMsg("msg-user", m.payload.text);
        }
      }
      break;
    case "error":
      appendMsg("msg-error", `[${m.code || "error"}] ${m.message || "未知错误"}`);
      break;
    case "stream_error":
      appendMsg("msg-system", `流式重试中：${m.message || m.code || ""}`);
      break;
    default:
      break;
  }
}

function closeSessionWs() {
  clearTimeout(state.wsTimer);
  if (state.ws) {
    try { state.ws.close(); } catch (_) {}
    state.ws = null;
  }
}

async function openSession(info) {
  closeSessionWs();
  state.activeSession = { ...info };
  if (info.workspace) state.activeWorkspace = info.workspace;
  state.pending.clear();
  state.running = Boolean(info.running);
  state.seenSubmissions.clear();
  updateChatChrome();
  switchTab("chat");

  if (info.sid) {
    try {
      const q = info.workspace ? `?workspace=${encodeURIComponent(info.workspace)}` : "";
      const snap = await apiGet(`/mobile/api/sessions/${encodeURIComponent(info.sid)}/snapshot${q}`);
      if (snap.permission_mode) state.permissionMode = snap.permission_mode;
      if (typeof snap.running === "boolean") state.running = snap.running;
      if (snap.slot) state.activeSession.slot = snap.slot;
      if (snap.title) state.activeSession.title = snap.title;
      state.pending.clear();
      for (const it of snap.pending_interactions || []) state.pending.set(it.request_id, it);
      renderSnapshotRecords(snap.records || [], snap.in_flight_preview || null);
      renderPendingDock();
      updateChatChrome();
    } catch (e) {
      appendMsg("msg-error", `拉取会话快照失败：${e.message}`);
    }
  } else {
    $("chat-messages").replaceChildren(el("div", { class: "empty-hint", text: "发送第一条消息开始新会话" }));
    renderPendingDock();
  }

  if (info.readonly) {
    setConn("warn", "当前桌面端正在查看另一台远端主机（只读）");
    return;
  }
  connectSessionWs();
}

function connectSessionWs() {
  const s = state.activeSession;
  if (!s) return;
  const proto = location.protocol === "https:" ? "wss:" : "ws:";
  const params = new URLSearchParams();
  if (s.workspace) params.set("workspace", s.workspace);
  if (s.sid) params.set("session_id", s.sid);
  if (s.slot === "foreground" || s.slot === "background") params.set("live", "1");
  const sock = new WebSocket(`${proto}//${location.host}/v1/ws/session?${params.toString()}`);
  state.ws = sock;
  setConn("warn", "正在同步会话流…");

  sock.onopen = () => {
    state.wsRetry = 0;
    setConn("ok", `${state.bootstrap?.host_name || "Desktop"} · 实时已连接`);
  };
  sock.onmessage = (ev) => {
    try { handleEvent(JSON.parse(ev.data)); } catch (_) {}
  };
  sock.onclose = () => {
    if (state.ws !== sock) return;
    setConn("warn", "连接断开，准备重连…");
    const delay = Math.min(10000, 800 * (2 ** state.wsRetry));
    state.wsRetry += 1;
    state.wsTimer = setTimeout(() => {
      if (state.activeSession && state.ws === sock) connectSessionWs();
    }, delay);
  };
}

function renderSessions() {
  const liveBox = $("live-sessions-list");
  if (!state.liveSessions.length) {
    liveBox.replaceChildren(el("div", { class: "empty-hint", text: "当前桌面端暂无打开的会话" }));
  } else {
    liveBox.replaceChildren(...state.liveSessions.map((s) =>
      el("div", {
        class: `card clickable ${state.activeSession?.sid === s.sessionId ? "selected" : ""}`,
        onClick: () => openSession({
          sid: s.sessionId, workspace: s.workspace, title: s.title || s.sessionId,
          slot: s.slot, running: s.running, readonly: s.readonly,
        }),
      },
      el("div", { class: "card-title-row" },
        el("span", { class: "card-title", text: s.title || s.sessionId }),
        el("div", { class: "row-gap" },
          s.slot === "foreground"
            ? el("span", { class: "badge badge-accent", text: "前台" })
            : el("span", { class: "badge", text: { background: "后台", hosted: "独立", remote: "远端只读" }[s.slot] || s.slot }),
          s.running ? el("span", { class: "badge badge-ok", text: "运行中" }) : null,
          s.pendingCount > 0 ? el("span", { class: "badge badge-warn", text: `待审批 ${s.pendingCount}` }) : null
        )
      ),
      el("div", { class: "card-sub", text: `${s.model || ""} · ${s.workspace || ""}` }))
    ));
  }

  const wsBar = $("workspaces-bar");
  wsBar.replaceChildren(...state.workspaces.map((w) =>
    el("button", {
      class: `pill-btn ${state.activeWorkspace === w.path ? "primary" : ""}`,
      type: "button",
      text: w.label || w.path,
      onClick: () => {
        state.activeWorkspace = w.path;
        renderSessions();
        loadHistory();
      },
    })
  ));

  const histBox = $("history-sessions-list");
  if (!state.historySessions.length) {
    histBox.replaceChildren(el("div", { class: "empty-hint", text: "暂无历史会话" }));
  } else {
    histBox.replaceChildren(...state.historySessions.map((h) =>
      el("div", {
        class: "card clickable",
        onClick: () => openSession({
          sid: h.session_id, workspace: h.workspace || state.activeWorkspace,
          title: h.title || h.session_id, slot: "hosted", running: false, readonly: false,
        }),
      },
      el("div", { class: "card-title", text: h.title || h.session_id }),
      el("div", { class: "card-sub", text: `${h.model || ""} · ${h.message_count || 0} 条消息` }))
    ));
  }
}

async function loadHistory() {
  if (!state.activeWorkspace) return;
  try {
    state.historySessions = await apiGet(`/v1/sessions?workspace=${encodeURIComponent(state.activeWorkspace)}&limit=30`);
    renderSessions();
  } catch (e) {
    toast(`拉取历史失败：${e.message}`);
  }
}

async function refreshAll() {
  try {
    const boot = await apiGet("/mobile/api/bootstrap");
    state.bootstrap = boot;
    $("btn-logout").classList.toggle("hidden", !boot.auth_required);
    setConn("ok", `${boot.host_name || boot.dns_name || "Desktop"} · v${boot.version}`);
    const [live, workspaces] = await Promise.all([
      apiGet("/mobile/api/live-sessions").catch(() => []),
      apiGet("/v1/workspaces").catch(() => []),
    ]);
    state.liveSessions = Array.isArray(live) ? live : [];
    state.workspaces = Array.isArray(workspaces) ? workspaces : [];
    if (!state.activeWorkspace && state.workspaces.length) {
      const cur = state.workspaces.find((w) => w.is_current) || state.workspaces[0];
      state.activeWorkspace = cur.path;
    }
    renderSessions();
    if (state.activeWorkspace) loadHistory();
    updateChatChrome();
  } catch (e) {
    setConn("err", e.message);
  }
}

function submitComposer(isSteer) {
  const inp = $("composer-input");
  const text = inp.value.trim();
  if (!text || !canWrite()) return;
  const id = makeSubId();
  state.seenSubmissions.add(id);
  const sent = isSteer
    ? sendOp({ type: "steer", priority: "now", items: [{ type: "text", text }] }, id)
    : sendOp({ type: "user_input", items: [{ type: "text", text }], thread_settings: {} }, id);
  if (sent) {
    appendMsg("msg-user", isSteer ? `[引导] ${text}` : text);
    inp.value = "";
    inp.style.height = "auto";
  }
}

function initVoice() {
  const SR = window.SpeechRecognition || window.webkitSpeechRecognition;
  if (!SR || !window.isSecureContext) return;
  const btn = $("btn-voice");
  btn.classList.remove("hidden");
  btn.addEventListener("click", () => {
    const rec = new SR();
    rec.lang = "zh-CN";
    rec.interimResults = false;
    btn.textContent = "⏺";
    rec.onresult = (ev) => {
      const t = ev.results?.[0]?.[0]?.transcript || "";
      if (t) $("composer-input").value += ($("composer-input").value ? " " : "") + t;
    };
    rec.onend = () => { btn.textContent = "🎤"; };
    rec.onerror = () => { btn.textContent = "🎤"; toast("语音识别失败"); };
    rec.start();
  });
}

function bindEvents() {
  document.querySelectorAll(".tab-btn").forEach((b) => {
    b.addEventListener("click", () => switchTab(b.dataset.tab));
  });
  $("btn-refresh").addEventListener("click", refreshAll);
  $("btn-reload-sessions").addEventListener("click", refreshAll);
  $("btn-new-session").addEventListener("click", () => {
    if (!state.activeWorkspace) { toast("请先选择工作区"); return; }
    openSession({ sid: null, workspace: state.activeWorkspace, title: "新建会话", slot: "hosted", running: false, readonly: false });
  });
  $("btn-send").addEventListener("click", () => submitComposer(false));
  $("btn-steer").addEventListener("click", () => submitComposer(true));
  $("btn-interrupt").addEventListener("click", () => sendOp({ type: "interrupt" }));
  $("btn-compact").addEventListener("click", () => sendOp({ type: "compact", instructions: null }));
  $("btn-rename").addEventListener("click", () => {
    if (!canWrite()) return;
    const title = prompt("输入新的会话标题：", state.activeSession?.title || "");
    if (title && title.trim()) sendOp({ type: "rename_session", title: title.trim() });
  });
  $("btn-perm-mode").addEventListener("click", () => {
    if (!canWrite()) return;
    const order = ["auto", "prompt", "plan"];
    const next = order[(order.indexOf(state.permissionMode) + 1) % order.length];
    sendOp({ type: "set_permission_mode", mode: next });
  });
  $("composer-input").addEventListener("input", (e) => {
    e.target.style.height = "auto";
    e.target.style.height = `${Math.min(140, e.target.scrollHeight)}px`;
  });
  $("composer-input").addEventListener("keydown", (e) => {
    if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      submitComposer(false);
    }
  });
  $("auth-form").addEventListener("submit", async (e) => {
    e.preventDefault();
    const tok = $("auth-token-input").value.trim();
    try {
      await apiPost("/mobile/api/auth", { token: tok });
      $("auth-token-input").value = "";
      showAuthModal(false);
      await refreshAll();
    } catch (err) {
      showAuthModal(true, err.message);
    }
  });
  $("btn-logout").addEventListener("click", async () => {
    await apiPost("/mobile/api/logout", {}).catch(() => {});
    closeSessionWs();
    wsCtrl.closePty();
    showAuthModal(true);
  });
  $("btn-qr").addEventListener("click", () => {
    const shareUrl = `${location.origin}/mobile`;
    $("qr-img").src = `/mobile/api/qr.svg?url=${encodeURIComponent(shareUrl)}`;
    $("qr-url-text").textContent = shareUrl;
    $("qr-modal").classList.remove("hidden");
  });
  $("btn-qr-close").addEventListener("click", () => $("qr-modal").classList.add("hidden"));
  $("btn-qr-copy").addEventListener("click", async () => {
    try {
      await navigator.clipboard.writeText(`${location.origin}/mobile`);
      toast("已复制链接");
    } catch (_) {
      toast("请长按链接手动复制");
    }
  });
}

bindEvents();
initVoice();
refreshAll();
