import { createWorkspaceAndTerminal } from "/mobile/app_workspace.js";
import {
  copyToClipboard,
  createActivityGroup,
  createAssistantTurn,
  createUserTurn,
  el,
  extractTextFromContent,
  hasGoalContinuationMarker,
  refreshTurnNavigator,
  renderPendingDock,
  stripInjectedSystemBlocks,
} from "/mobile/chat_items.js";
import { hydrateIcons, icon } from "/mobile/icons.js";
import { openPromptModal, openWorkspacePickerModal } from "/mobile/modals.js";
import { createToastStack, staggerReveal, syncSegIndicator } from "/mobile/motion.js";

const $ = (id) => document.getElementById(id);

const THEME_KEY = "zhuye_remote_theme";

const state = {
  bootstrap: null,
  workspaces: [],
  activeWorkspace: "",
  liveSessions: [],
  historySessions: [],
  activeSession: null,
  permissionMode: "auto",
  running: false,
  pending: new Map(),
  ws: null,
  wsRetry: 0,
  wsTimer: null,
  streamTurn: null,
  streamThink: null,
  toolCards: new Map(),
  lastToolGroup: null,
  seenSubmissions: new Set(),
  openSessionSeq: 0,
  turnCount: 0,
  stickBottom: true,
  activeTab: "sessions",
  snapshotReloadInFlight: false,
  lastLagReloadAt: 0,
};

const MAX_SEEN_SUBMISSIONS = 2000;

function rememberSubmission(id) {
  if (!id) return;
  if (state.seenSubmissions.has(id)) {
    state.seenSubmissions.delete(id);
  }
  state.seenSubmissions.add(id);
  // 限制集合大小，避免长会话持续增长内存占用（按插入顺序淘汰最旧条目）。
  while (state.seenSubmissions.size > MAX_SEEN_SUBMISSIONS) {
    const oldest = state.seenSubmissions.values().next().value;
    if (oldest === undefined) break;
    state.seenSubmissions.delete(oldest);
  }
}

let toastStack = null;
function toast(msg, kind = "info") {
  if (!toastStack) toastStack = createToastStack($("toast-stack"));
  toastStack.show(msg, kind, kind === "err" ? 4200 : 2800);
}

function applyTheme(pref) {
  const valid = ["auto", "dark", "light"].includes(pref) ? pref : "auto";
  if (valid === "auto") document.documentElement.removeAttribute("data-theme");
  else document.documentElement.setAttribute("data-theme", valid);
  try { localStorage.setItem(THEME_KEY, valid); } catch (_) {}
  document.querySelectorAll("[data-theme-opt]").forEach((btn) => {
    btn.classList.toggle("active", btn.getAttribute("data-theme-opt") === valid);
  });
}

function initTheme() {
  let saved = "auto";
  try { saved = localStorage.getItem(THEME_KEY) || "auto"; } catch (_) {}
  applyTheme(saved);
}

function setConn(status, sub) {
  const dots = $("conn-dots");
  dots.setAttribute("data-state", status);
  if (sub !== undefined) {
    $("topbar-sub").textContent = sub;
  }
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
    if (url === "/mobile/api/auth") throw new Error(json?.error || "口令错误");
    showAuthModal(true);
    throw new Error("需要访问口令");
  }
  if (!resp.ok) throw new Error(json?.error || `HTTP ${resp.status}`);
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

function isDesktop() {
  return window.matchMedia("(min-width: 860px)").matches;
}

function switchTab(name) {
  const target = isDesktop() && name === "sessions" ? "chat" : name;
  state.activeTab = target;
  document.querySelectorAll(".tab-btn").forEach((b) => {
    b.classList.toggle("active", b.dataset.tab === target);
  });
  document.querySelectorAll(".seg-btn").forEach((b) => {
    b.classList.toggle("active", b.dataset.tab === target);
  });
  syncSegIndicator(document.querySelector(".seg-nav"));
  document.querySelectorAll(".view").forEach((v) => {
    v.classList.toggle("active", v.id === `view-${target}`);
  });
  if (target === "workspace" || target === "terminal") wsCtrl.refreshWorkspaceView();
  if (target === "chat") scrollChatBottom(true);
}

function scrollChatBottom(force = false) {
  if (!force && !state.stickBottom) return;
  const sc = $("chat-scroll");
  sc.scrollTop = sc.scrollHeight;
}

function makeSubId() {
  return `mob-${Date.now()}-${Math.random().toString(36).slice(2, 8)}`;
}

