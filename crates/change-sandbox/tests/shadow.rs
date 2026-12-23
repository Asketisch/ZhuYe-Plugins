use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tempfile::TempDir;
use zhuye_change_sandbox::HOOK_BUDGET;
use zhuye_change_sandbox::config::ShadowConfig;
use zhuye_change_sandbox::diff::{Op, line_ops, split_lines};
use zhuye_change_sandbox::store::MAX_DIR_FILES;
use zhuye_change_sandbox::{
    dispatch_tool_at, evaluate_pre_tool_hook, evaluate_pre_tool_hook_with_deadline, tools_json,
};
use zhuye_patch_apply::config::PatchConfig;
use zhuye_patch_apply::patcher::execute_patch;
use zhuye_plugin_mcp::run_fail_open;

fn new_ws() -> TempDir {
    tempfile::tempdir().unwrap()
}

fn put(ws: &TempDir, rel: &str, body: impl AsRef<[u8]>) -> PathBuf {
    let p = ws.path().join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(&p, body).unwrap();
    p
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap()
}

fn event(tool: &str, path: Option<&Path>, ws: &Path, session: &str) -> String {
    json!({
        "kind": "pre_tool_use",
        "tool": tool,
        "args": { "path": path.map(|p| p.to_string_lossy().into_owned()) },
        "workspace": ws,
        "ctx": { "workspace": ws, "session_id": session }
    })
    .to_string()
}

/// 模拟宿主触发 PreToolUse 钩子；钩子必须永远放行。
fn fire(ws: &TempDir, cfg: &ShadowConfig, tool: &str, path: Option<&Path>, session: &str) -> Value {
    let out = evaluate_pre_tool_hook(&event(tool, path, ws.path(), session), cfg);
    assert_eq!(out["decision"], "allow", "hook must never block: {out}");
    out
}

/// 以充裕的时间预算触发钩子。验证「文件数上限」这类路径时不该受机器快慢影响：
/// 用默认的 3 秒预算去留影几百个文件，在高负载的 CI 机器上会先撞上时间预算，测的就不再是想测的东西。
fn fire_generously(
    ws: &TempDir,
    cfg: &ShadowConfig,
    tool: &str,
    path: Option<&Path>,
    session: &str,
) -> Value {
    let out = evaluate_pre_tool_hook_with_deadline(
        &event(tool, path, ws.path(), session),
        cfg,
        Instant::now() + Duration::from_secs(600),
    );
    assert_eq!(out["decision"], "allow", "hook must never block: {out}");
    out
}

fn text(v: &Value) -> String {
    v["content"][0]["text"].as_str().unwrap().to_string()
}

fn parse(v: &Value) -> Value {
    serde_json::from_str(&text(v)).unwrap()
}

fn call(ws: &TempDir, name: &str, args: Value) -> Value {
    let v = dispatch_tool_at(name, &args, &ShadowConfig::default(), ws.path());
    assert_ne!(v["isError"], true, "{name} => {}", text(&v));
    parse(&v)
}

fn call_cfg(ws: &TempDir, cfg: &ShadowConfig, name: &str, args: Value) -> Value {
    let v = dispatch_tool_at(name, &args, cfg, ws.path());
    assert_ne!(v["isError"], true, "{name} => {}", text(&v));
    parse(&v)
}

fn fails(ws: &TempDir, name: &str, args: Value) -> String {
    let v = dispatch_tool_at(name, &args, &ShadowConfig::default(), ws.path());
    assert_eq!(
        v["isError"],
        true,
        "{name} unexpectedly succeeded: {}",
        text(&v)
    );
    text(&v)
}

