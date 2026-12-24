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

export function extractTextFromContent(content) {
  if (typeof content === "string") return content;
  if (Array.isArray(content)) {
    return content
      .map((b) => (typeof b === "string" ? b : (b.text || (b.type === "image" ? "[图片]" : ""))))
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

function summarizeToolArgs(args) {
  if (!args) return "";
  let obj = args;
  if (typeof args === "string") {
    try { obj = JSON.parse(args); } catch (_) { return args.replace(/\s+/g, " ").slice(0, 90); }
  }
  if (typeof obj !== "object" || obj === null) return String(obj).slice(0, 90);
  const pick = obj.command || obj.cmd || obj.path || obj.file_path || obj.filePath || obj.query || obj.pattern || obj.url || obj.target;
  if (pick) return String(pick).replace(/\s+/g, " ").slice(0, 96);
  const keys = Object.keys(obj);
  if (!keys.length) return "";
  return `${keys[0]}=${String(obj[keys[0]]).replace(/\s+/g, " ").slice(0, 60)}`;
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

export function createThinkingCard(initialText = "", isLive = false) {
  let raw = initialText || "";
  let userPinned = false;
  const startedAt = Date.now();
  const label = el("span", {
    class: isLive ? "shimmer-text" : "",
    text: isLive ? "思考中…" : "思考过程",
  });
  const spinnerSlot = el("span", { class: `row-gap${isLive ? "" : " hidden"}` },
    createThinkingSpinner(),
    createPixelTwinkle()
  );
  const doneIcon = el("span", { class: isLive ? "hidden" : "row-gap" }, icon("check", "ico-sm"));
  const summary = el("summary", null,
    icon("chevronRight", "chev ico-sm"),
    spinnerSlot,
    doneIcon,
    label
  );
  const body = el("div", { class: "think-body", text: raw });
  const details = el("details", { class: "think-card", open: isLive }, summary, body);

  summary.addEventListener("click", () => {
    userPinned = true;
  });

  let timer = null;
  if (isLive) {
    timer = setInterval(() => {
      const sec = ((Date.now() - startedAt) / 1000).toFixed(1);
      label.textContent = `思考中 · ${sec}s`;
    }, 300);
  }

  return {
    el: details,
    appendDelta(delta) {
      raw += delta || "";
      body.textContent = raw;
      body.scrollTop = body.scrollHeight;
    },
    finish() {
      if (timer) { clearInterval(timer); timer = null; }
      spinnerSlot.classList.add("hidden");
      doneIcon.classList.remove("hidden");
      label.classList.remove("shimmer-text");
      const sec = ((Date.now() - startedAt) / 1000).toFixed(1);
      label.textContent = Number(sec) >= 0.5 ? `思考过程 · ${sec}s` : "思考过程";
      if (!userPinned) details.open = false;
    },
    collapseIfUnpinned() {
      if (!userPinned) details.open = false;
    },
  };
}

export function createToolCard({ toolName, args, phase = "running", elapsedMs = null, output = null, isError = false, onCopy }) {
  const safeName = toolName || "tool";
  const argPreview = summarizeToolArgs(args);
  let detailText = output !== null && output !== undefined
    ? extractTextFromContent(output)
    : (args ? extractTextFromContent(args) : "");

  const stateSlot = el("span", { class: "tool-state" });
  const nameEl = el("span", { class: "tool-name", text: safeName });
  const argEl = el("span", { class: "tool-arg-preview", text: argPreview });
  const elapsedEl = el("span", { class: "tool-elapsed", text: elapsedMs !== null ? `${elapsedMs}ms` : "" });
  const chev = icon("chevronRight", "chev ico-sm");

  const summary = el(
    "summary",
    null,
    el("div", { class: "tool-left" }, stateSlot, nameEl, argEl),
    el("div", { class: "tool-right" }, elapsedEl, chev)
  );

  const detailLabel = el("span", { text: output !== null ? "输出" : "参数" });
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
    { class: `tool-card${isError ? " is-error" : ""}` },
    summary,
    el("div", { class: "tool-detail" },
      el("div", { class: "tool-detail-bar" }, detailLabel, copyBtn),
      pre
    )
  );

  function setStatus(nextPhase, err, ms) {
    stateSlot.className = "tool-state";
    details.classList.toggle("is-error", Boolean(err));
    if (nextPhase === "running") {
      stateSlot.classList.add("run");
      stateSlot.replaceChildren(icon("loader", "ico-sm spin"));
    } else if (err) {
      stateSlot.classList.add("err");
      stateSlot.replaceChildren(icon("x", "ico-sm"));
    } else {
      stateSlot.classList.add("ok");
      stateSlot.replaceChildren(icon("check", "ico-sm"));
    }
    if (ms !== null && ms !== undefined) {
      if (nextPhase === "done") {
        animateNumber(elapsedEl, ms, { duration: 360, format: (v) => `${Math.round(v)}ms` });
      } else {
        elapsedEl.textContent = `${ms}ms`;
      }
    }
  }

  setStatus(phase, isError, elapsedMs);

  return {
    el: details,
    appendOutputDelta(delta) {
      detailText += delta || "";
      detailLabel.textContent = "输出";
      pre.textContent = detailText;
    },
    complete({ output: nextOut, isError: err, elapsedMs: ms }) {
      if (nextOut !== undefined && nextOut !== null) {
        detailText = extractTextFromContent(nextOut);
        detailLabel.textContent = err ? "错误输出" : "输出";
        renderFormattedPre(pre, detailText);
      }
      // Keep original tool name & target preview intact!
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
