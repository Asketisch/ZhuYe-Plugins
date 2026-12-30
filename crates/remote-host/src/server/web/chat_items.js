// Chat message, thinking trace, tool timeline, approval dock, and turn navigator renderers.

import { highlightToFragment } from "/mobile/highlight.js";
import { icon } from "/mobile/icons.js";
import { renderMarkdownInto } from "/mobile/markdown.js";
import { animateNumber, createPixelTwinkle, createThinkingSpinner } from "/mobile/motion.js";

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

const SYSTEM_REMINDER_RE = /<system-reminder>[\s\S]*?<\/system-reminder>/gi;
const LEGACY_GOAL_DIRECT_WAKE =
  "继续推进并执行当前目标（上一轮校验尚未达成目标，请基于事实状态继续完成改动与验证）。";
const LEGACY_GOAL_QUEUE_WAKE = "继续推进当前目标(队列 goal 续跑)。";
const LEGACY_GOAL_PREFIX = "[goal continuation] Continue working toward the active goal.";

export function hasGoalContinuationMarker(text) {
  const raw = String(text || "");
  const trimmed = raw.trim();
  return (
    trimmed === LEGACY_GOAL_DIRECT_WAKE ||
    trimmed === LEGACY_GOAL_QUEUE_WAKE ||
    trimmed.startsWith(LEGACY_GOAL_PREFIX) ||
    raw.includes(LEGACY_GOAL_PREFIX) ||
    raw.includes(LEGACY_GOAL_DIRECT_WAKE) ||
    raw.includes(LEGACY_GOAL_QUEUE_WAKE)
  );
}

export function stripInjectedSystemBlocks(text) {
  const raw = String(text || "");
  let stripped = raw.includes("<system-reminder>") || raw.includes("<SYSTEM-REMINDER>")
    ? raw.replace(SYSTEM_REMINDER_RE, "")
    : raw;
  // 若存在未闭合的 <system-reminder> 尾段，裁剪至标签起点，避免内部指令泄露到气泡。
  const unclosedIdx = stripped.toLowerCase().indexOf("<system-reminder>");
  if (unclosedIdx >= 0) {
    stripped = stripped.slice(0, unclosedIdx);
  }
  const cleaned = stripped.trim();
  if (!cleaned) return "";
  if (
    cleaned === LEGACY_GOAL_DIRECT_WAKE ||
    cleaned === LEGACY_GOAL_QUEUE_WAKE ||
    cleaned.startsWith(LEGACY_GOAL_PREFIX)
  ) {
    return "";
  }
  return cleaned;
}

export function extractTextFromContent(content) {
  if (typeof content === "string") return content;
  if (Array.isArray(content)) {
    return content
      .map((b) => {
        if (typeof b === "string") return b;
        if (!b || typeof b !== "object") return "";
        if (typeof b.text === "string") return b.text;
        if (typeof b.unified_diff === "string") return b.unified_diff;
        if (b.type === "image") return "[图片]";
        return "";
      })
      .filter(Boolean)
      .join("\n");
  }
  if (content === null || content === undefined) return "";
  try {
    return JSON.stringify(content, null, 2);
  } catch (_) {
    return String(content);
  }
}

export async function copyToClipboard(text, toastFn) {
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
    if (toastFn) toastFn("已复制到剪贴板", "ok");
    return true;
  } catch (_) {
    if (toastFn) toastFn("请长按手动复制", "err");
    return false;
  }
}

const SHELL_TOOL_NAMES = new Set([
  "bash",
  "shell",
  "sh",
  "zsh",
  "cmd",
  "powershell",
  "exec_command",
]);

function summarizeToolArgs(args) {
  if (!args) return "";
  let obj = args;
  if (typeof args === "string") {
    try { obj = JSON.parse(args); } catch (_) { return args.replace(/\s+/g, " ").trim().slice(0, 88); }
  }
  if (typeof obj !== "object" || obj === null) return String(obj).slice(0, 88);
  const pick = obj.command || obj.cmd || obj.path || obj.file_path || obj.filePath || obj.query || obj.pattern || obj.url || obj.target;
  if (pick) return String(pick).replace(/\s+/g, " ").trim().slice(0, 96);
  const keys = Object.keys(obj);
  if (!keys.length) return "";
  return `${keys[0]}=${String(obj[keys[0]]).replace(/\s+/g, " ").trim().slice(0, 60)}`;
}

