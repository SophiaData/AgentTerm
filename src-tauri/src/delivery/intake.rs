use super::{
    external::{ListedTask, Sources},
    model::{self, Db, Issue, PlanHistory, Registration, Source, Stage, Task, Workflow, transact},
    workspace,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, path::Path};

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Scan {
    pub slot: i64,
    pub binding: String,
    pub scope: String,
    executor_id: String,
    pub entries: Vec<Source>,
    #[serde(default)]
    pub parent_ids: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    pub collected_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub preview_issues: std::collections::BTreeMap<String, Vec<Issue>>,
    #[serde(default)]
    details: bool,
}

impl Scan {
    pub fn matches_scope(&self, db: &Db, binding: &str, scope: &str) -> bool {
        self.binding == binding
            && self.scope == scope
            && db
                .executor_id
                .as_ref()
                .is_none_or(|id| *id == self.executor_id)
    }

    pub fn valid_for(&self, db: &Db, binding: &str, scope: &str, slot: i64) -> bool {
        self.slot == slot && self.matches_scope(db, binding, scope)
    }

    pub fn reconciled(&self, db: &Db) -> bool {
        db.scanned_slot == Some(self.slot)
            && db.intake_scope == self.scope
            && db.reconciled_scan_at == self.collected_at
    }
}

pub(super) fn read_scan(path: &Path) -> Result<Option<Scan>, String> {
    model::read_json(path, crate::journal::HARD_READ_LIMIT)
}

#[cfg(test)]
pub(super) fn scan(path: &Path, api: &Sources<'_>, slot: i64) -> Result<(), String> {
    let previous = model::load_db(path)?;
    let snapshot = collect(&previous, api, slot)?;
    reconcile(path, api, snapshot)
}

pub(super) fn collect(previous: &Db, api: &Sources<'_>, slot: i64) -> Result<Scan, String> {
    let identity = api.identity()?;
    if previous
        .executor_id
        .as_ref()
        .is_some_and(|id| id != &identity.user_id)
    {
        return Err("Teambition 账户 ID 已变化，暂停接单并保留历史记录".into());
    }
    let entries = api.list(&identity)?;
    let (listed, preview_issues) = if api.config.preview_only {
        let ids = entries
            .iter()
            .map(|entry| entry.source.id.clone())
            .collect();
        (entries, api.issues(&ids)?)
    } else {
        let mut verified = Vec::new();
        let mut pending = Vec::new();
        for entry in &entries {
            let saved = previous.tasks.get(&entry.source.id).filter(|task| {
                task.flow
                    .as_ref()
                    .is_some_and(|flow| matches!(flow.stage, Stage::Released | Stage::Abandoned))
            });
            if let Some(task) = saved {
                verified.push(ListedTask {
                    source: task.source.clone(),
                    parent_id: entry.parent_id.clone(),
                });
            } else {
                pending.push(entry.source.id.as_str());
            }
        }
        for batch in pending.chunks(4) {
            verified.extend(api.sources(batch, &identity)?);
        }
        verified.sort_by(|a, b| a.source.id.cmp(&b.source.id));
        (verified, Default::default())
    };
    if (api.cancelled)() {
        return Err("Teambition 读取时段已结束，等待下个可执行时段".into());
    }
    let mut parent_ids = std::collections::BTreeMap::new();
    let entries = listed
        .into_iter()
        .map(|entry| {
            parent_ids.insert(entry.source.id.clone(), entry.parent_id);
            entry.source
        })
        .collect();
    Ok(Scan {
        slot,
        binding: api.config.identity()?,
        scope: api.config.intake_scope()?,
        executor_id: identity.user_id,
        entries,
        parent_ids,
        collected_at: None,
        preview_issues,
        details: true,
    })
}

pub(super) fn reconcile(path: &Path, api: &Sources<'_>, snapshot: Scan) -> Result<(), String> {
    let Scan {
        slot,
        scope,
        executor_id,
        entries,
        collected_at,
        details,
        ..
    } = snapshot;
    let ids: BTreeSet<_> = entries.iter().map(|source| source.id.clone()).collect();
    transact(path, |db| {
        if db.executor_id.as_ref().is_some_and(|id| id != &executor_id) {
            return Err("Teambition 账户 ID 已变化，暂停接单并保留历史记录".into());
        }
        db.executor_id = Some(executor_id);
        for task in db.tasks.values_mut() {
            task.eligible = ids.contains(&task.source.id);
        }
        for source in entries {
            let id = source.id.clone();
            let task = db.tasks.entry(id).or_insert_with(|| Task {
                source: source.clone(),
                eligible: true,
                known_issue_number: None,
                registration: Registration::Pending,
                registration_error: None,
                flow: None,
            });
            if details {
                refresh_source(task, source)?;
            }
        }
        Ok(())
    })?;
    let matched = api.issues(&ids)?;
    for id in &ids {
        if (api.cancelled)() {
            return Err("已进入暂停时段，未登记的任务保留待办".into());
        }
        let mut found = matched.get(id).cloned().unwrap_or_default();
        if let [issue] = found.as_mut_slice()
            && !issue.agentterm_owned
        {
            let state = model::load_db(path)?;
            let task = state.tasks.get(id).ok_or("接单记录不存在")?;
            if task
                .known_issue_number
                .is_none_or(|number| number == issue.number)
            {
                match api.claim_existing(&task.source, issue) {
                    Ok(linked) => *issue = linked,
                    Err(reason) => {
                        finish_registration(path, id, Err(reason))?;
                        continue;
                    }
                }
            }
        }
        let to_create = transact(path, |db| {
            let task = db.tasks.get_mut(id).ok_or("接单记录不存在")?;
            Ok(reconcile_issue(task, &found))
        })?;
        if let Some(source) = to_create {
            finish_registration(path, id, api.create(&source))?;
        }
    }
    transact(path, |db| {
        db.scanned_slot = Some(slot);
        db.intake_scope = scope;
        db.reconciled_scan_at = collected_at;
        Ok(())
    })
}

