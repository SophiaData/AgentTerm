mod acp;
mod autopilot;
mod codex_sessions;
mod daemon_client;
mod data_mcp;
mod document_preview;
mod external_links;
mod github_issue;
use agentterm_core::journal;
mod project_files;
mod projects;
mod resource_usage;
mod schedule_mcp;
mod scheduled_tasks;
mod session_history;
mod sessions;
mod task_board;
mod task_commands;
mod task_dispatch;
pub mod task_document;
pub use agentterm_core::task_ledger;
mod task_process;
pub mod task_relay;
mod task_team;
mod teambition;
mod terminal_clipboard;
mod tools;
mod tray;
mod updates;
mod worktree;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SyncSender};
use std::sync::{Arc, Condvar, Mutex};
use tauri::{Emitter, Manager, WindowEvent};

struct SchedulerTickerStop(Arc<(Mutex<bool>, Condvar)>);

impl SchedulerTickerStop {
    fn new() -> Self {
        Self(Arc::new((Mutex::new(false), Condvar::new())))
    }

    fn stop(&self) {
        let (lock, cvar) = &*self.0;
        if let Ok(mut stopped) = lock.lock() {
            *stopped = true;
            cvar.notify_all();
        }
    }
}

struct WorkbenchChangeWorker {
    stop: Arc<AtomicBool>,
    wake: SyncSender<()>,
    thread: Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl WorkbenchChangeWorker {
    fn start(
        receiver: Receiver<()>,
        wake: SyncSender<()>,
        app_handle: tauri::AppHandle,
    ) -> std::io::Result<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let worker_stop = Arc::clone(&stop);
        let thread = std::thread::Builder::new()
            .name("agentterm-workbench-events".into())
            .spawn(move || {
                while !worker_stop.load(Ordering::SeqCst) {
                    match receiver.recv() {
                        Ok(()) => {
                            if worker_stop.load(Ordering::SeqCst) {
                                break;
                            }
                            if app_handle.emit("workbench:changed", ()).is_err() {
                                eprintln!("AgentTerm workbench change notification failed");
                            }
                        }
                        Err(_) => break,
                    }
                }
            })?;
        Ok(Self {
            stop,
            wake,
            thread: Mutex::new(Some(thread)),
        })
    }

    fn shutdown(&self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = self.wake.try_send(());
        let thread = self.thread.lock().ok().and_then(|mut slot| slot.take());
        if let Some(thread) = thread {
            let _ = thread.join();
        }
    }
}

impl Drop for WorkbenchChangeWorker {
    fn drop(&mut self) {
        self.shutdown();
    }
}

pub const PRODUCT_NAME: &str = "AgentTerm";

