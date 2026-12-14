//! GitLab / Gitea online-repo creation (GitHub lives in `github.rs`).
//!
//! Tokens are stored per provider in the OS credential store (service
//! `gooeygit-forge`), validated against the instance's `/user` endpoint
//! before saving, and never returned to the frontend. Instance URLs are
//! per-call parameters (defaults: gitlab.com / gitea.com) so self-hosted
//! instances work without extra persisted config.

use std::path::Path;
use std::time::Duration;

use serde::Deserialize;
use serde_json::Value;

use crate::git;
use crate::github;
use crate::models::{CreatedRepo, GithubStatus};

type ForgeResult<T> = Result<T, String>;

const SERVICE: &str = "gooeygit-forge";

fn accounts(provider: &str) -> ForgeResult<(&'static str, &'static str)> {
    match provider.trim().to_ascii_lowercase().as_str() {
        "gitlab" => Ok(("gitlab-token", "gitlab-login")),
        "gitea" => Ok(("gitea-token", "gitea-login")),
        _ => Err(format!(
            "Unknown forge provider “{provider}” — expected gitlab or gitea (GitHub uses its own panel)."
        )),
    }
}

fn normalize_provider(provider: &str) -> ForgeResult<String> {
    let provider = provider.trim().to_ascii_lowercase();
    accounts(&provider)?;
    Ok(provider)
}

fn normalize_instance(provider: &str, instance_url: &str) -> String {
    let trimmed = instance_url.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        if provider == "gitlab" {
            "https://gitlab.com".to_string()
        } else {
            "https://gitea.com".to_string()
        }
    } else {
        trimmed.to_string()
    }
}

fn entry(account: &str) -> ForgeResult<keyring::Entry> {
    keyring::Entry::new(SERVICE, account).map_err(|e| {
        format!("The OS credential store is unavailable ({e}), so the token cannot be stored securely.")
    })
}

fn read_secret(account: &str) -> ForgeResult<Option<String>> {
    match entry(account)?.get_password() {
        Ok(v) if !v.trim().is_empty() => Ok(Some(v)),
        Ok(_) => Ok(None),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(format!("Could not read the stored credential: {e}")),
    }
}

pub fn forge_status(provider: &str) -> GithubStatus {
    let Ok((token_account, login_account)) = accounts(provider) else {
        return GithubStatus {
            connected: false,
            login: None,
        };
    };
    match read_secret(token_account) {
        Ok(Some(_)) => GithubStatus {
            connected: true,
            login: read_secret(login_account).ok().flatten(),
        },
        _ => GithubStatus {
            connected: false,
            login: None,
        },
    }
}

fn stored_token(provider: &str) -> ForgeResult<Option<String>> {
    let (token_account, _) = accounts(provider)?;
    read_secret(token_account)
}

fn require_token(provider: &str) -> ForgeResult<String> {
    stored_token(provider)?.ok_or_else(|| {
        format!(
            "Connect {} first: add its access token in the panel above.",
            if provider == "gitlab" { "GitLab" } else { "Gitea" }
        )
    })
}

