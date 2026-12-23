// Zero-dependency crisp SVG icon factory (strictly DOM createElementNS, no innerHTML).

const SVG_NS = "http://www.w3.org/2000/svg";

const PATHS = {
  sessions: [["path", "M21 15a2 2 0 0 1-2 2H7l-4 4V5a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2z"]],
  chat: [
    ["path", "M12 3l1.9 4.6L18.5 9.5l-4.6 1.9L12 16l-1.9-4.6L5.5 9.5l4.6-1.9z"],
    ["path", "M19 15l.9 2.1L22 18l-2.1.9L19 21l-.9-2.1L16 18l2.1-.9z"],
  ],
  workspace: [["path", "M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"]],
  folderOpen: [
    ["path", "M5 19a2 2 0 0 1-2-2V7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v1"],
    ["path", "M5 19h13.5a2 2 0 0 0 1.9-1.4l1.5-5A1 1 0 0 0 21 11H7.5a2 2 0 0 0-1.9 1.4z"],
  ],
  file: [
    ["path", "M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z"],
    ["path", "M14 2v6h6"],
  ],
  code: [
    ["path", "m8 8-4 4 4 4"],
    ["path", "m16 8 4 4-4 4"],
    ["path", "m14 5-4 14"],
  ],
  gitBranch: [
    ["circle", { cx: 6, cy: 6, r: 2.5 }],
    ["circle", { cx: 18, cy: 6, r: 2.5 }],
    ["circle", { cx: 6, cy: 18, r: 2.5 }],
    ["path", "M6 8.5v7"],
    ["path", "M18 8.5a6.5 6.5 0 0 1-6.5 6.5H6"],
  ],
  terminal: [
    ["path", "m5 7 5 5-5 5"],
    ["path", "M12 17h7"],
  ],
  search: [
    ["circle", { cx: 11, cy: 11, r: 7 }],
    ["path", "m20 20-3.5-3.5"],
  ],
  send: [
    ["path", "M12 19V5"],
    ["path", "m6 11 6-6 6 6"],
  ],
  stop: [["rect", { x: 6.5, y: 6.5, width: 11, height: 11, rx: 2.2, fill: "currentColor", stroke: "none" }]],
  steer: [
    ["path", "M5 12h14"],
    ["path", "m13 6 6 6-6 6"],
  ],
  mic: [
    ["rect", { x: 9, y: 3, width: 6, height: 11, rx: 3 }],
    ["path", "M5 11a7 7 0 0 0 14 0"],
    ["path", "M12 18v3"],
  ],
  copy: [
    ["rect", { x: 9, y: 9, width: 11, height: 11, rx: 2 }],
    ["path", "M5 15H4a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1h10a1 1 0 0 1 1 1v1"],
  ],
  check: [["path", "m5 12.5 4.5 4.5L19 7.5"]],
  x: [["path", "M18 6 6 18"], ["path", "m6 6 12 12"]],
  chevronRight: [["path", "m9 6 6 6-6 6"]],
  chevronDown: [["path", "m6 9 6 6 6-6"]],
  chevronLeft: [["path", "m15 6-6 6 6 6"]],
  arrowUp: [["path", "M12 19V5"], ["path", "m6 11 6-6 6 6"]],
  arrowDown: [["path", "M12 5v14"], ["path", "m6 13 6 6 6-6"]],
  refresh: [
    ["path", "M20 11a8 8 0 1 0-2.3 5.7"],
    ["path", "M20 4v7h-7"],
  ],
  qr: [
    ["rect", { x: 3, y: 3, width: 7, height: 7, rx: 1.5 }],
    ["rect", { x: 14, y: 3, width: 7, height: 7, rx: 1.5 }],
    ["rect", { x: 3, y: 14, width: 7, height: 7, rx: 1.5 }],
    ["path", "M14 14h3v3h-3zM18 18h3v3h-3zM18 14h3M14 18v3"],
  ],
  logout: [
    ["path", "M9 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h4"],
    ["path", "m16 17 5-5-5-5"],
    ["path", "M21 12H9"],
  ],
  plus: [["path", "M12 5v14"], ["path", "M5 12h14"]],
  sun: [
    ["circle", { cx: 12, cy: 12, r: 4 }],
    ["path", "M12 2v2M12 20v2M4.9 4.9l1.4 1.4M17.7 17.7l1.4 1.4M2 12h2M20 12h2M4.9 19.1l1.4-1.4M17.7 6.3l1.4-1.4"],
  ],
  moon: [["path", "M20.5 14.5A8.5 8.5 0 0 1 9.5 3.5a8.5 8.5 0 1 0 11 11z"]],
  monitor: [
    ["rect", { x: 3, y: 4, width: 18, height: 12, rx: 2 }],
    ["path", "M8 20h8M12 16v4"],
  ],
  sidebar: [
    ["rect", { x: 3, y: 4, width: 18, height: 16, rx: 2.5 }],
    ["path", "M9 4v16"],
  ],
  edit: [
    ["path", "M12 20h9"],
    ["path", "M16.5 3.5a2.1 2.1 0 0 1 3 3L7 19l-4 1 1-4z"],
  ],
  save: [
    ["path", "M19 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h11l5 5v11a2 2 0 0 1-2 2z"],
    ["path", "M17 21v-8H7v8M7 3v5h8"],
  ],
  trash: [
    ["path", "M3 6h18"],
    ["path", "M8 6V4h8v2"],
    ["path", "M19 6l-1 14a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2L5 6"],
  ],
  shield: [["path", "M12 22s8-4 8-10V5l-8-3-8 3v7c0 6 8 10 8 10z"]],
  wrench: [
    ["path", "M14.7 6.3a4 4 0 0 0-5.4 5.4L4 17l3 3 5.3-5.3a4 4 0 0 0 5.4-5.4l-2.3 2.3-2.5-.5-.5-2.5z"],
  ],
  alert: [
    ["path", "M10.3 3.9 1.8 18a2 2 0 0 0 1.7 3h17a2 2 0 0 0 1.7-3L13.7 3.9a2 2 0 0 0-3.4 0z"],
    ["path", "M12 9v4M12 17h.01"],
  ],
  compress: [
    ["path", "M4 14h6v6M20 10h-6V4M14 10l7-7M3 21l7-7"],
  ],
  loader: [
    ["path", "M12 3a9 9 0 1 0 9 9"],
  ],
  dot: [["circle", { cx: 12, cy: 12, r: 4, fill: "currentColor", stroke: "none" }]],
  sparkles: [
    ["path", "M12 3l1.5 4.5L18 9l-4.5 1.5L12 15l-1.5-4.5L6 9l4.5-1.5z"],
    ["path", "M5 17l.7 2L8 19.7 5.7 20.4 5 22.5l-.7-2.1L2 19.7l2.3-.7z"],
  ],
  plusCircle: [
    ["circle", { cx: 12, cy: 12, r: 9 }],
    ["path", "M12 8v8M8 12h8"],
  ],
  minus: [["path", "M6 12h12"]],
};

