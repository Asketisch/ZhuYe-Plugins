#!/usr/bin/env python3
"""Standalone E2E test for `bin-recon` (identify, native, strings, containers, manifests, HAR, ledger, bridge)."""

from __future__ import annotations

import hashlib
import json
import os
import struct
import sys
import time
import zlib
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from harness import E2EContext, run_plugin_e2e_main  # noqa: E402

READ_ONLY_TOOLS = {
    "recon_identify",
    "recon_native",
    "recon_strings",
    "recon_container",
    "recon_manifest",
    "recon_js_app",
    "recon_har",
    "recon_note_list",
    "recon_providers",
    "recon_disasm",
}
MUTATING_TOOLS = {"recon_extract", "recon_note_add"}

# ───────────────────────── fixtures (hand-assembled minimal samples) ─────────────────────────


def _elf64() -> bytes:
    """Minimal ELF64 PIE: interpreter, dynamic section, dynsym, GNU build-id and symtab."""
    base = 0x400000

    def shdr(name, typ, flags, addr, off, size, link, entsize):
        return struct.pack("<IIQQQQIIQQ", name, typ, flags, addr, off, size, link, 0, 0, entsize)

    def phdr(typ, flags, off, vaddr, filesz):
        return struct.pack("<IIQQQQQQ", typ, flags, off, vaddr, vaddr, filesz, filesz, 0x1000)

    def sym(name, info, shndx, value):
        return struct.pack("<IBBHQQ", name, info, 0, shndx, value, 0)

    class StrTab:
        def __init__(self) -> None:
            self.buf = b"\0"

        def add(self, s: str) -> int:
            off = len(self.buf)
            self.buf += s.encode() + b"\0"
            return off

    d = bytearray(64 + 4 * 56)
    shstr, dynstr, strtab = StrTab(), StrTab(), StrTab()
    interp_off = len(d)
    interp = b"/lib/ld.so\0"
    d += interp
    note_off = len(d)
    note = struct.pack("<III", 4, 8, 3) + b"GNU\0" + bytes([0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88])
    d += note
    text_off = len(d)
    d += b"\xc3" * 8

    o_libc = dynstr.add("libc.so.6")
    o_libm = dynstr.add("libm.so.6")
    o_soname = dynstr.add("demo.so")
    o_runpath = dynstr.add("/usr/lib")
    o_chk = dynstr.add("__stack_chk_fail")
    o_main = dynstr.add("main")
    dynstr_off = len(d)
    d += dynstr.buf
    dynsym_off = len(d)
    d += sym(0, 0, 0, 0) + sym(o_chk, 0x12, 0, 0) + sym(o_main, 0x12, 3, base + text_off)
    dynamic_off = len(d)
    for tag, val in [
        (1, o_libc),
        (1, o_libm),
        (14, o_soname),
        (29, o_runpath),
        (5, base + dynstr_off),
        (10, len(dynstr.buf)),
        (6, base + dynsym_off),
        (30, 0x8),
        (0x6FFFFFFB, 0x08000001),
        (0, 0),
    ]:
        d += struct.pack("<qQ", tag, val)
    dynamic_len = len(d) - dynamic_off

    comment_off = len(d)
    comment = b"rustc version 1.100.0\nGCC: (Ubuntu 11.4.0) 11.4.0\0"
    d += comment
    o_local = strtab.add("local_fn")
    symtab_off = len(d)
    d += sym(0, 0, 0, 0) + sym(o_local, 0x02, 3, base + text_off + 4)
    strtab_off = len(d)
    d += strtab.buf

    names = [
        ".interp",
        ".note.gnu.build-id",
        ".text",
        ".dynstr",
        ".dynsym",
        ".dynamic",
        ".comment",
        ".symtab",
        ".strtab",
        ".shstrtab",
    ]
    n = [shstr.add(s) for s in names]
    shstrtab_off = len(d)
    d += shstr.buf
    d += b"\0" * (-len(d) % 8)
    shoff = len(d)

    addr = lambda o: base + o  # noqa: E731
    d += b"\0" * 64
    for s in [
        shdr(n[0], 1, 2, addr(interp_off), interp_off, len(interp), 0, 0),
        shdr(n[1], 7, 2, addr(note_off), note_off, len(note), 0, 0),
        shdr(n[2], 1, 6, addr(text_off), text_off, 8, 0, 0),
        shdr(n[3], 3, 2, addr(dynstr_off), dynstr_off, len(dynstr.buf), 0, 0),
        shdr(n[4], 11, 2, addr(dynsym_off), dynsym_off, 72, 4, 24),
        shdr(n[5], 6, 3, addr(dynamic_off), dynamic_off, dynamic_len, 4, 16),
        shdr(n[6], 1, 0x30, 0, comment_off, len(comment), 0, 0),
        shdr(n[7], 2, 0, 0, symtab_off, 48, 9, 24),
        shdr(n[8], 3, 0, 0, strtab_off, len(strtab.buf), 0, 0),
        shdr(n[9], 3, 0, 0, shstrtab_off, len(shstr.buf), 0, 0),
    ]:
        d += s

    total = len(d)
    ph = [
        phdr(1, 5, 0, base, total),
        phdr(3, 4, interp_off, base + interp_off, len(interp)),
        phdr(0x6474E551, 6, 0, 0, 0),
        phdr(0x6474E552, 4, dynamic_off, base + dynamic_off, dynamic_len),
    ]
    for i, p in enumerate(ph):
        d[64 + i * 56 : 64 + (i + 1) * 56] = p
    d[0:4] = b"\x7fELF"
    d[4], d[5], d[6] = 2, 1, 1
    struct.pack_into("<HHI", d, 16, 3, 62, 1)  # ET_DYN, x86-64
    struct.pack_into("<QQQ", d, 24, base + text_off, 64, shoff)
    struct.pack_into("<HHHHHH", d, 52, 64, 56, 4, 64, 11, 10)
    return bytes(d)


