use super::{
    external::Sources,
    model::{self, Db, Issue, PlanHistory, Registration, Source, Stage, Task, Workflow, transact},
    workspace,
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, path::Path};

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Scan {
    pub slot: i64,
    pub binding: String,
    pub scope: String,
    executor_id: String,
    entries: Vec<Source>,
}

impl Scan {
    pub fn valid_for(&self, db: &Db, binding: &str, scope: &str, slot: i64) -> bool {
        self.binding == binding
            && self.scope == scope
            && self.slot == slot
            && db
                .executor_id
                .as_ref()
                .is_none_or(|id| *id == self.executor_id)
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
    let ids = api.eligible_ids(&identity)?;
    let mut entries = Vec::new();
    for id in &ids {
        if let Some(source) = previous
            .tasks
            .get(id)
            .filter(|task| {
                task.flow
                    .as_ref()
                    .is_some_and(|flow| matches!(flow.stage, Stage::Released | Stage::Abandoned))
            })
            .map(|task| task.source.clone())
        {
            entries.push(source);
        } else if let Some(source) = api.source(id, &identity)? {
            entries.push(source);
        }
    }
    if (api.cancelled)() {
        return Err("Teambition 读取时段已结束，等待下个可执行时段".into());
    }
    Ok(Scan {
        slot,
        binding: api.config.identity()?,
        scope: api.config.intake_scope()?,
        executor_id: identity.user_id,
        entries,
    })
}

pub(super) fn reconcile(path: &Path, api: &Sources<'_>, snapshot: Scan) -> Result<(), String> {
    let Scan {
        slot,
        scope,
        executor_id,
        entries,
        ..
    } = snapshot;
    let actual_ids: BTreeSet<_> = entries.iter().map(|source| source.id.clone()).collect();
    transact(path, |db| {
        if db.executor_id.as_ref().is_some_and(|id| id != &executor_id) {
            return Err("Teambition 账户 ID 已变化，暂停接单并保留历史记录".into());
        }
        db.executor_id = Some(executor_id);
        for task in db.tasks.values_mut() {
            task.eligible = actual_ids.contains(&task.source.id);
        }
        for source in entries {
            let id = source.id.clone();
            let task = db.tasks.entry(id).or_insert_with(|| Task {
                source: source.clone(),
                eligible: true,
                known_issue_number: None,
                registration: Registration::Pending,
                flow: None,
            });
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
        }
        Ok(())
    })?;
    let matched = api.issues(&actual_ids)?;
    for id in &actual_ids {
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
                *issue = api.claim_existing(&task.source, issue)?;
            }
        }
        let to_create = transact(path, |db| {
            let task = db.tasks.get_mut(id).ok_or("接单记录不存在")?;
            Ok(reconcile_issue(task, &found))
        })?;
        if let Some(source) = to_create {
            let result = api.create(&source);
            transact(path, |db| {
                let task = db.tasks.get_mut(id).ok_or("接单记录不存在")?;
                task.registration = match &result {
                    Ok(issue) => {
                        task.known_issue_number = Some(issue.number);
                        Registration::Linked {
                            issue: issue.clone(),
                        }
                    }
                    Err(_) => Registration::Ambiguous,
                };
                Ok(())
            })?;
        }
    }
    transact(path, |db| {
        db.scanned_slot = Some(slot);
        db.intake_scope = scope;
        Ok(())
    })
}

pub(super) fn reconcile_issue(task: &mut Task, found: &[Issue]) -> Option<Source> {
    match found {
        [issue] => {
            if !issue.agentterm_owned
                || task
                    .known_issue_number
                    .is_some_and(|number| number != issue.number)
            {
                task.registration = Registration::Ambiguous;
            } else {
                task.known_issue_number = Some(issue.number);
                task.registration = Registration::Linked {
                    issue: issue.clone(),
                };
            }
        }
        [] if matches!(task.registration, Registration::Pending) => {
            task.registration = Registration::Posting;
            return Some(task.source.clone());
        }
        _ => task.registration = Registration::Ambiguous,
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
