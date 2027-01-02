use super::{
    ActiveTaskView, ExternalOperationInput, ExternalReceiptInput,
    ExternalReceiptReconciliationInput, ExternalReceiptReconciliationView, GitHubIssuePreview,
    PlanInput, QueueItemView, RecoveryAttemptView, RecoveryView, TaskHistoryArtifactState,
    TaskHistoryArtifactView, TaskHistoryCursor, TaskHistoryDetailView, TaskHistoryEvidenceState,
    TaskHistoryItemView, TaskHistoryManualDecisionState, TaskHistoryManualDecisionView,
    TaskHistoryPageView, TaskLedgerView, WorkbenchView,
};
use crate::projects::ProjectStore;
use crate::task_dispatch::DispatchRuntime;
use crate::task_document::{
    ArtifactPreview, DiagnosticReportInput, DiagnosticReportView, Document, DocumentStore,
    ExternalReceipt, ManualDecisionKind, ManualReleaseDecision, Step, TaskPlan, TaskSourceIdentity,
    validate_manual_reconciliation_input,
};
use crate::task_ledger::{
    ActiveTask, ActiveTaskSlot, ActiveTaskTarget, Ledger, LedgerError, Phase, QueueSnapshot,
    Snapshot, owner_has_exited,
};
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::time::{SystemTime, UNIX_EPOCH};

const WORKBENCH_SELECTION_RETRIES: usize = 2;

enum WorkbenchSelectionUpdate {
    Stable,
    PhaseChanged,
}

enum WorkbenchSelectedOutcome {
    Ready(Box<WorkbenchView>),
    Retry,
}

pub struct TaskLedgerState {
    pub(super) path: Mutex<Option<PathBuf>>,
    workflow_database: Mutex<Option<PathBuf>>,
    pub(crate) owner_id: String,
    pub(crate) runtime: DispatchRuntime,
    workbench_change_sender: SyncSender<()>,
    workbench_change_receiver: Mutex<Option<Receiver<()>>>,
    #[cfg(test)]
    test_fail_next_release_append: std::sync::atomic::AtomicBool,
    #[cfg(test)]
    test_fail_next_source_document_create: std::sync::atomic::AtomicBool,
    #[cfg(test)]
    test_fail_next_source_rollback: std::sync::atomic::AtomicBool,
    #[cfg(test)]
    after_workbench_queue_read: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

#[derive(Clone, Copy)]
pub(crate) struct ExternalOperationContext<'a> {
    pub(crate) task_id: &'a str,
    pub(crate) generation: u64,
    pub(crate) expected_revision: u64,
    pub(crate) document_revision: u64,
    pub(crate) binding: &'a str,
}

impl Default for TaskLedgerState {
    fn default() -> Self {
        let (workbench_change_sender, workbench_change_receiver) = sync_channel(1);
        Self {
            path: Mutex::new(None),
            workflow_database: Mutex::new(None),
            // Identifies a backend lifetime, not an authorization credential.
            owner_id: format!(
                "{}-{}",
                std::process::id(),
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos()
            ),
            runtime: DispatchRuntime::with_change_notifier(workbench_change_sender.clone()),
            workbench_change_sender,
            workbench_change_receiver: Mutex::new(Some(workbench_change_receiver)),
            #[cfg(test)]
            test_fail_next_release_append: std::sync::atomic::AtomicBool::new(false),
            #[cfg(test)]
            test_fail_next_source_document_create: std::sync::atomic::AtomicBool::new(false),
            #[cfg(test)]
            test_fail_next_source_rollback: std::sync::atomic::AtomicBool::new(false),
            #[cfg(test)]
            after_workbench_queue_read: Mutex::new(None),
        }
    }
}

impl TaskLedgerState {
    pub(crate) fn take_workbench_change_receiver(
        &self,
    ) -> Result<(Receiver<()>, SyncSender<()>), String> {
        let receiver = self
            .workbench_change_receiver
            .lock()
            .map_err(|_| "任务工作台变更通知不可用".to_string())?
            .take()
            .ok_or_else(|| "任务工作台变更通知已经订阅".to_string())?;
        Ok((receiver, self.workbench_change_sender.clone()))
    }

    pub(super) fn notify_workbench_change_if(&self, changed: bool) {
        if changed {
            let _ = self.workbench_change_sender.try_send(());
        }
    }

    #[cfg(test)]
    pub(crate) fn fail_next_release_append_for_test(&self) {
        self.test_fail_next_release_append
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }

    #[cfg(test)]
    pub(crate) fn fail_next_source_document_create_for_test(&self) {
        self.test_fail_next_source_document_create
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }

    #[cfg(test)]
    pub(crate) fn fail_next_source_rollback_for_test(&self) {
        self.test_fail_next_source_rollback
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }

    #[cfg(test)]
    pub(crate) fn with_owner_for_test(owner_id: &str) -> Self {
        Self {
            owner_id: owner_id.into(),
            ..Self::default()
        }
    }

