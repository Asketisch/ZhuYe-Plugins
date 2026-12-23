#!/usr/bin/env python3
"""Standalone ZhuYe plugin host emulator & E2E harness (Python 3.10+ stdlib only).

Replicates the exact plugin loading, placeholder expansion, config injection,
stdio JSON-RPC 2.0 MCP lifecycle, hook dispatch, and isolation contracts of
`Asketisch/ZhuYe`, `Asketisch/ZhuYe-CLI`, and `Asketisch/ZhuYe-Desktop` without
requiring either host repository to be checked out.
"""

from __future__ import annotations

import argparse
from contextlib import contextmanager
from dataclasses import dataclass, field
import hashlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import platform
import queue
import re
import shutil
import signal
import socket
import stat
import struct
import subprocess
import sys
import tempfile
import threading
import time
import tomllib
import traceback
from typing import Any, Callable
import uuid

REPO_ROOT = Path(__file__).resolve().parents[2]
RESULT_SCHEMA = "zhuye-plugin-e2e/1"
MAX_IPC_FRAME_BYTES = 16 * 1024 * 1024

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

# Exact placeholders supported by ZhuYe/crates/resources/plugin/src/capabilities/mod.rs
SUPPORTED_PLACEHOLDERS = {
    "PLUGIN_ROOT",
    "CLAUDE_PLUGIN_ROOT",
    "PLUGIN_TARGET",
    "PLUGIN_PLATFORM",
    "PLUGIN_OS",
    "PLUGIN_ARCH",
    "PLUGIN_EXE",
}

_PLACEHOLDER_RE = re.compile(r"\$\{([A-Za-z0-9_]+)\}")
_STRIP_ENV_PREFIXES = (
    "ZHUYE_",
    "OPENAI_",
    "ANTHROPIC_",
    "GEMINI_",
    "OLLAMA_",
    "BRAVE_",
)
_STRIP_ENV_EXACT = {
    "GH_TOKEN",
    "GITHUB_TOKEN",
    "GITLAB_TOKEN",
    "CONTEXT7_API_KEY",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "ALL_PROXY",
    "http_proxy",
    "https_proxy",
    "all_proxy",
}
_SECRET_KEY_RE = re.compile(
    r"(token|secret|password|api_?key|authorization|bearer|credential)", re.I
)
_SECRET_VALUE_RE = re.compile(
    r"(?i)(bearer\s+[A-Za-z0-9._\-+/=]{6,}|sk-[A-Za-z0-9_\-]{8,}|ghp_[A-Za-z0-9]{10,}|glpat-[A-Za-z0-9_\-]{10,})"
)


def configure_stdio_utf8() -> None:
    """Avoid Windows GBK/cp1252 codec failures when printing CJK/UTF-8 output."""
    for stream in (sys.stdout, sys.stderr):
        if hasattr(stream, "reconfigure"):
            try:
                stream.reconfigure(encoding="utf-8", errors="replace")
            except Exception:
                pass


def host_target_triple() -> str:
    """Match ZhuYe `host_target_triple()` for the current runtime platform."""
    sys_name = platform.system().lower()
    machine = platform.machine().lower()
    if sys_name == "darwin":
        if machine in ("arm64", "aarch64"):
            return "aarch64-apple-darwin"
        if machine in ("x86_64", "amd64"):
            return "x86_64-apple-darwin"
    elif sys_name == "linux":
        if machine in ("x86_64", "amd64"):
            return "x86_64-unknown-linux-gnu"
        if machine in ("aarch64", "arm64"):
            return "aarch64-unknown-linux-gnu"
    elif sys_name == "windows":
        if machine in ("x86_64", "amd64"):
            return "x86_64-pc-windows-msvc"
        if machine in ("aarch64", "arm64"):
            return "aarch64-pc-windows-msvc"
    return f"{machine}-{sys_name}"


def host_platform_slug(target: str | None = None) -> str:
    triple = target or host_target_triple()
    return {
        "aarch64-apple-darwin": "darwin-arm64",
        "x86_64-apple-darwin": "darwin-x64",
        "x86_64-unknown-linux-gnu": "linux-x64",
        "aarch64-unknown-linux-gnu": "linux-arm64",
        "x86_64-pc-windows-msvc": "win32-x64",
        "aarch64-pc-windows-msvc": "win32-arm64",
    }.get(triple, platform.system().lower())


def target_os_arch(target: str | None = None) -> tuple[str, str]:
    triple = target or host_target_triple()
    if "apple-darwin" in triple:
        os_name = "macos"
    elif "windows" in triple:
        os_name = "windows"
    elif "linux" in triple:
        os_name = "linux"
    else:
        os_name = platform.system().lower()
    if triple.startswith("aarch64"):
        arch = "aarch64"
    elif triple.startswith("x86_64"):
        arch = "x86_64"
    else:
        arch = platform.machine().lower()
    return os_name, arch


def exe_suffix(target: str | None = None) -> str:
    triple = target or host_target_triple()
    return ".exe" if "windows" in triple else ""


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(65536), b""):
            h.update(chunk)
    return h.hexdigest()


def redact_text(text: str, extra_secrets: tuple[str, ...] = ()) -> str:
    out = _SECRET_VALUE_RE.sub("[REDACTED]", text)
    for secret in extra_secrets:
        if secret and len(secret) >= 4:
            out = out.replace(secret, "[REDACTED]")
    return out


def redact_value(val: Any, extra_secrets: tuple[str, ...] = ()) -> Any:
    if isinstance(val, dict):
        return {
            k: "[REDACTED]" if _SECRET_KEY_RE.search(str(k)) and isinstance(v, str) and v else redact_value(v, extra_secrets)
            for k, v in val.items()
        }
    if isinstance(val, list):
        return [redact_value(v, extra_secrets) for v in val]
    if isinstance(val, str):
        return redact_text(val, extra_secrets)
    return val


def kill_process_tree(proc: subprocess.Popen[Any]) -> None:
    """Terminate a spawned subprocess and its descendants cross-platform."""
    if proc.poll() is not None:
        return
    try:
        if os.name == "nt":
            subprocess.run(
                ["taskkill", "/PID", str(proc.pid), "/T", "/F"],
                capture_output=True,
                timeout=5,
                check=False,
            )
        else:
            try:
                os.killpg(os.getpgid(proc.pid), signal.SIGKILL)
            except ProcessLookupError:
                pass
    except Exception:
        try:
            proc.kill()
        except Exception:
            pass
    try:
        proc.wait(timeout=3)
    except Exception:
        pass


def atomic_copy_executable(src: Path, dst: Path) -> None:
    """Copy via temp file + chmod + os.replace to keep macOS ad-hoc signatures intact."""
    dst.parent.mkdir(parents=True, exist_ok=True)
    tmp = dst.with_name(f".{dst.name}.{os.getpid()}.{uuid.uuid4().hex[:8]}.tmp")
    shutil.copy2(src, tmp)
    if os.name != "nt":
        tmp.chmod(tmp.stat().st_mode | stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH)
    os.replace(tmp, dst)


