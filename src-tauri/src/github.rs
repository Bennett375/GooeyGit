//! GitHub integration: personal-access-token storage in the OS credential
//! store (Windows Credential Manager / macOS Keychain / Linux Secret
//! Service, via the `keyring` crate) and the REST calls needed to validate
//! a token and create a repository.
//!
//! The token never leaves the backend: the frontend can only ask whether
//! one is stored (`github_status`) and connect/disconnect.

use std::path::Path;
use std::time::Duration;

use serde::Deserialize;

use crate::git;
use crate::models::{CreatedRepo, GithubStatus};

type GhResult<T> = Result<T, String>;

const SERVICE: &str = "gooeygit-github";
const TOKEN_ACCOUNT: &str = "personal-access-token";
const LOGIN_ACCOUNT: &str = "login";
const API_BASE: &str = "https://api.github.com";
const USER_AGENT: &str = "gooeygit";

fn entry(account: &str) -> GhResult<keyring::Entry> {
    keyring::Entry::new(SERVICE, account).map_err(|e| {
        format!("The OS credential store is unavailable ({e}). GooeyGit cannot store your GitHub token securely on this machine.")
    })
}

fn read_secret(account: &str) -> GhResult<Option<String>> {
    match entry(account)?.get_password() {
        Ok(value) if !value.trim().is_empty() => Ok(Some(value)),
        Ok(_) => Ok(None),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(format!("Could not read the stored credential: {e}")),
    }
}

fn stored_token() -> GhResult<Option<String>> {
    read_secret(TOKEN_ACCOUNT)
}

/// Connection state for the UI. Never fails: any storage problem reports
/// as "not connected" rather than breaking the panel.
pub fn github_status() -> GithubStatus {
    match stored_token() {
        Ok(Some(_)) => GithubStatus {
            connected: true,
            login: read_secret(LOGIN_ACCOUNT).ok().flatten(),
        },
        _ => GithubStatus {
            connected: false,
            login: None,
        },
    }
}

fn save_secret(account: &str, value: &str) -> GhResult<()> {
    entry(account)?
        .set_password(value)
        .map_err(|e| format!("Could not save the credential to the OS store: {e}"))
}

/// Forget the stored GitHub token (and cached login).
pub fn delete_token() -> GhResult<GithubStatus> {
    for account in [TOKEN_ACCOUNT, LOGIN_ACCOUNT] {
        match entry(account)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => {}
            Err(e) => return Err(format!("Could not remove the stored credential: {e}")),
        }
    }
    Ok(GithubStatus {
        connected: false,
        login: None,
    })
}

fn client() -> GhResult<reqwest::Client> {
    reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| format!("Could not create the GitHub client: {e}"))
}

#[derive(Debug, Deserialize)]
struct GhUser {
    login: String,
}

#[derive(Debug, Deserialize)]
struct GhRepo {
    full_name: String,
    html_url: String,
    clone_url: String,
    ssh_url: String,
}

/// Turn a GitHub error response into a sentence a human can act on.
/// Pure (status + parsed message in, string out) so it can be unit-tested.
pub(crate) fn friendly_api_error(status: reqwest::StatusCode, message: &str) -> String {
    let detail = if message.trim().is_empty() {
        String::new()
    } else {
        format!(" GitHub said: {}", message.trim())
    };
    match status.as_u16() {
        401 => format!(
            "GitHub rejected this token (401). It may be expired, mistyped, or revoked — create a new one under GitHub → Settings → Developer settings → Personal access tokens (classic tokens need the `repo` scope).{detail}"
        ),
        403 => format!(
            "GitHub refused the request (403) — the token may lack permission to create repositories, or the API rate limit is exhausted.{detail}"
        ),
        404 => format!(
            "Not found (404). If you named an organisation as owner, check the spelling and that your token can access it.{detail}"
        ),
        422 => format!(
            "GitHub could not create the repository (422) — usually the name is already taken on this account, or is invalid.{detail}"
        ),
        code => format!("GitHub request failed ({code}).{detail}"),
    }
}

