"""Static checks on ZhuYe-Plugins GitHub Actions workflows and packaging scripts."""

from __future__ import annotations

import pathlib
import subprocess
import sys
import tomllib
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[1]
WORKFLOWS = ROOT / ".github" / "workflows"


class WorkflowsTest(unittest.TestCase):
    def test_workflows_parse_and_use_single_plugin_isolation(self) -> None:
        try:
            import yaml  # type: ignore[import-not-found]
        except ImportError:
            self.skipTest("PyYAML not installed in local Python environment")

        files = sorted(WORKFLOWS.glob("*.yml"))
        self.assertGreaterEqual(len(files), 3)
        docs = {}
        for wf in files:
            doc = yaml.safe_load(wf.read_text(encoding="utf-8"))
            self.assertIsInstance(doc, dict, wf.name)
            self.assertTrue(doc.get("jobs"), f"{wf.name} missing jobs")
            docs[wf.name] = doc

        ci = docs["ci.yml"]
        rust_steps = ci["jobs"]["rust-workspace"]["steps"]
        toolchain_step = next(s for s in rust_steps if str(s.get("uses", "")).startswith("dtolnay/rust-toolchain"))
        self.assertNotIn("wasm32-wasip2", toolchain_step["with"].get("components", ""))
        self.assertIn("wasm32-wasip2", toolchain_step["with"].get("targets", ""))

        rel = (WORKFLOWS / "release-plugin.yml").read_text(encoding="utf-8")
        self.assertIn("make_latest: 'false'", rel)
        self.assertIn("merge_release_checksums.py", rel)
        self.assertIn('if [ -n "${{ inputs.plugin }}" ]', rel)
        self.assertNotIn('if [ "${{ github.event_name }}" = "push" ]; then\n            python3 scripts/resolve_release_matrix.py', rel)

        auto_rel = docs["auto-release-plugins.yml"]
        self.assertTrue(auto_rel["jobs"]["release"]["with"].get("skip_catalog_refresh"))

    def test_dry_run_packager_all_releasable_plugins(self) -> None:
        catalog = tomllib.loads((ROOT / "plugins" / "catalog.toml").read_text(encoding="utf-8"))
        for entry in catalog["plugins"]:
            if entry["kind"] not in ("binary-release", "example"):
                continue
            p = entry["dir"]
            # release-plugin.yml 会对所有可发布腿(含 target=any 的 plugin-demo)
            # 传入 --locked,此处一并覆盖以免脚手架参数漂移。
            res = subprocess.run(
                [str(ROOT / "scripts" / "build_plugin.sh"), "--plugin", p, "--locked", "--dry-run", "--package"],
                capture_output=True,
                text=True,
            )
            self.assertEqual(res.returncode, 0, f"dry-run failed for {p}: {res.stdout}\n{res.stderr}")
            self.assertIn("[dry-run]", res.stdout)


if __name__ == "__main__":
    unittest.main()
