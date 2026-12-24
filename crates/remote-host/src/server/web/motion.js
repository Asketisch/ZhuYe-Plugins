// 零依赖轻量动效库（受 prefers-reduced-motion 全局守卫，适配严格 CSP script-src 'self'）。
// 融合 Anime.js 核心动效原语（缓动 / 错峰 / 数字滚动 / 字符解码）与 affectUI 标志性微组件。

const REDUCED_MQ =
  typeof window !== "undefined" && window.matchMedia
    ? window.matchMedia("(prefers-reduced-motion: reduce)")
    : null;

export function prefersReducedMotion() {
  return Boolean(REDUCED_MQ && REDUCED_MQ.matches);
}

export function easeOutQuart(t) {
  const x = Math.min(1, Math.max(0, t));
  return 1 - Math.pow(1 - x, 4);
}

export function easeSpringPop(t) {
  const x = Math.min(1, Math.max(0, t));
  const c1 = 1.70158;
  const c3 = c1 + 1;
  return 1 + c3 * Math.pow(x - 1, 3) + c1 * Math.pow(x - 1, 2);
}

/**
 * 列表元素错峰入场动画（Rise + Fade）。
 */
export function staggerReveal(nodes, { stepMs = 34, maxDelayMs = 260, durationMs = 240, y = 6 } = {}) {
  if (!nodes || !nodes.length || prefersReducedMotion()) return;
  Array.from(nodes).forEach((node, idx) => {
    if (!node || typeof node.animate !== "function") return;
    const delay = Math.min(idx * stepMs, maxDelayMs);
    node.animate(
      [
        { opacity: 0, transform: `translateY(${y}px)` },
        { opacity: 1, transform: "translateY(0)" },
      ],
      {
        duration: durationMs,
        delay,
        easing: "cubic-bezier(0.22, 1, 0.36, 1)",
        fill: "both",
      }
    );
  });
}

/**
 * 数字平滑滚动（Number Ticker），自动保持等宽防抖动。
 */
export function animateNumber(node, target, { duration = 420, from = 0, format = (v) => String(Math.round(v)) } = {}) {
  if (!node) return;
  const end = Number(target);
  if (!Number.isFinite(end)) {
    node.textContent = "–";
    return;
  }
  if (prefersReducedMotion() || duration <= 0 || from === end) {
    node.textContent = format(end);
    return;
  }
  const start = performance.now();
  const delta = end - from;
  const tick = (now) => {
    const p = Math.min(1, (now - start) / duration);
    const val = from + delta * easeOutQuart(p);
    node.textContent = format(p >= 1 ? end : val);
    if (p < 1) requestAnimationFrame(tick);
  };
  requestAnimationFrame(tick);
}

/**
 * 字符乱码解码显现（灵感源自 Anime.js v5 scrambleText）。
 */
export function scrambleText(node, finalText, { duration = 380, charset = "░▒▓█0123456789" } = {}) {
  if (!node) return;
  const text = String(finalText || "");
  if (prefersReducedMotion() || !text) {
    node.textContent = text;
    return;
  }
  const token = (node.__zyScrambleId || 0) + 1;
  node.__zyScrambleId = token;
  const start = performance.now();
  const tick = (now) => {
    if (node.__zyScrambleId !== token) return;
    const p = Math.min(1, (now - start) / duration);
    const settled = Math.floor(p * text.length);
    let out = "";
    for (let i = 0; i < text.length; i += 1) {
      const ch = text[i];
      if (i < settled || /\s/.test(ch)) {
        out += ch;
      } else {
        const randIdx = (i * 7 + Math.floor(now / 36)) % charset.length;
        out += charset[randIdx];
      }
    }
    node.textContent = p >= 1 ? text : out;
    if (p < 1) requestAnimationFrame(tick);
  };
  requestAnimationFrame(tick);
}

/**
 * 生成 affectUI 风格 8 射线旋转 SVG 思考指示器。
 */
