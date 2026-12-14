//! In-app AI agent.
//!
//! The provider speaks the OpenAI-compatible chat-completions protocol for
//! both supported backends: a cloud API (bring your own base URL + token,
//! e.g. OpenAI/OpenRouter) and a local Ollama (`http://localhost:11434/v1`
//! exposes the same shape). The token, when needed, lives in the OS
//! credential store and is never returned to the frontend.
//!
//! Two ways the model can act, both through the same tool dispatch:
//! - `chat`: a tool-calling loop bound to one repository (the model may
//!   inspect, stage, commit, or write a merged file — but has no push,
//!   pull, delete-branch, or discard tools by design).
//! - `review_conflicts`: one focused completion per conflicted file that
//!   returns a proposed resolution for the user to preview/apply (or
//!   auto-apply + stage, if the user opted in).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::{Emitter, Manager};
use tokio::sync::oneshot;

use crate::git;
use crate::models::{
    AgentChatResult, AgentFileReview, AgentStep, AgentSupervision, AiConnectionTest, AiSettings,
    AiSettingsInput, ChatMsg, MergePreview,
};

type AgentResult<T> = Result<T, String>;

const TOKEN_SERVICE: &str = "gooeygit-ai";
const TOKEN_ACCOUNT: &str = "api-token";
const SETTINGS_FILE: &str = "gooeygit-ai-settings.json";
const MAX_STEPS: usize = 8;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct StoredSettings {
    provider: String,
    base_url: String,
    model: String,
    merge_instructions: String,
    auto_apply_proposals: bool,
    auto_approve_writes: bool,
    mcp_port: u16,
}

impl Default for StoredSettings {
    fn default() -> Self {
        Self {
            provider: "ollama".to_string(),
            base_url: "http://localhost:11434/v1".to_string(),
            model: "llama3.1".to_string(),
            merge_instructions: String::new(),
            auto_apply_proposals: false,
            auto_approve_writes: false,
            mcp_port: 7337,
        }
    }
}

fn settings_path(app: &tauri::AppHandle) -> AgentResult<PathBuf> {
    app.path()
        .app_config_dir()
        .map(|dir| dir.join(SETTINGS_FILE))
        .map_err(|e| format!("Could not find the app config folder: {e}"))
}

fn load_stored(app: &tauri::AppHandle) -> StoredSettings {
    let Ok(path) = settings_path(app) else {
        return StoredSettings::default();
    };
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn to_api(stored: &StoredSettings) -> AiSettings {
    AiSettings {
        provider: stored.provider.clone(),
        base_url: stored.base_url.clone(),
        model: stored.model.clone(),
        merge_instructions: stored.merge_instructions.clone(),
        auto_apply_proposals: stored.auto_apply_proposals,
        auto_approve_writes: stored.auto_approve_writes,
        mcp_port: stored.mcp_port,
        has_api_token: stored_token().ok().flatten().is_some(),
    }
}

pub fn get_settings(app: &tauri::AppHandle) -> AiSettings {
    to_api(&load_stored(app))
}

pub fn save_settings(app: &tauri::AppHandle, input: AiSettingsInput) -> AgentResult<AiSettings> {
    let provider = input.provider.trim().to_ascii_lowercase();
    if provider != "ollama" && provider != "openai-compatible" {
        return Err(format!(
            "Unknown provider “{provider}” — choose Ollama or OpenAI-compatible."
        ));
    }
    let base_url = input.base_url.trim().trim_end_matches('/').to_string();
    if base_url.is_empty() {
        return Err("Enter the provider base URL (e.g. http://localhost:11434/v1).".to_string());
    }
    let model = input.model.trim().to_string();
    if model.is_empty() {
        return Err("Enter a model name (or fetch the model list to pick one).".to_string());
    }
    let stored = StoredSettings {
        provider,
        base_url,
        model,
        merge_instructions: input.merge_instructions,
        auto_apply_proposals: input.auto_apply_proposals,
        auto_approve_writes: input.auto_approve_writes,
        mcp_port: if input.mcp_port == 0 { 7337 } else { input.mcp_port },
    };
    let path = settings_path(app)?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Could not create the settings folder: {e}"))?;
    }
    let text = serde_json::to_string_pretty(&stored)
        .map_err(|e| format!("Could not serialise settings: {e}"))?;
    std::fs::write(&path, text).map_err(|e| format!("Could not save settings: {e}"))?;
    Ok(to_api(&stored))
}

/* ---------------- API token (OS credential store) ---------------- */

fn token_entry() -> AgentResult<keyring::Entry> {
    keyring::Entry::new(TOKEN_SERVICE, TOKEN_ACCOUNT).map_err(|e| {
        format!("The OS credential store is unavailable ({e}), so the token cannot be stored securely.")
    })
}

pub fn stored_token() -> AgentResult<Option<String>> {
    match token_entry()?.get_password() {
        Ok(value) if !value.trim().is_empty() => Ok(Some(value)),
        Ok(_) => Ok(None),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(format!("Could not read the stored AI token: {e}")),
    }
}

pub fn set_api_token(token: &str) -> AgentResult<bool> {
    let token = token.trim();
    if token.is_empty() {
        return Err("Paste an API token first.".to_string());
    }
    if token.chars().any(char::is_whitespace) {
        return Err("That looks like more than one token — paste just the token itself.".to_string());
    }
    token_entry()?
        .set_password(token)
        .map_err(|e| format!("Could not save the token to the OS credential store: {e}"))?;
    Ok(true)
}

pub fn delete_api_token() -> AgentResult<bool> {
    match token_entry()?.delete_credential() {
        Ok(()) => Ok(true),
        Err(keyring::Error::NoEntry) => Ok(false),
        Err(e) => Err(format!("Could not remove the stored token: {e}")),
    }
}

