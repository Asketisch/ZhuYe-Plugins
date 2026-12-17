"""Unit tests for catalog.toml, plugins-index.json, marketplace.json, and host distinctions."""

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
    def test_catalog_loads_all_17_plugins_with_explicit_hosts(self) -> None:
        repo_cfg, entries = sync_catalog.load_validated_catalog(ROOT)
        self.assertEqual(repo_cfg.get("github"), "Asketisch/ZhuYe-Plugins")
        self.assertEqual(len(entries), 17)

        by_dir = {e["dir"]: e for e in entries}
        # Shared plugins
        for name in ("kms", "shell", "git-tools", "computer-use", "memory-distill", "code-search", "plugin-demo"):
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

    def test_generated_index_and_marketplace_match_catalog(self) -> None:
        idx = json.loads((ROOT / "plugins-index.json").read_text(encoding="utf-8"))
        self.assertEqual(idx["repo"], "Asketisch/ZhuYe-Plugins")
        self.assertEqual(idx["catalog_release_tag"], "catalog")
        by_dir = {p["dir"]: p for p in idx["plugins"]}
        self.assertEqual(by_dir["remote-connect"]["release_tag"], "remote-connect-v0.1.2")
        self.assertEqual(by_dir["browser"]["release_tag"], "browser-v0.2.0")
        self.assertEqual(by_dir["plugin-demo"]["name"], "demo")

        mkt = json.loads((ROOT / ".claude-plugin" / "marketplace.json").read_text(encoding="utf-8"))
        self.assertEqual(mkt["name"], "zhuye-plugins")
        names = {p["name"] for p in mkt["plugins"]}
        self.assertIn("remote-connect", names)
        self.assertIn("browser", names)
        self.assertIn("demo", names)
        self.assertNotIn("web-search", names, "builtin-metadata plugins should not pollute downloadable marketplace")


if __name__ == "__main__":
    unittest.main()
