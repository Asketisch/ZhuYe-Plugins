#!/usr/bin/env python3
"""Synchronize or verify ZhuYe-Plugins catalog metadata, indexes, and docs (SSOT).

Usage:
  python3 scripts/sync_catalog.py         # validate and update generated files & doc anchors
  python3 scripts/sync_catalog.py --check # validate parity without writing files (CI gate)
"""

from __future__ import annotations

import argparse
import json
from pathlib import Path
import re
import sys
import tomllib

ROOT = Path(__file__).resolve().parents[1]
if str(ROOT / "scripts") not in sys.path:
    sys.path.insert(0, str(ROOT / "scripts"))

from desktop_manifest import validate_desktop_manifest  # noqa: E402

RELEASABLE_KINDS = {"binary-release", "example", "desktop-tier0", "desktop-wasm"}
VALID_KINDS = RELEASABLE_KINDS | {"builtin-metadata"}
VALID_HOSTS = {"cli", "desktop"}
VALID_E2E_TIERS = {
    "offline",
    "loopback",
    "degraded-shim",
    "wasm",
    "desktop-static",
    "optional-model",
    "optional-gui",
    "optional-net",
}


def parse_workspace_members(root_dir: Path) -> set[str]:
    """Parse Cargo workspace member directory paths from root Cargo.toml."""
    cargo_toml = tomllib.loads((root_dir / "Cargo.toml").read_text(encoding="utf-8"))
    members = cargo_toml.get("workspace", {}).get("members", [])
    return {str(m).strip().rstrip("/") for m in members}