fn require_token_if_needed(stored: &StoredSettings) -> AgentResult<Option<String>> {
    let token = stored_token()?;
    if stored.provider == "openai-compatible" && token.is_none() {
        return Err(
            "No API token stored yet — add one in the Agent tab (it stays in your OS credential store)."
                .to_string(),
        );
    }
    Ok(token)
}

/* ---------------- provider HTTP (OpenAI-compatible) ---------------- */

fn normalize_base(base: &str) -> String {
    base.trim().trim_end_matches('/').to_string()
}

/// Pure URL building, unit-tested below.
pub fn chat_completions_url(base: &str) -> String {
    let base = normalize_base(base);
    if base.ends_with("/chat/completions") {
        base
    } else if base.ends_with("/v1") {
        format!("{base}/chat/completions")
    } else {
        format!("{base}/v1/chat/completions")
    }
}

pub fn models_url(base: &str) -> String {
    let base = normalize_base(base);
    if base.ends_with("/models") {
        base
    } else if base.ends_with("/v1") {
        format!("{base}/models")
    } else {
        format!("{base}/v1/models")
    }
}

fn client() -> AgentResult<reqwest::Client> {
    reqwest::Client::builder()
        .user_agent("gooeygit-agent")
        .timeout(Duration::from_secs(180))
        .build()
        .map_err(|e| format!("Could not create the AI client: {e}"))
}

fn reach_error(stored: &StoredSettings, source: reqwest::Error) -> String {
    if stored.provider == "ollama" {
        format!(
            "Could not reach Ollama at {} ({source}). Is Ollama running? Start it with `ollama serve`, make sure a model is pulled (`ollama pull {}`), then try again.",
            stored.base_url, stored.model
        )
    } else {
        format!(
            "Could not reach the AI provider at {} ({source}). Check the base URL and your connection.",
            stored.base_url
        )
    }
}

async fn call_chat(
    stored: &StoredSettings,
    token: Option<&str>,
    messages: Vec<Value>,
    tools: Option<Vec<Value>>,
) -> AgentResult<Value> {
    let mut body = json!({
        "model": stored.model,
        "messages": messages,
        "temperature": 0.2,
        "stream": false,
    });
    if let Some(tools) = tools {
        body["tools"] = Value::Array(tools);
    }
    let mut request = client()?
        .post(chat_completions_url(&stored.base_url))
        .header("Accept", "application/json")
        .json(&body);
    if let Some(token) = token.filter(|t| !t.trim().is_empty()) {
        request = request.bearer_auth(token);
    }
    let response = request
        .send()
        .await
        .map_err(|e| reach_error(stored, e))?;
    let status = response.status();
    if !status.is_success() {
        let text = response.text().await.unwrap_or_default();
        let snippet: String = text.chars().take(400).collect();
        return Err(format!(
            "The AI provider returned HTTP {}: {}",
            status.as_u16(),
            snippet.trim()
        ));
    }
    response
        .json::<Value>()
        .await
        .map_err(|e| format!("The provider replied, but the answer could not be understood: {e}"))
}

/* ---------------- streaming chat (SSE) ---------------- */

#[derive(Debug, Default, Clone)]
struct ToolCallAccum {
    id: String,
    name: String,
    arguments: String,
}

/// Parse one SSE line (`data: {...}`) into its JSON value. Pure, for tests.
fn parse_sse_line(line: &str) -> Option<Value> {
    let data = line.trim().strip_prefix("data:")?.trim();
    if data.is_empty() || data == "[DONE]" {
        return None;
    }
    serde_json::from_str(data).ok()
}

/// Fold one streaming delta's tool_calls fragments into accumulators
/// keyed by the delta `index`. Pure, for tests.
fn merge_tool_deltas(accums: &mut Vec<ToolCallAccum>, deltas: &[Value]) {
    for delta in deltas {
        let index = delta.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
        while accums.len() <= index {
            accums.push(ToolCallAccum::default());
        }
        let slot = &mut accums[index];
        if let Some(id) = delta.get("id").and_then(Value::as_str) {
            slot.id = id.to_string();
        }
        if let Some(function) = delta.get("function") {
            if let Some(name) = function.get("name").and_then(Value::as_str) {
                if !name.is_empty() {
                    slot.name = name.to_string();
                }
            }
            if let Some(args) = function.get("arguments").and_then(Value::as_str) {
                slot.arguments.push_str(args);
            }
        }
    }
}

fn handle_sse_line(
    line: &str,
    full_text: &mut String,
    accums: &mut Vec<ToolCallAccum>,
    app: &tauri::AppHandle,
) {
    let Some(value) = parse_sse_line(line) else {
        return;
    };
    let Some(delta) = value.pointer("/choices/0/delta") else {
        return;
    };
    if let Some(content) = delta.get("content").and_then(Value::as_str) {
        if !content.is_empty() {
            full_text.push_str(content);
            let _ = app.emit("agent-stream", json!({"text": content}));
        }
    }
    if let Some(calls) = delta.get("tool_calls").and_then(Value::as_array) {
        merge_tool_deltas(accums, calls);
    }
}

