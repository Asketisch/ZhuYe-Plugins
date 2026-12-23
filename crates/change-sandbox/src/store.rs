//! 变更集存取：`.zhuye/shadow/<change-set>/`（`state.json`、`timeline.jsonl`、`objects/<sha256>`）与 `sessions.json`。
//!
//! 时间线只追加；对象按内容寻址去重。磁盘上的状态按不可信输入处理：损坏即报错而不 panic，无关目录直接跳过。

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zhuye_plugin_mcp::atomic_write_bytes;

use crate::config::ShadowConfig;

pub const ACTIVE: &str = "active";
pub const COMMITTED: &str = "committed";
pub const ABANDONED: &str = "abandoned";

/// 一次删除目录时最多留影的文件数。
pub const MAX_DIR_FILES: usize = 500;

pub fn now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

/// 小写十六进制 SHA-256。
pub fn sha256_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let digest: &[u8] = &Sha256::digest(bytes);
    digest
        .iter()
        .flat_map(|b| [HEX[(b >> 4) as usize], HEX[(b & 0xF) as usize]])
        .map(|c| c as char)
        .collect()
}

/// 不触碰文件系统地折叠 `.` 与 `..`。
pub fn normalize_lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push("..");
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// 工作区相对键（统一正斜杠）；工作区之外返回 `None`。
///
/// 先按字面前缀判断；失败时两边都规范化再比。目标可能尚不存在，此时规范化它的父目录。
pub fn relative_key(workspace: &Path, file: &Path) -> Option<String> {
    let key = |p: &Path| p.to_string_lossy().replace('\\', "/");
    if let Ok(base) = workspace.canonicalize() {
        let target = match file.canonicalize() {
            Ok(t) => t,
            Err(_) => {
                let norm = normalize_lexical(file);
                let mut cur = norm.as_path();
                let mut tail = Vec::new();
                while !cur.exists() {
                    tail.push(cur.file_name()?.to_os_string());
                    cur = cur.parent()?;
                }
                let mut resolved = cur.canonicalize().ok()?;
                for part in tail.into_iter().rev() {
                    resolved.push(part);
                }
                resolved
            }
        };
        return target.strip_prefix(base).ok().map(key);
    }
    file.strip_prefix(workspace).ok().map(key)
}

/// 一个变更集的持久状态。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChangeSet {
    pub id: String,
    /// `active` → `committed` / `abandoned`
    pub status: String,
    pub session: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    /// 已存对象的字节数。
    pub bytes: u64,
    #[serde(default)]
    pub commit: Option<String>,
}

/// 时间线里的一条事件。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Event {
    pub at: String,
    /// `created` / `snapshot` / `edit` / `delete` / `restored`
    pub kind: String,
    /// 工作区相对键；工作区外的文件是绝对路径。
    pub path: String,
    pub tool: String,
    /// 影子对象的 SHA-256；未能留影时为 `None`。
    pub sha256: Option<String>,
    pub size: Option<u64>,
    /// 未能完整留影的原因。
    pub skipped: Option<String>,
    pub outside: bool,
}

/// 由时间线推导出的一个文件的变更条目。
#[derive(Debug, Clone, Serialize)]
pub struct Entry {
    pub path: String,
    /// `modified` / `created` / `deleted`
    pub status: String,
    pub edits: usize,
    pub first_at: String,
    pub last_at: String,
    pub size: Option<u64>,
    pub sha256: Option<String>,
    pub skipped: Option<String>,
    pub restorable: bool,
    /// `restore`（写回原文）或 `delete`（新建的文件被移除）。
    pub undo: Option<&'static str>,
    pub outside: bool,
}

impl Event {
    pub fn new(kind: &str, path: &str, tool: &str, outside: bool) -> Self {
        Self {
            at: now(),
            kind: kind.to_string(),
            path: path.to_string(),
            tool: tool.to_string(),
            sha256: None,
            size: None,
            skipped: None,
            outside,
        }
    }
}

/// 运行存取入口。
pub struct Store {
    pub workspace: PathBuf,
    pub cfg: ShadowConfig,
}

impl Store {
    pub fn open(workspace: &Path, cfg: &ShadowConfig) -> Self {
        Self {
            workspace: normalize_lexical(workspace),
            cfg: cfg.clone(),
        }
    }

    pub fn root(&self) -> PathBuf {
        self.workspace.join(".zhuye/shadow")
    }