def wildcard_match(pattern: str | None, text: str) -> bool:
    """Exact `*` and `?` wildcard match used by zhuye-agent hooks (no regex)."""
    if pattern is None or pattern == "" or pattern == "*":
        return True
    regex = "^" + re.escape(pattern).replace(r"\*", ".*").replace(r"\?", ".") + "$"
    return re.match(regex, text, re.S) is not None


class PluginHostSandbox:
    """Isolated HOME/ZHUYE_HOME/workspace sandbox placed under `.test-results/` (not `/tmp`)."""

    def __init__(
        self,
        label: str,
        *,
        parent_dir: Path | None = None,
        keep: bool = False,
    ) -> None:
        # Keep sandbox path compact so Unix Domain Sockets stay below macOS SUN_LEN (104 bytes).
        base = parent_dir or (REPO_ROOT / ".test-results" / "w")
        base.mkdir(parents=True, exist_ok=True)
        short = re.sub(r"[^A-Za-z0-9]+", "", label)[:4] or "p"
        self.root = Path(tempfile.mkdtemp(prefix=f"{short}-", dir=str(base))).resolve()
        self.keep = keep or os.environ.get("ZHUYE_E2E_KEEP") == "1"
        self.home = self.root / "h"
        self.zhuye_home = self.root / "z"
        self.workspace = self.root / "ws"
        self.tmp = self.root / "t"
        self.stubs_dir = self.root / "s"
        for d in (self.home, self.zhuye_home, self.workspace, self.tmp, self.stubs_dir):
            d.mkdir(parents=True, exist_ok=True)

        self.gitconfig = self.home / ".gitconfig"
        self.gitconfig.write_text(
            "[user]\n\tname = ZhuYe E2E\n\temail = e2e@zhuye.local\n[init]\n\tdefaultBranch = main\n",
            encoding="utf-8",
        )
        self.npmrc = self.home / ".npmrc"
        self.npmrc.write_text(
            "offline=true\nregistry=http://127.0.0.1:9/\n",
            encoding="utf-8",
        )

    def __enter__(self) -> PluginHostSandbox:
        return self

    def __exit__(self, exc_type: Any, exc: Any, tb: Any) -> None:
        if not self.keep:
            shutil.rmtree(self.root, ignore_errors=True)

    def base_env(
        self,
        extra: dict[str, str] | None = None,
        *,
        plugin_config: dict[str, Any] | None = None,
        prepend_path: list[Path] | None = None,
    ) -> dict[str, str]:
        env: dict[str, str] = {}
        for k, v in os.environ.items():
            if k in _STRIP_ENV_EXACT or any(k.startswith(p) for p in _STRIP_ENV_PREFIXES):
                continue
            env[k] = v

        # Keep real rustup/cargo locations if present and disable auto-install per ZhuYe-CLI CI lesson.
        real_home = Path.home()
        env.setdefault("RUSTUP_HOME", str(real_home / ".rustup"))
        env.setdefault("CARGO_HOME", str(real_home / ".cargo"))
        env["RUSTUP_AUTO_INSTALL"] = "0"

        env["HOME"] = str(self.home)
        env["USERPROFILE"] = str(self.home)
        env["APPDATA"] = str(self.home / "AppData" / "Roaming")
        env["LOCALAPPDATA"] = str(self.home / "AppData" / "Local")
        env["ZHUYE_HOME"] = str(self.zhuye_home)
        env["TMPDIR"] = str(self.tmp)
        env["TEMP"] = str(self.tmp)
        env["TMP"] = str(self.tmp)
        env["GIT_CONFIG_GLOBAL"] = str(self.gitconfig)
        env["GIT_CONFIG_NOSYSTEM"] = "1"
        env["NPM_CONFIG_USERCONFIG"] = str(self.npmrc)
        env["NO_PROXY"] = "127.0.0.1,localhost,::1"
        env["no_proxy"] = "127.0.0.1,localhost,::1"
        env["INSTA_UPDATE"] = "no"

        if prepend_path:
            parts = [str(p) for p in prepend_path]
            if env.get("PATH"):
                parts.append(env["PATH"])
            env["PATH"] = os.pathsep.join(parts)

        if plugin_config is not None:
            env["ZHUYE_PLUGIN_CONFIG_JSON"] = json.dumps(plugin_config, ensure_ascii=False)

        if extra:
            env.update(extra)
        return env

    def stage_plugin(
        self,
        src_plugin_dir: Path,
        *,
        bin_source_dir: Path | None = None,
        bins: tuple[str, ...] = (),
        target: str | None = None,
        decoy_triple: str | None = None,
    ) -> Path:
        """Stage a plugin copy inside the sandbox without mutating the git working tree."""
        triple = target or host_target_triple()
        suffix = exe_suffix(triple)
        dest = self.root / f"staged-{src_plugin_dir.name}"
        if dest.exists():
            shutil.rmtree(dest)
        shutil.copytree(
            src_plugin_dir,
            dest,
            ignore=shutil.ignore_patterns("target", "__pycache__", "*.pyc"),
        )
        if bin_source_dir is not None and bins:
            arch_dir = dest / "bin" / triple
            arch_dir.mkdir(parents=True, exist_ok=True)
            for b in bins:
                src_bin = bin_source_dir / f"{b}{suffix}"
                if not src_bin.is_file():
                    raise FileNotFoundError(f"missing built binary: {src_bin}")
                atomic_copy_executable(src_bin, arch_dir / f"{b}{suffix}")
        if decoy_triple and bins:
            decoy_dir = dest / "bin" / decoy_triple
            decoy_dir.mkdir(parents=True, exist_ok=True)
            for b in bins:
                decoy = decoy_dir / f"{b}{exe_suffix(decoy_triple)}"
                decoy.write_text("decoy-other-arch\n", encoding="utf-8")
        return dest

    def write_stub(self, name: str, script_body: str, *, python_script: bool = False) -> Path:
        """Write an executable stub script inside `self.stubs_dir` (cross-platform)."""
        if os.name == "nt":
            if python_script:
                py_path = self.stubs_dir / f"{name}.py"
                py_path.write_text(script_body, encoding="utf-8")
                cmd_path = self.stubs_dir / f"{name}.cmd"
                cmd_path.write_text(
                    f'@echo off\r\n"{sys.executable}" "{py_path}" %*\r\n',
                    encoding="utf-8",
                )
                return cmd_path
            cmd_path = self.stubs_dir / f"{name}.cmd"
            cmd_path.write_text(script_body, encoding="utf-8")
            return cmd_path
        path = self.stubs_dir / name
        shebang = f"#!{sys.executable}\n" if python_script else "#!/usr/bin/env bash\n"
        body = script_body if script_body.startswith("#!") else shebang + script_body
        path.write_text(body, encoding="utf-8")
        path.chmod(path.stat().st_mode | stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH)
        return path

    def init_git_repo(
        self,
        path: Path | None = None,
        *,
        remote_url: str | None = None,
        files: dict[str, str] | None = None,
        commit_message: str = "feat: initial commit",
    ) -> Path:
        repo = (path or self.workspace).resolve()
        repo.mkdir(parents=True, exist_ok=True)
        env = self.base_env()

        def git(*args: str) -> None:
            res = subprocess.run(
                ["git", *args],
                cwd=repo,
                env=env,
                capture_output=True,
                text=True,
                encoding="utf-8",
                errors="replace",
                check=False,
            )
            if res.returncode != 0:
                raise RuntimeError(f"git {' '.join(args)} failed: {res.stderr.strip()}")

        git("init", "-q")
        git("config", "user.name", "ZhuYe E2E")
        git("config", "user.email", "e2e@zhuye.local")
        for rel, content in (files or {"README.md": "# demo\n"}).items():
            fp = repo / rel
            fp.parent.mkdir(parents=True, exist_ok=True)
            fp.write_text(content, encoding="utf-8")
        git("add", "-A")
        git("commit", "-q", "-m", commit_message)
        if remote_url:
            git("remote", "add", "origin", remote_url)
        return repo