def load_validated_catalog(root_dir: Path) -> tuple[dict, list[dict]]:
    """Load and validate plugins/catalog.toml against disk manifests, crates, and scripts."""
    catalog_path = root_dir / "plugins" / "catalog.toml"
    catalog = tomllib.loads(catalog_path.read_text(encoding="utf-8"))
    repo_cfg = catalog.get("repo", {})
    entries = catalog.get("plugins", [])
    members = parse_workspace_members(root_dir)

    disk_dirs = {
        p.parent.name
        for p in sorted((root_dir / "plugins").glob("*/plugin.toml"))
        if p.is_file()
    }
    seen_dirs: set[str] = set()
    seen_names: set[str] = set()
    merged: list[dict] = []

    for entry in entries:
        pdir = entry["dir"]
        if pdir in seen_dirs:
            raise RuntimeError(f"duplicate catalog entry for dir: {pdir}")
        seen_dirs.add(pdir)

        kind = entry.get("kind", "")
        if kind not in VALID_KINDS:
            raise RuntimeError(f"plugin {pdir} has invalid kind: {kind!r}")

        hosts = entry.get("hosts", [])
        if not hosts or not set(hosts).issubset(VALID_HOSTS):
            raise RuntimeError(f"plugin {pdir} has invalid hosts: {hosts!r}")

        plugin_path = root_dir / "plugins" / pdir
        manifest_path = plugin_path / "plugin.toml"
        if not manifest_path.is_file():
            raise RuntimeError(f"missing plugin.toml for catalog entry {pdir}: {manifest_path}")
        manifest = tomllib.loads(manifest_path.read_text(encoding="utf-8"))
        mname = manifest["name"]
        mver = manifest.get("version", "")
        if mname in seen_names:
            raise RuntimeError(f"duplicate manifest name {mname!r} at {pdir}")
        seen_names.add(mname)

        if kind in RELEASABLE_KINDS:
            if not mver:
                raise RuntimeError(f"releasable plugin {pdir} must declare version in plugin.toml")
            expected_tag = f"{pdir}-v{mver}"
            if entry.get("release_tag") != expected_tag:
                raise RuntimeError(
                    f"plugin {pdir} release_tag={entry.get('release_tag')!r} != expected {expected_tag!r}"
                )
            build_script = entry.get("build_script", "")
            if not build_script or not (root_dir / build_script).is_file():
                raise RuntimeError(f"plugin {pdir} build_script missing: {build_script!r}")
            if not entry.get("targets"):
                raise RuntimeError(f"plugin {pdir} must declare targets")
            e2e_script = str(entry.get("e2e_script", "")).strip()
            if not e2e_script or not e2e_script.endswith(".py") or not (root_dir / e2e_script).is_file():
                raise RuntimeError(
                    f"plugin {pdir} missing valid e2e_script (required before release): {e2e_script!r}"
                )
            e2e_tier = str(entry.get("e2e_tier", "")).strip()
            if e2e_tier not in VALID_E2E_TIERS:
                raise RuntimeError(
                    f"plugin {pdir} has invalid/missing e2e_tier={e2e_tier!r} (expected one of {sorted(VALID_E2E_TIERS)})"
                )

        if kind == "binary-release":
            source_crate = entry.get("source_crate", "").rstrip("/")
            if source_crate not in members:
                raise RuntimeError(
                    f"plugin {pdir} source_crate {source_crate!r} is missing from root Cargo.toml workspace.members"
                )
            crate_cargo = tomllib.loads((root_dir / source_crate / "Cargo.toml").read_text(encoding="utf-8"))
            crate_ver = crate_cargo.get("package", {}).get("version", "")
            if crate_ver != mver:
                raise RuntimeError(
                    f"plugin {pdir} version mismatch: plugin.toml={mver!r} != {source_crate}/Cargo.toml={crate_ver!r}"
                )
            if not entry.get("binaries"):
                raise RuntimeError(f"binary-release plugin {pdir} must declare binaries")

        if kind in ("desktop-tier0", "desktop-wasm"):
            if "desktop" not in hosts:
                raise RuntimeError(f"{kind} plugin {pdir} must include 'desktop' in hosts")
            if entry.get("targets") != ["any"]:
                raise RuntimeError(f"{kind} plugin {pdir} must declare targets = ['any']")
            try:
                validate_desktop_manifest(
                    plugin_path,
                    require_wasm=(kind == "desktop-wasm"),
                    forbid_wasm=(kind == "desktop-tier0"),
                    check_wasm_file=(kind == "desktop-wasm"),
                )
            except ValueError as exc:
                raise RuntimeError(f"plugin {pdir} invalid desktop manifest: {exc}") from exc
        elif (plugin_path / "desktop.toml").is_file():
            try:
                validate_desktop_manifest(plugin_path, require_wasm=False, check_wasm_file=True)
            except ValueError as exc:
                raise RuntimeError(f"plugin {pdir} invalid desktop manifest: {exc}") from exc

        item = dict(entry)
        item["manifest_name"] = mname
        item["version"] = mver
        item["description"] = manifest.get("description", "")
        item["keywords"] = list(manifest.get("keywords", []))
        item["has_desktop_manifest"] = (plugin_path / "desktop.toml").is_file()
        if kind == "desktop-tier0":
            item["desktop_tier"] = "tier0"
        elif kind == "desktop-wasm":
            item["desktop_tier"] = "tier1"
        merged.append(item)

    missing = sorted(disk_dirs - seen_dirs)
    if missing:
        raise RuntimeError(f"plugin directories on disk not registered in catalog.toml: {', '.join(missing)}")

    # Ensure no orphan E2E scripts live under tests/e2e/plugins/ without a catalog entry.
    e2e_plugins_dir = root_dir / "tests" / "e2e" / "plugins"
    if e2e_plugins_dir.is_dir():
        registered_e2e = {
            (root_dir / str(e["e2e_script"])).resolve()
            for e in merged
            if e.get("e2e_script")
        }
        disk_e2e = {
            p.resolve()
            for p in sorted(e2e_plugins_dir.glob("*.py"))
            if p.name != "__init__.py"
        }
        orphans = sorted(str(p.relative_to(root_dir.resolve())) for p in disk_e2e - registered_e2e)
        if orphans:
            raise RuntimeError(f"orphan E2E scripts not registered in catalog.toml: {', '.join(orphans)}")

    return repo_cfg, merged