pub fn delete_forge_token(provider: &str) -> ForgeResult<GithubStatus> {
    let provider = normalize_provider(provider)?;
    let (token_account, login_account) = accounts(&provider)?;
    for account in [token_account, login_account] {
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

fn client() -> ForgeResult<reqwest::Client> {
    reqwest::Client::builder()
        .user_agent("gooeygit")
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| format!("Could not create the HTTP client: {e}"))
}

/// Percent-encode one URL path segment (GitLab namespace paths with `/`
/// become a single `%2F`-joined segment for `/namespaces/:path`).
pub fn url_encode_segment(segment: &str) -> String {
    let mut out = String::new();
    for byte in segment.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

pub fn gitlab_namespace_url(instance: &str, namespace_path: &str) -> String {
    format!(
        "{}/api/v4/namespaces/{}",
        instance.trim_end_matches('/'),
        url_encode_segment(namespace_path.trim())
    )
}

pub fn gitea_create_url(instance: &str, owner: Option<&str>) -> ForgeResult<String> {
    let base = instance.trim_end_matches('/');
    match owner.map(str::trim).filter(|o| !o.is_empty()) {
        Some(owner) => {
            if owner.contains('/') || owner.chars().any(char::is_whitespace) {
                return Err(
                    "The owner must be a single organisation or username, like `acme`."
                        .to_string(),
                );
            }
            Ok(format!("{base}/api/v1/orgs/{owner}/repos"))
        }
        None => Ok(format!("{base}/api/v1/user/repos")),
    }
}

fn auth_header(provider: &str, token: &str) -> (&'static str, String) {
    // GitLab accepts PRIVATE-TOKEN (classic PATs); Gitea uses Authorization: token ...
    if provider == "gitlab" {
        ("PRIVATE-TOKEN", token.to_string())
    } else {
        ("Authorization", format!("token {token}"))
    }
}

async fn parse_forge_error(response: reqwest::Response) -> String {
    let status = response.status();
    let body = response.text().await.unwrap_or_default();
    let mut message = String::new();
    if let Ok(value) = serde_json::from_str::<serde_json::Value>(&body) {
        if let Some(m) = value.get("message") {
            message = match m {
                serde_json::Value::String(s) => s.clone(),
                serde_json::Value::Object(_) => m
                    .as_object()
                    .map(|obj| {
                        obj.iter()
                            .map(|(k, v)| format!("{k}: {v}"))
                            .collect::<Vec<_>>()
                            .join("; ")
                    })
                    .unwrap_or_default(),
                _ => String::new(),
            };
        }
    }
    github::friendly_api_error(status, &message)
}

#[derive(Debug, Deserialize)]
struct ForgeUser {
    #[serde(default)]
    username: Option<String>,
    #[serde(default)]
    login: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ForgeCreated {
    full_name: Option<String>,
    path_with_namespace: Option<String>,
    html_url: Option<String>,
    web_url: Option<String>,
    clone_url: Option<String>,
    http_url_to_repo: Option<String>,
    ssh_url: Option<String>,
    ssh_url_to_repo: Option<String>,
}

impl ForgeCreated {
    fn full_name(&self) -> String {
        self.full_name
            .clone()
            .or_else(|| self.path_with_namespace.clone())
            .unwrap_or_default()
    }
    fn html_url(&self) -> String {
        self.html_url
            .clone()
            .or_else(|| self.web_url.clone())
            .unwrap_or_default()
    }
    fn clone_url(&self) -> String {
        self.clone_url
            .clone()
            .or_else(|| self.http_url_to_repo.clone())
            .unwrap_or_default()
    }
    fn ssh_url(&self) -> String {
        self.ssh_url
            .clone()
            .or_else(|| self.ssh_url_to_repo.clone())
            .unwrap_or_default()
    }
}

async fn api_get_user(
    provider: &str,
    instance: &str,
    token: &str,
) -> ForgeResult<String> {
    let (header, value) = auth_header(provider, token);
    let url = if provider == "gitlab" {
        format!("{instance}/api/v4/user")
    } else {
        format!("{instance}/api/v1/user")
    };
    let response = client()?
        .get(url)
        .header(header, value)
        .header("Accept", "application/json")
        .send()
        .await
        .map_err(|e| {
            format!("Could not reach the {provider} instance at {instance} ({e}). Check the instance URL and your connection.")
        })?;
    if !response.status().is_success() {
        return Err(parse_forge_error(response).await);
    }
    let user: ForgeUser = response.json().await.map_err(|e| {
        format!("The instance replied, but its answer could not be understood: {e}")
    })?;
    user.username
        .or(user.login)
        .ok_or_else(|| "The instance replied without a username.".to_string())
}

/// Validate a GitLab/Gitea token against the instance and store it.
pub async fn set_forge_token(
    provider: &str,
    instance_url: &str,
    token: &str,
) -> ForgeResult<GithubStatus> {
    let provider = normalize_provider(provider)?;
    let token = token.trim();
    if token.is_empty() {
        return Err("Paste an access token first.".to_string());
    }
    if token.chars().any(char::is_whitespace) {
        return Err("That looks like more than one token — paste just the token itself.".to_string());
    }
    let instance = normalize_instance(&provider, instance_url);
    let login = api_get_user(&provider, &instance, token).await?;
    let (token_account, login_account) = accounts(&provider)?;
    entry(token_account)?
        .set_password(token)
        .map_err(|e| format!("Could not save the token to the OS credential store: {e}"))?;
    entry(login_account)?
        .set_password(&login)
        .map_err(|e| format!("Could not save the login to the OS credential store: {e}"))?;
    Ok(GithubStatus {
        connected: true,
        login: Some(login),
    })
}

/// Namespaces (GitLab) or organisations (Gitea) the token can create
/// projects under, for the owner picker.
pub async fn list_namespaces(provider: &str, instance_url: &str) -> ForgeResult<Vec<String>> {
    let provider = normalize_provider(provider)?;
    let token = require_token(&provider)?;
    let instance = normalize_instance(&provider, instance_url);
    let (header, value) = auth_header(&provider, &token);
    let url = if provider == "gitlab" {
        format!("{instance}/api/v4/namespaces?per_page=100")
    } else {
        format!("{instance}/api/v1/user/orgs")
    };
    let response = client()?
        .get(url)
        .header(header, value)
        .header("Accept", "application/json")
        .send()
        .await
        .map_err(|e| format!("Could not reach the {provider} instance at {instance} ({e})."))?;
    if !response.status().is_success() {
        return Err(parse_forge_error(response).await);
    }
    let items: Vec<serde_json::Value> = response
        .json()
        .await
        .map_err(|e| format!("The instance replied, but its answer could not be understood: {e}"))?;
    let mut names: Vec<String> = items
        .iter()
        .filter_map(|item| {
            item.get("full_path")
                .and_then(Value::as_str)
                .or_else(|| item.get("username").and_then(Value::as_str))
                .or_else(|| item.get("path").and_then(Value::as_str))
                .map(str::to_string)
        })
        .collect();
    names.sort();
    Ok(names)
}

async fn resolve_gitlab_namespace(
    instance: &str,
    token: &str,
    owner: &str,
) -> ForgeResult<i64> {
    let (header, value) = auth_header("gitlab", token);
    let response = client()?
        .get(gitlab_namespace_url(instance, owner))
        .header(header, value)
        .header("Accept", "application/json")
        .send()
        .await
        .map_err(|e| format!("Could not reach GitLab at {instance} ({e})."))?;
    if !response.status().is_success() {
        let message = format!(
            "Namespace “{owner}” was not found on this instance, or the token cannot access it."
        );
        let _ = response;
        return Err(message);
    }
    let body: serde_json::Value = response
        .json()
        .await
        .map_err(|e| format!("GitLab replied, but its answer could not be understood: {e}"))?;
    body.get("id")
        .and_then(Value::as_i64)
        .ok_or_else(|| format!("Namespace “{owner}” has no id in GitLab's reply."))
}

/// Create a repository on GitLab/Gitea and optionally link + push a local repo.
pub async fn create_forge_repo(
    provider: &str,
    instance_url: &str,
    local_path: Option<&Path>,
    name: &str,
    description: Option<&str>,
    private: bool,
    owner: Option<&str>,
    protocol: &str,
    push_after: bool,
) -> ForgeResult<CreatedRepo> {
    let provider = normalize_provider(provider)?;
    let token = require_token(&provider)?;
    let instance = normalize_instance(&provider, instance_url);
    let name = github::validate_repo_name(name)?;
    let protocol = protocol.trim().to_ascii_lowercase();
    if protocol != "https" && protocol != "ssh" {
        return Err(format!("Unknown protocol “{protocol}” — expected https or ssh."));
    }

    if let Some(path) = local_path {
        if !git::is_git_repo(path) {
            git::init_repo(path)?;
        }
        if let Some(existing) = git::list_remotes(path)?.into_iter().find(|r| r.name == "origin") {
            return Err(format!(
                "This folder already has an `origin` remote ({}) — remove it in Remotes below if you really want to repoint it.",
                existing.url
            ));
        }
    }

    let (header, value) = auth_header(&provider, &token);
    let created: ForgeCreated = if provider == "gitlab" {
        let mut body = serde_json::json!({
            "name": name,
            "description": description.unwrap_or(""),
            "visibility": if private { "private" } else { "public" },
        });
        if let Some(owner) = owner.map(str::trim).filter(|o| !o.is_empty()) {
            let namespace_id = resolve_gitlab_namespace(&instance, &token, owner).await?;
            body["namespace_id"] = serde_json::json!(namespace_id);
        }
        let response = client()?
            .post(format!("{instance}/api/v4/projects"))
            .header(header.clone(), value.clone())
            .header("Accept", "application/json")
            .json(&body)
            .send()
            .await
            .map_err(|e| format!("Could not reach GitLab at {instance} ({e})."))?;
        if !response.status().is_success() {
            return Err(parse_forge_error(response).await);
        }
        response
            .json()
            .await
            .map_err(|e| format!("GitLab created the project, but its answer could not be understood: {e}"))?
    } else {
        let url = gitea_create_url(&instance, owner)?;
        let body = serde_json::json!({
            "name": name,
            "description": description.unwrap_or(""),
            "private": private,
            "auto_init": false,
        });
        let response = client()?
            .post(url)
            .header(header.clone(), value.clone())
            .header("Accept", "application/json")
            .json(&body)
            .send()
            .await
            .map_err(|e| format!("Could not reach the Gitea instance at {instance} ({e})."))?;
        if !response.status().is_success() {
            return Err(parse_forge_error(response).await);
        }
        response
            .json()
            .await
            .map_err(|e| format!("Gitea created the repo, but its answer could not be understood: {e}"))?
    };
    let remote_url = if protocol == "ssh" {
        created.ssh_url()
    } else {
        created.clone_url()
    };
    let mut outcome = CreatedRepo {
        full_name: created.full_name(),
        html_url: created.html_url(),
        clone_url: created.clone_url(),
        ssh_url: created.ssh_url(),
        remote_name: None,
        remote_url: None,
        pushed: false,
        push_message: None,
    };

    if let Some(path) = local_path {
        git::add_remote(path, "origin", &remote_url).map_err(|e| {
            format!(
                "The {} repository {} was created, but linking it locally failed: {e}\nYou can add it manually with: git remote add origin {remote_url}",
                if provider == "gitlab" { "GitLab" } else { "Gitea" },
                outcome.full_name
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
                        "Repository created and linked as `origin`, but the first push failed: {e}\nFix your credentials for this host (SSH key for ssh, credential helper for https) and press Push below."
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
    fn builds_forge_urls() {
        assert_eq!(
            gitlab_namespace_url("https://gitlab.com/", "my-group/sub group"),
            "https://gitlab.com/api/v4/namespaces/my-group%2Fsub%20group"
        );
        assert_eq!(
            gitea_create_url("https://gitea.example.com", None).unwrap(),
            "https://gitea.example.com/api/v1/user/repos"
        );
        assert_eq!(
            gitea_create_url("https://gitea.example.com/", Some("acme")).unwrap(),
            "https://gitea.example.com/api/v1/orgs/acme/repos"
        );
        assert!(gitea_create_url("https://gitea.example.com", Some("a/b")).is_err());
        assert_eq!(url_encode_segment("a+b/c"), "a%2Bb%2Fc");
    }

    #[test]
    fn normalizes_instances_and_providers() {
        assert_eq!(normalize_instance("gitlab", ""), "https://gitlab.com");
        assert_eq!(normalize_instance("gitea", "https://codeberg.org/"), "https://codeberg.org");
        assert!(accounts("github").is_err());
        assert!(accounts("GitLab").is_ok());
    }
}
