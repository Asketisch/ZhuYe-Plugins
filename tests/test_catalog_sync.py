"""Unit tests for catalog.toml, plugins-index.json, and host distinctions."""

from __future__ import annotations

import json
from pathlib import Path
import subprocess
import sys
import unittest

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))

import sync_catalog  # noqa: E402


class CatalogSyncTest(unittest.TestCase):
    def test_catalog_loads_all_54_plugins_with_explicit_hosts(self) -> None:
        repo_cfg, entries = sync_catalog.load_validated_catalog(ROOT)
        self.assertEqual(repo_cfg.get("github"), "Asketisch/ZhuYe-Plugins")
        self.assertEqual(len(entries), 54)

        by_dir = {e["dir"]: e for e in entries}
        # Shared plugins
        for name in (
            "kms",
            "shell",
            "git-tools",
            "computer-use",
            "memory-distill",
            "code-search",
            "data-workbench",
            "api-client",
            "doc-studio",
            "diagram-studio",
            "security-guard",
            "infra-ops",
            "repo-insights",
            "session-insights",
            "forge-ops",
            "qa-bench",
            "safety-net",
            "output-compactor",
            "openwiki",
            "spec-review",
            "web-research",
            "error-procedures",
            "session-scope",
            "code-graph",
            "notify-bridge",
            "config-vault",
            "paper-cite",
            "free-search",
            "docs-lookup",
            "patch-apply",
            "task-board",
            "repo-pack",
            "think-graph",
            "bin-recon",
            "agent-swarm",
            "edit-lens",
            "change-sandbox",
            "frontend-design",
            "dev-flow",
            "plugin-demo",
        ):
            self.assertEqual(by_dir[name]["hosts"], ["cli", "desktop"])
        # Host-specific separation
        self.assertEqual(by_dir["browser"]["hosts"], ["cli"])
        self.assertEqual(by_dir["browser"]["kind"], "binary-release")
        self.assertEqual(by_dir["remote-connect"]["hosts"], ["desktop"])
        self.assertEqual(by_dir["remote-connect"]["kind"], "binary-release")
        for pdir in ("desktop-themes", "desktop-locales"):
            self.assertEqual(by_dir[pdir]["hosts"], ["desktop"])
            self.assertEqual(by_dir[pdir]["kind"], "desktop-tier0")
            self.assertEqual(by_dir[pdir]["targets"], ["any"])
        for pdir in ("prompt-snippets", "focus-companion"):
            self.assertEqual(by_dir[pdir]["hosts"], ["desktop"])
            self.assertEqual(by_dir[pdir]["kind"], "desktop-wasm")
            self.assertEqual(by_dir[pdir]["targets"], ["any"])

    def test_sync_check_passes(self) -> None:
        res = subprocess.run(
            [sys.executable, str(ROOT / "scripts" / "sync_catalog.py"), "--check"],
            capture_output=True,
            text=True,
        )
        self.assertEqual(res.returncode, 0, res.stdout + res.stderr)

    def test_generated_index_matches_catalog(self) -> None:
        idx = json.loads((ROOT / "plugins-index.json").read_text(encoding="utf-8"))
        self.assertEqual(idx["repo"], "Asketisch/ZhuYe-Plugins")
        self.assertEqual(idx["catalog_release_tag"], "catalog")
        by_dir = {p["dir"]: p for p in idx["plugins"]}
        self.assertEqual(by_dir["remote-connect"]["release_tag"], "remote-connect-v0.1.4")
        self.assertEqual(by_dir["browser"]["release_tag"], "browser-v0.2.0")
        self.assertEqual(by_dir["plugin-demo"]["name"], "demo")
        # builtin-metadata entries are catalog metadata only: no release tag, no downloadable assets
        self.assertNotIn("release_tag", by_dir["web-search"])
        self.assertNotIn("assets", by_dir["web-search"])

    def test_hooks_json_matchers_are_wildcard_compatible(self) -> None:
        """zhuye-agent wildcard_match only supports '*' and '?', never regex '|' or '()'."""
        for hooks_path in sorted((ROOT / "plugins").glob("*/hooks/hooks.json")):
            data = json.loads(hooks_path.read_text(encoding="utf-8"))
            for event_name, entries in data.get("hooks", {}).items():
                for entry in entries:
                    matcher = entry.get("matcher")
                    if matcher is not None:
                        for bad in ("|", "(", ")", "[", "]"):
                            self.assertNotIn(
                                bad,
                                matcher,
                                f"{hooks_path} {event_name} matcher {matcher!r} uses unsupported regex char {bad!r}",
                            )

    def test_hooks_table_is_generated_from_hooks_json(self) -> None:
        """The root README hook matrix must mirror plugins/*/hooks/hooks.json (never hand-edited)."""
        _, entries = sync_catalog.load_validated_catalog(ROOT)
        rows = sync_catalog.load_plugin_hooks(ROOT, entries)
        sandbox = [r for r in rows if r["dir"] == "change-sandbox"]
        self.assertEqual(sorted(r["matcher"] for r in sandbox), ["delete", "edit", "notebook_edit", "write"])
        self.assertEqual({(r["event"], r["timeout"]) for r in sandbox}, {("PreToolUse", 5)})
        for lang, name in (("zh", "README.md"), ("en", "README.en.md")):
            readme = (ROOT / name).read_text(encoding="utf-8")
            begin, end = f"<!-- BEGIN:PLUGIN_HOOKS_{lang.upper()} -->", f"<!-- END:PLUGIN_HOOKS_{lang.upper()} -->"
            self.assertIn(begin, readme, f"{name} lost its hooks anchor")
            block = readme.split(begin)[1].split(end)[0]
            # 整表逐格比对：改了任何插件的 timeout 或命令却没重新生成，都会在这里露出来
            self.assertIn(
                sync_catalog.render_hooks_table(rows, lang),
                block,
                f"{name} 的钩子矩阵与 hooks.json 的生成结果不一致，请运行 python3 scripts/sync_catalog.py",
            )
            # 矩阵前必须写明宿主语义：命令型钩子 fail-closed，Deny 优先
            prose = readme.split(begin)[0][-3000:]
            self.assertIn("fail-closed", prose)
            self.assertIn("Deny", prose)
        for row in rows:
            # 表格单元格里不能出现会破坏 Markdown 的字符
            self.assertNotIn("|", row["target"], row)
            self.assertNotIn("`", row["target"], row)
            self.assertTrue(row["timeout"] is None or row["timeout"] >= 1, row)

    def test_mcp_json_use_the_flat_native_shape(self) -> None:
        """ZhuYe's own field is `mcp_servers`; the nested `mcpServers` is only an external-compat alias.
        Every manifest in this repo uses the flat native shape so there is exactly one way to read one."""
        for path in sorted((ROOT / "plugins").glob("*/.mcp.json")):
            data = json.loads(path.read_text(encoding="utf-8"))
            self.assertNotIn("mcpServers", data, f"{path} uses the nested `mcpServers` alias")
            for name, spec in data.items():
                self.assertIsInstance(spec, dict, f"{path}: {name}")
                self.assertTrue("command" in spec or "url" in spec, f"{path}: {name} is not a server spec")

    def test_skill_directory_matches_its_frontmatter_name(self) -> None:
        """A skill is addressed by its directory; a frontmatter `name` that differs is a stale rename."""
        for skill in sorted((ROOT / "plugins").glob("*/skills/*/SKILL.md")):
            declared = None
            lines = skill.read_text(encoding="utf-8").splitlines()
            if lines[:1] == ["---"]:
                # Only the frontmatter block counts: a `name:` further down is body text.
                for line in lines[1:]:
                    if line.strip() == "---":
                        break
                    if line.startswith("name:"):
                        declared = line[len("name:") :].strip().strip("\"'").strip()
                        break
            directory = skill.parent.name
            self.assertTrue(
                declared is None or declared == directory,
                f"{skill}: frontmatter name {declared!r} differs from directory {directory!r}",
            )

    def test_all_releasable_plugins_have_registered_e2e_script(self) -> None:
        res = subprocess.run(
            [sys.executable, str(ROOT / "tests" / "e2e" / "check_coverage.py"), "--strict"],
            capture_output=True,
            text=True,
        )
        self.assertEqual(res.returncode, 0, res.stdout + res.stderr)

    def test_desktop_manifest_rejects_invalid_fixtures(self) -> None:
        import tempfile

        from desktop_manifest import validate_desktop_manifest

        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp)
            # 1. Unknown field must be rejected (deny_unknown_fields parity).
            d1 = base / "unknown"
            d1.mkdir()
            (d1 / "desktop.toml").write_text('api_version = 1\nbogus = true\n', encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "unknown field"):
                validate_desktop_manifest(d1)

            # 2. Path traversal in theme asset must be rejected.
            d2 = base / "traversal"
            d2.mkdir()
            (d2 / "desktop.toml").write_text(
                'api_version = 1\n[[contributes.themes]]\nid = "x"\nlabel = "X"\nappearance = "dark"\npath = "../escape.toml"\n',
                encoding="utf-8",
            )
            with self.assertRaisesRegex(ValueError, "unsafe"):
                validate_desktop_manifest(d2)

            # 3. Bare wildcard http_egress host must be rejected.
            d3 = base / "wildcard"
            d3.mkdir()
            (d3 / "desktop.toml").write_text(
                'api_version = 1\n[[permissions]]\nkind = "http_egress"\nhosts = ["*"]\n',
                encoding="utf-8",
            )
            with self.assertRaisesRegex(ValueError, "wildcard"):
                validate_desktop_manifest(d3)

            # 4. Tier 0 forbids [wasm].
            d4 = base / "tier0-wasm"
            d4.mkdir()
            (d4 / "desktop.toml").write_text(
                'api_version = 1\n[wasm]\nentry = "./plugin.wasm"\n',
                encoding="utf-8",
            )
            with self.assertRaisesRegex(ValueError, "must not declare"):
                validate_desktop_manifest(d4, forbid_wasm=True)

            # 5. Tier 1 rejects non-component WASM bytes.
            d5 = base / "bad-wasm"
            d5.mkdir()
            (d5 / "desktop.toml").write_text(
                'api_version = 1\n[wasm]\nentry = "./plugin.wasm"\n',
                encoding="utf-8",
            )
            (d5 / "plugin.wasm").write_bytes(b"\x00asm\x01\x00\x00\x00")
            with self.assertRaisesRegex(ValueError, "not a valid WASM component"):
                validate_desktop_manifest(d5, require_wasm=True, check_wasm_file=True)

            # 6. Invalid hex color in theme file must be rejected.
            d6 = base / "bad-color"
            (d6 / "themes").mkdir(parents=True)
            (d6 / "desktop.toml").write_text(
                'api_version = 1\n[[contributes.themes]]\nid = "t"\nlabel = "T"\nappearance = "dark"\npath = "./themes/t.toml"\n',
                encoding="utf-8",
            )
            (d6 / "themes" / "t.toml").write_text(
                'name = "Bad"\nappearance = "dark"\n[colors]\nbg = "not-a-color"\n',
                encoding="utf-8",
            )
            with self.assertRaisesRegex(ValueError, "invalid hex color"):
                validate_desktop_manifest(d6)


if __name__ == "__main__":
    unittest.main()