def expected_archives(entry: dict) -> list[str]:
    if entry["kind"] not in RELEASABLE_KINDS:
        return []
    name = entry["manifest_name"]
    ver = entry["version"]
    has_zip = bool(entry.get("has_zip", False))
    out: list[str] = []
    for triple in entry.get("targets", []):
        base = f"zhuye-plugin-{name}-{ver}-{triple}"
        out.append(f"{base}.tar.gz")
        if has_zip and ("windows" in triple or triple == "any"):
            out.append(f"{base}.zip")
    return out


def build_plugins_index(repo_cfg: dict, entries: list[dict]) -> dict:
    plugins_out = []
    for e in entries:
        item = {
            "dir": e["dir"],
            "name": e["manifest_name"],
            "version": e["version"],
            "kind": e["kind"],
            "hosts": e["hosts"],
            "short_zh": e.get("short_zh", ""),
            "short_en": e.get("short_en", ""),
            "summary_zh": e.get("summary_zh", ""),
            "summary_en": e.get("summary_en", ""),
        }
        if e.get("has_desktop_manifest"):
            item["has_desktop_manifest"] = True
        if e.get("desktop_tier"):
            item["desktop_tier"] = e["desktop_tier"]
        if e["kind"] in RELEASABLE_KINDS:
            item.update(
                {
                    "release_tag": e["release_tag"],
                    "targets": e.get("targets", []),
                    "has_zip": bool(e.get("has_zip", False)),
                    "requires_model": bool(e.get("requires_model", False)),
                    "binaries": e.get("binaries", []),
                    "assets": expected_archives(e),
                }
            )
        else:
            item.update(
                {
                    "default_enabled": bool(e.get("default_enabled", False)),
                    "upstream_source": e.get("upstream_source", ""),
                }
            )
        plugins_out.append(item)

    return {
        "schema_version": 1,
        "repo": repo_cfg.get("github", "Asketisch/ZhuYe-Plugins"),
        "catalog_release_tag": repo_cfg.get("catalog_release_tag", "catalog"),
        "zhuye_upstream": repo_cfg.get("zhuye_upstream", "Asketisch/ZhuYe"),
        "desktop_upstream": repo_cfg.get("desktop_upstream", "Asketisch/ZhuYe-Desktop"),
        "plugins": plugins_out,
    }


def dl_url(repo: str, tag: str, name: str, ver: str, triple: str, ext: str = "tar.gz") -> str:
    return f"https://github.com/{repo}/releases/download/{tag}/zhuye-plugin-{name}-{ver}-{triple}.{ext}"


def format_download_cells(repo: str, e: dict, lang: str) -> str:
    tag = e["release_tag"]
    name = e["manifest_name"]
    ver = e["version"]
    targets = set(e.get("targets", []))
    has_zip = bool(e.get("has_zip", False))
    if targets == {"any"}:
        url_tgz = dl_url(repo, tag, name, ver, "any")
        links = [f"[tar.gz]({url_tgz})"]
        if has_zip:
            links.append(f"[zip]({dl_url(repo, tag, name, ver, 'any', 'zip')})")
        if e["kind"] == "desktop-tier0":
            label = "跨平台 / Tier 0" if lang == "zh" else "cross-platform / Tier 0"
        else:
            label = "跨平台 / WASM" if lang == "zh" else "cross-platform / WASM"
        return " · ".join(links) + (f"（{label}）" if lang == "zh" else f" ({label})")
    parts = []
    mac = []
    if "aarch64-apple-darwin" in targets:
        mac.append(f"[arm64]({dl_url(repo, tag, name, ver, 'aarch64-apple-darwin')})")
    if "x86_64-apple-darwin" in targets:
        mac.append(f"[x64]({dl_url(repo, tag, name, ver, 'x86_64-apple-darwin')})")
    if mac:
        parts.append("macOS: " + " · ".join(mac))
    lin = []
    if "x86_64-unknown-linux-gnu" in targets:
        lin.append(f"[x64]({dl_url(repo, tag, name, ver, 'x86_64-unknown-linux-gnu')})")
    if "aarch64-unknown-linux-gnu" in targets:
        lin.append(f"[arm64]({dl_url(repo, tag, name, ver, 'aarch64-unknown-linux-gnu')})")
    if lin:
        parts.append("Linux: " + " · ".join(lin))
    win = []
    for arch, label in (("x86_64-pc-windows-msvc", "x64"), ("aarch64-pc-windows-msvc", "arm64")):
        if arch in targets:
            tgz = f"[tar.gz]({dl_url(repo, tag, name, ver, arch)})"
            if has_zip:
                z = f"[zip]({dl_url(repo, tag, name, ver, arch, 'zip')})"
                win.append(f"{label}: {tgz} / {z}")
            else:
                win.append(f"{label}: {tgz}")
    if win:
        parts.append("Win: " + " · ".join(win))
    return " / ".join(parts)


