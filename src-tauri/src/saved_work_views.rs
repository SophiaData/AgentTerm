use std::collections::HashSet;
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Manager};

use crate::journal;

// Delivery::change_settings holds this same OS lock when replacing the binding.
const CONFIG_FILE: &str = "agentterm-delivery-config.json";
const CONFIG_LIMIT: u64 = 64 * 1024;
const VIEWS_LIMIT: u64 = 8 * 1024 * 1024;
const INVALID_STORE: &str = "保存视图的格式、版本或校验值异常，原文件已保留。";
const INVALID_SCOPE: &str = "接单身份无法核对，请刷新工作页。";

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkViewScope {
    source_project: String,
    source_executor: String,
    github_repo: String,
}

impl WorkViewScope {
    // Deserialize only these fields from the native delivery configuration.
    fn valid(&self) -> bool {
        let slug = |part: &str| {
            !part.is_empty()
                && part.len() <= 64
                && !matches!(part, "." | "..")
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        };
        self.source_project.len() == 24
            && self
                .source_project
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            && !self.source_executor.trim().is_empty()
            && self.source_executor.len() <= 120
            && !self.source_executor.chars().any(char::is_control)
            && self
                .github_repo
                .split_once('/')
                .is_some_and(|(owner, repo)| slug(owner) && slug(repo))
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Filter {
    All,
    Attention,
    Active,
    Queued,
    Ended,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Display {
    List,
    Board,
    Table,
    Swimlane,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorkViewSnapshot {
    filter: Filter,
    #[serde(deserialize_with = "Option::deserialize")]
    project_filter: Option<String>,
    query: String,
    display: Display,
}

impl WorkViewSnapshot {
    fn validate(&self) -> Result<(), String> {
        if self.project_filter.as_ref().is_some_and(|id| {
            id.trim().is_empty() || id.chars().count() > 512 || id.chars().any(char::is_control)
        }) {
            return Err("视图的项目筛选无效。".into());
        }
        if self.query.chars().count() > 4096 || self.query.chars().any(char::is_control) {
            return Err("关键词过长或包含控制字符。".into());
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
struct SavedView {
    id: String,
    name: String,
    snapshot: WorkViewSnapshot,
    revision: u32,
    pinned: bool,
    archived: bool,
}

#[derive(Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SavedWorkViews {
    scope: Option<WorkViewScope>,
    revision: u32,
    views: Vec<SavedView>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct FileRecord {
    schema: u32,
    catalog: SavedWorkViews,
    sha256: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum WorkViewChange {
    Create {
        name: String,
        snapshot: WorkViewSnapshot,
    },
    Update {
        snapshot: WorkViewSnapshot,
    },
    Rename {
        name: String,
    },
    Pin {
        pinned: bool,
    },
    Archive,
    Restore,
}

fn valid_id(id: &str) -> bool {
    id.strip_prefix("view-").is_some_and(|uuid| {
        uuid.len() == 36
            && uuid.bytes().enumerate().all(|(i, byte)| {
                if matches!(i, 8 | 13 | 18 | 23) {
                    byte == b'-'
                } else {
                    byte.is_ascii_hexdigit()
                }
            })
    })
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.trim() == name
        && name.chars().count() <= 80
        && !name.chars().any(char::is_control)
}

fn digest(value: &impl Serialize) -> Result<String, String> {
    let bytes = serde_json::to_vec(value).map_err(|_| INVALID_STORE)?;
    Ok(format!("{:x}", Sha256::digest(bytes)))
}

// An absent file is the only condition that can select an empty/local store.
fn regular_file(path: &Path) -> Result<bool, String> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_file() => Ok(true),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        _ => Err("无法读取本机普通文件。".into()),
    }
}

fn active_scope(config: &Path) -> Result<Option<WorkViewScope>, String> {
    if !regular_file(config).map_err(|_| INVALID_SCOPE)? {
        return Ok(None);
    }
    let bytes = journal::read_bytes(config, CONFIG_LIMIT).map_err(|_| INVALID_SCOPE)?;
    let scope: WorkViewScope = serde_json::from_slice(&bytes).map_err(|_| INVALID_SCOPE)?;
    if !scope.valid() {
        return Err(INVALID_SCOPE.into());
    }
    Ok(Some(scope))
}

fn catalog_path(root: &Path, scope: &Option<WorkViewScope>) -> Result<PathBuf, String> {
    let key = match scope {
        // Use the same serialized tuple as delivery::model::Config::identity.
        Some(binding) => digest(&(
            &binding.source_project,
            &binding.source_executor,
            &binding.github_repo,
        ))?,
        None => "local".to_owned(),
    };
    Ok(root.join(format!("agentterm-saved-work-views-{key}.json")))
}

fn read_catalog(path: &Path, scope: &Option<WorkViewScope>) -> Result<SavedWorkViews, String> {
    if !regular_file(path)? {
        return Ok(SavedWorkViews {
            scope: scope.clone(),
            revision: 0,
            views: Vec::new(),
        });
    }
    let bytes = journal::read_bytes(path, VIEWS_LIMIT).map_err(|_| INVALID_STORE)?;
    let record: FileRecord = serde_json::from_slice(&bytes).map_err(|_| INVALID_STORE)?;
    let catalog = record.catalog;
    if record.schema != 1 || catalog.scope != *scope || record.sha256 != digest(&catalog)? {
        return Err(INVALID_STORE.into());
    }
    let mut ids = HashSet::new();
    let mut revisions = 0_u32;
    for view in &catalog.views {
        if !valid_id(&view.id)
            || !ids.insert(&view.id)
            || !valid_name(&view.name)
            || view.revision == 0
            || (view.archived && view.pinned)
            || view.snapshot.validate().is_err()
        {
            return Err(INVALID_STORE.into());
        }
        revisions = revisions.checked_add(view.revision).ok_or(INVALID_STORE)?;
    }
    if revisions == 0 || revisions != catalog.revision {
        return Err(INVALID_STORE.into());
    }
    Ok(catalog)
}

fn write_catalog(path: &Path, catalog: SavedWorkViews) -> Result<(), String> {
    let record = FileRecord {
        schema: 1,
        sha256: digest(&catalog)?,
        catalog,
    };
    let bytes = serde_json::to_vec(&record).map_err(|_| INVALID_STORE)?;
    if bytes.len() as u64 > VIEWS_LIMIT {
        return Err("保存视图已达到本机容量上限。".into());
    }
    let parent = path.parent().ok_or("视图目录无效。")?;
    let mut temp = tempfile::NamedTempFile::new_in(parent).map_err(|_| "无法创建视图临时文件。")?;
    temp.write_all(&bytes)
        .and_then(|()| temp.as_file().sync_all())
        .map_err(|_| "无法写入视图文件。")?;
    temp.persist(path)
        .map_err(|_| "无法替换视图文件，请重新读取。")?;
    journal::sync_parent(path).map_err(|_| "写入回执未确认，请重新读取。")?;
    Ok(())
}

fn conflict(expected: Option<u32>, actual: Option<u32>) -> String {
    let describe = |version: Option<u32>| version.map_or_else(|| "无".into(), |v| v.to_string());
    format!(
        "视图版本冲突，编辑版本 {}，当前版本 {}。请重新读取。",
        describe(expected),
        describe(actual)
    )
}

fn apply(
    catalog: &mut SavedWorkViews,
    id: &str,
    expected: Option<u32>,
    change: WorkViewChange,
) -> Result<bool, String> {
    if !valid_id(id) {
        return Err("视图标识无效。".into());
    }
    let target = catalog.views.iter_mut().find(|view| view.id == id);
    let actual = target.as_ref().map(|view| view.revision);
    if let WorkViewChange::Create { name, snapshot } = change {
        let name = name.trim().to_owned();
        if !valid_name(&name) {
            return Err("视图名称须为 1 至 80 个字符。".into());
        }
        snapshot.validate()?;
        if expected.is_some() {
            return Err(conflict(expected, actual));
        }
        let new = SavedView {
            id: id.to_owned(),
            name,
            snapshot,
            revision: 1,
            pinned: false,
            archived: false,
        };
        if let Some(view) = target {
            // An exact retry of a create whose receipt was lost must keep its id.
            return if *view == new {
                Ok(false)
            } else {
                Err(conflict(expected, actual))
            };
        }
        catalog.views.push(new);
    } else {
        let view = target.ok_or_else(|| conflict(expected, actual))?;
        if expected != actual {
            return Err(conflict(expected, actual));
        }
        if view.archived && !matches!(change, WorkViewChange::Restore | WorkViewChange::Archive) {
            return Err("视图已归档，请先恢复。".into());
        }
        let mut next = view.clone();
        match change {
            WorkViewChange::Update { snapshot } => {
                snapshot.validate()?;
                next.snapshot = snapshot;
            }
            WorkViewChange::Rename { name } => {
                next.name = name.trim().into();
                if !valid_name(&next.name) {
                    return Err("视图名称须为 1 至 80 个字符。".into());
                }
            }
            WorkViewChange::Pin { pinned } => next.pinned = pinned,
            WorkViewChange::Archive => {
                next.archived = true;
                next.pinned = false;
            }
            WorkViewChange::Restore => next.archived = false,
            WorkViewChange::Create { .. } => unreachable!(),
        }
        if next == *view {
            return Ok(false);
        }
        next.revision = view.revision.checked_add(1).ok_or("视图版本已耗尽。")?;
        *view = next;
    }
    catalog.revision = catalog.revision.checked_add(1).ok_or("视图版本已耗尽。")?;
    Ok(true)
}

fn access(
    root: &Path,
    scope: Option<WorkViewScope>,
    mutation: Option<(&str, Option<u32>, WorkViewChange)>,
) -> Result<SavedWorkViews, String> {
    let config = root.join(CONFIG_FILE);
    let lock_path = journal::companion(&config, ".lock");
    regular_file(&lock_path).map_err(|_| INVALID_SCOPE)?;
    let _guard =
        journal::lock_with_retry(&lock_path, true).map_err(|_| "接单身份正在更新，请重新读取。")?;
    if active_scope(&config)? != scope {
        return Err("接单身份已切换，请刷新工作页。".into());
    }
    let path = catalog_path(root, &scope)?;
    let mut catalog = read_catalog(&path, &scope)?;
    if let Some((id, expected, change)) = mutation
        && apply(&mut catalog, id, expected, change)?
    {
        write_catalog(&path, catalog)?;
        return read_catalog(&path, &scope);
    }
    Ok(catalog)
}

fn data_dir(app: &AppHandle) -> Result<PathBuf, String> {
    app.path()
        .local_data_dir()
        .map_err(|_| "无法定位本机接单配置。".into())
}

#[tauri::command(async)]
pub fn list_saved_work_views(
    app: AppHandle,
    scope: Option<WorkViewScope>,
) -> Result<SavedWorkViews, String> {
    access(&data_dir(&app)?, scope, None)
}

#[tauri::command(async)]
pub fn mutate_saved_work_view(
    app: AppHandle,
    scope: Option<WorkViewScope>,
    id: String,
    expected_revision: Option<u32>,
    change: WorkViewChange,
) -> Result<SavedWorkViews, String> {
    access(
        &data_dir(&app)?,
        scope,
        Some((&id, expected_revision, change)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Barrier;

    const ID: &str = "view-a1100000-0000-4000-8000-000000000001";
    const OTHER: &str = "view-a1100000-0000-4000-8000-000000000002";

    fn snapshot() -> WorkViewSnapshot {
        WorkViewSnapshot {
            filter: Filter::Attention,
            project_filter: Some("demo-project".into()),
            query: "名称 有空格".into(),
            display: Display::Swimlane,
        }
    }

    fn create(name: &str) -> WorkViewChange {
        WorkViewChange::Create {
            name: name.into(),
            snapshot: snapshot(),
        }
    }

    fn binding() -> WorkViewScope {
        WorkViewScope {
            source_project: "a".repeat(24),
            source_executor: "示例成员".into(),
            github_repo: "example/work".into(),
        }
    }

    fn configure(root: &Path, scope: &WorkViewScope) {
        let mut json = serde_json::to_value(scope).unwrap();
        json["previewOnly"] = serde_json::Value::Bool(true);
        fs::write(root.join(CONFIG_FILE), serde_json::to_vec(&json).unwrap()).unwrap();
    }

    #[test]
    fn reopen_all_fields_update_rename_pin_unpin_archive_and_restore() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        assert_eq!(access(root, None, None).unwrap().revision, 0);
        let change = |revision, action| access(root, None, Some((ID, revision, action))).unwrap();
        let saved = change(None, create("最初"));
        assert_eq!(saved, access(root, None, None).unwrap());
        assert_eq!(saved.views[0].snapshot, snapshot());
        assert_eq!(change(None, create("最初")), saved);
        let next = WorkViewSnapshot {
            filter: Filter::Queued,
            project_filter: None,
            query: "".into(),
            display: Display::Table,
        };
        change(
            Some(1),
            WorkViewChange::Update {
                snapshot: next.clone(),
            },
        );
        change(
            Some(2),
            WorkViewChange::Rename {
                name: "新名称".into(),
            },
        );
        assert!(change(Some(3), WorkViewChange::Pin { pinned: true }).views[0].pinned);
        assert!(!change(Some(4), WorkViewChange::Pin { pinned: false }).views[0].pinned);
        change(Some(5), WorkViewChange::Pin { pinned: true });
        let archived = change(Some(6), WorkViewChange::Archive);
        assert!(archived.views[0].archived);
        assert!(!archived.views[0].pinned);
        assert!(access(root, None, Some((ID, None, create("最初")))).is_err());
        assert!(
            access(
                root,
                None,
                Some((ID, Some(7), WorkViewChange::Pin { pinned: true }))
            )
            .is_err()
        );
        let restored = change(Some(7), WorkViewChange::Restore);
        assert!(!restored.views[0].archived);
        assert_eq!(restored.views[0].name, "新名称");
        assert_eq!(restored.views[0].snapshot, next);
        assert_eq!(restored, access(root, None, None).unwrap());
        assert_eq!(restored.revision, 8);
    }

    #[test]
    fn each_identity_field_and_the_unconfigured_local_store_are_isolated() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let local = access(root, None, Some((ID, None, create("本机")))).unwrap();
        let base = binding();
        assert!(access(root, Some(base.clone()), None).is_err());
        configure(root, &base);
        assert!(access(root, None, None).is_err());
        let named = access(root, Some(base.clone()), Some((ID, None, create("原身份")))).unwrap();
        for next in [
            WorkViewScope {
                source_project: "b".repeat(24),
                ..base.clone()
            },
            WorkViewScope {
                source_executor: "另一成员".into(),
                ..base.clone()
            },
            WorkViewScope {
                github_repo: "example/other".into(),
                ..base.clone()
            },
        ] {
            configure(root, &next);
            assert!(access(root, Some(base.clone()), None).is_err());
            assert!(
                access(
                    root,
                    Some(base.clone()),
                    Some((ID, Some(1), WorkViewChange::Archive))
                )
                .is_err()
            );
            assert!(
                access(root, Some(next.clone()), None)
                    .unwrap()
                    .views
                    .is_empty()
            );
            access(root, Some(next), Some((ID, None, create("新身份")))).unwrap();
        }
        configure(root, &base);
        assert_eq!(access(root, Some(base), None).unwrap(), named);
        // Simulate an unconfigured installation by moving only the test fixture aside.
        fs::rename(root.join(CONFIG_FILE), root.join("previous-config.json")).unwrap();
        assert_eq!(access(root, None, None).unwrap(), local);
    }

    #[test]
    fn malformed_unreadable_or_invalid_configuration_never_selects_local() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let saved_path = catalog_path(root, &None).unwrap();
        access(root, None, Some((ID, None, create("本机")))).unwrap();
        let original = fs::read(&saved_path).unwrap();
        let config = root.join(CONFIG_FILE);
        for bytes in [
            b"broken".as_slice(),
            b"null",
            b"{}",
            br#"{"sourceProject":"","sourceExecutor":"","githubRepo":""}"#,
        ] {
            fs::write(&config, bytes).unwrap();
            assert!(access(root, None, None).is_err());
            assert!(access(root, None, Some((ID, Some(1), WorkViewChange::Archive))).is_err());
            assert_eq!(fs::read(&saved_path).unwrap(), original);
        }
        fs::rename(&config, root.join("broken-config.json")).unwrap();
        fs::create_dir(&config).unwrap();
        assert!(access(root, None, None).is_err());
    }

    #[test]
    fn invalid_or_misplaced_catalog_is_preserved_on_read_and_write() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        access(root, None, Some((ID, None, create("原文")))).unwrap();
        let path = catalog_path(root, &None).unwrap();
        let valid = fs::read(&path).unwrap();
        let mut wrong_digest: FileRecord = serde_json::from_slice(&valid).unwrap();
        wrong_digest.catalog.views[0].name.push('改');
        let mut wrong_schema: FileRecord = serde_json::from_slice(&valid).unwrap();
        wrong_schema.schema = 9;
        for damaged in [
            serde_json::to_vec(&wrong_digest).unwrap(),
            serde_json::to_vec(&wrong_schema).unwrap(),
            b"{".to_vec(),
        ] {
            fs::write(&path, &damaged).unwrap();
            assert!(access(root, None, None).is_err());
            assert!(access(root, None, Some((OTHER, None, create("新")))).is_err());
            assert_eq!(fs::read(&path).unwrap(), damaged);
        }
        let named = Some(binding());
        configure(root, named.as_ref().unwrap());
        fs::write(catalog_path(root, &named).unwrap(), valid).unwrap();
        assert!(access(root, named, None).is_err());
    }

    #[test]
    fn concurrent_edits_to_one_revision_have_one_winner_and_other_views_survive() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        access(root, None, Some((ID, None, create("原版")))).unwrap();
        access(root, None, Some((OTHER, None, create("保留")))).unwrap();
        let barrier = Barrier::new(2);
        let rename = |name: &str| {
            barrier.wait();
            access(
                root,
                None,
                Some((ID, Some(1), WorkViewChange::Rename { name: name.into() })),
            )
        };
        let (first, second) = std::thread::scope(|threads| {
            let one = threads.spawn(|| rename("甲"));
            let two = threads.spawn(|| rename("乙"));
            (one.join().unwrap(), two.join().unwrap())
        });
        assert_ne!(first.is_ok(), second.is_ok());
        let conflict = first.err().or_else(|| second.err()).unwrap();
        assert!(conflict.contains("版本冲突"));
        let catalog = access(root, None, None).unwrap();
        assert_eq!(catalog.revision, 3);
        assert_eq!(catalog.views[0].revision, 2);
        assert_eq!(catalog.views[1].name, "保留");
    }

    #[test]
    fn invalid_draft_or_incomplete_snapshot_cannot_replace_a_view() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let first = access(root, None, Some((ID, None, create("原文")))).unwrap();
        let incomplete =
            br#"{"kind":"update","snapshot":{"filter":"all","display":"list","query":""}}"#;
        assert!(serde_json::from_slice::<WorkViewChange>(incomplete).is_err());
        let mut draft = snapshot();
        draft.query = "a".repeat(4097);
        assert!(
            access(
                root,
                None,
                Some((ID, Some(1), WorkViewChange::Update { snapshot: draft }))
            )
            .is_err()
        );
        assert!(
            access(
                root,
                None,
                Some((ID, Some(1), WorkViewChange::Rename { name: "   ".into() }))
            )
            .is_err()
        );
        assert!(access(root, None, Some(("../other.json", None, create("越界")))).is_err());
        assert_eq!(access(root, None, None).unwrap(), first);
    }

    // This test runs a second copy of the Rust test harness with a fixture path.
    #[test]
    fn delivery_file_lock_blocks_an_independent_process() {
        const FIXTURE: &str = "AGENTTERM_SAVED_VIEW_TEST_CHILD_DIR";
        if let Some(dir) = std::env::var_os(FIXTURE) {
            let root = Path::new(&dir);
            assert!(
                access(root, None, Some((ID, None, create("竞争"))))
                    .unwrap_err()
                    .contains("正在更新")
            );
            println!("saved-view-child-observed-lock");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let path = journal::companion(&dir.path().join(CONFIG_FILE), ".lock");
        let guard = journal::lock(&path, true).unwrap();
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .arg("saved_work_views::tests::delivery_file_lock_blocks_an_independent_process")
            .arg("--nocapture")
            .env(FIXTURE, dir.path())
            .output()
            .unwrap();
        assert!(
            child.status.success(),
            "{}",
            String::from_utf8_lossy(&child.stderr)
        );
        assert!(String::from_utf8_lossy(&child.stdout).contains("saved-view-child-observed-lock"));
        drop(guard);
        assert!(access(dir.path(), None, None).unwrap().views.is_empty());
    }
}
