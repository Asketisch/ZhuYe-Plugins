#!/usr/bin/env python3
"""Plan runner-grouped batch-release legs for tag-triggered releases.

批量发版计划器（供 release-batch.yml 的 resolve 作业调用）：

1. 读取 plugins/catalog.toml，筛出 kind ∈ RELEASABLE_KINDS 的可发布插件；
2. 过滤掉 `<dir>-v<version>` tag 已在 origin 的已发版插件；
3. 按 `runner` 分组（不再按 `(target, runner)` 拆分），使同一 `macos-15` runner
   可在一个 leg 内合并构建 `aarch64-apple-darwin` 与 `x86_64-apple-darwin`
   （增量发版 1~2 个插件时 macOS job 数直接减半并共享 host 依赖编译）；
   `computer-use` 在 `x86_64-linux` 仍因 `TARGET_RUNNER_MAP` 的 `os_computer_use`
   保持 `ubuntu-24.04` 隔离，其余 Linux 插件继续使用 `ubuntu-22.04`；
4. 组内按 `(target 顺序, catalog 插件顺序)` 排序后按 `MAX_TASKS_PER_LEG` 切片：
   - 小批量（1~2 插件）同机合并多架构；
   - 全量发布时同 target 尽可能聚集在同一 leg，最大化复用 `target/<triple>` 编译缓存
     并远离托管 runner 单 job 6 小时上限。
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

MAX_TASKS_PER_LEG = 4
# Backward-compatible alias for external callers/tests.
MAX_PLUGINS_PER_LEG = MAX_TASKS_PER_LEG

_TARGET_ORDER = {triple: idx for idx, triple in enumerate(TARGET_RUNNER_MAP)}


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
        e2e_script = str(entry.get("e2e_script", "")).strip()
        e2e_tier = str(entry.get("e2e_tier", "")).strip()
        if not e2e_script or not (root_dir / e2e_script).is_file():
            raise ValueError(
                f"plugin {plugin!r} lacks a valid e2e_script ({e2e_script!r}); refusing batch release plan"
            )
        manifest = tomllib.loads((root_dir / "plugins" / plugin / "plugin.toml").read_text(encoding="utf-8"))
        entries.append(
            {
                "dir": plugin,
                "manifest_name": manifest["name"],
                "version": manifest["version"],
                "tag": f"{plugin}-v{manifest['version']}",
                "targets": list(entry.get("targets", [])),
                "e2e_script": e2e_script,
                "e2e_tier": e2e_tier,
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


def _toolchain_target(triple: str) -> str:
    return "wasm32-wasip2" if triple == "any" else triple


def plan_batch_release(
    *,
    plugins: list[str] | None = None,
    root_dir: Path = ROOT,
    check_origin: bool = True,
    max_per_leg: int = MAX_TASKS_PER_LEG,
) -> dict:
    """Plan publish list + runner-grouped build legs for pending releasable plugins."""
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

    groups: dict[str, list[tuple[int, int, dict]]] = {}
    for plugin_idx, entry in enumerate(pending):
        for triple in entry["targets"]:
            runner = _resolve_runner(entry["dir"], triple)
            target_idx = _TARGET_ORDER.get(triple, len(_TARGET_ORDER))
            groups.setdefault(runner, []).append(
                (
                    target_idx,
                    plugin_idx,
                    {
                        "dir": entry["dir"],
                        "target": triple,
                        "extra_args": _resolve_extra_args(entry["dir"], triple),
                        "verify_mode": "layout-only" if TARGET_RUNNER_MAP[triple]["cross"] else "full",
                    },
                )
            )

    legs: list[dict] = []
    for runner in sorted(groups):
        # Keep same-target tasks contiguous when slicing so larger batches maximize
        # per-target `target/<triple>` cache reuse while small batches coalesce arches.
        ordered_tasks = [task for _, _, task in sorted(groups[runner], key=lambda item: (item[0], item[1]))]
        for leg, start in enumerate(range(0, len(ordered_tasks), max_per_leg), start=1):
            chunk = ordered_tasks[start : start + max_per_leg]
            leg_targets = list(dict.fromkeys(task["target"] for task in chunk))
            leg_plugins = {task["dir"] for task in chunk}
            is_linux_runner = runner.startswith("ubuntu-")
            legs.append(
                {
                    # 全局唯一 id: 按 runner 分组切片, 避免跨 runner 同 target leg 撞名
                    "id": f"{runner}-leg{leg}",
                    "runner": runner,
                    "leg": leg,
                    "targets": leg_targets,
                    "targets_key": "+".join(leg_targets),
                    "toolchain_targets": ",".join(
                        dict.fromkeys(_toolchain_target(triple) for triple in leg_targets)
                    ),
                    "needs_linux_gui_deps": is_linux_runner and "computer-use" in leg_plugins,
                    "needs_linux_cpp_deps": is_linux_runner and "memory-distill" in leg_plugins,
                    "tasks": chunk,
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
        check_origin=args.plugins is None,
    )
    has_changes = "true" if plan["plugins"] else "false"
    print(
        f"{len(plan['plugins'])} pending plugin(s), {len(plan['legs'])} build leg(s), "
        f"max tasks/leg {MAX_TASKS_PER_LEG}",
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
