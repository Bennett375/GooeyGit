mod agent;
mod commands;
mod forge;
mod git;
mod github;
mod mcp;
mod models;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![
            commands::get_app_info,
            commands::init_repo,
            commands::open_repo,
            commands::get_repo_status,
            commands::list_remotes,
            commands::push_repo,
            commands::stage_files,
            commands::unstage_files,
            commands::discard_changes,
            commands::create_commit,
            commands::get_diff,
            commands::get_commit_diff,
            commands::list_branches,
            commands::create_branch,
            commands::switch_branch,
            commands::delete_branch,
            commands::list_commits,
            commands::preview_merge,
            commands::merge_branch,
            commands::abort_merge,
            commands::resolve_conflict,
            commands::continue_merge,
            commands::fetch_repo,
            commands::pull_repo,
            commands::add_remote,
            commands::list_stash,
            commands::stash_push,
            commands::stash_pop,
            commands::remove_remote,
            commands::get_conflict,
            commands::resolve_conflict_content,
            commands::get_github_status,
            commands::set_github_token,
            commands::delete_github_token,
            commands::create_github_repo,
            commands::get_ai_settings,
            commands::set_ai_settings,
            commands::set_ai_token,
            commands::delete_ai_token,
            commands::test_ai_connection,
            commands::list_ai_models,
            commands::agent_chat,
            commands::agent_review_conflicts,
            commands::agent_supervise_merge,
            commands::agent_approve,
            commands::revert_commit,
            commands::cherry_pick_commit,
            commands::abort_operation,
            commands::continue_operation,
            commands::preview_rebase,
            commands::rebase_branch,
            commands::abort_rebase,
            commands::continue_rebase,
            commands::get_forge_status,
            commands::set_forge_token,
            commands::delete_forge_token,
            commands::list_forge_namespaces,
            commands::create_forge_repo,
            commands::start_mcp_server,
            commands::stop_mcp_server,
            commands::get_mcp_status,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
