mod account;
pub mod adapters;
mod app_sync;
mod commands;
mod config_transfer;
pub mod decimal;
pub mod deployment;
mod deployment_presets;
pub mod domain;
pub mod error;
mod fingerprint;
pub mod github_auth;
pub mod github_billing;
pub mod github_billing_store;
mod github_releases;
mod installer;
mod manager_update;
mod model_discovery;
mod native_process;
mod platform;
mod provider_import;
mod provider_management;
mod provider_templates;
mod redact;
mod resources;
mod safe_file;
mod safe_io;
mod secrets;
mod setup;
mod state;
mod target_registration;
#[cfg(feature = "local-e2e")]
mod test_support;
pub mod transaction;
mod usage;
pub mod usage_db;
mod validation;
mod window_preferences;
mod window_shell;
mod write_lock;

use account::LoginStore;
use commands::ManagedState;
use github_auth::GithubAuthorizationStore;
use redact::redact_text;
use state::StateStore;
use tauri::Manager;
use usage_db::UsageDb;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    #[cfg(feature = "local-e2e")]
    if let Err(error) = test_support::initialize() {
        eprintln!(
            "Isolated validation initialization failed: {}",
            redact::redact_text(&error.to_string())
        );
        std::process::exit(2);
    }
    #[cfg(not(feature = "local-e2e"))]
    if std::env::args()
        .skip(1)
        .any(|a| a.starts_with("--local-e2e"))
    {
        eprintln!("Validation arguments are not supported in this build");
        std::process::exit(2);
    }
    let context = tauri::generate_context!();
    #[cfg(feature = "local-e2e")]
    let context = {
        let mut context = context;
        context.config_mut().identifier = window_shell::isolated_instance_identifier(
            test_support::root().expect("validated context"),
        );
        // Build the test window in setup so its absolute WebView directory is native-owned.
        context.config_mut().app.windows.clear();
        context
    };
    let builder = tauri::Builder::default();
    // Register first: a second launch must exit before opening/recovering stores.
    #[cfg(target_os = "windows")]
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
        window_shell::restore(app);
    }));
    builder
        .setup(|app| {
            let store = StateStore::open().unwrap_or_else(StateStore::unavailable);
            let login_store = LoginStore::open();
            let github_authorization = GithubAuthorizationStore::open();
            // Unavailable Usage storage must not block provider management.
            let (usage_db, usage_db_error) = match UsageDb::open().and_then(|db| {
                usage::importer::initialize(&db)?;
                usage::store::recover(&db)?;
                Ok(db)
            }) {
                Ok(db) => (Some(db), None),
                Err(error) => (None, Some(redact_text(&error.to_string()))),
            };
            let managed = ManagedState::new(
                store,
                login_store,
                github_authorization,
                usage_db,
                usage_db_error,
            );
            app.manage(managed.clone());
            app.manage(window_shell::WindowShellState::open());
            #[cfg(all(windows, target_arch = "x86_64"))]
            {
                app.manage(manager_update::UpdatePlans::default());
                manager_update::cleanup_setup();
            }
            #[cfg(feature = "local-e2e")]
            tauri::WebviewWindowBuilder::new(
                app,
                "main",
                tauri::WebviewUrl::App("index.html".into()),
            )
            .title("CopilotBYOKManager — ISOLATED VALIDATION")
            .inner_size(1180.0, 820.0)
            .data_directory(
                test_support::root()
                    .expect("validated context")
                    .join("webview"),
            )
            .build()?;
            #[cfg(not(feature = "local-e2e"))]
            app.handle()
                .plugin(tauri_plugin_log::Builder::new().build())?;
            if window_shell::initialize(app.handle()).is_err() {
                log::warn!("System tray unavailable; closing the window will exit normally");
            }
            managed
                .app_sync
                .start(managed.clone(), app.handle().clone());
            Ok(())
        })
        .on_window_event(window_shell::on_window_event)
        .plugin(tauri_plugin_opener::init())
        .plugin(app_sync::lifecycle())
        .invoke_handler(tauri::generate_handler![
            window_shell::get_window_behavior,
            window_shell::set_close_action,
            window_shell::set_tray_locale,
            commands::get_dashboard,
            target_registration::register_cli_directory,
            target_registration::register_dev_container,
            target_registration::register_remote_ssh,
            provider_import::get_provider_import_availability,
            provider_import::preview_provider_import,
            provider_import::apply_provider_import,
            provider_management::list_existing_providers,
            provider_management::discard_existing_provider_change,
            provider_management::manual_app::preview_app_provider_delete,
            provider_management::manual_app::apply_app_provider_delete,
            provider_management::preview_existing_provider_change,
            provider_management::apply_existing_provider_change,
            app_sync::commands::get_app_sync_status,
            app_sync::commands::check_app_sync_compatibility,
            app_sync::commands::preview_app_sync_enable,
            app_sync::commands::enable_app_sync,
            app_sync::commands::enable_app_sync_waiting,
            app_sync::commands::disable_app_sync,
            app_sync::commands::retry_app_sync,
            app_sync::commands::preview_app_sync_revoke,
            resources::commands::get_resources,
            resources::commands::upsert_resource,
            resources::commands::preview_resource_sync,
            resources::commands::apply_resource_plan,
            commands::get_installation_status,
            commands::preview_install,
            commands::preview_official_app_install,
            manager_update::preferences::get_manager_update_preferences,
            manager_update::preferences::set_manager_update_preference,
            manager_update::check_manager_update,
            manager_update::apply_manager_update,
            manager_update::apply_automatic_manager_update,
            commands::apply_install_plan,
            commands::get_install_runs,
            commands::cancel_install_run,
            commands::get_account_status,
            commands::preview_login,
            commands::apply_login_plan,
            commands::verify_login_run,
            commands::cancel_login_run,
            commands::get_github_authorization_status,
            commands::get_github_billing_overview,
            commands::refresh_github_billing,
            commands::authorize_github,
            commands::refresh_github_authorization,
            commands::clear_github_authorization,
            commands::upsert_connection,
            commands::set_connection_enabled,
            model_discovery::discover_connection_models,
            model_discovery::probe::probe_connection_model,
            provider_templates::get_provider_templates,
            provider_templates::describe_provider_routes,
            deployment_presets::get_deployment_presets,
            deployment_presets::save_deployment_preset,
            deployment_presets::delete_deployment_preset,
            deployment_presets::preview_deployment_preset,
            deployment_presets::apply_deployment_preset,
            deployment_presets::discard_deployment_preset,
            config_transfer::export_config_bundle,
            config_transfer::preview_config_bundle,
            config_transfer::apply_config_bundle,
            config_transfer::discard_config_bundle,
            commands::delete_connection,
            commands::preview_deployment,
            commands::discard_deployment_preview,
            adapters::jetbrains::get_jetbrains_setup_guide,
            commands::preview_revoke_and_delete,
            commands::apply_deployment_plan,
            commands::preview_deployment_recovery,
            commands::apply_deployment_recovery,
            usage::commands::get_usage_overview,
            usage::commands::get_usage_sources,
            usage::commands::get_usage_runs,
            usage::commands::set_usage_source_enabled,
            usage::commands::clear_local_usage,
            usage::commands::sync_local_usage,
            usage::commands::cancel_usage_sync,
            usage::commands::get_price_catalog,
            usage::commands::refresh_price_catalog,
            usage::commands::get_official_runtime_usage,
            usage::commands::refresh_official_runtime_usage,
            usage::commands::get_github_billing,
            usage::commands::refresh_personal_github_usage,
            setup::get_setup_status,
            setup::manual::get_manual_provider_status,
            setup::select_setup_connection,
            setup::confirm_account_alignment,
            setup::confirm_manual_provider,
        ])
        .run(context)
        .expect("error while running CopilotBYOKManager");
}
