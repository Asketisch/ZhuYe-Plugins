#!/usr/bin/env python3
"""Standalone E2E test for `paper-cite` (reading inbox, BibTeX validator, formats, offline DOI gate)."""

from __future__ import annotations

from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from harness import E2EContext, run_plugin_e2e_main  # noqa: E402


def run_e2e(ctx: E2EContext) -> None:
    sample_bib = (
        "@article{vaswani2017,\n"
        "  title = {Attention Is All You Need},\n"
        "  author = {Vaswani, Ashish and Shazeer, Noam},\n"
        "  year = {2017},\n"
        "  journal = {NeurIPS}\n"
        "}\n"
        "@article{vaswani2017,\n"
        "  title = {Duplicate Entry},\n"
        "  author = {Nobody},\n"
        "  year = {2018}\n"
        "}\n"
    )

    def check_inbox_bibtex_and_gate() -> str:
        with ctx.open_mcp(config_overrides={"allow_network": False, "default_style": "apa"}) as client:
            init = client.initialize()
            assert init["serverInfo"]["name"] == "zhuye-paper-cite", init

            added = client.call_json(
                "cite_add",
                {
                    "title": "Standalone Plugin Testing",
                    "authors": ["Alice Smith", "Bob Lee"],
                    "year": 2026,
                    "venue": "SE Conf",
                    "doi": "10.1000/xyz123",
                    "tags": ["testing"],
                },
            )
            assert added["added"] is True, added
            key = added["key"]

            dup = client.call_json(
                "cite_add",
                {"title": "Standalone Plugin Testing", "doi": "10.1000/xyz123"},
            )
            assert dup.get("duplicate") is True, dup

            upd = client.call_json(
                "cite_update",
                {"key": key, "status": "done", "rating": 5, "add_tags": ["e2e"], "append_note": "Great methodology"},
            )
            assert upd["status"] == "done" and upd["rating"] == 5, upd

            lst = client.call_json("cite_list", {"tag": "e2e"})
            assert lst["count"] == 1, lst

            for style in ("apa", "ieee", "mla", "gbt7714", "bibtex"):
                formatted = client.call_text("cite_format", {"key": key, "style": style})
                assert "Standalone Plugin Testing" in formatted, f"{style}: {formatted}"

            parsed = client.call_json("cite_parse_bibtex", {"bibtex": sample_bib, "import": True})
            assert parsed["entry_count"] >= 2 and parsed["warnings"], parsed

            matrix = client.call_text("cite_export_matrix", {})
            assert "Standalone Plugin Testing" in matrix and "|" in matrix, matrix

            # Offline DOI lookup fails cleanly
            err = client.call_text("cite_lookup_doi", {"doi": "10.1000/xyz123"}, expect_error=True)
            assert "allow_network" in err, err
            client.assert_unknown_method_rejected()
        return "inbox dedup/update + 5 citation styles + BibTeX duplicate warn/import + matrix + DOI offline gate"

    ctx.checks.run("paper_cite_lifecycle", check_inbox_bibtex_and_gate)


if __name__ == "__main__":
    raise SystemExit(run_plugin_e2e_main("paper-cite", run_e2e, tier="optional-net"))