function formatDurationMs(ms) {
  if (ms === null || ms === undefined || Number.isNaN(Number(ms))) return "";
  const n = Math.max(0, Number(ms));
  if (n >= 1000) return `${(n / 1000).toFixed(1)}s`;
  return `${Math.round(n)}ms`;
}

function looksLikeDiff(text) {
  return /^(diff --git |@@ |---\s|\+\+\+\s)/m.test(text);
}

function renderFormattedPre(pre, text) {
  const s = String(text || "");
  if (looksLikeDiff(s)) {
    pre.replaceChildren(highlightToFragment(s, "diff"));
    return;
  }
  const trimmed = s.trim();
  if ((trimmed.startsWith("{") && trimmed.endsWith("}")) || (trimmed.startsWith("[") && trimmed.endsWith("]"))) {
    try {
      const pretty = JSON.stringify(JSON.parse(trimmed), null, 2);
      pre.replaceChildren(highlightToFragment(pretty, "json"));
      return;
    } catch (_) {}
  }
  pre.textContent = s;
}

export function createUserTurn(text, isSteer = false, turnIdx = 0) {
  const bubble = el("div", {
    class: `msg-user-bubble${isSteer ? " steer-tag" : ""}`,
    text,
  });
  return el("div", { class: "msg-turn-user", "data-turn-idx": String(turnIdx) }, bubble);
}

export function createAssistantTurn(initialText, { streaming = false, onCopy } = {}) {
  let raw = initialText || "";
  const body = el("div", { class: `md-body${streaming ? " stream-cursor" : ""}` });
  if (raw) renderMarkdownInto(body, raw);

  const copyBtn = el(
    "button",
    {
      class: "msg-action-btn",
      type: "button",
      title: "复制回复原文",
      onClick: async () => {
        const ok = onCopy ? await onCopy(raw) : await copyToClipboard(raw);
        if (ok) {
          copyBtn.classList.add("copied");
          copyBtn.replaceChildren(icon("check"), el("span", { text: "已复制" }));
          setTimeout(() => {
            copyBtn.classList.remove("copied");
            copyBtn.replaceChildren(icon("copy"), el("span", { text: "复制" }));
          }, 1400);
        }
      },
    },
    icon("copy"),
    el("span", { text: "复制" })
  );
  const actions = el("div", { class: `msg-assistant-actions${streaming ? " hidden" : ""}` }, copyBtn);
  const wrap = el("div", { class: "msg-assistant-wrap" }, body, actions);

  let rafId = null;
  const flush = () => {
    rafId = null;
    renderMarkdownInto(body, raw);
  };

  return {
    el: wrap,
    setText(next, isStreaming = false) {
      raw = next || "";
      body.classList.toggle("stream-cursor", isStreaming);
      actions.classList.toggle("hidden", isStreaming || !raw.trim());
      if (isStreaming) {
        if (!rafId) rafId = requestAnimationFrame(flush);
      } else {
        if (rafId) { cancelAnimationFrame(rafId); rafId = null; }
        renderMarkdownInto(body, raw);
      }
    },
    appendDelta(delta) {
      raw += delta || "";
      body.classList.add("stream-cursor");
      actions.classList.add("hidden");
      if (!rafId) rafId = requestAnimationFrame(flush);
    },
    finish() {
      if (rafId) { cancelAnimationFrame(rafId); rafId = null; }
      body.classList.remove("stream-cursor");
      renderMarkdownInto(body, raw);
      actions.classList.toggle("hidden", !raw.trim());
    },
    getText() {
      return raw;
    },
  };
}