class ManifestLoader:
    """Host-parity loader enforcing ZhuYe's exact manifest & placeholder contract."""

    @staticmethod
    def load_plugin_manifest(plugin_dir: Path) -> dict[str, Any]:
        manifest_path = plugin_dir / "plugin.toml"
        if not manifest_path.is_file():
            raise FileNotFoundError(f"missing plugin.toml in {plugin_dir}")
        return tomllib.loads(manifest_path.read_text(encoding="utf-8"))

    @staticmethod
    def validate_placeholders(raw: str, context: str = "") -> None:
        unknown = [m for m in _PLACEHOLDER_RE.findall(raw) if m not in SUPPORTED_PLACEHOLDERS]
        if unknown:
            locs = ", ".join(f"${{{u}}}" for u in dict.fromkeys(unknown))
            supported = ", ".join(f"${{{s}}}" for s in sorted(SUPPORTED_PLACEHOLDERS))
            raise ValueError(
                f"unsupported placeholder(s) {locs} in {context or raw!r}; "
                f"ZhuYe hosts only expand: {supported}"
            )

    @classmethod
    def expand_plugin_root(cls, raw: str, plugin_root: Path, *, target: str | None = None, context: str = "") -> str:
        cls.validate_placeholders(raw, context=context)
        triple = target or host_target_triple()
        os_name, arch = target_os_arch(triple)
        exe = exe_suffix(triple)
        root_str = str(plugin_root)
        return (
            raw.replace("${PLUGIN_ROOT}", root_str)
            .replace("${CLAUDE_PLUGIN_ROOT}", root_str)
            .replace("${PLUGIN_TARGET}", triple)
            .replace("${PLUGIN_PLATFORM}", host_platform_slug(triple))
            .replace("${PLUGIN_OS}", os_name)
            .replace("${PLUGIN_ARCH}", arch)
            .replace("${PLUGIN_EXE}", exe)
        )

    @classmethod
    def resolve_plugin_bin_command(
        cls,
        raw: str,
        plugin_root: Path,
        *,
        target: str | None = None,
        context: str = "",
    ) -> str:
        """Mirror `ZhuYe/crates/resources/plugin/src/capabilities/mod.rs::resolve_plugin_bin_command`."""
        cls.validate_placeholders(raw, context=context)
        triple = target or host_target_triple()
        slug = host_platform_slug(triple)
        exe = exe_suffix(triple)
        trimmed = raw.strip()
        after: str | None = None
        for prefix in ("${PLUGIN_ROOT}/bin/", "${CLAUDE_PLUGIN_ROOT}/bin/"):
            if trimmed.startswith(prefix):
                after = trimmed[len(prefix) :]
                break
        if after is not None:
            parts = after.split(None, 1)
            bin_name = parts[0] if parts else ""
            trailing = f" {parts[1]}" if len(parts) > 1 else ""
            if bin_name and not any(ch in bin_name for ch in ("/", "\\", "$", "{", "}", '"', "'")):
                for directory in (
                    plugin_root / "bin" / triple,
                    plugin_root / "bin" / slug,
                    plugin_root / "bin",
                ):
                    candidates = [directory / bin_name]
                    if exe and not bin_name.endswith(exe):
                        candidates.append(directory / f"{bin_name}{exe}")
                    for cand in candidates:
                        if cand.is_file():
                            p = str(cand)
                            if trailing and any(c.isspace() for c in p):
                                return f'"{p}"{trailing}'
                            return f"{p}{trailing}"
        return cls.expand_plugin_root(raw, plugin_root, target=triple, context=context)

    @classmethod
    def load_mcp_servers(
        cls,
        plugin_dir: Path,
        *,
        target: str | None = None,
    ) -> dict[str, dict[str, Any]]:
        manifest = cls.load_plugin_manifest(plugin_dir)
        mcp_rel = manifest.get("mcp_servers")
        if not mcp_rel:
            return {}
        mcp_path = plugin_dir / str(mcp_rel)
        if not mcp_path.is_file():
            raise FileNotFoundError(f"mcp_servers file missing: {mcp_path}")
        raw_obj = json.loads(mcp_path.read_text(encoding="utf-8"))
        if not isinstance(raw_obj, dict):
            raise ValueError(f"{mcp_path} must be a JSON object")

        # Mirror ZhuYe capabilities/mcp.rs:76-82
        wrapped = raw_obj.get("mcpServers")
        if isinstance(wrapped, dict) and "command" not in wrapped and "url" not in wrapped:
            servers_obj = wrapped
        else:
            servers_obj = raw_obj

        out: dict[str, dict[str, Any]] = {}
        for name, spec in servers_obj.items():
            if not isinstance(spec, dict):
                raise ValueError(f"{mcp_path} server {name!r} must be an object")
            raw_cmd = str(spec.get("command", ""))
            if not raw_cmd:
                raise ValueError(f"{mcp_path} server {name!r} missing command")
            cmd = cls.resolve_plugin_bin_command(
                raw_cmd,
                plugin_dir,
                target=target,
                context=f"{mcp_path.name}:{name}.command",
            )
            args = [
                cls.expand_plugin_root(
                    str(a),
                    plugin_dir,
                    target=target,
                    context=f"{mcp_path.name}:{name}.args",
                )
                for a in spec.get("args", [])
            ]
            env = {
                str(k): cls.expand_plugin_root(
                    str(v),
                    plugin_dir,
                    target=target,
                    context=f"{mcp_path.name}:{name}.env.{k}",
                )
                for k, v in (spec.get("env") or {}).items()
            }
            out[name] = {
                "command": cmd,
                "args": args,
                "env": env,
                "timeout_secs": int(spec.get("timeout_secs", 30)),
                "raw_command": raw_cmd,
            }
        return out

    @classmethod
    def load_hooks(
        cls,
        plugin_dir: Path,
        *,
        target: str | None = None,
    ) -> dict[str, list[dict[str, Any]]]:
        manifest = cls.load_plugin_manifest(plugin_dir)
        hooks_rel = manifest.get("hooks")
        if not hooks_rel:
            return {}
        hooks_path = plugin_dir / str(hooks_rel)
        if not hooks_path.is_file():
            raise FileNotFoundError(f"hooks file missing: {hooks_path}")
        raw_obj = json.loads(hooks_path.read_text(encoding="utf-8"))
        hooks_map = raw_obj.get("hooks", {})
        if not isinstance(hooks_map, dict):
            raise ValueError(f"{hooks_path} must contain object key 'hooks'")

        resolved: dict[str, list[dict[str, Any]]] = {}
        for event_name, entries in hooks_map.items():
            resolved_entries = []
            for entry in entries:
                matcher = entry.get("matcher")
                if matcher is not None:
                    for bad in ("|", "(", ")", "[", "]"):
                        if bad in str(matcher):
                            raise ValueError(
                                f"{hooks_path} {event_name} matcher {matcher!r} uses unsupported regex char {bad!r}"
                            )
                inner_hooks = []
                for h in entry.get("hooks", []):
                    htype = h.get("type", "command")
                    item = dict(h)
                    if htype == "command":
                        item["resolved_command"] = cls.resolve_plugin_bin_command(
                            str(h["command"]),
                            plugin_dir,
                            target=target,
                            context=f"{hooks_path.name}:{event_name}.command",
                        )
                    elif htype == "wasm":
                        item["resolved_wasm"] = cls.expand_plugin_root(
                            str(h["wasm"]),
                            plugin_dir,
                            target=target,
                            context=f"{hooks_path.name}:{event_name}.wasm",
                        )
                    else:
                        raise ValueError(f"unsupported hook type {htype!r} in {hooks_path}")
                    inner_hooks.append(item)
                resolved_entries.append({"matcher": matcher, "hooks": inner_hooks})
            resolved[event_name] = resolved_entries
        return resolved

    @staticmethod
    def merge_plugin_config(manifest: dict[str, Any], overrides: dict[str, Any] | None = None) -> dict[str, Any]:
        merged: dict[str, Any] = {}
        for k, spec in (manifest.get("user_config") or {}).items():
            if isinstance(spec, dict) and "default" in spec:
                merged[k] = spec["default"]
        if overrides:
            merged.update(overrides)
        return merged


