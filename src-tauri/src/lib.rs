mod acp;
mod delivery;
mod journal;
mod local_squads;
mod managed_tasks;
mod project_context;
mod project_files;
mod projects;
mod saved_work_views;
mod schedule_mcp;
mod scheduled_tasks;
mod session_history;
mod sessions;
mod task_acceptance;
mod task_commands;
mod task_dispatch;
pub mod task_document;
pub mod task_ledger;
mod task_process;
pub mod task_relay;
mod tools;
mod tray;
mod updates;

use std::sync::{Arc, Condvar, Mutex};
use tauri::{Manager, WindowEvent};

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

    fn run_on_clock(&self, mut tick: impl FnMut()) {
        let (lock, wake) = &*self.0;
        loop {
            tick();
            let Ok(stopped) = lock.lock() else { break };
            if *stopped {
                break;
            }
            // Align to the next ten-second boundary, including whole hours.
            let now = chrono::Utc::now().timestamp_millis();
            let ms = 10_000 - now.rem_euclid(10_000);
            let Ok((stopped, _)) =
                wake.wait_timeout(stopped, std::time::Duration::from_millis(ms as u64))
            else {
                break;
            };
            if *stopped {
                break;
            }
        }
    }
}

pub const PRODUCT_NAME: &str = "AgentTerm";

