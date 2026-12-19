#!/usr/bin/env python3
"""Standalone E2E test for `repo-pack` (token budget, binary skip, secret masking, pagination)."""

from __future__ import annotations

from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from harness import E2EContext, run_plugin_e2e_main  # noqa: E402


def run_e2e(ctx: E2EContext) -> None:
    ws = ctx.sandbox.workspace
    secret = "sk-packSecretLeakedKey123456"
    (ws / "src").mkdir(parents=True, exist_ok=True)
    (ws / "node_modules").mkdir(parents=True, exist_ok=True)
    (ws / "src" / "main.rs").write_text(f'// comment\n\nfn main() {{ let k = "{secret}"; }}\n', encoding="utf-8")
    (ws / "node_modules" / "ignored.js").write_text("module.exports = 1;\n", encoding="utf-8")
    (ws / "blob.bin").write_bytes(b"\x00\x01\x02binary")
    out_file = ws / "bundle.xml"

    def check_pack_and_mask() -> str:
        with ctx.open_mcp(config_overrides={"mask_secrets": True, "allow_write": True}, secrets=(secret,)) as client:
            init = client.initialize()
            assert init["serverInfo"]["name"] == "zhuye-repo-pack", init

            est = client.call_json("pack_estimate_tokens", {"repo_path": str(ws)})
            assert est["total_files"] == 1 and est["total_est_tokens"] > 0, est

            tree = client.call_text("pack_tree", {"repo_path": str(ws)})
            assert "src/main.rs" in tree and "ignored.js" not in tree and "blob.bin" not in tree, tree

            xml = client.call_text("pack_repository", {"repo_path": str(ws), "format": "xml", "compress": True})
            assert "<repository>" in xml and "src/main.rs" in xml, xml
            assert secret not in xml and "REDACTED" in xml, "secret was not masked!"

            written = client.call_json("pack_repository", {"repo_path": str(ws), "format": "xml", "output_path": str(out_file)})
            assert written["files"] == 1 and out_file.is_file() and secret not in out_file.read_text(encoding="utf-8")
            client.assert_unknown_method_rejected()
        return "estimate/tree/binary+glob skip/secret masking/compress/output_path"

    ctx.checks.run("pack_and_secret_masking", check_pack_and_mask)

    def check_allow_write_false() -> str:
        with ctx.open_mcp(config_overrides={"allow_write": False}) as client:
            client.initialize()
            err = client.call_text(
                "pack_repository",
                {"repo_path": str(ws), "output_path": str(ws / "blocked.xml")},
                expect_error=True,
            )
            assert "allow_write" in err, err
        return "allow_write=false blocks file export"

    ctx.checks.run("allow_write_gate", check_allow_write_false)


if __name__ == "__main__":
    raise SystemExit(run_plugin_e2e_main("repo-pack", run_e2e, tier="offline"))