pub(super) fn refresh_source(task: &mut Task, source: Source) -> Result<(), String> {
    if model::json_digest(&task.source)? != model::json_digest(&source)? {
        if let Some(flow) = &mut task.flow
            && !matches!(
                flow.stage,
                Stage::Approved | Stage::Released | Stage::Abandoned
            )
        {
            restart_plan(flow, &task.source);
        }
        task.source = source;
    }
    Ok(())
}

fn finish_registration(path: &Path, id: &str, result: Result<Issue, String>) -> Result<(), String> {
    transact(path, |db| {
        let task = db.tasks.get_mut(id).ok_or("接单记录不存在")?;
        match result {
            Ok(issue) => {
                task.known_issue_number = Some(issue.number);
                task.registration = Registration::Linked { issue };
                task.registration_error = None;
            }
            Err(reason) => registration_problem(task, &reason),
        }
        Ok(())
    })
}

fn registration_problem(task: &mut Task, reason: &str) {
    task.registration = Registration::Ambiguous;
    task.registration_error = Some(reason.into());
}

pub(super) fn reconcile_issue(task: &mut Task, found: &[Issue]) -> Option<Source> {
    match found {
        [issue] => {
            if !issue.agentterm_owned
                || task
                    .known_issue_number
                    .is_some_and(|number| number != issue.number)
            {
                registration_problem(task, "找到的 Issue 与已记录的归属或编号不一致");
            } else {
                task.known_issue_number = Some(issue.number);
                task.registration = Registration::Linked {
                    issue: issue.clone(),
                };
                task.registration_error = None;
            }
        }
        [] if matches!(task.registration, Registration::Pending) => {
            task.registration = Registration::Posting;
            return Some(task.source.clone());
        }
        [] if task.registration_error.is_some() => task.registration = Registration::Ambiguous,
        [] => registration_problem(task, "尚未找到此前登记的 Issue，保留记录以防重复创建"),
        _ => registration_problem(task, "同一 Teambition 子任务匹配到多张 Issue"),
    }
    None
}

pub(super) fn restart_plan(flow: &mut Workflow, previous: &Source) {
    if let Some(plan) = &flow.plan
        && let Ok(version) = flow.plan_version(previous)
        && flow
            .prior_plans
            .iter()
            .all(|saved| saved.version != version)
    {
        flow.prior_plans.push(PlanHistory {
            version,
            plan: plan.clone(),
            approval: flow.plan_approval.clone(),
            project_context: flow.project_context.clone(),
        });
    }
    // Evidence for an unresolved process must be reconciled against the plan
    // it actually used before another stage can start.
    if flow
        .attempts
        .last()
        .is_some_and(|attempt| attempt.outcome.unresolved())
    {
        flow.hold = Some("需求已变更且旧执行结果待核实，已暂停原单".into());
    } else {
        flow.plan = None;
        flow.plan_base = None;
        flow.project_context = None;
        flow.stage = Stage::Plan;
        flow.done_items.clear();
        flow.item = None;
        flow.feedback = Some("原任务需求已变更，请根据当前工作树重新制定方案".into());
    }
    flow.plan_approval = None;
    flow.invalidate_checks();
    flow.revision += 1;
}

pub(super) fn verify_link(api: &Sources<'_>, task: &Task) -> Result<(), String> {
    let ids = BTreeSet::from([task.source.id.clone()]);
    let matches = api.issues(&ids)?;
    let issue = task.issue()?;
    if !matches.get(&task.source.id).is_some_and(|found| {
        found.len() == 1 && found[0].number == issue.number && found[0].agentterm_owned
    }) {
        return Err("关联 Issue 缺失、存在重复或已更换，需先核实".into());
    }
    Ok(())
}

pub(super) fn worktree_path(root: &Path, id: &str) -> std::path::PathBuf {
    root.join("agentterm-delivery-worktrees").join(id)
}

pub(super) fn initialize_task(
    root: &Path,
    config: &model::Config,
    project: &Path,
    project_id: String,
    task: &Task,
) -> Result<Workflow, String> {
    let base = workspace::base(project, config)?;
    let path = worktree_path(root, &task.id());
    Workflow::new(config, project_id, base, path)
}