def _macho64() -> bytes:
    """Minimal Mach-O 64 executable: segment, UUID, dylibs, symtab, code signature with entitlements."""

    def lc(cmd: int, body: bytes) -> bytes:
        return struct.pack("<II", cmd, 8 + len(body)) + body

    def pad4(b: bytearray) -> None:
        b += b"\0" * (-len(b) % 4)

    def dylib(cmd: int, name: str) -> bytes:
        body = bytearray(struct.pack("<IIII", 24, 2, 0x051F0000, 0x051F0000) + name.encode() + b"\0")
        pad4(body)
        return lc(cmd, bytes(body))

    seg = struct.pack(
        "<16sQQQQiiII", b"__TEXT".ljust(16, b"\0"), 0x100000000, 0x4000, 0, 0x4000, 5, 5, 1, 0
    )
    cmd = bytearray()
    cmd += lc(0x19, seg)
    cmd += lc(0x1B, bytes(range(1, 17)))
    cmd += dylib(0x0C, "/usr/lib/libSystem.B.dylib")
    cmd += dylib(0x80000018, "/usr/lib/libz.1.dylib")
    rpath = bytearray(struct.pack("<I", 12) + b"@executable_path/../Frameworks\0")
    pad4(rpath)
    cmd += lc(0x8000001C, bytes(rpath))
    cmd += lc(0x24, struct.pack("<II", 0x000A0F07, 0x000B0000))
    cmd += lc(0x80000028, struct.pack("<QQ", 0x1000, 0))

    symoff = (32 + len(cmd) + 24 + 16 + 7) // 8 * 8
    stroff = symoff + 3 * 16
    strtab = b"\0_printf\0_foo\0_hidden\0"
    cmd += lc(0x2, struct.pack("<IIII", symoff, 3, stroff, len(strtab)))

    xml = (
        b'<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict>'
        b"<key>com.apple.security.network.client</key><true/>"
        b"<key>com.apple.developer.team-identifier</key><string>ABCDE12345</string></dict></plist>"
    )
    ent_len = 8 + len(xml)
    sig = struct.pack(">IIIIIII", 0xFADE0CC0, 12 + 8 + ent_len, 1, 5, 20, 0xFADE7171, ent_len) + xml
    dataoff = (stroff + len(strtab) + 15) // 16 * 16
    cmd += lc(0x1D, struct.pack("<II", dataoff, len(sig)))

    ncmds = 9
    d = bytearray(
        struct.pack("<IIIIIII", 0xFEEDFACF, 0x01000007, 3, 2, ncmds, len(cmd), 0x00200085) + b"\0\0\0\0"
    )
    d += cmd
    d += b"\0" * (symoff - len(d))
    for name, typ, sect, value in [(1, 0x01, 0, 0), (9, 0x0F, 1, 0x1000), (14, 0x0E, 1, 0x1100)]:
        d += struct.pack("<IBBHQ", name, typ, sect, 0, value)  # nlist_64: 16 bytes
    d += strtab
    d += b"\0" * (dataoff - len(d))
    d += sig
    return bytes(d)