fn files_of(list: &Value) -> BTreeMap<String, Value> {
    list["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| (f["path"].as_str().unwrap().to_string(), f.clone()))
        .collect()
}

fn sha256(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(bytes);
    let digest: &[u8] = &h.finalize();
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

fn git(dir: &Path, args: &[&str]) -> (bool, String) {
    let mut argv: Vec<String> = vec!["-C".to_string(), dir.to_string_lossy().into_owned()];
    argv.extend(args.iter().map(|s| (*s).to_string()));
    let out = Command::new("git")
        .args(&argv)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .expect("git must be available for these tests");
    (
        out.status.success(),
        format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ),
    )
}

fn init_repo(dir: &Path, files: &[(&str, &str)]) {
    for (rel, body) in files {
        std::fs::create_dir_all(dir.join(rel).parent().unwrap()).unwrap();
        std::fs::write(dir.join(rel), body).unwrap();
    }
    assert!(git(dir, &["init", "-q"]).0);
    git(dir, &["config", "user.name", "ZhuYe Test"]);
    git(dir, &["config", "user.email", "test@zhuye.local"]);
    git(dir, &["config", "commit.gpgsign", "false"]);
    assert!(git(dir, &["add", "-A"]).0);
    assert!(
        git(dir, &["commit", "-q", "-m", "init"]).0,
        "{}",
        git(dir, &["commit", "-q", "-m", "init"]).1
    );
}

/// 构造一次典型变更：`a.txt` 被改两轮、`new.txt` 新建、`b.txt` 被删。返回三个文件路径。
fn stage_changes(ws: &TempDir, cfg: &ShadowConfig, session: &str) -> (PathBuf, PathBuf, PathBuf) {
    let a = put(ws, "src/a.txt", "one\ntwo\nthree\n");
    fire(ws, cfg, "write", Some(&a), session);
    std::fs::write(&a, "ONE\ntwo\nthree\n").unwrap();
    fire(ws, cfg, "edit", Some(&a), session);
    std::fs::write(&a, "ONE\ntwo\nTHREE\n").unwrap();
    let new = ws.path().join("src/new.txt");
    fire(ws, cfg, "write", Some(&new), session);
    std::fs::write(&new, "hello\n").unwrap();
    let b = put(ws, "src/b.txt", "bye\n");
    fire(ws, cfg, "delete", Some(&b), session);
    std::fs::remove_file(&b).unwrap();
    (a, new, b)
}

#[test]
fn tool_catalog_has_eight_prefixed_tools() {
    let tools = tools_json()["tools"].as_array().unwrap().clone();
    let mut names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    names.sort_unstable();
    assert_eq!(
        names,
        [
            "shadow_abandon",
            "shadow_commit",
            "shadow_diff",
            "shadow_export",
            "shadow_list",
            "shadow_snapshot",
            "shadow_status",
            "shadow_undo",
        ]
    );
    let mut destructive: Vec<&str> = tools
        .iter()
        .filter(|t| t["annotations"]["destructiveHint"] == true)
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    destructive.sort_unstable();
    assert_eq!(destructive, ["shadow_abandon", "shadow_undo"]);
    let mut readonly: Vec<&str> = tools
        .iter()
        .filter(|t| t["annotations"]["readOnlyHint"] == true)
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    readonly.sort_unstable();
    assert_eq!(readonly, ["shadow_diff", "shadow_list", "shadow_status"]);
}

#[test]
fn hook_always_allows_and_snapshots_the_original_before_the_change() {
    let ws = new_ws();
    let cfg = ShadowConfig::default();
    let a = put(&ws, "src/a.txt", "one\ntwo\nthree\n");
    fire(&ws, &cfg, "write", Some(&a), "sess-a");
    assert_eq!(
        read(&a),
        "one\ntwo\nthree\n",
        "the hook itself must not touch the file"
    );
    let objects = ws.path().join(".zhuye/shadow/c-001/objects");
    let stored: Vec<String> = std::fs::read_dir(&objects)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        stored,
        vec![sha256(b"one\ntwo\nthree\n")],
        "objects are content-addressed"
    );
    assert_eq!(
        std::fs::read(objects.join(&stored[0])).unwrap(),
        b"one\ntwo\nthree\n"
    );
    assert!(
        ws.path()
            .join(".zhuye/shadow/c-001/timeline.jsonl")
            .is_file()
    );

    std::fs::write(&a, "ONE\ntwo\nthree\n").unwrap();
    // 同一变更集里的后续编辑不再重复留影，但会计数
    fire(&ws, &cfg, "edit", Some(&a), "sess-a");
    std::fs::write(&a, "ONE\ntwo\nTHREE\n").unwrap();
    assert_eq!(std::fs::read_dir(&objects).unwrap().count(), 1);

    let new = ws.path().join("src/new.txt");
    fire(&ws, &cfg, "write", Some(&new), "sess-a");
    std::fs::write(&new, "hello\n").unwrap();
    let b = put(&ws, "src/b.txt", "bye\n");
    fire(&ws, &cfg, "delete", Some(&b), "sess-a");
    std::fs::remove_file(&b).unwrap();

    let st = call(&ws, "shadow_status", json!({}));
    assert_eq!(st["change_set"], "c-001");
    assert_eq!(st["status"], "active");
    assert_eq!(
        st["files"],
        json!({ "modified": 1, "created": 1, "deleted": 1 }),
        "{st}"
    );
    assert_eq!(st["edits"], 4, "{st}");
    assert_eq!(st["unshadowed"], 0, "{st}");
    assert!(
        st["bytes"].as_u64().unwrap() >= 14 && st["objects"] == 2,
        "{st}"
    );

    let files = files_of(&call(&ws, "shadow_list", json!({})));
    assert_eq!(files.len(), 3);
    let a_entry = &files["src/a.txt"];
    assert_eq!(
        (
            a_entry["status"].as_str().unwrap(),
            a_entry["edits"].as_u64().unwrap(),
            a_entry["undo"].as_str().unwrap()
        ),
        ("modified", 2, "restore")
    );
    assert_eq!(a_entry["restorable"], true);
    assert_eq!(a_entry["sha256"], sha256(b"one\ntwo\nthree\n"));
    assert_eq!(
        (
            files["src/new.txt"]["status"].as_str().unwrap(),
            files["src/new.txt"]["undo"].as_str().unwrap()
        ),
        ("created", "delete")
    );
    assert_eq!(files["src/b.txt"]["status"], "deleted");
    assert!(
        files["src/a.txt"]["first_at"]
            .as_str()
            .is_some_and(|t| !t.is_empty())
    );
    let deleted = call(&ws, "shadow_list", json!({ "kind": "deleted" }));
    assert_eq!(deleted["total"], 1);
    assert_eq!(deleted["files"][0]["path"], "src/b.txt");

    // 非写工具、缺路径、缺工作区、非法输入：一律放行且不记录
    for raw in [
        event("bash", Some(&a), ws.path(), "sess-a"),
        event("Read", Some(&a), ws.path(), "sess-a"),
        event("write", None, ws.path(), "sess-a"),
        json!({ "tool": "write", "args": { "path": a } }).to_string(),
        "definitely not json".to_string(),
    ] {
        assert_eq!(
            evaluate_pre_tool_hook(&raw, &cfg)["decision"],
            "allow",
            "{raw}"
        );
    }
    assert_eq!(call(&ws, "shadow_status", json!({}))["edits"], 4);

    // 工作区外与被排除的目录静默放行
    let outside = tempfile::tempdir().unwrap();
    let out_file = std::fs::canonicalize(outside.path())
        .unwrap()
        .join("out.txt");
    std::fs::write(&out_file, "x\n").unwrap();
    fire(&ws, &cfg, "write", Some(&out_file), "sess-a");
    fire(
        &ws,
        &cfg,
        "write",
        Some(&put(&ws, "node_modules/dep/index.js", "x\n")),
        "sess-a",
    );
    assert_eq!(call(&ws, "shadow_status", json!({}))["edits"], 4);
    assert!(
        !outside.path().join(".zhuye").exists(),
        "the hook never writes next to the target"
    );

    // 关闭 workspace_only 后，工作区外的文件也会被留影（可以还原，但不进补丁）
    let relaxed = ShadowConfig {
        workspace_only: false,
        ..ShadowConfig::default()
    };
    let out_file2 = std::fs::canonicalize(outside.path())
        .unwrap()
        .join("out2.txt");
    std::fs::write(&out_file2, "y\n").unwrap();
    fire(&ws, &relaxed, "write", Some(&out_file2), "sess-a");
    let outside_entry = files_of(&call_cfg(&ws, &relaxed, "shadow_list", json!({})))
        .into_values()
        .find(|f| f["path"].as_str().is_some_and(|p| p.ends_with("out2.txt")))
        .expect("outside file tracked when workspace_only is off");
    assert_eq!(outside_entry["outside"], true);
    let export = call_cfg(&ws, &relaxed, "shadow_export", json!({}));
    assert_eq!(export["outside"].as_array().unwrap().len(), 1, "{export}");
}