def render_shared_table(repo: str, entries: list[dict], lang: str) -> str:
    shared = [e for e in entries if e["kind"] in RELEASABLE_KINDS and set(e["hosts"]) == {"cli", "desktop"}]
    if lang == "zh":
        rows = [
            "| 插件（清单 id） | 版本 | 源码 | 独立 Tag | 分发下载 / 获取 | 定位 |",
            "|---|---|---|---|---|---|",
        ]
    else:
        rows = [
            "| Plugin (id) | Version | Source | Release Tag | Downloads / Fetch | Purpose |",
            "|---|---|---|---|---|---|",
        ]
    for e in shared:
        pdir = e["dir"]
        name = e["manifest_name"]
        ver = e["version"]
        tag = e["release_tag"]
        readme = "README.md" if lang == "zh" else "README.en.md"
        src = e.get("source_crate") or f"plugins/{pdir}"
        dl = format_download_cells(repo, e, lang)
        summary = e["summary_zh"] if lang == "zh" else e["summary_en"]
        rows.append(
            f"| [**{pdir}**](plugins/{pdir}/{readme}) (`{name}@inline`) | `{ver}` | [`{src}`]({src}) | "
            f"[`{tag}`](https://github.com/{repo}/releases/tag/{tag}) | {dl} | {summary} |"
        )
    return "\n".join(rows)


def render_host_specific_table(repo: str, entries: list[dict], lang: str) -> str:
    specific = [e for e in entries if e["kind"] in RELEASABLE_KINDS and set(e["hosts"]) != {"cli", "desktop"}]
    if lang == "zh":
        rows = [
            "| 插件（清单 id） | 适用端 | 版本 | 源码 | 独立 Tag | 分发下载 | 定位与分端说明 |",
            "|---|---|---|---|---|---|---|",
        ]
    else:
        rows = [
            "| Plugin (id) | Target Host | Version | Source | Release Tag | Downloads | Purpose & Host Scope |",
            "|---|---|---|---|---|---|---|",
        ]
    for e in specific:
        pdir = e["dir"]
        name = e["manifest_name"]
        ver = e["version"]
        tag = e["release_tag"]
        readme = "README.md" if lang == "zh" else "README.en.md"
        src = e.get("source_crate") or f"plugins/{pdir}"
        if e["hosts"] == ["cli"]:
            host_label = "仅 **CLI**" if lang == "zh" else "**CLI only**"
        else:
            host_label = "仅 **Desktop**" if lang == "zh" else "**Desktop only**"
        dl = format_download_cells(repo, e, lang)
        summary = e["summary_zh"] if lang == "zh" else e["summary_en"]
        rows.append(
            f"| [**{pdir}**](plugins/{pdir}/{readme}) (`{name}@inline`) | {host_label} | `{ver}` | "
            f"[`{src}`]({src}) | [`{tag}`](https://github.com/{repo}/releases/tag/{tag}) | {dl} | {summary} |"
        )
    return "\n".join(rows)