def _pe32plus() -> bytes:
    """Minimal PE32+ console executable: Rich header, imports and exports."""
    pe_off, rdata_rva = 0x58, 0x2000
    text_raw, rdata_raw = 0x200, 0x600

    a = bytearray(64)  # two import descriptors (20 bytes each) + export directory (40 bytes)

    def alloc(b: bytes) -> int:
        rva = rdata_rva + len(a)
        a.extend(b)
        return rva

    name_k32 = alloc(b"KERNEL32.dll\0")
    hn_exit = alloc(b"\0\0ExitProcess\0")
    ilt = alloc(struct.pack("<QQ", hn_exit, 0))
    iat = alloc(struct.pack("<QQ", hn_exit, 0))
    struct.pack_into("<III", a, 0, ilt, 0, 0)  # OriginalFirstThunk, TimeDateStamp, ForwarderChain
    struct.pack_into("<II", a, 12, name_k32, iat)  # Name, FirstThunk
    exp_dir = alloc(b"\0" * 40)
    exp_name = alloc(b"DEMO.DLL\0")
    exp_sym = alloc(b"DemoExport\0")
    exp_funcs = alloc(struct.pack("<I", 0x1000))
    exp_names = alloc(struct.pack("<I", exp_sym))
    exp_ords = alloc(struct.pack("<I", 0))
    o = exp_dir - rdata_rva
    struct.pack_into("<IIIIIII", a, o + 12, exp_name, 0, 1, 1, exp_funcs, exp_names, exp_ords)

    d = bytearray(0x200)
    d[0:2] = b"MZ"
    struct.pack_into("<I", d, 0x3C, pe_off)
    key = 0x1F3C5A7B
    dans = int.from_bytes(b"DanS", "little")
    rich = int.from_bytes(b"Rich", "little")
    for i, v in enumerate([dans ^ key, ((0x0104 << 16) | 0x7661) ^ key, 5 ^ key, rich, key]):
        struct.pack_into("<I", d, 0x40 + i * 4, v)

    d[pe_off : pe_off + 4] = b"PE\0\0"
    struct.pack_into("<HH", d, pe_off + 4, 0x8664, 3)
    struct.pack_into("<I", d, pe_off + 8, 0x65000000)
    struct.pack_into("<HH", d, pe_off + 20, 240, 0x0022)
    opt = pe_off + 24
    struct.pack_into("<H", d, opt, 0x20B)
    d[opt + 2], d[opt + 3] = 14, 30
    struct.pack_into("<I", d, opt + 4, 0x400)
    struct.pack_into("<I", d, opt + 8, 0xA00)
    struct.pack_into("<I", d, opt + 16, 0x1000)
    struct.pack_into("<I", d, opt + 20, 0x1000)
    struct.pack_into("<Q", d, opt + 24, 0x140000000)
    struct.pack_into("<I", d, opt + 32, 0x1000)
    struct.pack_into("<I", d, opt + 36, 0x200)
    d[opt + 40 : opt + 50] = bytes([6, 0, 0, 0, 0, 0, 6, 0, 0, 0])
    struct.pack_into("<I", d, opt + 56, 0x5000)
    struct.pack_into("<I", d, opt + 60, 0x200)
    struct.pack_into("<H", d, opt + 68, 3)
    struct.pack_into("<H", d, opt + 70, 0xC160)  # DYNAMIC_BASE | HIGH_ENTROPY_VA | NX_COMPAT | GUARD_CF
    struct.pack_into("<Q", d, opt + 72, 0x100000)
    struct.pack_into("<Q", d, opt + 80, 0x1000)
    struct.pack_into("<Q", d, opt + 88, 0x100000)
    struct.pack_into("<Q", d, opt + 96, 0x1000)
    struct.pack_into("<I", d, opt + 108, 16)
    dirs = [(0, 0)] * 16
    dirs[0], dirs[1] = (exp_dir, 40), (rdata_rva, 60)
    for i, (rva, size) in enumerate(dirs):
        struct.pack_into("<II", d, opt + 112 + i * 8, rva, size)
    for i, (name, va, vsize, rsize, raw, ch) in enumerate(
        [
            (b".text\0\0\0", 0x1000, 0x400, 0x400, text_raw, 0x60000020),
            (b".rdata\0\0", 0x2000, 0x800, 0x800, rdata_raw, 0x40000040),
            (b".pdata\0\0", 0x3000, 0x200, 0x200, 0xE00, 0x40000040),
        ]
    ):
        so = opt + 240 + i * 40
        d[so : so + 8] = name
        struct.pack_into("<I", d, so + 8, vsize)
        struct.pack_into("<I", d, so + 12, va)
        struct.pack_into("<I", d, so + 16, rsize)
        struct.pack_into("<I", d, so + 20, raw)
        struct.pack_into("<I", d, so + 36, ch)
    d += b"\0" * (0x1000 - len(d))
    d[rdata_raw : rdata_raw + len(a)] = a
    return bytes(d)


def _wasm() -> bytes:
    def uleb(v: int) -> bytes:
        out = bytearray()
        while True:
            b = v & 0x7F
            v >>= 7
            if v:
                b |= 0x80
            out.append(b)
            if not v:
                return bytes(out)

    def wstr(s: str) -> bytes:
        raw = s.encode()
        return uleb(len(raw)) + raw

    def section(sid: int, payload: bytes) -> bytes:
        return bytes([sid]) + uleb(len(payload)) + payload

    w = b"\0asm\x01\0\0\0"
    w += section(1, b"\x01\x60\x00\x00")
    imp = (
        uleb(2)
        + wstr("env")
        + wstr("memory")
        + b"\x02\x00"
        + uleb(1)
        + wstr("wasi_snapshot_preview1")
        + wstr("fd_write")
        + b"\x00"
        + uleb(0)
    )
    w += section(2, imp)
    w += section(3, b"\x01\x00")
    w += section(7, uleb(1) + wstr("run") + b"\x00" + uleb(1))
    w += section(0, wstr("name"))
    return w


def _zip(entries: list[tuple[str, bytes, int, bool]]) -> bytes:
    """Stored-only ZIP; `mode` is the Unix permission bits written into the external attributes."""
    out, central = bytearray(), bytearray()
    for name, data, mode, is_dir in entries:
        crc = zlib.crc32(data) & 0xFFFFFFFF
        local_off = len(out)
        nb = name.encode()
        out += struct.pack(
            "<IHHHHHIIIHH", 0x04034B50, 20, 0, 0, 0, 0x21, crc, len(data), len(data), len(nb), 0
        )
        out += nb + data
        attrs = (mode << 16) | (0x10 if is_dir else 0)
        central += struct.pack(
            "<IHHHHHHIIIHHHHHII",
            0x02014B50,
            0x031E,
            20,
            0,
            0,
            0,
            0x21,
            crc,
            len(data),
            len(data),
            len(nb),
            0,
            0,
            0,
            0,
            attrs,
            local_off,
        )
        central += nb
    cd_off = len(out)
    out += central
    out += struct.pack("<IHHHHIIH", 0x06054B50, 0, 0, len(entries), len(entries), len(central), cd_off, 0)
    return bytes(out)


ANDROID_MANIFEST = b"""<?xml version="1.0" encoding="utf-8"?>
<manifest xmlns:android="http://schemas.android.com/apk/res/android" package="com.example.app"
    android:versionCode="123" android:versionName="1.2.3">
  <uses-sdk android:minSdkVersion="21" android:targetSdkVersion="34" />
  <uses-permission android:name="android.permission.INTERNET" />
  <uses-permission android:name="android.permission.CAMERA" />
  <application android:debuggable="true" android:label="@string/app_name">
    <activity android:name="com.example.MainActivity" android:exported="false">
      <intent-filter>
        <action android:name="android.intent.action.VIEW" />
        <data android:scheme="myapp" android:host="open" />
      </intent-filter>
    </activity>
  </application>
</manifest>
"""


