"""Unit tests for independent per-plugin change detection and release matrix resolution."""

from __future__ import annotations

import hashlib
from pathlib import Path
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))

import detect_changed_plugins  # noqa: E402
import merge_release_checksums  # noqa: E402
import resolve_release_matrix  # noqa: E402


class ChangedPluginsAndMatrixTest(unittest.TestCase):
    def test_detects_only_modified_plugin_from_crate_or_plugin_dir(self) -> None:
        self.assertEqual(
            detect_changed_plugins.detect_changed_plugins(["crates/kms/src/main.rs"]),
            ["kms"],
        )
        self.assertEqual(
            detect_changed_plugins.detect_changed_plugins(["crates/remote-ipc/src/protocol.rs"]),
            ["remote-connect"],
        )
        self.assertEqual(
            detect_changed_plugins.detect_changed_plugins(["wit/plugin.wit"]),
            ["plugin-demo"],
        )
        self.assertEqual(
            detect_changed_plugins.detect_changed_plugins(["wit/desktop/desktop.wit"]),
            ["focus-companion", "prompt-snippets"],
        )
        self.assertEqual(
            detect_changed_plugins.detect_changed_plugins(["plugins/kms/README.md"]),
            [],
        )
        self.assertEqual(
            detect_changed_plugins.detect_changed_plugins(["plugins/shell/commands/shell.md", "crates/browser/src/lib.rs"]),
            ["browser", "shell"],
        )
        self.assertEqual(
            detect_changed_plugins.detect_changed_plugins(["crates/plugin-mcp/src/lib.rs"]),
            [
                "agent-swarm",
                "api-client",
                "bin-recon",
                "browser",
                "change-sandbox",
                "code-graph",
                "code-search",
                "computer-use",
                "config-vault",
                "data-workbench",
                "dev-flow",
                "diagram-studio",
                "doc-studio",
                "docs-lookup",
                "edit-lens",
                "error-procedures",
                "forge-ops",
                "free-search",
                "frontend-design",
                "git-tools",
                "infra-ops",
                "kms",
                "memory-distill",
                "notify-bridge",
                "openwiki",
                "output-compactor",
                "paper-cite",
                "patch-apply",
                "qa-bench",
                "repo-insights",
                "repo-pack",
                "safety-net",
                "security-guard",
                "session-insights",
                "session-scope",
                "shell",
                "spec-review",
                "task-board",
                "think-graph",
                "web-research",
            ],
        )

    def test_resolve_release_matrix_validates_tags_and_targets(self) -> None:
        kms = resolve_release_matrix.resolve_plugin_release(tag_name="kms-v0.1.0")
        self.assertEqual(kms["plugin"], "kms")
        self.assertEqual(len(kms["matrix"]), 6)

        rc = resolve_release_matrix.resolve_plugin_release(plugin="remote-connect")
        self.assertEqual(rc["tag"], "remote-connect-v0.1.6")
        self.assertEqual(len(rc["matrix"]), 6)

        demo = resolve_release_matrix.resolve_plugin_release(plugin="plugin-demo")
        self.assertEqual(demo["manifest_name"], "demo")
        self.assertEqual([m["target"] for m in demo["matrix"]], ["any"])

        with self.assertRaises(ValueError):
            resolve_release_matrix.resolve_plugin_release(tag_name="kms-v9.9.9")
        with self.assertRaises(ValueError):
            resolve_release_matrix.resolve_plugin_release(plugin="web-search")

    def test_merge_release_checksums_verifies_completeness_and_digests(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            assets_dir = Path(tmp)
            resolved = resolve_release_matrix.resolve_plugin_release(plugin="kms")
            targets = [m["target"] for m in resolved["matrix"]]
            for triple in targets:
                names = [f"zhuye-plugin-kms-0.1.0-{triple}.tar.gz"]
                if "windows" in triple:
                    names.append(f"zhuye-plugin-kms-0.1.0-{triple}.zip")
                for n in names:
                    p = assets_dir / n
                    p.write_bytes(b"archive:" + n.encode())
                    d = hashlib.sha256(p.read_bytes()).hexdigest()
                    (assets_dir / f"{n}.sha256").write_text(f"{d}  {n}\n", encoding="utf-8")

            sums = merge_release_checksums.verify_and_write_checksums(
                assets_dir=assets_dir,
                plugin_dir="kms",
                version="0.1.0",
            )
            lines = sums.read_text(encoding="utf-8").strip().splitlines()
            self.assertEqual(len(lines), 8)  # 6 tar.gz + 2 win zip

            # Tampered sidecar must fail closed
            bad_sidecar = assets_dir / "zhuye-plugin-kms-0.1.0-aarch64-apple-darwin.tar.gz.sha256"
            bad_sidecar.write_text("0" * 64 + "  zhuye-plugin-kms-0.1.0-aarch64-apple-darwin.tar.gz\n", encoding="utf-8")
            with self.assertRaises(ValueError):
                merge_release_checksums.verify_and_write_checksums(
                    assets_dir=assets_dir,
                    plugin_dir="kms",
                    version="0.1.0",
                )


if __name__ == "__main__":
    unittest.main()
