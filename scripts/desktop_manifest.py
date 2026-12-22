#!/usr/bin/env python3
"""Strict validator for ZhuYe-Desktop `desktop.toml` plugin manifests (stdlib only).

Mirrors `Asketisch/ZhuYe-Desktop/crates/plugin-api` (`deny_unknown_fields`,
permission risk gates, asset path confinement, theme palette syntax, locale
pack flat JSON maps, and WASM Component headers).
"""

from __future__ import annotations

import json
from pathlib import Path, PurePosixPath, PureWindowsPath
import re
import tomllib

DESKTOP_API_VERSION = 1
WASM_COMPONENT_MAGIC = b"\x00asm\x0d\x00\x01\x00"

TOP_LEVEL_KEYS = {
    "api_version",
    "id",
    "min_desktop_version",
    "trust",
    "permissions",
    "activation_events",
    "contributes",
    "wasm",
    "secret_config_fields",
}
TRUST_KEYS = {"publisher", "repository", "license", "key_id"}
WASM_KEYS = {
    "entry",
    "world",
    "memory_limit_mb",
    "call_timeout_ms",
    "idle_hibernate_secs",
    "max_kv_bytes",
    "allowed_peer_plugins",
}
VALID_WORLDS = {"auto", "desktop-plugin", "desktop-mini", "desktop-renderer"}
CONTRIBUTION_KEYS = {
    "themes",
    "locales",
    "icons",
    "sounds",
    "commands",
    "keybindings",
    "menus",
    "views",
    "mentions",
    "composer_actions",
    "renderers",
    "uri_handlers",
    "hotkeys",
}
VALID_PERMISSIONS = {
    "ui_contribute",
    "theme_apply",
    "locale_overlay",
    "storage_kv",
    "notifications",
    "events_read",
    "clipboard_read",
    "clipboard_write",
    "workspace_read",
    "workspace_write",
    "agent_read_state",
    "agent_submit",
    "deep_link_handle",
    "global_hotkey",
    "open_external_url",
    "http_egress",
    "secrets_vault",
    "plugin_rpc",
}
VALID_VIEW_SLOTS = {
    "sidebar",
    "dock",
    "inspector",
    "settings",
    "full_page",
    "status_bar_left",
    "status_bar_right",
    "title_bar",
}
VALID_APPEARANCES = {"dark", "light"}
THEME_FILE_KEYS = {"name", "appearance", "font_family", "colors"}
KNOWN_THEME_COLOR_SLOTS = {
    "bg",
    "bg_2",
    "bg2",
    "surface",
    "surface_2",
    "surface2",
    "line",
    "border",
    "line_2",
    "line2",
    "line_3",
    "line3",
    "fg",
    "foreground",
    "fg_2",
    "fg2",
    "fg_3",
    "fg3",
    "muted",
    "fg_4",
    "fg4",
    "fill",
    "fill_2",
    "fill2",
    "accent",
    "primary",
    "accent_hover",
    "accent_active",
    "accent_soft",
    "accent_bg",
    "accent_line",
    "ok",
    "success",
    "warn",
    "warning",
    "danger",
    "error",
    "diff_add_fg",
    "diff_del_fg",
}

_SLUG_RE = re.compile(r"^[a-z0-9][a-z0-9._-]{0,63}$")
_HEX_COLOR_RE = re.compile(r"^#(?:[0-9a-fA-F]{3}|[0-9a-fA-F]{6}|[0-9a-fA-F]{8})$")
_BCP47_RE = re.compile(r"^[A-Za-z]{2,3}(?:-[A-Za-z0-9]{2,8})*$")


def _reject_unknown(obj: dict, allowed: set[str], label: str) -> None:
    extra = sorted(set(obj.keys()) - allowed)
    if extra:
        raise ValueError(f"{label} contains unknown field(s): {', '.join(extra)}")


def is_safe_rel_asset_path(raw: str) -> bool:
    """Return True if `raw` is a clean relative asset path without traversal."""
    if not raw or "\x00" in raw:
        return False
    if raw.startswith(("/", "\\")):
        return False
    win = PureWindowsPath(raw)
    if win.is_absolute() or win.drive:
        return False
    posix = PurePosixPath(raw.replace("\\", "/"))
    if posix.is_absolute():
        return False
    return all(part not in ("", "..") for part in posix.parts)


def _resolve_asset(pkg_dir: Path, rel: str, label: str) -> Path:
    if not isinstance(rel, str) or not is_safe_rel_asset_path(rel):
        raise ValueError(f"unsafe {label} path: {rel!r}")
    root = pkg_dir.resolve()
    target = (root / rel).resolve()
    try:
        target.relative_to(root)
    except ValueError as exc:
        raise ValueError(f"{label} escapes plugin root: {rel!r}") from exc
    return target


