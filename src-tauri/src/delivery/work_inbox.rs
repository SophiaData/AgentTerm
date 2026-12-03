//! Device-local work notifications, stored separately from all delivery and execution records.
use super::{Delivery, DeliveryView, Occupancy, TaskView, model, submissions};
use crate::{journal, task_commands::TaskLedgerState};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};
use tauri::Emitter;

const FILE: &str = "agentterm-work-inbox.json";
const CHANGED: &str = "work-inbox-changed";
const CONFLICT: &str = "通知已变化，请重新读取后再操作";
const MAX_DATE_MS: i64 = 8_640_000_000_000_000;
const MAX_JS_INT: u64 = (1 << 53) - 1;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Reason {
    category: Category,
    object_id: String,
    kind: String,
    evidence: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Category {
    Delivery,
    Submission,
    Local,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Notice {
    id: String,
    revision: u64,
    reason: Reason,
    target_id: String,
    title: String,
    message: String,
    created_at_ms: i64,
    updated_at_ms: i64,
    read: bool,
    archived: bool,
    snoozed_until_ms: Option<i64>,
    current: bool,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Scope {
    revision: u64,
    notices: BTreeMap<String, Notice>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Book {
    schema: u8,
    scopes: BTreeMap<String, Scope>,
}

impl Default for Book {
    fn default() -> Self {
        Self {
            schema: 1,
            scopes: BTreeMap::new(),
        }
    }
}

fn id_for(scope: &str, reason: &Reason) -> Result<String, String> {
    model::json_digest(&(scope, reason))
}

fn digest(id: &str) -> bool {
    id.len() == 64
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn check_book(book: &Book) -> Result<(), String> {
    if book.schema != 1 {
        return Err("收件箱账本版本未知".into());
    }
    for (key, scope) in &book.scopes {
        let newest = scope
            .notices
            .values()
            .map(|row| row.revision)
            .max()
            .unwrap_or(0);
        if (key != "local" && !digest(key))
            || scope.revision > MAX_JS_INT
            || newest != scope.revision
        {
            return Err("收件箱来源或版本损坏".into());
        }
        for (id, row) in &scope.notices {
            if id != &row.id
                || &id_for(key, &row.reason)? != id
                || row.revision == 0
                || row.revision > scope.revision
                || (row.target_id != row.reason.object_id
                    && (row.reason.category != Category::Submission
                        || !model::tb_id(&row.target_id)))
                || row.title.trim().is_empty()
                || row.message.trim().is_empty()
                || row.reason.object_id.trim().is_empty()
                || row.reason.kind.is_empty()
                || !digest(&row.reason.evidence)
                || !(1..=MAX_DATE_MS).contains(&row.created_at_ms)
                || !(row.created_at_ms..=MAX_DATE_MS).contains(&row.updated_at_ms)
                || (row.archived && row.snoozed_until_ms.is_some())
                || row
                    .snoozed_until_ms
                    .is_some_and(|t| !(1..=MAX_DATE_MS).contains(&t))
            {
                return Err("收件箱通知记录损坏".into());
            }
        }
    }
    Ok(())
}

fn next_revision(revision: &mut u64) -> Result<u64, String> {
    if *revision >= MAX_JS_INT {
        return Err("收件箱版本已达上限".into());
    }
    *revision += 1;
    Ok(*revision)
}

struct Observation {
    reason: Reason,
    title: String,
    message: String,
}

impl Observation {
    fn new(
        category: Category,
        id: &str,
        kind: &str,
        evidence: String,
        title: &str,
        message: &str,
    ) -> Result<Self, String> {
        if id.trim().is_empty() || title.trim().is_empty() {
            return Err("通知来源缺少任务标识或标题".into());
        }
        Ok(Self {
            reason: Reason {
                category,
                object_id: id.into(),
                kind: kind.into(),
                evidence,
            },
            title: title.into(),
            message: message.into(),
        })
    }
}

struct Observed {
    scope: String,
    delivery_ok: bool,
    submission_ok: bool,
    local_ok: bool,
    items: Vec<Observation>,
    targets: BTreeMap<String, String>,
    warning: Option<String>,
}

impl Observed {
    fn complete(&self, category: Category) -> bool {
        match category {
            Category::Delivery => self.delivery_ok,
            Category::Submission => self.submission_ok,
            Category::Local => self.local_ok,
        }
    }
}

fn task_reasons(
    entry: &TaskView,
    active: bool,
    recovery: bool,
    out: &mut Vec<Observation>,
) -> Result<(), String> {
    use model::{Outcome, Registration, Stage};
    let task = &entry.task;
    let title = &task.source.title;
    let mut add = |kind: &str, evidence: String, text: &str| -> Result<(), String> {
        out.push(Observation::new(
            Category::Delivery,
            &entry.id,
            kind,
            evidence,
            title,
            text,
        )?);
        Ok(())
    };
    let generation = task.flow.as_ref().map(|flow| flow.generation);
    if let Some(flow) = &task.flow
        && matches!(flow.stage, Stage::Released | Stage::Abandoned)
    {
        return Ok(());
    }
    if !task.eligible {
        add(
            "ineligible",
            model::json_digest(&generation)?,
            "原单已移出接单范围",
        )?;
    }
    if let Some(error) = &task.registration_error {
        add(
            "registration",
            model::json_digest(&(generation, error))?,
            "Issue 登记异常",
        )?;
    } else if matches!(task.registration, Registration::Ambiguous) {
        add(
            "registration",
            model::json_digest(&(generation, "ambiguous"))?,
            "原单匹配到多张 Issue",
        )?;
    }
    let Some(flow) = &task.flow else {
        return Ok(());
    };
    if active && recovery {
        add(
            "recovery",
            model::json_digest(&flow.generation)?,
            "当前执行待核实",
        )?;
    }
    // The delivery engine runs one step at a time. Older attempts belong to its history.
    let failure = flow.attempts.last().and_then(|attempt| {
        let label = match attempt.outcome {
            Outcome::Failed => "失败",
            Outcome::Interrupted => "中断",
            Outcome::Uncertain => "待核实",
            _ => return None,
        };
        let same_step = match flow.stage {
            Stage::Plan => attempt.step == "plan",
            Stage::Build => flow
                .item
                .as_deref()
                .is_some_and(|id| attempt.step.strip_prefix("build-") == Some(id)),
            Stage::Unit => attempt.step == "unit",
            Stage::Review => attempt.step == "review",
            Stage::Integration => attempt.step == "integration",
            _ => false,
        };
        (same_step || attempt.outcome == Outcome::Uncertain).then_some((attempt, label))
    });
    if let Some(hold) = &flow.hold
        && failure.is_none()
    {
        add(
            "hold",
            model::json_digest(&(flow.generation, hold))?,
            "执行已挂起",
        )?;
    }
    if active && !recovery && flow.hold.is_none() {
        let approval = match flow.stage {
            Stage::PlanApproval => entry
                .plan_version
                .as_deref()
                .map(|v| ("planApproval", v, "方案等待确认")),
            Stage::ReleaseApproval => Some(("releaseApproval", flow.head.as_str(), "上线等待审批")),
            Stage::Approved => Some(("publication", flow.head.as_str(), "等待填写发布回执")),
            _ => None,
        };
        if let Some((kind, version, message)) = approval {
            if version.is_empty() {
                return Err("审批记录缺少目标版本".into());
            }
            add(
                kind,
                model::json_digest(&(flow.generation, version))?,
                message,
            )?;
        } else if matches!(flow.stage, Stage::PlanApproval) {
            return Err("方案审批缺少版本".into());
        }
    }
    if let Some((attempt, label)) = failure {
        let hold = if flow.hold.is_some() {
            "，执行已挂起"
        } else {
            ""
        };
        add(
            "attempt",
            model::json_digest(&(
                flow.generation,
                &attempt.step,
                attempt.number,
                &attempt.timestamp,
                &attempt.outcome,
            ))?,
            &format!("{} · 第 {} 轮{label}{hold}", attempt.step, attempt.number),
        )?;
    }
    Ok(())
}

fn local_reason(task: &Occupancy) -> Result<Option<Observation>, String> {
    if task.managed {
        return Ok(None);
    }
    let (kind, text) = if task.recovery_required {
        ("recovery", "本地执行待核实")
    } else {
        match task.phase {
            "waitingInput" => ("input", "本地任务等待确认"),
            "waitingApproval" => ("approval", "本地任务等待授权"),
            "recoveryRequired" => ("recovery", "本地执行待核实"),
            _ => return Ok(None),
        }
    };
    let target = format!("local:{}:{}", task.generation, task.task_id);
    let title = task
        .title
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("本地任务");
    Observation::new(
        Category::Local,
        &target,
        kind,
        model::json_digest(&task.generation)?,
        title,
        text,
    )
    .map(Some)
}

fn observe(view: &DeliveryView) -> Result<Observed, String> {
    if let Some(error) = &view.config_error {
        return Err(format!("收件来源读取失败：{error}"));
    }
    let scope = view.workspace_scope.clone().ok_or("无法核实当前收件来源")?;
    let delivery_ok =
        view.error.is_none() && view.scan_error.is_none() && view.ledger_error.is_none();
    let submission_ok =
        view.submission_error.is_none() && (view.settings.is_none() || view.submissions.is_some());
    let local_ok = view.ledger_error.is_none();
    let mut warnings: Vec<&str> = [
        &view.error,
        &view.scan_error,
        &view.ledger_error,
        &view.submission_error,
    ]
    .into_iter()
    .filter_map(|err| err.as_deref())
    .collect();
    if !submission_ok && view.submission_error.is_none() {
        warnings.push("任务登记来源不可读");
    }
    let mut found = Observed {
        scope,
        delivery_ok,
        submission_ok,
        local_ok,
        items: Vec::new(),
        targets: BTreeMap::new(),
        warning: (!warnings.is_empty()).then(|| warnings.join(" · ")),
    };
    let recover = view
        .occupancy
        .as_ref()
        .is_some_and(|task| task.recovery_required);
    let mut scanned = BTreeSet::new();
    if view.settings.is_some() {
        for (entry, active) in view
            .active
            .iter()
            .map(|e| (e, true))
            .chain(view.entries.iter().map(|e| (e, false)))
        {
            scanned.insert(entry.id.as_str());
            task_reasons(entry, active, recover, &mut found.items)?;
        }
    }
    if local_ok
        && let Some(task) = &view.occupancy
        && let Some(item) = local_reason(task)?
    {
        found.items.push(item);
    }
    if let Some(inbox) = &view.submissions {
        if inbox.context != found.scope {
            return Err("登记来源与收件箱不匹配".into());
        }
        let now = Utc::now();
        for entry in &inbox.entries {
            let id = format!("submission:{}", entry.input.id);
            if let Some(target) = &entry.task_id
                && scanned.contains(target.as_str())
            {
                found.targets.insert(id.clone(), target.clone());
            }
            if let Some(item) = submission_reason(entry, &id, now)? {
                found.items.push(item);
            }
        }
    }
    Ok(found)
}

fn submission_reason(
    entry: &submissions::Entry,
    id: &str,
    now: chrono::DateTime<Utc>,
) -> Result<Option<Observation>, String> {
    use submissions::Status;
    let message = match entry.status {
        Status::Registered => return Ok(None),
        Status::Sending
            if entry.attempts >= model::TRIES && entry.retry_at.is_some_and(|at| at <= now) =>
        {
            "登记已到重试上限，创建回执待核实"
        }
        Status::Sending => return Ok(None),
        _ if entry.attempts >= model::TRIES => "登记已挂起，需核对原请求",
        Status::Uncertain => "登记回执待核实",
        Status::Pending if entry.attempts > 0 && entry.error.is_some() => "任务登记失败，等待重试",
        Status::Pending => return Ok(None),
    };
    Observation::new(
        Category::Submission,
        id,
        "submission",
        model::json_digest(&(entry.status, entry.attempts, entry.updated_at, &entry.error))?,
        &entry.input.title,
        message,
    )
    .map(Some)
}

fn reconcile(scope: &mut Scope, obs: &Observed, now: i64) -> Result<(), String> {
    let mut present = BTreeSet::new();
    for item in &obs.items {
        let id = id_for(&obs.scope, &item.reason)?;
        present.insert(id.clone());
        if let Some(row) = scope.notices.get(&id)
            && row.current
            && row.title == item.title
            && row.message == item.message
        {
            continue;
        }
        let revision = next_revision(&mut scope.revision)?;
        if let Some(row) = scope.notices.get_mut(&id) {
            if !row.current {
                row.read = false;
                row.archived = false;
                row.snoozed_until_ms = None;
                row.updated_at_ms = now.max(row.updated_at_ms);
            }
            row.current = true;
            row.title.clone_from(&item.title);
            row.message.clone_from(&item.message);
            row.revision = revision;
        } else {
            scope.notices.insert(
                id.clone(),
                Notice {
                    id,
                    revision,
                    reason: item.reason.clone(),
                    target_id: item.reason.object_id.clone(),
                    title: item.title.clone(),
                    message: item.message.clone(),
                    created_at_ms: now,
                    updated_at_ms: now,
                    read: false,
                    archived: false,
                    snoozed_until_ms: None,
                    current: true,
                },
            );
        }
    }
    // Absence means resolved only for a successfully read source.
    for row in scope.notices.values_mut() {
        let resolved =
            row.current && obs.complete(row.reason.category) && !present.contains(&row.id);
        let target = obs
            .targets
            .get(&row.reason.object_id)
            .filter(|target| *target != &row.target_id);
        if !resolved && target.is_none() {
            continue;
        }
        if resolved {
            row.current = false;
        }
        if let Some(target) = target {
            row.target_id.clone_from(target);
        }
        row.revision = next_revision(&mut scope.revision)?;
    }
    Ok(())
}

fn wake(scope: &mut Scope, now: i64) -> Result<(), String> {
    for row in scope.notices.values_mut() {
        if row.snoozed_until_ms.is_some_and(|until| until <= now) {
            row.snoozed_until_ms = None;
            row.updated_at_ms = now.max(row.updated_at_ms);
            row.read = false;
            row.revision = next_revision(&mut scope.revision)?;
        }
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Request {
    id: String,
    expected_revision: u64,
    action: Action,
    until_ms: Option<i64>,
}
#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
enum Action {
    Read,
    Unread,
    Snooze,
    Unsnooze,
    Archive,
    Restore,
}

fn mutate(scope: &mut Scope, req: &Request, now: i64) -> Result<(), String> {
    let row = scope.notices.get(&req.id).ok_or(CONFLICT)?;
    if row.revision != req.expected_revision {
        return Err(CONFLICT.into());
    }
    if !matches!(req.action, Action::Snooze) && req.until_ms.is_some() {
        return Err("操作不接受延后时间".into());
    }
    let mut next = row.clone();
    match req.action {
        Action::Read => next.read = true,
        Action::Unread => next.read = false,
        Action::Archive => {
            next.archived = true;
            next.snoozed_until_ms = None;
        }
        Action::Restore if next.archived => {
            next.archived = false;
            next.updated_at_ms = now.max(next.updated_at_ms);
        }
        Action::Snooze if !next.archived => {
            let until = req
                .until_ms
                .filter(|time| *time > now && *time <= MAX_DATE_MS)
                .ok_or("延后时间超出可用范围")?;
            next.snoozed_until_ms = Some(until);
        }
        Action::Unsnooze if next.snoozed_until_ms.is_some() => {
            next.snoozed_until_ms = None;
            next.updated_at_ms = now.max(next.updated_at_ms);
        }
        _ => return Err(CONFLICT.into()),
    }
    if (next.read, next.archived, next.snoozed_until_ms)
        == (row.read, row.archived, row.snoozed_until_ms)
    {
        return Ok(());
    }
    next.revision = next_revision(&mut scope.revision)?;
    scope.notices.insert(req.id.clone(), next);
    Ok(())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct InboxView {
    scope: String,
    revision: u64,
    notices: Vec<Notice>,
    source_error: Option<String>,
}

struct Transaction {
    view: Option<InboxView>,
    changed: bool,
    action: Result<(), String>,
}

impl Transaction {
    fn response(self) -> Result<InboxView, String> {
        self.action?;
        self.view.ok_or_else(|| "未取得收件箱回执".into())
    }
}

fn transact(
    root: &Path,
    expected: Option<&str>,
    source: impl FnOnce() -> Result<Observed, String>,
    request: Option<&Request>,
    clock: impl FnOnce() -> i64,
) -> Result<Transaction, String> {
    let path = root.join(FILE);
    let _lock = journal::lock_with_retry(&journal::companion(&path, ".lock"), true)
        .map_err(|_| "收件箱账本正被占用或不可写")?;
    let saved: Option<Book> = model::read_json(&path, journal::HARD_READ_LIMIT)
        .map_err(|err| format!("收件箱账本读取失败：{err}"))?;
    let mut book = saved.unwrap_or_default();
    check_book(&book)?;
    let obs = source()?;
    if expected.is_some_and(|id| id != obs.scope) {
        return Err("收件来源已变更，请重新读取".into());
    }
    let now = clock();
    let scoped = book.scopes.entry(obs.scope.clone()).or_default();
    let before = scoped.revision;
    reconcile(scoped, &obs, now)?;
    wake(scoped, now)?;
    let action = request.map_or(Ok(()), |req| mutate(scoped, req, now));
    let changed = scoped.revision != before;
    let result = expected.map(|_| {
        let mut notices: Vec<_> = scoped.notices.values().cloned().collect();
        notices.sort_by(|a, b| {
            b.updated_at_ms
                .cmp(&a.updated_at_ms)
                .then_with(|| b.current.cmp(&a.current))
                .then_with(|| b.revision.cmp(&a.revision))
        });
        InboxView {
            scope: obs.scope,
            revision: scoped.revision,
            notices,
            source_error: obs.warning,
        }
    });
    if changed {
        model::write_json(&path, &book).map_err(|err| format!("收件箱保存失败：{err}"))?;
    }
    // A stale user action must not roll back a newer captured fact or an elapsed snooze.
    Ok(Transaction {
        view: result,
        changed,
        action,
    })
}

fn run(
    delivery: &Delivery,
    ledger: &TaskLedgerState,
    scope: Option<&str>,
    request: Option<&Request>,
) -> Result<Transaction, String> {
    transact(
        delivery.root()?,
        scope,
        || observe(&delivery.view(ledger)?),
        request,
        || Utc::now().timestamp_millis(),
    )
}

pub(crate) fn capture(delivery: &Delivery, ledger: &TaskLedgerState) -> Result<bool, String> {
    run(delivery, ledger, None, None).map(|transaction| transaction.changed)
}

fn command(
    app: &tauri::AppHandle,
    delivery: &Delivery,
    ledger: &TaskLedgerState,
    scope: &str,
    request: Option<&Request>,
) -> Result<InboxView, String> {
    let transaction = run(delivery, ledger, Some(scope), request)?;
    if transaction.changed {
        let _ = app.emit(CHANGED, ());
    }
    transaction.response()
}

#[tauri::command(async)]
pub(crate) fn work_inbox_view(
    app: tauri::AppHandle,
    delivery: tauri::State<'_, Delivery>,
    ledger: tauri::State<'_, TaskLedgerState>,
    scope: String,
) -> Result<InboxView, String> {
    command(&app, &delivery, &ledger, &scope, None)
}

#[tauri::command(async)]
pub(crate) fn work_inbox_update(
    app: tauri::AppHandle,
    delivery: tauri::State<'_, Delivery>,
    ledger: tauri::State<'_, TaskLedgerState>,
    scope: String,
    request: Request,
) -> Result<InboxView, String> {
    command(&app, &delivery, &ledger, &scope, Some(&request))
}

#[cfg(test)]
mod tests {
    use super::*;
    use model::{Attempt, Config, Db, Outcome, Plan, Registration, Source, Stage, Task, Workflow};
    use std::fs;

    const TASK: &str = "aaaaaaaaaaaaaaaaaaaaaaaa";

    fn observation(scope: &str, category: Category, id: &str, version: &str) -> Observed {
        let item = Observation::new(
            category,
            id,
            "approval",
            model::json_digest(&version).unwrap(),
            "示例任务",
            "等待确认",
        )
        .unwrap();
        Observed {
            scope: scope.into(),
            delivery_ok: true,
            submission_ok: true,
            local_ok: true,
            items: vec![item],
            targets: BTreeMap::new(),
            warning: None,
        }
    }

    fn snapshot() -> Observed {
        observation("local", Category::Delivery, TASK, "v1")
    }

    fn view(
        root: &Path,
        obs: Observed,
        req: Option<&Request>,
        now: i64,
    ) -> Result<InboxView, String> {
        let expected = obs.scope.clone();
        transact(root, Some(&expected), || Ok(obs), req, || now).and_then(Transaction::response)
    }

    fn action(row: &Notice, action: Action, until_ms: Option<i64>) -> Request {
        Request {
            id: row.id.clone(),
            expected_revision: row.revision,
            action,
            until_ms,
        }
    }

    #[test]
    fn replay_after_restart_preserves_identity_read_state_and_file_bytes() {
        let root = tempfile::tempdir().unwrap();
        let first = view(root.path(), snapshot(), None, 100).unwrap();
        let request = action(&first.notices[0], Action::Read, None);
        let saved = view(root.path(), snapshot(), Some(&request), 110).unwrap();
        let content = fs::read(root.path().join(FILE)).unwrap();
        // Every transaction reopens the file; there is no in-memory notification cache.
        let replay = view(root.path(), snapshot(), None, 120).unwrap();
        assert_eq!(replay.notices.len(), 1);
        assert_eq!(replay.notices[0].id, first.notices[0].id);
        assert!(replay.notices[0].read);
        let reopen = action(&replay.notices[0], Action::Read, None);
        let reopened = view(root.path(), snapshot(), Some(&reopen), 130).unwrap();
        assert_eq!(reopened.revision, saved.revision);
        assert_eq!(fs::read(root.path().join(FILE)).unwrap(), content);
        assert!(
            view(root.path(), snapshot(), Some(&request), 140)
                .err()
                .unwrap()
                .contains("已变化")
        );
    }

    #[test]
    fn snooze_deadline_wins_over_stale_action_and_archive_cancels_the_reminder() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path();
        let mut row = view(path, snapshot(), None, 100).unwrap().notices.remove(0);
        let apply = |row: &Notice, op, until, now| {
            view(path, snapshot(), Some(&action(row, op, until)), now)
                .unwrap()
                .notices
                .remove(0)
        };
        row = apply(&row, Action::Read, None, 101);
        row = apply(&row, Action::Snooze, Some(200), 102);
        assert!(row.read);
        assert_eq!(
            view(path, snapshot(), None, 199).unwrap().notices[0].snoozed_until_ms,
            Some(200)
        );
        let stale = action(&row, Action::Archive, None);
        let wakeup =
            transact(path, Some("local"), || Ok(snapshot()), Some(&stale), || 200).unwrap();
        assert!(wakeup.changed);
        assert_eq!(wakeup.response().err().unwrap(), CONFLICT);
        row = view(path, snapshot(), None, 201).unwrap().notices.remove(0);
        assert!(!row.read && !row.archived && row.snoozed_until_ms.is_none());
        row = apply(&row, Action::Read, None, 202);
        row = apply(&row, Action::Snooze, Some(220), 203);
        row = apply(&row, Action::Unsnooze, None, 204);
        assert!(row.read && row.snoozed_until_ms.is_none());
        row = apply(&row, Action::Snooze, Some(230), 205);
        row = apply(&row, Action::Archive, None, 206);
        assert!(row.archived && row.snoozed_until_ms.is_none());
        assert!(view(path, snapshot(), None, 231).unwrap().notices[0].read);
        row = apply(&row, Action::Restore, None, 232);
        assert!(!row.archived && row.read);
        row = apply(&row, Action::Unread, None, 233);
        assert!(!row.read);
        assert!(
            view(
                path,
                snapshot(),
                Some(&action(&row, Action::Snooze, Some(233))),
                233
            )
            .is_err()
        );
    }

    #[test]
    fn isolates_bindings_and_rejects_an_old_scope_or_a_foreign_notice() {
        let root = tempfile::tempdir().unwrap();
        let a = "a".repeat(64);
        let b = "b".repeat(64);
        let get = |key: &str| observation(key, Category::Delivery, TASK, "v1");
        let first = view(root.path(), get(&a), None, 100).unwrap();
        let old = action(&first.notices[0], Action::Archive, None);
        let second = view(root.path(), get(&b), None, 101).unwrap();
        assert_ne!(first.notices[0].id, second.notices[0].id);
        let bytes = fs::read(root.path().join(FILE)).unwrap();
        assert!(transact(root.path(), Some(&a), || Ok(get(&b)), Some(&old), || 102).is_err());
        assert_eq!(
            view(root.path(), get(&b), Some(&old), 102).err().unwrap(),
            CONFLICT
        );
        assert_eq!(fs::read(root.path().join(FILE)).unwrap(), bytes);
    }

    #[test]
    fn concurrent_updates_to_the_same_revision_cannot_overwrite_each_other() {
        let root = tempfile::tempdir().unwrap();
        let row = view(root.path(), snapshot(), None, 100)
            .unwrap()
            .notices
            .remove(0);
        let requests = [
            action(&row, Action::Read, None),
            action(&row, Action::Archive, None),
        ];
        let start = std::sync::Barrier::new(2);
        let barrier = &start;
        let path = root.path();
        std::thread::scope(|threads| {
            let attempts: Vec<_> = requests
                .iter()
                .map(|req| {
                    threads.spawn(move || {
                        barrier.wait();
                        view(path, snapshot(), Some(req), 101)
                    })
                })
                .collect();
            let results: Vec<_> = attempts
                .into_iter()
                .map(|attempt| attempt.join().unwrap())
                .collect();
            assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1);
            assert_eq!(
                results
                    .iter()
                    .filter_map(|r| r.as_ref().err())
                    .next()
                    .map(String::as_str),
                Some(CONFLICT)
            );
        });
        let row = view(path, snapshot(), None, 102).unwrap().notices.remove(0);
        assert_ne!(row.read, row.archived);
    }

    #[test]
    fn read_errors_and_corrupt_records_never_clear_or_replace_the_inbox() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join(FILE);
        let initial = view(root.path(), snapshot(), None, 100).unwrap();
        let valid = fs::read(&path).unwrap();
        assert!(
            transact(
                root.path(),
                Some("local"),
                || Err("读取交付记录失败".into()),
                None,
                || 101
            )
            .is_err()
        );
        assert_eq!(fs::read(&path).unwrap(), valid);
        let mut tampered: serde_json::Value = serde_json::from_slice(&valid).unwrap();
        tampered["scopes"]["local"]["notices"][initial.notices[0].id.as_str()]["reason"]["evidence"] =
            serde_json::json!("d".repeat(64));
        for bytes in [
            b"{".to_vec(),
            br#"{"schema":2,"scopes":{}}"#.to_vec(),
            serde_json::to_vec(&tampered).unwrap(),
        ] {
            fs::write(&path, &bytes).unwrap();
            assert!(view(root.path(), snapshot(), None, 103).is_err());
            assert!(
                view(
                    root.path(),
                    snapshot(),
                    Some(&action(&initial.notices[0], Action::Read, None)),
                    103
                )
                .is_err()
            );
            assert_eq!(fs::read(&path).unwrap(), bytes);
        }
    }

    #[test]
    fn missing_source_retains_current_reason_and_scanned_registration_opens_its_canonical_task() {
        let root = tempfile::tempdir().unwrap();
        let get = || {
            observation(
                "local",
                Category::Submission,
                "submission:123",
                "need-check",
            )
        };
        let initial = view(root.path(), get(), None, 100).unwrap();
        let mut partial = get();
        partial.items.clear();
        partial.submission_ok = false;
        partial.warning = Some("登记来源不可读".into());
        let still = view(root.path(), partial, None, 101).unwrap();
        assert_eq!(still.revision, initial.revision);
        assert!(still.source_error.is_some() && still.notices[0].current);
        let mut resolved = get();
        resolved.items.clear();
        resolved
            .targets
            .insert("submission:123".into(), TASK.into());
        let saved = view(root.path(), resolved, None, 102).unwrap();
        assert_eq!(saved.notices[0].id, initial.notices[0].id);
        assert_eq!(saved.notices[0].target_id, TASK);
        assert!(!saved.notices[0].current);
        let again = view(root.path(), get(), None, 103).unwrap();
        assert!(again.notices[0].current && !again.notices[0].read);
        assert_eq!(again.notices.len(), 1);
    }

    fn preview() -> Config {
        Config::preview("1".repeat(24), "示例执行人".into(), "example/repo".into())
    }
    fn task(flow: Option<Workflow>) -> Task {
        Task {
            source: Source {
                id: TASK.into(),
                title: "合成任务".into(),
                note: String::new(),
                url: String::new(),
            },
            eligible: true,
            known_issue_number: None,
            registration: Registration::Pending,
            registration_error: None,
            flow,
        }
    }
    fn plan(version: &str) -> Plan {
        Plan {
            interface_contract: version.into(),
            items: vec![],
            acceptance: vec!["验收条件".into()],
        }
    }
    fn from_flow(flow: Workflow) -> Observed {
        let mut obs = snapshot();
        obs.items.clear();
        task_reasons(
            &TaskView::new(TASK.into(), task(Some(flow))),
            true,
            false,
            &mut obs.items,
        )
        .unwrap();
        obs
    }
    fn attempt(number: usize, outcome: Outcome) -> Attempt {
        Attempt {
            step: "unit".into(),
            number,
            runner: "test".into(),
            timestamp: Utc::now(),
            base: "base".into(),
            process: None,
            outcome,
            summary: String::new(),
            exit_code: None,
            output_digest: None,
            commit: None,
            patch: None,
            acceptance: vec![],
        }
    }

    #[test]
    fn actual_plan_version_commit_and_failed_attempts_have_separate_persistent_identities() {
        let root = tempfile::tempdir().unwrap();
        let mut flow = Workflow::new(
            &preview(),
            "example".into(),
            "base".into(),
            root.path().into(),
        )
        .unwrap();
        flow.generation = 1;
        flow.stage = Stage::PlanApproval;
        flow.plan = Some(plan("v1"));
        flow.plan_base = Some("base".into());
        let first = view(root.path(), from_flow(flow.clone()), None, 100)
            .unwrap()
            .notices
            .remove(0);
        let archive = action(&first, Action::Archive, None);
        view(root.path(), from_flow(flow.clone()), Some(&archive), 101).unwrap();
        flow.plan = Some(plan("v2"));
        let next = view(root.path(), from_flow(flow.clone()), None, 102).unwrap();
        assert_eq!(next.notices.len(), 2);
        assert!(
            next.notices
                .iter()
                .any(|n| n.id != first.id && n.current && !n.read && !n.archived)
        );
        assert!(
            next.notices
                .iter()
                .any(|n| n.id == first.id && !n.current && n.archived)
        );
        flow.stage = Stage::ReleaseApproval;
        flow.head = "a".repeat(40);
        let previous = view(root.path(), from_flow(flow.clone()), None, 103)
            .unwrap()
            .notices
            .remove(0);
        flow.head = "b".repeat(40);
        let next = view(root.path(), from_flow(flow.clone()), None, 104).unwrap();
        assert!(
            next.notices
                .iter()
                .any(|n| n.current && n.id != previous.id && n.reason.kind == "releaseApproval")
        );
        flow.stage = Stage::Approved;
        assert_eq!(from_flow(flow.clone()).items[0].reason.kind, "publication");
        flow.stage = Stage::Unit;
        flow.attempts.push(attempt(1, Outcome::Failed));
        let failure = view(root.path(), from_flow(flow.clone()), None, 105)
            .unwrap()
            .notices
            .remove(0);
        view(
            root.path(),
            from_flow(flow.clone()),
            Some(&action(&failure, Action::Snooze, Some(200))),
            106,
        )
        .unwrap();
        flow.attempts.push(attempt(2, Outcome::Failed));
        let again = view(root.path(), from_flow(flow.clone()), None, 107).unwrap();
        assert!(
            again.notices.iter().any(|n| n.current
                && n.id != failure.id
                && !n.read
                && n.snoozed_until_ms.is_none())
        );
        flow.attempts.push(attempt(3, Outcome::Passed));
        let passed = view(root.path(), from_flow(flow), None, 108).unwrap();
        assert!(!passed.notices.iter().any(|n| n.current));
    }

    #[test]
    fn one_failed_attempt_has_one_notice_when_the_same_execution_is_also_held() {
        let root = tempfile::tempdir().unwrap();
        let mut flow = Workflow::new(
            &preview(),
            "project".into(),
            "base".into(),
            root.path().into(),
        )
        .unwrap();
        flow.stage = Stage::Unit;
        flow.attempts.push(attempt(3, Outcome::Failed));
        let first = view(root.path(), from_flow(flow.clone()), None, 100)
            .unwrap()
            .notices
            .remove(0);
        let read = action(&first, Action::Read, None);
        view(root.path(), from_flow(flow.clone()), Some(&read), 101).unwrap();
        flow.hold = Some("本轮达到重试上限".into());
        let held = view(root.path(), from_flow(flow.clone()), None, 102).unwrap();
        assert_eq!(held.notices.len(), 1);
        assert_eq!(held.notices[0].id, first.id);
        assert!(held.notices[0].read && held.notices[0].message.contains("挂起"));
        flow.hold = None;
        flow.stage = Stage::Plan;
        assert!(from_flow(flow).items.is_empty());
    }

    #[test]
    fn terminal_submissions_deduplicate_and_manual_retry_can_deliver_a_new_failure() {
        let now = Utc::now();
        let mut entry: submissions::Entry = serde_json::from_value(serde_json::json!({
            "input":{"id":"a".repeat(32),"title":"登记故障用例","note":"","parentId":TASK,"typeId":TASK},
            "attempts":1,"status":"pending","createdAt":now,"updatedAt":now,"error":"同一错误"
        })).unwrap();
        let id = format!("submission:{}", entry.input.id);
        let get = |entry: &submissions::Entry| {
            submission_reason(entry, &id, now)
                .unwrap()
                .map(|item| item.reason)
        };
        let first = get(&entry).unwrap();
        assert_eq!(get(&entry).unwrap(), first);
        entry.attempts = 0;
        assert!(get(&entry).is_none());
        entry.attempts = 1;
        entry.updated_at = now + chrono::Duration::minutes(1);
        assert_ne!(get(&entry).unwrap(), first);
        entry.status = submissions::Status::Sending;
        entry.attempts = model::TRIES;
        entry.retry_at = Some(now + chrono::Duration::minutes(1));
        assert!(get(&entry).is_none());
        assert!(
            submission_reason(&entry, &id, entry.retry_at.unwrap())
                .unwrap()
                .is_some()
        );
        entry.status = submissions::Status::Registered;
        assert!(get(&entry).is_none());
    }

    #[test]
    fn real_local_snapshots_are_scoped_and_writing_notifications_leaves_delivery_records_intact() {
        let root = tempfile::tempdir().unwrap();
        let delivery = Delivery::default();
        delivery.configure(root.path().into()).unwrap();
        let ledger = TaskLedgerState::default();
        ledger
            .configure(root.path().join("test-ledger.json"))
            .unwrap();
        let config = preview();
        let binding = config.identity().unwrap();
        let config_path = root.path().join(model::CONFIG_FILE);
        let state_path = root.path().join(model::STATE_FILE);
        model::write_json(&config_path, &config).unwrap();
        let mut entry = task(None);
        entry.registration_error = Some("模拟登记错误".into());
        let db = Db {
            schema: 1,
            binding: binding.clone(),
            tasks: BTreeMap::from([(TASK.into(), entry)]),
            ..Db::default()
        };
        model::write_json(&state_path, &db).unwrap();
        let original = fs::read(&state_path).unwrap();
        assert!(capture(&delivery, &ledger).unwrap());
        assert!(!capture(&delivery, &ledger).unwrap());
        let first = run(&delivery, &ledger, Some(&binding), None)
            .unwrap()
            .response()
            .unwrap();
        assert_eq!(first.notices[0].target_id, TASK);
        let request = action(&first.notices[0], Action::Archive, None);
        run(&delivery, &ledger, Some(&binding), Some(&request))
            .unwrap()
            .response()
            .unwrap();
        assert_eq!(fs::read(&state_path).unwrap(), original);
        let before = fs::read(root.path().join(FILE)).unwrap();
        let mut wrong = config;
        wrong.github_repo = "example/another".into();
        model::write_json(&config_path, &wrong).unwrap();
        assert!(capture(&delivery, &ledger).is_err());
        assert_eq!(fs::read(root.path().join(FILE)).unwrap(), before);
    }

    #[test]
    fn local_manual_occupancy_uses_the_workspace_target_and_excludes_managed_slots() {
        let mut slot = Occupancy {
            task_id: "manual-1".into(),
            generation: 3,
            project_id: "project".into(),
            owner: None,
            managed: false,
            plan_task: false,
            phase: "waitingInput",
            title: None,
            recovery_required: false,
        };
        assert_eq!(
            local_reason(&slot).unwrap().unwrap().reason.object_id,
            "local:3:manual-1"
        );
        slot.phase = "waitingApproval";
        assert_eq!(
            local_reason(&slot).unwrap().unwrap().reason.kind,
            "approval"
        );
        slot.recovery_required = true;
        assert_eq!(
            local_reason(&slot).unwrap().unwrap().reason.kind,
            "recovery"
        );
        slot.managed = true;
        assert!(local_reason(&slot).unwrap().is_none());
    }
}