class McpStdioClient:
    """Line-delimited JSON-RPC 2.0 MCP client over stdio with strict stdout purity checks."""

    def __init__(
        self,
        cmd: list[str],
        *,
        cwd: Path,
        env: dict[str, str],
        default_timeout: float = 15.0,
        secrets: tuple[str, ...] = (),
    ) -> None:
        self.cmd = list(cmd)
        self.cwd = cwd
        self.default_timeout = default_timeout
        self.secrets = secrets
        self.next_id = 1
        self.stderr_lines: list[str] = []
        self.transcript: list[dict[str, Any]] = []
        self._stdout_q: queue.Queue[str | None] = queue.Queue()
        self._closed = False

        popen_kwargs: dict[str, Any] = {
            "stdin": subprocess.PIPE,
            "stdout": subprocess.PIPE,
            "stderr": subprocess.PIPE,
            "cwd": str(cwd),
            "env": env,
            "text": True,
            "encoding": "utf-8",
            "errors": "replace",
            "bufsize": 1,
        }
        if os.name == "nt":
            popen_kwargs["creationflags"] = getattr(subprocess, "CREATE_NEW_PROCESS_GROUP", 0)
        else:
            popen_kwargs["start_new_session"] = True

        self.proc = subprocess.Popen(self.cmd, **popen_kwargs)
        self._stdout_thread = threading.Thread(target=self._pump_stdout, daemon=True)
        self._stderr_thread = threading.Thread(target=self._pump_stderr, daemon=True)
        self._stdout_thread.start()
        self._stderr_thread.start()

    @classmethod
    def from_plugin(
        cls,
        plugin_dir: Path,
        sandbox: PluginHostSandbox,
        *,
        server_name: str | None = None,
        config_overrides: dict[str, Any] | None = None,
        extra_env: dict[str, str] | None = None,
        prepend_path: list[Path] | None = None,
        cwd: Path | None = None,
        target: str | None = None,
        default_timeout: float = 15.0,
        secrets: tuple[str, ...] = (),
    ) -> McpStdioClient:
        manifest = ManifestLoader.load_plugin_manifest(plugin_dir)
        servers = ManifestLoader.load_mcp_servers(plugin_dir, target=target)
        if not servers:
            raise ValueError(f"plugin {plugin_dir} declares no MCP servers")
        spec = servers[server_name] if server_name else next(iter(servers.values()))
        merged_cfg = ManifestLoader.merge_plugin_config(manifest, config_overrides)
        env = sandbox.base_env(
            extra={**spec["env"], **(extra_env or {})},
            plugin_config=merged_cfg if (manifest.get("user_config") or config_overrides) else None,
            prepend_path=prepend_path,
        )
        cmd = [spec["command"], *spec["args"]]
        return cls(
            cmd,
            cwd=cwd or sandbox.workspace,
            env=env,
            default_timeout=default_timeout,
            secrets=secrets,
        )

    def _pump_stdout(self) -> None:
        assert self.proc.stdout is not None
        try:
            for line in self.proc.stdout:
                self._stdout_q.put(line)
        finally:
            self._stdout_q.put(None)

    def _pump_stderr(self) -> None:
        assert self.proc.stderr is not None
        for line in self.proc.stderr:
            self.stderr_lines.append(line.rstrip("\r\n"))

    def __enter__(self) -> McpStdioClient:
        return self

    def __exit__(self, exc_type: Any, exc: Any, tb: Any) -> None:
        if not self._closed:
            self.close()

    def stderr_text(self) -> str:
        return redact_text("\n".join(self.stderr_lines), self.secrets)

    def send_notification(self, method: str, params: dict[str, Any] | None = None) -> None:
        assert self.proc.stdin is not None
        msg: dict[str, Any] = {"jsonrpc": "2.0", "method": method}
        if params is not None:
            msg["params"] = params
        line = json.dumps(msg, ensure_ascii=False)
        self.transcript.append({"dir": "tx", "msg": redact_value(msg, self.secrets)})
        self.proc.stdin.write(line + "\n")
        self.proc.stdin.flush()

    def send_raw(self, req: dict[str, Any]) -> None:
        assert self.proc.stdin is not None
        self.transcript.append({"dir": "tx", "msg": redact_value(req, self.secrets)})
        self.proc.stdin.write(json.dumps(req, ensure_ascii=False) + "\n")
        self.proc.stdin.flush()

    def recv_jsonrpc(self, *, timeout: float | None = None) -> dict[str, Any]:
        deadline = time.monotonic() + (timeout if timeout is not None else self.default_timeout)
        while True:
            remaining = deadline - time.monotonic()
            if remaining <= 0:
                raise TimeoutError(
                    f"MCP stdout read timed out after {timeout or self.default_timeout}s; "
                    f"cmd={self.cmd}; stderr={self.stderr_text()[-800:]}"
                )
            try:
                raw = self._stdout_q.get(timeout=remaining)
            except queue.Empty as exc:
                raise TimeoutError(
                    f"MCP stdout read timed out after {timeout or self.default_timeout}s; "
                    f"cmd={self.cmd}; stderr={self.stderr_text()[-800:]}"
                ) from exc
            if raw is None:
                raise EOFError(
                    f"MCP server exited prematurely (rc={self.proc.poll()}); "
                    f"cmd={self.cmd}; stderr={self.stderr_text()[-800:]}"
                )
            stripped = raw.strip()
            if not stripped:
                continue
            try:
                msg = json.loads(stripped)
            except json.JSONDecodeError as exc:
                raise AssertionError(
                    f"MCP stdout purity violation (non-JSON line): {stripped[:300]!r}; "
                    f"stderr={self.stderr_text()[-500:]}"
                ) from exc
            if not isinstance(msg, dict) or msg.get("jsonrpc") != "2.0":
                raise AssertionError(f"MCP stdout purity violation (not JSON-RPC 2.0): {msg!r}")
            self.transcript.append({"dir": "rx", "msg": redact_value(msg, self.secrets)})
            return msg

    def request(
        self,
        method: str,
        params: dict[str, Any] | None = None,
        *,
        timeout: float | None = None,
    ) -> dict[str, Any]:
        req_id = self.next_id
        self.next_id += 1
        req: dict[str, Any] = {
            "jsonrpc": "2.0",
            "id": req_id,
            "method": method,
            "params": params if params is not None else {},
        }
        self.send_raw(req)
        deadline = time.monotonic() + (timeout if timeout is not None else self.default_timeout)
        while True:
            resp = self.recv_jsonrpc(timeout=max(0.05, deadline - time.monotonic()))
            if resp.get("id") == req_id:
                return resp

    def initialize(self, *, protocol_version: str = "2025-06-18") -> dict[str, Any]:
        resp = self.request(
            "initialize",
            {
                "protocolVersion": protocol_version,
                "capabilities": {},
                "clientInfo": {"name": "zhuye-plugins-e2e", "version": "1.0.0"},
            },
        )
        if "error" in resp:
            raise AssertionError(f"initialize returned error: {resp['error']}")
        result = resp.get("result") or {}
        if "serverInfo" not in result:
            raise AssertionError(f"initialize missing serverInfo: {resp}")
        self.notify_initialized()
        return result

    def notify_initialized(self) -> None:
        self.send_notification("notifications/initialized")

    def ping(self) -> dict[str, Any]:
        resp = self.request("ping", {})
        if "error" in resp:
            raise AssertionError(f"ping failed: {resp}")
        return resp

    def list_tools(self) -> list[dict[str, Any]]:
        resp = self.request("tools/list", {})
        if "error" in resp:
            raise AssertionError(f"tools/list failed: {resp}")
        tools = (resp.get("result") or {}).get("tools")
        if not isinstance(tools, list):
            raise AssertionError(f"tools/list missing tools array: {resp}")
        return tools

    def call_tool(
        self,
        name: str,
        arguments: dict[str, Any] | None = None,
        *,
        expect_error: bool | None = False,
        timeout: float | None = None,
    ) -> dict[str, Any]:
        resp = self.request(
            "tools/call",
            {"name": name, "arguments": arguments if arguments is not None else {}},
            timeout=timeout,
        )
        if "error" in resp:
            if expect_error is True:
                return {"isError": True, "content": [{"type": "text", "text": str(resp["error"])}]}
            raise AssertionError(f"tools/call {name} returned JSON-RPC error: {resp['error']}")
        result = resp.get("result") or {}
        is_err = bool(result.get("isError", False))
        if expect_error is False and is_err:
            raise AssertionError(f"tools/call {name} unexpectedly returned isError=true: {result}")
        if expect_error is True and not is_err:
            raise AssertionError(f"tools/call {name} expected isError=true but succeeded: {result}")
        return result

    def extract_text(self, result: dict[str, Any]) -> str:
        chunks = [
            c.get("text", "")
            for c in (result.get("content") or [])
            if isinstance(c, dict) and c.get("type") == "text"
        ]
        return "\n".join(chunks)

    def call_text(
        self,
        name: str,
        arguments: dict[str, Any] | None = None,
        *,
        expect_error: bool | None = False,
        timeout: float | None = None,
    ) -> str:
        return self.extract_text(
            self.call_tool(name, arguments, expect_error=expect_error, timeout=timeout)
        )

    def call_json(
        self,
        name: str,
        arguments: dict[str, Any] | None = None,
        *,
        expect_error: bool | None = False,
        timeout: float | None = None,
    ) -> Any:
        text = self.call_text(name, arguments, expect_error=expect_error, timeout=timeout)
        return json.loads(text)

    def assert_unknown_method_rejected(self, method: str = "zhuye/nonexistent_method") -> dict[str, Any]:
        resp = self.request(method, {})
        has_rpc_err = isinstance(resp.get("error"), dict)
        has_tool_err = bool((resp.get("result") or {}).get("isError", False))
        if not (has_rpc_err or has_tool_err):
            raise AssertionError(f"unknown method {method!r} was not rejected: {resp}")
        return resp

    def close(self, *, timeout: float = 5.0) -> int:
        if self._closed:
            return self.proc.returncode if self.proc.returncode is not None else -1
        self._closed = True
        try:
            if self.proc.stdin and not self.proc.stdin.closed:
                self.proc.stdin.close()
        except Exception:
            pass
        try:
            rc = self.proc.wait(timeout=timeout)
        except subprocess.TimeoutExpired:
            kill_process_tree(self.proc)
            raise AssertionError(
                f"MCP server failed to exit cleanly within {timeout}s after stdin EOF; cmd={self.cmd}"
            )
        self._stdout_thread.join(timeout=1.0)
        self._stderr_thread.join(timeout=1.0)
        for stream in (self.proc.stdout, self.proc.stderr):
            if stream is not None and not stream.closed:
                try:
                    stream.close()
                except Exception:
                    pass
        if rc != 0:
            raise AssertionError(
                f"MCP server exited with non-zero code {rc} after stdin EOF; "
                f"cmd={self.cmd}; stderr={self.stderr_text()[-800:]}"
            )
        return rc


