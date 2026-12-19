#!/usr/bin/env python3
"""Verify checksums and publish per-plugin GitHub Releases from a single job.

单作业收口发布器（供 release-batch.yml 的 publish 作业调用）：
1. 从已下载的 `batch-assets` 目录按 `<dir>` 与 `zhuye-plugin-<manifest_name>-<version>-*`
   归集制品，拒绝同名多份冲突；
2. 调用 `merge_release_checksums.verify_and_write_checksums` 对全部目标产物做完整性与
   `.sha256` 一致性复算并生成 `SHA256SUMS.txt`；
3. 通过 `gh release create/upload` 发布独立 `<dir>-v<version>` Tag 与 Release
   （强制 `--latest=false`，且显式禁止写入保留名 `catalog`）；
4. 单插件失败时继续发布其余插件并最终返回非零退出码（保持 `fail-fast: false` 弹性）。
"""

from __future__ import annotations

import argparse
import json
from pathlib import Path
import shutil
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))

import merge_release_checksums  # noqa: E402


def collect_plugin_assets(
    *,
    batch_assets_dir: Path,
    stage_dir: Path,
    plugin_dir: str,
    manifest_name: str,
    version: str,
) -> Path:
    """Collect one plugin's archives & sidecars from batch-assets into an isolated staging dir."""
    plugin_stage = stage_dir / plugin_dir
    if plugin_stage.exists():
        shutil.rmtree(plugin_stage)
    plugin_stage.mkdir(parents=True, exist_ok=True)

    prefix = f"zhuye-plugin-{manifest_name}-{version}-"
    matches = sorted(
        p
        for p in batch_assets_dir.rglob(f"{prefix}*")
        if p.is_file() and p.name != "SHA256SUMS.txt"
    )
    if not matches:
        raise FileNotFoundError(
            f"no archives found for {plugin_dir} ({prefix}*) under {batch_assets_dir}"
        )

    seen_names: dict[str, Path] = {}
    for src in matches:
        if src.name in seen_names:
            raise ValueError(
                f"duplicate asset filename {src.name!r} for {plugin_dir}: "
                f"{seen_names[src.name]} vs {src}"
            )
        seen_names[src.name] = src
        shutil.copy2(src, plugin_stage / src.name)

    return plugin_stage


def _release_exists(tag: str, *, cwd: Path = ROOT) -> bool:
    res = subprocess.run(
        ["gh", "release", "view", tag],
        capture_output=True,
        text=True,
        cwd=cwd,
    )
    return res.returncode == 0


def verify_e2e_proof(
    *,
    batch_assets_dir: Path,
    plugin_dir: str,
    version: str,
) -> Path:
    """Require at least one passing archive-level full E2E proof JSON for the plugin."""
    proofs = sorted(
        p
        for p in batch_assets_dir.rglob(f"e2e-result-{plugin_dir}-*.json")
        if p.is_file()
    )
    if not proofs:
        raise ValueError(
            f"missing E2E proof JSON (e2e-result-{plugin_dir}-*.json) under {batch_assets_dir}; refusing release"
        )
    full_pass: list[Path] = []
    for pf in proofs:
        try:
            obj = json.loads(pf.read_text(encoding="utf-8"))
        except Exception as exc:  # noqa: BLE001
            raise ValueError(f"invalid E2E proof JSON {pf}: {exc}") from exc
        if obj.get("plugin") != plugin_dir:
            raise ValueError(f"E2E proof plugin mismatch in {pf}: got {obj.get('plugin')!r}, expected {plugin_dir!r}")
        if obj.get("version") != version:
            raise ValueError(f"E2E proof version mismatch in {pf}: got {obj.get('version')!r}, expected {version!r}")
        if obj.get("mode") != "archive":
            raise ValueError(f"E2E proof in {pf} is not archive-mode: {obj.get('mode')!r}")
        if obj.get("status") != "PASS":
            raise ValueError(f"E2E proof failed in {pf}: status={obj.get('status')!r}")
        if obj.get("verify_mode", "full") == "full":
            full_pass.append(pf)
    if not full_pass:
        raise ValueError(
            f"no full (non-layout-only) passing E2E proof found for {plugin_dir} v{version}; refusing release"
        )
    return full_pass[0]