    /// 变更集 id 只接受 `c-001` 这样的编号：天然排除了路径穿越。
    pub fn validate_id(id: &str) -> Result<(), String> {
        let ok = id.strip_prefix("c-").is_some_and(|rest| {
            (3..=6).contains(&rest.len()) && rest.bytes().all(|b| b.is_ascii_digit())
        });
        if ok {
            Ok(())
        } else {
            Err(format!(
                "`change_set` 无效：只接受 `c-001` 这样的编号，收到 `{id}`"
            ))
        }
    }

    pub fn dir(&self, id: &str) -> Result<PathBuf, String> {
        Self::validate_id(id).map(|_| self.root().join(id))
    }

    /// 磁盘上现存的变更集编号（按数值升序）；混入的无关目录不算，状态损坏的仍占着编号。
    fn ids(&self) -> Vec<String> {
        let Ok(entries) = std::fs::read_dir(self.root()) else {
            return Vec::new();
        };
        let mut ids: Vec<String> = entries
            .flatten()
            .filter(|e| e.path().is_dir())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|name| Self::validate_id(name).is_ok())
            .collect();
        ids.sort_by(|a, b| (a.len(), a.as_str()).cmp(&(b.len(), b.as_str())));
        ids
    }

    /// 读取变更集状态；缺失与损坏分别报错。
    pub fn load(&self, id: &str) -> Result<ChangeSet, String> {
        let file = self.dir(id)?.join("state.json");
        let bytes = std::fs::read(&file).map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                format!("变更集 `{id}` 不存在")
            } else {
                format!("无法读取变更集 `{id}`: {e}")
            }
        })?;
        serde_json::from_slice::<ChangeSet>(&bytes)
            .map_err(|e| format!("变更集 `{id}` 的状态损坏（{e}）"))
    }

    /// 全部可读的变更集；损坏的状态与无关目录直接跳过。
    pub fn list(&self) -> Vec<ChangeSet> {
        self.ids()
            .iter()
            .filter_map(|id| self.load(id).ok())
            .collect()
    }

    pub fn save(&self, cs: &ChangeSet) -> Result<(), String> {
        let dir = self.dir(&cs.id)?;
        let bytes = serde_json::to_vec_pretty(cs).map_err(|e| e.to_string())?;
        atomic_write_bytes(&dir.join("state.json"), &bytes)
            .map_err(|e| format!("无法写入变更集 `{}`: {e}", cs.id))
    }

    fn next_id(&self) -> String {
        let max = self
            .ids()
            .iter()
            .filter_map(|id| id.trim_start_matches("c-").parse::<u32>().ok())
            .max()
            .unwrap_or(0);
        format!("c-{:03}", max + 1)
    }

    /// 新建一个活跃变更集，并按 `keep_change_sets` 清理最旧的。
    pub fn create(&self, session: Option<&str>) -> Result<ChangeSet, String> {
        let stamp = now();
        let cs = ChangeSet {
            id: self.next_id(),
            status: ACTIVE.to_string(),
            session: session.map(str::to_string),
            created_at: stamp.clone(),
            updated_at: stamp,
            bytes: 0,
            commit: None,
        };
        self.save(&cs)?;
        self.prune()?;
        Ok(cs)
    }

    /// 最近更新的、满足条件的变更集；状态损坏的与无关目录跳过。
    fn newest(&self, predicate: impl Fn(&ChangeSet) -> bool) -> Option<ChangeSet> {
        self.list()
            .into_iter()
            .filter(|cs| predicate(cs))
            .max_by(|a, b| a.updated_at.cmp(&b.updated_at).then(a.id.cmp(&b.id)))
    }

    /// 定位要查看或操作的变更集：未指定时取最近更新的活跃变更集，没有活跃的取最近的；
    /// 一个都没有返回 `None`，只读工具不借此创建状态。
    pub fn resolve(&self, id: Option<&str>) -> Result<Option<ChangeSet>, String> {
        match id.filter(|s| !s.is_empty()) {
            Some(id) => self.load(id).map(Some),
            None => {
                // 最新编号的变更集读不出来时直接报错：静默换成更旧的会让人以为改动丢了
                if let Some(newest) = self.ids().pop() {
                    self.load(&newest)?;
                }
                Ok(self
                    .newest(|cs| cs.status == ACTIVE)
                    .or_else(|| self.newest(|_| true)))
            }
        }
    }

    /// 同 `resolve`，但一个变更集都没有时报错（给必须有变更集才能工作的工具用）。
    pub fn require(&self, id: Option<&str>) -> Result<ChangeSet, String> {
        self.resolve(id)?
            .ok_or_else(|| "还没有任何变更集：留影钩子尚未看到写操作".to_string())
    }

    /// 定位一个可以继续记录改动的变更集：未指定时取最近更新的活跃变更集，没有则新建。
    pub fn resolve_active(&self, id: Option<&str>) -> Result<ChangeSet, String> {
        match id.filter(|s| !s.is_empty()) {
            Some(id) => self.load(id),
            None => self
                .newest(|cs| cs.status == ACTIVE)
                .map_or_else(|| self.create(None), Ok),
        }
    }

    /// 只保留最近创建的 `keep_change_sets` 个变更集，其余整个目录删除并返回被删 id。
    pub fn prune(&self) -> Result<Vec<String>, String> {
        let mut all = self.list();
        all.sort_by(|a, b| a.created_at.cmp(&b.created_at).then(a.id.cmp(&b.id)));
        let excess = all.len().saturating_sub(self.cfg.keep_change_sets);
        let mut pruned = Vec::new();
        for cs in all.into_iter().take(excess) {
            let dir = self.dir(&cs.id)?;
            match std::fs::remove_dir_all(&dir) {
                Ok(()) => pruned.push(cs.id),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(format!("清理旧变更集 `{}` 失败: {e}", cs.id)),
            }
        }
        Ok(pruned)
    }

    /// 读取时间线；损坏的行跳过。
    pub fn events(&self, id: &str) -> Vec<Event> {
        std::fs::read_to_string(
            self.dir(id)
                .map(|d| d.join("timeline.jsonl"))
                .unwrap_or_default(),
        )
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
    }

    /// 追加一条事件并刷新变更集的更新时间。
    ///
    /// 状态文件不在这里落盘：`atomic_write_bytes` 每次都会 fsync，逐条保存会让批量留影
    /// 远超钩子的 5 秒超时。调用方在整次操作结束时调用一次 `save`。
    pub fn append(&self, cs: &mut ChangeSet, ev: &Event) -> Result<(), String> {
        let path = self.dir(&cs.id)?.join("timeline.jsonl");
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("无法创建 {}：{e}", parent.display()))?;
        }
        let mut line = serde_json::to_string(ev).map_err(|e| e.to_string())?;
        line.push('\n');
        use std::io::Write;
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .and_then(|mut f| f.write_all(line.as_bytes()))
            .map_err(|e| format!("无法写入 {}：{e}", path.display()))?;
        cs.updated_at = ev.at.clone();
        Ok(())
    }

    fn object_path(&self, id: &str, sha: &str) -> Result<PathBuf, String> {
        let hex = sha.len() == 64 && sha.bytes().all(|b| b.is_ascii_hexdigit());
        if !hex {
            return Err(format!("对象指纹无效：`{sha}`"));
        }
        Ok(self.dir(id)?.join("objects").join(sha))
    }

    /// 写入内容寻址的对象并返回指纹；超过 `max_store_mb` 时报错，由调用方记为「未留影」。
    pub fn put_object(&self, cs: &mut ChangeSet, bytes: &[u8]) -> Result<String, String> {
        let sha = sha256_hex(bytes);
        let path = self.object_path(&cs.id, &sha)?;
        if path.is_file() {
            return Ok(sha);
        }
        let cap = self.cfg.max_store_mb * 1024 * 1024;
        if cs.bytes.saturating_add(bytes.len() as u64) > cap {
            return Err(format!(
                "超过 max_store_mb={}（变更集已占用 {} 字节）",
                self.cfg.max_store_mb, cs.bytes
            ));
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("无法创建 {}：{e}", parent.display()))?;
        }
        // 影子对象不做 fsync：内容寻址加上读取时的指纹校验足以发现写入中断，
        // 而 fsync 的代价（每次数十毫秒）会让批量留影远超钩子超时
        let tmp = path.with_file_name(format!("{sha}.{}.tmp", std::process::id()));
        std::fs::write(&tmp, bytes).map_err(|e| format!("无法写入影子对象：{e}"))?;
        if let Err(e) = std::fs::rename(&tmp, &path) {
            let _ = std::fs::remove_file(&tmp);
            // 并发写入同一对象时另一个进程可能已经写好（Windows 上 rename 不覆盖已存在的文件）
            if !path.is_file() {
                return Err(format!("无法写入影子对象：{e}"));
            }
        }
        cs.bytes += bytes.len() as u64;
        Ok(sha)
    }

    /// 读取影子对象并校验指纹：内容与文件名不符说明写入被中断过。
    pub fn get_object(&self, id: &str, sha: &str) -> Result<Vec<u8>, String> {
        let path = self.object_path(id, sha)?;
        let short = &sha[..sha.len().min(12)];
        let bytes = std::fs::read(&path).map_err(|_| format!("影子对象 `{short}` 已不存在"))?;
        if sha256_hex(&bytes) != sha {
            return Err(format!(
                "影子对象 `{short}` 的内容与指纹不符（写入可能被中断）"
            ));
        }
        Ok(bytes)
    }

    pub fn object_exists(&self, id: &str, sha: &str) -> bool {
        self.object_path(id, sha).is_ok_and(|p| p.is_file())
    }

    /// 删除变更集的全部影子对象，返回释放的字节数。
    pub fn drop_objects(&self, id: &str) -> Result<u64, String> {
        let dir = self.dir(id)?.join("objects");
        let freed: u64 = std::fs::read_dir(&dir)
            .map(|entries| {
                entries
                    .flatten()
                    .filter_map(|e| e.metadata().ok())
                    .map(|m| m.len())
                    .sum()
            })
            .unwrap_or(0);
        match std::fs::remove_dir_all(&dir) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("无法释放变更集 `{id}` 的影子对象：{e}")),
        }
        Ok(freed)
    }

    fn sessions_file(&self) -> PathBuf {
        self.workspace.join(".zhuye/shadow/sessions.json")
    }

    fn sessions(&self) -> BTreeMap<String, String> {
        std::fs::read(self.sessions_file())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    /// 会话当前使用的变更集：指针指向的仍是活跃的就沿用它，否则新建一个。
    pub fn change_set_for_session(&self, session: &str) -> Result<ChangeSet, String> {
        let current = self
            .sessions()
            .get(session)
            .filter(|id| self.load(id).is_ok_and(|cs| cs.status == ACTIVE))
            .and_then(|id| self.load(id).ok());
        let cs = match current {
            Some(cs) => cs,
            None => {
                let cs = self.create(Some(session))?;
                self.set_session_pointer(session, &cs.id)?;
                cs
            }
        };
        Ok(cs)
    }

    pub fn set_session_pointer(&self, session: &str, id: &str) -> Result<(), String> {
        let mut sessions = self.sessions();
        sessions.insert(session.to_string(), id.to_string());
        let file = self.sessions_file();
        if let Some(parent) = file.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("无法创建 {}：{e}", parent.display()))?;
        }
        let bytes = serde_json::to_vec_pretty(&sessions).map_err(|e| e.to_string())?;
        atomic_write_bytes(&file, &bytes).map_err(|e| format!("无法写入会话索引：{e}"))
    }

    /// 由时间线推导出每个文件的当前状态；净变化为零的文件（已还原、建了又删）不列出。
    pub fn entries(&self, cs: &ChangeSet) -> Vec<Entry> {
        let mut order: Vec<String> = Vec::new();
        let mut groups: BTreeMap<String, Vec<&Event>> = BTreeMap::new();
        let events = self.events(&cs.id);
        for ev in &events {
            if !groups.contains_key(&ev.path) {
                order.push(ev.path.clone());
            }
            groups.entry(ev.path.clone()).or_default().push(ev);
        }
        let active = cs.status == ACTIVE;
        order
            .into_iter()
            .filter_map(|path| {
                let all = &groups[&path];
                // 还原之后文件回到了留影前的状态，时间线从那之后重新开始；
                // 新的还原点（而不是最初那份影子）才是下一次 undo 的目标
                let start = all
                    .iter()
                    .rposition(|e| e.kind == "restored")
                    .map_or(0, |i| i + 1);
                let events = &all[start..];
                if events.is_empty() {
                    return None;
                }
                let (first, last) = (events[0], events[events.len() - 1]);
                let base_created = first.kind == "created";
                if last.kind == "restored" || (base_created && last.kind == "delete") {
                    return None;
                }
                let status = match (base_created, last.kind == "delete") {
                    (true, _) => "created",
                    (false, true) => "deleted",
                    (false, false) => "modified",
                };
                let sha256 = first.sha256.clone();
                let restorable = if base_created {
                    true
                } else {
                    active
                        && sha256
                            .as_deref()
                            .is_some_and(|sha| self.object_exists(&cs.id, sha))
                };
                Some(Entry {
                    path: path.clone(),
                    status: status.to_string(),
                    edits: events.len(),
                    first_at: first.at.clone(),
                    last_at: last.at.clone(),
                    size: first.size,
                    skipped: first.skipped.clone(),
                    undo: match (base_created, restorable) {
                        (true, _) => Some("delete"),
                        (false, true) => Some("restore"),
                        (false, false) => None,
                    },
                    sha256,
                    restorable,
                    outside: first.outside,
                })
            })
            .collect()
    }

    /// 条目对应的磁盘路径。
    pub fn target_path(&self, entry: &Entry) -> PathBuf {
        if entry.outside {
            PathBuf::from(&entry.path)
        } else {
            self.workspace.join(&entry.path)
        }
    }
}