/// Streaming variant of `call_chat` for the interactive chat loop: token
/// deltas are emitted to the frontend (`agent-stream` events) as they
/// arrive, and the reconstructed assistant message (with any tool calls
/// reassembled from fragments) is returned. Providers that ignore
/// `stream: true` and answer with plain JSON still work (fallback path).
async fn call_chat_streaming(
    app: &tauri::AppHandle,
    stored: &StoredSettings,
    token: Option<&str>,
    messages: Vec<Value>,
    tools: Option<Vec<Value>>,
) -> AgentResult<Value> {
    let mut body = json!({
        "model": stored.model,
        "messages": messages,
        "temperature": 0.2,
        "stream": true,
    });
    if let Some(tools) = tools {
        body["tools"] = Value::Array(tools);
    }
    let mut request = client()?
        .post(chat_completions_url(&stored.base_url))
        .header("Accept", "text/event-stream")
        .json(&body);
    if let Some(token) = token.filter(|t| !t.trim().is_empty()) {
        request = request.bearer_auth(token);
    }
    let mut response = request
        .send()
        .await
        .map_err(|e| reach_error(stored, e))?;
    let status = response.status();
    if !status.is_success() {
        let text = response.text().await.unwrap_or_default();
        let snippet: String = text.chars().take(400).collect();
        return Err(format!(
            "The AI provider returned HTTP {}: {}",
            status.as_u16(),
            snippet.trim()
        ));
    }
    let is_sse = response
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .map(|ct| ct.contains("text/event-stream"))
        .unwrap_or(false);
    if !is_sse {
        // Provider ignored stream:true — treat as a plain JSON response.
        let value: Value = response
            .json()
            .await
            .map_err(|e| format!("The provider replied, but the answer could not be understood: {e}"))?;
        return value
            .pointer("/choices/0/message")
            .cloned()
            .ok_or_else(|| "The provider response had no message (choices[0].message missing).".to_string());
    }

    let mut full_text = String::new();
    let mut accums: Vec<ToolCallAccum> = Vec::new();
    let mut buffer = String::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|e| reach_error(stored, e))?
    {
        buffer.push_str(&String::from_utf8_lossy(&chunk));
        while let Some(newline) = buffer.find('\n') {
            let line: String = buffer.drain(..=newline).collect();
            handle_sse_line(line.trim(), &mut full_text, &mut accums, app);
        }
    }
    if !buffer.trim().is_empty() {
        let line = buffer.trim().to_string();
        handle_sse_line(&line, &mut full_text, &mut accums, app);
    }

    let mut message = json!({
        "role": "assistant",
        "content": if full_text.is_empty() { Value::Null } else { Value::String(full_text) },
    });
    if !accums.is_empty() {
        message["tool_calls"] = Value::Array(
            accums
                .iter()
                .enumerate()
                .map(|(i, call)| {
                    json!({
                        "id": if call.id.is_empty() { format!("call_{i}") } else { call.id.clone() },
                        "type": "function",
                        "function": {"name": call.name.clone(), "arguments": call.arguments.clone()},
                    })
                })
                .collect(),
        );
    }
    Ok(message)
}

/* ---------------- per-action approvals for write tools ---------------- */

static PENDING_APPROVALS: std::sync::LazyLock<Mutex<HashMap<String, oneshot::Sender<bool>>>> =
    std::sync::LazyLock::new(|| Mutex::new(HashMap::new()));
static APPROVAL_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Tools that mutate the repository and require user approval in chat
/// (unless the user opted into auto-approve in settings).
const WRITE_TOOLS: &[&str] = &[
    "stage_files",
    "unstage_files",
    "create_commit",
    "resolve_conflict_content",
    "merge_branch",
    "rebase_branch",
    "revert_commit",
    "cherry_pick_commit",
];

fn tool_summary(name: &str, args: &Value) -> String {
    match name {
        "stage_files" | "unstage_files" => format!(
            "{name}: {}",
            str_array(args, "files").map(|f| f.join(", ")).unwrap_or_default()
        ),
        "create_commit" => format!(
            "create_commit: “{}”",
            opt_str(args, "message").unwrap_or_default()
        ),
        "resolve_conflict_content" => format!(
            "resolve_conflict_content: {} ({} chars)",
            opt_str(args, "file").unwrap_or_default(),
            args.get("content")
                .and_then(Value::as_str)
                .map(|c| c.chars().count())
                .unwrap_or(0)
        ),
        "merge_branch" => format!(
            "merge_branch: merge {} (strategy: {})",
            opt_str(args, "source").unwrap_or_default(),
            opt_str(args, "strategy").unwrap_or_else(|| "merge".to_string())
        ),
        "rebase_branch" => format!(
            "rebase_branch: rebase {} onto {}",
            opt_str(args, "source").unwrap_or_default(),
            opt_str(args, "onto").unwrap_or_default()
        ),
        "revert_commit" | "cherry_pick_commit" => {
            format!("{name} {}", opt_str(args, "hash").unwrap_or_default())
        }
        _ => name.to_string(),
    }
}

/// Ask the user (via the frontend prompt) to approve one write action.
/// Times out to a denial after 3 minutes.
async fn request_approval(app: &tauri::AppHandle, tool: &str, summary: &str) -> bool {
    let nonce = APPROVAL_COUNTER.fetch_add(1, Ordering::SeqCst);
    let id = format!("{}-{nonce}", std::process::id());
    let (tx, rx) = oneshot::channel();
    PENDING_APPROVALS.lock().unwrap().insert(id.clone(), tx);
    let _ = app.emit(
        "agent-approval-request",
        json!({"id": id, "tool": tool, "summary": summary}),
    );
    match tokio::time::timeout(Duration::from_secs(180), rx).await {
        Ok(Ok(approved)) => approved,
        _ => {
            PENDING_APPROVALS.lock().unwrap().remove(&id);
            false
        }
    }
}

/// Resolve a pending approval prompt from the frontend.
pub fn approve(id: &str, approved: bool) -> bool {
    match PENDING_APPROVALS.lock().unwrap().remove(id) {
        Some(tx) => tx.send(approved).is_ok(),
        None => false,
    }
}