export function createThinkingCard(initialText = "", isLive = false, { nested = false, onUpdate } = {}) {
  let raw = initialText || "";
  let userPinned = false;
  let live = Boolean(isLive);
  let elapsedSec = null;
  const startedAt = Date.now();
  const label = el("span", {
    class: live ? "shimmer-text" : "",
    text: live ? "思考中…" : "思考过程",
  });
  const spinnerSlot = el("span", { class: `row-gap${live ? "" : " hidden"}` },
    createThinkingSpinner(),
    createPixelTwinkle()
  );
  const doneIcon = el("span", { class: live ? "hidden" : "row-gap" }, icon("check", "ico-sm"));
  const summary = el("summary", null,
    icon("chevronRight", "chev ico-sm"),
    spinnerSlot,
    doneIcon,
    label
  );
  const body = el("div", { class: "think-body", text: raw });
  const details = el(
    "details",
    { class: nested ? "activity-step think-step" : "think-card", open: live && !nested },
    summary,
    body
  );

  summary.addEventListener("click", () => {
    userPinned = true;
  });

  let timer = null;
  if (live) {
    timer = setInterval(() => {
      if (!live) {
        clearInterval(timer);
        timer = null;
        return;
      }
      const sec = ((Date.now() - startedAt) / 1000).toFixed(1);
      elapsedSec = Number(sec);
      label.textContent = `思考中 · ${sec}s`;
      if (onUpdate) onUpdate();
    }, 300);
  }

  function finish() {
    if (!live && !timer) {
      if (!userPinned) details.open = false;
      return;
    }
    live = false;
    if (timer) { clearInterval(timer); timer = null; }
    spinnerSlot.classList.add("hidden");
    doneIcon.classList.remove("hidden");
    label.classList.remove("shimmer-text");
    const sec = ((Date.now() - startedAt) / 1000).toFixed(1);
    elapsedSec = Number(sec);
    label.textContent = elapsedSec >= 0.5 ? `思考过程 · ${sec}s` : "思考过程";
    if (!userPinned) details.open = false;
    if (onUpdate) onUpdate();
  }

  return {
    el: details,
    isLive: () => live,
    getElapsedLabel: () => (live ? `${((Date.now() - startedAt) / 1000).toFixed(1)}s` : (elapsedSec && elapsedSec >= 0.5 ? `${elapsedSec.toFixed(1)}s` : "")),
    appendDelta(delta) {
      raw += delta || "";
      body.textContent = raw;
      body.scrollTop = body.scrollHeight;
      if (onUpdate) onUpdate();
    },
    finish,
    collapseIfUnpinned() {
      // 修复原因/依据：进入工具调用等下一阶段时必须停止思考定时器，避免出现“思考中 · 71.1s”持续空转。
      finish();
    },
  };
}