async fn parse_error(response: reqwest::Response) -> String {
    let status = response.status();
    let body = response.text().await.unwrap_or_default();
    let (mut message, mut field_errors) = (String::new(), Vec::new());
    if let Ok(value) = serde_json::from_str::<serde_json::Value>(&body) {
        if let Some(m) = value.get("message").and_then(|m| m.as_str()) {
            message = m.to_string();
        }
        if let Some(errors) = value.get("errors").and_then(|e| e.as_array()) {
            for err in errors {
                if let Some(m) = err.get("message").and_then(|m| m.as_str()) {
                    field_errors.push(m.to_string());
                }
            }
        }
    }
    if !field_errors.is_empty() {
        let joined = field_errors.join("; ");
        message = if message.is_empty() {
            joined
        } else {
            format!("{message} ({joined})")
        };
    }
    friendly_api_error(status, &message)
}

async fn api_get_user(token: &str) -> GhResult<GhUser> {
    let response = client()?
        .get(format!("{API_BASE}/user"))
        .bearer_auth(token)
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28")
        .send()
        .await
        .map_err(|e| format!("Could not reach GitHub ({e}). Check your connection and try again."))?;
    if !response.status().is_success() {
        return Err(parse_error(response).await);
    }
    response
        .json::<GhUser>()
        .await
        .map_err(|e| format!("GitHub replied, but its answer could not be understood: {e}"))
}

async fn api_create_repo(
    token: &str,
    owner: Option<&str>,
    name: &str,
    description: Option<&str>,
    private: bool,
) -> GhResult<GhRepo> {
    let owner = owner.map(str::trim).filter(|o| !o.is_empty());
    let endpoint = match owner {
        Some(owner) => {
            if owner.contains('/') || owner.chars().any(char::is_whitespace) {
                return Err(
                    "The owner must be a single GitHub username or organisation name, like `octocat` or `my-org`."
                        .to_string(),
                );
            }
            format!("{API_BASE}/orgs/{owner}/repos")
        }
        None => format!("{API_BASE}/user/repos"),
    };
    let body = serde_json::json!({
        "name": name,
        "description": description.unwrap_or(""),
        "private": private,
        "auto_init": false,
    });
    let response = client()?
        .post(endpoint)
        .bearer_auth(token)
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28")
        .json(&body)
        .send()
        .await
        .map_err(|e| format!("Could not reach GitHub ({e}). Check your connection and try again."))?;
    if !response.status().is_success() {
        return Err(parse_error(response).await);
    }
    response
        .json::<GhRepo>()
        .await
        .map_err(|e| format!("GitHub created the repo, but its answer could not be understood: {e}"))
}

/// GitHub repository-name rules, checked locally so the API round-trip is
/// only spent on names that can succeed. Pure, for testing.
pub fn validate_repo_name(name: &str) -> GhResult<String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Give the repository a name first.".to_string());
    }
    if name.len() > 100 {
        return Err("Repository names can be at most 100 characters.".to_string());
    }
    if name == "." || name == ".." {
        return Err(format!("“{name}” is not a usable repository name."));
    }
    if name.to_ascii_lowercase().ends_with(".git") {
        return Err("Drop the `.git` suffix — GitHub adds that itself.".to_string());
    }
    if !name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
    {
        return Err(
            "Repository names may only contain letters, numbers, `.`, `-` and `_`."
                .to_string(),
        );
    }
    Ok(name.to_string())
}

/// Validate a token against GitHub (`GET /user`) and, only if it works,
/// store it in the OS credential store.
pub async fn set_token(token: &str) -> GhResult<GithubStatus> {
    let token = token.trim();
    if token.is_empty() {
        return Err("Paste your GitHub personal access token first.".to_string());
    }
    if token.chars().any(char::is_whitespace) {
        return Err(
            "That looks like more than one token — paste just the token itself, with no spaces."
                .to_string(),
        );
    }
    let user = api_get_user(token).await?;
    save_secret(TOKEN_ACCOUNT, token)?;
    save_secret(LOGIN_ACCOUNT, &user.login)?;
    Ok(GithubStatus {
        connected: true,
        login: Some(user.login),
    })
}

