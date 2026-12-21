//! 应用包层：ZIP 族细分（APK / IPA / JAR / Electron）、容器清单、统一清单与 JS / Electron 应用分析。
//!
//! 条目名与目录内容一律按不可信输入处理：遍历深度、条目数与单文件体积均有上限，任何位置都不 panic。

use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Value, json};

use crate::config::ReconConfig;
use crate::container::{asar, axml, plist, zip_dir};
use crate::identify::{Kind, kind_label};
use crate::native::{macho, pe};
use crate::reader::Reader;

/// 判型结果。
pub type Identified = crate::identify::Identified;

const ANDROID_ABIS: &[&str] = &[
    "arm64-v8a",
    "armeabi-v7a",
    "armeabi",
    "x86",
    "x86_64",
    "riscv64",
    "mips",
    "mips64",
];
const MAX_NOTABLE: usize = 40;
const MAX_TOP_DIRS: usize = 10;
const MAX_WALK_DEPTH: usize = 8;
const MAX_SCAN_FILES: usize = 2000;
const MAX_BUNDLE_BYTES: u64 = 8 << 20;
const MAX_MANIFEST_BYTES: u64 = 4 << 20;
const MAX_ENDPOINTS: usize = 100;

static URL_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"https?://[A-Za-z0-9.-]+(?::\d+)?(?:/[A-Za-z0-9._~!$&()*+,;=:@%/-]*)?").unwrap()
});
static API_PATH_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"["'`](/(?:api|apis|v\d+|graphql|auth|login|logout|oauth2?|token|rest|ws|rpc|admin|users?|items?|files?|upload|search)(?:/[A-Za-z0-9._~:@{}$+-]*)*)["'`]"#,
    )
    .unwrap()
});
static SOURCE_MAP_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"//[#@]\s*sourceMappingURL=(\S+)").unwrap());
static NUM_SEGMENT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\d+$").unwrap());
static SECRET_RES: LazyLock<Vec<(&'static str, Regex)>> = LazyLock::new(|| {
    vec![
        ("aws_access_key_id", Regex::new(r"AKIA[0-9A-Z]{16}").unwrap()),
        ("github_token", Regex::new(r"\bgh[pousr]_[A-Za-z0-9]{20,}").unwrap()),
        ("gitlab_token", Regex::new(r"\bglpat-[A-Za-z0-9_-]{16,}").unwrap()),
        ("slack_token", Regex::new(r"\bxox[baprs]-[A-Za-z0-9-]{10,}").unwrap()),
        ("google_api_key", Regex::new(r"\bAIza[0-9A-Za-z_-]{35}").unwrap()),
        ("openai_style_key", Regex::new(r"\bsk-[A-Za-z0-9_-]{20,}").unwrap()),
        ("jwt", Regex::new(r"eyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}").unwrap()),
        ("private_key", Regex::new(r"-----BEGIN [A-Z ]*PRIVATE KEY-----").unwrap()),
        (
            "generic_secret",
            Regex::new(r#"(?i)\b(?:api[_-]?key|secret[_-]?key|client[_-]?secret|access[_-]?token|auth[_-]?token|password)\b\s*[:=]\s*["'][A-Za-z0-9/+_-]{16,}["']"#
            )
            .unwrap(),
        ),
    ]
});

fn identified(kind: Kind) -> Identified {
    Identified {
        kind,
        label: kind_label(kind).to_string(),
        confidence: "目录特征",
    }
}

/// 递归收集目录下的文件（跳过隐藏项与 `node_modules`），返回 `(相对路径, 大小)`。
fn walk_files(
    root: &Path,
    rel: &str,
    depth: usize,
    out: &mut Vec<(String, u64)>,
    max: usize,
) -> Result<(), String> {
    let rd = match std::fs::read_dir(root) {
        Ok(rd) => rd,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(format!("无法读取目录 {}: {e}", root.display())),
    };
    let mut children: Vec<_> = rd.filter_map(Result::ok).collect();
    children.sort_by_key(|e| e.file_name());
    for entry in children {
        if out.len() >= max {
            break;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
        let child_rel = if rel.is_empty() {
            name.clone()
        } else {
            format!("{rel}/{name}")
        };
        if is_dir {
            if name != "node_modules" && depth < MAX_WALK_DEPTH {
                walk_files(&path, &child_rel, depth + 1, out, max)?;
            }
        } else {
            let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
            out.push((child_rel, size));
        }
    }
    Ok(())
}

/// 识别目录型应用包（.app、解包后的 Electron / Android / .NET 目录）。
pub fn classify_dir(dir: &Path) -> Result<Identified, String> {
    let meta =
        std::fs::metadata(dir).map_err(|e| format!("无法访问目录 {}: {e}", dir.display()))?;
    if !meta.is_dir() {
        return Err(format!("{} 不是目录", dir.display()));
    }
    let has = |rel: &str| dir.join(rel).is_file();
    if has("Contents/Info.plist") {
        return Ok(identified(Kind::AppBundle));
    }
    if has("resources/app.asar") || has("resources/app/package.json") {
        return Ok(identified(Kind::ElectronDir));
    }
    if has("AndroidManifest.xml") {
        return Ok(identified(Kind::AndroidDir));
    }
    let dotnet = std::fs::read_dir(dir)
        .map(|rd| {
            rd.filter_map(Result::ok).any(|e| {
                e.path().extension().is_some_and(|x| x == "json")
                    && e.file_name().to_string_lossy().ends_with(".deps.json")
            })
        })
        .unwrap_or(false);
    Ok(if dotnet {
        identified(Kind::DotnetApp)
    } else {
        identified(Kind::Dir)
    })
}

/// 读取中央目录前若干特征条目，把 ZIP 细分为 APK / IPA / JAR 等。
pub fn refine_zip_family(r: &Reader, cfg: &ReconConfig) -> Result<Option<Kind>, String> {
    let dir = zip_dir::read_dir(r, cfg.max_entries)?;
    let names: Vec<&str> = dir.entries.iter().map(|e| e.name.as_str()).collect();
    if names.contains(&"AndroidManifest.xml") {
        return Ok(Some(Kind::Apk));
    }
    if names
        .iter()
        .any(|n| n.contains(".app/") && n.ends_with("Info.plist"))
    {
        return Ok(Some(Kind::Ipa));
    }
    if names.contains(&"META-INF/MANIFEST.MF") && names.iter().any(|n| n.ends_with(".class")) {
        return Ok(Some(Kind::Jar));
    }
    Ok(None)
}

/// 按条目名识别已知框架 / 运行时指纹。
fn detect_frameworks(names: &[String]) -> Vec<&'static str> {
    let any = |p: &dyn Fn(&str) -> bool| names.iter().any(|n| p(n));
    let hits: Vec<(&'static str, bool)> = vec![
        (
            "Electron",
            any(&|n| n.ends_with(".asar") || n == "resources/app/package.json"),
        ),
        (
            "Flutter",
            any(&|n| n.contains("libflutter") || n.contains("Flutter.framework")),
        ),
        (
            "React Native",
            any(&|n| {
                n.ends_with("index.android.bundle")
                    || n.ends_with("main.jsbundle")
                    || n.contains("libreactnative")
            }),
        ),
        (
            "Unity",
            any(&|n| {
                n.contains("libunity.so")
                    || n.contains("/Data/Managed/")
                    || n.contains("UnityPlayer")
            }),
        ),
        (
            "Java (JVM)",
            any(&|n| n.ends_with(".class") || n == "META-INF/MANIFEST.MF"),
        ),
        (
            ".NET / Xamarin",
            any(&|n| {
                n.starts_with("assemblies/")
                    || n.contains("libmonodroid")
                    || n.contains("libxamarin")
                    || n.ends_with(".dll")
            }),
        ),
        (
            "PyInstaller",
            any(&|n| n.contains("pyi-") || n == "base_library.zip" || n.ends_with(".pyz")),
        ),
        (
            "Qt",
            any(&|n| {
                n.contains("libQt5")
                    || n.contains("libQt6")
                    || n.ends_with("Qt5Core.dll")
                    || n.ends_with("Qt6Core.dll")
            }),
        ),
        (
            "Chromium / CEF",
            any(&|n| {
                n.contains("libcef")
                    || n == "chrome_elf.dll"
                    || n == "cef.pak"
                    || n.contains("Chromium Embedded Framework")
            }),
        ),
        (
            "Capacitor",
            any(&|n| n.contains("capacitor.config") || n.ends_with("capacitor.plugins.plist")),
        ),
    ];
    hits.into_iter()
        .filter(|(_, hit)| *hit)
        .map(|(name, _)| name)
        .collect()
}

/// `lib/<abi>/...` 形式的原生库架构。
fn native_abis(names: &[String]) -> Vec<String> {
    let mut abis: Vec<String> = Vec::new();
    for n in names {
        if let Some(rest) = n.strip_prefix("lib/")
            && let Some(abi) = rest.split('/').next()
            && ANDROID_ABIS.contains(&abi)
            && !abis.iter().any(|a| a == abi)
        {
            abis.push(abi.to_string());
        }
    }
    abis.sort();
    abis
}

/// 值得优先查看的条目：清单、字节码、原生库、签名、source map 等。
fn notable(names: &[String]) -> Vec<String> {
    let interesting = |n: &&String| {
        let n = n.as_str();
        n == "AndroidManifest.xml"
            || n.starts_with("classes") && n.ends_with(".dex")
            || n.ends_with("Info.plist")
            || n == "META-INF/MANIFEST.MF"
            || n.ends_with(".asar")
            || n.ends_with(".wasm")
            || n.ends_with(".js.map")
            || n == "package.json"
            || n.ends_with("embedded.mobileprovision")
            || n.starts_with("META-INF/")
                && (n.ends_with(".RSA")
                    || n.ends_with(".DSA")
                    || n.ends_with(".EC")
                    || n.ends_with(".SF"))
    };
    names
        .iter()
        .filter(interesting)
        .take(MAX_NOTABLE)
        .cloned()
        .collect()
}

/// 一级目录及其条目数（按数量降序）。
fn top_dirs(names: &[String]) -> Vec<Value> {
    let mut counts: Vec<(String, usize)> = Vec::new();
    for n in names {
        let Some(top) = n.split('/').next().filter(|_| n.contains('/')) else {
            continue;
        };
        match counts.iter_mut().find(|(d, _)| d == top) {
            Some((_, c)) => *c += 1,
            None => counts.push((top.to_string(), 1)),
        }
    }
    counts.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    counts
        .into_iter()
        .take(MAX_TOP_DIRS)
        .map(|(name, count)| json!({ "name": name, "count": count }))
        .collect()
}

/// 分页：返回 `(返回条数, 下一页偏移或 null)`。
fn paginate(total: usize, offset: u64, limit: u64) -> (u64, Value) {
    let start = (offset.min(total as u64)) as usize;
    let end = start.saturating_add(limit as usize).min(total);
    (
        end as u64 - start as u64,
        if end < total { json!(end) } else { Value::Null },
    )
}

/// ZIP / ASAR 容器清单报告。
pub fn container_report(
    r: &Reader,
    kind: Kind,
    cfg: &ReconConfig,
    filter: Option<&str>,
    offset: u64,
    limit: u64,
) -> Result<Value, String> {
    let (kind_name, entries, risks, zip64, warnings) = match kind {
        Kind::Asar => {
            let a = asar::parse(r, cfg.max_entries)?;
            let entries: Vec<Value> = a
                .entries
                .iter()
                .map(|e| json!({ "name": e.path, "size": e.size, "is_dir": false, "executable": e.executable, "unpacked": e.unpacked }))
                .collect();
            ("electron-asar", entries, Vec::new(), false, Vec::new())
        }
        Kind::Zip | Kind::Apk | Kind::Ipa | Kind::Jar => {
            let dir = zip_dir::read_dir(r, cfg.max_entries)?;
            let family = if kind == Kind::Zip {
                refine_zip_family(r, cfg)?.unwrap_or(Kind::Zip)
            } else {
                kind
            };
            let kind_name = match family {
                Kind::Apk => "apk",
                Kind::Ipa => "ipa",
                Kind::Jar => "jar",
                _ => "zip",
            };
            let entries: Vec<Value> = dir
                .entries
                .iter()
                .map(|e| {
                    json!({
                        "name": e.name,
                        "size": e.uncomp_size,
                        "compressed": e.comp_size,
                        "method": e.method,
                        "is_dir": e.is_dir,
                        "encrypted": e.encrypted,
                        "symlink": e.is_symlink,
                        "mtime": e.mtime,
                    })
                })
                .collect();
            (
                kind_name,
                entries,
                zip_dir::entry_risks(&dir.entries),
                dir.zip64,
                dir.warnings,
            )
        }
        other => return Err(format!("{} 不是 ZIP 族或 ASAR 容器", kind_label(other))),
    };
    let names: Vec<String> = entries
        .iter()
        .filter_map(|e| e["name"].as_str().map(str::to_string))
        .collect();
    let files: Vec<&Value> = entries.iter().filter(|e| e["is_dir"] != true).collect();
    let total_uncompressed: u64 = files.iter().filter_map(|e| e["size"].as_u64()).sum();
    let total_compressed: u64 = files
        .iter()
        .map(|e| {
            e["compressed"]
                .as_u64()
                .or_else(|| e["size"].as_u64())
                .unwrap_or(0)
        })
        .sum();
    let ratio = if total_compressed == 0 {
        1.0
    } else {
        (total_uncompressed as f64 / total_compressed as f64 * 10.0).round() / 10.0
    };
    let needle = filter.map(str::to_lowercase);
    let matched: Vec<&Value> = entries
        .iter()
        .filter(|e| {
            needle.as_ref().is_none_or(|f| {
                e["name"]
                    .as_str()
                    .is_some_and(|n| n.to_lowercase().contains(f))
            })
        })
        .collect();
    let (returned, next_offset) = paginate(matched.len(), offset, limit);
    let start = offset.min(matched.len() as u64) as usize;
    Ok(json!({
        "kind": kind_name,
        "entry_count": entries.len(),
        "file_count": files.len(),
        "total_uncompressed": total_uncompressed,
        "total_compressed": total_compressed,
        "compression_ratio": ratio,
        "zip64": zip64,
        "frameworks": detect_frameworks(&names),
        "native_abis": native_abis(&names),
        "notable": notable(&names),
        "top_dirs": top_dirs(&names),
        "risks": risks,
        "warnings": warnings,
        "total": matched.len(),
        "offset": offset,
        "returned": returned,
        "next_offset": next_offset,
        "entries": &matched[start..start + returned as usize],
    }))
}

/// 目录型应用包（如解包后的 Electron 目录）的清单报告。
pub fn dir_report(
    dir: &Path,
    cfg: &ReconConfig,
    filter: Option<&str>,
    offset: u64,
    limit: u64,
) -> Result<Value, String> {
    let id = classify_dir(dir)?;
    let kind = match id.kind {
        Kind::AppBundle => "app-bundle",
        Kind::ElectronDir => "electron-dir",
        Kind::AndroidDir => "android-dir",
        Kind::DotnetApp => "dotnet-dir",
        _ => "dir",
    };
    let mut files: Vec<(String, u64)> = Vec::new();
    walk_files(dir, "", 0, &mut files, cfg.max_entries)?;
    let entries: Vec<Value> = files
        .iter()
        .map(|(n, s)| json!({ "name": n, "size": s, "is_dir": false }))
        .collect();
    let names: Vec<String> = files.iter().map(|(n, _)| n.clone()).collect();
    let total_bytes: u64 = files.iter().map(|(_, s)| *s).sum();
    let needle = filter.map(str::to_lowercase);
    let matched: Vec<&Value> = entries
        .iter()
        .filter(|e| {
            needle.as_ref().is_none_or(|f| {
                e["name"]
                    .as_str()
                    .is_some_and(|n| n.to_lowercase().contains(f))
            })
        })
        .collect();
    let (returned, next_offset) = paginate(matched.len(), offset, limit);
    let start = offset.min(matched.len() as u64) as usize;
    Ok(json!({
        "kind": kind,
        "entry_count": entries.len(),
        "total_bytes": total_bytes,
        "frameworks": detect_frameworks(&names),
        "native_abis": native_abis(&names),
        "notable": notable(&names),
        "top_dirs": top_dirs(&names),
        "risks": [],
        "total": matched.len(),
        "offset": offset,
        "returned": returned,
        "next_offset": next_offset,
        "entries": &matched[start..start + returned as usize],
    }))
}

/// 解析文本或二进制形式的 AndroidManifest。
fn android_manifest_value(bytes: &[u8]) -> Result<Value, String> {
    let events = if bytes
        .strip_prefix(&[0xEF, 0xBB, 0xBF][..])
        .unwrap_or(bytes)
        .starts_with(b"<")
    {
        axml::parse_text_xml(bytes)?
    } else {
        axml::parse_binary_xml(bytes)?
    };
    Ok(axml::android_manifest(&events))
}

/// 解析 JAR 的 `MANIFEST.MF`：主段落在前，键名转小写下划线。
fn manifest_mf(bytes: &[u8]) -> Value {
    let text = String::from_utf8_lossy(bytes);
    let mut map = serde_json::Map::new();
    let mut physical: Vec<String> = Vec::new();
    for line in text.lines() {
        match line.strip_prefix(' ') {
            // 续行：折行处本身不带换行，直接接回上一行
            Some(cont) => {
                if let Some(last) = physical.last_mut() {
                    last.push_str(cont);
                }
            }
            None => physical.push(line.to_string()),
        }
    }
    let mut section = 0usize;
    for line in &physical {
        if line.trim().is_empty() {
            section += 1;
            continue;
        }
        if section > 0 {
            continue;
        }
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim().to_ascii_lowercase().replace('-', "_");
            map.insert(key, json!(v.trim()));
        }
    }
    map.insert("section_count".into(), json!(section));
    Value::Object(map)
}

/// 在 ZIP 里找到首个满足条件的条目并解出（不超过 `cap` 字节）。
fn zip_read(
    r: &Reader,
    dir: &zip_dir::ZipDir,
    pred: impl Fn(&str) -> bool,
    cap: u64,
) -> Result<Option<Vec<u8>>, String> {
    match dir.entries.iter().find(|e| pred(&e.name)) {
        Some(e) => zip_dir::read_entry(r, e, cap).map(Some),
        None => Ok(None),
    }
}

/// 统一应用清单：Android / Apple / .NET / Java / Electron / Mach-O。
pub fn manifest_report(
    r: &Reader,
    _path: &Path,
    kind: Kind,
    cfg: &ReconConfig,
) -> Result<Value, String> {
    let kind = if kind == Kind::Zip {
        refine_zip_family(r, cfg)?.unwrap_or(Kind::Zip)
    } else {
        kind
    };
    match kind {
        Kind::Apk => {
            let dir = zip_dir::read_dir(r, cfg.max_entries)?;
            let Some(bytes) =
                zip_read(r, &dir, |n| n == "AndroidManifest.xml", MAX_MANIFEST_BYTES)?
            else {
                return Err("APK 内未找到 AndroidManifest.xml".into());
            };
            let names: Vec<String> = dir.entries.iter().map(|e| e.name.clone()).collect();
            let signed = names.iter().any(|n| {
                n.starts_with("META-INF/")
                    && [".RSA", ".DSA", ".EC", ".SF"]
                        .iter()
                        .any(|x| n.ends_with(x))
            });
            Ok(
                json!({ "kind": "android", "manifest": android_manifest_value(&bytes)?, "native_abis": native_abis(&names), "signed_v1": signed }),
            )
        }
        Kind::Ipa => {
            let dir = zip_dir::read_dir(r, cfg.max_entries)?;
            let Some(bytes) = zip_read(
                r,
                &dir,
                |n| n.contains(".app/") && n.ends_with("Info.plist"),
                MAX_MANIFEST_BYTES,
            )?
            else {
                return Err("IPA 内未找到 Info.plist".into());
            };
            let embedded = dir
                .entries
                .iter()
                .filter(|e| e.name.ends_with("embedded.mobileprovision"))
                .count();
            Ok(
                json!({ "kind": "apple", "manifest": plist::apple_info(&plist::parse_plist(&bytes)?), "embedded_profiles": embedded }),
            )
        }
        Kind::Jar => {
            let dir = zip_dir::read_dir(r, cfg.max_entries)?;
            let Some(bytes) =
                zip_read(r, &dir, |n| n == "META-INF/MANIFEST.MF", MAX_MANIFEST_BYTES)?
            else {
                return Err("JAR 内未找到 META-INF/MANIFEST.MF".into());
            };
            Ok(json!({ "kind": "java", "manifest": manifest_mf(&bytes) }))
        }
        Kind::Pe => {
            let info = pe::parse(r)?;
            let brief = json!({ "machine": info.machine, "is_dll": info.is_dll, "subsystem": info.subsystem, "signed": info.signed });
            match info.dotnet {
                Some(dn) => Ok(json!({ "kind": "dotnet", "manifest": dn, "pe": brief })),
                None => Ok(
                    json!({ "kind": "pe", "manifest": info.version_info, "toolchain_hints": info.toolchain_hints, "pe": brief }),
                ),
            }
        }
        Kind::Macho | Kind::MachoFat => {
            let report = macho::parse(r)?;
            let m = report.arches.first().ok_or("Mach-O 不含任何架构切片")?;
            Ok(json!({
                "kind": "macho",
                "manifest": {
                    "arch": m.arch,
                    "filetype": m.filetype,
                    "uuid": m.uuid,
                    "platform": m.platform,
                    "min_os": m.min_os,
                    "sdk": m.sdk,
                    "entry": m.entry,
                    "dylibs": m.dylibs.iter().map(|d| d.name.clone()).collect::<Vec<_>>(),
                    "entitlements": m.entitlements,
                    "code_signature": m.code_signature,
                    "encrypted": m.encrypted,
                    "flags": m.flags,
                },
                "arch_count": report.arches.len(),
            }))
        }
        Kind::Asar => {
            let a = asar::parse(r, cfg.max_entries)?;
            let Some(e) = a.entries.iter().find(|e| e.path == "package.json") else {
                return Err("ASAR 内未找到 package.json".into());
            };
            let pkg: Value =
                serde_json::from_slice(&asar::read_entry(r, &a, e, MAX_MANIFEST_BYTES)?)
                    .map_err(|e| format!("package.json 不是合法 JSON: {e}"))?;
            Ok(json!({ "kind": "electron", "manifest": package_summary(&pkg) }))
        }
        Kind::Elf => Err("ELF 没有应用清单；请改用 recon_native 读取段 / 节 / 动态依赖".into()),
        other => Err(format!("{} 没有可解析的应用清单", kind_label(other))),
    }
}

/// 目录型应用包的统一清单（.app、解包后的 Android / .NET 目录）。
pub fn manifest_report_dir(dir: &Path, cfg: &ReconConfig) -> Result<Value, String> {
    let id = classify_dir(dir)?;
    let read = |rel: &str| {
        std::fs::read(dir.join(rel))
            .map_err(|e| format!("无法读取 {}: {e}", dir.join(rel).display()))
    };
    match id.kind {
        Kind::AppBundle => {
            let bytes = read("Contents/Info.plist")?;
            let executable = plist::parse_plist(&bytes).ok().and_then(|p| {
                p.get("CFBundleExecutable")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            });
            let present = executable
                .as_ref()
                .is_some_and(|x| dir.join("Contents/MacOS").join(x).is_file());
            Ok(
                json!({ "kind": "apple", "manifest": plist::apple_info(&plist::parse_plist(&bytes)?), "executable_present": present }),
            )
        }
        Kind::AndroidDir => {
            let bytes = read("AndroidManifest.xml")?;
            Ok(json!({ "kind": "android", "manifest": android_manifest_value(&bytes)? }))
        }
        Kind::ElectronDir => {
            let pkg = js_app_report(dir, cfg)?;
            Ok(json!({ "kind": "electron", "manifest": pkg["package"] }))
        }
        Kind::DotnetApp => {
            let mut files: Vec<(String, u64)> = Vec::new();
            walk_files(dir, "", 0, &mut files, cfg.max_entries)?;
            let Some((name, _)) = files
                .iter()
                .find(|(n, _)| n.ends_with(".dll"))
                .or_else(|| files.iter().find(|(n, _)| n.ends_with(".exe")))
            else {
                return Err(".NET 目录内未找到 .dll / .exe".into());
            };
            let r = Reader::open(&dir.join(name))?;
            let info = pe::parse(&r)?;
            match info.dotnet {
                Some(dn) => Ok(json!({ "kind": "dotnet", "manifest": dn, "assembly_file": name })),
                None => Err(format!("{name} 不含 .NET 元数据")),
            }
        }
        other => Err(format!("{} 没有可解析的应用清单", kind_label(other))),
    }
}

/// `package.json` 摘要。
fn package_summary(v: &Value) -> Value {
    let deps = v
        .get("dependencies")
        .and_then(Value::as_object)
        .map(|o| o.len());
    let dev = v
        .get("devDependencies")
        .and_then(Value::as_object)
        .map(|o| o.len());
    let electron = v
        .pointer("/devDependencies/electron")
        .or_else(|| v.pointer("/dependencies/electron"))
        .and_then(Value::as_str);
    let scripts: Vec<&str> = v
        .get("scripts")
        .and_then(Value::as_object)
        .map(|o| o.keys().take(30).map(String::as_str).collect())
        .unwrap_or_default();
    json!({
        "name": v.get("name"),
        "version": v.get("version"),
        "main": v.get("main"),
        "description": v.get("description").and_then(Value::as_str).map(|s| s.chars().take(200).collect::<String>()),
        "license": v.get("license"),
        "dependencies": deps,
        "dev_dependencies": dev,
        "electron": electron,
        "scripts": scripts,
    })
}

/// JS 应用来源：ASAR 归档或目录。
enum Source {
    Asar { r: Reader<'static>, a: asar::Asar },
    Dir(PathBuf),
}

impl Source {
    fn read(&self, name: &str) -> Result<Vec<u8>, String> {
        match self {
            Source::Asar { r, a } => {
                let e = a
                    .entries
                    .iter()
                    .find(|e| e.path == name)
                    .ok_or_else(|| format!("ASAR 内无 {name}"))?;
                asar::read_entry(r, a, e, MAX_BUNDLE_BYTES)
            }
            Source::Dir(root) => std::fs::read(root.join(name))
                .map_err(|e| format!("无法读取 {}: {e}", root.join(name).display())),
        }
    }

    fn exists(&self, name: &str) -> bool {
        match self {
            Source::Asar { a, .. } => a.entries.iter().any(|e| e.path == name),
            Source::Dir(root) => root.join(name).is_file(),
        }
    }

    /// 体积受限的全部文本类文件（含 `node_modules`），用于疑似密钥扫描。
    fn scan_names(&self) -> Vec<(String, bool)> {
        let mut files: Vec<(String, u64)> = Vec::new();
        match self {
            Source::Asar { a, .. } => files.extend(
                a.entries
                    .iter()
                    .filter(|e| !e.unpacked)
                    .map(|e| (e.path.clone(), e.size)),
            ),
            Source::Dir(root) => {
                let _ = walk_files(root, "", 0, &mut files, 20_000);
            }
        }
        files
            .into_iter()
            .filter(|(n, s)| *s <= MAX_BUNDLE_BYTES && !is_binary_asset(n))
            .take(MAX_SCAN_FILES)
            .map(|(n, _)| (n.clone(), is_bundle(&n) && !n.starts_with("node_modules/")))
            .collect()
    }
}

/// 入口脚本 / 打包产物：只看 JS 源码本身，不含类型声明。
fn is_bundle(name: &str) -> bool {
    [".js", ".mjs", ".cjs"].iter().any(|x| name.ends_with(x)) && !name.ends_with(".d.ts")
}

/// 明显的二进制资源不参与文本扫描。
fn is_binary_asset(name: &str) -> bool {
    [
        ".png", ".jpg", ".jpeg", ".gif", ".ico", ".icns", ".webp", ".woff", ".woff2", ".ttf",
        ".otf", ".wasm", ".node", ".dll", ".exe", ".so", ".dylib", ".pdf", ".zip", ".asar", ".bin",
        ".class", ".jar",
    ]
    .iter()
    .any(|x| name.to_ascii_lowercase().ends_with(x))
}

/// 端点路径归一：去掉查询串，纯数字段替换为 `{id}`。
fn normalize_path(path: &str) -> String {
    path.split('?')
        .next()
        .unwrap_or("")
        .split('/')
        .map(|s| if NUM_SEGMENT.is_match(s) { "{id}" } else { s })
        .collect::<Vec<_>>()
        .join("/")
}

fn mask(secret: &str) -> String {
    if secret.len() <= 8 {
        return "***".to_string();
    }
    format!("{}…{}", &secret[..3], &secret[secret.len() - 4..])
}

/// JS / Electron 应用分析：package.json、bundle、source map、端点与疑似密钥。
pub fn js_app_report(path: &Path, cfg: &ReconConfig) -> Result<Value, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("无法访问 {}: {e}", path.display()))?;
    let (kind, src) = if meta.is_dir() {
        // 打包后的 Electron 目录：package.json 在 resources/app.asar 或 resources/app/ 里
        if path.join("package.json").is_file() {
            ("js-app-dir", Source::Dir(path.to_path_buf()))
        } else if path.join("resources/app.asar").is_file() {
            let r = Reader::open(&path.join("resources/app.asar"))?;
            let a = asar::parse(&r, cfg.max_entries)?;
            ("electron-dir", Source::Asar { r, a })
        } else if path.join("resources/app/package.json").is_file() {
            ("electron-dir", Source::Dir(path.join("resources/app")))
        } else {
            return Err(format!("{} 下未找到 package.json", path.display()));
        }
    } else {
        let r = Reader::open(path)?;
        let a = asar::parse(&r, cfg.max_entries)?;
        ("electron-asar", Source::Asar { r, a })
    };
    let pkg: Value = serde_json::from_slice(&src.read("package.json")?)
        .map_err(|e| format!("package.json 不是合法 JSON: {e}"))?;
    let (mut endpoints, mut hosts, mut maps, mut secrets) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::<Value>::new());
    let (mut node_integration, mut context_isolation, mut web_security, mut sandbox) =
        (None, None, None, None);
    let flag = |text: &str, key: &str| -> Option<bool> {
        Regex::new(&format!(r"{key}\s*:\s*(true|false)"))
            .ok()?
            .captures(text)
            .map(|c| &c[1] == "true")
    };
    let scan = src.scan_names();
    for (name, is_entry) in &scan {
        let Ok(bytes) = src.read(name) else {
            continue;
        };
        let text = String::from_utf8_lossy(&bytes);
        if *is_entry {
            for m in URL_RE.find_iter(&text) {
                let url = m.as_str();
                let endpoint = normalize_path(url);
                let host = url.split('/').nth(2).unwrap_or("").to_string();
                if !host.is_empty() && !hosts.contains(&host) && hosts.len() < MAX_ENDPOINTS {
                    hosts.push(host);
                }
                push_endpoint(&mut endpoints, endpoint, name);
            }
            for cap in API_PATH_RE.captures_iter(&text) {
                let endpoint = normalize_path(&cap[1]);
                // 排除以静态资源扩展名结尾的路径
                if [".js", ".css", ".png", ".jpg", ".svg", ".json", ".wasm"]
                    .iter()
                    .any(|x| endpoint.ends_with(x))
                {
                    continue;
                }
                push_endpoint(&mut endpoints, endpoint, name);
            }
            for cap in SOURCE_MAP_RE.captures_iter(&text) {
                let target = cap[1].trim_end_matches('"').trim_end_matches('\'');
                // data: 内联 source map 不随包提供
                let resolved = if target.starts_with("data:") {
                    String::new()
                } else {
                    join_rel(&name, target)
                };
                maps.push(json!({
                "bundle": name,
                "source_map": if target.starts_with("data:") { "data: (inline)" } else { &resolved },
                "shipped": !resolved.is_empty() && src.exists(&resolved),
            }));
                if maps.len() >= 50 {
                    break;
                }
            }
        }
        if secrets.len() < 50 {
            for (kind_name, re) in SECRET_RES.iter() {
                for m in re.find_iter(&text).take(10) {
                    let masked = mask(m.as_str());
                    if !secrets
                        .iter()
                        .any(|s| s["mask"] == masked && s["in"] == *name)
                    {
                        secrets.push(json!({ "kind": kind_name, "mask": masked, "in": name }));
                    }
                }
            }
        }
        node_integration = node_integration.or_else(|| flag(&text, "nodeIntegration"));
        context_isolation = context_isolation.or_else(|| flag(&text, "contextIsolation"));
        web_security = web_security.or_else(|| flag(&text, "webSecurity"));
        sandbox = sandbox.or_else(|| flag(&text, "sandbox"));
    }
    endpoints.sort_by(|a, b| a["endpoint"].as_str().cmp(&b["endpoint"].as_str()));
    let electron_security = if [node_integration, context_isolation, web_security, sandbox]
        .iter()
        .any(Option::is_some)
    {
        json!({
            "node_integration": node_integration,
            "context_isolation": context_isolation,
            "web_security_disabled": web_security.map(|v| !v),
            "sandbox": sandbox,
        })
    } else {
        Value::Null
    };
    Ok(json!({
        "kind": kind,
        "package": package_summary(&pkg),
        "bundle_count": scan.iter().filter(|(_, e)| *e).count(),
        "scanned_files": scan.len(),
        "endpoints": endpoints,
        "hosts": hosts,
        "source_maps": maps,
        "secrets": secrets,
        "electron_security": electron_security,
    }))
}

fn push_endpoint(out: &mut Vec<Value>, endpoint: String, file: &str) {
    if endpoint.is_empty()
        || endpoint == "/"
        || out.iter().any(|e| e["endpoint"] == endpoint)
        || out.len() >= MAX_ENDPOINTS
    {
        return;
    }
    out.push(json!({ "endpoint": endpoint, "in": file }));
}

/// 相对 source map 引用解析到归档内路径（`a/b.js` + `c.map` → `a/c.map`；`../c.map` 逐级回退）。
fn join_rel(bundle: &str, target: &str) -> String {
    let mut parts: Vec<&str> = bundle.split('/').collect();
    parts.pop();
    for seg in target.split('/') {
        match seg {
            "." | "" => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    parts.join("/")
}
