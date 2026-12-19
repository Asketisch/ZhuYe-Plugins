#!/usr/bin/env python3
"""Standalone E2E test for `kms` (multi-wiki CRUD, grep search, dream, path guard)."""

from __future__ import annotations

from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from harness import E2EContext, run_plugin_e2e_main  # noqa: E402


def run_e2e(ctx: E2EContext) -> None:
    def check_wiki_crud_and_guards() -> str:
        with ctx.open_mcp() as client:
            init = client.initialize()
            assert init["serverInfo"]["name"] == "zhuye-kms", init
            tools = {t["name"] for t in client.list_tools()}
            assert {
                "kms_list_wikis",
                "kms_list_pages",
                "kms_get_page",
                "kms_search",
                "kms_create_wiki",
                "kms_save_page",
                "kms_delete_wiki",
                "kms_dream",
            } <= tools

            empty = client.call_text("kms_list_wikis", {})
            assert "无知识库" in empty, empty

            created = client.call_text("kms_create_wiki", {"name": "eng-notes", "description": "E2E wiki"})
            assert "已创建" in created, created

            # Duplicate wiki rejected
            client.call_text("kms_create_wiki", {"name": "eng-notes"}, expect_error=True)

            saved = client.call_text(
                "kms_save_page",
                {
                    "wiki": "eng-notes",
                    "page": "release-guide",
                    "title": "Release Guide",
                    "tags": ["ci", "release"],
                    "content": "Always run e2e before publishing tag.\nUNIQUE_KMS_TOKEN_42",
                    "create_only": True,
                },
            )
            assert "已保存" in saved, saved

            # create_only=true refuses overwrite
            client.call_text(
                "kms_save_page",
                {"wiki": "eng-notes", "page": "release-guide", "content": "overwrite", "create_only": True},
                expect_error=True,
            )

            got = client.call_text("kms_get_page", {"wiki": "eng-notes", "page": "release-guide"})
            assert "UNIQUE_KMS_TOKEN_42" in got and "ci" in got, got

            pages = client.call_text("kms_list_pages", {"wiki": "eng-notes"})
            assert "release-guide" in pages, pages

            hits = client.call_text("kms_search", {"query": "UNIQUE_KMS_TOKEN_42"})
            assert "eng-notes/release-guide" in hits, hits

            dream = client.call_text(
                "kms_dream",
                {"insights": ["Fix placeholder bugs via E2E manifest loader"], "sessions_analyzed": 2},
            )
            assert "dream-insights/" in dream, dream

            # Path traversal / reserved name rejection
            client.call_text("kms_create_wiki", {"name": "../escape"}, expect_error=True)
            client.call_text("kms_get_page", {"wiki": "eng-notes", "page": ".hidden"}, expect_error=True)

            deleted = client.call_text("kms_delete_wiki", {"name": "eng-notes"})
            assert "已删除" in deleted, deleted
            client.assert_unknown_method_rejected()
        return "wiki CRUD + create_only + search + dream + path guard + delete"

    ctx.checks.run("kms_lifecycle_and_guards", check_wiki_crud_and_guards)


if __name__ == "__main__":
    raise SystemExit(run_plugin_e2e_main("kms", run_e2e, tier="offline"))
