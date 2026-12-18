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

    def test_release_batch_groups_builds_and_single_catalog_writer(self) -> None:
        try:
            import yaml  # type: ignore[import-not-found]
        except ImportError:
            self.skipTest("PyYAML not installed in local Python environment")

        raw = (WORKFLOWS / "release-batch.yml").read_text(encoding="utf-8")
        doc = yaml.safe_load(raw)
        # PyYAML(YAML 1.1) 会把 `on:` 键解析为布尔 True
        trigger = doc.get(True) or doc.get("on") or {}
        tags = trigger["push"]["tags"]
        # 批量入口只接受单个大版本 tag;单次 push >3 个 tag 时 Actions 静默不跑(LESSONS.md)
        self.assertTrue(any(str(t).startswith("v[0-9]") for t in tags))
        self.assertIn("make_latest: 'false'", raw)
        self.assertIn("merge_release_checksums.py", raw)
        self.assertIn("scripts/plan_batch_release.py", raw)
        # publish 矩阵键是 dir/manifest_name/version/tag(来自 plan_batch_release.py),
        # 不得引用不存在的 matrix.plugin(实测导致 --plugin 为空、发布校验全挂)
        self.assertIn("${{ matrix.dir }}", raw)
        self.assertNotIn("${{ matrix.plugin }}", raw)
        # artifact 名必须用全局唯一 leg id:同 target 跨 runner 的两条 leg1 会撞名,
        # download pattern 合并时同名 artifact 只取其一,静默丢产物(实测)
        self.assertIn("name: batch-${{ matrix.id }}", raw)

        # catalog 刷新必须单作业收口:其余作业不得直接写浮动 Release
        self.assertIn("refresh-catalog", doc["jobs"])
        for job_name, job in doc["jobs"].items():
            if job_name == "refresh-catalog":
                continue
            for step in job.get("steps", []):
                run = step.get("run") or ""
                self.assertNotIn("gh release", run, f"job {job_name} must not write the catalog release")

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