def _asar() -> bytes:
    pkg = b'{"name":"demo-app","version":"1.2.3","main":"main.js"}'
    main = (
        b'fetch("/api/v1/users").then(() => console.log("https://api.example.com/v2/items"));'
        b"//# sourceMappingURL=main.js.map"
    )
    secret = b'const AWS = "AKIAIOSFODNN7EXAMPLE";\n'
    data, offs = b"", []
    for part in (pkg, main, secret):
        offs.append(len(data))
        data += part
    header = json.dumps(
        {
            "files": {
                "package.json": {"size": len(pkg), "offset": "0"},
                "main.js": {"size": len(main), "offset": str(offs[1])},
                "node_modules": {"files": {"dep": {"size": len(secret), "offset": str(offs[2])}}},
            }
        }
    ).encode()
    header_size = (4 + len(header) + 3) // 4 * 4
    out = bytearray(struct.pack("<III", 4, header_size, len(header)) + header)
    out += b"\0" * (8 + header_size - len(out))
    out += data
    return bytes(out)


def _strings_blob() -> bytes:
    return (
        b"\x00\x01\x02\xff\xfe"
        + b"https://api.example.com/v1/users\x00\x00"
        + "C:\\Windows\\system32\\kernel32.dll".encode("utf-16-le")
        + b"\0\0"
        + b"user@example.com\x00"
        + b"\xde\xad\xbe\xef"
    )


HAR_JSON = json.dumps(
    {
        "log": {
            "version": "1.2",
            "entries": [
                {
                    "startedDateTime": "2026-12-19T10:00:00Z",
                    "request": {
                        "method": "GET",
                        "url": "https://api.example.com/v1/users/42?page=2",
                        "headers": [
                            {"name": "Authorization", "value": "Bearer abc"},
                            {"name": "Accept", "value": "*/*"},
                        ],
                    },
                    "response": {"status": 200, "content": {"mimeType": "application/json", "size": 512}},
                },
                {
                    "startedDateTime": "2026-12-19T10:00:01Z",
                    "request": {
                        "method": "POST",
                        "url": "https://api.example.com/v1/users",
                        "headers": [{"name": "Authorization", "value": "Bearer abc"}],
                        "postData": {"mimeType": "application/json", "text": "{}"},
                    },
                    "response": {"status": 201, "content": {"mimeType": "application/json", "size": 120}},
                },
                {
                    "startedDateTime": "2026-12-19T10:00:02Z",
                    "request": {"method": "GET", "url": "https://cdn.example.net/app.js", "headers": []},
                    "response": {"status": 200, "content": {"mimeType": "text/javascript", "size": 4096}},
                },
            ],
        }
    }
).encode()

OBJDUMP_STUB = """#!/bin/sh
# fake objdump for the bin-recon E2E
printf '%s\\n' "$@" > "$STUB_ARGV_FILE"
if [ "$1" = "--version" ]; then echo "GNU objdump (stub) 9.9"; exit 0; fi
if [ "$STUB_MODE" = "sleep" ]; then /bin/sleep 20; exit 0; fi
printf 'demo.elf:     file format elf64-x86-64\\n\\nDisassembly of section .text:\\n\\n'
i=0
while [ "$i" -lt 80 ]; do
  printf '  %04x:\\t48 89 e5           push   %%rbp\\n' $((4096 + i))
  i=$((i + 1))
done
"""


def _read_argv(path: Path) -> list[str]:
    return path.read_text(encoding="utf-8").splitlines()


def _insn_lines(text: str) -> list[str]:
    return [ln for ln in text.splitlines() if ":" in ln and ln.split(":", 1)[0].strip().isalnum()]


# ───────────────────────── checks ─────────────────────────