#[test]
fn undo_restores_originals_and_removes_created_files() {
    let ws = new_ws();
    let cfg = ShadowConfig::default();
    let (a, new, b) = stage_changes(&ws, &cfg, "sess-a");

    let single = call(&ws, "shadow_undo", json!({ "path": "src/a.txt" }));
    assert_eq!(
        (single["restored"].as_u64(), single["deleted"].as_u64()),
        (Some(1), Some(0)),
        "{single}"
    );
    assert_eq!(read(&a), "one\ntwo\nthree\n");

    let all = call(&ws, "shadow_undo", json!({ "all": true }));
    assert_eq!(
        (all["restored"].as_u64(), all["deleted"].as_u64()),
        (Some(1), Some(1)),
        "{all}"
    );
    assert!(!new.exists(), "created files are removed by undo");
    assert_eq!(read(&b), "bye\n", "deleted files are brought back");
    let st = call(&ws, "shadow_status", json!({}));
    assert_eq!(
        st["files"],
        json!({ "modified": 0, "created": 0, "deleted": 0 }),
        "{st}"
    );

    let again = call(&ws, "shadow_undo", json!({ "all": true }));
    assert_eq!(
        (again["restored"].as_u64(), again["deleted"].as_u64()),
        (Some(0), Some(0))
    );
    assert!(
        fails(&ws, "shadow_undo", json!({ "path": "src/never.txt" })).contains("src/never.txt")
    );

    // 还原之后再改，仍然对着同一份原文跟踪
    fire(&ws, &cfg, "edit", Some(&a), "sess-a");
    std::fs::write(&a, "changed again\n").unwrap();
    let st = call(&ws, "shadow_status", json!({}));
    assert_eq!(st["files"]["modified"], 1, "{st}");
    // 相对路径与绝对路径都指向同一个条目
    let abs = call(&ws, "shadow_diff", json!({ "path": a }));
    assert_eq!(abs["added"], 1, "{abs}");
}

#[test]
fn diff_and_export_round_trip_through_patch_apply() {
    let ws = new_ws();
    let cfg = ShadowConfig::default();
    let pristine = tempfile::tempdir().unwrap();
    for (rel, body) in [
        ("a.txt", "one\ntwo\nthree\n"),
        ("sub/b.txt", "alpha\nbeta\ngamma\ndelta\n"),
        ("gone.txt", "obsolete\n"),
    ] {
        put(&ws, rel, body);
        put(&pristine, rel, body);
    }
    fire(&ws, &cfg, "write", Some(&ws.path().join("a.txt")), "s");
    std::fs::write(ws.path().join("a.txt"), "one\nTWO\nthree\nfour\n").unwrap();
    fire(&ws, &cfg, "edit", Some(&ws.path().join("sub/b.txt")), "s");
    std::fs::write(ws.path().join("sub/b.txt"), "alpha\nbeta\ngamma\nDELTA\n").unwrap();
    fire(&ws, &cfg, "write", Some(&ws.path().join("new.txt")), "s");
    std::fs::write(ws.path().join("new.txt"), "fresh\n").unwrap();
    fire(&ws, &cfg, "delete", Some(&ws.path().join("gone.txt")), "s");
    std::fs::remove_file(ws.path().join("gone.txt")).unwrap();

    let d = call(&ws, "shadow_diff", json!({ "path": "a.txt" }));
    assert_eq!(
        (d["added"].as_u64(), d["removed"].as_u64()),
        (Some(2), Some(1)),
        "{d}"
    );
    assert_eq!(d["truncated"], false, "{d}");
    let diff = d["diff"].as_str().unwrap();
    assert!(diff.contains("@@ -1,3 +1,4 @@"), "{diff}");
    assert!(
        diff.contains("-two") && diff.contains("+TWO") && diff.contains("+four"),
        "{diff}"
    );
    assert!(
        diff.contains("+++ b/a.txt") && diff.contains("--- a/a.txt"),
        "{diff}"
    );

    let created = call(&ws, "shadow_diff", json!({ "path": "new.txt" }));
    assert!(
        created["diff"].as_str().unwrap().contains("--- /dev/null"),
        "{created}"
    );
    let removed = call(&ws, "shadow_diff", json!({ "path": "gone.txt" }));
    assert!(
        removed["diff"].as_str().unwrap().contains("+++ /dev/null"),
        "{removed}"
    );
    // 已删除的文件当前内容为空：与原文相比全部是删除
    assert_eq!(removed["removed"].as_u64(), Some(1));
    // 紧上下文
    let tight = call(&ws, "shadow_diff", json!({ "path": "a.txt", "context": 0 }));
    assert!(
        tight["diff"].as_str().unwrap().contains("@@ -2 +2 @@"),
        "{tight}"
    );

    let exported = call(&ws, "shadow_export", json!({}));
    let patch = exported["patch"].as_str().unwrap();
    assert_eq!(exported["files"], 4, "{exported}");
    // 新建 / 删除文件带 git 的 mode 行：git apply 才会把 /dev/null 当成空文件而不是字面路径
    assert!(
        patch.contains(
            "diff --git a/new.txt b/new.txt\nnew file mode 100644\n--- /dev/null\n+++ b/new.txt\n"
        ),
        "{patch}"
    );
    assert!(
        patch.contains("diff --git a/gone.txt b/gone.txt\ndeleted file mode 100644\n--- a/gone.txt\n+++ /dev/null\n"),
        "{patch}"
    );
    let parsed = zhuye_patch_apply::patcher::parse_unified_diff(patch).unwrap();
    assert_eq!(parsed.len(), 4);

    // 把补丁应用到一份原始副本上，应得到与当前工作区完全一致的结果
    let patch_cfg = PatchConfig {
        allow_write: true,
        allow_delete: true,
        create_backup: false,
        fuzz_lines: 50,
    };
    execute_patch(pristine.path(), patch, &patch_cfg, false).unwrap();
    assert_eq!(
        read(&pristine.path().join("a.txt")),
        "one\nTWO\nthree\nfour\n"
    );
    assert_eq!(
        read(&pristine.path().join("sub/b.txt")),
        "alpha\nbeta\ngamma\nDELTA\n"
    );
    assert_eq!(read(&pristine.path().join("new.txt")), "fresh\n");
    assert!(!pristine.path().join("gone.txt").exists());
    // 反向核对：把补丁应用的副本当成基线再导出，应当没有差异
    for rel in ["a.txt", "sub/b.txt", "new.txt"] {
        assert_eq!(
            std::fs::read(pristine.path().join(rel)).unwrap(),
            std::fs::read(ws.path().join(rel)).unwrap(),
            "{rel}"
        );
    }

    let subset = call(&ws, "shadow_export", json!({ "paths": ["a.txt"] }));
    assert_eq!(subset["files"], 1);
    let to_file = call(
        &ws,
        "shadow_export",
        json!({ "output_path": "out/changes.patch" }),
    );
    assert_eq!(to_file["files"], 4);
    assert_eq!(read(&ws.path().join("out/changes.patch")), patch);
    assert!(
        fails(
            &ws,
            "shadow_export",
            json!({ "output_path": "../escape.patch" })
        )
        .contains("工作区")
    );
}