export function createActivityGroup({ live = false, onCopy } = {}) {
  let active = Boolean(live);
  let userPinned = false;
  let thinkingSteps = [];
  let toolSteps = [];

  const statusSlot = el("span", { class: "activity-status" });
  const titleEl = el("span", { class: "activity-title", text: active ? "正在处理…" : "执行过程" });
  const errPill = el("span", { class: "activity-err-pill hidden" });
  const countPill = el("span", { class: "activity-count-pill" });
  const elapsedEl = el("span", { class: "activity-elapsed" });
  const chev = icon("chevronRight", "chev ico-sm");

  const summary = el(
    "summary",
    { class: "activity-summary" },
    el("div", { class: "activity-left" }, chev, statusSlot, titleEl, errPill),
    el("div", { class: "activity-right" }, elapsedEl, countPill)
  );
  const body = el("div", { class: "activity-body" });
  // 默认收拢为紧凑单行摘要条，避免长工具流与思考链刷屏。
  const details = el("details", { class: "activity-group" }, summary, body);

  summary.addEventListener("click", () => {
    userPinned = true;
  });

  function formatRunningText() {
    const runningTool = [...toolSteps].reverse().find((s) => s.getPhase() === "running");
    if (runningTool) {
      const name = runningTool.getToolName();
      const prev = runningTool.getArgPreview();
      if (!prev) return `正在执行 · ${name}`;
      if (SHELL_TOOL_NAMES.has(name.toLowerCase())) return `正在执行 · ${prev}`;
      return `正在执行 · ${name}: ${prev}`;
    }
    const runningThink = [...thinkingSteps].reverse().find((s) => s.isLive());
    if (runningThink) {
      const dur = runningThink.getElapsedLabel();
      return dur ? `思考中 · ${dur}` : "思考中…";
    }
    return "正在处理…";
  }

  function formatCompletedText(totalTools, totalThink) {
    if (totalTools === 0) {
      return totalThink > 1 ? `已思考 ${totalThink} 次` : "思考过程";
    }
    const counts = new Map();
    for (const step of toolSteps) {
      const nm = step.getToolName() || "tool";
      counts.set(nm, (counts.get(nm) || 0) + 1);
    }
    const entries = Array.from(counts.entries());
    const head = entries
      .slice(0, 3)
      .map(([nm, cnt]) => (cnt > 1 ? `${nm} ×${cnt}` : nm))
      .join(", ");
    const rest = entries.length > 3 ? ` +${entries.length - 3}` : "";
    const thinkSuffix = totalThink > 0 ? ` · 含 ${totalThink} 次思考` : "";
    return `已执行 ${totalTools} 步 · ${head}${rest}${thinkSuffix}`;
  }

  function refresh() {
    const totalTools = toolSteps.length;
    const totalThink = thinkingSteps.length;
    const totalSteps = totalTools + totalThink;
    const errors = toolSteps.filter((s) => s.isError()).length;
    const hasRunning =
      active ||
      toolSteps.some((s) => s.getPhase() === "running") ||
      thinkingSteps.some((s) => s.isLive());

    let totalMs = 0;
    let hasMs = false;
    for (const step of toolSteps) {
      const ms = step.getElapsedMs();
      if (ms !== null && ms !== undefined) {
        totalMs += ms;
        hasMs = true;
      }
    }

    details.classList.toggle("is-running", hasRunning);
    details.classList.toggle("has-error", errors > 0);
    statusSlot.className = "activity-status";
    if (hasRunning) {
      statusSlot.classList.add("run");
      statusSlot.replaceChildren(icon("loader", "ico-sm spin"));
      titleEl.textContent = formatRunningText();
      titleEl.classList.add("shimmer-text");
    } else if (errors > 0) {
      statusSlot.classList.add("err");
      statusSlot.replaceChildren(icon("alert", "ico-sm"));
      titleEl.textContent = formatCompletedText(totalTools, totalThink);
      titleEl.classList.remove("shimmer-text");
    } else {
      statusSlot.classList.add("ok");
      statusSlot.replaceChildren(icon("check", "ico-sm"));
      titleEl.textContent = formatCompletedText(totalTools, totalThink);
      titleEl.classList.remove("shimmer-text");
    }

    if (errors > 0) {
      errPill.textContent = `${errors} 失败`;
      errPill.classList.remove("hidden");
    } else {
      errPill.classList.add("hidden");
    }
    countPill.textContent = totalSteps > 1 ? `${totalSteps} 项` : "";
    elapsedEl.textContent = hasMs ? formatDurationMs(totalMs) : "";
  }

  refresh();

  return {
    el: details,
    addThinking(initialText = "", isStepLive = false) {
      const tc = createThinkingCard(initialText, isStepLive, { nested: true, onUpdate: refresh });
      thinkingSteps.push(tc);
      body.appendChild(tc.el);
      refresh();
      return tc;
    },
    addTool(opts) {
      const card = createToolCard({ ...opts, nested: true, onCopy: opts.onCopy || onCopy, onUpdate: refresh });
      toolSteps.push(card);
      body.appendChild(card.el);
      refresh();
      return card;
    },
    finish({ finishRunningTools = false } = {}) {
      active = false;
      for (const tc of thinkingSteps) tc.finish();
      if (finishRunningTools) {
        for (const s of toolSteps) {
          if (s.getPhase() === "running") {
            s.complete({ isError: s.isError(), elapsedMs: s.getElapsedMs() });
          }
        }
      }
      if (!userPinned) details.open = false;
      refresh();
    },
    refresh,
  };
}

