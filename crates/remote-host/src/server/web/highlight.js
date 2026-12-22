// Lightweight zero-dependency syntax tokenizer (returns safe DOM DocumentFragment, no innerHTML).

const MAX_HIGHLIGHT_BYTES = 80 * 1024;
const MAX_HIGHLIGHT_LINES = 2000;

const KEYWORDS = {
  js: /\b(async|await|break|case|catch|class|const|continue|debugger|default|delete|do|else|export|extends|false|finally|for|from|function|if|import|in|instanceof|let|new|null|of|return|static|super|switch|this|throw|true|try|typeof|undefined|var|void|while|with|yield)\b/,
  ts: /\b(abstract|as|async|await|break|case|catch|class|const|continue|declare|default|delete|do|else|enum|export|extends|false|finally|for|from|function|if|implements|import|in|infer|instanceof|interface|is|keyof|let|module|namespace|never|new|null|of|override|private|protected|public|readonly|return|satisfies|static|super|switch|this|throw|true|try|type|typeof|undefined|unknown|var|void|while|yield)\b/,
  rust: /\b(as|async|await|break|const|continue|crate|dyn|else|enum|extern|false|fn|for|if|impl|in|let|loop|match|mod|move|mut|pub|ref|return|self|Self|static|struct|super|trait|true|type|unsafe|use|where|while)\b/,
  python: /\b(and|as|assert|async|await|break|class|continue|def|del|elif|else|except|False|finally|for|from|global|if|import|in|is|lambda|None|nonlocal|not|or|pass|raise|return|True|try|while|with|yield)\b/,
  go: /\b(break|case|chan|const|continue|default|defer|else|fallthrough|false|for|func|go|goto|if|import|interface|map|nil|package|range|return|select|struct|switch|true|type|var)\b/,
  bash: /\b(case|do|done|elif|else|esac|export|fi|for|function|if|in|local|readonly|return|select|shift|then|time|trap|unset|until|while|true|false)\b/,
  sql: /\b(ADD|ALL|ALTER|AND|AS|ASC|BEGIN|BETWEEN|BY|CASE|CAST|COMMIT|CREATE|DELETE|DESC|DISTINCT|DROP|ELSE|END|EXISTS|FALSE|FROM|FULL|GROUP|HAVING|IF|IN|INDEX|INNER|INSERT|INTO|IS|JOIN|KEY|LEFT|LIMIT|NOT|NULL|OFFSET|ON|OR|ORDER|OUTER|PRIMARY|RIGHT|ROLLBACK|SELECT|SET|TABLE|THEN|TRUE|UNION|UPDATE|VALUES|WHEN|WHERE|WITH)\b/i,
  json: /\b(true|false|null)\b/,
  toml: /\b(true|false)\b/,
  yaml: /\b(true|false|null|yes|no)\b/i,
  css: /\b(important|none|auto|inherit|initial|unset|block|inline|flex|grid|absolute|relative|fixed|sticky|solid|transparent|currentColor)\b/,
};

const ALIASES = {
  javascript: "js", mjs: "js", cjs: "js", jsx: "js",
  typescript: "ts", tsx: "ts",
  rs: "rust",
  py: "python",
  sh: "bash", zsh: "bash", shell: "bash",
  yml: "yaml",
  htm: "html", svg: "xml",
  patch: "diff",
};

function normLang(lang) {
  const k = String(lang || "").trim().toLowerCase();
  return ALIASES[k] || k;
}

function makeSpan(cls, text) {
  if (!cls) return document.createTextNode(text);
  const s = document.createElement("span");
  s.className = cls;
  s.textContent = text;
  return s;
}

