//! Thin Tauri v2 adapter for RustRemote.
//!
//! Responsibilities (Phase 6, native Windows):
//! - IPC command bindings and event streaming to the React/TypeScript UI
//! - Active session registry across SSH/SFTP, RDP, VNC, and Web tabs
//! - WebView2 isolated tab hosting (per-tab self-signed SSL bypass)
//! - External Google Chrome `--app=` launcher
//!
//! No domain or protocol business logic belongs in this crate.

mod activity;
mod app_log;
mod auto_backup;
mod auto_logs;
mod backup_file;
mod beta;
mod clipboard_access;
mod clipboard_files;
mod commands;
mod device_import;
mod dto;
mod error;
mod file_copy;
mod folder_export;
mod hello;
mod jump;
mod launch;
mod link;
mod local_time;
mod log_name;
mod log_search;
mod login;
mod password_prompt;
mod portable;
mod private_files;
mod rdp_files;
mod secret_clipboard;
mod self_update;
mod service_log;
mod session_log;
mod setup_language;
mod shell;
mod single_instance;
#[cfg(windows)]
mod smb;
mod state;
mod store_package;
mod target;
mod team;
mod terminal_output;
mod trust;
mod vnc_clipboard;
mod web_popup;
mod window_access;
mod windows_lock;
#[cfg(windows)]
mod windows_server;
#[cfg(not(windows))]
#[path = "no_windows_server.rs"]
mod windows_server;
mod worker;

use state::AppState;
use tauri::Manager as _;

