#!/usr/bin/env python3
"""Standalone E2E test for `data-workbench` (SQLite, CSV/TSV/JSONL SQL, profile, convert)."""

from __future__ import annotations

from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from harness import E2EContext, run_plugin_e2e_main  # noqa: E402


def run_e2e(ctx: E2EContext) -> None:
    ws = ctx.sandbox.workspace
    db_path = ws / "app.db"
    db2_path = ws / "app_v2.db"
    users_csv = ws / "users.csv"
    orders_jsonl = ws / "orders.jsonl"
    out_csv = ws / "joined.csv"

    users_csv.write_text("id,name,score\n1,Alice,90\n2,Bob,75\n3,Carol,95\n", encoding="utf-8")
    orders_jsonl.write_text(
        '{"order_id": 10, "user_id": 1, "amount": 50}\n'
        '{"order_id": 11, "user_id": 3, "amount": 120}\n',
        encoding="utf-8",
    )

    # 1. Default safe read-only mode blocks writes & workspace_only blocks escape
    def check_readonly_and_escape() -> str:
        with ctx.open_mcp(config_overrides={"allow_writes": False, "workspace_only": True}) as client:
            init = client.initialize()
            assert init["serverInfo"]["name"] == "zhuye-data-workbench", init
            tools = {t["name"] for t in client.list_tools()}
            assert {"data_sqlite_inspect", "data_sqlite_query", "data_sqlite_exec", "data_query_file", "data_profile_file", "data_convert"} <= tools
            err = client.call_text(
                "data_sqlite_exec",
                {"db_path": str(db_path), "sql": "CREATE TABLE t(x INT);"},
                expect_error=True,
            )
            assert "allow_writes" in err, err
            esc = client.call_text(
                "data_profile_file",
                {"file_path": "/etc/hosts"},
                expect_error=True,
            )
            assert "超出当前工作区" in esc, esc
            client.assert_unknown_method_rejected()
        return "allow_writes=false & workspace_only escape blocked"

    ctx.checks.run("readonly_and_workspace_escape", check_readonly_and_escape)

    # 2. Writable SQLite roundtrip, diff, multi-file JOIN, profile & format convert
    def check_full_pipeline() -> str:
        with ctx.open_mcp(config_overrides={"allow_writes": True, "workspace_only": True}) as client:
            client.initialize()
            exec1 = client.call_json(
                "data_sqlite_exec",
                {
                    "db_path": str(db_path),
                    "sql": "CREATE TABLE users(id INTEGER PRIMARY KEY, name TEXT, score INT); "
                    "INSERT INTO users VALUES (1,'Alice',90),(2,'Bob',75);",
                },
            )
            assert exec1["status"] == "committed", exec1

            client.call_json(
                "data_sqlite_exec",
                {
                    "db_path": str(db2_path),
                    "sql": "CREATE TABLE users(id INTEGER PRIMARY KEY, name TEXT, score INT, role TEXT); "
                    "INSERT INTO users VALUES (1,'Alice',90,'admin');",
                },
            )

            insp = client.call_json("data_sqlite_inspect", {"db_path": str(db_path), "integrity_check": True})
            assert insp["tables"][0]["name"] == "users"
            assert insp["tables"][0]["rowCount"] == 2

            # Reject mutating SQL through read-only query tool
            ro_err = client.call_text(
                "data_sqlite_query",
                {"db_path": str(db_path), "sql": "DELETE FROM users"},
                expect_error=True,
            )
            assert "只读查询工具" in ro_err, ro_err

            rows = client.call_json(
                "data_sqlite_query",
                {"db_path": str(db_path), "sql": "SELECT name, score FROM users ORDER BY id", "format": "json"},
            )
            assert len(rows) == 2 and rows[0]["name"] == "Alice", rows

            diff = client.call_json("data_sqlite_diff", {"left_db": str(db_path), "right_db": str(db2_path)})
            assert diff["modifiedTables"][0]["addedColumns"] == ["role"], diff

            joined = client.call_json(
                "data_query_file",
                {
                    "tables": {"u": str(users_csv), "o": str(orders_jsonl)},
                    "sql": "SELECT u.name, o.amount FROM u JOIN o ON u.id = o.user_id ORDER BY o.order_id",
                    "format": "json",
                },
            )
            assert len(joined) == 2 and joined[1]["name"] == "Carol", joined

            prof = client.call_json("data_profile_file", {"file_path": str(users_csv)})
            assert prof["rowCount"] == 3 and prof["columnCount"] == 3, prof

            conv = client.call_json(
                "data_convert",
                {"input_path": str(orders_jsonl), "output_path": str(out_csv), "output_format": "csv"},
            )
            assert conv["rows"] == 2 and out_csv.is_file(), conv
            assert "order_id" in out_csv.read_text(encoding="utf-8")
        return "sqlite CRUD/diff + CSV/JSONL JOIN + profile + convert"

    ctx.checks.run("sqlite_and_tabular_pipeline", check_full_pipeline)


if __name__ == "__main__":
    raise SystemExit(run_plugin_e2e_main("data-workbench", run_e2e, tier="offline"))