#[test]
fn binary_files_are_restored_byte_for_byte_but_left_out_of_patches() {
    let ws = new_ws();
    let cfg = ShadowConfig::default();
    let bytes: Vec<u8> = (0..=255u8).cycle().take(4096).collect();
    let bin = put(&ws, "assets/blob.bin", &bytes);
    fire(&ws, &cfg, "write", Some(&bin), "s");
    std::fs::write(&bin, b"replaced").unwrap();
    let exported = call(&ws, "shadow_export", json!({}));
    assert_eq!(exported["files"], 0, "{exported}");
    assert_eq!(
        exported["binary"].as_array().unwrap().len(),
        1,
        "{exported}"
    );
    assert!(fails(&ws, "shadow_diff", json!({ "path": "assets/blob.bin" })).contains("二进制"));
    call(&ws, "shadow_undo", json!({ "path": "assets/blob.bin" }));
    assert_eq!(std::fs::read(&bin).unwrap(), bytes);
}

#[test]
fn caps_and_retention_are_enforced() {
    let ws = new_ws();
    let cfg = ShadowConfig {
        max_shadow_mb: 1,
        max_store_mb: 1,
        keep_change_sets: 2,
        ..ShadowConfig::default()
    };
    let big = put(&ws, "big.bin", "x".repeat(1_500_000));
    fire(&ws, &cfg, "write", Some(&big), "s1");
    let entry = &files_of(&call_cfg(&ws, &cfg, "shadow_list", json!({})))["big.bin"];
    assert_eq!(entry["restorable"], false, "{entry}");
    assert!(
        entry["skipped"]
            .as_str()
            .is_some_and(|s| s.contains("max_shadow_mb")),
        "{entry}"
    );
    assert_eq!(
        call_cfg(&ws, &cfg, "shadow_status", json!({}))["unshadowed"],
        1
    );

    // 存储上限：第一份 600 KiB 放得下，第二份放不下
    let first = put(&ws, "f1.bin", "a".repeat(600_000));
    fire(&ws, &cfg, "write", Some(&first), "s1");
    let second = put(&ws, "f2.bin", "b".repeat(600_000));
    fire(&ws, &cfg, "write", Some(&second), "s1");
    let files = files_of(&call_cfg(&ws, &cfg, "shadow_list", json!({})));
    assert_eq!(files["f1.bin"]["restorable"], true, "{}", files["f1.bin"]);
    assert_eq!(files["f2.bin"]["restorable"], false, "{}", files["f2.bin"]);
    assert!(
        files["f2.bin"]["skipped"]
            .as_str()
            .is_some_and(|s| s.contains("max_store_mb")),
        "{}",
        files["f2.bin"]
    );
    assert!(
        call_cfg(&ws, &cfg, "shadow_undo", json!({ "all": true }))["skipped"]
            .as_array()
            .unwrap()
            .len()
            >= 2
    );

    // 保留数量：三个会话三个变更集，只留最近两个
    fire(&ws, &cfg, "write", Some(&put(&ws, "s2.txt", "x\n")), "s2");
    fire(&ws, &cfg, "write", Some(&put(&ws, "s3.txt", "x\n")), "s3");
    assert_eq!(
        call_cfg(&ws, &cfg, "shadow_status", json!({}))["change_set"],
        "c-003"
    );
    assert!(
        !ws.path().join(".zhuye/shadow/c-001").exists(),
        "oldest change set is pruned"
    );
    let err = dispatch_tool_at(
        "shadow_status",
        &json!({ "change_set": "c-001" }),
        &cfg,
        ws.path(),
    );
    assert_eq!(err["isError"], true, "{}", text(&err));
}

#[test]
fn sessions_have_their_own_change_sets() {
    let ws = new_ws();
    let cfg = ShadowConfig::default();
    let a = put(&ws, "a.txt", "a\n");
    fire(&ws, &cfg, "write", Some(&a), "s1");
    let b = put(&ws, "b.txt", "b\n");
    fire(&ws, &cfg, "write", Some(&b), "s2");

    // 未指定时取最近活跃的变更集
    assert_eq!(call(&ws, "shadow_status", json!({}))["change_set"], "c-002");
    let first = call(&ws, "shadow_status", json!({ "change_set": "c-001" }));
    assert_eq!(first["files"]["modified"], 1);
    assert_eq!(
        first["session"], "s1",
        "session ids are recorded verbatim on the change set"
    );
    assert!(
        fails(&ws, "shadow_status", json!({ "change_set": "../c-001" })).contains("change_set")
    );
    assert!(fails(&ws, "shadow_status", json!({ "change_set": "c-999" })).contains("c-999"));

    // 放弃：关闭变更集并释放对象，之后不能再还原
    let abandoned = call(&ws, "shadow_abandon", json!({ "change_set": "c-001" }));
    assert_eq!(abandoned["status"], "abandoned");
    assert_eq!(
        call(&ws, "shadow_status", json!({ "change_set": "c-001" }))["status"],
        "abandoned"
    );
    assert!(
        fails(
            &ws,
            "shadow_undo",
            json!({ "change_set": "c-001", "path": "a.txt" })
        )
        .contains("abandoned")
    );

    // 同一会话继续写：进入新的变更集
    fire(&ws, &cfg, "edit", Some(&a), "s1");
    let st = call(&ws, "shadow_status", json!({ "change_set": "c-003" }));
    assert_eq!(
        (
            st["status"].as_str().unwrap(),
            st["session"].as_str().unwrap()
        ),
        ("active", "s1")
    );
    assert_eq!(st["edits"], 1);
}