def run_e2e(ctx: E2EContext) -> None:
    ws = ctx.sandbox.workspace
    elf = ws / "demo.elf"
    elf.write_bytes(_elf64())
    macho = ws / "demo-macho"
    macho.write_bytes(_macho64())
    pe = ws / "demo.exe"
    pe.write_bytes(_pe32plus())
    wasm = ws / "demo.wasm"
    wasm.write_bytes(_wasm())
    blob = ws / "blob.bin"
    blob.write_bytes(_strings_blob())
    asar = ws / "app.asar"
    asar.write_bytes(_asar())
    har = ws / "capture.har"
    har.write_bytes(HAR_JSON)
    android_dir = ws / "android-project"
    android_dir.mkdir()
    (android_dir / "AndroidManifest.xml").write_bytes(ANDROID_MANIFEST)
    electron_dir = ws / "electron-app"
    (electron_dir / "resources").mkdir(parents=True)
    (electron_dir / "resources" / "app.asar").write_bytes(_asar())
    apk = ws / "demo.apk"
    apk.write_bytes(
        _zip(
            [
                ("AndroidManifest.xml", ANDROID_MANIFEST, 0o100644, False),
                ("classes.dex", b"dex\n035\0" + b"\0" * 64, 0o100644, False),
                ("docs/", b"", 0o040755, True),
                ("docs/readme.txt", b"hello from apk\n", 0o100644, False),
                ("lib/arm64-v8a/libdemo.so", b"\x7fELF" + b"\0" * 60, 0o100644, False),
                ("../evil.txt", b"pwned\n", 0o100644, False),
                ("link", b"docs/readme.txt", 0o120777, False),
            ]
        )
    )

    def check_tool_surface() -> str:
        with ctx.open_mcp() as client:
            init = client.initialize()
            assert init["serverInfo"]["name"] == "zhuye-bin-recon", init
            tools = {t["name"]: t for t in client.list_tools()}
            assert set(tools) == READ_ONLY_TOOLS | MUTATING_TOOLS, sorted(tools)
            for name in READ_ONLY_TOOLS:
                ann = tools[name]["annotations"]
                assert ann["readOnlyHint"] is True and ann["destructiveHint"] is False, (name, ann)
                assert tools[name]["inputSchema"].get("type") == "object", name
            for name in MUTATING_TOOLS:
                ann = tools[name]["annotations"]
                assert ann["readOnlyHint"] is False and ann["destructiveHint"] is False, (name, ann)
            missing = client.call_text("recon_identify", {"path": str(ws / "nope.bin")}, expect_error=True)
            assert "nope.bin" in missing, missing
            no_path = client.call_text("recon_identify", {}, expect_error=True)
            assert "path" in no_path, no_path
            unknown = client.call_text("recon_nope", {"path": str(elf)}, expect_error=True)
            assert "recon_nope" in unknown, unknown
            client.assert_unknown_method_rejected()
        return f"{len(tools)} tools (10 read-only, 2 mutating) + error paths"

    ctx.checks.run("tool_surface_and_errors", check_tool_surface)

    def check_identify_and_native() -> str:
        with ctx.open_mcp() as client:
            client.initialize()
            idn = client.call_json("recon_identify", {"path": str(elf)})
            assert idn["kind"] == "elf" and idn["label"], idn
            assert idn["size"] == elf.stat().st_size, idn["size"]
            assert idn["sha256"] == hashlib.sha256(elf.read_bytes()).hexdigest(), idn["sha256"]
            assert idn["entropy"]["overall"] > 0.0 and isinstance(idn["embedded"], list), idn

            nat = client.call_json("recon_native", {"path": str(elf)})
            assert nat["kind"] == "elf", nat["kind"]
            info = nat["info"]
            assert info["machine"] == "x86-64" and info["class"] == "64-bit", info
            assert info["needed"] == ["libc.so.6", "libm.so.6"], info["needed"]
            assert info["soname"] == "demo.so" and info["build_id"] == "1122334455667788", info
            assert info["hardening"]["pie"] is True and info["hardening"]["nx"] is True, info["hardening"]
            assert info["hardening"]["relro"] == "full" and info["hardening"]["stripped"] is False
            assert "rust" in info["language_hints"], info["language_hints"]

            need = client.call_json("recon_native", {"path": str(elf), "detail": "needed", "filter": "libm"})
            assert need["items"] == ["libm.so.6"] and need["total"] == 1 and need["next_offset"] is None, need
            exp = client.call_json("recon_native", {"path": str(elf), "detail": "exports", "limit": 1})
            assert [e["name"] for e in exp["items"]] == ["main"] and exp["returned"] == 1, exp
            bad_list = client.call_text("recon_native", {"path": str(elf), "detail": "nope"}, expect_error=True)
            assert "nope" in bad_list, bad_list

            m = client.call_json("recon_native", {"path": str(macho)})
            assert m["kind"] == "macho" and m["info"]["fat"] is False, m["kind"]
            arch = m["info"]["arches"][0]
            assert arch["arch"] == "x86_64" and arch["filetype"] == "execute", arch
            assert [d["name"] for d in arch["dylibs"]] == [
                "/usr/lib/libSystem.B.dylib",
                "/usr/lib/libz.1.dylib",
            ], arch["dylibs"]
            assert arch["min_os"] == "10.15.7" and arch["entry"] == "0x1000", arch
            assert arch["entitlements"]["com.apple.security.network.client"] is True, arch["entitlements"]
            assert arch["code_signature"] > 0 and "PIE" in arch["flags"], arch

            p = client.call_json("recon_native", {"path": str(pe)})
            assert p["kind"] == "pe", p["kind"]
            pinfo = p["info"]
            assert pinfo["machine"] == "x86-64" and pinfo["subsystem"] == "console", pinfo
            assert [(i["dll"], i["functions"]) for i in pinfo["imports"]] == [
                ("KERNEL32.dll", ["ExitProcess"])
            ], pinfo["imports"]
            assert pinfo["exports"] == ["DemoExport"] and pinfo["export_dll_name"] == "DEMO.DLL", pinfo
            assert pinfo["hardening"]["aslr"] is True and pinfo["hardening"]["dep_nx"] is True, pinfo["hardening"]
            assert any("MSVC" in h for h in pinfo["toolchain_hints"]), pinfo["toolchain_hints"]
            sec = client.call_json("recon_native", {"path": str(pe), "detail": "sections"})
            assert [s["name"] for s in sec["items"]] == [".text", ".rdata", ".pdata"], sec

            w = client.call_json("recon_native", {"path": str(wasm)})
            assert w["kind"] == "wasm" and w["info"]["version"] == "1.0.0", w
            assert w["info"]["exports"][0]["name"] == "run", w["info"]["exports"]
            assert "name" in w["info"]["custom_sections"], w["info"]["custom_sections"]

            # 原生可执行文件（ELF / Mach-O / PE）不是容器，也不是可解出的归档
            not_container = client.call_text("recon_container", {"path": str(elf)}, expect_error=True)
            assert "ZIP" in not_container, not_container
        return "ELF/Mach-O/PE/WASM parsed; detail paging + filter; sha256 matches hashlib"

    ctx.checks.run("identify_and_native", check_identify_and_native)

    def check_real_native_sample() -> str:
        sample = Path(sys.executable).resolve()
        expected = {"darwin": {"macho", "macho-fat"}, "linux": {"elf"}, "win32": {"pe"}}[sys.platform]
        with ctx.open_mcp() as client:
            client.initialize()
            # 门禁跑的是 debug 构建：未优化的 SHA-256 处理十几 MB 要好几秒，默认 20 秒读超时在
            # 高负载的 CI 机器上不够用
            idn = client.call_json("recon_identify", {"path": str(sample)}, timeout=120)
            assert idn["kind"] in expected, (idn["kind"], sys.platform)
            assert idn["sha256"] == hashlib.sha256(sample.read_bytes()).hexdigest(), "sha256 drift"
            assert "skipped" not in idn, idn
            nat = client.call_json("recon_native", {"path": str(sample)})
            assert nat["kind"] in expected, (nat["kind"], sys.platform)
            assert nat["info"], nat
        return f"real {idn['kind']} ({sample.name}, {idn['size']} bytes) hashed and parsed"

    ctx.checks.run("real_native_sample", check_real_native_sample)

    def check_strings() -> str:
        with ctx.open_mcp() as client:
            client.initialize()
            hits = client.call_json("recon_strings", {"path": str(blob), "grep": "example", "limit": 10})
            by_text = {h["text"]: h for h in hits["hits"]}
            assert hits["matched"] == 2 and hits["returned"] == 2, hits
            url = by_text["https://api.example.com/v1/users"]
            assert url["kind"] == "url" and url["enc"] == "ascii", url
            assert blob.read_bytes().index(b"https://api") == url["offset"], url
            assert by_text["user@example.com"]["kind"] == "email", by_text
            utf16 = client.call_json("recon_strings", {"path": str(blob), "enc": "utf16", "min_len": 8})
            kinds = {(h["kind"], h["enc"]) for h in utf16["hits"]}
            assert ("path", "utf16") in kinds, utf16["hits"]
            page = client.call_json("recon_strings", {"path": str(blob), "limit": 1})
            assert page["returned"] == 1 and page["next_offset"] == 1, page
            bad = client.call_text("recon_strings", {"path": str(blob), "grep": "(["}, expect_error=True)
            assert "grep" in bad, bad
        return "ascii/utf16 classification, grep filter, offset paging, invalid regex rejected"

    ctx.checks.run("strings_extraction", check_strings)

    def check_containers_and_manifests() -> str:
        with ctx.open_mcp() as client:
            client.initialize()
            idn = client.call_json("recon_identify", {"path": str(apk)})
            assert idn["kind"] == "apk" and idn["confidence"] == "内容特征", idn

            c = client.call_json("recon_container", {"path": str(apk)})
            assert c["kind"] == "apk" and c["entry_count"] == 7 and c["file_count"] == 6, c
            risks = {r["name"]: r["risk"] for r in c["risks"]}
            assert risks["../evil.txt"] == "路径穿越条目名", risks
            assert risks["link"] == "符号链接条目", risks
            assert c["native_abis"] == ["arm64-v8a"], c["native_abis"]
            assert any(d["name"] == "lib" for d in c["top_dirs"]), c["top_dirs"]
            filtered = client.call_json("recon_container", {"path": str(apk), "filter": "DEX"})
            assert filtered["total"] == 1 and filtered["entries"][0]["name"] == "classes.dex", filtered
            paged = client.call_json("recon_container", {"path": str(apk), "limit": 2, "offset": 2})
            assert paged["returned"] == 2 and paged["offset"] == 2 and paged["next_offset"] == 4, paged

            man = client.call_json("recon_manifest", {"path": str(apk)})
            assert man["kind"] == "android" and man["signed_v1"] is False, man
            am = man["manifest"]
            assert am["package"] == "com.example.app" and am["version_code"] == 123, am
            assert am["version_name"] == "1.2.3" and am["min_sdk"] == "21" and am["target_sdk"] == "34", am
            assert am["permissions"] == ["android.permission.INTERNET", "android.permission.CAMERA"], am
            assert am["application"]["debuggable"] is True, am["application"]
            activity = am["components"][0]
            assert activity["kind"] == "activity" and activity["exported"] is False, activity
            assert activity["intent_filters"][0]["data"] == [{"scheme": "myapp", "host": "open"}], activity

            dir_id = client.call_json("recon_identify", {"path": str(android_dir)})
            assert dir_id["is_dir"] is True and dir_id["kind"] == "android-dir", dir_id
            dir_man = client.call_json("recon_manifest", {"path": str(android_dir)})
            assert dir_man["manifest"]["package"] == "com.example.app", dir_man

            jar = ws / "lib.jar"
            jar.write_bytes(
                _zip(
                    [
                        ("META-INF/MANIFEST.MF", b"Manifest-Version: 1.0\r\nImplementation-Title: demo\r\n\r\nName: x\r\n", 0o100644, False),
                        ("demo/Main.class", b"\xca\xfe\xba\xbe\0\0", 0o100644, False),
                    ]
                )
            )
            assert client.call_json("recon_identify", {"path": str(jar)})["kind"] == "jar"
            jm = client.call_json("recon_manifest", {"path": str(jar)})
            assert jm["kind"] == "java" and jm["manifest"]["implementation_title"] == "demo", jm

            ac = client.call_json("recon_container", {"path": str(asar)})
            assert ac["kind"] == "electron-asar" and ac["entry_count"] == 3, ac
            entries = {e["name"]: e for e in ac["entries"]}
            assert entries["main.js"]["executable"] is True, "package.json main entry must be flagged executable"
            assert entries["package.json"]["executable"] is False and entries["node_modules/dep"]["size"] == 36
            assert ac["frameworks"] == [] and ac["risks"] == [], ac
        return "APK/JAR/ASAR listing, risks, paging, Android + Java manifests, dir classify"

    ctx.checks.run("containers_and_manifests", check_containers_and_manifests)

    def check_extract() -> str:
        dest = ws / "extracted"
        with ctx.open_mcp() as client:
            client.initialize()
            ex = client.call_json("recon_extract", {"path": str(apk), "entries": ["docs/*"], "dest": str(dest)})
            assert ex["written_count"] == 1 and ex["rejected_count"] == 0, ex
            assert (dest / "docs" / "readme.txt").read_bytes() == b"hello from apk\n", ex
            assert ex["total_bytes"] == len(b"hello from apk\n"), ex
            assert not (dest / "evil.txt").exists() and not (ws / "evil.txt").exists()

            bad = client.call_json(
                "recon_extract", {"path": str(apk), "entries": ["*evil*", "*link*"], "dest": str(dest)}
            )
            reasons = {r["name"]: r["reason"] for r in bad["rejected"]}
            assert bad["written_count"] == 0 and "路径穿越" in reasons["../evil.txt"], bad
            assert "符号链接" in reasons["link"], bad
            assert not (ws / "evil.txt").exists()

            outside = client.call_text(
                "recon_extract",
                {"path": str(apk), "entries": ["docs/*"], "dest": str(ctx.sandbox.home / "evil")},
                expect_error=True,
            )
            assert "工作区" in outside, outside
            no_entries = client.call_text("recon_extract", {"path": str(apk), "entries": []}, expect_error=True)
            assert "entries" in no_entries, no_entries

            default = client.call_json("recon_extract", {"path": str(asar), "entries": ["package.json"]})
            assert default["written_count"] == 1 and Path(default["dest"]).is_relative_to(ws), default
            assert (ws / ".zhuye" / "recon" / "extract").is_dir() and default["written"][0]["name"] == "package.json"
            assert Path(default["written"][0]["path"]).read_bytes() == b'{"name":"demo-app","version":"1.2.3","main":"main.js"}', default
        return "glob extract into workspace dest, traversal/symlink rejected, outside dest refused"

    ctx.checks.run("extract_with_guards", check_extract)

    def check_js_app_and_har() -> str:
        with ctx.open_mcp() as client:
            client.initialize()
            js = client.call_json("recon_js_app", {"path": str(asar)})
            assert js["kind"] == "electron-asar" and js["package"]["name"] == "demo-app", js["package"]
            assert js["package"]["version"] == "1.2.3", js["package"]
            endpoints = {e["endpoint"] for e in js["endpoints"]}
            # 完整 URL 保留 scheme 与主机；裸路径按 API 前缀识别
            assert "/api/v1/users" in endpoints and "https://api.example.com/v2/items" in endpoints, endpoints
            assert {e["in"] for e in js["endpoints"]} == {"main.js"}, js["endpoints"]
            assert "api.example.com" in js["hosts"], js["hosts"]
            assert js["source_maps"] == [
                {"bundle": "main.js", "source_map": "main.js.map", "shipped": False}
            ], js["source_maps"]
            assert js["secrets"][0]["mask"] == "AKI…MPLE" and js["secrets"][0]["in"] == "node_modules/dep", js["secrets"]
            assert "AKIAIOSFODNN7EXAMPLE" not in json.dumps(js, ensure_ascii=False), "secret leaked"

            dir_js = client.call_json("recon_js_app", {"path": str(electron_dir)})
            assert dir_js["kind"] == "electron-dir" and dir_js["package"]["name"] == "demo-app", dir_js
            assert client.call_json("recon_identify", {"path": str(electron_dir)})["kind"] == "electron-dir"

            har_report = client.call_json("recon_har", {"path": str(har)})
            assert har_report["entries"] == 3 and har_report["truncated"] is False, har_report
            assert har_report["hosts"][0] == {"host": "api.example.com", "count": 2}, har_report["hosts"]
            assert "GET /v1/users/{id}" in {e["endpoint"] for e in har_report["endpoints"]}, har_report
            assert har_report["auth"] == {"schemes": ["Bearer"], "credential_headers": []}, har_report["auth"]
            assert har_report["third_party_hosts"] == ["cdn.example.net"], har_report
            assert har_report["status_codes"] == {"200": 2, "201": 1} and har_report["has_post_bodies"] is True
            assert "page" in har_report["query_params"], har_report

            broken = ws / "broken.har"
            broken.write_bytes(b"{not json")
            err = client.call_text("recon_har", {"path": str(broken)}, expect_error=True)
            assert "JSON" in err, err
        return "ASAR/Electron dir endpoints, source maps, masked secrets, HAR API surface"

    ctx.checks.run("js_app_and_har", check_js_app_and_har)

    def check_ledger() -> str:
        ledger = ws / ".zhuye" / "recon" / "ledger.jsonl"
        with ctx.open_mcp() as client:
            client.initialize()
            rec = client.call_json(
                "recon_note_add",
                {"artifact": str(elf), "title": "What loads libdemo?", "kind": "unknown", "tags": ["elf"]},
            )
            assert rec["id"].startswith("n-") and rec["status"] == "open" and rec["created_at"], rec
            assert ledger.is_file() and len(ledger.read_text(encoding="utf-8").splitlines()) == 1
            updated = client.call_json(
                "recon_note_add",
                {"artifact": str(elf), "title": "What loads libdemo?", "id": rec["id"], "status": "resolved"},
            )
            assert updated["id"] == rec["id"] and updated["status"] == "resolved", updated
            lines = ledger.read_text(encoding="utf-8").splitlines()
            assert len(lines) == 2, "ledger must be append-only"
            client.call_json(
                "recon_note_add",
                {"artifact": str(apk), "title": "Debuggable build", "kind": "finding", "text": "android:debuggable=true"},
            )
            listed = client.call_json("recon_note_list", {"artifact": str(elf)})
            assert [n["id"] for n in listed] == [rec["id"]] and listed[0]["status"] == "resolved", listed
            open_only = client.call_json("recon_note_list", {"status": "open"})
            assert [n["kind"] for n in open_only] == ["finding"], open_only
            findings = client.call_json("recon_note_list", {"kind": "finding"})
            assert findings[0]["tags"] == [] and findings[0]["artifact"] == str(apk), findings
            bad = client.call_text("recon_note_add", {"artifact": "a", "title": "t", "kind": "bogus"}, expect_error=True)
            assert "kind" in bad, bad
            unknown_id = client.call_text(
                "recon_note_add", {"artifact": "a", "title": "t", "id": "n-000000000000"}, expect_error=True
            )
            assert "n-000000000000" in unknown_id, unknown_id
        return "append-only JSONL ledger: add, revise by id, filter by artifact/kind/status"

    ctx.checks.run("evidence_ledger", check_ledger)

    def check_bridge_gates() -> str:
        with ctx.open_mcp() as client:
            client.initialize()
            providers = client.call_json("recon_providers")
            names = [p["name"] for p in providers]
            assert names == ["radare2", "rizin", "llvm-objdump", "objdump", "gdb"], names
            assert all(p["enabled"] is False and isinstance(p["found"], bool) for p in providers), providers
            assert all((p["exe"] is None) == (not p["found"]) for p in providers), providers
            gated = client.call_text("recon_disasm", {"path": str(elf), "target": "main"}, expect_error=True)
            assert "allow_external_tools" in gated, gated

        empty_path = ws / "empty-path"
        empty_path.mkdir()
        with ctx.open_mcp(
            config_overrides={"allow_external_tools": True},
            extra_env={"PATH": str(empty_path)},
        ) as client:
            client.initialize()
            enabled = client.call_json("recon_providers")
            assert all(p["enabled"] is True and p["found"] is False for p in enabled), enabled
            no_tool = client.call_text("recon_disasm", {"path": str(elf), "target": "main"}, expect_error=True)
            assert "未找到可用的反汇编工具" in no_tool, no_tool
            # 目标先校验：即便没有任何工具，也不接受可能被当作选项 / 命令分隔符的输入
            injected = client.call_text(
                "recon_disasm", {"path": str(elf), "target": "a; rm -rf /"}, expect_error=True
            )
            assert "无效" in injected, injected
            missing_target = client.call_text("recon_disasm", {"path": str(elf)}, expect_error=True)
            assert "target" in missing_target, missing_target
        return "bridge off by default; enabled without tools reports not found; target validated first"

    ctx.checks.run("bridge_gates", check_bridge_gates)

    def check_bridge_stub() -> str:
        stub = ctx.sandbox.write_stub("objdump", OBJDUMP_STUB)
        argv_file = ws / "stub-argv.txt"
        env = {"PATH": str(stub.parent), "STUB_ARGV_FILE": str(argv_file), "STUB_MODE": ""}
        with ctx.open_mcp(config_overrides={"allow_external_tools": True}, extra_env=env) as client:
            client.initialize()
            objdump = next(p for p in client.call_json("recon_providers") if p["name"] == "objdump")
            if os.name == "nt":
                # Windows 只认 .exe：PATH 上的 .cmd 垫片不会被当作反汇编工具执行（不经 shell）
                assert objdump["found"] is False, objdump
                refused = client.call_text(
                    "recon_disasm", {"path": str(elf), "target": "main", "count": 5}, expect_error=True
                )
                assert "未找到可用的反汇编工具" in refused, refused
                assert not argv_file.exists(), ".cmd stub must not be executed"
                return "windows: .cmd shim on PATH is ignored (no shell execution)"

            assert objdump["found"] is True and objdump["exe"] == str(stub), objdump
            assert objdump["version"] == "GNU objdump (stub) 9.9", objdump
            out = client.call_json("recon_disasm", {"path": str(elf), "target": "main", "count": 5})
            text = out["tool_output"]
            assert "file format elf64-x86-64" in text, text
            assert len(_insn_lines(text)) == 5, text
            assert _read_argv(argv_file) == ["-d", "--disassemble=main", str(elf)], argv_file.read_text()

            client.call_json(
                "recon_disasm", {"path": str(elf), "target": "0x401000", "count": 3, "max_bytes": 4096}
            )
            assert _read_argv(argv_file) == [
                "-d",
                "--start-address=0x401000",
                "--stop-address=0x402000",
                str(elf),
            ], argv_file.read_text()

            # 空白 / 元字符目标即便已开启桥接也不会到达工具
            argv_file.unlink()
            rejected = client.call_text(
                "recon_disasm", {"path": str(elf), "target": "$(id)"}, expect_error=True
            )
            assert "无效" in rejected and not argv_file.exists(), rejected

        sleep_env = {**env, "STUB_MODE": "sleep"}
        with ctx.open_mcp(
            config_overrides={"allow_external_tools": True, "external_timeout_secs": 1},
            extra_env=sleep_env,
        ) as client:
            client.initialize()
            started = time.monotonic()
            timed_out = client.call_text("recon_disasm", {"path": str(elf), "target": "main"}, expect_error=True)
            elapsed = time.monotonic() - started
            assert "超时" in timed_out, timed_out
            # 孙进程 `sleep 20` 仍持有管道：超时必须立刻返回，而不是等它退出
            assert elapsed < 10, elapsed
        return "fixed argv (symbol + address window), count-limited output, injection rejected, timeout kill"

    ctx.checks.run("bridge_stub_invocation", check_bridge_stub)


if __name__ == "__main__":
    raise SystemExit(run_plugin_e2e_main("bin-recon", run_e2e, tier="offline"))
