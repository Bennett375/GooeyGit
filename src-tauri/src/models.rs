use serde::{Deserialize, Serialize};

/// Basic information about the running app, shown in the UI footer/status bar.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    pub name: String,
    pub version: String,
    pub git_available: bool,
    pub git_version: Option<String>,
}

/// A repository the user has opened or created in this session.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoSummary {
    pub path: String,
    pub name: String,
    pub branch: Option<String>,
    pub is_git_repo: bool,
}

/// Working-tree status, parsed from `git status --porcelain=v1 --branch`.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoStatus {
    pub branch: Option<String>,
    pub upstream: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    pub staged: Vec<String>,
    pub unstaged: Vec<String>,
    pub untracked: Vec<String>,
    /// Files with unresolved merge conflicts (porcelain `UU`, `AA`, ...).
    pub conflicted: Vec<String>,
    /// True while a merge is in progress (`.git/MERGE_HEAD` exists).
    pub merge_in_progress: bool,
    /// The branch being merged in, parsed from `.git/MERGE_MSG`
    /// (e.g. `feature` from "Merge branch 'feature'"), when known.
    pub merging_from: Option<String>,
    /// In-progress operation such as `"merge"`, `"rebase"`, or `"cherry-pick"`.
    pub operation: Option<String>,
    pub is_clean: bool,
}

/// A configured git remote, e.g. `origin` pointing at an online repository.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Remote {
    pub name: String,
    pub url: String,
}

/// A local or remote-tracking branch.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BranchInfo {
    pub name: String,
    pub is_current: bool,
    pub is_remote: bool,
    pub upstream: Option<String>,
    /// Raw `%(upstream:track)` text, e.g. `[ahead 1, behind 2]` or `[gone]`.
    pub tracking: Option<String>,
    pub short_hash: Option<String>,
    pub last_commit_subject: Option<String>,
    /// Local branches fully contained in the current branch (safe to delete,
    /// or shown as “merged” in the UI). Always false for remote branches
    /// and for the current branch itself.
    pub merged_into_current: bool,
}

/// One commit from `git log`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitInfo {
    pub hash: String,
    pub short_hash: String,
    pub subject: String,
    pub author: String,
    pub date: String,
}

/// What merging `source` into the current branch would do, computed without
/// touching the working tree.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MergePreview {
    pub source: String,
    pub target: String,
    /// Commits in `source` that are not yet in the current branch.
    pub commits_ahead: u32,
    /// Commits in the current branch that are not in `source`.
    pub commits_behind: u32,
    pub fast_forward_possible: bool,
    pub already_up_to_date: bool,
    /// Commits that would be brought in (newest first, capped).
    pub commits: Vec<CommitInfo>,
    /// Files differing between the merge base and `source`.
    pub files_changed: Vec<String>,
    pub working_tree_clean: bool,
    pub merge_in_progress: bool,
    /// Plain-English reason the merge cannot start right now, if any.
    pub blocked_reason: Option<String>,
    /// Files `git merge-tree` predicts will conflict (computed without
    /// touching the working tree). Empty when the merge is clean or
    /// already up to date.
    pub predicted_conflicts: Vec<String>,
}

/// The agent's supervision verdict for a proposed merge.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentSupervision {
    pub source: String,
    pub target: String,
    /// One of `"merge"`, `"no-ff"`, `"ff-only"`, `"squash"`.
    pub recommended_strategy: String,
    pub summary: String,
    pub risks: Vec<String>,
    pub predicted_conflicts: Vec<String>,
}

/// Result of a merge attempt. Conflicts are a normal outcome, not an error:
/// `status` is `"merged"`, `"fast_forward"`, `"already_up_to_date"`,
/// `"squash"`, or `"conflicts"`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MergeOutcome {
    pub status: String,
    pub message: String,
    pub source: String,
    pub target: String,
    pub conflicted_files: Vec<String>,
}

/// Outcome of a history operation (revert, cherry-pick, rebase) that can
/// stop midway with conflicts: `status` is `"done"` or `"conflicts"`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpOutcome {
    pub status: String,
    pub message: String,
    pub conflicted_files: Vec<String>,
}

/// What rebasing `source` onto `onto` would replay, computed up front.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RebasePreview {
    pub source: String,
    pub onto: String,
    pub commits_to_replay: u32,
    pub already_up_to_date: bool,
    pub commits: Vec<CommitInfo>,
    pub files_changed: Vec<String>,
    pub predicted_conflicts: Vec<String>,
    pub working_tree_clean: bool,
    pub blocked_reason: Option<String>,
}

/// One `git stash list` entry.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StashEntry {
    /// e.g. `stash@{0}`
    pub label: String,
    /// e.g. `On main: wip: my message`
    pub message: String,
}

/// Whether a GitHub token is stored (in the OS keychain) and who it
/// belongs to. The token itself is never sent to the frontend.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GithubStatus {
    pub connected: bool,
    pub login: Option<String>,
}

/// Connection state for a GitLab/Gitea forge token (login cached
/// alongside the token in the OS credential store).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ForgeStatus {
    pub provider: String,
    pub connected: bool,
    pub login: Option<String>,
}

/// Result of creating a repository on GitHub.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreatedRepo {
    /// e.g. `octocat/hello-world`
    pub full_name: String,
    pub html_url: String,
    pub clone_url: String,
    pub ssh_url: String,
    /// Remote name configured in the local repo (`origin`), if a local
    /// repo was involved.
    pub remote_name: Option<String>,
    /// The URL actually configured (`clone_url` or `ssh_url` per protocol).
    pub remote_url: Option<String>,
    pub pushed: bool,
    /// Why the follow-up push did not happen/failed, when applicable.
    /// Repo creation itself already succeeded in that case.
    pub push_message: Option<String>,
}

/// The three versions of a conflicted file plus its working-tree content
/// (with conflict markers), for the merge editor. Stages: base = `:1:`,
/// ours = `:2:` (your branch), theirs = `:3:` (incoming branch). A stage
/// is unavailable for add/add (no base) or modify/delete conflicts.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConflictFile {
    pub path: String,
    pub working: String,
    pub ours: String,
    pub theirs: String,
    pub base: String,
    pub ours_available: bool,
    pub theirs_available: bool,
    pub base_available: bool,
}

/// Settings the user can edit in the Agent tab (token excluded — that lives
/// in the OS credential store and is never sent to the frontend).
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiSettingsInput {
    /// `"ollama"` or `"openai-compatible"`
    pub provider: String,
    pub base_url: String,
    pub model: String,
    pub merge_instructions: String,
    pub auto_apply_proposals: bool,
    pub auto_approve_writes: bool,
    pub mcp_port: u16,
}

/// Full settings as reported to the frontend, including whether an API
/// token is stored (never the token itself).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AiSettings {
    pub provider: String,
    pub base_url: String,
    pub model: String,
    pub merge_instructions: String,
    pub auto_apply_proposals: bool,
    pub auto_approve_writes: bool,
    pub mcp_port: u16,
    pub has_api_token: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AiConnectionTest {
    pub ok: bool,
    pub message: String,
    pub models: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpStatus {
    pub running: bool,
    pub port: u16,
    pub url: String,
}

/// One message in the agent chat history.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatMsg {
    pub role: String,
    pub content: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentStep {
    pub tool: String,
    pub ok: bool,
    pub summary: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentChatResult {
    pub reply: String,
    pub steps: Vec<AgentStep>,
}

/// The agent's proposed resolution for one conflicted file.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentFileReview {
    pub file: String,
    pub proposal: String,
    pub explanation: String,
    pub applied: bool,
    pub error: Option<String>,
}