#[test]
fn commit_stages_and_commits_the_change_set_inside_a_git_repo() {
    let ws = new_ws();
    let cfg = ShadowConfig::default();
    init_repo(ws.path(), &[("a.txt", "one\n"), ("keep.txt", "keep\n")]);
    let a = ws.path().join("a.txt");
    fire(&ws, &cfg, "write", Some(&a), "s");
    std::fs::write(&a, "TWO\n").unwrap();
    let new = ws.path().join("c.txt");
    fire(&ws, &cfg, "write", Some(&new), "s");
    std::fs::write(&new, "fresh\n").unwrap();
    // 钩子之外改动的文件不应被带进提交
    std::fs::write(ws.path().join("keep.txt"), "outside the change set\n").unwrap();

    let st = call(&ws, "shadow_status", json!({}));
    // 状态里给出仓库顶层目录：shadow_commit 会提到哪个仓库一目了然
    assert_eq!(
        st["git"],
        json!({ "repo": true, "toplevel": std::fs::canonicalize(ws.path()).unwrap().to_string_lossy() }),
        "{st}"
    );
    let committed = call(&ws, "shadow_commit", json!({ "message": "feat: change" }));
    let hash = committed["commit"].as_str().unwrap();
    assert!(hash.len() >= 7, "{committed}");
    assert_eq!(committed["paths"], 2, "{committed}");
    let st = call(&ws, "shadow_status", json!({}));
    assert_eq!(st["status"], "committed");
    assert_eq!(st["commit"], hash);
    assert_eq!(
        git(ws.path(), &["log", "-1", "--format=%s"]).1.trim(),
        "feat: change"
    );
    assert_eq!(git(ws.path(), &["show", "HEAD:a.txt"]).1, "TWO\n");
    let porcelain = git(ws.path(), &["status", "--porcelain"]).1;
    assert!(
        porcelain.contains("keep.txt") && !porcelain.contains('a'),
        "only change-set paths are committed: {porcelain}"
    );

    // 提交之后继续编辑：开启新的变更集
    fire(&ws, &cfg, "edit", Some(&a), "s");
    assert_ne!(call(&ws, "shadow_status", json!({}))["change_set"], "c-001");

    // 没有变更时不提交；不在 git 仓库里时报错
    let plain = new_ws();
    let p = put(&plain, "p.txt", "p\n");
    fire(&plain, &cfg, "write", Some(&p), "x");
    assert_eq!(
        call(&plain, "shadow_status", json!({}))["git"],
        json!({ "repo": false, "toplevel": null })
    );
    assert!(fails(&plain, "shadow_commit", json!({ "message": "m" })).contains("git"));
    assert!(
        fails(
            &ws,
            "shadow_commit",
            json!({ "change_set": "c-001", "message": "again" })
        )
        .contains("committed")
    );
}

#[test]
fn commit_ignores_deletions_of_files_git_never_tracked() {
    let ws = new_ws();
    let cfg = ShadowConfig::default();
    init_repo(ws.path(), &[("tracked.txt", "t\n")]);
    put(&ws, "untracked.txt", "u\n");
    fire(
        &ws,
        &cfg,
        "delete",
        Some(&ws.path().join("tracked.txt")),
        "s",
    );
    fire(
        &ws,
        &cfg,
        "delete",
        Some(&ws.path().join("untracked.txt")),
        "s",
    );
    std::fs::remove_file(ws.path().join("tracked.txt")).unwrap();
    std::fs::remove_file(ws.path().join("untracked.txt")).unwrap();

    let committed = call(&ws, "shadow_commit", json!({ "message": "rm" }));
    assert_eq!(committed["paths"], 1, "{committed}");
    assert_eq!(
        committed["untracked_deletions"],
        json!(["untracked.txt"]),
        "{committed}"
    );
    let stat = git(ws.path(), &["show", "--stat", "--oneline", "HEAD"]).1;
    assert!(
        stat.contains("tracked.txt") && !stat.contains("untracked.txt"),
        "{stat}"
    );

    // 只删了未跟踪文件：没有可提交的改动
    let only_untracked = new_ws();
    init_repo(only_untracked.path(), &[("base.txt", "b\n")]);
    let u = put(&only_untracked, "u.txt", "u\n");
    fire(&only_untracked, &cfg, "delete", Some(&u), "s");
    std::fs::remove_file(&u).unwrap();
    assert!(fails(&only_untracked, "shadow_commit", json!({ "message": "rm" })).contains("未跟踪"));
}

#[test]
fn explicit_snapshot_creates_restore_points() {
    let ws = new_ws();
    let a = put(&ws, "a.txt", "v1\n");
    // bash 直接改了文件，钩子没有机会留影：先拍一个还原点
    std::fs::write(&a, "v2\n").unwrap();
    let snap = call(&ws, "shadow_snapshot", json!({ "paths": ["a.txt"] }));
    assert_eq!(snap["snapshotted"][0]["sha256"], sha256(b"v2\n"), "{snap}");
    assert_eq!(
        call(&ws, "shadow_diff", json!({ "path": "a.txt" }))["added"],
        0
    );
    std::fs::write(&a, "v3\n").unwrap();
    assert!(
        call(&ws, "shadow_diff", json!({ "path": "a.txt" }))["diff"]
            .as_str()
            .unwrap()
            .contains("+v3")
    );
    // 已经留影过的路径不会被覆盖；不存在的路径被跳过
    let again = call(
        &ws,
        "shadow_snapshot",
        json!({ "paths": ["a.txt", "missing.txt"] }),
    );
    assert_eq!(again["snapshotted"], json!([]), "{again}");
    assert_eq!(again["skipped"].as_array().unwrap().len(), 2, "{again}");
    call(&ws, "shadow_undo", json!({ "path": "a.txt" }));
    assert_eq!(read(&a), "v2\n");

    assert!(
        fails(
            &ws,
            "shadow_snapshot",
            json!({ "paths": ["../escape.txt"] })
        )
        .contains("工作区")
    );

    // git 仓库里可以把 HEAD 版本补拍成原文，让 sed -i 造成的改动也可还原
    let repo = new_ws();
    init_repo(repo.path(), &[("r.txt", "head\n")]);
    let r = repo.path().join("r.txt");
    std::fs::write(&r, "bash edited\n").unwrap();
    let from_git = call(
        &repo,
        "shadow_snapshot",
        json!({ "paths": ["r.txt"], "from_git": true }),
    );
    assert_eq!(
        from_git["snapshotted"][0]["sha256"],
        sha256(b"head\n"),
        "{from_git}"
    );
    call(&repo, "shadow_undo", json!({ "path": "r.txt" }));
    assert_eq!(read(&r), "head\n");
    // HEAD 里没有的文件无法从 git 补拍
    let untracked = put(&repo, "untracked.txt", "u\n");
    let missing = call(
        &repo,
        "shadow_snapshot",
        json!({ "paths": ["untracked.txt"], "from_git": true }),
    );
    assert_eq!(missing["snapshotted"], json!([]), "{missing}");
    let _ = untracked;
}