def validate_theme_file(path: Path) -> dict:
    """Validate a single `themes/*.toml` semantic palette file."""
    data = tomllib.loads(path.read_text(encoding="utf-8"))
    _reject_unknown(data, THEME_FILE_KEYS, str(path.name))
    appearance = data.get("appearance", "dark")
    if appearance not in VALID_APPEARANCES:
        raise ValueError(f"{path.name}: invalid appearance {appearance!r}")
    colors = data.get("colors", {})
    if not isinstance(colors, dict) or not colors:
        raise ValueError(f"{path.name}: [colors] must be a non-empty table")
    for slot, val in colors.items():
        if slot not in KNOWN_THEME_COLOR_SLOTS:
            raise ValueError(f"{path.name}: unknown color slot {slot!r}")
        if not isinstance(val, str) or not _HEX_COLOR_RE.match(val.strip()):
            raise ValueError(f"{path.name}: invalid hex color for {slot!r}: {val!r}")
    return data


def validate_locale_file(path: Path) -> dict[str, str]:
    """Validate a single `locales/*.json` flat string map."""
    data = json.loads(path.read_text(encoding="utf-8"))
    if not isinstance(data, dict) or not data:
        raise ValueError(f"{path.name}: locale file must be a non-empty JSON object")
    for key, val in data.items():
        if not isinstance(key, str) or not key.strip():
            raise ValueError(f"{path.name}: invalid empty locale key {key!r}")
        if not isinstance(val, str) or not val.strip():
            raise ValueError(f"{path.name}: locale value for {key!r} must be a non-empty string")
    return data


def validate_wasm_component(path: Path, label: str = "plugin.wasm") -> int:
    """Verify file exists and starts with the WASM Component Model magic header."""
    if not path.is_file():
        raise ValueError(f"missing {label}: {path}")
    data = path.read_bytes()
    if len(data) < 8 or data[:8] != WASM_COMPONENT_MAGIC:
        raise ValueError(f"{label} is not a valid WASM component (bad header: {data[:8].hex()!r})")
    return len(data)