    #[cfg(test)]
    pub(crate) fn after_workbench_queue_read_for_test(&self, hook: impl FnOnce() + Send + 'static) {
        *self
            .after_workbench_queue_read
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Box::new(hook));
    }

    #[cfg(test)]
    fn run_after_workbench_queue_read(&self) {
        let hook = self
            .after_workbench_queue_read
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        if let Some(hook) = hook {
            hook();
        }
    }

    /// Backend-only; the frontend cannot choose another ledger or owner ID.
    pub fn configure(&self, path: PathBuf) -> Result<(), String> {
        let mut configured = self
            .path
            .lock()
            .map_err(|_| "任务账本配置不可用".to_string())?;
        if configured.is_some() {
            return Err("任务账本路径已经绑定，不能切换".to_string());
        }
        Ledger::at(&path).map_err(|error| error.to_string())?;
        *configured = Some(path);
        Ok(())
    }

    pub fn configure_workflow_database(&self, database: PathBuf) -> Result<(), String> {
        let mut configured = self
            .workflow_database
            .lock()
            .map_err(|_| "工作流数据库配置不可用")?;
        if configured.is_some() {
            return Err("工作流数据库路径已绑定".into());
        }
        *configured = Some(database);
        Ok(())
    }

    fn workflow_database_path(&self) -> Result<PathBuf, String> {
        self.workflow_database
            .lock()
            .map_err(|_| "工作流数据库路径不可用".to_string())?
            .clone()
            .ok_or_else(|| "工作流数据库尚未配置，无法校验来源任务".to_string())
    }

    pub(crate) fn ledger(&self) -> Result<Ledger, String> {
        Ledger::at(&self.ledger_path()?)
            .map(|ledger| ledger.with_change_notifier(self.workbench_change_sender.clone()))
            .map_err(|error| error.to_string())
    }

    fn ledger_path(&self) -> Result<PathBuf, String> {
        let path = self
            .path
            .lock()
            .map_err(|_| "任务账本配置不可用".to_string())?
            .clone()
            .ok_or_else(|| "账本位置不可用，请检查本机数据目录".to_string())?;
        Ok(path)
    }

    fn ledger_without_notification(&self) -> Result<Ledger, String> {
        Ledger::at(&self.ledger_path()?).map_err(|error| error.to_string())
    }

    fn active_view(
        &self,
        task: &ActiveTask,
        generation: u64,
        dispatch_active: bool,
    ) -> ActiveTaskView {
        let recovery_required =
            task.owner_id != self.owner_id || task.phase == Phase::RecoveryRequired;
        ActiveTaskView {
            task_id: task.task_id.clone(),
            project_id: task.project_id.clone(),
            generation,
            phase: task.phase.name().to_string(),
            recovery_required,
            dispatch_active,
        }
    }

    #[cfg(test)]
    pub(super) fn view(&self, snapshot: Snapshot) -> TaskLedgerView {
        if let Ok(queue_snapshot) = self
            .ledger()
            .and_then(|ledger| ledger.queue_snapshot().map_err(|error| error.to_string()))
        {
            let selected = snapshot.active.as_ref().map(|task| task.task_id.as_str());
            return self.ledger_view(&queue_snapshot, selected);
        }
        let active = snapshot.active.as_ref().map(|task| {
            let dispatch_active = self.runtime.lock_active().values().any(|dispatch| {
                dispatch.task_id == task.task_id
                    && dispatch.project_id == task.project_id
                    && dispatch.generation == snapshot.generation
            });
            self.active_view(task, snapshot.generation, dispatch_active)
        });
        let active_tasks = active.iter().cloned().collect::<Vec<_>>();
        let active_count = active_tasks.len();
        TaskLedgerView {
            revision: snapshot.revision,
            generation: snapshot.generation,
            capacity: 1,
            active_count,
            queue_count: 0,
            active,
            active_tasks,
        }
    }

    pub(super) fn ledger_view(
        &self,
        snapshot: &QueueSnapshot,
        selected_task_id: Option<&str>,
    ) -> TaskLedgerView {
        let active = self.runtime.lock_active();
        let active_tasks = snapshot
            .active_tasks
            .iter()
            .map(|slot| {
                let dispatch_active = active.values().any(|dispatch| {
                    dispatch.task_id == slot.task.task_id
                        && dispatch.project_id == slot.task.project_id
                        && dispatch.generation == slot.generation
                });
                self.active_view(&slot.task, slot.generation, dispatch_active)
            })
            .collect::<Vec<_>>();
        let selected = selected_task_id
            .and_then(|task_id| active_tasks.iter().find(|task| task.task_id == task_id))
            .or_else(|| {
                snapshot
                    .active_tasks
                    .iter()
                    .position(|slot| {
                        slot.task.owner_id == self.owner_id
                            && slot.task.phase != Phase::RecoveryRequired
                    })
                    .map(|index| &active_tasks[index])
            })
            .or_else(|| active_tasks.first())
            .cloned();
        TaskLedgerView {
            revision: snapshot.revision,
            generation: selected
                .as_ref()
                .map_or(snapshot.generation, |task| task.generation),
            capacity: snapshot.max_active_main_tasks,
            active_count: active_tasks.len(),
            queue_count: snapshot.queue.len(),
            active: selected,
            active_tasks,
        }
    }

    pub(super) fn initialize_ledger_view(&self) -> Result<TaskLedgerView, String> {
        let ledger = self.ledger()?;
        ledger.initialize().map_err(|error| error.to_string())?;
        let snapshot = ledger.queue_snapshot().map_err(|error| error.to_string())?;
        Ok(self.ledger_view(&snapshot, None))
    }

    pub(super) fn ledger_snapshot_view(&self) -> Result<TaskLedgerView, String> {
        let ledger = self.ledger()?;
        let snapshot = match ledger.queue_snapshot() {
            Ok(snapshot) => snapshot,
            Err(LedgerError::NotInitialized) => {
                ledger.initialize().map_err(|error| error.to_string())?;
                ledger.queue_snapshot().map_err(|error| error.to_string())?
            }
            Err(error) => return Err(error.to_string()),
        };
        Ok(self.ledger_view(&snapshot, None))
    }

    fn selected_slot<'a>(
        &self,
        snapshot: &'a QueueSnapshot,
        selected_task_id: Option<&str>,
    ) -> Option<&'a ActiveTaskSlot> {
        selected_task_id
            .and_then(|task_id| {
                snapshot
                    .active_tasks
                    .iter()
                    .find(|slot| slot.task.task_id == task_id)
            })
            .or_else(|| {
                snapshot.active_tasks.iter().find(|slot| {
                    slot.task.owner_id == self.owner_id
                        && slot.task.phase != Phase::RecoveryRequired
                })
            })
            .or_else(|| snapshot.active_tasks.first())
    }

    fn queue_items(snapshot: &QueueSnapshot) -> Vec<QueueItemView> {
        snapshot
            .queue
            .iter()
            .enumerate()
            .map(|(index, item)| QueueItemView {
                position: index + 1,
                state: "queued",
                task_id: item.task_id.clone(),
                project_id: item.project_id.clone(),
                request_id: item.request_id.clone(),
                request_source_session_id: item.request_source_session_id.clone(),
                // Queue entries are requests, not active ownership claims. The
                // promoting backend becomes the owner only at Reserved.
                owner: None,
                summary: item.summary.clone(),
            })
            .collect()
    }

    pub(super) fn claim(
        &self,
        projects: &ProjectStore,
        task_id: &str,
        project_id: &str,
    ) -> Result<TaskLedgerView, String> {
        if crate::task_document::is_sourced_plan_task_id(task_id) {
            return Err("来源任务标识由排障计划专用入口管理，不能普通占用".into());
        }
        if !projects
            .list()?
            .iter()
            .any(|project| project.id == project_id)
        {
            return Err("项目未登记，请先选择已有项目".to_string());
        }
        self.ledger()?
            .claim_checked(task_id, project_id, &self.owner_id, || Ok(()))
            .map_err(|error| error.to_string())?;
        let snapshot = self
            .ledger()?
            .queue_snapshot()
            .map_err(|error| error.to_string())?;
        Ok(self.ledger_view(&snapshot, Some(task_id)))
    }

    pub(super) fn document_store(
        &self,
        task_id: &str,
        generation: u64,
    ) -> Result<DocumentStore, String> {
        let configured = self
            .path
            .lock()
            .map_err(|_| "任务文档位置不可用".to_string())?;
        let directory = configured
            .as_ref()
            .and_then(|path| path.parent())
            .ok_or_else(|| "任务文档位置不可用".to_string())?;
        DocumentStore::at(directory, task_id, generation)
            .map(|store| store.with_change_notifier(self.workbench_change_sender.clone()))
    }

    fn history_directory(&self) -> Result<PathBuf, String> {
        let configured = self
            .path
            .lock()
            .map_err(|_| "任务文档位置不可用".to_string())?;
        let directory = configured
            .as_ref()
            .and_then(|path| path.parent())
            .filter(|path| path.is_dir())
            .ok_or_else(|| "任务文档位置不可用".to_string())?;
        directory
            .canonicalize()
            .map_err(|_| "任务文档位置不可用".into())
    }

    fn history_document(
        &self,
        task_id: &str,
        generation: u64,
    ) -> Result<(DocumentStore, crate::task_document::Document), String> {
        let store = self.document_store(task_id, generation)?;
        let document = store.history_snapshot()?;
        if document.plan.task_id != task_id || document.plan.generation != generation {
            return Err("历史任务文档标识不匹配，请核实原件".into());
        }
        Ok((store, document))
    }

    pub(crate) fn history_page(
        &self,
        cursor: Option<TaskHistoryCursor>,
        limit: Option<u32>,
    ) -> Result<TaskHistoryPageView, String> {
        let limit = limit.unwrap_or(20) as usize;
        if !(1..=50).contains(&limit) {
            return Err("历史分页大小须为1至50".into());
        }
        if let Some(cursor) = &cursor
            && !crate::task_document::valid_history_file_name(&cursor.file_name)
        {
            return Err("历史分页游标无效".into());
        }
        let directory = self.history_directory()?;
        let candidates = crate::task_document::history_candidates(&directory)?;
        let total = candidates.len();
        let start = cursor
            .as_ref()
            .map(|cursor| {
                candidates
                    .iter()
                    .position(|candidate| {
                        candidate.modified_at_ms < cursor.modified_at_ms
                            || (candidate.modified_at_ms == cursor.modified_at_ms
                                && candidate.file_name.as_str() > cursor.file_name.as_str())
                    })
                    .unwrap_or(candidates.len())
            })
            .unwrap_or(0);
        let mut page = Vec::new();
        let mut unreadable_count = 0;
        let mut index = start;
        let end = start.saturating_add(limit).min(candidates.len());
        while index < end {
            let candidate = &candidates[index];
            index += 1;
            let Ok(document) = candidate.read() else {
                unreadable_count += 1;
                continue;
            };
            let evidence_state = if document.evidence.is_some() {
                TaskHistoryEvidenceState::Recorded
            } else {
                TaskHistoryEvidenceState::NotRecorded
            };
            let latest_event_state = document.events.last().map(|event| event.state);
            page.push(TaskHistoryItemView {
                task_id: document.plan.task_id,
                generation: document.plan.generation,
                revision: document.revision,
                project_id: document.plan.project_id,
                goal: document.plan.goal,
                owner: document.plan.owner,
                scope: document.plan.scope,
                modified_at_ms: candidate.modified_at_ms,
                latest_event_state,
                event_count: document.events.len(),
                artifact_count: document.artifacts.len(),
                evidence_state,
            });
        }
        let next_cursor = if index < candidates.len() {
            candidates
                .get(index - 1)
                .map(|candidate| TaskHistoryCursor {
                    modified_at_ms: candidate.modified_at_ms,
                    file_name: candidate.file_name.clone(),
                })
        } else {
            None
        };
        Ok(TaskHistoryPageView {
            items: page,
            next_cursor,
            total,
            unreadable_count,
        })
    }

    pub(crate) fn history_detail(
        &self,
        task_id: &str,
        generation: u64,
    ) -> Result<TaskHistoryDetailView, String> {
        let (store, document) = self.history_document(task_id, generation)?;
        let mut latest_artifact_state = std::collections::HashMap::new();
        let artifacts = document
            .artifacts
            .iter()
            .map(|artifact| {
                let verified = store.history_artifact_verified(&document, artifact);
                latest_artifact_state.insert(artifact.relative_path.as_str(), verified);
                TaskHistoryArtifactView {
                    artifact_id: artifact.id.clone(),
                    state: if verified {
                        TaskHistoryArtifactState::Verified
                    } else {
                        TaskHistoryArtifactState::Unverified
                    },
                }
            })
            .collect::<Vec<_>>();
        let artifacts_verified = latest_artifact_state.values().all(|verified| *verified);
        let evidence_verified =
            store.evidence_valid_for_document_with_artifacts(&document, artifacts_verified);
        let evidence_state = match (&document.evidence, evidence_verified) {
            (None, _) => TaskHistoryEvidenceState::NotRecorded,
            (Some(_), true) => TaskHistoryEvidenceState::Verified,
            (Some(_), false) => TaskHistoryEvidenceState::Unverified,
        };
        let manual_decisions = document
            .manual_decisions
            .iter()
            .map(|decision| {
                let state = match decision.kind {
                    ManualDecisionKind::ManualEnd => TaskHistoryManualDecisionState::ManualEndOnly,
                    ManualDecisionKind::ManualCompletion => manual_completion_decision_state(
                        &document,
                        decision,
                        artifacts_verified,
                        evidence_verified,
                    ),
                };
                let artifacts = decision
                    .artifact_binding
                    .as_ref()
                    .and_then(|binding| binding.restore_artifacts(&document))
                    .unwrap_or_default();
                TaskHistoryManualDecisionView {
                    decision_id: decision.decision_id.clone(),
                    kind: decision.kind,
                    task_id: decision.task_id.clone(),
                    generation: decision.generation,
                    project_id: decision.project_id.clone(),
                    document_revision: decision.document_revision,
                    ledger_revision: decision.ledger_revision,
                    decided_at_ms: decision.decided_at_ms,
                    evidence: decision.evidence.clone(),
                    artifacts,
                    state,
                }
            })
            .collect::<Vec<_>>();
        let manual_decision_state = manual_decisions
            .last()
            .map(|decision| decision.state)
            .unwrap_or(TaskHistoryManualDecisionState::NotRecorded);
        Ok(TaskHistoryDetailView {
            document,
            evidence_state,
            artifacts,
            manual_decision_state,
            manual_decisions,
        })
    }

    pub(crate) fn history_preview(
        &self,
        task_id: &str,
        generation: u64,
        artifact_id: &str,
    ) -> Result<ArtifactPreview, String> {
        let (store, document) = self.history_document(task_id, generation)?;
        store.preview_history(&document, artifact_id)
    }

    #[cfg(test)]
    pub(crate) fn workbench(&self) -> Result<WorkbenchView, String> {
        self.workbench_selected(None)
    }

    pub(crate) fn workbench_selected(
        &self,
        selected_task_id: Option<&str>,
    ) -> Result<WorkbenchView, String> {
        for retry in 0..=WORKBENCH_SELECTION_RETRIES {
            match self.workbench_selected_once(selected_task_id)? {
                WorkbenchSelectedOutcome::Ready(view) => return Ok(*view),
                WorkbenchSelectedOutcome::Retry if retry < WORKBENCH_SELECTION_RETRIES => continue,
                WorkbenchSelectedOutcome::Retry => {
                    return Err("任务状态已变化，请刷新".into());
                }
            }
        }
        unreachable!("bounded workbench selection retry always returns")
    }

    fn workbench_selected_once(
        &self,
        selected_task_id: Option<&str>,
    ) -> Result<WorkbenchSelectedOutcome, String> {
        let ledger = self.ledger()?;
        let queue_snapshot = Self::read_workbench_queue_snapshot(&ledger)?;
        #[cfg(test)]
        self.run_after_workbench_queue_read();
        let selected_slot = self
            .selected_slot(&queue_snapshot, selected_task_id)
            .cloned();
        let resolved_selected_task_id = selected_slot
            .as_ref()
            .map(|slot| slot.task.task_id.as_str());
        let mut snapshot = selected_slot.as_ref().map(|slot| Snapshot {
            revision: queue_snapshot.revision,
            generation: slot.generation,
            active: Some(slot.task.clone()),
        });
        let dispatch_active = selected_slot.as_ref().is_some_and(|slot| {
            let runtime = self
                .runtime
                .active
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            runtime.values().any(|dispatch| {
                dispatch.task_id == slot.task.task_id
                    && dispatch.project_id == slot.task.project_id
                    && dispatch.generation == slot.generation
            })
        });
        let (document, evidence_valid) = if let Some(slot) = &selected_slot {
            let store = self.document_store(&slot.task.task_id, slot.generation)?;
            if store.exists() {
                let document = store.snapshot()?;
                if document.plan.task_id != slot.task.task_id
                    || document.plan.generation != slot.generation
                    || document.plan.project_id != slot.task.project_id
                {
                    return Err("任务计划与当前账本不匹配，需核实".into());
                }
                let evidence_valid = slot.task.phase == Phase::WaitingInput
                    && !dispatch_active
                    && store.evidence_valid_for_document(&document);
                (Some(document), evidence_valid)
            } else {
                (None, false)
            }
        } else {
            (None, false)
        };
        // Never combine an old document with a changed selected task. Other
        // slots may advance independently and only refresh their own summary.
        let queue_snapshot = Self::read_workbench_queue_snapshot(&ledger)?;
        let latest_selected_slot = selected_slot
            .as_ref()
            .and_then(|slot| {
                queue_snapshot
                    .active_tasks
                    .iter()
                    .find(|current| current.task.task_id == slot.task.task_id)
            })
            .cloned();
        match Self::workbench_selection_update(
            selected_slot.as_ref(),
            latest_selected_slot.as_ref(),
            &queue_snapshot,
        )? {
            WorkbenchSelectionUpdate::Stable => {}
            WorkbenchSelectionUpdate::PhaseChanged => {
                return Ok(WorkbenchSelectedOutcome::Retry);
            }
        }
        if let (Some(snapshot), Some(slot)) = (&mut snapshot, latest_selected_slot.as_ref()) {
            snapshot.revision = queue_snapshot.revision;
            snapshot.generation = slot.generation;
            snapshot.active = Some(slot.task.clone());
        }
        // A failed relay may be unable to persist its final recovery phase.
        // Reading this state must expose recovery without rewriting the ledger.
        let interrupted = !dispatch_active
            && snapshot.as_ref().is_some_and(|snapshot| {
                snapshot.active.as_ref().is_some_and(|active| {
                    matches!(
                        active.phase,
                        Phase::Running | Phase::Verifying | Phase::Pausing
                    )
                })
            });
        let needs_release_assessment = !dispatch_active
            && snapshot.as_ref().is_some_and(|snapshot| {
                snapshot.active.as_ref().is_some_and(|active| {
                    matches!(
                        active.phase,
                        Phase::WaitingInput | Phase::RecoveryRequired | Phase::RecoveredReserved
                    )
                })
            });
        let recovery_needed = matches!(
            (
                snapshot.as_ref().and_then(|snapshot| snapshot.active.as_ref()),
                &document,
            ),
            (Some(active), Some(document))
                if active.phase == Phase::RecoveryRequired
                    || interrupted
                    || (active.owner_id != self.owner_id && !document.events.is_empty())
        );
        let assessment = if (needs_release_assessment || recovery_needed)
            && let Some(document) = &document
        {
            crate::task_relay::assess_recovery(document)
        } else {
            Vec::new()
        };
        let all_processes_exited = needs_release_assessment
            && !assessment.is_empty()
            && assessment.iter().all(|attempt| {
                attempt.observation == crate::task_relay::RecoveryObservation::Exited
            });
        let external_receipt_reconciliation = document
            .as_ref()
            .map(|document| {
                let owner_is_current = snapshot
                    .as_ref()
                    .and_then(|snapshot| snapshot.active.as_ref())
                    .is_some_and(|active| active.owner_id == self.owner_id);
                let owner_exited = snapshot
                    .as_ref()
                    .and_then(|snapshot| snapshot.active.as_ref())
                    .is_some_and(|active| {
                        active.owner_id != self.owner_id && owner_has_exited(&active.owner_id)
                    });
                document
                    .external_receipts
                    .iter()
                    .map(|receipt| {
                        external_receipt_reconciliation_view(
                            receipt,
                            dispatch_active,
                            owner_is_current,
                            owner_exited,
                        )
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let recovery = if recovery_needed {
            let attempts = assessment
                .into_iter()
                .map(|attempt| RecoveryAttemptView {
                    attempt_id: attempt.attempt_id,
                    step_id: attempt.step_id,
                    observation: recovery_observation_name(attempt.observation).into(),
                    safe_to_resume: attempt.observation
                        == crate::task_relay::RecoveryObservation::Exited,
                })
                .collect::<Vec<_>>();
            let all_exited =
                !attempts.is_empty() && attempts.iter().all(|attempt| attempt.safe_to_resume);
            Some(RecoveryView {
                attempts,
                all_exited,
            })
        } else {
            None
        };
        let mut ledger_view = self.ledger_view(&queue_snapshot, resolved_selected_task_id);
        if interrupted && let Some(active) = &mut ledger_view.active {
            active.recovery_required = true;
        }
        Ok(WorkbenchSelectedOutcome::Ready(Box::new(WorkbenchView {
            ledger: ledger_view,
            selected_task_id: selected_slot.as_ref().map(|slot| slot.task.task_id.clone()),
            document,
            recovery,
            dispatch_active,
            queue: Self::queue_items(&queue_snapshot),
            evidence_valid,
            all_processes_exited,
            external_receipt_reconciliation,
        })))
    }

    fn workbench_selection_update(
        selected_slot: Option<&ActiveTaskSlot>,
        latest_selected_slot: Option<&ActiveTaskSlot>,
        queue_snapshot: &QueueSnapshot,
    ) -> Result<WorkbenchSelectionUpdate, String> {
        let Some(selected_slot) = selected_slot else {
            return if queue_snapshot.active_tasks.is_empty() {
                Ok(WorkbenchSelectionUpdate::Stable)
            } else {
                Err("任务状态已变化，请刷新".into())
            };
        };
        let latest = latest_selected_slot.ok_or_else(|| "任务状态已变化，请刷新".to_string())?;
        if selected_slot.task.task_id != latest.task.task_id
            || selected_slot.task.project_id != latest.task.project_id
            || selected_slot.task.owner_id != latest.task.owner_id
            || selected_slot.generation != latest.generation
        {
            return Err("任务状态已变化，请刷新".into());
        }
        if selected_slot.task.phase != latest.task.phase {
            return Ok(WorkbenchSelectionUpdate::PhaseChanged);
        }
        Ok(WorkbenchSelectionUpdate::Stable)
    }

    fn read_workbench_queue_snapshot(ledger: &Ledger) -> Result<QueueSnapshot, String> {
        for retry in 0..=8 {
            match ledger.queue_snapshot() {
                Ok(snapshot) => return Ok(snapshot),
                Err(LedgerError::LockUnavailable) if retry < 8 => {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                Err(error) => return Err(error.to_string()),
            }
        }
        unreachable!("bounded ledger lock retry always returns")
    }

    pub(super) fn resume_after_recovery(
        &self,
        task_id: &str,
        generation: u64,
        revision: u64,
    ) -> Result<WorkbenchView, String> {
        let (snapshot, store) = self.current_store(task_id, generation, revision, false)?;
        let active = snapshot
            .active
            .as_ref()
            .ok_or_else(|| "没有当前主任务".to_string())?;
        // Hold the runtime guard through recovery so a new dispatch cannot
        // start between the inactivity check and the ledger CAS.
        let runtime = self
            .runtime
            .active
            .lock()
            .map_err(|_| "受控派发状态不可用".to_string())?;
        if runtime.contains_key(task_id) {
            return Err("受控执行仍在收尾，请稍后重新核对".into());
        }
        let interrupted = active.owner_id == self.owner_id
            && matches!(
                active.phase,
                Phase::Running | Phase::Verifying | Phase::Pausing
            );
        if active.phase != Phase::RecoveryRequired
            && active.owner_id == self.owner_id
            && !interrupted
        {
            return Err("当前任务不在待核实状态，请先刷新".into());
        }
        let document = store.snapshot()?;
        if document.plan.task_id != task_id
            || document.plan.generation != generation
            || document.plan.project_id != active.project_id
        {
            return Err("任务计划与当前账本不匹配，不能接回".into());
        }
        ensure_no_unresolved_receipt(&document, "任务继续保持待核实；请先核对并登记结果")?;
        let assessment = crate::task_relay::assess_recovery(&document);
        if assessment.is_empty()
            || assessment.iter().any(|attempt| {
                attempt.observation != crate::task_relay::RecoveryObservation::Exited
            })
        {
            return Err("旧执行尝试尚未全部确认退出，任务继续待核实".into());
        }
        let ledger = self.ledger_without_notification()?;
        let mut changed = false;
        let revision = if interrupted {
            let snapshot = ledger
                .set_phase_exact(
                    &active.project_id,
                    &self.owner_id,
                    task_id,
                    generation,
                    revision,
                    Phase::RecoveryRequired,
                )
                .map_err(|error| error.to_string())?;
            changed = true;
            snapshot.revision
        } else {
            revision
        };
        if let Err(error) = ledger.resume_after_recovery_exact(
            &active.project_id,
            &self.owner_id,
            task_id,
            generation,
            revision,
        ) {
            drop(runtime);
            self.notify_workbench_change_if(changed);
            return Err(error.to_string());
        }
        drop(runtime);
        self.notify_workbench_change_if(true);
        self.workbench_selected(Some(task_id))
    }

    pub(super) fn with_recovered_document_change(
        &self,
        task_id: &str,
        generation: u64,
        expected_revision: u64,
        write: impl FnOnce(&DocumentStore) -> Result<bool, String>,
    ) -> Result<WorkbenchView, String> {
        let (snapshot, store) = self.current_store(task_id, generation, expected_revision, true)?;
        let project_id = snapshot
            .active
            .as_ref()
            .ok_or_else(|| "没有当前主任务".to_string())?
            .project_id
            .clone();
        let changed = self
            .ledger()?
            .while_recovered_exact(
                &project_id,
                &self.owner_id,
                task_id,
                generation,
                expected_revision,
                || write(&store),
            )
            .map_err(|error| error.to_string())??;
        self.notify_workbench_change_if(changed);
        self.workbench_selected(Some(task_id))
    }

    pub(super) fn release_completed(
        &self,
        task_id: &str,
        generation: u64,
        revision: u64,
        expected_document_revision: u64,
    ) -> Result<WorkbenchView, String> {
        self.release_checked(
            task_id,
            generation,
            revision,
            expected_document_revision,
            false,
        )
    }

    pub(super) fn manual_end(
        &self,
        task_id: &str,
        generation: u64,
        revision: u64,
        expected_document_revision: u64,
    ) -> Result<WorkbenchView, String> {
        self.release_checked(
            task_id,
            generation,
            revision,
            expected_document_revision,
            true,
        )
    }

    fn release_checked(
        &self,
        task_id: &str,
        generation: u64,
        revision: u64,
        expected_document_revision: u64,
        manual: bool,
    ) -> Result<WorkbenchView, String> {
        let ledger = self.ledger_without_notification()?;
        let snapshot = self.exact_active_snapshot(&ledger, task_id, generation, revision)?;
        let project_id = snapshot
            .active
            .as_ref()
            .ok_or_else(|| "没有当前主任务".to_string())?
            .project_id
            .clone();
        let store = self.document_store(task_id, generation)?;
        let runtime = self
            .runtime
            .active
            .lock()
            .map_err(|_| "受控派发状态不可用".to_string())?;
        if runtime.contains_key(task_id) {
            return Err("受控执行仍在运行，不能释放任务占用".into());
        }
        let kind = if manual {
            ManualDecisionKind::ManualEnd
        } else {
            ManualDecisionKind::ManualCompletion
        };
        let mut recorder = ReleaseDecisionRecorder {
            store: &store,
            task_id,
            generation,
            manual,
            expected_document_revision,
            kind,
            revision,
            failure: None,
            decision_recorded: false,
            decision_changed: false,
            decision_document_revision: 0,
            document_guard: None,
        };
        #[cfg(test)]
        let released = if self
            .test_fail_next_release_append
            .swap(false, std::sync::atomic::Ordering::SeqCst)
        {
            ledger.release_completed_or_recovered_checked_with_append_failure_exact(
                &project_id,
                &self.owner_id,
                task_id,
                generation,
                revision,
                |active| recorder.verify(active),
            )
        } else {
            ledger.release_completed_or_recovered_checked_exact(
                &project_id,
                &self.owner_id,
                task_id,
                generation,
                revision,
                |active| recorder.verify(active),
            )
        };
        #[cfg(not(test))]
        let released = ledger.release_completed_or_recovered_checked_exact(
            &project_id,
            &self.owner_id,
            task_id,
            generation,
            revision,
            |active| recorder.verify(active),
        );
        drop(recorder.document_guard);
        if let Err(error) = released {
            drop(runtime);
            self.notify_workbench_change_if(recorder.decision_changed);
            if let Some(message) = recorder.failure {
                return Err(message);
            }
            if recorder.decision_recorded {
                let decision_document_revision = recorder.decision_document_revision;
                return Err(if recorder.decision_changed {
                    format!(
                        "人工决定已写入任务文档 r{decision_document_revision}，但账本占用释放未确认成功；请刷新核对占用状态。若仍保持占用，重试会复用该决定，不会重复追加；若仍失败请核对账本或存储状态。"
                    )
                } else {
                    format!(
                        "人工决定已在任务文档 r{decision_document_revision}，但账本占用释放仍未确认成功；请刷新核对占用状态。若仍保持占用，重试不会重复追加决定；若仍失败请核对账本或存储状态。"
                    )
                });
            }
            return Err(error.to_string());
        }
        drop(runtime);
        self.notify_workbench_change_if(true);
        self.workbench_selected(Some(task_id))
    }

    pub(super) fn plan_input(
        &self,
        projects: &ProjectStore,
        input: PlanInput,
        task_id: String,
        generation: u64,
    ) -> Result<TaskPlan, String> {
        let project = projects
            .list()?
            .into_iter()
            .find(|item| item.id == input.project_id)
            .ok_or_else(|| "项目未登记，请先选择已有项目".to_string())?;
        let relative = std::path::Path::new(&input.output_dir);
        if relative.is_absolute()
            || relative.components().any(|part| {
                !matches!(
                    part,
                    std::path::Component::Normal(_) | std::path::Component::CurDir
                )
            })
        {
            return Err("产物目录须是项目内已有的相对目录".into());
        }
        let root = PathBuf::from(&project.path)
            .canonicalize()
            .map_err(|_| "项目目录不可用".to_string())?;
        if root.to_string_lossy() != project.id {
            return Err("项目真实路径已变化，请重新登记".into());
        }
        let output = root
            .join(relative)
            .canonicalize()
            .map_err(|_| "产物目录必须已经存在".to_string())?;
        if !output.is_dir() || !output.starts_with(&root) {
            return Err("产物目录不能超出项目".into());
        }
        let plan = TaskPlan {
            task_id,
            generation,
            project_id: project.id,
            goal: input.goal,
            owner: input.owner,
            scope: input.scope,
            output_dir: output.to_string_lossy().into_owned(),
            steps: vec![
                Step {
                    id: "worker".into(),
                    title: "执行与提交结果".into(),
                    assignee: "执行 Agent".into(),
                },
                Step {
                    id: "reviewer".into(),
                    title: "独立验收".into(),
                    assignee: "验收 Agent".into(),
                },
            ],
        };
        crate::task_document::validate_new_plan(&plan)?;
        Ok(plan)
    }

    pub(super) fn reserve_teambition_plan(
        &self,
        projects: &ProjectStore,
        board_task_id: &str,
        expected_board_revision: u64,
        expected_ledger_revision: u64,
        input: PlanInput,
    ) -> Result<WorkbenchView, String> {
        let database = self.workflow_database_path()?;
        let task_id = crate::task_document::teambition_plan_task_id(board_task_id);
        let mut plan = self.plan_input(projects, input, task_id.clone(), 1)?;
        let project_id = plan.project_id.clone();
        let runtime = self
            .runtime
            .active
            .lock()
            .map_err(|_| "受控派发状态不可用".to_string())?;
        if runtime.contains_key(&task_id) {
            return Err("受控执行正在运行，不能预留新任务".into());
        }
        let mut validated = None;
        let mut failure = None;
        let snapshot = self
            .ledger_without_notification()?
            .claim_checked_at_revision(
                &task_id,
                &project_id,
                &self.owner_id,
                expected_ledger_revision,
                || {
                    let source = match agentterm_core::repository::SqliteBoardRepository::validate_teambition_plan_source_at(
                        &database,
                        board_task_id,
                        &project_id,
                        expected_board_revision,
                    ) {
                        Ok(source) => source,
                        Err(agentterm_core::repository::RepositoryError::StaleRevision) => {
                            failure = Some("来源看板版本已变化，请重新读取".into());
                            return Err(LedgerError::DocumentGate);
                        }
                        Err(error) => {
                            failure = Some(error.to_string());
                            return Err(LedgerError::DocumentGate);
                        }
                    };
                    let identity = task_source_identity(source.clone());
                    if let Err(error) =
                        crate::task_document::validate_source_identity(&identity)
                    {
                        failure = Some(error);
                        return Err(LedgerError::DocumentGate);
                    }
                    validated = Some(source);
                    Ok(())
                },
            )
            .map_err(|error| failure.unwrap_or_else(|| error.to_string()))?;
        let persisted = (|| -> Result<bool, String> {
            plan.generation = snapshot.generation;
            let source = task_source_identity(
                validated.ok_or_else(|| "来源看板任务校验未完成".to_string())?,
            );
            let store = self.document_store(&task_id, snapshot.generation)?;
            store
                .create_with_source_without_notification(plan, Some(source))
                .map(|(_, changed)| changed)
        })();
        drop(runtime);
        self.notify_workbench_change_if(true);
        persisted.map_err(|error| {
            format!("来源计划已占用但任务文档落盘失败；请取消当前预留后重新从看板进入：{error}")
        })?;
        self.workbench_selected(Some(&task_id))
    }

    pub(super) fn preview_github_issue(
        &self,
        reference: &str,
    ) -> Result<GitHubIssuePreview, String> {
        let snapshot = crate::github_issue::read_github_issue(reference)
            .map_err(|error| error.user_message().to_string())?;
        Ok(github_issue_preview(snapshot))
    }

    #[cfg(test)]
    pub(super) fn preview_github_issue_with_runner(
        &self,
        reference: &str,
        runner: &dyn crate::github_issue::GitHubIssueRunner,
    ) -> Result<GitHubIssuePreview, String> {
        let snapshot = crate::github_issue::read_github_issue_with_runner(reference, runner)
            .map_err(|error| error.user_message().to_string())?;
        Ok(github_issue_preview(snapshot))
    }

    pub(super) fn reserve_github_issue_plan(
        &self,
        projects: &ProjectStore,
        reference: &str,
        expected_content_sha256: &str,
        expected_ledger_revision: u64,
        input: PlanInput,
    ) -> Result<WorkbenchView, String> {
        let snapshot = crate::github_issue::read_github_issue(reference)
            .map_err(|error| error.user_message().to_string())?;
        self.reserve_github_issue_plan_snapshot(
            projects,
            snapshot,
            expected_content_sha256,
            expected_ledger_revision,
            input,
        )
    }

    #[cfg(test)]
    pub(super) fn reserve_github_issue_plan_with_runner(
        &self,
        projects: &ProjectStore,
        reference: &str,
        runner: &dyn crate::github_issue::GitHubIssueRunner,
        expected_content_sha256: &str,
        expected_ledger_revision: u64,
        input: PlanInput,
    ) -> Result<WorkbenchView, String> {
        let snapshot = crate::github_issue::read_github_issue_with_runner(reference, runner)
            .map_err(|error| error.user_message().to_string())?;
        self.reserve_github_issue_plan_snapshot(
            projects,
            snapshot,
            expected_content_sha256,
            expected_ledger_revision,
            input,
        )
    }

    fn reserve_github_issue_plan_snapshot(
        &self,
        projects: &ProjectStore,
        snapshot: crate::github_issue::GitHubIssueSnapshot,
        expected_content_sha256: &str,
        expected_ledger_revision: u64,
        input: PlanInput,
    ) -> Result<WorkbenchView, String> {
        if snapshot.issue.content_sha256 != expected_content_sha256 {
            return Err("GitHub Issue 内容已变化，请重新预览并确认后再导入。".into());
        }
        let task_id = snapshot.task_id;
        let source = TaskSourceIdentity::GitHub(snapshot.issue);
        crate::task_document::validate_source_identity(&source)?;
        let mut plan = self.plan_input(projects, input, task_id.clone(), 1)?;
        let project_id = plan.project_id.clone();
        let runtime = self
            .runtime
            .active
            .lock()
            .map_err(|_| "受控派发状态不可用".to_string())?;
        if runtime.contains_key(&task_id) {
            return Err("受控执行正在运行，不能预留新任务".into());
        }
        let ledger = self.ledger_without_notification()?;
        let before_claim = ledger
            .queue_snapshot()
            .map_err(|error| error.to_string())?;
        if before_claim.revision != expected_ledger_revision {
            return Err(LedgerError::Stale.to_string());
        }
        let planned_generation = before_claim
            .generation
            .checked_add(1)
            .ok_or_else(|| "任务代次已到上限，不能创建新的来源计划".to_string())?;
        let store = self.document_store(&task_id, planned_generation)?;
        let mut claim_failure = None;
        let claimed = ledger
            .claim_checked_at_revision(
                &task_id,
                &project_id,
                &self.owner_id,
                expected_ledger_revision,
                || {
                    if store.exists() {
                        claim_failure =
                            Some("目标任务文档已经存在，不能覆盖或导入；旧文档未修改。".into());
                        return Err(LedgerError::DocumentGate);
                    }
                    Ok(())
                },
            )
            .map_err(|error| claim_failure.unwrap_or_else(|| error.to_string()))?;
        plan.generation = claimed.generation;
        if store.exists() {
            let rollback = ledger.cancel_reservation_checked_exact(
                &project_id,
                &self.owner_id,
                &task_id,
                claimed.generation,
                claimed.revision,
                |active| {
                    if runtime.contains_key(&task_id) || active.phase != Phase::Reserved {
                        Err(LedgerError::DocumentGate)
                    } else {
                        Ok(())
                    }
                },
            );
            drop(runtime);
            self.notify_workbench_change_if(true);
            return Err(match rollback {
                Ok(_) => {
                    "目标任务文档已存在，未覆盖旧文件；本次新建且未派发的占用已精确回滚。"
                        .into()
                }
                Err(_) => {
                    "目标任务文档已存在，未覆盖旧文件；自动回滚未完成，占用已保留并可在工作台取消对应预留后重试。"
                        .into()
                }
            });
        }
        #[cfg(test)]
        let injected_failure = self
            .test_fail_next_source_document_create
            .swap(false, std::sync::atomic::Ordering::SeqCst);
        #[cfg(not(test))]
        let injected_failure = false;
        let persisted = if injected_failure {
            Err("注入的文档落盘失败".to_string())
        } else {
            store
                .create_with_source_without_notification(plan, Some(source))
                .map(|(_, changed)| changed)
        };
        if persisted.is_err() {
            #[cfg(test)]
            let fail_rollback = self
                .test_fail_next_source_rollback
                .swap(false, std::sync::atomic::Ordering::SeqCst);
            #[cfg(not(test))]
            let fail_rollback = false;
            let rollback = ledger.cancel_reservation_checked_exact(
                &project_id,
                &self.owner_id,
                &task_id,
                claimed.generation,
                claimed.revision,
                |active| {
                    if fail_rollback
                        || runtime.contains_key(&task_id)
                        || store.exists()
                        || active.phase != Phase::Reserved
                    {
                        Err(LedgerError::DocumentGate)
                    } else {
                        Ok(())
                    }
                },
            );
            drop(runtime);
            self.notify_workbench_change_if(true);
            return Err(match rollback {
                Ok(_) => {
                    "GitHub Issue 来源计划落盘失败；本次新建且未派发的占用已精确回滚，请重新预览后再试。"
                        .into()
                }
                Err(_) => {
                    "GitHub Issue 来源计划落盘失败；自动回滚未完成，占用已保留并可在工作台取消对应预留后重试。"
                        .into()
                }
            });
        }
        drop(runtime);
        self.notify_workbench_change_if(true);
        self.workbench_selected(Some(&task_id))
    }

    pub(super) fn attach_plan(
        &self,
        projects: &ProjectStore,
        task_id: &str,
        generation: u64,
        expected_revision: u64,
        input: PlanInput,
    ) -> Result<WorkbenchView, String> {
        let (snapshot, store) = self.current_store(task_id, generation, expected_revision, true)?;
        let active = snapshot
            .active
            .as_ref()
            .ok_or_else(|| "没有当前主任务".to_string())?;
        if !active.phase.is_reserved() || active.project_id != input.project_id {
            return Err("仅可为当前未派发任务补全计划".into());
        }
        let plan = self.plan_input(projects, input, task_id.to_owned(), generation)?;
        let source = if store.exists() {
            store.snapshot()?.source
        } else if crate::task_document::is_sourced_plan_task_id(task_id) {
            return Err("来源任务计划尚未落档，请取消当前预留后从看板重新进入".into());
        } else {
            None
        };
        store.create_with_source(plan, source)?;
        self.workbench_selected(Some(task_id))
    }

    pub(super) fn create_task(
        &self,
        projects: &ProjectStore,
        input: PlanInput,
    ) -> Result<WorkbenchView, String> {
        let task_id = format!(
            "task-{}-{}",
            self.owner_id,
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        );
        // Validate all user input and paths before claiming occupancy.
        let mut plan = self.plan_input(projects, input, task_id.clone(), 1)?;
        let ledger = self.ledger()?;
        let snapshot = ledger
            .claim_checked(&plan.task_id, &plan.project_id, &self.owner_id, || Ok(()))
            .map_err(|error| error.to_string())?;
        plan.generation = snapshot.generation;
        // Failure retains the reservation; attach_task_plan repairs only a
        // missing document, never silently releases or overwrites an existing one.
        self.document_store(&plan.task_id, plan.generation)?
            .create(plan)?;
        self.workbench_selected(Some(&task_id))
    }

    pub(crate) fn current_store(
        &self,
        task_id: &str,
        generation: u64,
        revision: u64,
        require_owner: bool,
    ) -> Result<(Snapshot, DocumentStore), String> {
        let ledger = self.ledger()?;
        let snapshot = self.exact_active_snapshot(&ledger, task_id, generation, revision)?;
        let active = snapshot
            .active
            .as_ref()
            .ok_or_else(|| "没有当前主任务".to_string())?;
        if require_owner
            && (active.owner_id != self.owner_id || active.phase == Phase::RecoveryRequired)
        {
            return Err("任务归属或执行状态待核实，当前仅可查看".into());
        }
        let store = self.document_store(task_id, generation)?;
        Ok((snapshot, store))
    }

    /// Task-level dispatch reads one exact active slot without gating on the
    /// global ledger revision, which may advance when another slot changes.
    pub(crate) fn current_dispatch_store(
        &self,
        task_id: &str,
        generation: u64,
    ) -> Result<(Snapshot, DocumentStore), String> {
        let ledger = self.ledger()?;
        let snapshot = self.exact_dispatch_snapshot(&ledger, task_id, generation)?;
        let active = snapshot
            .active
            .as_ref()
            .ok_or_else(|| "没有当前主任务".to_string())?;
        if active.owner_id != self.owner_id || active.phase == Phase::RecoveryRequired {
            return Err("任务归属或执行状态待核实，当前仅可查看".into());
        }
        let store = self.document_store(task_id, generation)?;
        Ok((snapshot, store))
    }

    fn exact_active_snapshot(
        &self,
        ledger: &Ledger,
        task_id: &str,
        generation: u64,
        revision: u64,
    ) -> Result<Snapshot, String> {
        let snapshot = ledger.queue_snapshot().map_err(|error| error.to_string())?;
        if snapshot.revision != revision {
            return Err("任务代次或版本已变化，请刷新".into());
        }
        let slot = snapshot
            .active_tasks
            .iter()
            .find(|slot| slot.task.task_id == task_id && slot.generation == generation)
            .cloned()
            .ok_or_else(|| "没有当前主任务".to_string())?;
        Ok(Snapshot {
            revision: snapshot.revision,
            generation: slot.generation,
            active: Some(slot.task),
        })
    }

    fn exact_dispatch_snapshot(
        &self,
        ledger: &Ledger,
        task_id: &str,
        generation: u64,
    ) -> Result<Snapshot, String> {
        let snapshot = ledger.queue_snapshot().map_err(|error| error.to_string())?;
        let slot = snapshot
            .active_tasks
            .iter()
            .find(|slot| slot.task.task_id == task_id && slot.generation == generation)
            .cloned()
            .ok_or_else(|| "任务代次或版本已变化，请刷新".to_string())?;
        Ok(Snapshot {
            revision: snapshot.revision,
            generation: slot.generation,
            active: Some(slot.task),
        })
    }

    pub(crate) fn cancel_reservation(
        &self,
        task_id: &str,
        generation: u64,
        expected_revision: u64,
    ) -> Result<TaskLedgerView, String> {
        let runtime = self
            .runtime
            .active
            .lock()
            .map_err(|_| "受控派发状态不可用".to_string())?;
        self.cancel_reservation_holding_runtime(runtime, task_id, generation, expected_revision)
    }

    pub(crate) fn cancel_reservation_holding_runtime(
        &self,
        runtime: std::sync::MutexGuard<
            '_,
            std::collections::HashMap<String, crate::task_dispatch::ActiveDispatch>,
        >,
        task_id: &str,
        generation: u64,
        expected_revision: u64,
    ) -> Result<TaskLedgerView, String> {
        if runtime.contains_key(task_id) {
            return Err("受控执行正在运行，不能取消任务占用".into());
        }
        let store = self.document_store(task_id, generation)?;
        let ledger = self.ledger_without_notification()?;
        let snapshot =
            self.exact_active_snapshot(&ledger, task_id, generation, expected_revision)?;
        let project_id = snapshot
            .active
            .as_ref()
            .ok_or_else(|| "没有当前主任务".to_string())?
            .project_id
            .clone();
        let mut failure = None;
        match ledger.cancel_reservation_checked_exact(
            &project_id,
            &self.owner_id,
            task_id,
            generation,
            expected_revision,
            |active| match verify_undispatched_reservation_document(
                &store, active, task_id, generation,
            ) {
                Ok(()) => Ok(()),
                Err(message) => {
                    failure = Some(message);
                    Err(LedgerError::DocumentGate)
                }
            },
        ) {
            Ok(_) => {}
            Err(error) => return Err(failure.unwrap_or_else(|| error.to_string())),
        }
        drop(runtime);
        self.notify_workbench_change_if(true);
        let snapshot = ledger.queue_snapshot().map_err(|error| error.to_string())?;
        Ok(self.ledger_view(&snapshot, Some(task_id)))
    }

    pub(super) fn run_external_operation<F>(
        &self,
        context: ExternalOperationContext<'_>,
        input: ExternalOperationInput,
        execute: F,
    ) -> Result<WorkbenchView, String>
    where
        F: FnOnce() -> crate::teambition::ExternalExecution,
    {
        let (snapshot, store) = self.current_store(
            context.task_id,
            context.generation,
            context.expected_revision,
            true,
        )?;
        let project_id = snapshot
            .active
            .as_ref()
            .ok_or_else(|| "没有当前主任务".to_string())?
            .project_id
            .clone();
        let runtime = self
            .runtime
            .active
            .lock()
            .map_err(|_| "受控派发状态不可用".to_string())?;
        if runtime.contains_key(context.task_id) {
            return Err("受控执行正在运行，不能执行外部操作".into());
        }
        let mut failure = None;
        let result = self
            .ledger_without_notification()?
            .with_owned_active_task_exact(
                &project_id,
                &self.owner_id,
                context.task_id,
                context.generation,
                context.expected_revision,
                |active| match reserve_external_intent(
                    &store,
                    active,
                    &context,
                    &input,
                    now_millis(),
                ) {
                    Ok(value) => Ok(value),
                    Err(message) => {
                        failure = Some(message);
                        Err(LedgerError::DocumentGate)
                    }
                },
            );
        let (outcome, changed) = match result {
            Ok(value) => value,
            Err(error) => return Err(failure.unwrap_or_else(|| error.to_string())),
        };
        drop(runtime);
        self.notify_workbench_change_if(changed);
        let pending = match outcome {
            ExternalIntentOutcome::Duplicate => {
                return self.workbench_selected(Some(context.task_id));
            }
            ExternalIntentOutcome::Reserved(pending) => *pending,
        };
        let execution = execute();
        store.complete_external_receipt(&pending, execution.status, execution.detail)?;
        self.workbench_selected(Some(context.task_id))
    }

    pub(super) fn record_external_receipt(
        &self,
        context: ExternalOperationContext<'_>,
        input: ExternalReceiptInput,
    ) -> Result<WorkbenchView, String> {
        let (snapshot, store) = self.current_store(
            context.task_id,
            context.generation,
            context.expected_revision,
            true,
        )?;
        let project_id = snapshot
            .active
            .as_ref()
            .ok_or_else(|| "没有当前主任务".to_string())?
            .project_id
            .clone();
        let runtime = self
            .runtime
            .active
            .lock()
            .map_err(|_| "受控派发状态不可用".to_string())?;
        if runtime.contains_key(context.task_id) {
            return Err("受控执行正在运行，不能登记外部回执".into());
        }
        let mut failure = None;
        let changed = match self
            .ledger_without_notification()?
            .with_owned_active_task_exact(
                &project_id,
                &self.owner_id,
                context.task_id,
                context.generation,
                context.expected_revision,
                |active| match store_external_receipt(
                    &store,
                    active,
                    &context,
                    &input,
                    now_millis(),
                ) {
                    Ok(changed) => Ok(changed),
                    Err(message) => {
                        failure = Some(message);
                        Err(LedgerError::DocumentGate)
                    }
                },
            ) {
            Ok(changed) => changed,
            Err(error) => return Err(failure.unwrap_or_else(|| error.to_string())),
        };
        drop(runtime);
        self.notify_workbench_change_if(changed);
        self.workbench_selected(Some(context.task_id))
    }

    pub(super) fn generate_diagnostic_report(
        &self,
        task_id: &str,
        generation: u64,
        expected_revision: u64,
        expected_document_revision: u64,
        input: &DiagnosticReportInput,
    ) -> Result<WorkbenchView, String> {
        let (snapshot, store) = self.current_store(task_id, generation, expected_revision, true)?;
        let project_id = snapshot
            .active
            .as_ref()
            .ok_or_else(|| "没有当前主任务".to_string())?
            .project_id
            .clone();
        let runtime = self
            .runtime
            .active
            .lock()
            .map_err(|_| "受控派发状态不可用".to_string())?;
        if runtime.contains_key(task_id) {
            return Err("受控执行正在运行或收尾，暂不能生成排障报告".into());
        }
        let mut failure = None;
        let changed = match self
            .ledger_without_notification()?
            .with_owned_active_task_exact(
                &project_id,
                &self.owner_id,
                task_id,
                generation,
                expected_revision,
                |active| match store.write_diagnostic_report_without_notification(
                    expected_document_revision,
                    task_id,
                    generation,
                    &active.project_id,
                    input,
                ) {
                    Ok((_, changed)) => Ok(changed),
                    Err(message) => {
                        failure = Some(message);
                        Err(LedgerError::DocumentGate)
                    }
                },
            ) {
            Ok(changed) => changed,
            Err(error) => return Err(failure.unwrap_or_else(|| error.to_string())),
        };
        drop(runtime);
        self.notify_workbench_change_if(changed);
        self.workbench_selected(Some(task_id))
    }

    pub(super) fn store_readonly_query_evidence(
        &self,
        task_id: &str,
        generation: u64,
        evidence: &crate::data_mcp::QueryEvidence,
        parent_artifact_id: Option<&str>,
        register_source: bool,
    ) -> Result<bool, String> {
        let store = self.document_store(task_id, generation)?;
        let ledger = self.ledger_without_notification()?;
        let mut changed = None;
        for _ in 0..3 {
            let snapshot = ledger.queue_snapshot().map_err(|error| error.to_string())?;
            let active = snapshot
                .active_tasks
                .iter()
                .find(|slot| slot.task.task_id == task_id && slot.generation == generation)
                .ok_or_else(|| "任务代次或版本已变化，未能登记查询证据".to_string())?;
            let project_id = active.task.project_id.clone();
            let expected_revision = snapshot.revision;
            let mut failure = None;
            match ledger.with_owned_active_task_exact(
                &project_id,
                &self.owner_id,
                task_id,
                generation,
                expected_revision,
                |active| {
                    let outcome = if register_source {
                        store
                            .append_query_evidence_without_notification(
                                task_id,
                                generation,
                                &active.project_id,
                                evidence,
                                parent_artifact_id,
                            )
                            .map(|(_, changed)| changed)
                    } else {
                        match parent_artifact_id {
                            Some(parent_artifact_id) => store
                                .append_unregistered_query_evidence_without_notification(
                                    task_id,
                                    generation,
                                    &active.project_id,
                                    evidence,
                                    parent_artifact_id,
                                )
                                .map(|(_, changed)| changed),
                            None => Err("旧证据续查缺少原证据标识".into()),
                        }
                    };
                    match outcome {
                        Ok(changed) => Ok(changed),
                        Err(message) => {
                            failure = Some(message);
                            Err(LedgerError::DocumentGate)
                        }
                    }
                },
            ) {
                Ok(value) => {
                    changed = Some(value);
                    break;
                }
                Err(LedgerError::Stale) => continue,
                Err(error) => return Err(failure.unwrap_or_else(|| error.to_string())),
            }
        }
        let Some(changed) = changed else {
            return Err("任务账本持续变化，未能安全登记查询证据".into());
        };
        self.notify_workbench_change_if(changed);
        Ok(changed)
    }

    pub(super) fn read_diagnostic_report(
        &self,
        task_id: &str,
        generation: u64,
        expected_document_revision: u64,
        artifact_id: &str,
    ) -> Result<DiagnosticReportView, String> {
        let snapshot = self
            .ledger_without_notification()?
            .queue_snapshot()
            .map_err(|error| error.to_string())?;
        let active = snapshot
            .active_tasks
            .iter()
            .find(|slot| slot.task.task_id == task_id && slot.generation == generation)
            .ok_or_else(|| "没有当前主任务".to_string())?;
        let store = self.document_store(task_id, generation)?;
        let report = store.read_diagnostic_report(
            expected_document_revision,
            task_id,
            generation,
            artifact_id,
        )?;
        if report.project_id != active.task.project_id {
            return Err("任务计划与当前账本不匹配，拒绝读取报告".into());
        }
        Ok(report)
    }

    pub(super) fn reconcile_external_receipt(
        &self,
        task_id: &str,
        generation: u64,
        expected_revision: u64,
        expected_document_revision: u64,
        input: ExternalReceiptReconciliationInput,
    ) -> Result<WorkbenchView, String> {
        validate_manual_reconciliation_input(&input.result, &input.basis)?;
        let (snapshot, store) =
            self.current_store(task_id, generation, expected_revision, false)?;
        let project_id = snapshot
            .active
            .as_ref()
            .ok_or_else(|| "没有当前主任务".to_string())?
            .project_id
            .clone();
        let runtime = self
            .runtime
            .active
            .lock()
            .map_err(|_| "受控派发状态不可用".to_string())?;
        if runtime.contains_key(task_id) {
            return Err("受控执行仍在收尾，请稍后重新核对".into());
        }
        let mut failure = None;
        let changed = match self
            .ledger_without_notification()?
            .with_reconcilable_active_task_exact(
                &project_id,
                &self.owner_id,
                task_id,
                generation,
                expected_revision,
                |active, same_owner| match reconcile_receipt_document(
                    &store,
                    active,
                    same_owner,
                    task_id,
                    generation,
                    expected_document_revision,
                    &input,
                ) {
                    Ok(changed) => Ok(changed),
                    Err(message) => {
                        failure = Some(message);
                        Err(LedgerError::DocumentGate)
                    }
                },
            ) {
            Ok(changed) => changed,
            Err(error) => return Err(failure.unwrap_or_else(|| error.to_string())),
        };
        drop(runtime);
        self.notify_workbench_change_if(changed);
        self.workbench_selected(Some(task_id))
    }

    pub(super) fn preview_external_reconciliation(
        &self,
        task_id: &str,
        generation: u64,
        expected_revision: u64,
        expected_document_revision: u64,
        receipt_id: &str,
    ) -> Result<ExternalReceipt, String> {
        let runtime = self
            .runtime
            .active
            .lock()
            .map_err(|_| "受控派发状态不可用".to_string())?;
        if runtime.contains_key(task_id) {
            return Err("受控执行仍在收尾，请稍后重新核对".into());
        }
        let (snapshot, store) =
            self.current_store(task_id, generation, expected_revision, false)?;
        let active = snapshot
            .active
            .as_ref()
            .ok_or_else(|| "没有当前主任务".to_string())?;
        let document = store
            .snapshot()
            .map_err(|error| format!("任务文档无法核实，不能登记人工核实：{error}"))?;
        if document.plan.task_id != task_id
            || document.plan.generation != generation
            || document.plan.project_id != active.project_id
        {
            return Err("任务计划与当前账本不匹配，不能登记人工核实".into());
        }
        if document.revision != expected_document_revision {
            return Err("任务文档已变化，请重新核对后再登记人工核实".into());
        }
        let receipt = document
            .external_receipts
            .iter()
            .find(|receipt| receipt.receipt_id == receipt_id)
            .cloned()
            .ok_or_else(|| "待核实的原外部回执不存在，请刷新".to_string())?;
        let same_owner = active.owner_id == self.owner_id;
        let owner_exited = !same_owner && owner_has_exited(&active.owner_id);
        reconcile_receipt_eligibility(&receipt, same_owner, owner_exited)?;
        Ok(receipt)
    }

    pub(super) fn recover(
        &self,
        projects: &ProjectStore,
        task_id: &str,
        generation: u64,
        revision: u64,
        release: bool,
    ) -> Result<WorkbenchView, String> {
        let store = self.document_store(task_id, generation)?;
        let runtime = self
            .runtime
            .active
            .lock()
            .map_err(|_| "受控派发状态不可用".to_string())?;
        if runtime.contains_key(task_id) {
            return Err("受控执行正在运行，不能恢复预留".into());
        }
        let ledger = self.ledger_without_notification()?;
        let snapshot = self.exact_active_snapshot(&ledger, task_id, generation, revision)?;
        let active = snapshot
            .active
            .as_ref()
            .ok_or_else(|| "没有当前主任务".to_string())?;
        if !active.phase.is_reserved() {
            return Err("已有派发意图，不能使用未派发预留恢复；占用继续保留".into());
        }
        if !release {
            let project = projects
                .list()?
                .into_iter()
                .find(|p| p.id == active.project_id)
                .ok_or_else(|| "请先重新登记该任务的已有项目，再接管预留".to_string())?;
            if crate::projects::normalize_project_dir(&project.path)?.to_string_lossy()
                != project.id
            {
                return Err("项目真实路径已变化，不能接管".into());
            }
        }
        let mut failure = None;
        let result = ledger.recover_reservation_checked_exact(
            ActiveTaskTarget {
                project_id: &active.project_id,
                owner_id: &self.owner_id,
                task_id,
                generation,
                revision,
            },
            release,
            |active| match verify_undispatched_reservation_document(
                &store, active, task_id, generation,
            ) {
                Ok(()) => Ok(()),
                Err(message) => {
                    failure = Some(message);
                    Err(LedgerError::DocumentGate)
                }
            },
        );
        if let Err(error) = result {
            return Err(failure.unwrap_or_else(|| error.to_string()));
        }
        drop(runtime);
        self.notify_workbench_change_if(true);
        self.workbench_selected(Some(task_id))
    }
}

fn task_source_identity(
    source: agentterm_core::repository::TeambitionPlanSource,
) -> TaskSourceIdentity {
    TaskSourceIdentity::Teambition(crate::task_document::TeambitionSourceIdentity {
        board_task_id: source.board_task_id,
        source_system: "teambition".into(),
        source_organization_id: source.source_organization_id,
        source_project_id: source.source_project_id,
        source_task_id: source.source_task_id,
        title: source.title,
        description: source.description,
    })
}

fn github_issue_preview(snapshot: crate::github_issue::GitHubIssueSnapshot) -> GitHubIssuePreview {
    GitHubIssuePreview {
        reference: snapshot.reference.canonical(),
        task_id: snapshot.task_id,
        content_sha256: snapshot.issue.content_sha256.clone(),
        source: TaskSourceIdentity::GitHub(snapshot.issue),
    }
}

enum ExternalIntentOutcome {
    Duplicate,
    Reserved(Box<ExternalReceipt>),
}

fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn reserve_external_intent(
    store: &DocumentStore,
    active: &ActiveTask,
    context: &ExternalOperationContext<'_>,
    input: &ExternalOperationInput,
    now: u64,
) -> Result<(ExternalIntentOutcome, bool), String> {
    let document = store
        .snapshot()
        .map_err(|error| format!("任务文档无法核实，不能执行外部操作：{error}"))?;
    if document.plan.task_id != context.task_id
        || document.plan.generation != context.generation
        || document.plan.project_id != active.project_id
    {
        return Err("任务计划与当前账本不匹配，不能执行外部操作".into());
    }
    if let Some(receipt) = document
        .external_receipts
        .iter()
        .find(|receipt| receipt.idempotency_key == input.idempotency_key)
    {
        if receipt.operation_kind != input.operation_kind
            || receipt.external_system != input.external_system
            || receipt.external_object != input.external_object
            || receipt.action != input.action
            || receipt.authorization_id != input.authorization_id
            || receipt.artifact_binding_sha256 != context.binding
        {
            return Err("幂等键已用于不同请求，请核实原回执".into());
        }
        return Ok((ExternalIntentOutcome::Duplicate, false));
    }
    if document.revision != context.document_revision {
        return Err("任务文档已变化，请重新核对授权和产物".into());
    }
    let binding = document.artifact_binding(&input.artifact_ids)?;
    if binding != context.binding {
        return Err("产物版本已变化，请重新核实".into());
    }
    let authorization = document
        .authorizations
        .iter()
        .find(|item| item.authorization_id == input.authorization_id)
        .ok_or("外部操作引用的授权不存在")?;
    if authorization.object != input.external_object
        || authorization.action != input.action
        || authorization.artifact_binding_sha256 != binding
        || authorization
            .expires_at_ms
            .is_some_and(|expires| now > expires)
    {
        return Err("外部操作与对象、动作、产物版本或授权有效期不一致".into());
    }
    let pending = ExternalReceipt {
        receipt_id: format!(
            "receipt-{:x}",
            Sha256::digest(input.idempotency_key.as_bytes())
        ),
        operation_kind: input.operation_kind.clone(),
        external_system: input.external_system.clone(),
        external_object: input.external_object.clone(),
        action: input.action.clone(),
        authorization_id: input.authorization_id.clone(),
        idempotency_key: input.idempotency_key.clone(),
        status: "UNKNOWN".into(),
        detail: "已登记执行意图，外部结果待核实".into(),
        artifact_binding_sha256: binding,
        recorded_at_ms: now,
        awaiting_result: true,
        verified_execution: false,
        manual_reconciliation: None,
    };
    let (_, changed) = store
        .reserve_external_receipt_without_notification(context.document_revision, pending.clone())
        .map_err(|error| format!("登记外部操作意图失败，未执行外部操作：{error}"))?;
    Ok((ExternalIntentOutcome::Reserved(Box::new(pending)), changed))
}

fn store_external_receipt(
    store: &DocumentStore,
    active: &ActiveTask,
    context: &ExternalOperationContext<'_>,
    input: &ExternalReceiptInput,
    now: u64,
) -> Result<bool, String> {
    let document = store
        .snapshot()
        .map_err(|error| format!("任务文档无法核实，不能登记外部回执：{error}"))?;
    if document.plan.task_id != context.task_id
        || document.plan.generation != context.generation
        || document.plan.project_id != active.project_id
    {
        return Err("任务计划与当前账本不匹配，不能登记外部回执".into());
    }
    if document.revision != context.document_revision {
        return Err("任务文档已变化，请重新核对后再登记回执".into());
    }
    let binding = document.artifact_binding(&input.artifact_ids)?;
    if binding != context.binding {
        return Err("产物版本已变化，请重新核对授权和回执".into());
    }
    let receipt = ExternalReceipt {
        receipt_id: input.receipt_id.clone(),
        operation_kind: input.operation_kind.clone(),
        external_system: input.external_system.clone(),
        external_object: input.external_object.clone(),
        action: input.action.clone(),
        authorization_id: input.authorization_id.clone(),
        idempotency_key: input.idempotency_key.clone(),
        status: input.status.clone(),
        detail: input.detail.clone(),
        artifact_binding_sha256: binding,
        recorded_at_ms: now,
        awaiting_result: false,
        verified_execution: false,
        manual_reconciliation: None,
    };
    let (_, changed) = store
        .record_external_receipt_checked_without_notification(context.document_revision, receipt)
        .map_err(|error| format!("登记外部回执失败：{error}"))?;
    Ok(changed)
}

fn verify_undispatched_reservation_document(
    store: &DocumentStore,
    active: &ActiveTask,
    task_id: &str,
    generation: u64,
) -> Result<(), String> {
    if !store.exists() {
        return Ok(());
    }
    let document = store
        .snapshot()
        .map_err(|error| format!("任务文档无法核实，占用继续保留：{error}"))?;
    if document.plan.task_id != task_id
        || document.plan.generation != generation
        || document.plan.project_id != active.project_id
    {
        return Err("任务计划与当前账本不匹配，占用继续保留，需核实".into());
    }
    if !document.events.is_empty() {
        return Err("任务已有派发或执行记录；占用继续保留，需核实".into());
    }
    ensure_no_unresolved_receipt(&document, "任务继续保持占用；请先核对并登记结果")
}

fn ensure_no_unresolved_receipt(
    document: &crate::task_document::Document,
    suffix: &str,
) -> Result<(), String> {
    if let Some(receipt) = document
        .external_receipts
        .iter()
        .find(|receipt| receipt.is_unresolved())
    {
        return Err(format!(
            "外部回执 {} 尚未核实（{}），{suffix}",
            receipt.receipt_id,
            if receipt.awaiting_result {
                "等待结果"
            } else {
                "UNKNOWN"
            }
        ));
    }
    Ok(())
}

fn reconcile_receipt_document(
    store: &DocumentStore,
    active: &ActiveTask,
    same_owner: bool,
    task_id: &str,
    generation: u64,
    expected_document_revision: u64,
    input: &ExternalReceiptReconciliationInput,
) -> Result<bool, String> {
    let document = store
        .snapshot()
        .map_err(|error| format!("任务文档无法核实，不能登记人工核实：{error}"))?;
    if document.plan.task_id != task_id
        || document.plan.generation != generation
        || document.plan.project_id != active.project_id
    {
        return Err("任务计划与当前账本不匹配，不能登记人工核实".into());
    }
    if document.revision != expected_document_revision {
        return Err("任务文档已变化，请重新核对后再登记人工核实".into());
    }
    let receipt = document
        .external_receipts
        .iter()
        .find(|receipt| receipt.receipt_id == input.receipt_id)
        .ok_or_else(|| "待核实的原外部回执不存在，请刷新".to_string())?;
    if receipt.manual_reconciliation.is_none() {
        reconcile_receipt_eligibility(receipt, same_owner, !same_owner)?;
    }
    let (_, changed) = store
        .reconcile_external_receipt_without_notification(
            expected_document_revision,
            &input.receipt_id,
            &input.result,
            &input.basis,
            now_millis(),
        )
        .map_err(|error| format!("登记人工核实失败：{error}"))?;
    Ok(changed)
}

fn reconcile_receipt_eligibility(
    receipt: &ExternalReceipt,
    same_owner: bool,
    owner_exited: bool,
) -> Result<(), String> {
    if receipt.manual_reconciliation.is_some() {
        return Err("该回执已完成人工核实，拒绝重复确认或覆盖".into());
    }
    if !receipt.is_unresolved() {
        return Err("该回执已不是待核实状态，不能登记人工核实".into());
    }
    if same_owner && receipt.awaiting_result {
        return Err("当前后端仍可能正在等待外部结果，请等待结果或重启后再核对".into());
    }
    if !same_owner && !owner_exited {
        return Err("原执行后端仍存活或无法证明已经退出，暂不能人工核实".into());
    }
    Ok(())
}

fn external_receipt_reconciliation_view(
    receipt: &ExternalReceipt,
    runtime_busy: bool,
    owner_is_current: bool,
    owner_exited: bool,
) -> ExternalReceiptReconciliationView {
    let blocker = if receipt.manual_reconciliation.is_some() {
        Some("该回执已完成人工核实；任务占用仍需另行接回、结束或取消".into())
    } else if !receipt.is_unresolved() {
        Some("该回执已不是待核实状态".into())
    } else if runtime_busy {
        Some("受控执行仍在收尾，请稍后重新核对".into())
    } else if owner_is_current && receipt.awaiting_result {
        Some("当前后端仍可能正在等待外部结果，请等待结果或重启后再核对".into())
    } else if !owner_is_current && !owner_exited {
        Some("原执行后端仍存活或无法证明已经退出，暂不能人工核实".into())
    } else {
        None
    };
    ExternalReceiptReconciliationView {
        receipt_id: receipt.receipt_id.clone(),
        eligible: blocker.is_none(),
        blocker,
    }
}

fn recovery_observation_name(observation: crate::task_relay::RecoveryObservation) -> &'static str {
    match observation {
        crate::task_relay::RecoveryObservation::LaunchUncertain => "launchUncertain",
        crate::task_relay::RecoveryObservation::Exited => "exited",
        crate::task_relay::RecoveryObservation::Alive => "alive",
        crate::task_relay::RecoveryObservation::Reused => "reused",
        crate::task_relay::RecoveryObservation::Unknown => "unknown",
    }
}

fn manual_completion_decision_state(
    document: &Document,
    decision: &ManualReleaseDecision,
    artifacts_verified: bool,
    evidence_verified: bool,
) -> TaskHistoryManualDecisionState {
    if !decision.artifact_binding_matches(document) || !artifacts_verified {
        return TaskHistoryManualDecisionState::ArtifactsInvalidated;
    }
    if decision.evidence.as_ref() != document.evidence.as_ref() || !evidence_verified {
        return TaskHistoryManualDecisionState::EvidenceInvalidated;
    }
    TaskHistoryManualDecisionState::ManualCompletionVerified
}

struct ReleaseDecisionRecorder<'a> {
    store: &'a DocumentStore,
    task_id: &'a str,
    generation: u64,
    manual: bool,
    expected_document_revision: u64,
    kind: ManualDecisionKind,
    revision: u64,
    failure: Option<String>,
    decision_recorded: bool,
    decision_changed: bool,
    decision_document_revision: u64,
    document_guard: Option<crate::journal::JournalLock>,
}

impl ReleaseDecisionRecorder<'_> {
    fn verify(&mut self, active: &ActiveTask) -> Result<(), LedgerError> {
        let guard = match self.store.lock_for_release() {
            Ok(guard) => guard,
            Err(message) => {
                self.failure = Some(format!("任务文档无法锁定，占用继续保留：{message}"));
                return Err(LedgerError::DocumentGate);
            }
        };
        let document = match self.store.snapshot_for_release(&guard) {
            Ok(document) => document,
            Err(error) => {
                self.failure = Some(format!("任务文档无法核实，占用继续保留：{error}"));
                return Err(LedgerError::DocumentGate);
            }
        };
        if let Err(message) = verify_release_document(
            self.store,
            &document,
            active,
            self.task_id,
            self.generation,
            self.manual,
        ) {
            self.failure = Some(message);
            return Err(LedgerError::DocumentGate);
        }
        match self.store.record_manual_release_decision_locked(
            &guard,
            self.expected_document_revision,
            self.kind,
            self.revision,
            now_millis(),
        ) {
            Ok((document, changed)) => {
                self.decision_recorded = true;
                self.decision_changed = changed;
                self.decision_document_revision = document.revision;
                self.document_guard = Some(guard);
                Ok(())
            }
            Err(message) => {
                self.failure = Some(format!("{message}；任务占用继续保留"));
                Err(LedgerError::DocumentGate)
            }
        }
    }
}

fn verify_release_document(
    store: &DocumentStore,
    document: &Document,
    active: &ActiveTask,
    task_id: &str,
    generation: u64,
    manual: bool,
) -> Result<(), String> {
    if document.plan.task_id != task_id
        || document.plan.generation != generation
        || document.plan.project_id != active.project_id
    {
        return Err("任务计划与当前账本不匹配，占用继续保留".into());
    }
    ensure_no_unresolved_receipt(document, "任务继续保持占用；请先核对并登记结果")?;
    let assessment = crate::task_relay::assess_recovery(document);
    let all_exited = !assessment.is_empty()
        && assessment
            .iter()
            .all(|attempt| attempt.observation == crate::task_relay::RecoveryObservation::Exited);
    if manual {
        if !matches!(
            active.phase,
            Phase::WaitingInput | Phase::RecoveryRequired | Phase::RecoveredReserved
        ) {
            return Err("当前任务阶段不能人工结束".into());
        }
        if !all_exited {
            return Err("执行进程尚未全部确认退出，任务继续保持占用；请先重新核对".into());
        }
        return Ok(());
    }
    if active.phase != Phase::WaitingInput {
        return Err("只有等待输入状态可以确认完成；待核实或已接回任务请人工结束".into());
    }
    if !store.evidence_valid_for_document(document) {
        return Err("任务没有通过核验的完整独立证据，不能确认完成；占用继续保留".into());
    }
    if !all_exited {
        return Err("执行进程尚未全部确认退出，不能确认完成；占用继续保留".into());
    }
    Ok(())
}