async fn fetch_models(stored: &StoredSettings, token: Option<&str>) -> AgentResult<Vec<String>> {
    let mut request = client()?
        .get(models_url(&stored.base_url))
        .header("Accept", "application/json");
    if let Some(token) = token.filter(|t| !t.trim().is_empty()) {
        request = request.bearer_auth(token);
    }
    let response = request
        .send()
        .await
        .map_err(|e| reach_error(stored, e))?;
    let status = response.status();
    if !status.is_success() {
        let text = response.text().await.unwrap_or_default();
        let snippet: String = text.chars().take(300).collect();
        return Err(format!(
            "Listing models failed with HTTP {}: {}",
            status.as_u16(),
            snippet.trim()
        ));
    }
    let value: Value = response
        .json()
        .await
        .map_err(|e| format!("The provider replied, but its model list could not be understood: {e}"))?;
    let mut models: Vec<String> = value
        .get("data")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.get("id").and_then(Value::as_str).map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    models.sort();
    Ok(models)
}

pub async fn test_connection(app: &tauri::AppHandle) -> AiConnectionTest {
    let stored = load_stored(app);
    let token = match stored_token() {
        Ok(token) => token,
        Err(e) => {
            return AiConnectionTest {
                ok: false,
                message: e,
                models: Vec::new(),
            }
        }
    };
    if stored.provider == "openai-compatible" && token.is_none() {
        return AiConnectionTest {
            ok: false,
            message: "No API token stored yet — add one, then test again.".to_string(),
            models: Vec::new(),
        };
    }
    match fetch_models(&stored, token.as_deref()).await {
        Ok(models) => {
            let listed = if models.is_empty() {
                "no models listed".to_string()
            } else if models.iter().any(|m| m == &stored.model) {
                format!("{} model(s) available; selected model is in the list", models.len())
            } else {
                format!(
                    "{} model(s) available, but the selected model “{}” is not among them — pick one from the list",
                    models.len(),
                    stored.model
                )
            };
            AiConnectionTest {
                ok: true,
                message: format!(
                    "Connected to {} at {}{listed}.",
                    if stored.provider == "ollama" { "Ollama" } else { "the provider" },
                    if stored.base_url.ends_with('/') { stored.base_url.clone() } else { format!("{}/ ", stored.base_url) }
                ),
                models,
            }
        }
        Err(e) => AiConnectionTest {
            ok: false,
            message: e,
            models: Vec::new(),
        },
    }
}

pub async fn list_models(app: &tauri::AppHandle) -> AgentResult<Vec<String>> {
    let stored = load_stored(app);
    let token = require_token_if_needed(&stored)?;
    fetch_models(&stored, token.as_deref()).await
}

/* ---------------- tools (shared by agent chat, review, and MCP) ---------------- */

fn tool_schema(
    name: &str,
    description: &str,
    properties: Value,
    required: &[&str],
) -> Value {
    json!({
        "type": "function",
        "function": {
            "name": name,
            "description": description,
            "parameters": {
                "type": "object",
                "properties": properties,
                "required": required,
            }
        }
    })
}

fn path_prop() -> Value {
    json!({"type": "string", "description": "Absolute path to the local repository folder"})
}

pub fn tool_definitions() -> Vec<Value> {
    vec![
        tool_schema(
            "get_repo_status",
            "Get the working-tree status of a repo: branch, upstream, ahead/behind, staged/unstaged/untracked/conflicted files, and any merge in progress.",
            json!({"path": path_prop()}),
            &["path"],
        ),
        tool_schema(
            "get_conflict",
            "Get all versions of one conflicted file: working-tree content with conflict markers, plus base/ours/theirs from the git index.",
            json!({"path": path_prop(), "file": {"type": "string", "description": "Repo-relative conflicted file path"}}),
            &["path", "file"],
        ),
        tool_schema(
            "get_diff",
            "Get a unified diff for a file (working tree by default, or the staged version).",
            json!({"path": path_prop(), "staged": {"type": "boolean"}, "file": {"type": "string"}}),
            &["path"],
        ),
        tool_schema(
            "get_commit_diff",
            "Get the unified diff introduced by one commit, by hash (from list_commits).",
            json!({"path": path_prop(), "hash": {"type": "string"}}),
            &["path", "hash"],
        ),
        tool_schema(
            "revert_commit",
            "Revert one commit by hash (creates a new undo commit). May stop with conflicts.",
            json!({"path": path_prop(), "hash": {"type": "string"}}),
            &["path", "hash"],
        ),
        tool_schema(
            "cherry_pick_commit",
            "Cherry-pick one commit by hash onto the current branch. May stop with conflicts.",
            json!({"path": path_prop(), "hash": {"type": "string"}}),
            &["path", "hash"],
        ),
        tool_schema(
            "list_branches",
            "List local and remote-tracking branches with upstream tracking and merged-into-current flags.",
            json!({"path": path_prop()}),
            &["path"],
        ),
        tool_schema(
            "list_commits",
            "List recent commits, newest first.",
            json!({"path": path_prop(), "limit": {"type": "integer"}}),
            &["path"],
        ),
        tool_schema(
            "list_remotes",
            "List configured remotes and their URLs.",
            json!({"path": path_prop()}),
            &["path"],
        ),
        tool_schema(
            "preview_merge",
            "Dry-run merging a branch into the current branch: commits coming in, fast-forward possible, files touched, blockers. Changes nothing.",
            json!({"path": path_prop(), "source": {"type": "string", "description": "Branch/ref to merge in"}}),
            &["path", "source"],
        ),
        tool_schema(
            "preview_rebase",
            "Dry-run rebasing a branch onto another: commits to replay, already-up-to-date check, predicted conflicts.",
            json!({"path": path_prop(), "source": {"type": "string", "description": "Branch to rebase"}, "onto": {"type": "string", "description": "Branch to rebase onto"}}),
            &["path", "source", "onto"],
        ),
        tool_schema(
            "rebase_branch",
            "Rebase a branch onto another. May stop with conflicts (resolve, then the user continues in the app).",
            json!({"path": path_prop(), "source": {"type": "string"}, "onto": {"type": "string"}}),
            &["path", "source", "onto"],
        ),
        tool_schema(
            "stage_files",
            "Stage files (git add) in the repo.",
            json!({"path": path_prop(), "files": {"type": "array", "items": {"type": "string"}}}),
            &["path", "files"],
        ),
        tool_schema(
            "unstage_files",
            "Unstage files (git restore --staged) in the repo.",
            json!({"path": path_prop(), "files": {"type": "array", "items": {"type": "string"}}}),
            &["path", "files"],
        ),
        tool_schema(
            "create_commit",
            "Commit the currently staged changes with a message.",
            json!({"path": path_prop(), "message": {"type": "string"}}),
            &["path", "message"],
        ),
        tool_schema(
            "resolve_conflict_content",
            "Write a fully merged version of a conflicted file and stage it. Content must contain no conflict markers.",
            json!({"path": path_prop(), "file": {"type": "string"}, "content": {"type": "string", "description": "The complete merged file content"}}),
            &["path", "file", "content"],
        ),
        tool_schema(
            "merge_branch",
            "Merge a branch into the current branch. strategy: merge (default), no-ff, ff-only, or squash. Conflicts are reported, not thrown.",
            json!({"path": path_prop(), "source": {"type": "string"}, "strategy": {"type": "string"}}),
            &["path", "source"],
        ),
    ]
}