#[test]
fn restored_files_can_be_shadowed_again() {
    let ws = new_ws();
    let cfg = ShadowConfig::default();
    let a = put(&ws, "a.txt", "v1\n");
    fire(&ws, &cfg, "write", Some(&a), "s");
    std::fs::write(&a, "v2\n").unwrap();
    call(&ws, "shadow_undo", json!({ "path": "a.txt" }));
    assert_eq!(read(&a), "v1\n");
    assert!(
        files_of(&call(&ws, "shadow_list", json!({}))).is_empty(),
        "a restored file leaves the timeline"
    );

    // 还原之后经 bash 又改了：显式补拍，还原点取当前内容
    std::fs::write(&a, "v3\n").unwrap();
    let snap = call(&ws, "shadow_snapshot", json!({ "paths": ["a.txt"] }));
    assert_eq!(
        snap["snapshotted"].as_array().map(Vec::len),
        Some(1),
        "{snap}"
    );
    assert_eq!(snap["snapshotted"][0]["sha256"], sha256(b"v3\n"), "{snap}");
    std::fs::write(&a, "v4\n").unwrap();
    call(&ws, "shadow_undo", json!({ "path": "a.txt" }));
    assert_eq!(
        read(&a),
        "v3\n",
        "undo restores the newest restore point, not the oldest"
    );
    let edits = call(&ws, "shadow_list", json!({}));
    assert!(files_of(&edits).is_empty(), "{edits}");

    // 经钩子的写也一样：还原后再次写入，以还原后的内容为原文
    std::fs::write(&a, "v5\n").unwrap();
    fire(&ws, &cfg, "write", Some(&a), "s");
    std::fs::write(&a, "v6\n").unwrap();
    let entry = files_of(&call(&ws, "shadow_list", json!({})))["a.txt"].clone();
    assert_eq!(entry["sha256"], sha256(b"v5\n"), "{entry}");
    assert_eq!(entry["restorable"], true, "{entry}");
    call(&ws, "shadow_undo", json!({ "path": "a.txt" }));
    assert_eq!(read(&a), "v5\n");
}

#[test]
fn tools_confine_paths_to_the_workspace() {
    let ws = new_ws();
    let cfg = ShadowConfig::default();
    fire(&ws, &cfg, "write", Some(&put(&ws, "a.txt", "a\n")), "s");
    assert!(fails(&ws, "shadow_diff", json!({ "path": "../x.txt" })).contains("工作区"));
    assert!(fails(&ws, "shadow_diff", json!({ "path": "/etc/passwd" })).contains("工作区"));
    assert!(fails(&ws, "shadow_undo", json!({ "path": "src/../a.txt" })).contains("工作区"));
    assert!(fails(&ws, "shadow_diff", json!({ "path": "unknown.txt" })).contains("unknown.txt"));
    assert!(fails(&ws, "shadow_diff", json!({})).contains("path"));
    assert!(fails(&ws, "shadow_nope", json!({})).contains("shadow_nope"));
}

#[test]
fn deleting_a_directory_snapshots_every_file_inside() {
    let ws = new_ws();
    let cfg = ShadowConfig::default();
    put(&ws, "dir/x.txt", "x\n");
    put(&ws, "dir/nested/y.txt", "y\n");
    let dir = ws.path().join("dir");
    fire(&ws, &cfg, "delete", Some(&dir), "s");
    std::fs::remove_dir_all(&dir).unwrap();
    let files = files_of(&call(&ws, "shadow_list", json!({})));
    assert_eq!(files.len(), 2, "{files:?}");
    assert_eq!(files["dir/x.txt"]["status"], "deleted");
    assert_eq!(files["dir/nested/y.txt"]["status"], "deleted");
    call(&ws, "shadow_undo", json!({ "all": true }));
    assert_eq!(read(&ws.path().join("dir/nested/y.txt")), "y\n");
}

#[test]
fn deleting_a_big_directory_records_the_overflow_as_unshadowed() {
    let ws = new_ws();
    let cfg = ShadowConfig::default();
    let dir = ws.path().join("big");
    std::fs::create_dir_all(&dir).unwrap();
    for i in 0..(MAX_DIR_FILES + 2) {
        std::fs::write(dir.join(format!("{i:04}.txt")), format!("{i}\n")).unwrap();
    }
    fire_generously(&ws, &cfg, "delete", Some(&dir), "s");
    std::fs::remove_dir_all(&dir).unwrap();

    // 超出单次上限的文件不能被静默丢掉：它们仍在时间线里，只是无法还原。
    // 单次响应有字节预算：按 next_offset 翻页才能取全
    let mut all = BTreeMap::new();
    let mut offset = 0u64;
    let mut pages = 0usize;
    loop {
        let page = call(
            &ws,
            "shadow_list",
            json!({ "limit": 2000, "offset": offset }),
        );
        assert_eq!(page["total"], json!(MAX_DIR_FILES + 2), "{page}");
        assert_eq!(page["offset"], json!(offset), "{page}");
        all.extend(files_of(&page));
        pages += 1;
        match page["next_offset"].as_u64() {
            Some(next) => offset = next,
            None => break,
        }
    }
    assert!(
        pages > 1,
        "a 500-file change set must be paged, got {pages} page(s)"
    );
    assert_eq!(all.len(), MAX_DIR_FILES + 2);
    let restorable = all.values().filter(|f| f["restorable"] == true).count();
    assert_eq!(restorable, MAX_DIR_FILES);
    let st = call(&ws, "shadow_status", json!({}));
    assert_eq!(
        (st["unshadowed"].as_u64(), st["objects"].as_u64()),
        (Some(2), Some(MAX_DIR_FILES as u64)),
        "{st}"
    );

    // 只记了事件的文件无法还原：如实报告原因，而不是悄悄跳过
    let last = format!("big/{:04}.txt", MAX_DIR_FILES + 1);
    let refused = call(&ws, "shadow_undo", json!({ "path": last }));
    assert_eq!(refused["restored"], 0, "{refused}");
    let reason = refused["skipped"][0]["reason"].as_str().unwrap();
    assert!(reason.contains("上限"), "{refused}");
    let restored = call(&ws, "shadow_undo", json!({ "path": "big/0000.txt" }));
    assert_eq!(restored["restored"], 1, "{restored}");
    assert_eq!(read(&dir.join("0000.txt")), "0\n");
}

#[test]
fn a_corrupted_shadow_object_is_reported_not_restored() {
    let ws = new_ws();
    let cfg = ShadowConfig::default();
    let a = put(&ws, "a.txt", "original\n");
    fire(&ws, &cfg, "write", Some(&a), "s");
    std::fs::write(&a, "changed\n").unwrap();
    // 模拟写入中断：对象文件的内容与指纹不符
    let obj = ws
        .path()
        .join(".zhuye/shadow/c-001/objects")
        .join(sha256(b"original\n"));
    std::fs::write(&obj, b"origi").unwrap();
    assert!(fails(&ws, "shadow_diff", json!({ "path": "a.txt" })).contains("指纹不符"));
    let undone = call(&ws, "shadow_undo", json!({ "path": "a.txt" }));
    assert_eq!(undone["restored"], 0, "{undone}");
    assert!(
        undone["skipped"][0]["reason"]
            .as_str()
            .unwrap()
            .contains("指纹不符"),
        "{undone}"
    );
    assert_eq!(
        read(&a),
        "changed\n",
        "a corrupt shadow must never be written back"
    );
}