function sendOp(op, customId) {
  if (!state.ws || state.ws.readyState !== WebSocket.OPEN) {
    toast("会话流尚未连接", "err");
    return null;
  }
  const id = customId || makeSubId();
  state.ws.send(JSON.stringify({ id, op }));
  return id;
}

function syncPendingBadges() {
  const count = state.pending.size;
  const badge = $("tab-chat-badge");
  if (count > 0) {
    badge.textContent = String(count);
    badge.classList.remove("hidden");
  } else {
    badge.classList.add("hidden");
  }
}

function updateChatChrome() {
  const s = state.activeSession;
  const writable = canWrite();
  const slotMap = { foreground: "Desktop 前台", background: "Desktop 后台", hosted: "独立会话", remote: "远端只读" };
  $("chat-slot-badge").textContent = s ? (slotMap[s.slot] || s.slot) : "未选择会话";
  $("chat-slot-badge").className = `badge${s?.slot === "foreground" ? " badge-accent" : s?.readonly ? " badge-warn" : ""}`;
  $("btn-perm-mode-label").textContent = state.permissionMode;
  $("chat-running-badge").classList.toggle("hidden", !state.running);
  $("readonly-banner").classList.toggle("hidden", writable || !s);
  const canSend = writable && Boolean(s);
  $("btn-send").disabled = !canSend;
  $("composer-input").disabled = !canSend;
  $("btn-perm-mode").disabled = !canSend;
  $("btn-compact").disabled = !canSend;
  $("btn-rename").disabled = !canSend;
  $("btn-interrupt").classList.toggle("hidden", !(writable && state.running));
  $("btn-steer").classList.toggle("hidden", !(writable && state.running));
  if (s?.title) $("topbar-title").textContent = s.title;
  else $("topbar-title").textContent = "ZhuYe Remote";
}

function ensureActivityGroup(live = false) {
  const track = $("chat-messages");
  if (state.lastToolGroup && track.lastElementChild === state.lastToolGroup.el) {
    return state.lastToolGroup;
  }
  const grp = createActivityGroup({ live, onCopy: (t) => copyToClipboard(t, toast) });
  track.appendChild(grp.el);
  state.lastToolGroup = grp;
  return grp;
}

function sealActivityGroup(finishRunningTools = false) {
  if (state.streamThink) {
    state.streamThink.finish();
    state.streamThink = null;
  }
  if (state.lastToolGroup) {
    state.lastToolGroup.finish({ finishRunningTools });
    state.lastToolGroup = null;
  }
}

function resetStreamBuffers(finishRunningTools = false) {
  if (state.streamTurn) state.streamTurn.finish();
  sealActivityGroup(finishRunningTools);
  state.streamTurn = null;
  state.toolCards.clear();
}

function appendSystem(text) {
  sealActivityGroup(false);
  $("chat-messages").appendChild(el("div", { class: "msg-system", text }));
  scrollChatBottom();
}

function appendError(text) {
  sealActivityGroup(false);
  $("chat-messages").appendChild(el("div", { class: "msg-error" }, icon("alert", "ico-sm"), el("span", { text })));
  scrollChatBottom();
}

function renderEmptyChat(title = "开始远程协作", sub = "在下方输入指令发送到桌面端会话，或从会话列表挂载正在运行的任务。") {
  $("chat-messages").replaceChildren(
    el("div", { class: "chat-empty" },
      el("div", { class: "chat-empty-mark" }, icon("sparkles", "ico-lg")),
      el("h3", { text: title }),
      el("p", { text: sub })
    )
  );
  refreshTurnNavigator($("turn-nav"), $("chat-messages"));
}

function incompleteTurnHint(status) {
  switch (status) {
    case "max_iterations":
      return "本轮已达到迭代次数上限并提前停止，任务可能尚未完成。请先检查改动后再继续或提交。";
    case "token_budget_exceeded":
      return "已达到会话 Token 预算上限并提前停止，任务可能尚未完成。";
    case "stopped":
      return "本轮提前停止，输出可能不完整。";
    default:
      return "";
  }
}

