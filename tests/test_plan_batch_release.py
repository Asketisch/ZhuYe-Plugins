"""Unit tests for the runner-grouped batch-release planner (scripts/plan_batch_release.py)."""

from __future__ import annotations

import sys
import unittest
from pathlib import Path
from unittest import mock

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))

import plan_batch_release  # noqa: E402
import resolve_release_matrix  # noqa: E402


class PlanBatchReleaseTest(unittest.TestCase):
    def test_full_plan_covers_every_plugin_target_exactly_once(self) -> None:
        plan = plan_batch_release.plan_batch_release(check_origin=False)
        dirs = [p["dir"] for p in plan["plugins"]]
        self.assertEqual(len(dirs), 42)
        self.assertEqual(len(set(dirs)), len(dirs))

        expected: set[tuple[str, str]] = set()
        for entry in plan_batch_release.catalog_releasable_plugins():
            for triple in entry["targets"]:
                expected.add((entry["dir"], triple))

        seen: list[tuple[str, str]] = []
        for leg in plan["legs"]:
            for task in leg["tasks"]:
                seen.append((task["dir"], task["target"]))
        self.assertEqual(sorted(seen), sorted(expected))
        self.assertEqual(len(seen), len(set(seen)), "each (plugin, target) must appear exactly once")

    def test_legs_respect_chunk_cap_runner_map_and_linux_deps_flags(self) -> None:
        plan = plan_batch_release.plan_batch_release(check_origin=False)
        for leg in plan["legs"]:
            self.assertLessEqual(len(leg["tasks"]), plan_batch_release.MAX_TASKS_PER_LEG)
            self.assertTrue(leg["toolchain_targets"])
            leg_plugins = set()
            for task in leg["tasks"]:
                expected_runner = plan_batch_release._resolve_runner(task["dir"], task["target"])
                self.assertEqual(leg["runner"], expected_runner)
                expected_extra = plan_batch_release._resolve_extra_args(task["dir"], task["target"])
                self.assertEqual(task["extra_args"], expected_extra)
                self.assertIn(task["target"], leg["targets"])
                leg_plugins.add(task["dir"])

            is_linux = leg["runner"].startswith("ubuntu-")
            self.assertEqual(leg["needs_linux_gui_deps"], is_linux and "computer-use" in leg_plugins)
            self.assertEqual(leg["needs_linux_cpp_deps"], is_linux and "memory-distill" in leg_plugins)

    def test_leg_ids_are_globally_unique(self) -> None:
        """Every build leg id must be globally unique across runners so artifacts never collide."""
        plan = plan_batch_release.plan_batch_release(check_origin=False)
        ids = [leg["id"] for leg in plan["legs"]]
        self.assertEqual(len(ids), len(set(ids)))
        for leg in plan["legs"]:
            self.assertIn(leg["runner"], leg["id"])

    def test_macos_coalesces_both_arches_for_small_batches(self) -> None:
        """1-2 plugins should coalesce arm64+x64 onto one macos-15 leg to halve macOS jobs."""
        plan = plan_batch_release.plan_batch_release(plugins=["kms", "shell"], check_origin=False)
        mac_legs = [leg for leg in plan["legs"] if leg["runner"] == "macos-15"]
        self.assertEqual(len(mac_legs), 1)
        self.assertEqual(mac_legs[0]["targets"], ["aarch64-apple-darwin", "x86_64-apple-darwin"])
        self.assertEqual(mac_legs[0]["toolchain_targets"], "aarch64-apple-darwin,x86_64-apple-darwin")
        self.assertEqual(len(mac_legs[0]["tasks"]), 4)

    def test_computer_use_isolated_from_ubuntu_2204_glibc_group(self) -> None:
        """computer-use 在 x86_64-linux 需 ubuntu-24.04,不得混入 ubuntu-22.04 老 glibc 组。"""
        plan = plan_batch_release.plan_batch_release(check_origin=False)
        legs = [
            leg
            for leg in plan["legs"]
            if "x86_64-unknown-linux-gnu" in leg["targets"]
        ]
        runners = {leg["runner"] for leg in legs}
        self.assertIn("ubuntu-22.04", runners)
        self.assertIn("ubuntu-24.04", runners)
        for leg in legs:
            dirs = [t["dir"] for t in leg["tasks"]]
            if leg["runner"] == "ubuntu-22.04":
                self.assertNotIn("computer-use", dirs)
                self.assertFalse(leg["needs_linux_gui_deps"])
            else:
                self.assertEqual(dirs, ["computer-use"])
                self.assertTrue(leg["needs_linux_gui_deps"])

    def test_chunking_keeps_same_target_contiguous_on_macos(self) -> None:
        plan = plan_batch_release.plan_batch_release(check_origin=False)
        mac_legs = [leg for leg in plan["legs"] if leg["runner"] == "macos-15"]
        self.assertEqual([leg["leg"] for leg in mac_legs], list(range(1, 22)))
        self.assertEqual([len(leg["tasks"]) for leg in mac_legs], [4] * 20 + [2])
        # Same-target tasks are contiguous across legs (at most one boundary leg spans two arches).
        self.assertLessEqual(sum(len(leg["targets"]) > 1 for leg in mac_legs), 1)

    def test_plugins_override_skips_origin_check(self) -> None:
        plan = plan_batch_release.plan_batch_release(plugins=["kms", "plugin-demo"], check_origin=False)
        self.assertEqual([p["dir"] for p in plan["plugins"]], ["kms", "plugin-demo"])
        # kms: 1 macos-15 (arm64+x64), 2 linux, 2 windows = 5 legs; plugin-demo: 1 ubuntu-latest leg
        self.assertEqual(len(plan["legs"]), 6)
        demo_leg = next(leg for leg in plan["legs"] if leg["runner"] == "ubuntu-latest")
        self.assertEqual(demo_leg["toolchain_targets"], "wasm32-wasip2")
        self.assertEqual(demo_leg["targets_key"], "any")
        self.assertFalse(demo_leg["needs_linux_gui_deps"])
        self.assertFalse(demo_leg["needs_linux_cpp_deps"])
        self.assertEqual(plan["plugins"][1]["tag"], "plugin-demo-v0.1.0")

    def test_origin_check_filters_published_tags(self) -> None:
        with mock.patch.object(
            plan_batch_release, "tag_exists_on_origin", side_effect=lambda tag, cwd=None: tag != "kms-v0.1.0"
        ):
            plan = plan_batch_release.plan_batch_release()
        self.assertEqual([p["dir"] for p in plan["plugins"]], ["kms"])

    def test_unknown_or_non_releasable_plugin_fails_loudly(self) -> None:
        with self.assertRaises(ValueError):
            plan_batch_release.plan_batch_release(plugins=["no-such-plugin"], check_origin=False)
        with self.assertRaises(ValueError):
            plan_batch_release.plan_batch_release(plugins=["web-search"], check_origin=False)

    def test_publish_matrix_metadata_matches_single_plugin_resolver(self) -> None:
        plan = plan_batch_release.plan_batch_release(plugins=["remote-connect"], check_origin=False)
        single = resolve_release_matrix.resolve_plugin_release(plugin="remote-connect")
        entry = plan["plugins"][0]
        self.assertEqual(entry["tag"], single["tag"])
        self.assertEqual(entry["manifest_name"], single["manifest_name"])
        self.assertEqual(entry["version"], single["version"])

    def test_github_output_writes_legs_plugins_has_changes(self) -> None:
        import tempfile

        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp) / "gh-output.txt"
            with mock.patch.object(
                plan_batch_release, "tag_exists_on_origin", side_effect=lambda tag, cwd=None: False
            ):
                plan_batch_release.main(["--plugins", "kms", "--github-output", str(out)])
            content = out.read_text(encoding="utf-8")
        self.assertIn("has_changes=true", content)
        self.assertIn('"dir":"kms"', content.replace(" ", ""))
        self.assertIn("toolchain_targets", content)

    def test_missing_e2e_script_blocks_batch_plan(self) -> None:
        import tempfile

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "plugins" / "alpha").mkdir(parents=True)
            (root / "plugins" / "alpha" / "plugin.toml").write_text(
                'name = "alpha"\nversion = "0.1.0"\n', encoding="utf-8"
            )
            (root / "plugins" / "catalog.toml").write_text(
                '[[plugins]]\ndir = "alpha"\nkind = "binary-release"\nhosts = ["cli"]\ntargets = ["x86_64-unknown-linux-gnu"]\n',
                encoding="utf-8",
            )
            with self.assertRaises(ValueError) as ctx:
                plan_batch_release.plan_batch_release(root_dir=root, check_origin=False)
            self.assertIn("e2e_script", str(ctx.exception))

    def test_verify_mode_marks_cross_targets_layout_only(self) -> None:
        plan = plan_batch_release.plan_batch_release(plugins=["kms"], check_origin=False)
        modes = {t["target"]: t["verify_mode"] for leg in plan["legs"] for t in leg["tasks"]}
        self.assertEqual(modes["aarch64-apple-darwin"], "full")
        self.assertEqual(modes["x86_64-apple-darwin"], "layout-only")
        self.assertEqual(modes["x86_64-unknown-linux-gnu"], "full")


if __name__ == "__main__":
    unittest.main()
