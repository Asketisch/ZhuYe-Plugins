#!/usr/bin/env python3
"""Standalone E2E test for `diagram-studio` (SVG charts, arch diagrams, Mermaid lint/fix)."""

from __future__ import annotations

from pathlib import Path
import sys
import xml.etree.ElementTree as ET

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from harness import E2EContext, run_plugin_e2e_main  # noqa: E402


def run_e2e(ctx: E2EContext) -> None:
    ws = ctx.sandbox.workspace
    chart_out = ws / "bar.svg"
    arch_out = ws / "arch.svg"

    def check_diagrams() -> str:
        with ctx.open_mcp(config_overrides={"default_theme": "zhuye-light", "strict_mermaid": True}) as client:
            init = client.initialize()
            assert init["serverInfo"]["name"] == "zhuye-diagram-studio", init
            tools = {t["name"] for t in client.list_tools()}
            assert {"diagram_validate_mermaid", "diagram_chart_svg", "diagram_arch_svg", "diagram_repo_graph"} <= tools

            bar = client.call_json(
                "diagram_chart_svg",
                {
                    "chart_type": "bar",
                    "title": "Latency Budget",
                    "labels": ["p50", "p95", "p99"],
                    "series": [{"name": "ms", "values": [12, 34, 88]}],
                    "output_path": str(chart_out),
                },
            )
            root = ET.fromstring(bar["svg"])
            assert root.tag.endswith("svg") and "Latency Budget" in bar["svg"] and chart_out.is_file()

            arch = client.call_json(
                "diagram_arch_svg",
                {
                    "title": "Plugin Bus",
                    "nodes": [
                        {"id": "host", "label": "Host", "layer": 0},
                        {"id": "srv", "label": "MCP Server", "layer": 1},
                    ],
                    "edges": [{"from": "host", "to": "srv", "label": "stdio"}],
                    "output_path": str(arch_out),
                },
            )
            arch_root = ET.fromstring(arch["svg"])
            assert arch_root.tag.endswith("svg") and "MCP Server" in arch["svg"] and arch_out.is_file()

            # Deliberately flawed Mermaid (unquoted parens in node label)
            lint = client.call_json(
                "diagram_validate_mermaid",
                {"source": "flowchart TD\n  A[Start (Init)] --> B[Done]\n", "strict": True},
            )
            assert lint["diagramType"] == "flowchart"
            assert lint["diagnosticCount"] >= 1 or lint["valid"] is False, lint
            assert "fixedSource" in lint

            # Empty repo triggers clear error on diagram_repo_graph
            err = client.call_text("diagram_repo_graph", {"root_path": str(ws)}, expect_error=True)
            assert "Cargo" in err, err

            # Minimal Cargo.toml workspace succeeds
            (ws / "Cargo.toml").write_text('[package]\nname = "demo-pkg"\nversion = "0.1.0"\n', encoding="utf-8")
            rg = client.call_json("diagram_repo_graph", {"root_path": str(ws)})
            assert rg["packageCount"] == 1 and "demo-pkg" in rg["mermaid"], rg
            client.assert_unknown_method_rejected()
        return "bar/arch SVG XML valid + mermaid lint + cargo repo graph"

    ctx.checks.run("svg_mermaid_and_repo_graph", check_diagrams)


if __name__ == "__main__":
    raise SystemExit(run_plugin_e2e_main("diagram-studio", run_e2e, tier="offline"))
