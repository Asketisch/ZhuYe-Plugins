// Custom in-app modals replacing native browser prompt() dialogs.

import { el } from "/mobile/chat_items.js";
import { icon } from "/mobile/icons.js";

export function openPromptModal({ title, description = "", initialValue = "", placeholder = "", confirmText = "确定", onConfirm }) {
  const root = document.getElementById("modal-root");
  const input = el("input", { class: "field", type: "text", placeholder });
  input.value = initialValue;

  const close = () => {
    root.replaceChildren();
    document.removeEventListener("keydown", onKey);
  };
  const onKey = (e) => {
    if (e.key === "Escape") close();
  };
  const form = el("form", { class: "stack-form" },
    input,
    el("div", { class: "modal-actions" },
      el("button", { class: "btn btn-ghost", type: "button", text: "取消", onClick: close }),
      el("button", { class: "btn btn-cta", type: "submit", text: confirmText })
    )
  );
  form.addEventListener("submit", (e) => {
    e.preventDefault();
    const val = input.value.trim();
    if (!val) return;
    close();
    onConfirm(val);
  });

  const card = el(
    "div",
    { class: "modal-card", role: "dialog", "aria-modal": "true" },
    el("div", { class: "modal-head" },
      el("h2", { text: title }),
      el("button", { class: "icon-btn", type: "button", "aria-label": "关闭", onClick: close }, icon("x"))
    ),
    description ? el("p", { text: description }) : null,
    form
  );

  const overlay = el("div", { class: "modal" }, card);
  overlay.addEventListener("click", (e) => {
    if (e.target === overlay) close();
  });

  document.addEventListener("keydown", onKey);
  root.replaceChildren(overlay);
  requestAnimationFrame(() => {
    input.focus();
    input.select();
  });
}

export function openWorkspacePickerModal({ workspaces, currentPath, onPick }) {
  const root = document.getElementById("modal-root");
  const close = () => {
    root.replaceChildren();
    document.removeEventListener("keydown", onKey);
  };
  const onKey = (e) => {
    if (e.key === "Escape") close();
  };

  const list = el(
    "div",
    { class: "session-list" },
    ...workspaces.map((w) =>
      el(
        "button",
        {
          class: `session-card${w.path === currentPath ? " selected" : ""}`,
          type: "button",
          onClick: () => { close(); onPick(w.path); },
        },
        el("div", { class: "session-card-top" },
          el("div", { class: "row-gap" }, icon("workspace", "ico-sm ico-dir"), el("span", { class: "session-title", text: w.label || w.path }))
        ),
        el("div", { class: "session-meta mono", text: w.path })
      )
    )
  );

  const card = el(
    "div",
    { class: "modal-card", role: "dialog", "aria-modal": "true" },
    el("div", { class: "modal-head" },
      el("h2", { text: "选择工作区新建会话" }),
      el("button", { class: "icon-btn", type: "button", "aria-label": "关闭", onClick: close }, icon("x"))
    ),
    workspaces.length ? list : el("p", { text: "桌面端暂未共享工作区。" })
  );

  const overlay = el("div", { class: "modal" }, card);
  overlay.addEventListener("click", (e) => { if (e.target === overlay) close(); });
  document.addEventListener("keydown", onKey);
  root.replaceChildren(overlay);
}
