//! Thin Tauri command wrappers around [`crate::git`].
//! These are the only functions callable from the frontend via `invoke()`.

use crate::agent;
use crate::forge;
use crate::git;
use crate::github;
use crate::mcp;
use crate::models::{
    AgentChatResult, AgentFileReview, AgentSupervision, AiConnectionTest, AiSettings,
    AiSettingsInput, AppInfo, BranchInfo, ChatMsg, CommitInfo, ConflictFile, CreatedRepo,
    ForgeStatus, GithubStatus, McpStatus, MergeOutcome, MergePreview, OpOutcome, RebasePreview,
    Remote, RepoStatus, RepoSummary, StashEntry,
};

#[tauri::command]
pub fn get_app_info() -> AppInfo {
    let version = git::git_version();
    AppInfo {
        name: env!("CARGO_PKG_NAME").to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        git_available: version.is_some(),
        git_version: version,
    }
}

/// `git init` in `path` (creating the folder if needed).
#[tauri::command]
pub fn init_repo(path: String) -> Result<RepoSummary, String> {
    git::init_repo(&git::to_path(&path))
}

/// Open an existing repository at `path`.
#[tauri::command]
pub fn open_repo(path: String) -> Result<RepoSummary, String> {
    git::open_repo(&git::to_path(&path))
}

/// Working-tree status (branch, ahead/behind, changed files, conflicts).
#[tauri::command]
pub fn get_repo_status(path: String) -> Result<RepoStatus, String> {
    git::repo_status(&git::to_path(&path))
}

/// Configured remotes, e.g. an `origin` URL on GitHub/GitLab.
#[tauri::command]
pub fn list_remotes(path: String) -> Result<Vec<Remote>, String> {
    git::list_remotes(&git::to_path(&path))
}

/// Push the current branch to `remote` (defaults to `origin`).
#[tauri::command]
pub fn push_repo(
    path: String,
    remote: Option<String>,
    branch: Option<String>,
) -> Result<String, String> {
    git::push_repo(
        &git::to_path(&path),
        remote.as_deref(),
        branch.as_deref(),
    )
}

/// Stage files (`git add -- <files>`).
#[tauri::command]
pub fn stage_files(path: String, files: Vec<String>) -> Result<String, String> {
    git::stage_files(&git::to_path(&path), &files)
}

/// Unstage files (`git restore --staged`).
#[tauri::command]
pub fn unstage_files(path: String, files: Vec<String>) -> Result<String, String> {
    git::unstage_files(&git::to_path(&path), &files)
}

/// Discard working-tree changes to files (tracked: restore, untracked: clean).
#[tauri::command]
pub fn discard_changes(path: String, files: Vec<String>) -> Result<String, String> {
    git::discard_changes(&git::to_path(&path), &files)
}

/// Commit whatever is staged with `message`.
#[tauri::command]
pub fn create_commit(path: String, message: String) -> Result<String, String> {
    git::create_commit(&git::to_path(&path), &message)
}

/// Unified diff for one file (staged or unstaged).
#[tauri::command]
pub fn get_diff(path: String, staged: bool, file: Option<String>) -> Result<String, String> {
    git::get_diff(&git::to_path(&path), staged, file.as_deref())
}

/// Unified diff introduced by one commit (History view).
#[tauri::command]
pub fn get_commit_diff(path: String, hash: String) -> Result<String, String> {
    git::commit_diff(&git::to_path(&path), &hash)
}

/// All local + remote-tracking branches.
#[tauri::command]
pub fn list_branches(path: String) -> Result<Vec<BranchInfo>, String> {
    git::list_branches(&git::to_path(&path))
}

/// Create a branch, optionally switching to it.
#[tauri::command]
pub fn create_branch(path: String, name: String, checkout: bool) -> Result<String, String> {
    git::create_branch(&git::to_path(&path), &name, checkout)
}

/// Switch to a local branch.
#[tauri::command]
pub fn switch_branch(path: String, name: String) -> Result<String, String> {
    git::switch_branch(&git::to_path(&path), &name)
}

/// Delete a branch (`-d`, or `-D` with `force`).
#[tauri::command]
pub fn delete_branch(path: String, name: String, force: bool) -> Result<String, String> {
    git::delete_branch(&git::to_path(&path), &name, force)
}

/// Recent commits, newest first.
#[tauri::command]
pub fn list_commits(path: String, limit: Option<u32>) -> Result<Vec<CommitInfo>, String> {
    git::list_commits(&git::to_path(&path), limit)
}

/// Dry-run a merge of `source` into the current branch.
#[tauri::command]
pub fn preview_merge(path: String, source: String) -> Result<MergePreview, String> {
    git::preview_merge(&git::to_path(&path), &source)
}

