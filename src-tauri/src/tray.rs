use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{App, AppHandle, Manager, Runtime};
use tauri_plugin_dialog::{DialogExt, MessageDialogKind};

const SHOW_WINDOW: &str = "show-window";
const CLOSE_WINDOW: &str = "close-window";
const LEGACY_HIDE_WINDOW: &str = "hide-window";
const QUIT_APP: &str = "quit-app";
const SHOW_WINDOW_LABEL: &str = "显示 AgentTerm";
const CLOSE_WINDOW_LABEL: &str = "关闭窗口（会话继续运行）";
const QUIT_APP_LABEL: &str = "结束全部会话并退出";

#[derive(Debug, Eq, PartialEq)]
pub enum TrayCommand {
    Show,
    CloseWindow,
    Quit,
}

pub fn parse_tray_command(id: &str) -> Option<TrayCommand> {
    match id {
        SHOW_WINDOW => Some(TrayCommand::Show),
        CLOSE_WINDOW | LEGACY_HIDE_WINDOW => Some(TrayCommand::CloseWindow),
        QUIT_APP => Some(TrayCommand::Quit),
        _ => None,
    }
}

pub fn show_main_window<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
    let window = app
        .get_webview_window("main")
        .ok_or_else(|| "AgentTerm main window is unavailable".to_string())?;
    window.unminimize().map_err(|error| error.to_string())?;
    window.show().map_err(|error| error.to_string())?;
    window.set_focus().map_err(|error| error.to_string())
}

pub fn hide_main_window<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
    let window = app
        .get_webview_window("main")
        .ok_or_else(|| "AgentTerm main window is unavailable".to_string())?;
    window.hide().map_err(|error| error.to_string())
}

/// Report a blocked normal exit with a native dialog instead of silently
/// leaving managed child processes without an owner.
pub fn report_shutdown_error<R: Runtime>(app: &AppHandle<R>, error: &str) {
    eprintln!("AgentTerm safe shutdown blocked: {error}");
    if let Err(show_error) = show_main_window(app) {
        eprintln!("Unable to show AgentTerm after failed shutdown: {show_error}");
    }
    app.dialog()
        .message(format!(
            "终端进程可能仍在运行，已取消退出。请重试退出或手动关闭会话。\n{error}"
        ))
        .title("AgentTerm 无法安全退出")
        .kind(MessageDialogKind::Error)
        .show(|_| {});
}

pub fn install_tray(app: &App) -> Result<(), Box<dyn std::error::Error>> {
    let show = MenuItem::with_id(app, SHOW_WINDOW, SHOW_WINDOW_LABEL, true, None::<&str>)?;
    let close = MenuItem::with_id(app, CLOSE_WINDOW, CLOSE_WINDOW_LABEL, true, None::<&str>)?;
    let quit = MenuItem::with_id(app, QUIT_APP, QUIT_APP_LABEL, true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show, &close, &quit])?;
    let icon = app
        .default_window_icon()
        .expect("AgentTerm default window icon should exist")
        .clone();

    TrayIconBuilder::new()
        .icon(icon)
        .tooltip("AgentTerm")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match parse_tray_command(event.id.as_ref()) {
            Some(TrayCommand::Show) => {
                if let Err(error) = show_main_window(app) {
                    eprintln!("Unable to show AgentTerm: {error}");
                }
            }
            Some(TrayCommand::CloseWindow) => {
                if let Err(error) = hide_main_window(app) {
                    eprintln!("Unable to hide AgentTerm: {error}");
                }
            }
            Some(TrayCommand::Quit) => app.exit(0),
            None => {}
        })
        .on_tray_icon_event(|tray, event| {
            if matches!(
                event,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                }
            ) && let Err(error) = show_main_window(tray.app_handle())
            {
                eprintln!("Unable to open AgentTerm from tray: {error}");
            }
        })
        .build(app)?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{TrayCommand, parse_tray_command};

    #[test]
    fn tray_menu_ids_map_to_the_expected_commands() {
        assert_eq!(parse_tray_command("show-window"), Some(TrayCommand::Show));
        assert_eq!(
            parse_tray_command("close-window"),
            Some(TrayCommand::CloseWindow)
        );
        assert_eq!(
            parse_tray_command("hide-window"),
            Some(TrayCommand::CloseWindow)
        );
        assert_eq!(parse_tray_command("quit-app"), Some(TrayCommand::Quit));
    }

    #[test]
    fn tray_labels_explain_background_running_and_explicit_exit() {
        assert_eq!(super::SHOW_WINDOW_LABEL, "显示 AgentTerm");
        assert_eq!(super::CLOSE_WINDOW_LABEL, "关闭窗口（会话继续运行）");
        assert_eq!(super::QUIT_APP_LABEL, "结束全部会话并退出");
    }

    #[test]
    fn unknown_tray_menu_ids_are_ignored() {
        assert_eq!(parse_tray_command("unknown"), None);
        assert_eq!(parse_tray_command(""), None);
    }
}
