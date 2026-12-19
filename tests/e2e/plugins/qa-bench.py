#!/usr/bin/env python3
"""Standalone E2E test for `qa-bench` (JUnit/LCOV/cargo test parsers, regression gate, HTTP bench)."""

from __future__ import annotations

from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from harness import E2EContext, LocalHttpMock, run_plugin_e2e_main  # noqa: E402


def run_e2e(ctx: E2EContext) -> None:
    ws = ctx.sandbox.workspace
    junit = ws / "junit.xml"
    junit.write_text(
        '<testsuites><testsuite name="s1">'
        '<testcase classname="c" name="ok_case" time="0.05"/>'
        '<testcase classname="c" name="fail_case" time="0.12"><failure message="boom">trace</failure></testcase>'
        '<testcase classname="c" name="skip_case" time="0.00"><skipped/></testcase>'
        "</testsuite></testsuites>",
        encoding="utf-8",
    )
    lcov = ws / "lcov.info"
    lcov.write_text("SF:src/lib.rs\nFNF:2\nFNH:1\nLF:10\nLH:8\nend_of_record\n", encoding="utf-8")

    with LocalHttpMock() as http:
        def check_parsers_and_ssrf() -> str:
            with ctx.open_mcp(config_overrides={"allow_private_networks": False}) as client:
                init = client.initialize()
                assert init["serverInfo"]["name"] == "zhuye-qa-bench-server", init

                j = client.call_json("qa_parse_junit", {"xml_path": str(junit)})
                assert j["totalCases"] == 3 and j["failedCases"] == 1 and j["skippedCases"] == 1, j

                lc = client.call_json("qa_parse_lcov", {"lcov_path": str(lcov)})
                assert lc["fileCount"] == 1 and abs(lc["overallLineCoveragePct"] - 80.0) < 0.1, lc

                ct = client.call_json(
                    "qa_parse_cargo_test",
                    {"raw_text": "test a::one ... ok\ntest a::two ... FAILED\ntest a::three ... ignored\n"},
                )
                assert ct["passedCount"] == 1 and ct["failedCount"] == 1 and ct["ignoredCount"] == 1, ct

                reg = client.call_json(
                    "qa_compare_runs",
                    {
                        "baseline": {"failedCount": 0, "overallLineCoveragePct": 90.0, "p95Ms": 20.0},
                        "candidate": {"failedCount": 2, "overallLineCoveragePct": 70.0, "p95Ms": 50.0},
                    },
                )
                assert reg["regressed"] is True and reg["alerts"], reg

                client.call_text("qa_http_bench", {"url": f"{http.url}/bench"}, expect_error=True)
                assert not http.requests, "SSRF guard leaked bench request to 127.0.0.1!"
            return "JUnit + LCOV + cargo test + regression gate + default SSRF block"

        ctx.checks.run("parsers_regression_and_ssrf", check_parsers_and_ssrf)

        def check_http_bench() -> str:
            with ctx.open_mcp(config_overrides={"allow_private_networks": True, "max_requests": 20}) as client:
                client.initialize()
                bench = client.call_json(
                    "qa_http_bench",
                    {"url": f"{http.url}/ping", "total_requests": 6, "concurrency": 2},
                )
                assert bench["totalRequests"] == 6 and bench["errorCount"] == 0, bench
                assert bench["requestsPerSec"] > 0 and "p95" in bench["latencyMs"], bench
                client.assert_unknown_method_rejected()
            return f"6 concurrent requests ok (rps={bench['requestsPerSec']:.1f})"

        ctx.checks.run("loopback_http_bench", check_http_bench)


if __name__ == "__main__":
    raise SystemExit(run_plugin_e2e_main("qa-bench", run_e2e, tier="loopback"))