def validate_desktop_manifest(
    pkg_dir: Path,
    *,
    require_wasm: bool = False,
    forbid_wasm: bool = False,
    check_wasm_file: bool = True,
) -> dict:
    """Validate `<pkg_dir>/desktop.toml` and referenced assets."""
    manifest_path = pkg_dir / "desktop.toml"
    if not manifest_path.is_file():
        raise ValueError(f"missing desktop.toml in {pkg_dir}")

    data = tomllib.loads(manifest_path.read_text(encoding="utf-8"))
    _reject_unknown(data, TOP_LEVEL_KEYS, "desktop.toml")

    if data.get("api_version") != DESKTOP_API_VERSION:
        raise ValueError(f"desktop.toml api_version must be {DESKTOP_API_VERSION}, got {data.get('api_version')!r}")

    plugin_id = data.get("id")
    if plugin_id is not None and (not isinstance(plugin_id, str) or not _SLUG_RE.match(plugin_id)):
        raise ValueError(f"desktop.toml invalid id slug: {plugin_id!r}")

    trust = data.get("trust")
    if trust is not None:
        if not isinstance(trust, dict):
            raise ValueError("desktop.toml [trust] must be a table")
        _reject_unknown(trust, TRUST_KEYS, "desktop.toml [trust]")

    permissions = data.get("permissions", [])
    if not isinstance(permissions, list):
        raise ValueError("desktop.toml permissions must be an array of tables")
    for perm in permissions:
        if not isinstance(perm, dict):
            raise ValueError(f"desktop.toml permission entry must be a table: {perm!r}")
        pkind = perm.get("kind")
        if pkind not in VALID_PERMISSIONS:
            raise ValueError(f"desktop.toml unknown permission kind: {pkind!r}")
        if pkind == "http_egress":
            _reject_unknown(perm, {"kind", "hosts"}, "http_egress permission")
            hosts = perm.get("hosts", [])
            if not isinstance(hosts, list) or not hosts:
                raise ValueError("http_egress permission must declare non-empty hosts")
            for h in hosts:
                if not isinstance(h, str) or not h.strip() or h.strip() in ("*", "http://*", "https://*"):
                    raise ValueError(f"http_egress forbids bare wildcard host: {h!r}")
        elif pkind == "plugin_rpc":
            _reject_unknown(perm, {"kind", "targets"}, "plugin_rpc permission")
            targets = perm.get("targets", [])
            if not isinstance(targets, list) or not targets:
                raise ValueError("plugin_rpc permission must declare non-empty targets")
        else:
            _reject_unknown(perm, {"kind"}, f"{pkind} permission")

    contributes = data.get("contributes", {})
    if not isinstance(contributes, dict):
        raise ValueError("desktop.toml [contributes] must be a table")
    _reject_unknown(contributes, CONTRIBUTION_KEYS, "desktop.toml [contributes]")

    for theme in contributes.get("themes", []):
        _reject_unknown(theme, {"id", "label", "appearance", "path"}, "contributes.themes")
        if theme.get("appearance", "dark") not in VALID_APPEARANCES:
            raise ValueError(f"theme {theme.get('id')!r} has invalid appearance")
        tpath = _resolve_asset(pkg_dir, theme.get("path", ""), f"theme {theme.get('id')!r}")
        if not tpath.is_file():
            raise ValueError(f"missing theme palette file: {theme.get('path')!r}")
        validate_theme_file(tpath)

    for locale in contributes.get("locales", []):
        _reject_unknown(locale, {"code", "label", "path", "is_overlay"}, "contributes.locales")
        code = str(locale.get("code", ""))
        if not _BCP47_RE.match(code):
            raise ValueError(f"invalid locale BCP-47 code: {code!r}")
        lpath = _resolve_asset(pkg_dir, locale.get("path", ""), f"locale {code!r}")
        if not lpath.is_file():
            raise ValueError(f"missing locale file: {locale.get('path')!r}")
        validate_locale_file(lpath)

    icons = contributes.get("icons")
    if icons is not None:
        _reject_unknown(icons, {"dir"}, "contributes.icons")
        ipath = _resolve_asset(pkg_dir, icons.get("dir", ""), "contributes.icons.dir")
        if not ipath.is_dir():
            raise ValueError(f"missing icons dir: {icons.get('dir')!r}")

    for sound in contributes.get("sounds", []):
        _reject_unknown(sound, {"event", "path"}, "contributes.sounds")
        spath = _resolve_asset(pkg_dir, sound.get("path", ""), f"sound {sound.get('event')!r}")
        if not spath.is_file():
            raise ValueError(f"missing sound file: {sound.get('path')!r}")

    view_ids: set[str] = set()
    for view in contributes.get("views", []):
        _reject_unknown(
            view,
            {"id", "title", "icon", "slot", "group", "description", "width_hint", "default_visible", "auto_config_form"},
            "contributes.views",
        )
        vid = view.get("id", "")
        if not isinstance(vid, str) or not vid.strip():
            raise ValueError("contributes.views entry missing id")
        if vid in view_ids:
            raise ValueError(f"duplicate view id: {vid!r}")
        view_ids.add(vid)
        if view.get("slot") not in VALID_VIEW_SLOTS:
            raise ValueError(f"view {vid!r} has invalid slot: {view.get('slot')!r}")

    cmd_ids: set[str] = set()
    for cmd in contributes.get("commands", []):
        _reject_unknown(
            cmd,
            {"id", "title", "category", "keywords", "icon", "slash_alias", "description"},
            "contributes.commands",
        )
        cid = cmd.get("id", "")
        if not isinstance(cid, str) or not cid.strip():
            raise ValueError("contributes.commands entry missing id")
        if cid in cmd_ids:
            raise ValueError(f"duplicate command id: {cid!r}")
        cmd_ids.add(cid)

    wasm = data.get("wasm")
    if forbid_wasm and wasm is not None:
        raise ValueError("desktop-tier0 plugin must not declare [wasm]")
    if require_wasm and wasm is None:
        raise ValueError("desktop-wasm plugin must declare [wasm]")
    if wasm is not None:
        if not isinstance(wasm, dict):
            raise ValueError("desktop.toml [wasm] must be a table")
        _reject_unknown(wasm, WASM_KEYS, "desktop.toml [wasm]")
        world = wasm.get("world", "auto")
        if world not in VALID_WORLDS:
            raise ValueError(f"desktop.toml invalid wasm.world: {world!r}")
        mem = wasm.get("memory_limit_mb")
        if mem is not None and not (isinstance(mem, int) and 4 <= mem <= 128):
            raise ValueError(f"desktop.toml wasm.memory_limit_mb must be in 4..=128, got {mem!r}")
        timeout_ms = wasm.get("call_timeout_ms")
        if timeout_ms is not None and not (isinstance(timeout_ms, int) and 50 <= timeout_ms <= 30_000):
            raise ValueError(f"desktop.toml wasm.call_timeout_ms must be in 50..=30000, got {timeout_ms!r}")
        wpath = _resolve_asset(pkg_dir, wasm.get("entry", ""), "wasm.entry")
        if check_wasm_file:
            validate_wasm_component(wpath, label=str(wasm.get("entry")))

    return data
