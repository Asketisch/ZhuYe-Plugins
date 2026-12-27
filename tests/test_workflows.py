"""Static checks on ZhuYe-Plugins GitHub Actions workflows and packaging scripts."""

from __future__ import annotations

import pathlib
import subprocess
import tomllib
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[1]
WORKFLOWS = ROOT / ".github" / "workflows"


class WorkflowsTest(unittest.TestCase):
    def test_workflows_tag_only_release_and_single_plugin_isolation(self) -> None:
        try:
            import yaml  # type: ignore[import-not-found]
        except ImportError:
            self.skipTest("PyYAML not installed in local Python environment")

        files = sorted(WORKFLOWS.glob("*.yml"))
        self.assertEqual([f.name for f in files], ["ci.yml", "release-batch.yml", "release-plugin.yml"])
        docs = {}
        for wf in files:
            doc = yaml.safe_load(wf.read_text(encoding="utf-8"))
            self.assertIsInstance(doc, dict, wf.name)
            self.assertTrue(doc.get("jobs"), f"{wf.name} missing jobs")
            docs[wf.name] = doc

        # Releases must trigger only on tag pushes (or manual workflow_dispatch), never on branch pushes.
        for release_wf in ("release-batch.yml", "release-plugin.yml"):
            trigger = docs[release_wf].get(True) or docs[release_wf].get("on") or {}
            push_cfg = trigger.get("push", {})
            self.assertNotIn("branches", push_cfg, f"{release_wf} must not trigger on branch push")
            self.assertTrue(push_cfg.get("tags"), f"{release_wf} must declare tag push trigger")

        ci = docs["ci.yml"]
        rust_steps = ci["jobs"]["rust-workspace"]["steps"]
        toolchain_step = next(s for s in rust_steps if str(s.get("uses", "")).startswith("dtolnay/rust-toolchain"))
        self.assertNotIn("wasm32-wasip2", toolchain_step["with"].get("components", ""))
        self.assertIn("wasm32-wasip2", toolchain_step["with"].get("targets", ""))
        ci_raw = (WORKFLOWS / "ci.yml").read_text(encoding="utf-8")
        self.assertIn("tests/e2e/check_coverage.py --strict", ci_raw)
        self.assertIn("tests/e2e/check_ignored.py", ci_raw)
        self.assertIn("tests/e2e/run.py", ci_raw)
        self.assertIn("tests/e2e/verify_archive.py", ci_raw)

        rel_raw = (WORKFLOWS / "release-plugin.yml").read_text(encoding="utf-8")
        self.assertIn("make_latest: 'false'", rel_raw)
        self.assertIn("merge_release_checksums.py", rel_raw)
        self.assertIn("Swatinem/rust-cache@v2", rel_raw)
        self.assertIn("tests/e2e/check_coverage.py --strict", rel_raw)
        self.assertIn("tests/e2e/verify_archive.py", rel_raw)
        self.assertIn("verify_e2e_proof", rel_raw)
        self.assertIn("INPUT_PLUGIN: ${{ inputs.plugin }}", rel_raw)
        self.assertIn('if [ -n "$INPUT_PLUGIN" ]', rel_raw)
        self.assertNotIn('if [ -n "${{ inputs.plugin }}" ]', rel_raw)
        self.assertNotIn('if [ "${{ github.event_name }}" = "push" ]; then\n            python3 scripts/resolve_release_matrix.py', rel_raw)

    def test_release_batch_groups_builds_caches_and_single_catalog_writer(self) -> None:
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
        self.assertIn("Swatinem/rust-cache@v2", raw)
        self.assertIn("scripts/plan_batch_release.py", raw)
        self.assertIn("scripts/publish_batch_releases.py", raw)
        self.assertIn("tests/e2e/check_coverage.py --strict", raw)
        self.assertIn("tests/e2e/verify_archive.py", raw)
        self.assertNotIn("${{ matrix.plugin }}", raw)
        # artifact 名必须用全局唯一 leg id
        self.assertIn("name: batch-${{ matrix.id }}", raw)

        # publish 收口为单个作业,只下载一次 batch-* 制品并由 publish_batch_releases.py 校验发布
        publish_job = doc["jobs"]["publish"]
        self.assertNotIn("strategy", publish_job)
        pub_raw = (ROOT / "scripts" / "publish_batch_releases.py").read_text(encoding="utf-8")
        self.assertIn("--latest=false", pub_raw)
        self.assertIn("merge_release_checksums", pub_raw)
        self.assertIn("verify_e2e_proof", pub_raw)
        self.assertIn('if tag == "catalog":', pub_raw)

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
            if entry["kind"] not in ("binary-release", "example", "desktop-tier0", "desktop-wasm"):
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