/// 动态规划求 LCS 长度，作为最小性的参照。
fn lcs_len(a: &[&str], b: &[&str]) -> usize {
    let mut dp = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for i in 0..a.len() {
        for j in 0..b.len() {
            dp[i + 1][j + 1] = if a[i] == b[j] {
                dp[i][j] + 1
            } else {
                dp[i][j + 1].max(dp[i + 1][j])
            };
        }
    }
    dp[a.len()][b.len()]
}

#[test]
fn diff_script_is_consistent_and_minimal_on_generated_inputs() {
    // 确定性伪随机 + 小字母表：制造大量重复行、长短不一与全不同的组合
    let mut state = 0x9E37_79B9_7F4A_7C15u64;
    let mut next = |modulus: u64| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state % modulus
    };
    for case in 0..800 {
        let n = next(26) as usize;
        let m = next(26) as usize;
        let alphabet = [3u64, 9, 200][case % 3];
        let old: Vec<String> = (0..n).map(|_| format!("l{}\n", next(alphabet))).collect();
        let new: Vec<String> = (0..m).map(|_| format!("l{}\n", next(alphabet))).collect();
        let (old, new) = (old.concat(), new.concat());
        let ops = line_ops(&old, &new);
        let (a, b) = (split_lines(&old), split_lines(&new));
        // 自洽：按编辑脚本重放必须得到新文本，保留行的两侧必须相等
        let mut rebuilt = Vec::new();
        let mut j = 0usize;
        for (op, idx) in &ops {
            match op {
                Op::Keep => {
                    assert_eq!(a[*idx], b[j], "case {case}");
                    rebuilt.push(b[j]);
                    j += 1;
                }
                Op::Remove => {}
                Op::Add => {
                    assert_eq!(*idx, j, "case {case}");
                    rebuilt.push(b[j]);
                    j += 1;
                }
            }
        }
        assert_eq!(j, b.len(), "case {case}");
        assert_eq!(rebuilt, b, "case {case}");
        let keeps = ops.iter().filter(|(op, _)| *op == Op::Keep).count();
        assert_eq!(
            keeps,
            lcs_len(&a, &b),
            "case {case}: the diff is not minimal"
        );
    }
}

#[test]
fn notebook_edits_are_tracked_through_notebook_path() {
    let ws = new_ws();
    let cfg = ShadowConfig::default();
    let nb = put(&ws, "nb.ipynb", "{\"cells\": []}\n");
    let raw = json!({
        "tool": "notebook_edit",
        "args": { "notebook_path": nb },
        "workspace": ws.path(),
        "ctx": { "session_id": "nb-session" }
    })
    .to_string();
    assert_eq!(evaluate_pre_tool_hook(&raw, &cfg)["decision"], "allow");
    std::fs::write(&nb, "{\"cells\": [1]}\n").unwrap();
    let entry = files_of(&call(&ws, "shadow_list", json!({})))["nb.ipynb"].clone();
    assert_eq!(entry["sha256"], sha256(b"{\"cells\": []}\n"), "{entry}");
}

#[test]
fn diff_output_is_capped_and_oversized_patches_must_go_to_a_file() {
    let ws = new_ws();
    let cfg = ShadowConfig::default();
    let a = put(
        &ws,
        "big.txt",
        (0..2000).map(|i| format!("line {i}\n")).collect::<String>(),
    );
    fire(&ws, &cfg, "write", Some(&a), "s");
    std::fs::write(
        &a,
        (0..2000).map(|i| format!("LINE {i}\n")).collect::<String>(),
    )
    .unwrap();
    let d = call(
        &ws,
        "shadow_diff",
        json!({ "path": "big.txt", "max_lines": 20 }),
    );
    assert_eq!(d["truncated"], true, "{d}");
    // 文件头 2 行 + max_lines 20 行 + 截断说明
    assert_eq!(
        d["diff"].as_str().unwrap().lines().count(),
        23,
        "{}",
        d["diff"]
    );
    assert!(
        d["diff"]
            .as_str()
            .unwrap()
            .ends_with("用 shadow_export 导出完整补丁）"),
        "{}",
        d["diff"]
    );
    assert_eq!(
        (d["added"].as_u64(), d["removed"].as_u64()),
        (Some(2000), Some(2000))
    );
    let full = call(
        &ws,
        "shadow_diff",
        json!({ "path": "big.txt", "max_lines": 4000 }),
    );
    // 正文 4001 行（hunk 头 + 4000 行）：max_lines=4000 时恰好差一行，仍然算截断
    assert_eq!(
        (
            full["truncated"].clone(),
            full["diff"].as_str().unwrap().lines().count()
        ),
        (json!(true), 4003),
        "{full}"
    );

    // 超过内联上限（96 KiB）的补丁不进响应，必须写到工作区里的文件
    let huge = put(
        &ws,
        "huge.txt",
        (0..60_000)
            .map(|i| format!("{i:06} old line padding padding padding\n"))
            .collect::<String>(),
    );
    fire(&ws, &cfg, "write", Some(&huge), "s");
    std::fs::write(
        &huge,
        (0..60_000)
            .map(|i| format!("{i:06} NEW line padding padding padding\n"))
            .collect::<String>(),
    )
    .unwrap();
    let err = fails(&ws, "shadow_export", json!({ "paths": ["huge.txt"] }));
    assert!(
        err.contains("96 KiB") && err.contains("output_path"),
        "{err}"
    );
    let written = call(
        &ws,
        "shadow_export",
        json!({ "paths": ["huge.txt"], "output_path": "huge.patch" }),
    );
    assert!(
        written["bytes"].as_u64().unwrap() > 2 * 1024 * 1024,
        "{written}"
    );
    assert!(ws.path().join("huge.patch").is_file());

    // 超大文件里的小改动：锚点切分后仍只报告真正变化的那一行，而不是整文件替换
    let large = put(
        &ws,
        "large.txt",
        (0..6000)
            .map(|i| format!("row {i:05} unique text {i}\n"))
            .collect::<String>(),
    );
    fire(&ws, &cfg, "write", Some(&large), "s");
    let mut changed: Vec<String> = (0..6000)
        .map(|i| format!("row {i:05} unique text {i}\n"))
        .collect();
    changed[3000] = "row 03000 CHANGED\n".to_string();
    std::fs::write(&large, changed.concat()).unwrap();
    let d = call(&ws, "shadow_diff", json!({ "path": "large.txt" }));
    assert_eq!(
        (d["added"].as_u64(), d["removed"].as_u64()),
        (Some(1), Some(1)),
        "{d}"
    );
    assert_eq!(d["truncated"], false, "{d}");
    assert!(
        d["diff"]
            .as_str()
            .unwrap()
            .contains("@@ -2998,7 +2998,7 @@"),
        "{}",
        d["diff"]
    );

    // 压缩成单行的大文件：diff 里只保留每行开头，响应保持有界
    let minified = put(&ws, "min.js", format!("var a=1;{}\n", "x".repeat(200_000)));
    fire(&ws, &cfg, "write", Some(&minified), "s");
    std::fs::write(&minified, format!("var b=2;{}\n", "y".repeat(200_000))).unwrap();
    let d = call(&ws, "shadow_diff", json!({ "path": "min.js" }));
    let text = d["diff"].as_str().unwrap();
    assert!(text.contains("已省略") && text.len() < 2_000, "{text}");
}

