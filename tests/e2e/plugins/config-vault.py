#!/usr/bin/env python3
"""Standalone E2E test for `config-vault` (doctor, snapshots, redacted diff/export, restore gate)."""

from __future__ import annotations

import os
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from harness import E2EContext, run_plugin_e2e_main  # noqa: E402


def run_e2e(ctx: E2EContext) -> None:
    target_home = ctx.sandbox.zhuye_home
    cfg_toml = target_home / "config.toml"
    secret = "sk-vaultSecretValue123456"
    cfg_toml.write_text(f'api_key = "{secret}"\nmode = "v1"\n', encoding="utf-8")
    (target_home / "settings.toml").write_text("[broken\n", encoding="utf-8")
    if os.name != "nt":
        (target_home / "dangling-link").symlink_to(target_home / "does-not-exist")

    bundle_path = ctx.sandbox.workspace / "portable-bundle.json"

    # 1. Default allow_restore=false blocks restore; doctor flags broken TOML / symlink
    def check_doctor_snapshot_and_gate() -> str:
        with ctx.open_mcp(
            config_overrides={"allow_restore": False, "target_home": str(target_home)},
            secrets=(secret,),
        ) as client:
            init = client.initialize()
            assert init["serverInfo"]["name"] == "zhuye-config-vault", init

            doc = client.call_json("cfg_doctor", {})
            assert doc["healthy"] is False and doc["issue_count"] >= 1, doc

            snap = client.call_json("cfg_snapshot_create", {"label": "baseline"})
            snap_id = snap["id"]
            assert "config.toml" in snap["files"], snap

            lst = client.call_json("cfg_snapshot_list", {})
            assert lst["count"] >= 1

            # Mutate live config and check redacted diff
            cfg_toml.write_text(f'api_key = "{secret}"\nmode = "v2"\n', encoding="utf-8")
            diff = client.call_json("cfg_snapshot_diff", {"from_id": snap_id, "to_id": "live"})
            assert diff["changed_file_count"] >= 1 and secret not in str(diff), diff

            # Portable export redacts secret
            exp = client.call_json("cfg_export_bundle", {"output_path": str(bundle_path)})
            assert exp["redacted"] is True and secret not in bundle_path.read_text(encoding="utf-8")

            # allow_restore=false blocks restore
            err = client.call_text("cfg_snapshot_restore", {"snapshot_id": snap_id}, expect_error=True)
            assert "allow_restore" in err, err

            # Invalid snapshot ID rejected
            bad = client.call_text("cfg_snapshot_diff", {"from_id": "../evil"}, expect_error=True)
            assert "无效快照 ID" in bad, bad
            client.assert_unknown_method_rejected()
        return f"doctor issues={doc['issue_count']} + snapshot + redacted diff/export + restore gate"

    ctx.checks.run("doctor_snapshot_and_redaction", check_doctor_snapshot_and_gate)

    # 2. allow_restore=true restores with safety savepoint
    def check_restore_allowed() -> str:
        with ctx.open_mcp(
            config_overrides={"allow_restore": True, "target_home": str(target_home)},
            secrets=(secret,),
        ) as client:
            client.initialize()
            snaps = client.call_json("cfg_snapshot_list", {})["snapshots"]
            baseline = next(s["id"] for s in snaps if s["label"] == "baseline")
            restored = client.call_json("cfg_snapshot_restore", {"snapshot_id": baseline})
            assert restored["safety_savepoint"], restored
            assert 'mode = "v1"' in cfg_toml.read_text(encoding="utf-8")
        return f"restored from {baseline} with savepoint {restored['safety_savepoint']}"

    ctx.checks.run("restore_with_savepoint", check_restore_allowed)


if __name__ == "__main__":
    raise SystemExit(run_plugin_e2e_main("config-vault", run_e2e, tier="offline"))