export function icon(name, sizeClass = "") {
  const svg = document.createElementNS(SVG_NS, "svg");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("fill", "none");
  svg.setAttribute("stroke", "currentColor");
  svg.setAttribute("stroke-width", "1.7");
  svg.setAttribute("stroke-linecap", "round");
  svg.setAttribute("stroke-linejoin", "round");
  svg.setAttribute("aria-hidden", "true");
  svg.setAttribute("class", `ico ${sizeClass}`.trim());

  const defs = PATHS[name] || PATHS.dot;
  for (const [tag, spec] of defs) {
    const node = document.createElementNS(SVG_NS, tag);
    if (typeof spec === "string") {
      node.setAttribute("d", spec);
    } else {
      for (const [k, v] of Object.entries(spec)) {
        node.setAttribute(k, String(v));
      }
    }
    svg.appendChild(node);
  }
  return svg;
}

export function hydrateIcons(root = document) {
  root.querySelectorAll("[data-icon]").forEach((host) => {
    const name = host.getAttribute("data-icon");
    const sz = host.getAttribute("data-icon-size") || "";
    host.replaceChildren(icon(name, sz));
  });
}

export function iconForFilename(path) {
  const name = (path || "").split(/[\\/]/).pop() || "";
  const ext = name.includes(".") ? name.split(".").pop().toLowerCase() : "";
  if (["rs", "js", "mjs", "cjs", "ts", "tsx", "jsx", "py", "go", "java", "kt", "c", "cc", "cpp", "h", "hpp", "swift", "rb", "php", "sh", "zsh", "bash", "sql", "css", "scss", "html", "vue", "svelte"].includes(ext)) {
    return "code";
  }
  return "file";
}

export function langFromFilename(path) {
  const name = (path || "").split(/[\\/]/).pop() || "";
  const ext = name.includes(".") ? name.split(".").pop().toLowerCase() : "";
  const map = {
    rs: "rust", js: "js", mjs: "js", cjs: "js", jsx: "js",
    ts: "ts", tsx: "ts", py: "python", go: "go",
    json: "json", webmanifest: "json",
    toml: "toml", yaml: "yaml", yml: "yaml",
    sh: "bash", bash: "bash", zsh: "bash",
    sql: "sql", css: "css", scss: "css",
    html: "html", htm: "html", xml: "xml", svg: "xml",
    md: "md", markdown: "md", diff: "diff", patch: "diff",
  };
  return map[ext] || "";
}
