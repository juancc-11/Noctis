pub mod adapters;
pub mod commands;
pub mod evidence;
pub mod files;
pub mod init;
pub mod local_bridge;
pub mod models;
pub mod monitoring;
pub mod netdiag;
pub mod network;
pub mod paths;
pub mod psrp;
pub mod remote_fs;
pub mod services;
pub mod session;
pub mod smb;
pub mod ssh;
pub mod store;
pub mod transfer;
pub mod validators;

use serde::Serialize;
use tauri::State;

#[tauri::command]
fn health_check() -> models::OperationResult<String> {
    models::OperationResult::completed("local", "Noctis backend listo".to_string(), 0)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SessionSnapshot {
    estudiante: Option<session::StudentIdentity>,
    conexiones: Vec<commands::connection::ConnectionInfo>,
    equipos: Vec<store::Device>,
    preferencias: store::Preferences,
}

/// Estado actual completo (para refrescar la interfaz sin suposiciones).
#[tauri::command]
fn get_session(app_store: State<'_, store::AppStore>, session: State<'_, session::SessionState>) -> SessionSnapshot {
    SessionSnapshot {
        estudiante: session.student(),
        conexiones: commands::connection::list_connections(session),
        equipos: app_store.devices(),
        preferencias: app_store.preferences(),
    }
}

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(session::SessionState::default())
        .manage(store::AppStore::default())
        .manage(commands::diag32_cmd::DiagState::default())
        .manage(local_bridge::LocalBridge::default())
        .invoke_handler(tauri::generate_handler![
            health_check,
            get_session,
            init::initialize_app,
            commands::inventory::save_device,
            commands::inventory::delete_device,
            commands::inventory::save_preferences,
            commands::student::register_student,
            commands::connection::connect_device,
            commands::connection::connect_local,
            commands::connection::disconnect_device,
            commands::connection::list_connections,
            commands::connection::exit_app,
            commands::connection::forget_host_key,
            commands::folders::prepare_student_folders,
            commands::evidence_cmd::get_evidence,
            commands::evidence_cmd::sync_pending_evidence,
            commands::evidence_cmd::clear_history,
            commands::monitoring_cmd::query_monitor,
            commands::monitoring_cmd::cancel_operation,
            commands::network_cmd::query_network,
            commands::network_cmd::test_connectivity,
            commands::network_cmd::check_port,
            commands::network_cmd::quick_diagnosis,
            commands::diag32_cmd::diag_start,
            commands::diag32_cmd::diag_get,
            commands::diag32_cmd::diag_reset,
            commands::diag32_cmd::diag_preview,
            commands::diag32_cmd::diag_run,
            commands::diag32_cmd::diag_verify_closure,
            commands::diag32_cmd::diag_save_evidence,
            commands::diag32_cmd::diag_verify_restore,
            commands::files_cmd::list_folder,
            commands::files_cmd::create_folder,
            commands::files_cmd::upload_file,
            commands::files_cmd::download_file,
            commands::files_cmd::copy_file,
            commands::files_cmd::list_backups,
            commands::files_cmd::create_backup,
            commands::files_cmd::restore_backup,
            commands::files_cmd::list_revealed,
            commands::files_cmd::recover_file,
            commands::maintenance_cmd::analyze_temp,
            commands::maintenance_cmd::clean_temp,
            commands::report_cmd::generate_report,
            commands::report_cmd::sync_pending_reports,
            commands::report_cmd::list_pending_reports,
            commands::services_cmd::list_services,
            commands::services_cmd::control_service,
        ])
        .run(tauri::generate_context!())
        .expect("error al iniciar Noctis");
}