fn req_str(args: &Value, key: &str) -> AgentResult<String> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .ok_or_else(|| format!("Missing required argument: {key}"))
}

fn opt_str(args: &Value, key: &str) -> Option<String> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn str_array(args: &Value, key: &str) -> AgentResult<Vec<String>> {
    let items = args
        .get(key)
        .and_then(Value::as_array)
        .ok_or_else(|| format!("Argument {key} must be an array of strings"))?;
    Ok(items
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect())
}

fn to_json_text<T: Serialize>(value: &T) -> AgentResult<String> {
    serde_json::to_string(value).map_err(|e| format!("Could not serialise tool result: {e}"))
}

/// Execute one tool. When `bound_repo` is set (in-app agent chat), the
/// repo path is forced to it and any model-supplied path is ignored;
/// MCP calls pass `None` and must supply `path` themselves.
pub fn dispatch_tool(name: &str, args: &Value, bound_repo: Option<&Path>) -> AgentResult<String> {
    let path_buf: PathBuf = match bound_repo {
        Some(p) => p.to_path_buf(),
        None => PathBuf::from(req_str(args, "path")?),
    };
    let path = path_buf.as_path();
    match name {
        "get_repo_status" => to_json_text(&git::repo_status(path)?),
        "get_conflict" => to_json_text(&git::get_conflict(path, &req_str(args, "file")?)?),
        "get_diff" => {
            let staged = args.get("staged").and_then(Value::as_bool).unwrap_or(false);
            Ok(git::get_diff(path, staged, opt_str(args, "file").as_deref())?)
        }
        "get_commit_diff" => Ok(git::commit_diff(path, &req_str(args, "hash")?)?),
        "list_branches" => to_json_text(&git::list_branches(path)?),
        "list_commits" => {
            let limit = args.get("limit").and_then(Value::as_u64).map(|n| n as u32);
            to_json_text(&git::list_commits(path, limit)?)
        }
        "list_remotes" => to_json_text(&git::list_remotes(path)?),
        "preview_merge" => to_json_text(&git::preview_merge(path, &req_str(args, "source")?)?),
        "stage_files" => git::stage_files(path, &str_array(args, "files")?),
        "unstage_files" => git::unstage_files(path, &str_array(args, "files")?),
        "create_commit" => git::create_commit(path, &req_str(args, "message")?),
        "resolve_conflict_content" => git::resolve_conflict_content(
            path,
            &req_str(args, "file")?,
            args.get("content").and_then(Value::as_str).unwrap_or(""),
        ),
        "merge_branch" => to_json_text(&git::merge_branch(
            path,
            &req_str(args, "source")?,
            opt_str(args, "strategy").as_deref(),
        )?),
        "revert_commit" => to_json_text(&git::revert_commit(path, &req_str(args, "hash")?)?),
        "cherry_pick_commit" => {
            to_json_text(&git::cherry_pick_commit(path, &req_str(args, "hash")?)?)
        }
        "preview_rebase" => to_json_text(&git::preview_rebase(
            path,
            &req_str(args, "source")?,
            &req_str(args, "onto")?,
        )?),
        "rebase_branch" => to_json_text(&git::rebase_branch(
            path,
            &req_str(args, "source")?,
            &req_str(args, "onto")?,
        )?),
        _ => Err(format!("Unknown tool: {name}")),
    }
}

fn truncate(text: &str, max: usize) -> String {
    let mut out: String = text.chars().take(max).collect();
    if text.chars().count() > max {
        out.push('…');
    }
    out
}

/* ---------------- agent chat (tool-calling loop) ---------------- */