@dataclass
class HookRunResult:
    command: str
    returncode: int
    stdout: str
    stderr: str
    decision_json: dict[str, Any] | None
    timed_out: bool = False


class HookRunner:
    """Executes `hooks/hooks.json` command hooks with ZhuYe-compatible event payloads."""

    def __init__(
        self,
        plugin_dir: Path,
        sandbox: PluginHostSandbox,
        *,
        target: str | None = None,
        config_overrides: dict[str, Any] | None = None,
    ) -> None:
        self.plugin_dir = plugin_dir
        self.sandbox = sandbox
        self.target = target
        self.manifest = ManifestLoader.load_plugin_manifest(plugin_dir)
        self.hooks = ManifestLoader.load_hooks(plugin_dir, target=target)
        self.default_cfg = ManifestLoader.merge_plugin_config(self.manifest, config_overrides)

    def run_event(
        self,
        event_name: str,
        payload: dict[str, Any] | str,
        *,
        match_text: str = "",
        extra_env: dict[str, str] | None = None,
        config_overrides: dict[str, Any] | None = None,
        cwd: Path | None = None,
        timeout: float | None = None,
    ) -> list[HookRunResult]:
        entries = self.hooks.get(event_name, [])
        cfg = dict(self.default_cfg)
        if config_overrides:
            cfg.update(config_overrides)
        env = self.sandbox.base_env(
            extra=extra_env,
            plugin_config=cfg if (self.manifest.get("user_config") or config_overrides) else None,
        )
        raw_input = payload if isinstance(payload, str) else json.dumps(payload, ensure_ascii=False)
        results: list[HookRunResult] = []
        for entry in entries:
            if not wildcard_match(entry.get("matcher"), match_text):
                continue
            for h in entry["hooks"]:
                if h.get("type", "command") != "command":
                    continue
                cmd_str = h["resolved_command"]
                # Give freshly staged binaries enough headroom for macOS first-exec Gatekeeper/AMFI scan.
                t_out = timeout if timeout is not None else max(float(h.get("timeout", 10)), 15.0)
                results.append(
                    self._exec_command_hook(
                        cmd_str,
                        raw_input,
                        cwd=cwd or self.sandbox.workspace,
                        env=env,
                        timeout=t_out,
                    )
                )
        return results

    @staticmethod
    def _exec_command_hook(
        cmd_str: str,
        stdin_text: str,
        *,
        cwd: Path,
        env: dict[str, str],
        timeout: float,
    ) -> HookRunResult:
        # Direct exec when resolved_command points to an existing executable file (no shell quoting loss).
        direct_path = Path(cmd_str)
        use_shell = not direct_path.is_file()
        popen_args: Any = cmd_str if use_shell else [str(direct_path)]
        kwargs: dict[str, Any] = {
            "stdin": subprocess.PIPE,
            "stdout": subprocess.PIPE,
            "stderr": subprocess.PIPE,
            "cwd": str(cwd),
            "env": env,
            "text": True,
            "encoding": "utf-8",
            "errors": "replace",
            "shell": use_shell,
        }
        if os.name == "nt":
            kwargs["creationflags"] = getattr(subprocess, "CREATE_NEW_PROCESS_GROUP", 0)
        else:
            kwargs["start_new_session"] = True
        proc = subprocess.Popen(popen_args, **kwargs)
        timed_out = False
        try:
            out, err = proc.communicate(input=stdin_text + "\n", timeout=timeout)
        except subprocess.TimeoutExpired:
            timed_out = True
            kill_process_tree(proc)
            out, err = "", f"hook timed out after {timeout}s"
        parsed: dict[str, Any] | None = None
        stripped = out.strip()
        if stripped:
            try:
                obj = json.loads(stripped)
                if isinstance(obj, dict):
                    parsed = obj
            except json.JSONDecodeError:
                parsed = None
        return HookRunResult(
            command=cmd_str,
            returncode=124 if timed_out else (proc.returncode or 0),
            stdout=out,
            stderr=err,
            decision_json=parsed,
            timed_out=timed_out,
        )

    @staticmethod
    def _ctx(workspace: Path) -> dict[str, Any]:
        return {
            "session_id": str(uuid.uuid4()),
            "turn_id": str(uuid.uuid4()),
            "workspace": str(workspace),
            "permission_mode": "auto",
        }

    @classmethod
    def pre_tool_event(cls, tool: str, args: dict[str, Any], workspace: Path) -> dict[str, Any]:
        return {
            "kind": "pre_tool_use",
            "tool": tool,
            "args": args,
            "arguments": args,
            "workspace": str(workspace),
            "ctx": cls._ctx(workspace),
        }

    @classmethod
    def post_tool_event(
        cls,
        tool: str,
        args: dict[str, Any],
        output: str,
        workspace: Path,
        *,
        is_error: bool = False,
    ) -> dict[str, Any]:
        return {
            "kind": "post_tool_use",
            "tool": tool,
            "args": args,
            "arguments": args,
            "output": output,
            "is_error": is_error,
            "workspace": str(workspace),
            "ctx": cls._ctx(workspace),
        }

    @classmethod
    def post_tool_failure_event(
        cls,
        tool: str,
        args: dict[str, Any],
        error: str,
        workspace: Path,
    ) -> dict[str, Any]:
        return {
            "kind": "post_tool_use_failure",
            "tool": tool,
            "args": args,
            "arguments": args,
            "error": {"type": "command_failed", "message": error},
            "workspace": str(workspace),
            "ctx": cls._ctx(workspace),
        }

    @classmethod
    def stop_event(cls, workspace: Path, *, attempt: int = 0) -> dict[str, Any]:
        return {
            "kind": "stop",
            "attempt": attempt,
            "workspace": str(workspace),
            "ctx": cls._ctx(workspace),
        }

    @classmethod
    def turn_settled_event(
        cls,
        workspace: Path,
        summary: str,
        *,
        tool_calls: int = 1,
        failed: bool = False,
    ) -> dict[str, Any]:
        ctx = cls._ctx(workspace)
        return {
            "kind": "turn_settled",
            "turn_id": ctx["turn_id"],
            "workspace": str(workspace),
            "summary": summary,
            "tool_calls": tool_calls,
            "failed": failed,
            "ctx": ctx,
        }