def publish_single_plugin(
    *,
    entry: dict,
    batch_assets_dir: Path,
    stage_dir: Path,
    target_sha: str,
    catalog_path: Path | None = None,
    dry_run: bool = False,
    require_e2e_proof: bool = True,
    cwd: Path = ROOT,
) -> None:
    """Verify E2E proof + checksums and create or update one plugin's GitHub Release."""
    plugin_dir = entry["dir"]
    manifest_name = entry["manifest_name"]
    version = entry["version"]
    tag = entry["tag"]
    if tag == "catalog":
        raise ValueError("refusing to write floating 'catalog' release from batch publisher")

    if require_e2e_proof:
        verify_e2e_proof(
            batch_assets_dir=batch_assets_dir,
            plugin_dir=plugin_dir,
            version=version,
        )

    plugin_stage = collect_plugin_assets(
        batch_assets_dir=batch_assets_dir,
        stage_dir=stage_dir,
        plugin_dir=plugin_dir,
        manifest_name=manifest_name,
        version=version,
    )
    merge_release_checksums.verify_and_write_checksums(
        assets_dir=plugin_stage,
        plugin_dir=plugin_dir,
        version=version,
        catalog_path=catalog_path,
    )

    files = [
        str(p.resolve())
        for p in sorted(plugin_stage.iterdir())
        if p.is_file() and not p.name.startswith("e2e-result-")
    ]
    if dry_run:
        print(f"[dry-run] publish {tag} ({len(files)} files, target={target_sha})")
        return

    if _release_exists(tag, cwd=cwd):
        cmd = ["gh", "release", "upload", tag, *files, "--clobber"]
    else:
        cmd = [
            "gh",
            "release",
            "create",
            tag,
            *files,
            "--target",
            target_sha,
            "--title",
            f"{plugin_dir} v{version}",
            "--generate-notes",
            "--latest=false",
        ]
    res = subprocess.run(cmd, capture_output=True, text=True, cwd=cwd)
    if res.returncode != 0:
        raise RuntimeError(
            f"gh release failed for {tag} (exit {res.returncode}): "
            f"{res.stderr.strip() or res.stdout.strip()}"
        )
    print(f"Published {tag} ({len(files)} files)")


def publish_batch(
    *,
    plugins: list[dict],
    batch_assets_dir: Path,
    stage_dir: Path,
    target_sha: str,
    catalog_path: Path | None = None,
    dry_run: bool = False,
    require_e2e_proof: bool = True,
    cwd: Path = ROOT,
) -> tuple[list[str], list[tuple[str, str]]]:
    """Publish all pending plugins; isolate per-plugin errors so unaffected plugins still ship."""
    succeeded: list[str] = []
    failed: list[tuple[str, str]] = []
    for entry in plugins:
        tag = entry.get("tag", entry.get("dir", "<unknown>"))
        try:
            publish_single_plugin(
                entry=entry,
                batch_assets_dir=batch_assets_dir,
                stage_dir=stage_dir,
                target_sha=target_sha,
                catalog_path=catalog_path,
                dry_run=dry_run,
                require_e2e_proof=require_e2e_proof,
                cwd=cwd,
            )
            succeeded.append(tag)
        except Exception as exc:  # noqa: BLE001 - continue remaining plugins just like fail-fast:false
            print(f"ERROR publishing {tag}: {exc}", file=sys.stderr)
            failed.append((tag, str(exc)))
    return succeeded, failed


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--batch-assets-dir", required=True, type=Path)
    parser.add_argument("--stage-dir", type=Path, default=Path("release-assets"))
    parser.add_argument("--plugins-json", required=True, help="JSON list from plan_batch_release.py")
    parser.add_argument("--target", required=True, help="Git commit SHA to tag if tag does not exist")
    parser.add_argument("--dry-run", action="store_true")
    args = parser.parse_args(argv)

    plugins = json.loads(args.plugins_json)
    if not isinstance(plugins, list):
        raise ValueError("--plugins-json must decode to a JSON list")

    succeeded, failed = publish_batch(
        plugins=plugins,
        batch_assets_dir=args.batch_assets_dir,
        stage_dir=args.stage_dir,
        target_sha=args.target,
        dry_run=args.dry_run,
    )
    print(f"Batch publish summary: {len(succeeded)} succeeded, {len(failed)} failed")
    return 1 if failed else 0


if __name__ == "__main__":
    raise SystemExit(main())
