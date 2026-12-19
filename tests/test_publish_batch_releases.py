"""Unit tests for single-job batch release publisher (scripts/publish_batch_releases.py)."""

from __future__ import annotations

import hashlib
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest import mock

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))

import publish_batch_releases  # noqa: E402
import resolve_release_matrix  # noqa: E402


def _write_fake_plugin_assets(
    root_dir: Path,
    plugin_dir: str,
    manifest_name: str,
    version: str,
    *,
    e2e_status: str | None = "PASS",
    e2e_verify_mode: str = "full",
) -> None:
    resolved = resolve_release_matrix.resolve_plugin_release(plugin=plugin_dir)
    dest = root_dir / plugin_dir
    dest.mkdir(parents=True, exist_ok=True)
    for item in resolved["matrix"]:
        triple = item["target"]
        names = [f"zhuye-plugin-{manifest_name}-{version}-{triple}.tar.gz"]
        if "windows" in triple or triple == "any":
            names.append(f"zhuye-plugin-{manifest_name}-{version}-{triple}.zip")
        for name in names:
            archive = dest / name
            archive.write_bytes(f"archive:{name}".encode("utf-8"))
            digest = hashlib.sha256(archive.read_bytes()).hexdigest()
            (dest / f"{name}.sha256").write_text(f"{digest}  {name}\n", encoding="utf-8")
    if e2e_status is not None:
        proof = {
            "plugin": plugin_dir,
            "version": version,
            "mode": "archive",
            "verify_mode": e2e_verify_mode,
            "status": e2e_status,
        }
        (dest / f"e2e-result-{plugin_dir}-any.json").write_text(json.dumps(proof), encoding="utf-8")


class PublishBatchReleasesTest(unittest.TestCase):
    def test_refuses_floating_catalog_tag(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            tmp_path = Path(tmp)
            with self.assertRaises(ValueError):
                publish_batch_releases.publish_single_plugin(
                    entry={"dir": "kms", "manifest_name": "kms", "version": "0.1.0", "tag": "catalog"},
                    batch_assets_dir=tmp_path,
                    stage_dir=tmp_path / "stage",
                    target_sha="deadbeef",
                )

    def test_collect_rejects_duplicate_asset_filenames(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            tmp_path = Path(tmp)
            batch_dir = tmp_path / "batch"
            (batch_dir / "leg1").mkdir(parents=True)
            (batch_dir / "leg2").mkdir(parents=True)
            (batch_dir / "leg1" / "zhuye-plugin-kms-0.1.0-aarch64-apple-darwin.tar.gz").write_bytes(b"a")
            (batch_dir / "leg2" / "zhuye-plugin-kms-0.1.0-aarch64-apple-darwin.tar.gz").write_bytes(b"b")
            with self.assertRaises(ValueError):
                publish_batch_releases.collect_plugin_assets(
                    batch_assets_dir=batch_dir,
                    stage_dir=tmp_path / "stage",
                    plugin_dir="kms",
                    manifest_name="kms",
                    version="0.1.0",
                )

    def test_publish_single_plugin_creates_release_with_latest_false_and_checksums(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            tmp_path = Path(tmp)
            batch_dir = tmp_path / "batch"
            stage_dir = tmp_path / "stage"
            _write_fake_plugin_assets(batch_dir, "plugin-demo", "demo", "0.1.0")

            calls: list[list[str]] = []

            def fake_run(cmd: list[str], **kwargs):
                calls.append(cmd)
                if cmd[:3] == ["gh", "release", "view"]:
                    return subprocess.CompletedProcess(cmd, 1, "", "release not found")
                return subprocess.CompletedProcess(cmd, 0, "", "")

            with mock.patch.object(publish_batch_releases.subprocess, "run", side_effect=fake_run):
                publish_batch_releases.publish_single_plugin(
                    entry={"dir": "plugin-demo", "manifest_name": "demo", "version": "0.1.0", "tag": "plugin-demo-v0.1.0"},
                    batch_assets_dir=batch_dir,
                    stage_dir=stage_dir,
                    target_sha="abc1234",
                )

            self.assertEqual(len(calls), 2)
            create_cmd = calls[1]
            self.assertEqual(create_cmd[:4], ["gh", "release", "create", "plugin-demo-v0.1.0"])
            self.assertIn("--latest=false", create_cmd)
            self.assertIn("--target", create_cmd)
            self.assertIn("abc1234", create_cmd)
            # Proof JSON must NOT be uploaded to public GitHub Releases
            self.assertFalse(any("e2e-result-" in arg for arg in create_cmd))
            self.assertTrue((stage_dir / "plugin-demo" / "SHA256SUMS.txt").is_file())

    def test_publish_refuses_missing_failed_or_layout_only_e2e_proof(self) -> None:
        for status, vmode in ((None, "full"), ("FAIL", "full"), ("PASS", "layout-only")):
            with tempfile.TemporaryDirectory() as tmp:
                tmp_path = Path(tmp)
                batch_dir = tmp_path / "batch"
                _write_fake_plugin_assets(
                    batch_dir,
                    "plugin-demo",
                    "demo",
                    "0.1.0",
                    e2e_status=status,
                    e2e_verify_mode=vmode,
                )
                with self.assertRaises(ValueError):
                    publish_batch_releases.publish_single_plugin(
                        entry={"dir": "plugin-demo", "manifest_name": "demo", "version": "0.1.0", "tag": "plugin-demo-v0.1.0"},
                        batch_assets_dir=batch_dir,
                        stage_dir=tmp_path / "stage",
                        target_sha="abc1234",
                        dry_run=True,
                    )

    def test_publish_batch_isolates_failures_so_remaining_plugins_publish(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            tmp_path = Path(tmp)
            batch_dir = tmp_path / "batch"
            stage_dir = tmp_path / "stage"
            _write_fake_plugin_assets(batch_dir, "plugin-demo", "demo", "0.1.0")

            def fake_run(cmd: list[str], **kwargs):
                if cmd[:3] == ["gh", "release", "view"]:
                    return subprocess.CompletedProcess(cmd, 1, "", "release not found")
                return subprocess.CompletedProcess(cmd, 0, "", "")

            plugins = [
                {"dir": "kms", "manifest_name": "kms", "version": "0.1.0", "tag": "kms-v0.1.0"},
                {"dir": "plugin-demo", "manifest_name": "demo", "version": "0.1.0", "tag": "plugin-demo-v0.1.0"},
            ]
            with mock.patch.object(publish_batch_releases.subprocess, "run", side_effect=fake_run):
                succeeded, failed = publish_batch_releases.publish_batch(
                    plugins=plugins,
                    batch_assets_dir=batch_dir,
                    stage_dir=stage_dir,
                    target_sha="abc1234",
                )

            self.assertEqual(succeeded, ["plugin-demo-v0.1.0"])
            self.assertEqual(len(failed), 1)
            self.assertEqual(failed[0][0], "kms-v0.1.0")


if __name__ == "__main__":
    unittest.main()
