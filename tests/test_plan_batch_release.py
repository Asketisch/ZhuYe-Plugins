"""Unit tests for the grouped batch-release planner (scripts/plan_batch_release.py)."""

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
        self.assertEqual(len(dirs), 9)
        self.assertEqual(len(set(dirs)), len(dirs))

        expected: set[tuple[str, str]] = set()
        for entry in plan_batch_release.catalog_releasable_plugins():
            for triple in entry["targets"]:
                expected.add((entry["dir"], triple))

        seen: list[tuple[str, str]] = []
        for leg in plan["legs"]:
            for member in leg["plugins"]:
                seen.append((member["dir"], leg["target"]))
        self.assertEqual(sorted(seen), sorted(expected))
        self.assertEqual(len(seen), len(set(seen)), "each (plugin, target) must appear exactly once")

    def test_legs_respect_chunk_cap_and_runner_map(self) -> None:
        plan = plan_batch_release.plan_batch_release(check_origin=False)
        for leg in plan["legs"]:
            self.assertLessEqual(len(leg["plugins"]), plan_batch_release.MAX_PLUGINS_PER_LEG)
            for member in leg["plugins"]:
                expected_runner = plan_batch_release._resolve_runner(member["dir"], leg["target"])
                self.assertEqual(leg["runner"], expected_runner)
                expected_extra = plan_batch_release._resolve_extra_args(member["dir"], leg["target"])
                self.assertEqual(member["extra_args"], expected_extra)

    def test_leg_ids_are_globally_unique(self) -> None:
        """(target, leg) 跨 runner 会撞名,artifact 名必须依赖全局唯一 id(实测丢产物)。"""
        plan = plan_batch_release.plan_batch_release(check_origin=False)
        ids = [leg["id"] for leg in plan["legs"]]
        self.assertEqual(len(ids), len(set(ids)))
        for leg in plan["legs"]:
            self.assertIn(leg["target"], leg["id"])
            self.assertIn(leg["runner"], leg["id"])

    def test_computer_use_isolated_from_ubuntu_2204_glibc_group(self) -> None:
        """computer-use 在 x86_64-linux 需 ubuntu-24.04,不得混入 ubuntu-22.04 老 glibc 组。"""
        plan = plan_batch_release.plan_batch_release(check_origin=False)
        legs = [
            leg
            for leg in plan["legs"]
            if leg["target"] == "x86_64-unknown-linux-gnu"
        ]
        runners = {leg["runner"] for leg in legs}
        self.assertIn("ubuntu-22.04", runners)
        self.assertIn("ubuntu-24.04", runners)
        for leg in legs:
            dirs = [m["dir"] for m in leg["plugins"]]
            if leg["runner"] == "ubuntu-22.04":
                self.assertNotIn("computer-use", dirs)
            else:
                self.assertEqual(dirs, ["computer-use"])

    def test_chunking_splits_groups_over_max_per_leg(self) -> None:
        plan = plan_batch_release.plan_batch_release(check_origin=False)
        groups: dict[tuple[str, str], list[str]] = {}
        for leg in plan["legs"]:
            key = (leg["target"], leg["runner"])
            groups.setdefault(key, [])
            groups[key].extend(m["dir"] for m in leg["plugins"])
        big = groups[("aarch64-apple-darwin", "macos-15")]
        self.assertEqual(len(big), 8)
        legs_for_target = [
            leg for leg in plan["legs"] if (leg["target"], leg["runner"]) == ("aarch64-apple-darwin", "macos-15")
        ]
        self.assertEqual([leg["leg"] for leg in legs_for_target], [1, 2])
        self.assertEqual([len(leg["plugins"]) for leg in legs_for_target], [4, 4])

    def test_plugins_override_skips_origin_check(self) -> None:
        plan = plan_batch_release.plan_batch_release(plugins=["kms", "plugin-demo"], check_origin=False)
        self.assertEqual([p["dir"] for p in plan["plugins"]], ["kms", "plugin-demo"])
        self.assertEqual(len(plan["legs"]), 7)  # kms 6 targets + plugin-demo any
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
        self.assertIn("leg", content)


if __name__ == "__main__":
    unittest.main()