/// Create a repository on GitHub and, when a local folder is given, link it
/// up as `origin` (initialising the folder as a git repo if needed) and
/// optionally push the current branch.
pub async fn create_repo(
    local_path: Option<&Path>,
    name: &str,
    description: Option<&str>,
    private: bool,
    owner: Option<&str>,
    protocol: &str,
    push_after: bool,
) -> GhResult<CreatedRepo> {
    let token = stored_token()?.ok_or_else(|| {
        "Connect GitHub first: add a personal access token in the panel above.".to_string()
    })?;
    let name = validate_repo_name(name)?;
    let protocol = protocol.trim().to_ascii_lowercase();
    if protocol != "https" && protocol != "ssh" {
        return Err(format!("Unknown protocol “{protocol}” — expected https or ssh."));
    }

    // Fail fast on local problems before spending the API call.
    if let Some(path) = local_path {
        if !git::is_git_repo(path) {
            git::init_repo(path)?;
        }
        if let Some(existing) = git::list_remotes(path)?
            .into_iter()
            .find(|r| r.name == "origin")
        {
            return Err(format!(
                "This folder already has an `origin` remote ({}) — it is already linked to a host. Remove that remote below if you really want to repoint it.",
                existing.url
            ));
        }
    }

    let created = api_create_repo(&token, owner, &name, description, private).await?;
    let remote_url = if protocol == "ssh" {
        created.ssh_url.clone()
    } else {
        created.clone_url.clone()
    };

    let mut outcome = CreatedRepo {
        full_name: created.full_name.clone(),
        html_url: created.html_url.clone(),
        clone_url: created.clone_url.clone(),
        ssh_url: created.ssh_url.clone(),
        remote_name: None,
        remote_url: None,
        pushed: false,
        push_message: None,
    };

    if let Some(path) = local_path {
        git::add_remote(path, "origin", &remote_url).map_err(|e| {
            format!(
                "The GitHub repository {} was created, but linking it locally failed: {e}\nYou can add it manually with: git remote add origin {remote_url}",
                created.full_name
            )
        })?;
        outcome.remote_name = Some("origin".to_string());
        outcome.remote_url = Some(remote_url);

        if push_after {
            match git::push_repo(path, Some("origin"), None) {
                Ok(message) => {
                    outcome.pushed = true;
                    outcome.push_message = Some(message);
                }
                Err(e) => {
                    outcome.push_message = Some(format!(
                        "Repository created and linked as `origin`, but the first push failed: {e}\nFix your GitHub credentials (SSH key for the ssh:// protocol, or a credential helper for https) and press Push below."
                    ));
                }
            }
        }
    }

    Ok(outcome)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_repo_names() {
        assert_eq!(validate_repo_name("hello-world_1.0").unwrap(), "hello-world_1.0");
        assert_eq!(validate_repo_name("  padded  ").unwrap(), "padded");
        assert!(validate_repo_name("").is_err());
        assert!(validate_repo_name("has space").is_err());
        assert!(validate_repo_name("slash/name").is_err());
        assert!(validate_repo_name("name.git").is_err());
        assert!(validate_repo_name("..").is_err());
        assert!(validate_repo_name(&"x".repeat(101)).is_err());
    }

    #[test]
    fn maps_api_errors_to_guidance() {
        let unauthorized = friendly_api_error(reqwest::StatusCode::UNAUTHORIZED, "Bad credentials");
        assert!(unauthorized.contains("401"));
        assert!(unauthorized.contains("Bad credentials"));
        let unprocessable = friendly_api_error(reqwest::StatusCode::UNPROCESSABLE_ENTITY, "name already exists");
        assert!(unprocessable.contains("422"));
        assert!(unprocessable.contains("already taken"));
        let other = friendly_api_error(reqwest::StatusCode::INTERNAL_SERVER_ERROR, "");
        assert!(other.contains("500"));
    }
}
