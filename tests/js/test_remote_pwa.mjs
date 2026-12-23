import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

import { createTerminalScreen } from "../../crates/remote-host/src/server/web/terminal.js";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const appWorkspacePath = path.resolve(
  __dirname,
  "../../crates/remote-host/src/server/web/app_workspace.js"
);

test("CSI final bytes follow ECMA-48 range (@ through ~)", () => {
  // ESC [ 2 @ (ICH) must terminate at '@' and preserve following 'XY'
  const s1 = createTerminalScreen();
  s1.push("\x1b[2@XY");
  assert.equal(s1.getPlainText(), "XY");

  // ESC [ 3 ~ (Delete) must terminate at '~' and preserve following 'abc'
  const s2 = createTerminalScreen();
  s2.push("\x1b[3~abc");
  assert.equal(s2.getPlainText(), "abc");

  // Split across chunks + SGR color sequence
  const s3 = createTerminalScreen();
  s3.push("hi \x1b[3");
  s3.push("~ok \x1b[31mred\x1b[0m!");
  assert.equal(s3.getPlainText(), "hi ok red!");
});

test("app_workspace.js removes dead isEditing and guards whitespace git status", () => {
  const src = fs.readFileSync(appWorkspacePath, "utf8");
  assert.equal(
    src.includes("isEditing"),
    false,
    "unused isEditing variable should be removed"
  );
  const match = src.match(/const codeRaw = (.+);/);
  assert.ok(match, "expected codeRaw computation in app_workspace.js");
  const evalCodeRaw = new Function("f", `return ${match[1]};`);
  assert.equal(evalCodeRaw({ status: "   " }), "M");
  assert.equal(evalCodeRaw({ status: "" }), "M");
  assert.equal(evalCodeRaw({ status: null }), "M");
  assert.equal(evalCodeRaw({ status: " ? " }), "?");
  assert.equal(evalCodeRaw({ status: "a" }), "A");
});