/// Build and run the Tauri application.
pub fn run() {
    let mut context = tauri::generate_context!();
    if let Some(code) = self_update::answer_trial(&context.package_info().version.to_string()) {
        std::process::exit(code);
    }
    let after_update = self_update::started_by_update();
    // This variable overrides the folder of *every* webview. Web tabs with other
    // browser switches would then share the main window's folder, which WebView2
    // refuses with 0x8007139F.
    std::env::remove_var("WEBVIEW2_USER_DATA_FOLDER");
    let store_dir = store_package::detect();
    let store = store_dir.is_some();
    // The folder of a Store package is read-only.
    let portable_dir = if store { None } else { portable::detect() };
    let portable = portable_dir.is_some();
    // Vault, backups, logs and the main window's WebView2 data go here
    // instead of `%APPDATA%`.
    let own_dir = store_dir.or(portable_dir);
    let requested =
        log_filter_from_env(["RUSTREMOTE_LOG", "RUST_LOG"].map(|name| std::env::var(name).ok()));
    let data_dir = own_dir
        .clone()
        .or_else(|| app_log::default_data_dir(&context.config().identifier));
    app_log::init(data_dir.clone(), requested.as_deref());
    if let Some(dir) = &data_dir {
        private_files::close_folder(dir);
    }
    if data_dir.is_some_and(|dir| !single_instance::claim(&dir, after_update)) {
        tracing::info!("RustRemote is already open, its window was brought to the front");
        return;
    }
    tracing::info!(
        "RustRemote {} started ({}{})",
        context.package_info().version,
        std::env::consts::OS,
        if store {
            ", Microsoft Store"
        } else if portable {
            ", portable"
        } else {
            ""
        }
    );
    if let Some(dir) = own_dir {
        context.config_mut().app.app_directories_override =
            Some(tauri::utils::config::AppDirectoriesOverride::Root(dir));
    }
    let result = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(AppState::default())
        .setup(|app| {
            app.state::<AppState>()
                .jumps()
                .set_app(app.handle().clone());
            auto_backup::spawn(app.handle().clone());
            // A crash leaves them behind.
            std::thread::spawn(rustremote_proto_rdp::remove_left_logins);
            single_instance::listen(app.handle().clone());
            windows_lock::listen(app.handle());
            Ok(())
        })
        .on_window_event(|window, event| {
            if !matches!(event, tauri::WindowEvent::Destroyed) {
                return;
            }
            if window.label() == "main" {
                web_popup::close_all(window.app_handle());
                commands::tab_window::close_all(window.app_handle());
                commands::native_rdp::close_all_now();
                secret_clipboard::clear_now();
                let state = tauri::Manager::state::<AppState>(window);
                tauri::async_runtime::block_on(state.end_docker_shells());
                tauri::async_runtime::block_on(state.finish_services());
                rustremote_proto_rdp::forget_logins();
            } else {
                commands::tab_window::destroyed(window.app_handle(), window.label());
            }
        })
        .invoke_handler(window_access::guarded(tauri::generate_handler![
            activity::app_in_use,
            commands::vault::vault_status,
            commands::vault::beta_notice,
            commands::vault::beta_notice_seen,
            commands::update::check_for_updates,
            commands::update::update_dismiss,
            commands::update::update_open_link,
            commands::self_update::self_update_download,
            commands::self_update::self_update_install,
            commands::self_update::self_update_cleanup,
            commands::store_update::store_update_download,
            commands::store_update::store_update_install,
            commands::store_update::store_update_page,
            commands::vault::vault_create,
            commands::vault::vault_create_passwordless,
            commands::vault::vault_unlock,
            commands::vault::vault_accept_changes,
            commands::vault::vault_encrypt_hosts,
            commands::vault::vault_lock,
            commands::vault::vault_uncover,
            commands::vault::vault_unlock_passwordless,
            commands::vault::vault_remove_password,
            commands::vault::vault_set_password,
            commands::vault::vault_recovery_create,
            secret_clipboard::secret_copy,
            commands::vault::vault_recover,
            commands::vault::vault_reset,
            commands::hello::hello_support,
            commands::hello::hello_enable,
            commands::hello::hello_level,
            commands::hello::hello_disable,
            commands::hello::hello_unlock,
            commands::tree::tree_load,
            commands::tree::tree_add_folder,
            commands::node::node_get,
            commands::node::node_template,
            commands::node::node_create,
            commands::node::node_update,
            commands::bulk::bulk_preview,
            commands::bulk::bulk_edit,
            commands::bulk::bulk_undo,
            commands::new_keys::new_keys_answer,
            jump::jump_answer,
            commands::bulk_run::bulk_run_plan,
            commands::bulk_run::bulk_run_start,
            commands::bulk_run::bulk_run_stop,
            commands::bulk_run::bulk_run_save,
            commands::net_read::net_read_commands,
            commands::net_read::net_read_start,
            commands::config_backup::config_backup_list,
            commands::config_backup::config_backup_text,
            commands::config_backup::config_backup_diff,
            commands::config_backup::config_backup_delete,
            commands::config_daily::config_daily_get,
            commands::config_daily::config_daily_set,
            commands::config_daily::config_daily_seen,
            commands::config_daily::config_daily_start,
            commands::config_daily::config_daily_stop,
            commands::config_audit::config_search,
            commands::config_audit::config_audit,
            commands::config_audit::audit_rules_get,
            commands::config_audit::audit_rules_save,
            commands::device_read::device_kinds,
            commands::device_read::device_read_start,
            commands::device_read::device_check_list,
            commands::device_read::device_check_compare,
            commands::device_read::device_check_output,
            commands::device_read::device_check_delete,
            commands::device_read::inventory_list,
            commands::device_read::inventory_output,
            commands::device_read::inventory_delete,
            commands::firewall::firewall_query_command,
            commands::firewall::firewall_query_run,
            commands::firewall::capture_command,
            commands::firewall::capture_run,
            commands::firewall::capture_save,
            commands::firewall::capture_open,
            commands::firewall::capture_clear,
            commands::firewall::firewall_stop,
            commands::node::node_set_login,
            commands::node::defaults_set_password,
            commands::default_login::defaults_login_carriers,
            commands::default_login::defaults_login_save,
            commands::node::reveal_node_password,
            commands::node::copy_node_password,
            commands::node::defaults_get,
            commands::domain::domain_credentials_list,
            commands::domain::domain_credential_save,
            commands::domain::domain_credential_delete,
            commands::device::device_logins_list,
            commands::device::device_login_save,
            commands::device::device_logins_delete,
            commands::device::device_login_copy_password,
            commands::device::device_import_read,
            commands::device::device_import_preview,
            commands::device::device_import_apply,
            commands::node::defaults_set,
            commands::tree::tree_rename,
            commands::tree::tree_move,
            commands::tree::tree_remove,
            commands::tree::deleted_list,
            commands::tree::deleted_restore,
            commands::tree::deleted_forget,
            commands::terminal::terminal_answer,
            commands::terminal::terminal_open,
            commands::terminal::ssh_trust_host,
            commands::docker::docker_open,
            commands::docker::docker_close,
            commands::docker::docker_list,
            commands::docker::docker_sudo,
            commands::docker::docker_prepare,
            commands::docker::docker_restart,
            commands::linux_services::linux_services_open,
            commands::linux_services::linux_services_close,
            commands::linux_services::linux_services,
            commands::linux_services::linux_services_sudo,
            commands::linux_services::linux_service_act,
            commands::linux_services::linux_journal,
            commands::terminal::ssh_agent_keys,
            commands::terminal::terminal_write,
            commands::terminal::terminal_send_password,
            commands::terminal::terminal_resize,
            commands::terminal::terminal_set_log,
            commands::terminal::session_close,
            commands::terminal::terminal_hold,
            commands::terminal::terminal_attach,
            commands::tab_window::tab_window_open,
            commands::tab_window::tab_window_start,
            commands::tab_window::tab_window_ready,
            commands::tab_window::tab_window_update,
            commands::tab_window::tab_window_return,
            commands::tab_window::tab_window_take,
            commands::tab_window::tab_window_focus,
            commands::tab_window::main_window_focus,
            commands::tab_window::tab_window_close,
            commands::display::display_open,
            commands::display::rdp_trust_certificate,
            commands::display::display_input,
            commands::display::display_cancel_transfer,
            commands::display::display_fetch_files,
            commands::display::rdp_open_mstsc,
            link::link_open,
            commands::smart_folder::smart_folder_list,
            commands::smart_folder::smart_folder_save,
            commands::smart_folder::smart_folder_delete,
            commands::workspace::workspace_list,
            commands::workspace::workspace_save,
            commands::workspace::workspace_delete,
            commands::tool::tool_list,
            commands::tool::tool_save,
            commands::tool::tool_delete,
            commands::tool::tool_run,
            commands::tunnel::tunnel_list,
            commands::tunnel::tunnel_save,
            commands::tunnel::tunnel_delete,
            commands::tunnel::tunnel_open,
            commands::tunnel::tunnel_close,
            commands::monitor::monitor_start,
            commands::monitor::monitor_stop,
            commands::trace::trace_start,
            commands::trace::trace_stop,
            commands::tftp::tftp_folder,
            commands::tftp::tftp_start,
            commands::tftp::tftp_stop,
            commands::config_template::template_list,
            commands::config_template::template_save,
            commands::config_template::template_delete,
            commands::config_template::template_read_table,
            commands::config_template::template_save_files,
            commands::command::command_list,
            commands::command::command_save,
            commands::command::command_delete,
            commands::command::command_group_save,
            commands::command::command_file_save,
            commands::command::command_file_read,
            commands::web::web_open,
            commands::web::web_open_external,
            commands::native_rdp::native_rdp_open,
            commands::native_rdp::native_rdp_reconnect,
            commands::native_rdp::native_rdp_resize,
            commands::native_rdp::native_rdp_set_visible,
            commands::native_rdp::native_rdp_set_holes,
            commands::native_rdp::native_rdp_close,
            commands::web::web_embed_open,
            commands::web::web_embed_bounds,
            commands::web::web_embed_holes,
            commands::web::web_embed_visible,
            commands::web::web_embed_reload,
            commands::web::web_embed_close,
            commands::virtualization::virtual_logins,
            commands::virtualization::virtual_fetch,
            commands::virtualization::virtual_cluster,
            commands::virtualization::virtual_apply,
            commands::import::import_mremoteng,
            commands::import::import_mremoteng_preview,
            commands::import::import_csv_preview,
            commands::import::import_csv_file,
            commands::import::csv_template_save,
            commands::import::export_csv_file,
            commands::import::backup_export,
            commands::import::backup_look,
            commands::import::backup_import,
            commands::backup::auto_backup_status,
            commands::backup::auto_backup_set_password,
            commands::backup::auto_backup_now,
            commands::sftp::sftp_write_chunk,
            commands::serial::serial_ports,
            commands::serial::serial_break,
            commands::team::team_state,
            commands::team::team_refresh,
            commands::team::team_create,
            commands::team::team_invite,
            commands::team::team_invite_open,
            commands::team::team_join,
            commands::team::team_move,
            commands::team_spare::team_spare_make,
            commands::team_spare::team_spare_open,
            commands::team_spare::team_spare_use,
            commands::team::team_leave,
            commands::team::team_host_get,
            commands::team::team_set_login,
            commands::team::team_clear_login,
            commands::team::team_accept_address,
            commands::team::team_set_prefs,
            commands::team_edit::team_node_get,
            commands::team_edit::team_node_save,
            commands::team_edit::team_nodes_delete,
            commands::team_edit::team_nodes_move,
            commands::team_edit::team_copy_in,
            commands::team_edit::team_details,
            commands::team_edit::team_restore,
            commands::team_edit::team_history,
            commands::team_edit::team_go_back,
            commands::team_edit::team_settle,
            commands::team_edit::team_answer,
            commands::team_edit::team_set_admin,
            commands::team_edit::team_member_remove,
            commands::team_edit::team_settings,
            commands::team_edit::team_ask_join,
            commands::team_edit::team_server_script,
            commands::team_shared::team_group_save,
            commands::team_shared::team_group_delete,
            commands::team_shared::team_person_groups,
            commands::team_shared::team_shared_save,
            commands::team_shared::team_shared_delete,
            commands::team_shared::team_relock,
            commands::team_shared::team_usage,
            commands::settings::get_settings,
            commands::settings::app_info,
            commands::logs::log_frontend_error,
            commands::logs::log_tail,
            commands::logs::log_open_folder,
            commands::session_logs::session_log_list,
            commands::session_logs::session_log_search,
            commands::session_logs::session_log_search_stop,
            commands::session_logs::session_log_read,
            commands::session_logs::session_log_open_folder,
            commands::session_logs::session_log_usage,
            commands::settings::update_settings,
            commands::settings::last_session_get,
            commands::settings::last_session_set,
            commands::settings::vault_change_password,
            commands::tree::tree_duplicate,
            commands::tree::tree_set_expanded,
            commands::tree::node_set_favorite,
            commands::node::node_set_management,
            commands::node::node_set_device_kind,
            commands::tree::node_set_color,
            commands::tree::node_set_tags,
            commands::tree::node_set_rdp_mode,
            commands::tree::node_set_without_nla,
            commands::tree::recent_list,
            commands::tree::recent_record,
            commands::tree::probe_nodes_batch,
            commands::tree::probe_stop,
            commands::tree::probe_endpoint,
            commands::tree::network_way,
            commands::port_test::port_test,
            commands::ip_scan::scan_plan,
            commands::ip_scan::ip_scan,
            commands::ip_scan::scan_add,
            commands::windows_server::windows_server_open,
            commands::windows_server::windows_server_close,
            commands::windows_server::windows_services,
            commands::windows_server::windows_service_starts,
            commands::windows_server::windows_service_detail,
            commands::windows_server::windows_service_act,
            commands::windows_server::windows_events,
            commands::windows_server::windows_events_more,
            commands::windows_server::windows_event_texts,
            commands::smb::smb_open_share,
            commands::smb::smb_disconnect_host,
            commands::smb_files::smb_files_open,
            commands::smb_files::smb_files_list,
            commands::smb_files::smb_files_copy,
            commands::smb_files::smb_files_close,
            commands::sftp::sftp_open,
            commands::sftp::sftp_list,
            commands::sftp::sftp_realpath,
            commands::sftp::sftp_mkdir,
            commands::sftp::sftp_ensure_dir,
            commands::sftp::sftp_stat,
            commands::sftp::sftp_sudo_write_text_file,
            commands::local::local_list,
            commands::local::local_stat,
            commands::local::local_ensure_dir,
            commands::local::local_start,
            commands::local::local_drives,
            commands::sftp::sftp_create_file,
            commands::sftp::sftp_read_text_file,
            commands::sftp::sftp_write_text_file,
            commands::sftp::sftp_rename,
            commands::sftp::sftp_remove,
            commands::sftp::sftp_download,
            commands::sftp::sftp_upload,
            commands::sftp::sftp_copy,
            commands::sftp::sftp_cancel,
            commands::sftp::sftp_pause,
            commands::sftp::sftp_end_job,
            commands::sftp::sftp_speed_limit,
            commands::sftp::sftp_terminal_dir,
            commands::sftp::sftp_access,
            commands::sftp::sftp_set_access,
            commands::sftp::sftp_sudo_set_access,
            commands::sftp::sftp_hash,
        ]))
        .run(context);
    if let Err(err) = result {
        tracing::error!("RustRemote failed to start: {err}");
        std::process::exit(1);
    }
}

/// First non-empty value, in the order given.
fn log_filter_from_env(values: [Option<String>; 2]) -> Option<String> {
    values
        .into_iter()
        .flatten()
        .map(|f| f.trim().to_owned())
        .find(|f| !f.is_empty())
}

#[cfg(test)]
mod tests {
    use super::log_filter_from_env;

    #[test]
    fn log_filter_takes_the_first_non_empty_variable() {
        let some = |s: &str| Some(s.to_owned());
        assert_eq!(
            log_filter_from_env([some("a=debug"), some("b")]),
            some("a=debug")
        );
        assert_eq!(
            log_filter_from_env([some("  "), some("b=info")]),
            some("b=info")
        );
        assert_eq!(log_filter_from_env([None, None]), None);
        // The documented filter must parse.
        assert!(tracing_subscriber::EnvFilter::try_new("rustremote_proto_rdp=debug").is_ok());
    }
}