/// Merge `source` into the current branch with the given strategy.
/// Conflicts come back as a `MergeOutcome`, not an error.
#[tauri::command]
pub fn merge_branch(
    path: String,
    source: String,
    strategy: Option<String>,
) -> Result<MergeOutcome, String> {
    git::merge_branch(&git::to_path(&path), &source, strategy.as_deref())
}

/// Abandon an in-progress merge.
#[tauri::command]
pub fn abort_merge(path: String) -> Result<String, String> {
    git::abort_merge(&git::to_path(&path))
}

/// Resolve one conflicted file by keeping the `"ours"` or `"theirs"` side.
#[tauri::command]
pub fn resolve_conflict(path: String, file: String, side: String) -> Result<String, String> {
    git::resolve_conflict(&git::to_path(&path), &file, &side)
}

/// Complete a merge once all conflicts are resolved.
#[tauri::command]
pub fn continue_merge(path: String) -> Result<String, String> {
    git::continue_merge(&git::to_path(&path))
}

/// `git fetch --all --prune`.
#[tauri::command]
pub fn fetch_repo(path: String) -> Result<String, String> {
    git::fetch_repo(&git::to_path(&path))
}

/// `git pull --ff-only`.
#[tauri::command]
pub fn pull_repo(path: String) -> Result<String, String> {
    git::pull_repo(&git::to_path(&path))
}

/// Add a remote (`git remote add`).
#[tauri::command]
pub fn add_remote(path: String, name: String, url: String) -> Result<String, String> {
    git::add_remote(&git::to_path(&path), &name, &url)
}

/// Stash entries, newest first.
#[tauri::command]
pub fn list_stash(path: String) -> Result<Vec<StashEntry>, String> {
    git::list_stash(&git::to_path(&path))
}

/// Shelve tracked changes (`git stash push`).
#[tauri::command]
pub fn stash_push(path: String, message: Option<String>) -> Result<String, String> {
    git::stash_push(&git::to_path(&path), message.as_deref())
}

/// Re-apply a stash entry (`git stash pop`).
#[tauri::command]
pub fn stash_pop(path: String, label: Option<String>) -> Result<String, String> {
    git::stash_pop(&git::to_path(&path), label.as_deref())
}

/// Remove a configured remote (`git remote remove`).
#[tauri::command]
pub fn remove_remote(path: String, name: String) -> Result<String, String> {
    git::remove_remote(&git::to_path(&path), &name)
}

/// All versions of a conflicted file, for the merge editor.
#[tauri::command]
pub fn get_conflict(path: String, file: String) -> Result<ConflictFile, String> {
    git::get_conflict(&git::to_path(&path), &file)
}

/// Save the user's merged result for a conflicted file and stage it.
#[tauri::command]
pub fn resolve_conflict_content(
    path: String,
    file: String,
    content: String,
) -> Result<String, String> {
    git::resolve_conflict_content(&git::to_path(&path), &file, &content)
}

/// Whether a GitHub token is stored (and its owner's login), if known.
#[tauri::command]
pub fn get_github_status() -> GithubStatus {
    github::github_status()
}

/// Validate a GitHub personal access token against the API and store it
/// in the OS credential store. The frontend never reads it back.
#[tauri::command]
pub async fn set_github_token(token: String) -> Result<GithubStatus, String> {
    github::set_token(&token).await
}

/// Forget the stored GitHub token.
#[tauri::command]
pub fn delete_github_token() -> Result<GithubStatus, String> {
    github::delete_token()
}

/// Create a repository on GitHub and optionally link + push a local repo.
#[tauri::command]
pub async fn create_github_repo(
    local_path: Option<String>,
    name: String,
    description: Option<String>,
    private: bool,
    owner: Option<String>,
    protocol: String,
    push_after: bool,
) -> Result<CreatedRepo, String> {
    let local_path = local_path.as_ref().map(|p| git::to_path(p));
    github::create_repo(
        local_path.as_deref(),
        &name,
        description.as_deref(),
        private,
        owner.as_deref(),
        &protocol,
        push_after,
    )
    .await
}

/* ---------------- AI agent + MCP server ---------------- */

#[tauri::command]
pub fn get_ai_settings(app: tauri::AppHandle) -> AiSettings {
    agent::get_settings(&app)
}

#[tauri::command]
pub fn set_ai_settings(
    app: tauri::AppHandle,
    settings: AiSettingsInput,
) -> Result<AiSettings, String> {
    agent::save_settings(&app, settings)
}

/// Store the AI provider API token in the OS credential store.
#[tauri::command]
pub fn set_ai_token(token: String) -> Result<bool, String> {
    agent::set_api_token(&token)
}

#[tauri::command]
pub fn delete_ai_token() -> Result<bool, String> {
    agent::delete_api_token()
}

#[tauri::command]
pub async fn test_ai_connection(app: tauri::AppHandle) -> AiConnectionTest {
    agent::test_connection(&app).await
}