pub async fn chat(
    app: &tauri::AppHandle,
    repo_path: &Path,
    history: &[ChatMsg],
) -> AgentResult<AgentChatResult> {
    let stored = load_stored(app);
    let token = require_token_if_needed(&stored)?;

    let system = format!(
        "You are the GooeyGit agent, helping with the git repository at {}. \
         Use the provided tools to inspect the repository before answering or acting; do not guess at file contents, branches, or status. \
         You may stage/unstage files, create commits, merge branches, and write merged conflict resolutions when the user asks. \
         You have no tools to push, pull, fetch, delete branches, or discard changes — say so if asked. \
         Never invent tool results. Be concise, explain what you did and why, and call out anything that needs the user's decision (especially merge conflicts).",
        repo_path.display()
    );
    let mut messages: Vec<Value> = vec![json!({"role": "system", "content": system})];
    for msg in history {
        let role = if msg.role == "assistant" { "assistant" } else { "user" };
        messages.push(json!({"role": role, "content": msg.content}));
    }

    let tools = tool_definitions();
    let mut steps: Vec<AgentStep> = Vec::new();
    let mut reply = String::new();

    for _ in 0..MAX_STEPS {
        let message = call_chat_streaming(
            app,
            &stored,
            token.as_deref(),
            messages.clone(),
            Some(tools.clone()),
        )
        .await?;
        let tool_calls = message
            .get("tool_calls")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if tool_calls.is_empty() {
            reply = message
                .get("content")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            break;
        }
        messages.push(message);
        for call in &tool_calls {
            let call_id = call.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
            let name = call
                .pointer("/function/name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            let args_text = call
                .pointer("/function/arguments")
                .and_then(Value::as_str)
                .unwrap_or("{}");
            let mut args: Value = serde_json::from_str(args_text).unwrap_or_else(|_| json!({}));
            if !args.is_object() {
                args = json!({});
            }
            // Bound-repo safety: the model never chooses the repository.
            if let Value::Object(map) = &mut args {
                map.insert("path".to_string(), json!(repo_path.display().to_string()));
            }
            // Write actions need explicit user approval (unless opted out).
            if WRITE_TOOLS.contains(&name.as_str()) && !stored.auto_approve_writes {
                let summary = tool_summary(&name, &args);
                if !request_approval(app, &name, &summary).await {
                    steps.push(AgentStep {
                        tool: name.clone(),
                        ok: false,
                        summary: format!("Skipped (not approved): {summary}"),
                    });
                    messages.push(json!({
                        "role": "tool",
                        "tool_call_id": call_id,
                        "content": format!("Error: The user did not approve this action ({summary}). Do not retry it without asking again."),
                    }));
                    continue;
                }
            }
            let result = dispatch_tool(&name, &args, Some(repo_path));
            let (ok, summary_src) = match &result {
                Ok(text) => (true, text.clone()),
                Err(e) => (false, e.clone()),
            };
            steps.push(AgentStep {
                tool: name,
                ok,
                summary: truncate(summary_src.trim(), 180),
            });
            let content = match result {
                Ok(text) => text,
                Err(e) => format!("Error: {e}"),
            };
            messages.push(json!({"role": "tool", "tool_call_id": call_id, "content": content}));
        }
    }
    if reply.is_empty() {
        reply = format!(
            "(The agent stopped after {MAX_STEPS} tool steps without a final answer — ask it to wrap up.)"
        );
    }
    Ok(AgentChatResult { reply, steps })
}

/* ---------------- conflict review proposals ---------------- */

const PROPOSAL_OPEN: &str = "<<<GOOEYGIT_MERGED>>>";
const PROPOSAL_CLOSE: &str = "<<<GOOEYGIT_END>>>";

/// Split the model's reply into (explanation, proposed file content).
/// Pure, for testing.
pub fn parse_proposal(content: &str) -> AgentResult<(String, String)> {
    let open = content
        .find(PROPOSAL_OPEN)
        .ok_or_else(|| "The model did not return a merged file in the expected format.".to_string())?;
    let explanation = content[..open].trim().to_string();
    let rest = &content[open + PROPOSAL_OPEN.len()..];
    let close = rest
        .find(PROPOSAL_CLOSE)
        .ok_or_else(|| "The model's merged file was truncated (missing its end marker).".to_string())?;
    let mut proposal = &rest[..close];
    if let Some(stripped) = proposal.strip_prefix('\n') {
        proposal = stripped;
    }
    if let Some(stripped) = proposal.strip_prefix("\r\n") {
        proposal = stripped;
    }
    Ok((explanation, proposal.to_string()))
}

async fn review_one(
    stored: &StoredSettings,
    token: Option<&str>,
    repo_path: &Path,
    file: &str,
    instructions: &str,
) -> AgentResult<AgentFileReview> {
    let conflict = git::get_conflict(repo_path, file)?;
    let system = "You are an expert engineer resolving a git merge conflict. \
        You will be given the user's instructions and four versions of one file: base (common ancestor), ours (current branch), theirs (incoming branch), and the working tree with conflict markers. \
        Produce ONE complete resolved file that best follows the user's instructions while preserving both sides' intent. \
        Reply with a short explanation (a few sentences: what you chose and why), then the complete merged file between the markers <<<GOOEYGIT_MERGED>>> and <<<GOOEYGIT_END>>> on their own lines. \
        The merged file must contain no conflict markers (<<<<<<<, =======, >>>>>>>) and no commentary inside it.";
    let user = format!(
        "User instructions:\n{instructions}\n\nFile: {file}\n\n\
         === BASE (common ancestor{}) ===\n{}\n\n\
         === OURS (current branch) ===\n{}\n\n\
         === THEIRS (incoming branch) ===\n{}\n\n\
         === WORKING TREE (git's attempt, with markers) ===\n{}",
        if conflict.base_available { "" } else { " — unavailable for this conflict" },
        conflict.base,
        conflict.ours,
        conflict.theirs,
        conflict.working,
    );
    let messages = vec![
        json!({"role": "system", "content": system}),
        json!({"role": "user", "content": user}),
    ];
    let response = call_chat(stored, token, messages, None).await?;
    let content = response
        .pointer("/choices/0/message/content")
        .and_then(Value::as_str)
        .ok_or_else(|| "The model returned no text for this file.".to_string())?;
    let (explanation, proposal) = parse_proposal(content)?;
    if git::contains_conflict_markers(&proposal) {
        return Err(
            "The model's proposal still contains conflict markers — not applied. Open it in the conflict editor to fix it by hand."
                .to_string(),
        );
    }
    let mut applied = false;
    if stored.auto_apply_proposals {
        git::resolve_conflict_content(repo_path, file, &proposal)?;
        applied = true;
    }
    Ok(AgentFileReview {
        file: file.to_string(),
        proposal,
        explanation: if explanation.is_empty() {
            "Proposed resolution (no explanation given).".to_string()
        } else {
            explanation
        },
        applied,
        error: None,
    })
}

/// Per-run override -> saved merge instructions -> fallback default.
fn resolve_instructions(
    stored: &StoredSettings,
    instructions_override: Option<&str>,
    fallback: &str,
) -> String {
    if let Some(s) = instructions_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return s.to_string();
    }
    let saved = stored.merge_instructions.trim();
    if !saved.is_empty() {
        return saved.to_string();
    }
    fallback.to_string()
}