#[test]
fn hook_budget_stays_below_the_host_hook_timeout() {
    // 宿主把超过 hooks.json timeout 的命令型钩子判成 Deny：自设预算必须留出至少 1 秒余量收尾
    let hooks_path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/change-sandbox/hooks/hooks.json");
    let hooks: Value =
        serde_json::from_str(&std::fs::read_to_string(&hooks_path).unwrap()).unwrap();
    let min_timeout = hooks["hooks"]["PreToolUse"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|group| group["hooks"].as_array().unwrap().iter())
        .map(|hook| hook["timeout"].as_u64().unwrap())
        .min()
        .unwrap();
    assert!(HOOK_BUDGET + Duration::from_secs(1) <= Duration::from_secs(min_timeout));
}

#[test]
fn hook_output_is_allow_even_when_the_shadowing_panics() {
    // 宿主对命令型钩子 fail-closed：非零退出即 Deny，留影逻辑 panic 也不能阻断写操作
    let out = run_fail_open(|| -> Value { panic!("boom") });
    assert_eq!(out, json!({ "decision": "allow" }));
}

#[test]
fn hook_stops_shadowing_once_its_time_budget_is_spent() {
    let ws = new_ws();
    let cfg = ShadowConfig::default();
    let dir = ws.path().join("slow");
    std::fs::create_dir_all(&dir).unwrap();
    for i in 0..5 {
        std::fs::write(dir.join(format!("{i}.txt")), format!("{i}\n")).unwrap();
    }
    // 预算已耗尽：宿主稍后会把钩子判成超时并拒绝这次写操作，所以必须立刻收尾——
    // 文件仍进时间线，但只记事件
    let spent = Instant::now() - Duration::from_secs(1);
    let out = evaluate_pre_tool_hook_with_deadline(
        &event("delete", Some(&dir), ws.path(), "s"),
        &cfg,
        spent,
    );
    assert_eq!(out["decision"], "allow", "{out}");
    let files = files_of(&call(&ws, "shadow_list", json!({})));
    assert_eq!(files.len(), 5, "{files:?}");
    assert!(
        files.values().all(|f| f["restorable"] == false),
        "{files:?}"
    );
    let skipped = files["slow/0.txt"]["skipped"].as_str().unwrap();
    assert!(skipped.contains("时间预算"), "{skipped}");
    assert_eq!(call(&ws, "shadow_status", json!({}))["objects"], 0);

    // 预算充足时正常留影
    let fast = ws.path().join("fast");
    std::fs::create_dir_all(&fast).unwrap();
    std::fs::write(fast.join("a.txt"), "a\n").unwrap();
    std::fs::write(fast.join("b.txt"), "b\n").unwrap();
    fire(&ws, &cfg, "delete", Some(&fast), "s");
    assert_eq!(call(&ws, "shadow_status", json!({}))["objects"], 2);
}

#[test]
fn corrupt_or_missing_state_is_reported_not_panicked() {
    let ws = new_ws();
    // 还没有任何变更集时，查询工具给出空状态而不是报错
    let st = call(&ws, "shadow_status", json!({}));
    assert_eq!(
        st["files"],
        json!({ "modified": 0, "created": 0, "deleted": 0 }),
        "{st}"
    );
    assert_eq!(st["change_set"], Value::Null, "{st}");
    assert!(
        !ws.path().join(".zhuye").exists(),
        "a read-only tool must not create state"
    );
    let cfg = ShadowConfig::default();
    fire(&ws, &cfg, "write", Some(&put(&ws, "a.txt", "a\n")), "s");
    let current = call(&ws, "shadow_status", json!({}))["change_set"]
        .as_str()
        .unwrap()
        .to_string();
    let state = ws
        .path()
        .join(format!(".zhuye/shadow/{current}/state.json"));
    std::fs::write(&state, b"{not json").unwrap();
    let v = dispatch_tool_at("shadow_status", &json!({}), &cfg, ws.path());
    assert_eq!(v["isError"], true, "{}", text(&v));
    assert!(text(&v).contains("损坏"), "{}", text(&v));
    // 目录里混入垃圾不影响其它变更集；损坏的 c-001 仍占着编号，垃圾目录不占，新会话拿到 c-002
    std::fs::create_dir_all(ws.path().join(".zhuye/shadow/junk")).unwrap();
    fire(&ws, &cfg, "write", Some(&put(&ws, "b.txt", "b\n")), "other");
    let next = call(&ws, "shadow_status", json!({}))["change_set"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(next, "c-002", "{next}");
    assert_eq!(
        call(&ws, "shadow_status", json!({}))["edits"],
        1,
        "junk and the corrupt set are not counted"
    );
}

#[cfg(unix)]
#[test]
fn relative_key_rejects_symlink_inside_workspace_pointing_outside() {
    let ws = new_ws();
    let outside = TempDir::new().unwrap();
    let secret = outside.path().join("outside.txt");
    std::fs::write(&secret, b"nope").unwrap();
    let link = ws.path().join("link.txt");
    std::os::unix::fs::symlink(&secret, &link).unwrap();
    assert_eq!(
        zhuye_change_sandbox::store::relative_key(ws.path(), &link),
        None
    );

    let dir_link = ws.path().join("dir-link");
    std::os::unix::fs::symlink(outside.path(), &dir_link).unwrap();
    assert_eq!(
        zhuye_change_sandbox::store::relative_key(ws.path(), &dir_link.join("new.txt")),
        None
    );
}
