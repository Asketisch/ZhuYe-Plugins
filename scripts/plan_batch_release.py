#!/usr/bin/env python3
"""Plan grouped batch-release legs for the repo-wide version tag workflow.

批量发版计划器（供 release-batch.yml 的 resolve 作业调用）：

1. 读取 plugins/catalog.toml，筛出 kind ∈ RELEASABLE_KINDS 的可发布插件；
2. 过滤掉 `<dir>-v<version>` tag 已在 origin 的已发版插件（与
   auto-release-plugins.yml 的 detect 语义一致）；
3. 按 `(target, runner)` 分组——同架构同系统合机串行打包，规避免费额度
   并发瓶颈（公共仓库 20 并发 job / macOS 5 并发）；computer-use 在
   x86_64-linux 的 ubuntu-24.04 特例经 TARGET_RUNNER_MAP 的 os_computer_use
   自动隔离为独立腿，其余插件保持 ubuntu-22.04 老 glibc 产物兼容性；
4. 每组按 MAX_PLUGINS_PER_LEG 切片，避免串行过长触碰托管 runner 单 job
   6 小时上限。

分组切片逻辑无副作用、可单测（tests/test_plan_batch_release.py）。
"""

from __future__ import annotations

import argparse
import json
from pathlib import Path
import subprocess
import sys
import tomllib

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))

from resolve_release_matrix import RELEASABLE_KINDS, TARGET_RUNNER_MAP  # noqa: E402

MAX_PLUGINS_PER_LEG = 4


def tag_exists_on_origin(tag: str, *, cwd: Path = ROOT) -> bool:
    """True if refs/tags/<tag> already exists on origin."""
    res = subprocess.run(
        ["git", "ls-remote", "--tags", "origin", f"refs/tags/{tag}"],
        capture_output=True,
        text=True,
        cwd=cwd,
    )
    if res.returncode != 0:
        raise RuntimeError(f"git ls-remote failed for {tag!r}: {res.stderr.strip()}")
    return bool(res.stdout.strip())


def catalog_releasable_plugins(root_dir: Path = ROOT) -> list[dict]:
    """Releasable catalog entries in catalog order, joined with plugin.toml metadata."""
    catalog = tomllib.loads((root_dir / "plugins" / "catalog.toml").read_text(encoding="utf-8"))
    entries: list[dict] = []
    for entry in catalog.get("plugins", []):
        if entry.get("kind") not in RELEASABLE_KINDS:
            continue
        plugin = entry["dir"]
        manifest = tomllib.loads((root_dir / "plugins" / plugin / "plugin.toml").read_text(encoding="utf-8"))
        entries.append(
            {
                "dir": plugin,
                "manifest_name": manifest["name"],
                "version": manifest["version"],
                "tag": f"{plugin}-v{manifest['version']}",
                "targets": list(entry.get("targets", [])),
            }
        )
    return entries


def _resolve_runner(entry_dir: str, triple: str) -> str:
    spec = TARGET_RUNNER_MAP.get(triple)
    if not spec:
        raise ValueError(f"unsupported target triple {triple!r} (plugin {entry_dir!r})")
    if entry_dir == "computer-use":
        return spec.get("os_computer_use", spec["os"])
    return spec["os"]


def _resolve_extra_args(entry_dir: str, triple: str) -> str:
    spec = TARGET_RUNNER_MAP[triple]
    return spec["md_args"] if entry_dir == "memory-distill" else ""


def plan_batch_release(
    *,
    plugins: list[str] | None = None,
    root_dir: Path = ROOT,
    check_origin: bool = True,
    max_per_leg: int = MAX_PLUGINS_PER_LEG,
) -> dict:
    """Plan publish matrix + grouped build legs for pending releasable plugins."""
    entries = catalog_releasable_plugins(root_dir)
    by_dir = {e["dir"]: e for e in entries}

    if plugins is None:
        pending = [e for e in entries if not check_origin or not tag_exists_on_origin(e["tag"], cwd=root_dir)]
    else:
        deduped = list(dict.fromkeys(plugins))
        unknown = [p for p in deduped if p not in by_dir]
        if unknown:
            raise ValueError(f"unknown or non-releasable plugins: {', '.join(unknown)}")
        pending = [by_dir[p] for p in deduped]

    publish_matrix = [
        {k: e[k] for k in ("dir", "manifest_name", "version", "tag")}
        for e in pending
    ]

    groups: dict[tuple[str, str], list[dict]] = {}
    for entry in pending:
        for triple in entry["targets"]:
            runner = _resolve_runner(entry["dir"], triple)
            groups.setdefault((triple, runner), []).append(
                {
                    "dir": entry["dir"],
                    "extra_args": _resolve_extra_args(entry["dir"], triple),
                }
            )

    legs: list[dict] = []
    for target, runner in sorted(groups):
        members = groups[(target, runner)]
        for leg, start in enumerate(range(0, len(members), max_per_leg), start=1):
            legs.append(
                {
                    # 全局唯一 id:(target, leg) 在跨 runner 时会撞名(如 computer-use 的
                    # ubuntu-24.04 腿与 ubuntu-22.04 同目标 leg1),artifact 名必须用它
                    "id": f"{target}-{runner}-leg{leg}",
                    "target": target,
                    "runner": runner,
                    "leg": leg,
                    "plugins": members[start : start + max_per_leg],
                }
            )

    return {"plugins": publish_matrix, "legs": legs}


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--plugins",
        help="Comma-separated plugin dirs to plan; skips the origin tag check (testing/dry-run)",
    )
    parser.add_argument("--root", type=Path, default=ROOT, help="Repo root (defaults to script location)")
    parser.add_argument("--github-output", type=Path, help="Optional $GITHUB_OUTPUT file path")
    args = parser.parse_args(argv)

    plan = plan_batch_release(
        plugins=args.plugins.split(",") if args.plugins else None,
        root_dir=args.root,
    )
    has_changes = "true" if plan["plugins"] else "false"
    print(
        f"{len(plan['plugins'])} pending plugin(s), {len(plan['legs'])} build leg(s), "
        f"max plugins/leg {MAX_PLUGINS_PER_LEG}",
        file=sys.stderr,
    )
    if args.github_output:
        with args.github_output.open("a", encoding="utf-8") as f:
            f.write(f"legs={json.dumps(plan['legs'], separators=(',', ':'))}\n")
            f.write(f"plugins={json.dumps(plan['plugins'], separators=(',', ':'))}\n")
            f.write(f"has_changes={has_changes}\n")
    else:
        print(json.dumps(plan, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
