// Lightweight VT/ANSI terminal emulator with 16/256/TrueColor SGR & cursor control (no innerHTML).

const ANSI_16 = [
  "#3a3a3c", "#ff6b72", "#4cd97b", "#ffd166",
  "#6cb6ff", "#d2a8ff", "#56d4dd", "#d8d8d8",
  "#76767a", "#ff8e94", "#7be89f", "#ffe08a",
  "#93ccff", "#e2c5ff", "#84e6ec", "#ffffff",
];

function ansi256ToHex(n) {
  if (n < 0 || n > 255) return null;
  if (n < 16) return ANSI_16[n];
  if (n < 232) {
    const idx = n - 16;
    const r = Math.floor(idx / 36);
    const g = Math.floor((idx % 36) / 6);
    const b = idx % 6;
    const val = (c) => (c === 0 ? 0 : 55 + c * 40);
    const hex = (c) => val(c).toString(16).padStart(2, "0");
    return `#${hex(r)}${hex(g)}${hex(b)}`;
  }
  const gray = (8 + (n - 232) * 10).toString(16).padStart(2, "0");
  return `#${gray}${gray}${gray}`;
}

function rgbToHex(r, g, b) {
  const clamp = (v) => Math.max(0, Math.min(255, v | 0)).toString(16).padStart(2, "0");
  return `#${clamp(r)}${clamp(g)}${clamp(b)}`;
}

function emptyStyle() {
  return { fg: null, bg: null, bold: false, dim: false, italic: false, ul: false, strike: false, inv: false };
}

function styleKey(st) {
  return `${st.fg || ""}|${st.bg || ""}|${st.bold ? 1 : 0}${st.dim ? 1 : 0}${st.italic ? 1 : 0}${st.ul ? 1 : 0}${st.strike ? 1 : 0}${st.inv ? 1 : 0}`;
}

function cloneStyle(st) {
  return { ...st };
}

function applySgr(style, paramStr) {
  const parts = (paramStr || "0").split(";").map((s) => parseInt(s || "0", 10) || 0);
  let i = 0;
  while (i < parts.length) {
    const code = parts[i];
    if (code === 0) Object.assign(style, emptyStyle());
    else if (code === 1) style.bold = true;
    else if (code === 2) style.dim = true;
    else if (code === 3) style.italic = true;
    else if (code === 4) style.ul = true;
    else if (code === 7) style.inv = true;
    else if (code === 9) style.strike = true;
    else if (code === 22) { style.bold = false; style.dim = false; }
    else if (code === 23) style.italic = false;
    else if (code === 24) style.ul = false;
    else if (code === 27) style.inv = false;
    else if (code === 29) style.strike = false;
    else if (code >= 30 && code <= 37) style.fg = ANSI_16[code - 30];
    else if (code === 39) style.fg = null;
    else if (code >= 40 && code <= 47) style.bg = ANSI_16[code - 40];
    else if (code === 49) style.bg = null;
    else if (code >= 90 && code <= 97) style.fg = ANSI_16[code - 90 + 8];
    else if (code >= 100 && code <= 107) style.bg = ANSI_16[code - 100 + 8];
    else if ((code === 38 || code === 48) && parts[i + 1] === 5 && i + 2 < parts.length) {
      const col = ansi256ToHex(parts[i + 2]);
      if (code === 38) style.fg = col; else style.bg = col;
      i += 2;
    } else if ((code === 38 || code === 48) && parts[i + 1] === 2 && i + 4 < parts.length) {
      const col = rgbToHex(parts[i + 2], parts[i + 3], parts[i + 4]);
      if (code === 38) style.fg = col; else style.bg = col;
      i += 4;
    }
    i += 1;
  }
}