export function createToolCard({ toolName, args, phase = "running", elapsedMs = null, output = null, isError = false, nested = false, onCopy, onUpdate }) {
  const safeName = toolName || "tool";
  let curPhase = phase;
  let curError = Boolean(isError);
  let curElapsedMs = elapsedMs;
  let rawArgs = args !== null && args !== undefined ? (typeof args === "string" ? args : extractTextFromContent(args)) : "";
  let argPreview = summarizeToolArgs(args);
  let hasOutput = output !== null && output !== undefined && extractTextFromContent(output) !== "";
  let detailText = hasOutput ? extractTextFromContent(output) : rawArgs;

  const stateSlot = el("span", { class: "tool-state" });
  const nameEl = el("span", { class: "tool-name", text: safeName });
  const argEl = el("span", { class: "tool-arg-preview", text: argPreview });
  const elapsedEl = el("span", { class: "tool-elapsed", text: elapsedMs !== null && elapsedMs !== undefined ? formatDurationMs(elapsedMs) : "" });
  const chev = icon("chevronRight", "chev ico-sm");

  const summary = el(
    "summary",
    null,
    el("div", { class: "tool-left" }, stateSlot, nameEl, argEl),
    el("div", { class: "tool-right" }, elapsedEl, chev)
  );

  const detailLabel = el("span", { text: hasOutput ? (curError ? "错误输出" : "输出") : "参数" });
  const copyBtn = el(
    "button",
    {
      class: "code-act-btn",
      type: "button",
      onClick: () => (onCopy ? onCopy(detailText) : copyToClipboard(detailText)),
    },
    icon("copy"),
    el("span", { text: "复制" })
  );
  const pre = el("pre");
  renderFormattedPre(pre, detailText);

  const details = el(
    "details",
    { class: `${nested ? "activity-step tool-step" : "tool-card"}${curError ? " is-error" : ""}` },
    summary,
    el("div", { class: "tool-detail" },
      el("div", { class: "tool-detail-bar" }, detailLabel, copyBtn),
      pre
    )
  );

  function setStatus(nextPhase, err, ms) {
    curPhase = nextPhase;
    curError = Boolean(err);
    if (ms !== null && ms !== undefined) curElapsedMs = ms;
    stateSlot.className = "tool-state";
    details.classList.toggle("is-error", curError);
    if (nextPhase === "running") {
      stateSlot.classList.add("run");
      stateSlot.replaceChildren(icon("loader", "ico-sm spin"));
    } else if (curError) {
      stateSlot.classList.add("err");
      stateSlot.replaceChildren(icon("x", "ico-sm"));
    } else {
      stateSlot.classList.add("ok");
      stateSlot.replaceChildren(icon("check", "ico-sm"));
    }
    if (ms !== null && ms !== undefined) {
      if (nextPhase === "done" && Number(ms) < 1000 && !nested) {
        animateNumber(elapsedEl, ms, { duration: 360, format: (v) => `${Math.round(v)}ms` });
      } else {
        elapsedEl.textContent = formatDurationMs(ms);
      }
    }
    if (onUpdate) onUpdate();
  }

  setStatus(phase, isError, elapsedMs);

  return {
    el: details,
    getPhase: () => curPhase,
    getToolName: () => safeName,
    getArgPreview: () => argPreview,
    isError: () => curError,
    getElapsedMs: () => curElapsedMs,
    appendArgsDelta(delta) {
      rawArgs += delta || "";
      argPreview = summarizeToolArgs(rawArgs);
      argEl.textContent = argPreview;
      if (!hasOutput) {
        detailText = rawArgs;
        detailLabel.textContent = "参数";
        pre.textContent = detailText;
      }
      if (onUpdate) onUpdate();
    },
    appendOutputDelta(delta) {
      if (!hasOutput) {
        hasOutput = true;
        detailText = "";
      }
      detailText += delta || "";
      detailLabel.textContent = "输出";
      pre.textContent = detailText;
    },
    complete({ output: nextOut, isError: err, elapsedMs: ms }) {
      if (nextOut !== undefined && nextOut !== null) {
        const rendered = extractTextFromContent(nextOut);
        if (rendered !== "" || !hasOutput) {
          hasOutput = rendered !== "";
          detailText = hasOutput ? rendered : rawArgs;
          detailLabel.textContent = hasOutput ? (err ? "错误输出" : "输出") : "参数";
          renderFormattedPre(pre, detailText);
        }
      }
      // 保留原始工具名与参数摘要预览
      setStatus("done", err, ms);
    },
  };
}

