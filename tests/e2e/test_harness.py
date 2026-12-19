"""L2 self-tests for the standalone E2E harness, manifest loader, and archive auditor."""

from __future__ import annotations

import hashlib
import json
from pathlib import Path
import sys
import tarfile
import tempfile
import threading
import tomllib
import unittest

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tests" / "e2e"))

import check_coverage  # noqa: E402
import check_ignored  # noqa: E402
import harness  # noqa: E402
import verify_archive  # noqa: E402


class HarnessSelfTest(unittest.TestCase):
    def test_manifest_loader_rejects_unsupported_placeholders(self) -> None:
        with self.assertRaises(ValueError) as ctx:
            harness.ManifestLoader.validate_placeholders(
                "${PLUGIN_ROOT}/bin/${PLATFORM_TRIPLE}/srv${EXE_EXT}",
                context="sample",
            )
        self.assertIn("${PLATFORM_TRIPLE}", str(ctx.exception))
        self.assertIn("${EXE_EXT}", str(ctx.exception))

    def test_all_disk_plugin_manifests_use_only_host_supported_placeholders(self) -> None:
        errors: list[str] = []
        for ptoml in sorted((ROOT / "plugins").glob("*/plugin.toml")):
            pdir = ptoml.parent
            try:
                harness.ManifestLoader.load_mcp_servers(pdir)
                harness.ManifestLoader.load_hooks(pdir)
            except Exception as exc:  # noqa: BLE001
                errors.append(f"{pdir.name}: {exc}")
        self.assertEqual(errors, [], "Manifest host-parity violations:\n" + "\n".join(errors))

    def test_resolve_plugin_bin_command_prefers_target_then_flat(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            triple = harness.host_target_triple()
            exe = harness.exe_suffix(triple)
            flat = root / "bin" / f"demo-srv{exe}"
            flat.parent.mkdir(parents=True)
            flat.write_text("flat", encoding="utf-8")
            self.assertEqual(
                harness.ManifestLoader.resolve_plugin_bin_command("${PLUGIN_ROOT}/bin/demo-srv", root, target=triple),
                str(flat),
            )
            scoped = root / "bin" / triple / f"demo-srv{exe}"
            scoped.parent.mkdir(parents=True)
            scoped.write_text("scoped", encoding="utf-8")
            self.assertEqual(
                harness.ManifestLoader.resolve_plugin_bin_command("${PLUGIN_ROOT}/bin/demo-srv", root, target=triple),
                str(scoped),
            )

    def test_mcp_client_detects_stdout_pollution_and_clean_exit(self) -> None:
        with harness.PluginHostSandbox("selftest-mcp") as sb:
            dirty_srv = sb.write_stub(
                "dirty_mcp",
                "import sys\nprint('not json log leak', flush=True)\n",
                python_script=True,
            )
            cmd = [sys.executable, str(dirty_srv)] if dirty_srv.suffix != ".cmd" else [str(dirty_srv)]
            with harness.McpStdioClient(cmd, cwd=sb.workspace, env=sb.base_env(), default_timeout=5.0) as client:
                with self.assertRaises(AssertionError) as ctx:
                    client.initialize()
                self.assertIn("stdout purity violation", str(ctx.exception))

            clean_srv = sb.write_stub(
                "clean_mcp",
                (
                    "import json, sys\n"
                    "for line in sys.stdin:\n"
                    "    m = json.loads(line)\n"
                    "    if m.get('method', '').startswith('notifications/'): continue\n"
                    "    if m['method'] == 'initialize':\n"
                    "        r = {'protocolVersion':'2025-06-18','serverInfo':{'name':'s','version':'1'}}\n"
                    "    elif m['method'] == 'tools/list':\n"
                    "        r = {'tools':[{'name':'echo','inputSchema':{'type':'object'}}]}\n"
                    "    elif m['method'] == 'tools/call':\n"
                    "        r = {'content':[{'type':'text','text':'hi'}],'isError':False}\n"
                    "    else:\n"
                    "        print(json.dumps({'jsonrpc':'2.0','id':m['id'],'error':{'code':-32601,'message':'nope'}}), flush=True); continue\n"
                    "    print(json.dumps({'jsonrpc':'2.0','id':m['id'],'result':r}), flush=True)\n"
                ),
                python_script=True,
            )
            cmd2 = [sys.executable, str(clean_srv)] if clean_srv.suffix != ".cmd" else [str(clean_srv)]
            with harness.McpStdioClient(cmd2, cwd=sb.workspace, env=sb.base_env(), default_timeout=5.0) as client:
                info = client.initialize()
                self.assertEqual(info["serverInfo"]["name"], "s")
                self.assertEqual(client.call_text("echo", {}), "hi")
                client.assert_unknown_method_rejected()

    def test_checks_rejects_empty_and_strict_rejects_skip(self) -> None:
        empty = harness.Checks()
        self.assertEqual(empty.status(), "FAIL")
        skipped = harness.Checks()
        skipped.skip("opt", "missing dep")
        self.assertEqual(skipped.status(strict=False), "SKIP")
        self.assertEqual(skipped.status(strict=True), "FAIL")

    def test_redaction_strips_secrets(self) -> None:
        raw = "Authorization: Bearer super_secret_token_123 and custom=mysecretval"
        red = harness.redact_text(raw, ("mysecretval",))
        self.assertNotIn("super_secret_token_123", red)
        self.assertNotIn("mysecretval", red)
        val = harness.redact_value({"api_key": "k12345", "ok": "hello"})
        self.assertEqual(val["api_key"], "[REDACTED]")
        self.assertEqual(val["ok"], "hello")

    def test_local_http_mock_and_remote_ipc_mock(self) -> None:
        with harness.LocalHttpMock() as http:
            import urllib.request

            with urllib.request.urlopen(f"{http.url}/ping", timeout=3) as resp:
                self.assertEqual(resp.status, 200)
            self.assertEqual(http.requests[0]["path"], "/ping")

        with harness.RemoteIpcHostMock(timeout=5.0) as ipc:
            received: dict = {}

            def server_side() -> None:
                ipc.accept()
                received["msg"] = ipc.recv()
                ipc.send({"ok": True})

            t = threading.Thread(target=server_side, daemon=True)
            t.start()
            import socket

            with socket.create_connection(("127.0.0.1", ipc.port), timeout=3) as cli:
                harness.send_ipc_frame(cli, {"hello": "world"})
                ack = harness.recv_ipc_frame(cli, timeout=3)
            t.join(timeout=2)
            self.assertEqual(received["msg"], {"hello": "world"})
            self.assertEqual(ack, {"ok": True})

    def test_verify_archive_rejects_tampered_checksum_and_residue(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp)
            # Build fake plugin root matching kms manifest/version.
            manifest = tomllib.loads((ROOT / "plugins" / "kms" / "plugin.toml").read_text(encoding="utf-8"))
            triple = harness.host_target_triple()
            pkg = t / "kms"
            (pkg / "bin" / triple).mkdir(parents=True)
            (pkg / "plugin.toml").write_text((ROOT / "plugins" / "kms" / "plugin.toml").read_text(encoding="utf-8"), encoding="utf-8")
            (pkg / ".mcp.json").write_text((ROOT / "plugins" / "kms" / ".mcp.json").read_text(encoding="utf-8"), encoding="utf-8")
            fake_bin = pkg / "bin" / triple / f"zhuye-kms-server{harness.exe_suffix(triple)}"
            fake_bin.write_bytes(b"#!/bin/sh\necho hi\n")
            fake_bin.chmod(0o755)
            # Plant forbidden residue file.
            (pkg / "leak.bak").write_text("oops", encoding="utf-8")

            archive = t / f"zhuye-plugin-{manifest['name']}-{manifest['version']}-{triple}.tar.gz"
            with tarfile.open(archive, "w:gz") as tf:
                tf.add(pkg, arcname="kms")
            bad_sidecar = t / f"{archive.name}.sha256"
            bad_sidecar.write_text("0" * 64 + f"  {archive.name}\n", encoding="utf-8")

            res = verify_archive.verify_archive(
                plugin_dir_name="kms",
                archive=archive,
                target=triple,
                layout_only=True,
                strict=True,
            )
            self.assertEqual(res["status"], "FAIL")
            failed_names = {c["name"] for c in res["checks"] if c["status"] == "fail"}
            self.assertIn("sidecar_sha256", failed_names)
            self.assertIn("no_forbidden_residue", failed_names)

            # Fix sidecar & remove residue -> layout-only passes.
            (pkg / "leak.bak").unlink()
            with tarfile.open(archive, "w:gz") as tf:
                tf.add(pkg, arcname="kms")
            good_digest = hashlib.sha256(archive.read_bytes()).hexdigest()
            bad_sidecar.write_text(f"{good_digest}  {archive.name}\n", encoding="utf-8")
            ok_res = verify_archive.verify_archive(
                plugin_dir_name="kms",
                archive=archive,
                target=triple,
                layout_only=True,
                strict=True,
            )
            self.assertEqual(ok_res["status"], "PASS", ok_res["checks"])

    def test_check_ignored_auditor(self) -> None:
        log = "\n".join(
            [
                "test a::b ... ok",
                "test real_lfm25_distill_consolidate_and_bm25_enrichment ... ignored, needs gguf",
                "test result: ok. 1 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out",
            ]
        )
        ok = check_ignored.audit_cargo_test_log(log)
        self.assertTrue(ok["ok"])
        self.assertEqual(len(ok["allowlisted"]), 1)

        bad_log = "\n".join(
            [
                "test sneaky_skip ... ignored",
                "test result: ok. 1 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out",
            ]
        )
        bad = check_ignored.audit_cargo_test_log(bad_log)
        self.assertFalse(bad["ok"])
        self.assertEqual(bad["unexpected"], ["sneaky_skip"])

    def test_check_coverage_catches_missing_and_orphan(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            r = Path(tmp)
            (r / "plugins").mkdir()
            (r / "tests" / "e2e" / "plugins").mkdir(parents=True)
            (r / "plugins" / "catalog.toml").write_text(
                '[[plugins]]\ndir = "alpha"\nkind = "binary-release"\nhosts = ["cli"]\n',
                encoding="utf-8",
            )
            (r / "tests" / "e2e" / "plugins" / "orphan.py").write_text("x = 1\n", encoding="utf-8")
            rep = check_coverage.audit_e2e_coverage(r)
            self.assertFalse(rep["ok"])
            self.assertEqual(len(rep["missing"]), 1)
            self.assertEqual(rep["orphans"], ["tests/e2e/plugins/orphan.py"])


if __name__ == "__main__":
    unittest.main()