function renderSnapshotRecords(records, inFlight) {
  const track = $("chat-messages");
  track.replaceChildren();
  resetStreamBuffers(false);
  state.turnCount = 0;

  let hasContent = false;
  const replayToolMap = new Map();
  let replayGroup = null;
  const ensureReplayGroup = () => {
    if (replayGroup && track.lastElementChild === replayGroup.el) return replayGroup;
    replayGroup = createActivityGroup({ live: false, onCopy: (t) => copyToClipboard(t, toast) });
    track.appendChild(replayGroup.el);
    return replayGroup;
  };
  const closeReplayGroup = () => {
    if (replayGroup) {
      replayGroup.finish({ finishRunningTools: false });
      replayGroup = null;
    }
  };

  for (const r of records || []) {
    if (r.type === "message") {
      if (r.role === "user") {
        const raw = extractTextFromContent(r.content);
        const cleaned = stripInjectedSystemBlocks(raw);
        if (!cleaned) {
          // 仅含 /goal 自动续跑注入时渲染单行轻提示；其余系统提醒（如污点追踪）静默跳过且不打断当前活动组。
          if (hasGoalContinuationMarker(raw)) {
            hasContent = true;
            closeReplayGroup();
            track.appendChild(el("div", { class: "msg-system", text: "Goal 校验未通过，自动进入下一轮继续执行" }));
          }
          continue;
        }
        hasContent = true;
        closeReplayGroup();
        track.appendChild(createUserTurn(cleaned, false, state.turnCount++));
      } else if (r.role === "assistant") {
        if (Array.isArray(r.content)) {
          for (const blk of r.content) {
            if (!blk || typeof blk !== "object") continue;
            if (blk.type === "thinking" && (blk.text || blk.thinking)) {
              hasContent = true;
              ensureReplayGroup().addThinking(blk.text || blk.thinking, false);
            } else if (blk.type === "tool_use") {
              hasContent = true;
              const callId = blk.id || blk.call_id || "";
              const card = ensureReplayGroup().addTool({
                toolName: blk.name || "tool",
                args: blk.args ?? blk.input ?? null,
                phase: "done",
                onCopy: (t) => copyToClipboard(t, toast),
              });
              if (callId) replayToolMap.set(callId, card);
            } else if (blk.type === "text") {
              const cleaned = stripInjectedSystemBlocks(blk.text || "");
              if (cleaned) {
                hasContent = true;
                closeReplayGroup();
                track.appendChild(createAssistantTurn(cleaned, { onCopy: (t) => copyToClipboard(t, toast) }).el);
              }
            }
          }
        } else {
          const cleaned = stripInjectedSystemBlocks(extractTextFromContent(r.content));
          if (cleaned) {
            hasContent = true;
            closeReplayGroup();
            track.appendChild(createAssistantTurn(cleaned, { onCopy: (t) => copyToClipboard(t, toast) }).el);
          }
        }
      } else if (r.role === "tool") {
        if (Array.isArray(r.content)) {
          for (const blk of r.content) {
            if (!blk || typeof blk !== "object" || blk.type !== "tool_result") continue;
            const callId = blk.call_id || blk.tool_use_id || "";
            const out = blk.output || { content: blk.content, is_error: blk.is_error };
            const card = callId ? replayToolMap.get(callId) : null;
            if (card) {
              card.complete({
                output: out.content ?? "",
                isError: Boolean(out.is_error),
                elapsedMs: out.elapsed_ms ?? null,
              });
            }
          }
        }
      } else if (r.role === "system") {
        const cleaned = stripInjectedSystemBlocks(extractTextFromContent(r.content));
        if (cleaned) {
          hasContent = true;
          closeReplayGroup();
          track.appendChild(el("div", { class: "msg-system", text: cleaned }));
        }
      }
    } else if (r.type === "tool_execution") {
      // 修复原因/依据：RolloutRecord::ToolExecution 仅作生命周期对账（started/completed 成对出现），
      // 优先更新已由 ToolUse 创建的步骤状态，避免每个工具重复渲染两条空卡片。
      const callId = r.call_id || "";
      const existing = callId ? replayToolMap.get(callId) : null;
      const isDone = r.phase === "completed" || r.phase === "unknown";
      if (existing) {
        if (isDone) {
          existing.complete({
            isError: r.is_error === true || r.phase === "unknown",
            elapsedMs: r.elapsed_ms ?? existing.getElapsedMs(),
          });
        }
      } else {
        hasContent = true;
        const card = ensureReplayGroup().addTool({
          toolName: r.tool_name || r.name || "tool",
          args: r.args || null,
          phase: isDone ? "done" : "running",
          elapsedMs: r.elapsed_ms ?? null,
          output: r.output ?? null,
          isError: Boolean(r.is_error) || r.phase === "unknown",
          onCopy: (t) => copyToClipboard(t, toast),
        });
        if (callId) replayToolMap.set(callId, card);
      }
    } else if (r.type === "compaction" || r.type === "context_compacted") {
      hasContent = true;
      closeReplayGroup();
      const removed = r.removed_count ?? r.removed_messages ?? 0;
      track.appendChild(el("div", { class: "msg-system", text: `上下文已压缩（移除 ${removed} 条）` }));
    } else if (r.type === "input_disposition" && r.disposition === "promoted") {
      const hint = incompleteTurnHint(r.reason);
      if (hint) {
        hasContent = true;
        closeReplayGroup();
        track.appendChild(el("div", { class: "msg-system", text: hint }));
      }
    }
  }
  closeReplayGroup();

  // 回放收尾：未被结果覆盖的 running 步骤标记为已完成（若会话仍在运行，将在下面 inFlight 接续）
  for (const card of replayToolMap.values()) {
    if (!state.running && card.getPhase() === "running") {
      card.complete({ isError: true, elapsedMs: card.getElapsedMs() });
    }
  }

  const inFlightTools = Array.isArray(inFlight?.tool_calls) ? inFlight.tool_calls : [];
  if (inFlight && (inFlight.thinking_text || inFlight.assistant_text || inFlightTools.length)) {
    hasContent = true;
    if (inFlight.user_text) {
      const uText = stripInjectedSystemBlocks(inFlight.user_text);
      if (uText) track.appendChild(createUserTurn(uText, false, state.turnCount++));
    }
    if (inFlight.thinking_text || inFlightTools.length) {
      const grp = ensureActivityGroup(true);
      if (inFlight.thinking_text) {
        state.streamThink = grp.addThinking(inFlight.thinking_text, !inFlight.assistant_text && !inFlightTools.length);
      }
      for (const tc of inFlightTools) {
        const card = grp.addTool({
          toolName: tc.tool_name || "tool",
          phase: tc.done ? "done" : "running",
          isError: Boolean(tc.is_error),
          onCopy: (t) => copyToClipboard(t, toast),
        });
        if (tc.call_id) state.toolCards.set(tc.call_id, card);
      }
    }
    if (inFlight.assistant_text) {
      sealActivityGroup(false);
      const at = createAssistantTurn(inFlight.assistant_text, { streaming: true, onCopy: (t) => copyToClipboard(t, toast) });
      state.streamTurn = at;
      track.appendChild(at.el);
    }
  }

  if (!hasContent) renderEmptyChat("会话已就绪", "发送第一条消息开始与桌面端协作。");
  else refreshTurnNavigator($("turn-nav"), track);
  scrollChatBottom(true);
}