#[tauri::command]
pub async fn list_ai_models(app: tauri::AppHandle) -> Result<Vec<String>, String> {
    agent::list_models(&app).await
}

#[tauri::command]
pub async fn agent_chat(
    app: tauri::AppHandle,
    path: String,
    messages: Vec<ChatMsg>,
) -> Result<AgentChatResult, String> {
    agent::chat(&app, &git::to_path(&path), &messages).await
}

#[tauri::command]
pub async fn agent_review_conflicts(
    app: tauri::AppHandle,
    path: String,
    file: Option<String>,
    instructions: Option<String>,
) -> Result<Vec<AgentFileReview>, String> {
    agent::review_conflicts(
        &app,
        &git::to_path(&path),
        file.as_deref(),
        instructions.as_deref(),
    )
    .await
}

#[tauri::command]
pub async fn agent_supervise_merge(
    app: tauri::AppHandle,
    path: String,
    source: String,
    instructions: Option<String>,
) -> Result<AgentSupervision, String> {
    agent::supervise_merge(&app, &git::to_path(&path), &source, instructions.as_deref()).await
}

/// Resolve a pending agent write-action approval from the frontend prompt.
#[tauri::command]
pub fn agent_approve(id: String, approved: bool) -> bool {
    agent::approve(&id, approved)
}

/* ---------------- history operations + rebase ---------------- */

#[tauri::command]
pub fn revert_commit(path: String, hash: String) -> Result<OpOutcome, String> {
    git::revert_commit(&git::to_path(&path), &hash)
}

#[tauri::command]
pub fn cherry_pick_commit(path: String, hash: String) -> Result<OpOutcome, String> {
    git::cherry_pick_commit(&git::to_path(&path), &hash)
}

#[tauri::command]
pub fn abort_operation(path: String) -> Result<String, String> {
    git::abort_operation(&git::to_path(&path))
}

#[tauri::command]
pub fn continue_operation(path: String) -> Result<String, String> {
    git::continue_operation(&git::to_path(&path))
}

#[tauri::command]
pub fn preview_rebase(path: String, source: String, onto: String) -> Result<RebasePreview, String> {
    git::preview_rebase(&git::to_path(&path), &source, &onto)
}

#[tauri::command]
pub fn rebase_branch(path: String, source: String, onto: String) -> Result<OpOutcome, String> {
    git::rebase_branch(&git::to_path(&path), &source, &onto)
}

#[tauri::command]
pub fn abort_rebase(path: String) -> Result<String, String> {
    git::abort_rebase(&git::to_path(&path))
}

#[tauri::command]
pub fn continue_rebase(path: String) -> Result<OpOutcome, String> {
    git::continue_rebase(&git::to_path(&path))
}

/* ---------------- GitLab / Gitea forges ---------------- */

#[tauri::command]
pub fn get_forge_status(provider: String) -> ForgeStatus {
    let status = forge::forge_status(&provider);
    ForgeStatus {
        provider: provider.trim().to_ascii_lowercase(),
        connected: status.connected,
        login: status.login,
    }
}

#[tauri::command]
pub async fn set_forge_token(
    provider: String,
    instance_url: String,
    token: String,
) -> Result<ForgeStatus, String> {
    let status = forge::set_forge_token(&provider, &instance_url, &token).await?;
    Ok(ForgeStatus {
        provider: provider.trim().to_ascii_lowercase(),
        connected: status.connected,
        login: status.login,
    })
}

#[tauri::command]
pub fn delete_forge_token(provider: String) -> Result<ForgeStatus, String> {
    let status = forge::delete_forge_token(&provider)?;
    Ok(ForgeStatus {
        provider: provider.trim().to_ascii_lowercase(),
        connected: status.connected,
        login: status.login,
    })
}

#[tauri::command]
pub async fn list_forge_namespaces(
    provider: String,
    instance_url: String,
) -> Result<Vec<String>, String> {
    forge::list_namespaces(&provider, &instance_url).await
}

#[tauri::command]
pub async fn create_forge_repo(
    provider: String,
    instance_url: String,
    local_path: Option<String>,
    name: String,
    description: Option<String>,
    private: bool,
    owner: Option<String>,
    protocol: String,
    push_after: bool,
) -> Result<CreatedRepo, String> {
    let local_path = local_path.as_ref().map(|p| git::to_path(p));
    forge::create_forge_repo(
        &provider,
        &instance_url,
        local_path.as_deref(),
        &name,
        description.as_deref(),
        private,
        owner.as_deref(),
        &protocol,
        push_after,
    )
    .await
}

#[tauri::command]
pub async fn start_mcp_server(port: u16) -> Result<McpStatus, String> {
    mcp::start(port).await
}

#[tauri::command]
pub fn stop_mcp_server() -> Result<McpStatus, String> {
    mcp::stop()
}

#[tauri::command]
pub fn get_mcp_status() -> McpStatus {
    mcp::status()
}