pub fn run() {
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
        .manage(task_commands::TaskLedgerState::default())
        .manage(delivery::Delivery::default())
        .manage(scheduled_tasks::Scheduler::default())
        .manage(schedule_mcp::ScheduleMcp::default())
        .manage(updates::UpdateManager::default())
        .invoke_handler(tauri::generate_handler![
            managed_tasks::list_managed_task_specs,
            managed_tasks::read_managed_task_file_digests,
            managed_tasks::save_managed_task_spec,
            managed_tasks::read_managed_task_spec,
            managed_tasks::revise_managed_task_spec,
            managed_tasks::confirm_managed_task_plan,
            managed_tasks::read_managed_task_claim,
            managed_tasks::claim_managed_task,
            managed_tasks::recover_managed_task_claim,
            managed_tasks::cancel_managed_task_claim,
            managed_tasks::execution::start_managed_artifact_attempt,
            managed_tasks::execution::read_managed_artifact_attempt,
            managed_tasks::execution::read_managed_artifact_history,
            managed_tasks::execution::finish_managed_artifact_preview,
            managed_tasks::execution::pipeline::run_managed_plan,
            managed_tasks::execution::pipeline::read_managed_plan_run,
            managed_tasks::execution::pipeline::read_managed_plan_history,
            managed_tasks::execution::pipeline::preview_managed_plan_file,
            managed_tasks::execution::pipeline::accept_managed_plan_delivery,
            managed_tasks::execution::pipeline::cancel_managed_plan_run,
            managed_tasks::execution::pipeline::inspect_managed_plan_recovery,
            managed_tasks::execution::pipeline::recover_managed_plan_run,
            tools::detect_tools,
            tools::get_agy_quota,
            local_squads::list_local_squads,
            local_squads::save_local_squad,
            local_squads::dissolve_local_squad,
            saved_work_views::list_saved_work_views,
            saved_work_views::mutate_saved_work_view,
            projects::list_projects,
            projects::add_project,
            projects::remove_project,
            project_context::get_project_context,
            project_context::save_project_context,
            project_context::remove_project_registration,
            project_files::list_project_files,
            project_files::preview_project_file,
            project_files::reveal_project_file,
            sessions::start_session,
            sessions::list_sessions,
            sessions::session_snapshot,
            sessions::write_session_input,
            sessions::block_session_input,
            sessions::resize_session,
            sessions::stop_session,
            sessions::forget_session,
            sessions::rename_session,
            sessions::session_history,
            acp::acp_snapshot,
            acp::acp_send_prompt,
            acp::acp_cancel_turn,
            acp::acp_respond_permission,
            acp::acp_set_config_option,
            acp::acp_search_project_files,
            task_commands::task_ledger_initialize,
            task_commands::task_ledger_snapshot,
            task_commands::claim_main_task,
            task_commands::cancel_main_task_reservation,
            task_commands::recover_main_task_reservation,
            task_commands::resume_main_task_after_recovery,
            task_commands::release_completed_task,
            task_commands::workbench_snapshot,
            task_commands::local_task_history,
            task_commands::local_task_history_document,
            task_commands::preview_history_artifact,
            task_commands::create_workbench_task,
            task_commands::attach_task_plan,
            task_commands::reference_task_artifact,
            task_commands::associate_task_session,
            task_commands::reassociate_task_session_after_recovery,
            task_commands::dispatch_controlled_task,
            task_commands::request_stop_controlled_task,
            task_commands::preview_task_artifact,
            delivery::delivery_view,
            delivery::work_inbox::work_inbox_view,
            delivery::work_inbox::work_inbox_update,
            delivery::delivery_discussion,
            delivery::post_delivery_message,
            delivery::setup_delivery,
            delivery::set_delivery_enabled,
            delivery::scan_delivery_now,
            delivery::lookup_delivery_task,
            delivery::task_creation_options,
            delivery::submit_delivery_task,
            delivery::retry_task_submission,
            delivery::open_task_submission,
            delivery::delivery_action,
            delivery::open_delivery_link,
            delivery::pull_requests::delivery_pull_requests,
            delivery::pull_requests::open_delivery_pull_request,
            delivery::run_trace::delivery_run_trace,
            delivery::reveal_delivery_worktree,
            scheduled_tasks::list_scheduled_tasks,
            scheduled_tasks::scheduled_tasks_snapshot,
            scheduled_tasks::set_scheduled_task_enabled,
            scheduled_tasks::remove_scheduled_task,
            scheduled_tasks::run_scheduled_task_now,
            scheduled_tasks::scheduled_task_running,
            scheduled_tasks::cancel_scheduled_task,
            updates::check_for_update,
            updates::get_update_activity,
            updates::download_update,
            updates::install_update,
            updates::get_update_recovery,
            updates::consume_update_recovery_session,
            updates::dismiss_update_recovery
        ])
        .setup(|app| {
            tray::install_tray(app)?;

            // Fixed existing OS data directory: projects and windows cannot
            // select separate ledgers. No directory or ledger is auto-created.
            let directory = app.path().local_data_dir()?;
            app.state::<projects::ProjectStore>()
                .configure(directory.join("agentterm-projects.json"))
                .map_err(std::io::Error::other)?;
            app.state::<task_commands::TaskLedgerState>()
                .configure(directory.join("agentterm-main-task-ledger.log"))
                .map_err(std::io::Error::other)?;
            app.state::<delivery::Delivery>()
                .configure(directory.clone())
                .map_err(std::io::Error::other)?;
            app.state::<sessions::SessionManager>()
                .configure_history(directory.join("agentterm-session-history.json"))
                .map_err(std::io::Error::other)?;
            app.state::<scheduled_tasks::Scheduler>()
                .configure(directory.join("agentterm-scheduled-tasks.json"))
                .map_err(std::io::Error::other)?;
            app.state::<updates::UpdateManager>()
                .configure_recovery(directory.join("agentterm-update-recovery.json"))
                .map_err(std::io::Error::other)?;
            let scheduler = app.state::<scheduled_tasks::Scheduler>().handle();
            app.state::<schedule_mcp::ScheduleMcp>()
                .configure(scheduler.handle(), app.handle().clone())
                .map_err(std::io::Error::other)?;
            let ticker_stop = SchedulerTickerStop::new();
            let ticker_signal = Arc::clone(&ticker_stop.0);
            let delivery_signal = SchedulerTickerStop(Arc::clone(&ticker_stop.0));
            let intake_signal = SchedulerTickerStop(Arc::clone(&ticker_stop.0));
            let delivery_app = app.handle().clone();
            let intake_app = app.handle().clone();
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
            std::thread::spawn(move || {
                delivery_signal.run_on_clock(|| {
                    delivery_app
                        .state::<delivery::Delivery>()
                        .tick(&delivery_app)
                });
            });
            std::thread::spawn(move || {
                intake_signal.run_on_clock(|| {
                    intake_app
                        .state::<delivery::Delivery>()
                        .scan_tick(&intake_app)
                });
            });

            let window = app
                .get_webview_window("main")
                .expect("AgentTerm main window should exist");
            let close_window = window.clone();
            window.on_window_event(move |event| {
                if let WindowEvent::CloseRequested { api, .. } = event {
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
        .run(|app, event| {
            if let tauri::RunEvent::ExitRequested { api, .. } = event {
                if let Err(error) = managed_tasks::execution::begin_exit() {
                    api.prevent_exit();
                    tray::report_shutdown_error(app, &error);
                    return;
                }
                let update_mgr = app.state::<updates::UpdateManager>();
                let sessions = app.state::<sessions::SessionManager>();
                let tasks = app.state::<task_commands::TaskLedgerState>();
                let scheduler = app.state::<scheduled_tasks::Scheduler>();
                if let Err(error) =
                    update_mgr.capture_exit_recovery_if_needed(&sessions, &tasks, &scheduler)
                {
                    eprintln!("AgentTerm could not save exit session recovery: {error}");
                }
                if let Err(error) = sessions.stop_all() {
                    managed_tasks::execution::cancel_exit();
                    api.prevent_exit();
                    tray::report_shutdown_error(app, &error);
                    return;
                }
                if let Err(error) = update_mgr.enrich_recovery_cli_sessions(&sessions) {
                    eprintln!("AgentTerm could not enrich session recovery ids: {error}");
                }
                if let Err(error) =
                    tasks.stop_controlled_dispatches(std::time::Duration::from_secs(5))
                {
                    managed_tasks::execution::cancel_exit();
                    api.prevent_exit();
                    tray::report_shutdown_error(app, &error);
                    return;
                }
                // Cancel a running scheduled task and wait for its result to be
                // persisted, so exiting never orphans the CLI or silently drops
                // the run record.
                if let Err(error) = app
                    .state::<scheduled_tasks::Scheduler>()
                    .shutdown(std::time::Duration::from_secs(10))
                {
                    managed_tasks::execution::cancel_exit();
                    api.prevent_exit();
                    tray::report_shutdown_error(app, &error);
                    return;
                }
                if let Err(error) = app
                    .state::<delivery::Delivery>()
                    .shutdown(std::time::Duration::from_secs(10))
                {
                    managed_tasks::execution::cancel_exit();
                    api.prevent_exit();
                    tray::report_shutdown_error(app, &error);
                    return;
                }
                if let Some(ticker_stop) = app.try_state::<SchedulerTickerStop>() {
                    ticker_stop.stop();
                }
                app.state::<schedule_mcp::ScheduleMcp>().cleanup();
            }
        });
}

#[cfg(test)]
mod tests {
    use super::PRODUCT_NAME;

    #[test]
    fn product_name_is_stable() {
        assert_eq!(PRODUCT_NAME, "AgentTerm");
    }
}