function redrawPending() {
  renderPendingDock($("pending-dock"), state.pending, { writable: canWrite(), sendOp });
  syncPendingBadges();
}

function clearEmptyIfPresent() {
  const empty = $("chat-messages").querySelector(".chat-empty");
  if (empty) empty.remove();
}

function handleEvent(ev) {
  const m = ev?.msg || {};
  switch (m.type) {
    case "session_configured":
      if (m.session_id && state.activeSession && !state.activeSession.sid) state.activeSession.sid = m.session_id;
      break;
    case "turn_started":
      state.running = true;
      resetStreamBuffers(false);
      updateChatChrome();
      break;
    case "turn_complete": {
      state.running = Boolean(m.has_pending_continuation);
      resetStreamBuffers(true);
      const hint = incompleteTurnHint(m.status);
      if (hint) appendSystem(hint);
      updateChatChrome();
      refreshTurnNavigator($("turn-nav"), $("chat-messages"));
      break;
    }
    case "turn_aborted":
      state.running = false;
      resetStreamBuffers(true);
      appendSystem(`回合已中止 · ${m.reason || "stopped"}`);
      updateChatChrome();
      break;
    case "agent_message_reset":
      if (state.streamTurn) state.streamTurn.setText("", true);
      break;
    case "thinking_delta":
      clearEmptyIfPresent();
      if (!state.streamThink) {
        state.streamThink = ensureActivityGroup(true).addThinking("", true);
      }
      state.streamThink.appendDelta(m.delta || "");
      scrollChatBottom();
      break;
    case "agent_message_delta":
      clearEmptyIfPresent();
      sealActivityGroup(false);
      if (!state.streamTurn) {
        state.streamTurn = createAssistantTurn("", { streaming: true, onCopy: (t) => copyToClipboard(t, toast) });
        $("chat-messages").appendChild(state.streamTurn.el);
      }
      state.streamTurn.appendDelta(m.delta || "");
      scrollChatBottom();
      break;
    case "agent_message":
      clearEmptyIfPresent();
      sealActivityGroup(false);
      if (state.streamTurn) {
        state.streamTurn.setText(m.text || "", false);
        state.streamTurn = null;
      } else {
        const cleaned = stripInjectedSystemBlocks(m.text || "");
        if (cleaned) {
          $("chat-messages").appendChild(createAssistantTurn(cleaned, { onCopy: (t) => copyToClipboard(t, toast) }).el);
        }
      }
      scrollChatBottom();
      break;
    case "tool_call_begin": {
      clearEmptyIfPresent();
      if (state.streamThink) {
        state.streamThink.finish();
        state.streamThink = null;
      }
      if (state.streamTurn) { state.streamTurn.finish(); state.streamTurn = null; }
      const card = ensureActivityGroup(true).addTool({
        toolName: m.tool_name || "tool",
        args: m.args || {},
        phase: "running",
        onCopy: (t) => copyToClipboard(t, toast),
      });
      if (m.call_id) state.toolCards.set(m.call_id, card);
      scrollChatBottom();
      break;
    }
    case "tool_call_args_delta": {
      const card = state.toolCards.get(m.call_id);
      if (card) card.appendArgsDelta(m.delta || "");
      break;
    }
    case "tool_call_output_delta": {
      const card = state.toolCards.get(m.call_id);
      if (card) card.appendOutputDelta(m.delta || "");
      break;
    }
    case "tool_call_end": {
      const card = state.toolCards.get(m.call_id);
      if (card) {
        card.complete({
          output: m.output?.content ?? "",
          isError: Boolean(m.is_error),
          elapsedMs: m.elapsed_ms ?? 0,
        });
      }
      state.streamTurn = null;
      break;
    }
    case "approval_request":
      state.pending.set(m.request_id, { request_id: m.request_id, kind: m.kind, summary: "", payload: m.kind });
      redrawPending();
      break;
    case "plan_request":
      state.pending.set(m.plan_id, { request_id: m.plan_id, kind: { type: "plan", plan_id: m.plan_id }, summary: m.task, payload: { task: m.task } });
      redrawPending();
      break;
    case "plan_ready":
      state.pending.set(m.plan_id, { request_id: m.plan_id, kind: { type: "plan", plan_id: m.plan_id }, summary: m.markdown, payload: { markdown: m.markdown } });
      redrawPending();
      break;
    case "ask_user_question":
      state.pending.set(m.request_id, { request_id: m.request_id, kind: { type: "question" }, summary: "", payload: { questions: m.questions || [] } });
      redrawPending();
      break;
    case "ask_user_input":
      state.pending.set(m.request_id, { request_id: m.request_id, kind: { type: "ask_user" }, summary: m.prompt, payload: m });
      redrawPending();
      break;
    case "mcp_elicitation":
      state.pending.set(m.request_id, { request_id: m.request_id, kind: { type: "mcp_elicitation" }, summary: m.message, payload: m });
      redrawPending();
      break;
    case "interaction_resolved":
      state.pending.delete(m.request_id);
      redrawPending();
      break;
    case "pending_interactions":
      state.pending.clear();
      for (const it of m.interactions || []) state.pending.set(it.request_id, it);
      redrawPending();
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
      appendSystem(`上下文已压缩（移除 ${m.removed_messages || 0} 条）`);
      break;
    case "custom":
      if (m.kind === "zhuye.remote_user_input" && m.payload?.text) {
        const subId = m.payload.submission_id;
        if (!subId || !state.seenSubmissions.has(subId)) {
          if (subId) rememberSubmission(subId);
          const cleaned = stripInjectedSystemBlocks(m.payload.text);
          if (cleaned) {
            clearEmptyIfPresent();
            sealActivityGroup(false);
            $("chat-messages").appendChild(createUserTurn(cleaned, Boolean(m.payload.is_steer), state.turnCount++));
            refreshTurnNavigator($("turn-nav"), $("chat-messages"));
            scrollChatBottom();
          }
        }
      }
      break;
    case "error":
      if (m.code === "stream_lagged") {
        appendSystem("事件流落后，正在自动重新同步会话快照…");
        reloadActiveSnapshot();
      } else {
        appendError(`[${m.code || "error"}] ${m.message || "未知错误"}`);
      }
      break;
    case "stream_error":
      appendSystem(`流式重试中 · ${m.message || m.code || ""}`);
      break;
    default:
      break;
  }
}