def render_builtin_table(entries: list[dict], lang: str) -> str:
    builtins = [e for e in entries if e["kind"] == "builtin-metadata"]
    if lang == "zh":
        rows = [
            "| 插件 | 默认状态 | 适用端 | 上游源码路径 | 定位 |",
            "|---|---|---|---|---|",
        ]
    else:
        rows = [
            "| Plugin | Default | Hosts | Upstream Source | Purpose |",
            "|---|---|---|---|---|",
        ]
    for e in builtins:
        pdir = e["dir"]
        readme = "README.md" if lang == "zh" else "README.en.md"
        readme_path = ROOT / "plugins" / pdir / readme
        link = f"[`{pdir}`](plugins/{pdir}/{readme})" if readme_path.is_file() else f"[`{pdir}`](plugins/{pdir}/plugin.toml)"
        if lang == "zh":
            default_label = "**默认开**" if e.get("default_enabled") else "默认关"
            summary = e["summary_zh"]
        else:
            default_label = "**On**" if e.get("default_enabled") else "Off"
            summary = e["summary_en"]
        hosts = ", ".join(h.upper() if h == "cli" else "Desktop" for h in e["hosts"])
        up_src = f"`{e.get('upstream_source', '')}`"
        rows.append(f"| {link} | {default_label} | {hosts} | {up_src} | {summary} |")
    return "\n".join(rows)


def load_plugin_hooks(root_dir: Path, entries: list[dict]) -> list[dict]:
    """Collect every hook a plugin registers, in catalog order, from `plugins/<dir>/hooks/hooks.json`."""
    rows: list[dict] = []
    for e in entries:
        path = root_dir / "plugins" / e["dir"] / "hooks" / "hooks.json"
        if not path.is_file():
            continue
        data = json.loads(path.read_text(encoding="utf-8"))
        for event, groups in data.get("hooks", {}).items():
            for group in groups:
                matcher = group.get("matcher")
                for hook in group.get("hooks", []):
                    rows.append(
                        {
                            "dir": e["dir"],
                            "event": event,
                            "matcher": matcher if matcher else "*",
                            "type": hook.get("type", "command"),
                            "target": hook.get("command") or hook.get("wasm") or "",
                            "timeout": hook.get("timeout"),
                        }
                    )
    return rows


def render_hooks_table(hooks: list[dict], lang: str) -> str:
    """Hook matrix for the root README: which plugin hooks which event, with which matcher and timeout."""
    if lang == "zh":
        rows = [
            "| 插件 | 事件 | 匹配的工具 | 类型 | 钩子命令 / 模块 | 超时（秒） |",
            "|---|---|---|---|---|---|",
        ]
        default_timeout = "宿主默认"
    else:
        rows = [
            "| Plugin | Event | Tool matcher | Type | Hook command / module | Timeout (s) |",
            "|---|---|---|---|---|---|",
        ]
        default_timeout = "host default"
    for h in hooks:
        timeout = h["timeout"] if h["timeout"] is not None else default_timeout
        rows.append(
            f"| `{h['dir']}` | `{h['event']}` | `{h['matcher']}` | `{h['type']}` | `{h['target']}` | {timeout} |"
        )
    return "\n".join(rows)


def replace_anchor(text: str, marker: str, body: str, path: Path) -> str:
    begin = f"<!-- BEGIN:{marker} -->"
    end = f"<!-- END:{marker} -->"
    pattern = re.compile(re.escape(begin) + r".*?" + re.escape(end), re.S)
    if not pattern.search(text):
        raise RuntimeError(f"missing anchor {begin} .. {end} in {path}")
    return pattern.sub(f"{begin}\n{body}\n{end}", text, count=1)


def render_plugin_downloads(repo: str, e: dict, lang: str) -> str:
    tag = e["release_tag"]
    name = e["manifest_name"]
    ver = e["version"]
    targets = list(e.get("targets", []))
    has_zip = bool(e.get("has_zip", False))
    labels = {
        "aarch64-apple-darwin": ("macOS", "Apple Silicon (`arm64`)"),
        "x86_64-apple-darwin": ("macOS", "Intel (`x86_64`)"),
        "x86_64-unknown-linux-gnu": ("Linux", "`x86_64`"),
        "aarch64-unknown-linux-gnu": ("Linux", "`arm64` (`aarch64`)"),
        "x86_64-pc-windows-msvc": ("Windows", "`x86_64`"),
        "aarch64-pc-windows-msvc": ("Windows", "`arm64`"),
    }
    if lang == "zh":
        rows = [
            f"| 平台 | 架构 | 格式 | 下载链接（当前独立 Tag `{tag}`） |",
            "|---|---|---|---|",
        ]
    else:
        rows = [
            f"| OS | Arch | Format | Download (tag `{tag}`) |",
            "|---|---|---|---|",
        ]
    for triple in targets:
        os_name, arch_name = labels.get(triple, (triple, ""))
        if "windows" in triple and has_zip:
            fmt = "`.tar.gz` / `.zip`"
            tgz = f"[📦 .tar.gz]({dl_url(repo, tag, name, ver, triple)})"
            zip_l = f"[.zip]({dl_url(repo, tag, name, ver, triple, 'zip')})"
            link = f"{tgz} · {zip_l}"
        else:
            fmt = "`.tar.gz`"
            lbl = "📦 下载" if lang == "zh" else "📦 Download"
            link = f"[{lbl}]({dl_url(repo, tag, name, ver, triple)})"
        rows.append(f"| {os_name} | {arch_name} | {fmt} | {link} |")
    return "\n".join(rows)