function riskBadge(risk) {
  const r = String(risk || "").toLowerCase();
  if (r === "high") return el("span", { class: "risk-pill risk-high", text: "高风险" });
  if (r === "medium") return el("span", { class: "risk-pill risk-medium", text: "中风险" });
  if (r === "low") return el("span", { class: "risk-pill risk-low", text: "低风险" });
  return null;
}

export function renderPendingDock(dockEl, pendingMap, { writable, sendOp }) {
  dockEl.replaceChildren();
  for (const p of pendingMap.values()) {
    const reqId = p.request_id;
    const kind = p.kind || {};
    const payload = p.payload || {};
    const card = el("div", { class: "pending-card" });

    if (kind.type === "tool" || kind.type === "hook") {
      const label = kind.type === "tool" ? `工具审批 · ${kind.tool_name || "tool"}` : `Hook 审批 · ${kind.hook_name || "hook"}`;
      const reasonInput = el("input", { class: "field", type: "text", placeholder: "拒绝原因（可选）" });
      const bodyPre = el("pre", { class: "pending-body" });
      renderFormattedPre(bodyPre, extractTextFromContent(payload.args || payload.decision_preview || p.summary || ""));
      card.appendChild(el("div", { class: "pending-head" }, icon("shield", "ico-sm"), el("span", { text: label }), riskBadge(kind.risk || payload.risk || p.risk)));
      card.appendChild(bodyPre);
      if (writable) {
        card.appendChild(reasonInput);
        const mkOp = (decision) => (kind.type === "tool"
          ? { type: "tool_approval", id: reqId, decision }
          : { type: "hook_approval", id: reqId, decision });
        card.appendChild(
          el("div", { class: "pending-actions" },
            el("button", { class: "btn btn-cta btn-sm", type: "button", text: "批准一次", onClick: () => sendOp(mkOp("approve")) }),
            el("button", { class: "btn btn-sm", type: "button", text: "本会话允许", onClick: () => sendOp(mkOp("approve_for_session")) }),
            el("button", {
              class: "btn btn-danger btn-sm",
              type: "button",
              text: "拒绝",
              onClick: () => sendOp(mkOp({ deny: { reason: reasonInput.value.trim() || "用户在移动端拒绝" } })),
            }),
            el("span", { class: "kbd-hint desktop-only", text: "Esc / Ctrl+↵" })
          )
        );
      }
    } else if (kind.type === "plan") {
      const planId = kind.plan_id || reqId;
      const body = el("div", { class: "pending-body" });
      renderMarkdownInto(body, payload.markdown || payload.task || p.summary || "");
      card.appendChild(el("div", { class: "pending-head" }, icon("sparkles", "ico-sm"), el("span", { text: "计划审批" })));
      card.appendChild(body);
      if (writable) {
        card.appendChild(
          el("div", { class: "pending-actions" },
            el("button", { class: "btn btn-cta btn-sm", type: "button", text: "自动执行", onClick: () => sendOp({ type: "plan_approval", id: planId, choice: "auto_mode" }) }),
            el("button", { class: "btn btn-sm", type: "button", text: "逐项确认", onClick: () => sendOp({ type: "plan_approval", id: planId, choice: "manual_approve" }) }),
            el("button", { class: "btn btn-warn btn-sm", type: "button", text: "退回修订", onClick: () => sendOp({ type: "plan_approval", id: planId, choice: "revise" }) })
          )
        );
      }
    } else if (kind.type === "question") {
      const questions = payload.questions || [];
      const selections = questions.map(() => ({ selected: new Set(), custom: "" }));
      card.appendChild(el("div", { class: "pending-head" }, icon("alert", "ico-sm"), el("span", { text: "需要确认选项" })));
      questions.forEach((q, qi) => {
        const g = el("div", { class: "q-group" },
          el("div", { class: "q-prompt", text: `${q.header ? `[${q.header}] ` : ""}${q.question || ""}` })
        );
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
        const customIn = el("input", { class: "field", type: "text", placeholder: "自定义补充（可选）" });
        customIn.addEventListener("input", () => { selections[qi].custom = customIn.value; });
        g.appendChild(customIn);
        card.appendChild(g);
      });
      if (writable) {
        card.appendChild(
          el("div", { class: "pending-actions" },
            el("button", {
              class: "btn btn-cta btn-sm",
              type: "button",
              text: "提交回答",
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
              class: "btn btn-sm",
              type: "button",
              text: "跳过",
              onClick: () => sendOp({
                type: "ask_user_question_response",
                id: reqId,
                answers: { answers: questions.map(() => ({ selected: [], custom: null })) },
              }),
            })
          )
        );
      }
    } else if (kind.type === "ask_user") {
      const inp = el("input", { class: "field", type: payload.secret ? "password" : "text", placeholder: payload.placeholder || "输入回复…" });
      card.appendChild(el("div", { class: "pending-head" }, icon("chat", "ico-sm"), el("span", { text: "需要补充输入" })));
      card.appendChild(el("div", { class: "pending-body", text: payload.prompt || p.summary || "" }));
      if (writable) {
        card.appendChild(inp);
        card.appendChild(
          el("div", { class: "pending-actions" },
            el("button", { class: "btn btn-cta btn-sm", type: "button", text: "发送", onClick: () => sendOp({ type: "ask_user_input_response", id: reqId, text: inp.value }) }),
            el("button", { class: "btn btn-sm", type: "button", text: "取消", onClick: () => sendOp({ type: "ask_user_input_response", id: reqId, text: "" }) })
          )
        );
      }
    } else if (kind.type === "mcp_elicitation") {
      card.appendChild(el("div", { class: "pending-head" }, icon("wrench", "ico-sm"), el("span", { text: `MCP 交互 · ${payload.server || ""}` })));
      card.appendChild(el("div", { class: "pending-body", text: payload.message || p.summary || "" }));
      if (writable) {
        card.appendChild(
          el("div", { class: "pending-actions" },
            el("button", { class: "btn btn-cta btn-sm", type: "button", text: "同意", onClick: () => sendOp({ type: "mcp_elicitation_response", id: reqId, action: "accept", content: null }) }),
            el("button", { class: "btn btn-danger btn-sm", type: "button", text: "拒绝", onClick: () => sendOp({ type: "mcp_elicitation_response", id: reqId, action: "decline", content: null }) })
          )
        );
      }
    }
    dockEl.appendChild(card);
  }
}

export function refreshTurnNavigator(navEl, chatTrackEl) {
  const turns = Array.from(chatTrackEl.querySelectorAll(".msg-turn-user"));
  if (turns.length < 2) {
    navEl.replaceChildren();
    return;
  }
  const frag = document.createDocumentFragment();
  turns.slice(-24).forEach((turn, idx) => {
    const snippet = (turn.textContent || "").trim().slice(0, 40) || `第 ${idx + 1} 轮`;
    const btn = el("button", {
      class: `turn-tick${idx === turns.slice(-24).length - 1 ? " active" : ""}`,
      type: "button",
      title: snippet,
      "aria-label": `跳转到：${snippet}`,
      onClick: () => {
        turn.scrollIntoView({ behavior: "smooth", block: "center" });
        const bubble = turn.querySelector(".msg-user-bubble");
        if (bubble) {
          bubble.classList.remove("mtn-flash");
          void bubble.offsetWidth;
          bubble.classList.add("mtn-flash");
        }
        navEl.querySelectorAll(".turn-tick").forEach((n) => n.classList.remove("active"));
        btn.classList.add("active");
      },
    });
    frag.appendChild(btn);
  });
  navEl.replaceChildren(frag);
}
