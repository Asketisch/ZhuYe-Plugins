#!/usr/bin/env python3
"""Standalone E2E test for `doc-studio` (pure-Rust XLSX/DOCX/PPTX + image transforms)."""

from __future__ import annotations

from pathlib import Path
import struct
import sys
import zlib

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from harness import E2EContext, run_plugin_e2e_main  # noqa: E402


def _make_png(path: Path, width: int = 80, height: int = 60, rgb: tuple[int, int, int] = (37, 99, 235)) -> None:
    def chunk(tag: bytes, data: bytes) -> bytes:
        crc = zlib.crc32(tag + data) & 0xFFFFFFFF
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", crc)

    raw = b"".join(b"\x00" + bytes(rgb) * width for _ in range(height))
    png = (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0))
        + chunk(b"IDAT", zlib.compress(raw))
        + chunk(b"IEND", b"")
    )
    path.write_bytes(png)


def run_e2e(ctx: E2EContext) -> None:
    ws = ctx.sandbox.workspace
    xlsx = ws / "report.xlsx"
    docx = ws / "report.docx"
    pptx = ws / "deck.pptx"
    img_in = ws / "src.png"
    img_out = ws / "resized.png"
    grid_out = ws / "grid.png"
    _make_png(img_in)

    def check_roundtrips() -> str:
        with ctx.open_mcp(config_overrides={"overwrite_existing": True}) as client:
            init = client.initialize()
            assert init["serverInfo"]["name"] == "zhuye-doc-studio", init
            tools = {t["name"] for t in client.list_tools()}
            assert {"doc_xlsx_create", "doc_xlsx_inspect", "doc_docx_create", "doc_docx_inspect", "doc_pptx_create", "doc_pptx_inspect", "doc_image_process"} <= tools

            x_create = client.call_json(
                "doc_xlsx_create",
                {
                    "output_path": str(xlsx),
                    "sheets": [{"name": "Metrics", "headers": ["item", "val"], "rows": [["a", 10], ["sum", "=SUM(B2:B2)"]]}],
                },
            )
            assert x_create["sheetCount"] == 1 and xlsx.is_file(), x_create
            x_insp = client.call_json("doc_xlsx_inspect", {"file_path": str(xlsx), "format": "json"})
            assert x_insp["sheetNames"] == ["Metrics"], x_insp
            assert any("SUM" in f["formula"] for f in x_insp["sheets"][0]["formulas"]), x_insp

            d_create = client.call_json(
                "doc_docx_create",
                {"output_path": str(docx), "markdown": "# Quarterly Review\n\nSummary paragraph.\n\n| K | V |\n| - | - |\n| OK | 1 |"},
            )
            assert d_create["bytes"] > 0 and docx.is_file(), d_create
            d_insp = client.call_json("doc_docx_inspect", {"file_path": str(docx)})
            assert d_insp["headingCount"] >= 1 and d_insp["tableCount"] >= 1, d_insp

            p_create = client.call_json(
                "doc_pptx_create",
                {
                    "output_path": str(pptx),
                    "slides": [{"title": "Intro", "subtitle": "E2E", "bullets": ["One", "Two"], "notes": "speaker note"}],
                },
            )
            assert p_create["slideCount"] == 1 and pptx.is_file(), p_create
            p_insp = client.call_json("doc_pptx_inspect", {"file_path": str(pptx)})
            assert p_insp["slideCount"] == 1 and p_insp["slides"][0]["title"] == "Intro", p_insp

            t_img = client.call_json(
                "doc_image_process",
                {"mode": "transform", "input_path": str(img_in), "output_path": str(img_out), "width": 40, "height": 30},
            )
            assert t_img["width"] == 40 and t_img["height"] == 30 and t_img["exifStripped"] is True, t_img

            g_img = client.call_json(
                "doc_image_process",
                {"mode": "grid", "input_paths": [str(img_in), str(img_out)], "output_path": str(grid_out), "columns": 2, "cell_width": 64},
            )
            assert g_img["tileCount"] == 2 and grid_out.is_file(), g_img
            client.assert_unknown_method_rejected()
        return "XLSX/DOCX/PPTX create+inspect + image transform/grid"

    ctx.checks.run("office_and_image_roundtrips", check_roundtrips)

    def check_no_overwrite_guard() -> str:
        with ctx.open_mcp(config_overrides={"overwrite_existing": False}) as client:
            client.initialize()
            err = client.call_text(
                "doc_docx_create",
                {"output_path": str(docx), "markdown": "# blocked"},
                expect_error=True,
            )
            assert "overwrite_existing" in err, err
            bad_pdf = ws / "fake.pdf"
            bad_pdf.write_text("not a pdf", encoding="utf-8")
            pdf_err = client.call_text("doc_pdf_inspect", {"file_path": str(bad_pdf)}, expect_error=True)
            assert "%PDF-" in pdf_err, pdf_err
        return "overwrite_existing=false and invalid PDF header rejected"

    ctx.checks.run("overwrite_and_pdf_guards", check_no_overwrite_guard)


if __name__ == "__main__":
    raise SystemExit(run_plugin_e2e_main("doc-studio", run_e2e, tier="offline"))
