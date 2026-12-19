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
    def test_catalog_loads_all_44_plugins_with_explicit_hosts(self) -> None:
        repo_cfg, entries = sync_catalog.load_validated_catalog(ROOT)
        self.assertEqual(repo_cfg.get("github"), "Asketisch/ZhuYe-Plugins")
        self.assertEqual(len(entries), 44)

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
            "plugin-demo",
        ):
            self.assertEqual(by_dir[name]["hosts"], ["cli", "desktop"])
        # Host-specific separation
        self.assertEqual(by_dir["browser"]["hosts"], ["cli"])
        self.assertEqual(by_dir["browser"]["kind"], "binary-release")
        self.assertEqual(by_dir["remote-connect"]["hosts"], ["desktop"])
        self.assertEqual(by_dir["remote-connect"]["kind"], "binary-release")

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
        self.assertEqual(by_dir["remote-connect"]["release_tag"], "remote-connect-v0.1.2")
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

    def test_all_releasable_plugins_have_registered_e2e_script(self) -> None:
        res = subprocess.run(
            [sys.executable, str(ROOT / "tests" / "e2e" / "check_coverage.py"), "--strict"],
            capture_output=True,
            text=True,
        )
        self.assertEqual(res.returncode, 0, res.stdout + res.stderr)


if __name__ == "__main__":
    unittest.main()
