//! Which window may call which command of the app.
//!
//! The capability files cover the commands of Tauri itself, this covers our own:
//! each window gets only what its page needs.

use tauri::ipc::Invoke;
use tauri::Runtime;

/// All that the page of a tab in its own window calls. `ui/tests/windowAccess.test.ts`
/// compares the list with that page.
const TAB: &[&str] = &[
    "link_open",
    "log_frontend_error",
    "log_tail",
    "main_window_focus",
    "node_set_login",
    "session_close",
    "ssh_trust_host",
    "tab_window_ready",
    "tab_window_return",
    "tab_window_start",
    "terminal_answer",
    "terminal_attach",
    "terminal_hold",
    "terminal_open",
    "terminal_resize",
    "terminal_send_password",
    "terminal_write",
];

/// Whether the page in the webview `label` may call `command`.
fn allowed(label: &str, command: &str) -> bool {
    if label == "main" {
        return true;
    }
    label.starts_with(crate::commands::tab_window::PREFIX) && TAB.contains(&command)
}

/// `handler`, but only for the windows that may call the command.
pub fn guarded<R: Runtime>(
    handler: impl Fn(Invoke<R>) -> bool + Send + Sync + 'static,
) -> impl Fn(Invoke<R>) -> bool + Send + Sync + 'static {
    move |invoke| {
        let label = invoke.message.webview_ref().label();
        let command = invoke.message.command();
        if allowed(label, command) {
            return handler(invoke);
        }
        tracing::warn!(label, command, "a window called a command it may not call");
        invoke
            .resolver
            .reject("this window may not call the command");
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_main_window_may_call_everything() {
        let tab = format!(
            "{}{}",
            crate::commands::tab_window::PREFIX,
            uuid::Uuid::nil()
        );
        for command in ["terminal_write", "vault_status", "reveal_node_password"] {
            assert!(allowed("main", command));
            assert_eq!(allowed(&tab, command), command == "terminal_write");
            for other in ["webtab-1", "web-popup-1", "main2", ""] {
                assert!(!allowed(other, command), "{other}");
            }
        }
    }
}