class _NoFqdnThreadingHTTPServer(ThreadingHTTPServer):
    daemon_threads = True
    allow_reuse_address = True

    def server_bind(self) -> None:
        # Mirror Desktop/tests/e2e/mock_provider.py: skip slow macOS VM reverse DNS lookup.
        socket.socket.setsockopt(self.socket, socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        self.socket.bind(self.server_address)
        host, port = self.socket.getsockname()[:2]
        self.server_name = str(host)
        self.server_port = int(port)


class LocalHttpMock:
    """In-process loopback HTTP server recording every incoming request."""

    def __init__(
        self,
        handler: Callable[[str, str, dict[str, str], bytes], tuple[int, dict[str, str], bytes]] | None = None,
    ) -> None:
        self.handler = handler
        self.requests: list[dict[str, Any]] = []
        self._lock = threading.Lock()
        self._server: _NoFqdnThreadingHTTPServer | None = None
        self._thread: threading.Thread | None = None

    def __enter__(self) -> LocalHttpMock:
        outer = self

        class Handler(BaseHTTPRequestHandler):
            protocol_version = "HTTP/1.1"

            def log_message(self, format: str, *args: Any) -> None:  # noqa: A002
                pass

            def _handle(self) -> None:
                length = int(self.headers.get("Content-Length", "0") or "0")
                body = self.rfile.read(length) if length > 0 else b""
                hdrs = {k.lower(): v for k, v in self.headers.items()}
                with outer._lock:
                    outer.requests.append(
                        {
                            "method": self.command,
                            "path": self.path,
                            "headers": hdrs,
                            "body": body,
                        }
                    )
                if outer.handler is not None:
                    status, resp_headers, resp_body = outer.handler(self.command, self.path, hdrs, body)
                else:
                    status = 200
                    resp_headers = {"Content-Type": "application/json"}
                    resp_body = json.dumps({"ok": True, "path": self.path}).encode("utf-8")
                self.send_response(status)
                for k, v in resp_headers.items():
                    self.send_header(k, v)
                self.send_header("Content-Length", str(len(resp_body)))
                self.end_headers()
                self.wfile.write(resp_body)

            def do_GET(self) -> None:  # noqa: N802
                self._handle()

            def do_POST(self) -> None:  # noqa: N802
                self._handle()

            def do_PUT(self) -> None:  # noqa: N802
                self._handle()

            def do_DELETE(self) -> None:  # noqa: N802
                self._handle()

            def do_PATCH(self) -> None:  # noqa: N802
                self._handle()

        self._server = _NoFqdnThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self._thread = threading.Thread(target=self._server.serve_forever, daemon=True)
        self._thread.start()
        return self

    def __exit__(self, exc_type: Any, exc: Any, tb: Any) -> None:
        if self._server is not None:
            self._server.shutdown()
            self._server.server_close()
        if self._thread is not None:
            self._thread.join(timeout=2.0)

    @property
    def port(self) -> int:
        assert self._server is not None
        return int(self._server.server_port)

    @property
    def url(self) -> str:
        return f"http://127.0.0.1:{self.port}"


def _recv_exact(sock: socket.socket, n: int) -> bytes:
    buf = bytearray()
    while len(buf) < n:
        chunk = sock.recv(n - len(buf))
        if not chunk:
            raise EOFError(f"socket closed with {len(buf)}/{n} bytes read")
        buf.extend(chunk)
    return bytes(buf)


def send_ipc_frame(sock: socket.socket, obj: dict[str, Any]) -> None:
    payload = json.dumps(obj, ensure_ascii=False).encode("utf-8")
    if len(payload) > MAX_IPC_FRAME_BYTES:
        raise ValueError(f"IPC frame too large: {len(payload)}")
    sock.sendall(struct.pack("<I", len(payload)) + payload)


def recv_ipc_frame(sock: socket.socket, timeout: float = 5.0) -> dict[str, Any]:
    sock.settimeout(timeout)
    header = _recv_exact(sock, 4)
    (length,) = struct.unpack("<I", header)
    if length > MAX_IPC_FRAME_BYTES:
        raise ValueError(f"IPC frame length exceeds cap: {length}")
    raw = _recv_exact(sock, length)
    return json.loads(raw.decode("utf-8"))


class RemoteIpcHostMock:
    """Minimal loopback TCP server speaking `crates/remote-ipc` `u32_le_len + JSON` frames."""

    def __init__(self, *, timeout: float = 10.0) -> None:
        self.timeout = timeout
        self._srv = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
        self._srv.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        self._srv.bind(("127.0.0.1", 0))
        self._srv.listen(4)
        self._srv.settimeout(self.timeout)
        self.port = self._srv.getsockname()[1]
        self.addr = f"127.0.0.1:{self.port}"
        self.conn: socket.socket | None = None

    def __enter__(self) -> RemoteIpcHostMock:
        return self

    def __exit__(self, exc_type: Any, exc: Any, tb: Any) -> None:
        if self.conn is not None:
            try:
                self.conn.close()
            except Exception:
                pass
        try:
            self._srv.close()
        except Exception:
            pass

    def accept(self, timeout: float | None = None) -> socket.socket:
        self._srv.settimeout(timeout if timeout is not None else self.timeout)
        conn, _ = self._srv.accept()
        conn.settimeout(self.timeout)
        self.conn = conn
        return conn

    def send(self, msg: dict[str, Any]) -> None:
        assert self.conn is not None
        send_ipc_frame(self.conn, msg)

    def recv(self, timeout: float | None = None) -> dict[str, Any]:
        assert self.conn is not None
        return recv_ipc_frame(self.conn, timeout=timeout if timeout is not None else self.timeout)


@dataclass
class Checks:
    """Collects field-level E2E check outcomes with anti-false-green folding."""

    items: list[dict[str, str]] = field(default_factory=list)
    metrics: dict[str, Any] = field(default_factory=dict)

    def pass_(self, name: str, detail: str = "") -> None:
        self.items.append({"name": name, "status": "pass", "detail": detail})

    def fail(self, name: str, detail: str = "") -> None:
        self.items.append({"name": name, "status": "fail", "detail": detail})

    def skip(self, name: str, detail: str = "") -> None:
        self.items.append({"name": name, "status": "skip", "detail": detail})

    def info(self, name: str, detail: str = "") -> None:
        self.items.append({"name": name, "status": "info", "detail": detail})

    def check(self, name: str, condition: bool, detail: str = "") -> bool:
        if condition:
            self.pass_(name, detail)
        else:
            self.fail(name, detail)
        return condition

    def run(self, name: str, fn: Callable[[], str | None]) -> bool:
        try:
            detail = fn()
            self.pass_(name, detail or "")
            return True
        except Exception as exc:
            tb_tail = "".join(traceback.format_exception_only(type(exc), exc)).strip()
            self.fail(name, tb_tail)
            return False

    def status(self, *, strict: bool = False) -> str:
        statuses = [i["status"] for i in self.items if i["status"] != "info"]
        if not statuses:
            return "FAIL"
        if "fail" in statuses:
            return "FAIL"
        if strict and "skip" in statuses:
            return "FAIL"
        if all(s == "skip" for s in statuses):
            return "SKIP"
        return "PASS"


@dataclass
class E2EContext:
    plugin: str
    plugin_dir: Path
    manifest: dict[str, Any]
    sandbox: PluginHostSandbox
    checks: Checks
    target: str
    mode: str
    timeout: float
    clients_seen: list[McpStdioClient] = field(default_factory=list)

    def open_mcp(
        self,
        *,
        server_name: str | None = None,
        config_overrides: dict[str, Any] | None = None,
        extra_env: dict[str, str] | None = None,
        prepend_path: list[Path] | None = None,
        cwd: Path | None = None,
        default_timeout: float | None = None,
        secrets: tuple[str, ...] = (),
    ) -> McpStdioClient:
        client = McpStdioClient.from_plugin(
            self.plugin_dir,
            self.sandbox,
            server_name=server_name,
            config_overrides=config_overrides,
            extra_env=extra_env,
            prepend_path=prepend_path,
            cwd=cwd,
            target=self.target,
            default_timeout=default_timeout if default_timeout is not None else min(self.timeout, 20.0),
            secrets=secrets,
        )
        self.clients_seen.append(client)
        return client

    def hook_runner(self, *, config_overrides: dict[str, Any] | None = None) -> HookRunner:
        return HookRunner(
            self.plugin_dir,
            self.sandbox,
            target=self.target,
            config_overrides=config_overrides,
        )


def _hash_plugin_binaries(plugin_dir: Path, target: str) -> dict[str, str]:
    digests: dict[str, str] = {}
    for candidate_dir in (plugin_dir / "bin" / target, plugin_dir / "bin"):
        if not candidate_dir.is_dir():
            continue
        for item in sorted(candidate_dir.iterdir()):
            if item.is_file() and item.name not in digests:
                digests[item.name] = sha256_file(item)
    return digests


def _save_failure_evidence(
    ctx: E2EContext,
    result_obj: dict[str, Any],
    *,
    evidence_root: Path | None = None,
) -> None:
    ev_dir = (evidence_root or (REPO_ROOT / ".test-results" / "evidence")) / ctx.plugin
    ev_dir.mkdir(parents=True, exist_ok=True)
    stderr_parts = []
    transcript_lines = []
    for idx, client in enumerate(ctx.clients_seen):
        stderr_parts.append(f"=== client[{idx}] {client.cmd} ===\n{client.stderr_text()}\n")
        for entry in client.transcript:
            transcript_lines.append(json.dumps({"client": idx, **entry}, ensure_ascii=False))
    (ev_dir / "stderr.log").write_text("\n".join(stderr_parts), encoding="utf-8")
    (ev_dir / "rpc_transcript.jsonl").write_text("\n".join(transcript_lines) + "\n", encoding="utf-8")
    repro = (
        f"python3 tests/e2e/plugins/{ctx.plugin}.py "
        f"--plugin-dir {ctx.plugin_dir} --target {ctx.target} --mode {ctx.mode} --keep"
    )
    identity = {
        "plugin": ctx.plugin,
        "version": result_obj["version"],
        "target": ctx.target,
        "mode": ctx.mode,
        "status": result_obj["status"],
        "binary_sha256": result_obj["binary_sha256"],
        "reproduce": repro,
    }
    (ev_dir / "identity.json").write_text(json.dumps(identity, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")


def run_plugin_e2e_main(
    plugin_dir_name: str,
    e2e_fn: Callable[[E2EContext], None],
    *,
    tier: str = "offline",
    argv: list[str] | None = None,
) -> int:
    """Standard CLI entrypoint shared by every `tests/e2e/plugins/<dir>.py` script."""
    configure_stdio_utf8()
    parser = argparse.ArgumentParser(description=f"Standalone E2E test for plugin {plugin_dir_name}")
    parser.add_argument("--plugin-dir", type=Path, default=REPO_ROOT / "plugins" / plugin_dir_name)
    parser.add_argument("--bin-dir", type=Path, default=None, help="Optional dir of built binaries to stage")
    parser.add_argument("--target", default=host_target_triple())
    parser.add_argument("--mode", choices=("dev", "archive"), default="dev")
    parser.add_argument("--result", type=Path, default=None)
    parser.add_argument("--timeout", type=float, default=60.0)
    parser.add_argument("--strict", action="store_true", default=os.environ.get("GATE_STRICT") == "1")
    parser.add_argument("--keep", action="store_true")
    args = parser.parse_args(argv)

    started = time.monotonic()
    checks = Checks()
    plugin_dir = args.plugin_dir.resolve()
    manifest_name = plugin_dir_name
    version = ""
    bin_hashes: dict[str, str] = {}
    ctx: E2EContext | None = None

    try:
        manifest = ManifestLoader.load_plugin_manifest(plugin_dir)
        manifest_name = str(manifest["name"])
        version = str(manifest.get("version", ""))
        with PluginHostSandbox(plugin_dir_name, keep=args.keep) as sandbox:
            work_plugin_dir = plugin_dir
            if args.bin_dir is not None:
                catalog = tomllib.loads((REPO_ROOT / "plugins" / "catalog.toml").read_text(encoding="utf-8"))
                entry = next((e for e in catalog["plugins"] if e["dir"] == plugin_dir_name), None)
                bins = tuple(entry.get("binaries", [])) if entry else ()
                work_plugin_dir = sandbox.stage_plugin(
                    plugin_dir,
                    bin_source_dir=args.bin_dir.resolve(),
                    bins=bins,
                    target=args.target,
                )
            bin_hashes = _hash_plugin_binaries(work_plugin_dir, args.target)
            ctx = E2EContext(
                plugin=plugin_dir_name,
                plugin_dir=work_plugin_dir,
                manifest=manifest,
                sandbox=sandbox,
                checks=checks,
                target=args.target,
                mode=args.mode,
                timeout=args.timeout,
            )
            e2e_fn(ctx)
            final_status = checks.status(strict=args.strict)
            result_obj = {
                "schema": RESULT_SCHEMA,
                "plugin": plugin_dir_name,
                "manifest_name": manifest_name,
                "version": version,
                "tier": tier,
                "mode": args.mode,
                "target": args.target,
                "status": final_status,
                "duration_ms": int((time.monotonic() - started) * 1000),
                "binary_sha256": bin_hashes,
                "checks": checks.items,
                "metrics": checks.metrics,
            }
            if final_status == "FAIL":
                _save_failure_evidence(ctx, result_obj)
    except Exception as exc:
        checks.fail("unhandled_exception", "".join(traceback.format_exception(type(exc), exc, exc.__traceback__)).strip()[-2000:])
        final_status = "FAIL"
        result_obj = {
            "schema": RESULT_SCHEMA,
            "plugin": plugin_dir_name,
            "manifest_name": manifest_name,
            "version": version,
            "tier": tier,
            "mode": args.mode,
            "target": args.target,
            "status": final_status,
            "duration_ms": int((time.monotonic() - started) * 1000),
            "binary_sha256": bin_hashes,
            "checks": checks.items,
            "metrics": checks.metrics,
        }
        if ctx is not None:
            _save_failure_evidence(ctx, result_obj)

    if args.result is not None:
        args.result.parent.mkdir(parents=True, exist_ok=True)
        args.result.write_text(json.dumps(result_obj, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")

    # Compact deterministic summary on stdout
    passed = sum(1 for c in checks.items if c["status"] == "pass")
    failed = sum(1 for c in checks.items if c["status"] == "fail")
    skipped = sum(1 for c in checks.items if c["status"] == "skip")
    print(f"[{final_status}] {plugin_dir_name} ({result_obj['duration_ms']}ms): {passed} passed, {failed} failed, {skipped} skipped")
    for c in checks.items:
        if c["status"] in ("fail", "skip"):
            print(f"  {c['status'].upper():4s} {c['name']}: {c['detail']}")

    if final_status == "PASS":
        return 0
    if final_status == "SKIP":
        return 2
    return 1


@contextmanager
def temporary_cwd(path: Path):
    prev = Path.cwd()
    os.chdir(path)
    try:
        yield
    finally:
        os.chdir(prev)