export function createThinkingSpinner() {
  const ns = "http://www.w3.org/2000/svg";
  const svg = document.createElementNS(ns, "svg");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("class", "thinking-rays");
  svg.setAttribute("aria-hidden", "true");
  for (let i = 0; i < 8; i += 1) {
    const line = document.createElementNS(ns, "line");
    line.setAttribute("x1", "12");
    line.setAttribute("y1", "3");
    line.setAttribute("x2", "12");
    line.setAttribute("y2", "7");
    line.setAttribute("stroke", "currentColor");
    line.setAttribute("stroke-width", "2.1");
    line.setAttribute("stroke-linecap", "round");
    line.setAttribute("transform", `rotate(${i * 45} 12 12)`);
    line.setAttribute("opacity", String((0.2 + ((i + 1) / 8) * 0.8).toFixed(2)));
    svg.appendChild(line);
  }
  return svg;
}

/**
 * 生成 affectUI 标志性 3×3 像素对角闪烁标记。
 */
export function createPixelTwinkle() {
  const wrap = document.createElement("span");
  wrap.className = "pixel-twinkle";
  wrap.setAttribute("aria-hidden", "true");
  for (let i = 0; i < 9; i += 1) {
    const dot = document.createElement("span");
    dot.className = `px-d px-d-${(Math.floor(i / 3) + (i % 3)) % 5}`;
    wrap.appendChild(dot);
  }
  return wrap;
}

/**
 * 为顶部 Segmented Control 同步滑动胶囊高亮位置。
 */
export function syncSegIndicator(navEl) {
  if (!navEl) return;
  let thumb = navEl.querySelector(".seg-thumb");
  if (!thumb) {
    thumb = document.createElement("span");
    thumb.className = "seg-thumb";
    thumb.setAttribute("aria-hidden", "true");
    navEl.prepend(thumb);
  }
  const active = navEl.querySelector(".seg-btn.active");
  if (!active || active.offsetWidth === 0) {
    thumb.style.opacity = "0";
    return;
  }
  thumb.style.opacity = "1";
  thumb.style.width = `${active.offsetWidth}px`;
  thumb.style.transform = `translateX(${active.offsetLeft}px)`;
}

/**
 * 创建可叠放、悬停扇开、支持轻滑关闭与进度条的 Toaster 管理器。
 */
export function createToastStack(containerEl) {
  const items = new Map();
  let seq = 0;

  function dismiss(id) {
    const rec = items.get(id);
    if (!rec) return;
    items.delete(id);
    clearTimeout(rec.timer);
    rec.node.classList.add("is-leaving");
    setTimeout(() => rec.node.remove(), prefersReducedMotion() ? 0 : 180);
  }

  function show(msg, kind = "info", duration = 3000) {
    if (!containerEl) return;
    const id = ++seq;
    const node = document.createElement("div");
    node.className = `toast-item${kind === "ok" ? " toast-ok" : kind === "err" ? " toast-err" : ""}`;
    node.setAttribute("role", "status");

    const dot = document.createElement("span");
    dot.className = "toast-dot";
    const text = document.createElement("span");
    text.className = "toast-text";
    text.textContent = msg;
    const closeBtn = document.createElement("button");
    closeBtn.className = "toast-close";
    closeBtn.type = "button";
    closeBtn.setAttribute("aria-label", "关闭提示");
    closeBtn.textContent = "×";
    closeBtn.addEventListener("click", () => dismiss(id));

    const bar = document.createElement("span");
    bar.className = "toast-bar";
    bar.style.animationDuration = `${duration}ms`;

    node.append(dot, text, closeBtn, bar);

    // 触控轻扫关闭
    let startX = 0;
    node.addEventListener("pointerdown", (e) => { startX = e.clientX; });
    node.addEventListener("pointerup", (e) => {
      if (Math.abs(e.clientX - startX) > 48) dismiss(id);
    });

    while (items.size >= 4) {
      const oldest = items.keys().next().value;
      dismiss(oldest);
    }
    containerEl.appendChild(node);
    const timer = setTimeout(() => dismiss(id), duration);
    items.set(id, { node, timer });
    return {
      dismiss: () => dismiss(id),
      update(nextMsg, nextKind = "ok") {
        text.textContent = nextMsg;
        node.className = `toast-item${nextKind === "ok" ? " toast-ok" : nextKind === "err" ? " toast-err" : ""}`;
      },
    };
  }

  return { show, dismiss };
}