pub fn run() {
    let mut shutdown_complete = false;
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.show();
                let _ = window.unminimize();
                let _ = window.set_focus();
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .manage(projects::ProjectStore::default())
        .manage(sessions::SessionManager::default())
        .manage(acp::AcpPolicyStore::default())
        .manage(resource_usage::ResourceSampler::default())
        .manage(task_commands::TaskLedgerState::default())
        .manage(scheduled_tasks::Scheduler::default())
        .manage(schedule_mcp::ScheduleMcp::default())
        .manage(updates::UpdateManager::default())
        .manage(worktree::WorktreeManager::default())
        .invoke_handler(tauri::generate_handler![
            tools::detect_tools,
            projects::list_projects,
            projects::add_project,
            projects::remove_project,
            project_files::list_project_files,
            project_files::preview_project_file,
            project_files::reveal_project_file,
            sessions::start_session,
            sessions::list_sessions,
            sessions::list_external_sessions,
            sessions::list_external_session_history,
            sessions::preflight_external_session_resume,
            sessions::session_snapshot,
            sessions::write_session_input,
            sessions::block_session_input,
            sessions::resize_session,
            sessions::stop_session,
            sessions::forget_session,
            sessions::rename_session,
            sessions::session_history,
            codex_sessions::codex_connected_threads,
            codex_sessions::codex_verify_turn,
            codex_sessions::codex_steer_thread,
            codex_sessions::codex_interrupt_thread,
            external_links::open_external_link,
            terminal_clipboard::save_terminal_dropped_file,
            terminal_clipboard::save_terminal_clipboard_image,
            terminal_clipboard::read_terminal_clipboard_files,
            acp::acp_snapshot,
            acp::acp_send_prompt,
            acp::acp_cancel_turn,
            acp::acp_respond_permission,
            acp::acp_respond_permission_action,
            acp::acp_set_config_option,
            acp::acp_search_project_files,
            acp::acp_policy_shadow_snapshot,
            acp::acp_policy_shadow_set_enabled,
            acp::acp_policy_shadow_add_policy,
            acp::acp_policy_shadow_remove_policy,
            daemon_client::daemon_status,
            daemon_client::daemon_start,
            daemon_client::daemon_stop,
            daemon_client::daemon_rpc,
            daemon_client::daemon_pairing_link,
            task_commands::task_ledger_initialize,
            task_commands::task_ledger_snapshot,
            task_commands::claim_main_task,
            task_commands::cancel_main_task_reservation,
            task_commands::recover_main_task_reservation,
            task_commands::resume_main_task_after_recovery,
            task_commands::release_completed_task,
            task_commands::manual_end_task,
            task_commands::workbench_snapshot,
            task_commands::task_history_list,
            task_commands::task_history_detail,
            task_commands::preview_task_history_artifact,
            task_commands::create_workbench_task,
            task_commands::reserve_teambition_plan,
            task_commands::preview_github_issue,
            task_commands::reserve_github_issue_plan,
            task_commands::enqueue_workbench_task,
            task_commands::attach_queued_task_plan,
            task_commands::prepare_and_promote_next_queued_workbench_task,
            task_commands::cancel_queued_workbench_task,
            task_commands::promote_next_queued_workbench_task,
            task_commands::attach_task_plan,
            task_commands::reference_task_artifact,
            task_commands::record_task_authorization,
            task_commands::record_external_receipt,
            task_commands::reconcile_external_receipt,
            task_commands::execute_authorized_external_operation,
            task_commands::create_data_workflow_pack,
            task_commands::run_readonly_data_query,
            task_commands::refresh_readonly_query_evidence,
            task_commands::generate_diagnostic_report,
            task_commands::read_diagnostic_report,
            task_commands::associate_task_session,
            task_commands::reassociate_task_session_after_recovery,
            task_commands::dispatch_controlled_task,
            task_commands::dispatch_team_task,
            task_board::main_task_capacity,
            task_board::set_main_task_capacity,
            task_board::board_snapshot,
            task_board::board_update_task_assignment,
            task_board::board_create_task,
            task_board::board_import_task,
            task_board::handoff_workbench_task,
            teambition::query_teambition_tasks,
            task_board::board_attach_worktree,
            task_board::board_acquire_writer_lease,
            task_board::board_release_writer_lease,
            task_board::board_start_attempt,
            task_board::board_steer,
            task_board::board_add_review_comment,
            task_board::board_reviewer_decision,
            task_board::board_human_finalize,
            task_board::workflow_parallel_dispatch,
            task_board::workflow_parallel_abandon,
            task_board::board_append_event,
            task_board::board_export_json,
            task_board::board_migrate_legacy,
            task_board::workflow_snapshot,
            task_board::workflow_upsert,
            task_board::workflow_advance,
            task_board::workflow_dispatch,
            task_board::workflow_queue,
            task_board::workflow_enqueue,
            task_board::workflow_promote,
            task_board::workflow_cancel_queued,
            task_board::workflow_set_comm_policy,
            task_board::bot_comms_list,
            task_board::inbox_snapshot,
            task_board::workflow_request_approval,
            task_board::workflow_decide_approval,
            task_board::workflow_interject,
            task_board::workflow_pause,
            task_board::workflow_resume,
            task_board::runtime_status,
            resource_usage::runtime_resource_status,
            task_board::runtime_clear_rate_limit,
            task_board::thread_handoff_create,
            task_board::thread_handoff_list,
            task_board::orchestrator_plan,
            autopilot::autopilot_list,
            autopilot::autopilot_create,
            autopilot::autopilot_update,
            autopilot::autopilot_set_enabled,
            autopilot::autopilot_dry_run,
            task_commands::request_stop_controlled_task,
            task_commands::preview_task_artifact,
            scheduled_tasks::playbook_list,
            scheduled_tasks::playbook_create,
            scheduled_tasks::playbook_update,
            scheduled_tasks::playbook_preview,
            scheduled_tasks::create_scheduled_task,
            scheduled_tasks::list_scheduled_tasks,
            scheduled_tasks::scheduled_tasks_snapshot,
            scheduled_tasks::set_scheduled_task_enabled,
            scheduled_tasks::remove_scheduled_task,
            scheduled_tasks::run_scheduled_task_now,
            scheduled_tasks::scheduled_task_running,
            scheduled_tasks::cancel_scheduled_task,
            scheduled_tasks::trigger_scheduled_event,
            updates::check_for_update,
            updates::get_update_activity,
            updates::download_update,
            updates::install_update,
            updates::get_update_recovery,
            updates::consume_update_recovery_session,
            updates::dismiss_update_recovery,
            worktree::worktree_create,
            worktree::worktree_archive,
            worktree::worktree_open_or_create,
            worktree::worktree_snapshot,
            worktree::worktree_add_annotation,
            worktree::worktree_remove_annotation,
            worktree::worktree_commit,
            worktree::worktree_push,
            worktree::worktree_create_pr,
            worktree::worktree_handoff
        ])
        .setup(|app| {
            tray::install_tray(app)?;
            std::thread::spawn(terminal_clipboard::cleanup_stale_paste_files);

            if let Err(error) = daemon_client::ensure_running() {
                eprintln!("AgentTerm could not auto-start agenttermd: {error}");
            }
            let board_subscription =
                daemon_client::DaemonBoardSubscription::start(app.handle().clone())
                    .map_err(std::io::Error::other)?;
            app.manage(board_subscription);

            let daemon_directory = daemon_client::runtime_root().map_err(std::io::Error::other)?;
            let daemon_directory = daemon_directory
                .parent()
                .ok_or_else(|| std::io::Error::other("daemon 数据目录无效"))?;
            let isolated = std::env::var_os("AGENTTERM_DAEMON_DATA_DIR").is_some();
            let directory = if isolated {
                daemon_directory.to_path_buf()
            } else {
                app.path().local_data_dir()?
            };
            app.state::<projects::ProjectStore>()
                .configure(directory.join("agentterm-projects.json"))
                .map_err(std::io::Error::other)?;
            let ledger_directory = if isolated {
                daemon_directory
            } else {
                daemon_directory
                    .parent()
                    .ok_or_else(|| std::io::Error::other("主任务账本目录无效"))?
            };
            let tasks = app.state::<task_commands::TaskLedgerState>();
            let (workbench_changes, workbench_wake) = tasks
                .take_workbench_change_receiver()
                .map_err(std::io::Error::other)?;
            app.manage(
                WorkbenchChangeWorker::start(
                    workbench_changes,
                    workbench_wake,
                    app.handle().clone(),
                )
                .map_err(std::io::Error::other)?,
            );
            tasks
                .configure(ledger_directory.join("agentterm-main-task-ledger.log"))
                .map_err(std::io::Error::other)?;
            tasks
                .configure_workflow_database(daemon_directory.join("agentterm-board.sqlite3"))
                .map_err(std::io::Error::other)?;
            app.state::<sessions::SessionManager>()
                .configure_history(directory.join("agentterm-session-history.json"))
                .map_err(std::io::Error::other)?;
            app.state::<acp::AcpPolicyStore>()
                .configure(directory.join("agentterm-acp-policy-shadow.json"))
                .map_err(std::io::Error::other)?;
            app.state::<scheduled_tasks::Scheduler>()
                .configure(directory.join("agentterm-scheduled-tasks.json"))
                .map_err(std::io::Error::other)?;
            app.state::<scheduled_tasks::Scheduler>()
                .configure_playbooks(directory.join("agentterm-playbooks.json"))
                .map_err(std::io::Error::other)?;
            app.state::<scheduled_tasks::Scheduler>()
                .attach_projects(app.state::<projects::ProjectStore>().inner().handle())
                .map_err(std::io::Error::other)?;
            let app_handle = app.handle().clone();
            app.state::<scheduled_tasks::Scheduler>()
                .attach_change_notifier(Arc::new(move || {
                    if app_handle.emit("scheduled-tasks-changed", ()).is_err() {
                        eprintln!("AgentTerm scheduled task notification failed");
                    }
                }))
                .map_err(std::io::Error::other)?;
            app.state::<updates::UpdateManager>()
                .configure_recovery(directory.join("agentterm-update-recovery.json"))
                .map_err(std::io::Error::other)?;
            app.state::<worktree::WorktreeManager>()
                .configure(directory.join("agentterm-worktrees"))
                .map_err(std::io::Error::other)?;
            let sessions = app.state::<sessions::SessionManager>();
            if sessions::SessionManager::daemon_reattach_enabled().map_err(std::io::Error::other)? {
                sessions
                    .configure_daemon_checkpoint(directory.join("agentterm-daemon-sessions.json"))
                    .map_err(std::io::Error::other)?;
                sessions
                    .configure_daemon_event_sink(app.handle().clone())
                    .map_err(std::io::Error::other)?;
                sessions
                    .reattach_daemon_sessions(
                        app.state::<projects::ProjectStore>().inner(),
                        app.state::<worktree::WorktreeManager>().inner(),
                    )
                    .map_err(std::io::Error::other)?;
            }
            let scheduler = app.state::<scheduled_tasks::Scheduler>().handle();
            app.state::<schedule_mcp::ScheduleMcp>()
                .configure(scheduler.handle(), app.handle().clone())
                .map_err(std::io::Error::other)?;
            let ticker_stop = SchedulerTickerStop::new();
            let ticker_signal = Arc::clone(&ticker_stop.0);
            app.manage(ticker_stop);
            std::thread::spawn(move || {
                let (lock, cvar) = &*ticker_signal;
                loop {
                    if let Err(error) = scheduler.tick() {
                        eprintln!("AgentTerm scheduled task tick failed: {error}");
                    }
                    let Ok(guard) = lock.lock() else {
                        break;
                    };
                    if *guard {
                        break;
                    }
                    let Ok((guard, _)) =
                        cvar.wait_timeout(guard, std::time::Duration::from_secs(30))
                    else {
                        break;
                    };
                    if *guard {
                        break;
                    }
                }
            });

            let window = app
                .get_webview_window("main")
                .expect("AgentTerm main window should exist");
            let close_window = window.clone();
            window.on_window_event(move |event| {
                if let WindowEvent::CloseRequested { api, .. } = event {
                    if std::env::var_os("AGENTTERM_NATIVE_ACCEPTANCE_EXIT").is_some() {
                        return;
                    }
                    // Closing the window only hides it; backend daemon sessions
                    // keep running until the explicit quit path confirms stop.
                    api.prevent_close();
                    if let Err(error) = close_window.hide() {
                        eprintln!("Unable to hide AgentTerm after close: {error}");
                    }
                }
            });

            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("AgentTerm should build")
        .run(move |app, event| {
            if shutdown_complete {
                return;
            }
            // macOS applicationWillTerminate can deliver Exit without ExitRequested.
            let request = match event {
                tauri::RunEvent::ExitRequested { api, .. } => {
                    eprintln!("AgentTerm shutdown: requested");
                    Some(api)
                }
                tauri::RunEvent::Exit => {
                    eprintln!("AgentTerm shutdown: final exit");
                    None
                }
                _ => return,
            };
            let work_error = stop_desktop_work(app).err();
            match shutdown_decision(request.is_some(), work_error.as_deref()) {
                ShutdownDecision::Complete => {}
                ShutdownDecision::PreventExit => {
                    if let Some(api) = request {
                        api.prevent_exit();
                    }
                    if let Some(error) = work_error.as_deref() {
                        tray::report_shutdown_error(app, error);
                    }
                    return;
                }
                ShutdownDecision::PreserveDaemon => {
                    if let Some(error) = work_error.as_deref() {
                        eprintln!(
                            "AgentTerm shutdown: work cleanup failed; preserving daemon sidecar: {error}"
                        );
                    }
                    return;
                }
            }
            shutdown_complete = true;
            if let Some(worker) = app.try_state::<WorkbenchChangeWorker>() {
                worker.shutdown();
            }
            app.state::<daemon_client::DaemonBoardSubscription>()
                .shutdown();
            app.state::<schedule_mcp::ScheduleMcp>().cleanup();
            match daemon_client::stop() {
                Ok(()) => eprintln!("AgentTerm shutdown: daemon acknowledged"),
                Err(_) => eprintln!("AgentTerm shutdown: daemon stop failed"),
            }
        });
}

#[derive(Debug, Eq, PartialEq)]
enum ShutdownDecision {
    Complete,
    PreventExit,
    PreserveDaemon,
}

fn shutdown_decision(can_prevent_exit: bool, work_error: Option<&str>) -> ShutdownDecision {
    match (can_prevent_exit, work_error) {
        (_, None) => ShutdownDecision::Complete,
        (true, Some(_)) => ShutdownDecision::PreventExit,
        (false, Some(_)) => ShutdownDecision::PreserveDaemon,
    }
}

fn stop_desktop_work(app: &tauri::AppHandle) -> Result<(), String> {
    let update_mgr = app.state::<updates::UpdateManager>();
    let sessions = app.state::<sessions::SessionManager>();
    let tasks = app.state::<task_commands::TaskLedgerState>();
    let scheduler = app.state::<scheduled_tasks::Scheduler>();
    if let Err(error) = update_mgr.capture_exit_recovery_if_needed(&sessions, &tasks, &scheduler) {
        eprintln!("AgentTerm could not save exit session recovery: {error}");
    }
    sessions.stop_all()?;
    if let Err(error) = update_mgr.enrich_recovery_cli_sessions(&sessions) {
        eprintln!("AgentTerm could not enrich session recovery ids: {error}");
    }
    tasks.stop_controlled_dispatches(std::time::Duration::from_secs(5))?;
    // Wait for cancellation and persistence before releasing the sidecar.
    scheduler.shutdown(std::time::Duration::from_secs(10))?;
    if let Some(ticker_stop) = app.try_state::<SchedulerTickerStop>() {
        ticker_stop.stop();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{PRODUCT_NAME, ShutdownDecision, shutdown_decision};

    #[test]
    fn product_name_is_stable() {
        assert_eq!(PRODUCT_NAME, "AgentTerm");
    }

    #[test]
    fn daemon_sidecar_stops_only_after_all_desktop_work_is_confirmed() {
        assert_eq!(shutdown_decision(true, None), ShutdownDecision::Complete);
        assert_eq!(shutdown_decision(false, None), ShutdownDecision::Complete);
        assert_eq!(
            shutdown_decision(true, Some("会话停止未确认")),
            ShutdownDecision::PreventExit
        );
        assert_eq!(
            shutdown_decision(false, Some("会话停止未确认")),
            ShutdownDecision::PreserveDaemon
        );
    }
}