function applySessionSnapshot(snap, targetSid) {
  if (!state.activeSession || state.activeSession.sid !== targetSid) return;
  if (snap.permission_mode) state.permissionMode = snap.permission_mode;
  if (typeof snap.running === "boolean") state.running = snap.running;
  if (snap.slot) state.activeSession.slot = snap.slot;
  if (snap.title) state.activeSession.title = snap.title;
  state.pending.clear();
  for (const it of snap.pending_interactions || []) state.pending.set(it.request_id, it);
  renderSnapshotRecords(snap.records || [], snap.in_flight_preview || null);
  if (snap.records_truncated) {
    const track = $("chat-messages");
    track.prepend(
      el("div", {
        class: "msg-system",
        text: `仅加载最近 ${(snap.records || []).length} 条历史记录，更早内容保留在桌面端。`,
      })
    );
  }
  redrawPending();
  updateChatChrome();
}

async function reloadActiveSnapshot() {
  const s = state.activeSession;
  if (!s?.sid) return;
  const now = Date.now();
  // 防御高压场景下连续 Lag 触发风暴式快照请求。
  if (state.snapshotReloadInFlight || now - state.lastLagReloadAt < 2000) return;
  state.snapshotReloadInFlight = true;
  state.lastLagReloadAt = now;
  const targetSid = s.sid;
  const targetWs = s.workspace || "";
  try {
    const q = targetWs ? `?workspace=${encodeURIComponent(targetWs)}` : "";
    const snap = await apiGet(`/mobile/api/sessions/${encodeURIComponent(targetSid)}/snapshot${q}`);
    applySessionSnapshot(snap, targetSid);
  } catch (e) {
    if (state.activeSession?.sid === targetSid) {
      appendError(`重新同步会话快照失败：${e.message}`);
    }
  } finally {
    state.snapshotReloadInFlight = false;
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
  const seq = ++state.openSessionSeq;
  state.activeSession = { ...info };
  if (info.workspace) state.activeWorkspace = info.workspace;
  state.pending.clear();
  state.running = Boolean(info.running);
  state.seenSubmissions.clear();
  state.stickBottom = true;
  updateChatChrome();
  renderSessions();
  switchTab("chat");

  if (info.sid) {
    try {
      const q = info.workspace ? `?workspace=${encodeURIComponent(info.workspace)}` : "";
      const snap = await apiGet(`/mobile/api/sessions/${encodeURIComponent(info.sid)}/snapshot${q}`);
      if (seq !== state.openSessionSeq) return;
      applySessionSnapshot(snap, info.sid);
    } catch (e) {
      if (seq !== state.openSessionSeq) return;
      appendError(`拉取会话快照失败：${e.message}`);
    }
  } else {
    renderEmptyChat("新会话", "输入消息即可在所选工作区启动远端 Agent 对话。");
    redrawPending();
  }

  if (seq !== state.openSessionSeq) return;
  if (info.readonly) {
    setConn("warn", "正在查看另一台远端主机（只读）");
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
  setConn("warn", "正在连接会话流…");

  sock.onopen = () => {
    state.wsRetry = 0;
    setConn("ok", `${state.bootstrap?.host_name || "Desktop"} · 实时已同步`);
  };
  sock.onmessage = (ev) => {
    try { handleEvent(JSON.parse(ev.data)); } catch (_) {}
  };
  sock.onclose = () => {
    if (state.ws !== sock) return;
    const delay = Math.min(10000, 800 * (2 ** state.wsRetry));
    setConn("warn", `连接断开，${Math.round(delay / 1000)}s 后重连…`);
    state.wsRetry += 1;
    state.wsTimer = setTimeout(() => {
      if (state.activeSession && state.ws === sock) connectSessionWs();
    }, delay);
  };
}

function buildLiveCard(s) {
  const slotLbl = { foreground: "前台", background: "后台", hosted: "独立", remote: "远端" }[s.slot] || s.slot;
  return el(
    "button",
    {
      class: `session-card${state.activeSession?.sid === s.sessionId ? " selected" : ""}`,
      type: "button",
      onClick: () => openSession({
        sid: s.sessionId, workspace: s.workspace, title: s.title || s.sessionId,
        slot: s.slot, running: s.running, readonly: s.readonly,
      }),
    },
    el("div", { class: "session-card-top" },
      s.running ? el("span", { class: "pulse-dot" }) : null,
      el("span", { class: "session-title", text: s.title || s.sessionId }),
      s.pendingCount > 0 ? el("span", { class: "nav-badge", text: String(s.pendingCount) }) : null
    ),
    el("div", { class: "session-meta" },
      el("span", { class: `badge${s.slot === "foreground" ? " badge-accent" : ""}`, text: slotLbl }),
      el("span", { class: "truncate", text: s.model || (s.workspace || "").split(/[\\/]/).pop() || "" })
    )
  );
}

function buildHistoryCard(h) {
  return el(
    "button",
    {
      class: `session-card${state.activeSession?.sid === h.session_id ? " selected" : ""}`,
      type: "button",
      onClick: () => openSession({
        sid: h.session_id, workspace: h.workspace || state.activeWorkspace,
        title: h.title || h.session_id, slot: "hosted", running: false, readonly: false,
      }),
    },
    el("div", { class: "session-card-top" },
      el("span", { class: "session-title", text: h.title || h.session_id })
    ),
    el("div", { class: "session-meta" },
      el("span", { class: "truncate", text: `${h.model || "default"} · ${h.message_count || 0} 条` })
    )
  );
}

function renderSessions() {
  const fillList = (id, items, builder, emptyText) => {
    const box = $(id);
    if (!box) return;
    if (!items.length) {
      box.replaceChildren(el("div", { class: "empty-state" }, icon("sessions"), el("span", { text: emptyText })));
      return;
    }
    box.replaceChildren(...items.map(builder));
    staggerReveal(box.children, { stepMs: 28, maxDelayMs: 220, durationMs: 220, y: 5 });
  };

  fillList("live-sessions-list", state.liveSessions, buildLiveCard, "暂无打开的实时会话");
  fillList("sb-live-list", state.liveSessions, buildLiveCard, "暂无实时会话");
  fillList("history-sessions-list", state.historySessions, buildHistoryCard, "暂无历史会话");
  fillList("sb-history-list", state.historySessions, buildHistoryCard, "暂无历史会话");

  const wsBar = $("workspaces-bar");
  wsBar.replaceChildren(
    ...state.workspaces.map((w) =>
      el(
        "button",
        {
          class: `ws-chip${state.activeWorkspace === w.path ? " active" : ""}`,
          type: "button",
          onClick: () => {
            state.activeWorkspace = w.path;
            renderSessions();
            loadHistory();
          },
        },
        icon("workspace", "ico-sm"),
        el("span", { text: w.label || w.path.split(/[\\/]/).pop() || w.path })
      )
    )
  );

  const sel = $("sb-ws-select");
  sel.replaceChildren(
    ...state.workspaces.map((w) =>
      el("option", { value: w.path, selected: state.activeWorkspace === w.path, text: w.label || w.path })
    )
  );
}

async function loadHistory() {
  if (!state.activeWorkspace) return;
  try {
    state.historySessions = await apiGet(`/v1/sessions?workspace=${encodeURIComponent(state.activeWorkspace)}&limit=30`);
    renderSessions();
  } catch (e) {
    toast(`拉取历史失败：${e.message}`, "err");
  }
}

async function refreshAll() {
  try {
    const boot = await apiGet("/mobile/api/bootstrap");
    state.bootstrap = boot;
    const hostLabel = boot.host_name || boot.dns_name || "Desktop";
    const verSuffix = boot.version ? ` · v${boot.version}` : "";
    $("sb-host").textContent = `${hostLabel}${verSuffix}`;
    $("btn-logout").classList.toggle("hidden", !boot.auth_required);
    $("btn-logout-sb").classList.toggle("hidden", !boot.auth_required);
    setConn("ok", `${hostLabel}${verSuffix}`);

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
  rememberSubmission(id);
  const sent = isSteer
    ? sendOp({ type: "steer", priority: "now", items: [{ type: "text", text }] }, id)
    : sendOp({ type: "user_input", items: [{ type: "text", text }], thread_settings: {} }, id);
  if (sent) {
    clearEmptyIfPresent();
    sealActivityGroup(false);
    $("chat-messages").appendChild(createUserTurn(text, isSteer, state.turnCount++));
    refreshTurnNavigator($("turn-nav"), $("chat-messages"));
    inp.value = "";
    inp.style.height = "auto";
    scrollChatBottom(true);
  }
}

function triggerNewSession() {
  if (!state.workspaces.length) {
    toast("桌面端暂未共享工作区", "err");
    return;
  }
  if (state.workspaces.length === 1 || state.activeWorkspace) {
    openSession({ sid: null, workspace: state.activeWorkspace || state.workspaces[0].path, title: "新建会话", slot: "hosted", running: false, readonly: false });
    return;
  }
  openWorkspacePickerModal({
    workspaces: state.workspaces,
    currentPath: state.activeWorkspace,
    onPick: (path) => {
      state.activeWorkspace = path;
      renderSessions();
      loadHistory();
      openSession({ sid: null, workspace: path, title: "新建会话", slot: "hosted", running: false, readonly: false });
    },
  });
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
    btn.classList.add("active");
    rec.onresult = (ev) => {
      const t = ev.results?.[0]?.[0]?.transcript || "";
      if (t) {
        const inp = $("composer-input");
        inp.value += (inp.value ? " " : "") + t;
      }
    };
    rec.onend = () => btn.classList.remove("active");
    rec.onerror = () => { btn.classList.remove("active"); toast("语音识别失败", "err"); };
    try {
      rec.start();
    } catch (e) {
      btn.classList.remove("active");
      toast(`无法启动语音识别：${e.message || e}`, "err");
    }
  });
}

function bindEvents() {
  hydrateIcons();

  document.querySelectorAll(".tab-btn, .seg-btn").forEach((b) => {
    b.addEventListener("click", () => switchTab(b.dataset.tab));
  });
  document.querySelectorAll("[data-theme-opt]").forEach((btn) => {
    btn.addEventListener("click", () => applyTheme(btn.getAttribute("data-theme-opt")));
  });

  $("btn-toggle-sidebar").addEventListener("click", () => {
    $("app").classList.toggle("sidebar-collapsed");
  });
  $("btn-refresh").addEventListener("click", refreshAll);
  $("btn-reload-sessions").addEventListener("click", refreshAll);
  $("btn-new-session").addEventListener("click", triggerNewSession);
  $("btn-sb-new").addEventListener("click", triggerNewSession);
  $("sb-ws-select").addEventListener("change", (e) => {
    state.activeWorkspace = e.target.value;
    renderSessions();
    loadHistory();
  });

  $("btn-send").addEventListener("click", () => submitComposer(false));
  $("btn-steer").addEventListener("click", () => submitComposer(true));
  $("btn-interrupt").addEventListener("click", () => sendOp({ type: "interrupt" }));
  $("btn-compact").addEventListener("click", () => sendOp({ type: "compact", instructions: null }));
  $("btn-rename").addEventListener("click", () => {
    if (!canWrite() || !state.activeSession) return;
    openPromptModal({
      title: "重命名会话",
      description: "输入新的会话标题，将实时同步到桌面端。",
      initialValue: state.activeSession.title || "",
      placeholder: "输入标题…",
      confirmText: "保存",
      onConfirm: (nextTitle) => sendOp({ type: "rename_session", title: nextTitle }),
    });
  });
  $("btn-perm-mode").addEventListener("click", () => {
    if (!canWrite()) return;
    const order = ["auto", "prompt", "plan"];
    const next = order[(order.indexOf(state.permissionMode) + 1) % order.length];
    sendOp({ type: "set_permission_mode", mode: next });
  });

  $("composer-input").addEventListener("input", (e) => {
    e.target.style.height = "auto";
    e.target.style.height = `${Math.min(148, e.target.scrollHeight)}px`;
  });
  $("composer-input").addEventListener("keydown", (e) => {
    if (e.key === "Enter" && !e.shiftKey && !e.isComposing) {
      e.preventDefault();
      submitComposer(false);
    }
  });

  const chatScroll = $("chat-scroll");
  chatScroll.addEventListener("scroll", () => {
    const gap = chatScroll.scrollHeight - chatScroll.scrollTop - chatScroll.clientHeight;
    state.stickBottom = gap < 90;
    $("btn-scroll-bottom").classList.toggle("hidden", state.stickBottom);
  });
  $("btn-scroll-bottom").addEventListener("click", () => {
    state.stickBottom = true;
    scrollChatBottom(true);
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

  const doLogout = async () => {
    await apiPost("/mobile/api/logout", {}).catch(() => {});
    closeSessionWs();
    wsCtrl.closePty();
    showAuthModal(true);
  };
  $("btn-logout").addEventListener("click", doLogout);
  $("btn-logout-sb").addEventListener("click", doLogout);

  const openQr = () => {
    const shareUrl = `${location.origin}/mobile`;
    $("qr-img").src = `/mobile/api/qr.svg?url=${encodeURIComponent(shareUrl)}`;
    $("qr-url-text").textContent = shareUrl;
    $("qr-modal").classList.remove("hidden");
  };
  $("btn-qr").addEventListener("click", openQr);
  $("btn-qr-sb").addEventListener("click", openQr);
  $("btn-qr-close").addEventListener("click", () => $("qr-modal").classList.add("hidden"));
  $("qr-modal").addEventListener("click", (e) => {
    if (e.target === $("qr-modal")) $("qr-modal").classList.add("hidden");
  });
  $("btn-qr-copy").addEventListener("click", () => copyToClipboard(`${location.origin}/mobile`, toast));

  window.addEventListener("resize", () => {
    if (isDesktop() && state.activeTab === "sessions") switchTab("chat");
    syncSegIndicator(document.querySelector(".seg-nav"));
  });

  if (window.visualViewport) {
    window.visualViewport.addEventListener("resize", () => {
      if (state.activeTab === "chat" && state.stickBottom) scrollChatBottom(true);
    });
  }
}

initTheme();
bindEvents();
initVoice();
if (isDesktop()) switchTab("chat");
requestAnimationFrame(() => syncSegIndicator(document.querySelector(".seg-nav")));
refreshAll();
