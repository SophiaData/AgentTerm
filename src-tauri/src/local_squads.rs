use std::collections::HashSet;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Manager};

use crate::{journal, tools};

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Squad {
    id: String,
    name: String,
    member_tool_ids: Vec<String>,
    lead_tool_id: String,
    revision: u32,
    #[serde(default, skip_serializing_if = "is_false")]
    archived: bool,
}

fn is_false(value: &bool) -> bool {
    !value
}

#[derive(Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SquadRoster {
    revision: u32,
    squads: Vec<Squad>,
}

impl SquadRoster {
    fn active(mut self) -> Self {
        self.squads.retain(|squad| !squad.archived);
        self
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Record {
    schema: u32,
    roster: SquadRoster,
    sha256: String,
}

fn unavailable(error: std::io::Error) -> String {
    format!("本机小队存储读写失败：{error}")
}

fn corrupt() -> String {
    "小队配置格式、版本或校验值异常，已保留原文件。".into()
}

fn digest(roster: &SquadRoster) -> Result<String, String> {
    let bytes = serde_json::to_vec(roster).map_err(|_| corrupt())?;
    Ok(format!("{:x}", Sha256::digest(bytes)))
}

fn valid_id(id: &str) -> bool {
    id.strip_prefix("squad-").is_some_and(|part| {
        part.len() == 36
            && part.bytes().enumerate().all(|(i, byte)| {
                if matches!(i, 8 | 13 | 18 | 23) {
                    byte == b'-'
                } else {
                    byte.is_ascii_hexdigit()
                }
            })
    })
}

fn validate(squad: &Squad) -> Result<(), String> {
    if !valid_id(&squad.id) {
        return Err("小队标识无效".into());
    }
    if squad.name.is_empty()
        || squad.name.trim() != squad.name
        || squad.name.chars().count() > 80
        || squad.name.chars().any(char::is_control)
    {
        return Err("小队名称须为 1 至 80 个字符".into());
    }
    let mut seen = HashSet::new();
    for id in &squad.member_tool_ids {
        if id.is_empty() || id.len() > 128 || id.chars().any(char::is_control) || !seen.insert(id) {
            return Err("小队成员标识无效或重复".into());
        }
    }
    if !seen.contains(&squad.lead_tool_id) {
        return Err("请从小队成员中选择负责人".into());
    }
    Ok(())
}

fn load(path: &Path) -> Result<SquadRoster, String> {
    if !journal::regular_or_missing(path).map_err(unavailable)? {
        return Ok(SquadRoster {
            revision: 0,
            squads: Vec::new(),
        });
    }
    let bytes = journal::read_bytes(path, journal::HARD_READ_LIMIT).map_err(unavailable)?;
    let record: Record = serde_json::from_slice(&bytes).map_err(|_| corrupt())?;
    if record.schema != 1 || record.sha256 != digest(&record.roster)? || record.roster.revision == 0
    {
        return Err(corrupt());
    }
    let mut ids = HashSet::new();
    for squad in &record.roster.squads {
        if squad.revision == 0 || squad.revision > record.roster.revision || !ids.insert(&squad.id)
        {
            return Err(corrupt());
        }
        validate(squad).map_err(|_| corrupt())?;
    }
    Ok(record.roster)
}

fn lock(path: &Path) -> Result<journal::JournalLock, String> {
    let lock_path = journal::companion(path, ".lock");
    journal::regular_or_missing(&lock_path).map_err(unavailable)?;
    journal::lock_with_retry(&lock_path, true).map_err(|_| "无法锁定小队配置，请重新读取。".into())
}

fn list(path: &Path) -> Result<SquadRoster, String> {
    let _guard = lock(path)?;
    Ok(load(path)?.active())
}

fn update(
    path: &Path,
    apply: impl FnOnce(&mut SquadRoster) -> Result<bool, String>,
) -> Result<SquadRoster, String> {
    let _guard = lock(path)?;
    let mut roster = load(path)?;
    if !apply(&mut roster)? {
        return Ok(roster.active());
    }
    roster.revision = roster.revision.checked_add(1).ok_or("小队配置版本已耗尽")?;
    let record = Record {
        schema: 1,
        sha256: digest(&roster)?,
        roster,
    };
    let bytes = serde_json::to_vec(&record).map_err(|_| corrupt())?;
    if bytes.len() as u64 > journal::HARD_READ_LIMIT {
        return Err("小队配置超出容量上限".into());
    }
    let parent = path.parent().ok_or("小队配置目录无效")?;
    let mut candidate = tempfile::NamedTempFile::new_in(parent).map_err(unavailable)?;
    candidate.write_all(&bytes).map_err(unavailable)?;
    candidate.as_file().sync_all().map_err(unavailable)?;
    candidate
        .persist(path)
        .map_err(|_| "无法确认小队配置已写入，请重新读取。")?;
    journal::sync_parent(path).map_err(unavailable)?;
    Ok(record.roster.active())
}

fn conflict() -> String {
    "小队已在其他窗口变更，请重新读取后核对。".into()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SquadDraft {
    id: String,
    name: String,
    member_tool_ids: Vec<String>,
    lead_tool_id: String,
}

fn save(
    path: &Path,
    draft: SquadDraft,
    expected: Option<u32>,
    available: impl Fn(&str) -> bool,
) -> Result<SquadRoster, String> {
    update(path, |roster| {
        let previous = roster.squads.iter().position(|squad| squad.id == draft.id);
        let mut next = Squad {
            id: draft.id,
            name: draft.name.trim().into(),
            member_tool_ids: draft.member_tool_ids,
            lead_tool_id: draft.lead_tool_id,
            revision: 1,
            archived: false,
        };
        next.member_tool_ids.sort();
        validate(&next)?;
        let old = previous.map(|i| &roster.squads[i]);
        if let Some(current) = old {
            if current.archived {
                return Err(conflict());
            }
            next.revision = current.revision;
            // Accept a retry after a lost receipt only for the same payload and revision.
            if next == *current
                && (expected == Some(current.revision)
                    || expected.unwrap_or_default().checked_add(1) == Some(current.revision))
            {
                return Ok(false);
            }
        }
        if old.map(|squad| squad.revision) != expected {
            return Err(conflict());
        }
        for id in &next.member_tool_ids {
            let retained = old.is_some_and(|squad| squad.member_tool_ids.contains(id));
            let new_lead =
                id == &next.lead_tool_id && old.map(|squad| &squad.lead_tool_id) != Some(id);
            if (!retained || new_lead) && !available(id) {
                return Err(format!("成员工具 {id} 当前不可用，请重新选择。"));
            }
        }
        if let Some(index) = previous {
            next.revision = roster.squads[index]
                .revision
                .checked_add(1)
                .ok_or("小队版本已耗尽")?;
            roster.squads[index] = next;
        } else {
            roster.squads.push(next);
        }
        Ok(true)
    })
}

fn dissolve(path: &Path, id: &str, expected: u32, confirmed: bool) -> Result<SquadRoster, String> {
    if !confirmed {
        return Err("请先确认解散小队".into());
    }
    update(path, |roster| {
        let squad = roster
            .squads
            .iter_mut()
            .find(|squad| squad.id == id && squad.revision == expected)
            .ok_or_else(conflict)?;
        if squad.archived {
            return Ok(false);
        }
        // Retain the id so a delayed create retry cannot resurrect a dissolved squad.
        squad.archived = true;
        Ok(true)
    })
}

fn store_path(app: &AppHandle) -> Result<PathBuf, String> {
    app.path()
        .local_data_dir()
        .map(|dir| dir.join("agentterm-local-squads.json"))
        .map_err(|_| "无法定位本机小队目录".into())
}

#[tauri::command(async)]
pub fn list_local_squads(app: AppHandle) -> Result<SquadRoster, String> {
    list(&store_path(&app)?)
}

#[tauri::command(async)]
pub fn save_local_squad(
    app: AppHandle,
    draft: SquadDraft,
    expected_revision: Option<u32>,
) -> Result<SquadRoster, String> {
    let path = store_path(&app)?;
    let dirs = tools::candidate_search_dirs();
    save(&path, draft, expected_revision, |id| {
        tools::TOOL_DEFINITIONS
            .iter()
            .find(|tool| tool.id == id)
            .is_some_and(|tool| {
                matches!(
                    tools::resolve_binary(tool.binaries, &dirs),
                    tools::ResolveResult::Found(_)
                )
            })
    })
}

#[tauri::command(async)]
pub fn dissolve_local_squad(
    app: AppHandle,
    id: String,
    expected_revision: u32,
    confirmed: bool,
) -> Result<SquadRoster, String> {
    dissolve(&store_path(&app)?, &id, expected_revision, confirmed)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "squad-00000000-0000-4000-8000-000000000001";
    const OTHER: &str = "squad-00000000-0000-4000-8000-000000000002";

    fn draft(id: &str, name: &str) -> SquadDraft {
        SquadDraft {
            id: id.into(),
            name: name.into(),
            member_tool_ids: vec!["dsh".into(), "codex".into()],
            lead_tool_id: "dsh".into(),
        }
    }

    #[test]
    fn reopen_retry_edit_and_confirmed_dissolution() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("squads.json");
        let first = save(&path, draft(ID, "一队"), None, |_| true).unwrap();
        assert_eq!(first, list(&path).unwrap());
        assert_eq!(
            first,
            save(&path, draft(ID, "一队"), None, |_| false).unwrap()
        );
        save(&path, draft(OTHER, "二队"), None, |_| true).unwrap();
        let edited = save(&path, draft(ID, "改名"), Some(1), |_| false).unwrap();
        assert_eq!(edited.squads.len(), 2);
        assert!(save(&path, draft(ID, "旧写"), Some(1), |_| true).is_err());
        assert!(dissolve(&path, ID, 1, true).is_err());
        assert!(dissolve(&path, ID, 2, false).is_err());
        assert_eq!(list(&path).unwrap(), edited);
        let left = dissolve(&path, ID, 2, true).unwrap();
        assert_eq!(left.squads[0].id, OTHER);
        assert_eq!(left, list(&path).unwrap());
        assert!(save(&path, draft(ID, "一队"), None, |_| true).is_err());
    }

    #[test]
    fn members_and_lead_must_be_real_and_corruption_is_preserved() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("squads.json");
        assert!(save(&path, draft(ID, "一队"), None, |id| id == "codex").is_err());
        let mut invalid = draft(ID, "一队");
        invalid.lead_tool_id = "unknown".into();
        assert!(save(&path, invalid, None, |_| true).is_err());
        let mut duplicate = draft(ID, "一队");
        duplicate.member_tool_ids.push("dsh".into());
        assert!(save(&path, duplicate, None, |_| true).is_err());
        assert!(!path.exists());
        let saved = save(&path, draft(ID, "一队"), None, |_| true).unwrap();
        let mut changed = draft(ID, "改名");
        changed.lead_tool_id = "codex".into();
        assert!(save(&path, changed, Some(1), |_| false).is_err());
        assert_eq!(saved, load(&path).unwrap());
        let damaged = std::fs::read_to_string(&path)
            .unwrap()
            .replace("一队", "二队");
        std::fs::write(&path, &damaged).unwrap();
        assert!(save(&path, draft(OTHER, "二队"), None, |_| true).is_err());
        assert_eq!(std::fs::read_to_string(path).unwrap(), damaged);
    }

    #[test]
    fn overlapping_creations_do_not_lose_an_unrelated_squad() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("squads.json");
        let barrier = std::sync::Barrier::new(2);
        std::thread::scope(|scope| {
            for id in [ID, OTHER] {
                let path = &path;
                let barrier = &barrier;
                scope.spawn(move || {
                    barrier.wait();
                    save(path, draft(id, "本机小队"), None, |_| true).unwrap();
                });
            }
        });
        let roster = load(&path).unwrap();
        assert_eq!((roster.revision, roster.squads.len()), (2, 2));
    }
}
