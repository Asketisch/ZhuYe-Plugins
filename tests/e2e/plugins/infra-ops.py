#!/usr/bin/env python3
"""Standalone E2E test for `infra-ops` (health, port probe, plain+.gz logs, mutation gate, docker stub)."""

from __future__ import annotations

import gzip
import json
import os
from pathlib import Path
import socket
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from harness import E2EContext, run_plugin_e2e_main  # noqa: E402


def run_e2e(ctx: E2EContext) -> None:
    ws = ctx.sandbox.workspace
    log_text = (
        "2026-12-01T10:00:00Z INFO server started on 127.0.0.1\n"
        "2026-12-01T10:00:01Z WARN slow query 123ms\n"
        "2026-12-01T10:00:02Z ERROR failed request id=11111111-2222-3333-4444-555555555555\n"
        "2026-12-01T10:00:03Z ERROR failed request id=aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee\n"
    )
    plain_log = ws / "app.log"
    gz_log = ws / "app.log.gz"
    plain_log.write_text(log_text, encoding="utf-8")
    with gzip.open(gz_log, "wt", encoding="utf-8") as f:
        f.write(log_text)

    docker_sentinel = ctx.sandbox.tmp / "docker-stub-ran"
    docker_stub = ctx.sandbox.write_stub(
        "docker",
        (
            "import json, pathlib, sys\n"
            f"pathlib.Path({str(docker_sentinel)!r}).write_text('ran', encoding='utf-8')\n"
            "args = sys.argv[1:]\n"
            "if args and args[0] == 'ps':\n"
            "    print('abc123\\tweb\\tnginx:alpine\\tUp 1 min\\t80/tcp')\n"
            "elif args and args[0] == 'inspect':\n"
            "    print(json.dumps([{'Name':'/web','Config':{'Env':['SECRET_TOKEN=supersecret123','OK=1']}}]))\n"
            "else:\n"
            "    print('stub-docker')\n"
        ),
        python_script=True,
    )

    def check_infra_tools() -> str:
        srv = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
        srv.bind(("127.0.0.1", 0))
        srv.listen(2)
        open_port = srv.getsockname()[1]
        closed_srv = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
        closed_srv.bind(("127.0.0.1", 0))
        closed_port = closed_srv.getsockname()[1]
        closed_srv.close()

        try:
            with ctx.open_mcp(
                config_overrides={"allow_container_mutations": False},
                extra_env={"PATH": str(docker_stub.parent)} if os.name == "nt" else None,
                prepend_path=None if os.name == "nt" else [docker_stub.parent],
                secrets=("supersecret123",),
            ) as client:
                init = client.initialize()
                assert init["serverInfo"]["name"] == "zhuye-infra-ops", init

                health = client.call_json("infra_system_health", {})
                assert health["cpuCores"] >= 1 and health["os"], health

                probe = client.call_json(
                    "infra_port_probe",
                    {"host": "127.0.0.1", "ports": [open_port, closed_port], "list_listening": False},
                )
                by_port = {c["port"]: c["open"] for c in probe["tcpChecks"]}
                assert by_port[open_port] is True and by_port[closed_port] is False, probe

                a_plain = client.call_json("infra_log_analyze", {"file_path": str(plain_log)})
                assert a_plain["scannedLines"] == 4 and a_plain["severityCounts"]["error"] == 2, a_plain
                assert a_plain["topPatterns"], a_plain

                a_gz = client.call_json("infra_log_analyze", {"file_path": str(gz_log)})
                assert a_gz["gzip"] is True and a_gz["severityCounts"]["error"] == 2, a_gz

                if os.name == "nt":
                    # Windows 只认 .exe：PATH 上的 .cmd 垫片不会被当作 docker 执行（不经 shell）；
                    # 若 runner 系统目录自带真实 docker.exe，则允许返回合法空列表，但绝不可命中 .cmd 桩。
                    res = client.call_tool("infra_docker_inspect", {"action": "ps"}, expect_error=None)
                    txt = client.extract_text(res)
                    assert not docker_sentinel.exists(), ".cmd docker stub must not execute on Windows"
                    assert "abc123" not in txt, txt
                    if res.get("isError"):
                        assert "无法执行 `docker`" in txt, txt
                    else:
                        parsed = json.loads(txt)
                        assert isinstance(parsed.get("containers"), list), parsed
                else:
                    ps = client.call_json("infra_docker_inspect", {"action": "ps"})
                    assert ps["containers"], ps

                    insp = client.call_json("infra_docker_inspect", {"action": "inspect", "target": "web"})
                    assert "supersecret123" not in str(insp) and "SECRET_TOKEN=***" in str(insp), insp

                # Default allow_container_mutations=false blocks restart/stop/start
                err = client.call_text("infra_docker_action", {"action": "restart", "target": "web"}, expect_error=True)
                assert "allow_container_mutations" in err, err
                client.assert_unknown_method_rejected()
        finally:
            srv.close()
        return "health + TCP probe open/closed + plain/.gz log clustering + docker stub mask + mutation gate"

    ctx.checks.run("infra_ops_diagnostics_and_gates", check_infra_tools)


if __name__ == "__main__":
    raise SystemExit(run_plugin_e2e_main("infra-ops", run_e2e, tier="offline"))