pub async fn review_conflicts(
    app: &tauri::AppHandle,
    repo_path: &Path,
    file: Option<&str>,
    instructions_override: Option<&str>,
) -> AgentResult<Vec<AgentFileReview>> {
    let stored = load_stored(app);
    let token = require_token_if_needed(&stored)?;

    let instructions = resolve_instructions(
        &stored,
        instructions_override,
        "Resolve the conflict sensibly, preserving both sides' intent. Prefer the current branch when the incoming change is only cosmetic.",
    );

    let status = git::repo_status(repo_path)?;
    let files: Vec<String> = match file {
        Some(f) => vec![f.to_string()],
        None => status.conflicted.clone(),
    };
    if files.is_empty() {
        return Err(
            "No merge conflicts to review right now. Start a merge (Branches & Merge tab) and the agent can review the conflicts it produces."
                .to_string(),
        );
    }

    let mut reviews = Vec::new();
    for f in &files {
        match review_one(&stored, token.as_deref(), repo_path, f, &instructions).await {
            Ok(review) => reviews.push(review),
            Err(e) => reviews.push(AgentFileReview {
                file: f.clone(),
                proposal: String::new(),
                explanation: String::new(),
                applied: false,
                error: Some(e),
            }),
        }
    }
    Ok(reviews)
}

/// Parse the supervision verdict JSON out of a model reply (it may be
/// wrapped in prose or a code fence). Pure, for testing.
pub fn parse_supervision(content: &str, preview: &MergePreview) -> AgentResult<AgentSupervision> {
    let start = content
        .find('{')
        .ok_or_else(|| "The agent's reply contained no recommendation.".to_string())?;
    let end = content
        .rfind('}')
        .ok_or_else(|| "The agent's reply was truncated.".to_string())?;
    let value: Value = serde_json::from_str(&content[start..=end])
        .map_err(|e| format!("Could not parse the agent's recommendation: {e}"))?;
    let raw_strategy = value
        .get("strategy")
        .and_then(Value::as_str)
        .unwrap_or("merge")
        .trim()
        .to_ascii_lowercase();
    let strategy = match raw_strategy.as_str() {
        "no-ff" | "ff-only" | "squash" | "merge" => raw_strategy,
        _ => "merge".to_string(),
    };
    let mut summary = value
        .get("summary")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_string();
    if summary.is_empty() {
        summary = format!("The agent recommends the “{strategy}” strategy for this merge.");
    }
    let risks: Vec<String> = value
        .get("risks")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default();
    Ok(AgentSupervision {
        source: preview.source.clone(),
        target: preview.target.clone(),
        recommended_strategy: strategy,
        summary,
        risks,
        predicted_conflicts: preview.predicted_conflicts.clone(),
    })
}

