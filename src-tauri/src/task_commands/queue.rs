use super::{PlanInput, TaskLedgerState, WorkbenchView};
use crate::projects::ProjectStore;
use crate::task_document::DocumentStore;
use crate::task_ledger::LedgerError;

impl TaskLedgerState {
    #[cfg(test)]
    pub(super) fn enqueue(
        &self,
        projects: &ProjectStore,
        task_id: &str,
        project_id: &str,
        request_id: &str,
        summary: &str,
    ) -> Result<WorkbenchView, String> {
        self.enqueue_with_source(projects, None, task_id, project_id, request_id, summary)
    }

    pub(super) fn enqueue_with_source(
        &self,
        projects: &ProjectStore,
        source_session_id: Option<&str>,
        task_id: &str,
        project_id: &str,
        request_id: &str,
        summary: &str,
    ) -> Result<WorkbenchView, String> {
        if crate::task_document::is_teambition_plan_task_id(task_id) {
            return Err("来源任务标识由排障计划专用入口管理，不能普通排队".into());
        }
        if summary.trim().starts_with("workflow:") {
            return Err("工作流队列项需在工作流入口显式晋升".into());
        }
        if !projects
            .list()?
            .iter()
            .any(|project| project.id == project_id)
        {
            return Err("项目未登记，请先选择已有项目".to_string());
        }
        self.ledger()?
            .enqueue_with_source(task_id, project_id, request_id, summary, source_session_id)
            .map_err(|error| error.to_string())?;
        self.workbench_selected(Some(task_id))
    }

    pub(super) fn attach_queued_plan(
        &self,
        projects: &ProjectStore,
        task_id: &str,
        request_id: &str,
        expected_revision: u64,
        input: PlanInput,
    ) -> Result<WorkbenchView, String> {
        if crate::task_document::is_teambition_plan_task_id(task_id) {
            return Err("来源任务标识不能通过普通排队补计划".into());
        }
        let ledger = self.ledger()?;
        let snapshot = ledger.queue_snapshot().map_err(|error| error.to_string())?;
        let expected_item = snapshot
            .queue
            .iter()
            .find(|item| item.task_id == task_id && item.request_id == request_id)
            .cloned()
            .ok_or_else(|| "排队任务不存在或已被取消".to_string())?;
        if expected_item.project_id != input.project_id {
            return Err("排队任务与计划项目不匹配，不能补全计划".into());
        }
        if expected_item.summary.trim().starts_with("workflow:") {
            return Err("工作流队列项需在工作流入口显式晋升".into());
        }
        let changed = ledger
            .with_queue_front(expected_revision, &expected_item, |item, generation| {
                let plan = self
                    .plan_input(projects, input, item.task_id.clone(), generation)
                    .map_err(|_| LedgerError::DocumentGate)?;
                let (_, changed) = self
                    .document_store(&item.task_id, generation)
                    .map_err(|_| LedgerError::DocumentGate)?
                    .create_without_notification(plan)
                    .map_err(|_| LedgerError::DocumentGate)?;
                Ok(changed)
            })
            .map_err(|error| error.to_string())?;
        self.notify_workbench_change_if(changed);
        self.workbench_selected(Some(task_id))
    }

    pub(super) fn prepare_and_promote(
        &self,
        projects: &ProjectStore,
        expected_revision: u64,
        input: PlanInput,
    ) -> Result<WorkbenchView, String> {
        let snapshot = self
            .ledger()?
            .queue_snapshot()
            .map_err(|error| error.to_string())?;
        if snapshot.revision != expected_revision {
            return Err("任务代次或版本已变化，请刷新".into());
        }
        let item = snapshot
            .queue
            .first()
            .ok_or_else(|| "排队任务不存在或已被取消".to_string())?;
        if item.summary.trim().starts_with("workflow:") {
            return Err("工作流队列项需在工作流入口显式晋升".into());
        }
        self.attach_queued_plan(
            projects,
            &item.task_id,
            &item.request_id,
            expected_revision,
            input,
        )?;
        let after_plan = self
            .ledger()?
            .queue_snapshot()
            .map_err(|error| error.to_string())?;
        self.promote_next(after_plan.revision)
    }

    pub(super) fn cancel_queued(
        &self,
        task_id: &str,
        request_id: &str,
        expected_revision: u64,
    ) -> Result<WorkbenchView, String> {
        let ledger = self.ledger()?;
        let snapshot = ledger.queue_snapshot().map_err(|error| error.to_string())?;
        let expected_item = snapshot
            .queue
            .iter()
            .find(|item| item.task_id == task_id && item.request_id == request_id)
            .cloned()
            .ok_or_else(|| "排队任务不存在或已被取消".to_string())?;
        if expected_item.summary.trim().starts_with("workflow:") {
            return Err("工作流队列项需在工作流入口取消".into());
        }
        ledger
            .cancel_queued(task_id, request_id, expected_revision)
            .map_err(|error| error.to_string())?;
        self.workbench_selected(Some(task_id))
    }

    pub(super) fn promote_next(&self, expected_revision: u64) -> Result<WorkbenchView, String> {
        let ledger = self.ledger()?;
        let snapshot = ledger.queue_snapshot().map_err(|error| error.to_string())?;
        if snapshot.revision != expected_revision {
            return Err("任务代次或版本已变化，请刷新".into());
        }
        let expected_item = snapshot
            .queue
            .first()
            .cloned()
            .ok_or_else(|| "排队任务不存在或已被取消".to_string())?;
        if crate::task_document::is_teambition_plan_task_id(&expected_item.task_id) {
            return Err("来源任务标识不能通过普通队列晋升".into());
        }
        if expected_item.summary.trim().starts_with("workflow:") {
            return Err("工作流队列项需在工作流入口显式晋升".into());
        }
        let document_directory = {
            let configured = self
                .path
                .lock()
                .map_err(|_| "任务文档位置不可用".to_string())?;
            configured
                .as_ref()
                .and_then(|path| path.parent())
                .ok_or_else(|| "任务文档位置不可用".to_string())?
                .to_owned()
        };
        ledger
            .promote_next(
                &self.owner_id,
                expected_revision,
                &expected_item,
                |queued, generation| {
                    let store = DocumentStore::at(&document_directory, &queued.task_id, generation)
                        .map_err(|_| LedgerError::DocumentGate)?;
                    let document = store.snapshot().map_err(|_| LedgerError::DocumentGate)?;
                    if document.plan.task_id != queued.task_id
                        || document.plan.project_id != queued.project_id
                        || document.plan.generation != generation
                    {
                        return Err(LedgerError::DocumentGate);
                    }
                    Ok(())
                },
            )
            .map_err(|error| error.to_string())?;
        self.workbench_selected(Some(&expected_item.task_id))
    }
}