function tokenizeLine(line, lang, state) {
  const frag = document.createDocumentFragment();
  if (!line) return frag;

  if (lang === "diff") {
    if (line.startsWith("+") && !line.startsWith("+++")) frag.appendChild(makeSpan("diff-add", line));
    else if (line.startsWith("-") && !line.startsWith("---")) frag.appendChild(makeSpan("diff-del", line));
    else if (line.startsWith("@@") || line.startsWith("diff --git")) frag.appendChild(makeSpan("diff-hunk", line));
    else if (line.startsWith("+++") || line.startsWith("---") || line.startsWith("index ")) frag.appendChild(makeSpan("diff-meta", line));
    else frag.appendChild(document.createTextNode(line));
    return frag;
  }

  const kw = KEYWORDS[lang];
  const hashComments = lang === "python" || lang === "bash" || lang === "toml" || lang === "yaml";
  const slashComments = ["js", "ts", "rust", "go", "css"].includes(lang);
  const dashComments = lang === "sql";
  const isJson = lang === "json";

  let i = 0;
  let plain = "";
  const flush = () => {
    if (plain) {
      frag.appendChild(document.createTextNode(plain));
      plain = "";
    }
  };

  while (i < line.length) {
    if (state.inBlockCmt) {
      const end = line.indexOf("*/", i);
      if (end === -1) {
        flush();
        frag.appendChild(makeSpan("tok-cmt", line.slice(i)));
        return frag;
      }
      flush();
      frag.appendChild(makeSpan("tok-cmt", line.slice(i, end + 2)));
      state.inBlockCmt = false;
      i = end + 2;
      continue;
    }

    const ch = line[i];
    const next = line[i + 1];

    if (slashComments && ch === "/" && next === "/") {
      flush();
      frag.appendChild(makeSpan("tok-cmt", line.slice(i)));
      return frag;
    }
    if (slashComments && ch === "/" && next === "*") {
      flush();
      const end = line.indexOf("*/", i + 2);
      if (end === -1) {
        frag.appendChild(makeSpan("tok-cmt", line.slice(i)));
        state.inBlockCmt = true;
        return frag;
      }
      frag.appendChild(makeSpan("tok-cmt", line.slice(i, end + 2)));
      i = end + 2;
      continue;
    }
    if (hashComments && ch === "#" && (i === 0 || /\s/.test(line[i - 1]))) {
      flush();
      frag.appendChild(makeSpan("tok-cmt", line.slice(i)));
      return frag;
    }
    if (dashComments && ch === "-" && next === "-") {
      flush();
      frag.appendChild(makeSpan("tok-cmt", line.slice(i)));
      return frag;
    }

    if ((lang === "html" || lang === "xml") && ch === "<") {
      const m = line.slice(i).match(/^<\/?[A-Za-z][A-Za-z0-9:_-]*/);
      if (m) {
        flush();
        frag.appendChild(makeSpan("tok-kw", m[0]));
        i += m[0].length;
        continue;
      }
      if (line.startsWith("<!--", i)) {
        flush();
        const end = line.indexOf("-->", i + 4);
        const slice = end === -1 ? line.slice(i) : line.slice(i, end + 3);
        frag.appendChild(makeSpan("tok-cmt", slice));
        i += slice.length;
        continue;
      }
    }

    if (ch === '"' || ch === "'" || (ch === "`" && ["js", "ts", "bash"].includes(lang))) {
      flush();
      const quote = ch;
      let j = i + 1;
      while (j < line.length) {
        if (line[j] === "\\") { j += 2; continue; }
        if (line[j] === quote) { j += 1; break; }
        j += 1;
      }
      const token = line.slice(i, j);
      const after = line.slice(j).match(/^\s*:/);
      const cls = isJson && after ? "tok-key" : "tok-str";
      frag.appendChild(makeSpan(cls, token));
      i = j;
      continue;
    }

    if ((lang === "toml" || lang === "yaml") && i === 0) {
      const km = line.match(/^(\s*[A-Za-z0-9_.-]+)(\s*[:=])/);
      if (km) {
        flush();
        frag.appendChild(makeSpan("tok-key", km[1]));
        frag.appendChild(makeSpan("tok-punct", km[2]));
        i += km[0].length;
        continue;
      }
    }

    if (ch === "@" && (lang === "python" || lang === "ts" || lang === "css")) {
      const am = line.slice(i).match(/^@[A-Za-z_][\w-]*/);
      if (am) {
        flush();
        frag.appendChild(makeSpan("tok-type", am[0]));
        i += am[0].length;
        continue;
      }
    }

    if (/[0-9]/.test(ch) && (i === 0 || !/[A-Za-z0-9_]/.test(line[i - 1]))) {
      const nm = line.slice(i).match(/^(?:0[xXbBoO][0-9a-fA-F_]+|\d[\d_]*(?:\.\d[\d_]*)?(?:[eE][+-]?\d+)?)(?:[a-zA-Z%]*)?/);
      if (nm) {
        flush();
        frag.appendChild(makeSpan("tok-num", nm[0]));
        i += nm[0].length;
        continue;
      }
    }

    if (/[A-Za-z_]/.test(ch)) {
      const idm = line.slice(i).match(/^[A-Za-z_][A-Za-z0-9_]*/);
      const word = idm[0];
      const nextCh = line[i + word.length];
      if (kw && kw.test(word) && word.match(kw)?.[0] === word) {
        flush();
        frag.appendChild(makeSpan("tok-kw", word));
      } else if (nextCh === "(" && !isJson) {
        flush();
        frag.appendChild(makeSpan("tok-fn", word));
      } else if (/^[A-Z][A-Za-z0-9_]*$/.test(word) && word.length > 1 && ["rust", "ts", "js", "go", "python"].includes(lang)) {
        flush();
        frag.appendChild(makeSpan("tok-type", word));
      } else {
        plain += word;
      }
      i += word.length;
      continue;
    }

    if ("=<>!+-*/%&|^~?:".includes(ch)) {
      flush();
      frag.appendChild(makeSpan("tok-op", ch));
      i += 1;
      continue;
    }

    plain += ch;
    i += 1;
  }
  flush();
  return frag;
}

export function highlightToFragment(code, lang) {
  const norm = normLang(lang);
  const src = String(code ?? "");
  const frag = document.createDocumentFragment();
  if (!norm || src.length > MAX_HIGHLIGHT_BYTES) {
    frag.appendChild(document.createTextNode(src));
    return frag;
  }
  const lines = src.split("\n");
  if (lines.length > MAX_HIGHLIGHT_LINES) {
    frag.appendChild(document.createTextNode(src));
    return frag;
  }
  const state = { inBlockCmt: false };
  lines.forEach((line, idx) => {
    frag.appendChild(tokenizeLine(line, norm, state));
    if (idx < lines.length - 1) frag.appendChild(document.createTextNode("\n"));
  });
  return frag;
}

export function highlightLines(code, lang) {
  const norm = normLang(lang);
  const src = String(code ?? "");
  const lines = src.split("\n");
  const allow = Boolean(norm) && src.length <= MAX_HIGHLIGHT_BYTES && lines.length <= MAX_HIGHLIGHT_LINES;
  const state = { inBlockCmt: false };
  return lines.map((line) => {
    if (!allow) return document.createTextNode(line);
    return tokenizeLine(line, norm, state);
  });
}