/// Ask the agent to supervise a proposed merge: it reviews the preview
/// (commits, files, predicted conflicts) against the user's instructions
/// and returns a recommended strategy with risks. It does not merge —
/// the user (or the UI's "merge using recommendation" button) executes.
pub async fn supervise_merge(
    app: &tauri::AppHandle,
    repo_path: &Path,
    source: &str,
    instructions_override: Option<&str>,
) -> AgentResult<AgentSupervision> {
    let stored = load_stored(app);
    let token = require_token_if_needed(&stored)?;
    let preview = git::preview_merge(repo_path, source)?;
    if let Some(reason) = &preview.blocked_reason {
        if !preview.already_up_to_date {
            return Err(reason.clone());
        }
    }
    if preview.already_up_to_date {
        return Ok(AgentSupervision {
            source: preview.source.clone(),
            target: preview.target.clone(),
            recommended_strategy: "merge".to_string(),
            summary: format!(
                "“{}” is already fully contained in “{}” — there is nothing to merge.",
                preview.source, preview.target
            ),
            risks: Vec::new(),
            predicted_conflicts: Vec::new(),
        });
    }

    let instructions = resolve_instructions(
        &stored,
        instructions_override,
        "Supervise conservatively: prefer a plain merge commit for diverged branches, fast-forward when possible, warn loudly about predicted conflicts, and flag anything that looks risky or unrelated.",
    );
    let subjects: Vec<&str> = preview.commits.iter().map(|c| c.subject.as_str()).collect();
    let system = "You supervise git merges for a careful engineer. \
        You are given a merge preview computed by git itself (including conflict predictions from git merge-tree). \
        Recommend how the merge should happen and flag risks. \
        Reply with ONLY a JSON object: {\"strategy\": \"merge\" | \"no-ff\" | \"ff-only\" | \"squash\", \"summary\": \"1-3 sentences\", \"risks\": [\"...\"]}. \
        Strategy meanings: merge = merge commit, fast-forwarding automatically when possible; no-ff = always create a merge commit; ff-only = fast-forward or fail; squash = fold into one commit for the user to write.";
    let user = format!(
        "User instructions:\n{instructions}\n\n\
         Merge preview:\n\
         - Source branch: {}\n\
         - Target branch: {}\n\
         - Commits coming in: {} ({})\n\
         - Commits only on target: {}\n\
         - Fast-forward possible: {}\n\
         - Files changed: {}\n\
         - Predicted conflicts (git merge-tree): {}\n\
         - Working tree clean: {}",
        preview.source,
        preview.target,
        preview.commits_ahead,
        subjects.join("; "),
        preview.commits_behind,
        preview.fast_forward_possible,
        preview.files_changed.join(", "),
        if preview.predicted_conflicts.is_empty() {
            "none predicted".to_string()
        } else {
            preview.predicted_conflicts.join(", ")
        },
        preview.working_tree_clean,
    );
    let messages = vec![
        json!({"role": "system", "content": system}),
        json!({"role": "user", "content": user}),
    ];
    let response = call_chat(&stored, token.as_deref(), messages, None).await?;
    let content = response
        .pointer("/choices/0/message/content")
        .and_then(Value::as_str)
        .ok_or_else(|| "The model returned no text for this supervision request.".to_string())?;
    parse_supervision(content, &preview)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_provider_urls() {
        // Ollama local
        assert_eq!(
            chat_completions_url("http://localhost:11434/v1"),
            "http://localhost:11434/v1/chat/completions"
        );
        assert_eq!(
            models_url("http://localhost:11434/v1"),
            "http://localhost:11434/v1/models"
        );
        // Base without /v1 (common user mistake) still works
        assert_eq!(
            chat_completions_url("http://localhost:11434"),
            "http://localhost:11434/v1/chat/completions"
        );
        assert_eq!(
            chat_completions_url("https://api.openai.com/v1/"),
            "https://api.openai.com/v1/chat/completions"
        );
        // Already-complete endpoints are left alone
        assert_eq!(
            chat_completions_url("https://proxy.example.com/v1/chat/completions"),
            "https://proxy.example.com/v1/chat/completions"
        );
        assert_eq!(
            models_url("https://api.openai.com/v1/models"),
            "https://api.openai.com/v1/models"
        );
    }

    #[test]
    fn parses_agent_proposals() {
        let content = "I kept ours because logging was restyled on main.\n<<<GOOEYGIT_MERGED>>>\nline1\nmerged\nline3\n<<<GOOEYGIT_END>>>\n";
        let (explanation, proposal) = parse_proposal(content).unwrap();
        assert!(explanation.contains("kept ours"));
        assert_eq!(proposal, "line1\nmerged\nline3\n");
        assert!(parse_proposal("no markers here").is_err());
        assert!(parse_proposal("<<<GOOEYGIT_MERGED>>>\nunterminated").is_err());
    }

    #[test]
    fn parses_supervision_verdicts() {
        let preview = MergePreview {
            source: "feature".to_string(),
            target: "main".to_string(),
            commits_ahead: 2,
            commits_behind: 1,
            fast_forward_possible: false,
            already_up_to_date: false,
            commits: Vec::new(),
            files_changed: vec!["f.txt".to_string()],
            working_tree_clean: true,
            merge_in_progress: false,
            blocked_reason: None,
            predicted_conflicts: vec!["f.txt".to_string()],
        };
        let fenced = "Here is my verdict:\n```json\n{\"strategy\": \"no-ff\", \"summary\": \"Diverged, so keep a merge commit.\", \"risks\": [\"f.txt will conflict\"]}\n```";
        let verdict = parse_supervision(fenced, &preview).unwrap();
        assert_eq!(verdict.recommended_strategy, "no-ff");
        assert!(verdict.summary.contains("Diverged"));
        assert_eq!(verdict.risks, vec!["f.txt will conflict"]);
        assert_eq!(verdict.predicted_conflicts, vec!["f.txt"]);

        // Unknown strategies fall back to a plain merge.
        let bogus = parse_supervision("{\"strategy\": \"yolo\", \"summary\": \"go\", \"risks\": []}", &preview).unwrap();
        assert_eq!(bogus.recommended_strategy, "merge");
        assert!(parse_supervision("no json here", &preview).is_err());
    }

    #[test]
    fn parses_sse_lines_and_reassembles_tool_calls() {
        let chunk = parse_sse_line("data: {\"choices\":[{\"delta\":{\"content\":\"Hel\"}}]}").unwrap();
        assert_eq!(chunk["choices"][0]["delta"]["content"], "Hel");
        assert!(parse_sse_line("data: [DONE]").is_none());
        assert!(parse_sse_line(": keepalive").is_none());
        assert!(parse_sse_line("event: message").is_none());

        // Tool-call fragments across two deltas reassemble into one call.
        let mut accums: Vec<ToolCallAccum> = Vec::new();
        merge_tool_deltas(
            &mut accums,
            &[json!({"index": 0, "id": "call_1", "function": {"name": "get_repo_", "arguments": "{\"pa"}})],
        );
        merge_tool_deltas(
            &mut accums,
            &[json!({"index": 0, "function": {"name": "status", "arguments": "th\": \"/tmp/r\"}"}})],
        );
        assert_eq!(accums.len(), 1);
        assert_eq!(accums[0].id, "call_1");
        // OpenAI streams send the full name once; later fragments append args only.
        assert!(accums[0].name == "get_repo_" || accums[0].name == "status");
        assert_eq!(accums[0].arguments, "{\"path\": \"/tmp/r\"}");
    }

    #[test]
    fn tool_definitions_include_path_and_cover_reads() {
        let tools = tool_definitions();
        assert!(tools.len() >= 10);
        for tool in &tools {
            let params = tool.pointer("/function/parameters").unwrap();
            assert!(params.get("properties").unwrap().get("path").is_some());
            assert!(params.get("required").unwrap().as_array().unwrap().iter().any(|r| r == "path"));
        }
    }

    #[test]
    fn dispatch_requires_path_when_unbound() {
        let err = dispatch_tool("get_repo_status", &json!({}), None).unwrap_err();
        assert!(err.contains("path"));
        let err = dispatch_tool("nonsense_tool", &json!({"path": "/tmp/x"}), None).unwrap_err();
        assert!(err.contains("Unknown tool"));
    }
}