export function createTerminalScreen(maxLines = 800) {
  const MAX_COLS = 512;
  const MAX_ESC_BUF = 4096;
  let mainRows = [[]];
  let altRows = null;
  let row = 0;
  let col = 0;
  let saved = { row: 0, col: 0 };
  let curStyle = emptyStyle();
  let escBuf = "";

  const activeRows = () => altRows || mainRows;
  const clampCol = (c) => Math.max(0, Math.min(MAX_COLS, c));
  const clampRow = (r) => Math.max(0, Math.min(maxLines - 1, r));

  function ensureRow(r) {
    const rows = activeRows();
    // 允许恰好到达 maxLines 触发滚屏，禁止恶意 CSI 一次性推入海量空行。
    if (r < 0) r = 0;
    else if (r > maxLines) r = maxLines;
    while (rows.length <= r) rows.push([]);
    // 主屏与备用屏统一执行 maxLines 上限，避免备用屏无限增长耗尽内存。
    if (rows.length > maxLines) {
      const drop = rows.length - maxLines;
      rows.splice(0, drop);
      row = Math.max(0, row - drop);
      return Math.max(0, r - drop);
    }
    return r;
  }

  function writeChar(ch) {
    const targetRow = ensureRow(row);
    const rows = activeRows();
    const line = rows[targetRow];
    if (col > MAX_COLS) col = MAX_COLS;
    while (line.length < col) line.push({ ch: " ", st: null });
    line[col] = { ch, st: styleKey(curStyle) === "||000000" ? null : cloneStyle(curStyle) };
    col = clampCol(col + 1);
  }

  function handleCsi(body) {
    const privateMode = body.startsWith("?");
    const cmd = body[body.length - 1];
    const paramStr = body.slice(privateMode ? 1 : 0, -1);
    const p1 = (def = 1) => {
      const first = paramStr.split(";")[0];
      const n = parseInt(first, 10);
      return Number.isFinite(n) && n > 0 ? n : def;
    };

    if (privateMode) {
      if (paramStr === "1049" || paramStr === "47" || paramStr === "1047") {
        if (cmd === "h") {
          altRows = [[]];
          row = 0; col = 0;
        } else if (cmd === "l") {
          altRows = null;
          row = Math.max(0, mainRows.length - 1);
          col = 0;
        }
      }
      return;
    }

    const rows = activeRows();
    switch (cmd) {
      case "m":
        applySgr(curStyle, paramStr);
        break;
      case "A":
        row = Math.max(0, row - p1(1));
        break;
      case "B":
        row = ensureRow(clampRow(row + p1(1)));
        break;
      case "C":
        col = clampCol(col + p1(1));
        break;
      case "D":
        col = Math.max(0, col - p1(1));
        break;
      case "E":
        row = ensureRow(clampRow(row + p1(1)));
        col = 0;
        break;
      case "F":
        row = Math.max(0, row - p1(1));
        col = 0;
        break;
      case "G":
        col = clampCol(p1(1) - 1);
        break;
      case "H":
      case "f": {
        const [rRaw, cRaw] = paramStr.split(";");
        const nr = Math.max(1, parseInt(rRaw || "1", 10) || 1) - 1;
        const nc = Math.max(1, parseInt(cRaw || "1", 10) || 1) - 1;
        row = ensureRow(clampRow(nr));
        col = clampCol(nc);
        break;
      }
      case "K": {
        const rIdx = ensureRow(row);
        const line = rows[rIdx];
        if (paramStr === "2") rows[rIdx] = [];
        else if (paramStr === "1") {
          for (let k = 0; k < Math.min(col, line.length); k += 1) line[k] = { ch: " ", st: null };
        } else {
          rows[rIdx] = line.slice(0, col);
        }
        break;
      }
      case "J": {
        if (paramStr === "2" || paramStr === "3") {
          if (altRows) altRows = [[]];
          else mainRows = [[]];
          row = 0; col = 0;
        } else if (!paramStr || paramStr === "0") {
          const rIdx = ensureRow(row);
          rows[rIdx] = rows[rIdx].slice(0, col);
          rows.splice(rIdx + 1);
        }
        break;
      }
      case "s":
        saved = { row, col };
        break;
      case "u":
        row = clampRow(saved.row);
        col = clampCol(saved.col);
        break;
      default:
        break;
    }
  }

  return {
    clear() {
      mainRows = [[]];
      altRows = null;
      row = 0;
      col = 0;
      curStyle = emptyStyle();
      escBuf = "";
    },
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
            // 按 ECMA-48 规范匹配 CSI 终结字节（0x40..=0x7E，含 @ / ~ 等）。
            while (j < s.length && !/[@-~]/.test(s[j])) j += 1;
            if (j >= s.length) {
              // 丢弃超长未闭合的畸形 CSI 序列，防止 escBuf 无界增长。
              if (s.length - i <= MAX_ESC_BUF) escBuf = s.slice(i);
              break;
            }
            handleCsi(s.slice(i + 2, j + 1));
            i = j + 1;
            continue;
          }
          if (next === "]") {
            const bell = s.indexOf("\x07", i + 2);
            const st = s.indexOf("\x1b\\", i + 2);
            let end = -1;
            let skip = 1;
            if (bell !== -1 && (st === -1 || bell < st)) { end = bell; skip = 1; }
            else if (st !== -1) { end = st; skip = 2; }
            if (end === -1) {
              // 丢弃超长未闭合的畸形 OSC 序列，防止 escBuf 无界增长。
              if (s.length - i <= MAX_ESC_BUF) escBuf = s.slice(i);
              break;
            }
            i = end + skip;
            continue;
          }
          i += 2;
          continue;
        }
        if (ch === "\r") col = 0;
        else if (ch === "\n") { row = ensureRow(row + 1); col = 0; }
        else if (ch === "\b") col = Math.max(0, col - 1);
        else if (ch === "\t") {
          const next = (Math.floor(col / 4) + 1) * 4;
          while (col < next) writeChar(" ");
        } else if (ch >= " ") {
          writeChar(ch);
        }
        i += 1;
      }
    },
    renderInto(container) {
      const rows = activeRows();
      const frag = document.createDocumentFragment();
      for (const cells of rows) {
        const lineDiv = document.createElement("div");
        lineDiv.className = "term-line";
        if (!cells.length) {
          lineDiv.textContent = " ";
          frag.appendChild(lineDiv);
          continue;
        }
        let runText = "";
        let runStyle = null;
        let runKey = "";
        const flush = () => {
          if (!runText) return;
          if (!runStyle) {
            lineDiv.appendChild(document.createTextNode(runText));
          } else {
            const sp = document.createElement("span");
            const cls = [];
            if (runStyle.bold) cls.push("term-bold");
            if (runStyle.dim) cls.push("term-dim");
            if (runStyle.italic) cls.push("term-italic");
            if (runStyle.ul) cls.push("term-ul");
            if (runStyle.strike) cls.push("term-strike");
            if (cls.length) sp.className = cls.join(" ");
            const fg = runStyle.inv ? (runStyle.bg || "#0e0e10") : runStyle.fg;
            const bg = runStyle.inv ? (runStyle.fg || "#e6e6ea") : runStyle.bg;
            if (fg) sp.style.color = fg;
            if (bg) sp.style.backgroundColor = bg;
            sp.textContent = runText;
            lineDiv.appendChild(sp);
          }
          runText = "";
        };
        for (const cell of cells) {
          const key = cell.st ? styleKey(cell.st) : "";
          if (key !== runKey) {
            flush();
            runKey = key;
            runStyle = cell.st;
          }
          runText += cell.ch;
        }
        flush();
        frag.appendChild(lineDiv);
      }
      container.replaceChildren(frag);
    },
    getPlainText() {
      return activeRows()
        .map((cells) => cells.map((c) => c.ch).join("").trimEnd())
        .join("\n");
    },
  };
}