def sync_or_check_file(path: Path, expected: str, *, check_only: bool, drifted: list[str]) -> None:
    current = path.read_text(encoding="utf-8") if path.is_file() else None
    if current != expected:
        if check_only:
            drifted.append(str(path.relative_to(ROOT)))
        else:
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(expected, encoding="utf-8")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true", help="Verify sync without modifying files")
    args = parser.parse_args()

    repo_cfg, entries = load_validated_catalog(ROOT)
    repo = repo_cfg.get("github", "Asketisch/ZhuYe-Plugins")
    drifted: list[str] = []

    # 1. plugins-index.json
    index_json = json.dumps(build_plugins_index(repo_cfg, entries), indent=2, ensure_ascii=False) + "\n"
    sync_or_check_file(ROOT / "plugins-index.json", index_json, check_only=args.check, drifted=drifted)

    # 2. Root README.md & README.en.md anchor blocks (only when anchors exist)
    hooks = load_plugin_hooks(ROOT, entries)
    readme_specs = [
        (ROOT / "README.md", "zh", "PLUGINS_SHARED_ZH", "PLUGINS_HOST_SPECIFIC_ZH", "PLUGINS_BUILTIN_ZH", "PLUGIN_HOOKS_ZH"),
        (ROOT / "README.en.md", "en", "PLUGINS_SHARED_EN", "PLUGINS_HOST_SPECIFIC_EN", "PLUGINS_BUILTIN_EN", "PLUGIN_HOOKS_EN"),
    ]
    for path, lang, m_shared, m_host, m_builtin, m_hooks in readme_specs:
        if not path.is_file():
            raise RuntimeError(f"missing {path}")
        txt = path.read_text(encoding="utf-8")
        txt = replace_anchor(txt, m_shared, render_shared_table(repo, entries, lang), path)
        txt = replace_anchor(txt, m_host, render_host_specific_table(repo, entries, lang), path)
        txt = replace_anchor(txt, m_builtin, render_builtin_table(entries, lang), path)
        txt = replace_anchor(txt, m_hooks, render_hooks_table(hooks, lang), path)
        sync_or_check_file(path, txt, check_only=args.check, drifted=drifted)

    # 3. Per-plugin README download anchors
    for e in entries:
        if e["kind"] != "binary-release":
            continue
        for fname, lang, marker in (
            ("README.md", "zh", "PLUGIN_DOWNLOADS_ZH"),
            ("README.en.md", "en", "PLUGIN_DOWNLOADS_EN"),
        ):
            rpath = ROOT / "plugins" / e["dir"] / fname
            if not rpath.is_file():
                continue
            rtxt = rpath.read_text(encoding="utf-8")
            if f"<!-- BEGIN:{marker} -->" in rtxt:
                rtxt = replace_anchor(rtxt, marker, render_plugin_downloads(repo, e, lang), rpath)
                sync_or_check_file(rpath, rtxt, check_only=args.check, drifted=drifted)

    if drifted:
        sys.stderr.write(
            "Out-of-sync generated files (run `python3 scripts/sync_catalog.py`):\n  - "
            + "\n  - ".join(drifted)
            + "\n"
        )
        return 1

    action = "verified" if args.check else "synchronized"
    print(f"Catalog {action}: {len(entries)} plugins ({repo})")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
