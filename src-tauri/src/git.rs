//! Git operations.
//!
//! Skeleton implementation: every operation shells out to the `git`
//! executable already installed on the user's machine. The public
//! functions here are the stable boundary the Tauri commands (and, later,
//! tests or a switch to the `git2` crate) build on — the frontend never
//! talks to git directly.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::models::{
    BranchInfo, CommitInfo, MergeOutcome, MergePreview, OpOutcome, RebasePreview, Remote,
    RepoStatus, RepoSummary, StashEntry,
};

type GitResult<T> = Result<T, String>;

/// Full result of a git invocation, including on failure. Merge and stash
/// operations need this: a conflict is a non-zero exit with useful output,
/// not a hard error.
struct GitOutput {
    success: bool,
    stdout: String,
    stderr: String,
}

impl GitOutput {
    fn combined(&self) -> String {
        let detail = format!("{}{}", self.stderr, self.stdout);
        detail.trim().to_string()
    }
}

fn run_git_full(repo: Option<&Path>, args: &[&str]) -> GitResult<GitOutput> {
    let mut cmd = Command::new("git");
    cmd.args(args);
    // Never let git try to open an editor: this process has no terminal.
    // Every command that could open one is also passed --no-edit / -m.
    cmd.env("GIT_EDITOR", "true");
    cmd.env("GIT_SEQUENCE_EDITOR", "true");
    if let Some(repo) = repo {
        cmd.current_dir(repo);
    }

    let output = cmd.output().map_err(|e| {
        format!(
            "Failed to run `git {}`. Is Git installed and on PATH? ({e})",
            args.join(" ")
        )
    })?;

    Ok(GitOutput {
        success: output.status.success(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    })
}

/// Run `git <args>` optionally inside `repo` and return stdout on success.
fn run_git(repo: Option<&Path>, args: &[&str]) -> GitResult<String> {
    let output = run_git_full(repo, args)?;
    if output.success {
        Ok(output.stdout)
    } else {
        let detail = output.combined();
        let detail = if detail.is_empty() {
            "git exited with a non-zero status".to_string()
        } else {
            detail
        };
        Err(format!("`git {}` failed: {detail}", args.join(" ")))
    }
}

/// Version string reported by `git --version`, e.g. `git version 2.49.0`.
pub fn git_version() -> Option<String> {
    run_git(None, &["--version"])
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

fn current_branch(path: &Path) -> Option<String> {
    run_git(Some(path), &["rev-parse", "--abbrev-ref", "HEAD"])
        .ok()
        .map(|b| b.trim().to_string())
        .filter(|b| !b.is_empty() && b != "HEAD")
}

fn repo_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

fn summarize(path: &Path) -> RepoSummary {
    RepoSummary {
        path: path.display().to_string(),
        name: repo_name(path),
        branch: current_branch(path),
        is_git_repo: true,
    }
}

fn ensure_exists(path: &Path) -> GitResult<()> {
    if !path.exists() {
        return Err(format!("Path does not exist: {}", path.display()));
    }
    if !path.is_dir() {
        return Err(format!("Path is not a folder: {}", path.display()));
    }
    Ok(())
}

fn ensure_git_repo(path: &Path) -> GitResult<()> {
    ensure_exists(path)?;
    let inside = run_git(Some(path), &["rev-parse", "--is-inside-work-tree"])?;
    if inside.trim() != "true" {
        return Err(format!(
            "{} is not inside a Git repository. Use “Create repo here” to initialise one first.",
            path.display()
        ));
    }
    Ok(())
}

/// Create the folder if needed and run `git init` in it.
pub fn init_repo(path: &Path) -> GitResult<RepoSummary> {
    std::fs::create_dir_all(path)
        .map_err(|e| format!("Could not create folder {}: {e}", path.display()))?;
    run_git(Some(path), &["init"])?;
    Ok(summarize(path))
}

/// Validate that `path` is (inside) a Git repository and summarise it.
pub fn open_repo(path: &Path) -> GitResult<RepoSummary> {
    ensure_git_repo(path)?;
    Ok(summarize(path))
}

/// Porcelain v1 quotes unusual paths (`"a \"quoted\" name.txt"`). Undo the
/// simple quoting git applies so paths round-trip into `git add` etc.
fn clean_porcelain_path(raw: &str) -> String {
    let trimmed = raw.trim();
    // Renames/copies look like `old -> new`; callers work with the new name.
    let path = match trimmed.rsplit_once(" -> ") {
        Some((_, new)) => new,
        None => trimmed,
    };
    if path.len() >= 2 && path.starts_with('"') && path.ends_with('"') {
        path[1..path.len() - 1]
            .replace("\\\"", "\"")
            .replace("\\\\", "\\")
    } else {
        path.to_string()
    }
}

/// Porcelain XY codes that mean "both sides changed this file differently":
/// unmerged paths during a merge/rebase/cherry-pick.
fn is_conflict_code(x: char, y: char) -> bool {
    matches!(
        (x, y),
        ('D', 'D')
            | ('A', 'U')
            | ('U', 'D')
            | ('U', 'A')
            | ('D', 'U')
            | ('A', 'A')
            | ('U', 'U')
    )
}

/// Parse `git status --porcelain=v1 --branch` output into a [`RepoStatus`].
/// Kept pure (no process spawning) so it can be unit-tested.
pub fn parse_status(output: &str) -> RepoStatus {
    let mut status = RepoStatus::default();

    for line in output.lines() {
        if let Some(header) = line.strip_prefix("## ") {
            parse_branch_header(header, &mut status);
            continue;
        }
        if line.len() < 4 {
            continue;
        }
        let (xy, file) = line.split_at(2);
        let file = clean_porcelain_path(file);
        let mut chars = xy.chars();
        let x = chars.next().unwrap_or(' ');
        let y = chars.next().unwrap_or(' ');

        if x == '?' && y == '?' {
            status.untracked.push(file);
            continue;
        }
        if is_conflict_code(x, y) {
            status.conflicted.push(file);
            continue;
        }
        if x != ' ' {
            status.staged.push(file.clone());
        }
        if y != ' ' {
            status.unstaged.push(file);
        }
    }

    status.is_clean = status.staged.is_empty()
        && status.unstaged.is_empty()
        && status.untracked.is_empty()
        && status.conflicted.is_empty();
    status
}

/// Extract the source branch from a merge commit message first line, e.g.
/// `Merge branch 'feature' into main` -> `feature`. Pure, for testing.
pub fn parse_merging_from(merge_msg: &str) -> Option<String> {
    let first = merge_msg.lines().next()?;
    let rest = first.strip_prefix("Merge branch '")?;
    let name = rest.split('\'').next()?;
    if name.is_empty() {
        None
    } else {
        Some(name.to_string())
    }
}

fn parse_branch_header(header: &str, status: &mut RepoStatus) {
    // e.g. `main...origin/main [ahead 1, behind 2]` or `No commits yet on main`
    if let Some(branch) = header.strip_prefix("No commits yet on ") {
        status.branch = Some(branch.trim().to_string());
        return;
    }
    // Detached HEAD during rebase/cherry-pick: `## HEAD (no branch)`.
    if header == "HEAD" || header.starts_with("HEAD (") {
        status.branch = None;
        return;
    }
    let (branch_part, counts) = match header.split_once(" [") {
        Some((b, c)) => (b, Some(c.trim_end_matches(']'))),
        None => (header, None),
    };
    match branch_part.split_once("...") {
        Some((branch, upstream)) => {
            status.branch = Some(branch.to_string());
            status.upstream = Some(upstream.to_string());
        }
        None => status.branch = Some(branch_part.to_string()),
    }
    if let Some(counts) = counts {
        for part in counts.split(", ") {
            if let Some(n) = part.strip_prefix("ahead ") {
                status.ahead = n.trim().parse().unwrap_or(0);
            } else if let Some(n) = part.strip_prefix("behind ") {
                status.behind = n.trim().parse().unwrap_or(0);
            }
        }
    }
}

/// Absolute path of the repo's `.git` directory (a file for worktrees,
/// pointing at the real dir — resolved via git itself).
fn git_dir(path: &Path) -> GitResult<PathBuf> {
    let dir = run_git(Some(path), &["rev-parse", "--absolute-git-dir"])?;
    Ok(PathBuf::from(dir.trim()))
}

/// Detect an in-progress merge/rebase/cherry-pick/revert from `.git`
/// marker files, and stamp the results onto `status`.
fn detect_operation(path: &Path, status: &mut RepoStatus) {
    let Ok(dir) = git_dir(path) else { return };
    let has = |name: &str| dir.join(name).exists();

    if has("MERGE_HEAD") {
        status.merge_in_progress = true;
        status.operation = Some("merge".to_string());
        if let Ok(msg) = std::fs::read_to_string(dir.join("MERGE_MSG")) {
            status.merging_from = parse_merging_from(&msg);
        }
    } else if has("rebase-merge") || has("rebase-apply") {
        status.operation = Some("rebase".to_string());
    } else if has("CHERRY_PICK_HEAD") {
        status.operation = Some("cherry-pick".to_string());
    } else if has("REVERT_HEAD") {
        status.operation = Some("revert".to_string());
    }
}

/// Working-tree status for the repo containing `path`.
pub fn repo_status(path: &Path) -> GitResult<RepoStatus> {
    ensure_git_repo(path)?;
    let output = run_git(Some(path), &["status", "--porcelain=v1", "--branch"])?;
    let mut status = parse_status(&output);
    detect_operation(path, &mut status);
    if !status.conflicted.is_empty() {
        status.is_clean = false;
    }
    Ok(status)
}

/// Parse `git remote -v` output, keeping one (fetch) entry per remote name.
pub fn parse_remotes(output: &str) -> Vec<Remote> {
    let mut by_name: HashMap<String, String> = HashMap::new();
    for line in output.lines() {
        let mut parts = line.split_whitespace();
        if let (Some(name), Some(url)) = (parts.next(), parts.next()) {
            by_name.entry(name.to_string()).or_insert_with(|| url.to_string());
        }
    }
    let mut remotes: Vec<Remote> = by_name
        .into_iter()
        .map(|(name, url)| Remote { name, url })
        .collect();
    remotes.sort_by(|a, b| a.name.cmp(&b.name));
    remotes
}

/// Configured remotes for the repo containing `path` (empty if none yet).
pub fn list_remotes(path: &Path) -> GitResult<Vec<Remote>> {
    ensure_git_repo(path)?;
    let output = run_git(Some(path), &["remote", "-v"])?;
    Ok(parse_remotes(&output))
}

/// Push the current branch to `remote`, tracking it with `-u` so later
/// pushes need no arguments. Returns git's combined output for display.
///
/// Note: authentication is left to git itself (credential helper / SSH
/// agent) — wiring up providers such as GitHub comes in a later step.
pub fn push_repo(path: &Path, remote: Option<&str>, branch: Option<&str>) -> GitResult<String> {
    ensure_git_repo(path)?;
    let remote = remote.filter(|r| !r.trim().is_empty()).unwrap_or("origin");
    let branch = match branch {
        Some(b) if !b.trim().is_empty() => b.to_string(),
        _ => current_branch(path)
            .ok_or_else(|| "Could not determine the current branch to push.".to_string())?,
    };
    let output = run_git(Some(path), &["push", "-u", remote, &branch])?;
    let trimmed = output.trim();
    if trimmed.is_empty() {
        Ok(format!("Pushed {branch} to {remote}."))
    } else {
        Ok(trimmed.to_string())
    }
}

fn ensure_files<'a>(files: &'a [String], action: &str) -> GitResult<Vec<&'a str>> {
    if files.is_empty() || files.iter().all(|f| f.trim().is_empty()) {
        return Err(format!("No files selected to {action}."));
    }
    Ok(files.iter().map(|f| f.trim()).filter(|f| !f.is_empty()).collect())
}

/// `git add -- <files>` (untracked files become staged).
pub fn stage_files(path: &Path, files: &[String]) -> GitResult<String> {
    ensure_git_repo(path)?;
    let files = ensure_files(files, "stage")?;
    let mut args: Vec<&str> = vec!["add", "--"];
    args.extend(files.iter().copied());
    run_git(Some(path), &args)?;
    Ok(format!("Staged {} file(s).", files.len()))
}

/// `git restore --staged -- <files>` — move files out of the index.
pub fn unstage_files(path: &Path, files: &[String]) -> GitResult<String> {
    ensure_git_repo(path)?;
    let files = ensure_files(files, "unstage")?;
    let mut args: Vec<&str> = vec!["restore", "--staged", "--"];
    args.extend(files.iter().copied());
    run_git(Some(path), &args)?;
    Ok(format!("Unstaged {} file(s).", files.len()))
}

/// Throw away working-tree changes: tracked files via `git restore`,
/// untracked files via `git clean -f`. Destructive — the UI confirms first.
pub fn discard_changes(path: &Path, files: &[String]) -> GitResult<String> {
    ensure_git_repo(path)?;
    let files = ensure_files(files, "discard")?;
    let status = repo_status(path)?;
    let untracked: Vec<&str> = files
        .iter()
        .copied()
        .filter(|f| status.untracked.iter().any(|u| u == f))
        .collect();
    let tracked: Vec<&str> = files
        .iter()
        .copied()
        .filter(|f| !untracked.contains(f))
        .collect();
    if !tracked.is_empty() {
        let mut args: Vec<&str> = vec!["restore", "--"];
        args.extend(&tracked);
        run_git(Some(path), &args)?;
    }
    if !untracked.is_empty() {
        let mut args: Vec<&str> = vec!["clean", "-f", "--"];
        args.extend(&untracked);
        run_git(Some(path), &args)?;
    }
    Ok(format!("Discarded changes to {} file(s). This cannot be undone.", files.len()))
}

/// `git commit -m <message>` for whatever is currently staged.
pub fn create_commit(path: &Path, message: &str) -> GitResult<String> {
    ensure_git_repo(path)?;
    let message = message.trim();
    if message.is_empty() {
        return Err("Write a commit message first — one line describing what changed.".to_string());
    }
    let status = repo_status(path)?;
    if !status.conflicted.is_empty() {
        return Err(
            "Resolve the merge conflicts first, then complete the merge.".to_string(),
        );
    }
    if status.staged.is_empty() {
        return Err("Nothing is staged yet. Stage at least one file, then commit.".to_string());
    }
    let output = run_git(Some(path), &["commit", "-m", message])?;
    Ok(output.trim().to_string())
}

/// Unified diff for one file (unstaged by default, staged with `staged`).
/// Untracked files have no diff against HEAD, so they get an explanation.
pub fn get_diff(path: &Path, staged: bool, file: Option<&str>) -> GitResult<String> {
    ensure_git_repo(path)?;
    let file = file.map(str::trim).filter(|f| !f.is_empty());
    let mut args: Vec<&str> = vec!["diff"];
    if staged {
        args.push("--cached");
    }
    if let Some(file) = file {
        if !staged && repo_status(path)?.untracked.iter().any(|u| u == file) {
            return Ok(format!(
                "{file} is untracked, so git has nothing to diff it against yet.\nStage it first, then its diff will show here."
            ));
        }
        args.push("--");
        args.push(file);
    }
    let output = run_git(Some(path), &args)?;
    Ok(cap_diff_output(&output, "No changes to show."))
}

/// Trim trailing whitespace and cap diff size for display, cutting only on
/// a char boundary (slicing mid-codepoint would panic on unicode diffs).
fn cap_diff_output(output: &str, empty_message: &str) -> String {
    let trimmed = output.trim_end();
    if trimmed.is_empty() {
        return empty_message.to_string();
    }
    const MAX: usize = 200_000;
    if trimmed.len() <= MAX {
        return trimmed.to_string();
    }
    let mut end = MAX;
    while end > 0 && !trimmed.is_char_boundary(end) {
        end -= 1;
    }
    format!(
        "{}\n… (diff truncated — file too large to display in full)",
        &trimmed[..end]
    )
}

fn validate_hash(hash: &str) -> GitResult<String> {
    let hash = hash.trim();
    if hash.len() < 7 || hash.len() > 64 || !hash.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("Invalid commit hash.".to_string());
    }
    Ok(hash.to_string())
}

/// Unified diff introduced by one commit (`git show --patch`), for the
/// expandable History view. The hash is validated to hex digits only.
pub fn commit_diff(path: &Path, hash: &str) -> GitResult<String> {
    ensure_git_repo(path)?;
    let hash = validate_hash(hash)?;
    let output = run_git(Some(path), &["show", &hash, "--format=", "--patch"])?;
    Ok(cap_diff_output(
        &output,
        "This commit produced no diff (for example, an empty commit).",
    ))
}

/// Parse `git for-each-ref --format=...` branch output (tab separated).
/// `merged` holds local branch names contained in HEAD (`git branch --merged`).
pub fn parse_branches(output: &str, merged: &[String]) -> Vec<BranchInfo> {
    output
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|line| {
            let mut fields = line.split('\t');
            let mut next = |nth: usize| {
                fields
                    .nth(nth)
                    .unwrap_or_default()
                    .trim()
                    .to_string()
            };
            // split() iterator: fields in order name, HEAD, upstream, track, hash, subject
            let name = next(0);
            let head = next(0);
            let upstream = next(0);
            let tracking = next(0);
            let hash = next(0);
            let subject = next(0);
            let is_remote = name.contains('/');
            BranchInfo {
                merged_into_current: !is_remote
                    && head.trim() != "*"
                    && merged.iter().any(|m| m == &name),
                is_current: head.trim() == "*",
                is_remote,
                upstream: (!upstream.is_empty()).then_some(upstream),
                tracking: (!tracking.is_empty()).then_some(tracking),
                short_hash: (!hash.is_empty()).then_some(hash),
                last_commit_subject: (!subject.is_empty()).then_some(subject),
                name,
            }
        })
        .collect()
}

/// All local + remote-tracking branches, most recently committed first.
pub fn list_branches(path: &Path) -> GitResult<Vec<BranchInfo>> {
    ensure_git_repo(path)?;
    let format = "%(refname:short)%09%(HEAD)%09%(upstream:short)%09%(upstream:track)%09%(objectname:short)%09%(contents:subject)";
    let output = run_git(
        Some(path),
        &["for-each-ref", "refs/heads", "refs/remotes", "--sort=-committerdate", &format!("--format={format}")],
    )?;
    // Names of local branches already merged into HEAD (`* main` = current).
    // A freshly initialised repo has an unborn HEAD and no commits, and
    // `git branch --merged` fails there ("malformed object name HEAD");
    // nothing can be merged into HEAD yet, so treat the list as empty.
    let merged: Vec<String> = if ref_exists(path, "HEAD") {
        run_git(Some(path), &["branch", "--merged"])?
            .lines()
            .map(|l| l.trim().trim_start_matches("* ").trim().to_string())
            .filter(|l| !l.is_empty())
            .collect()
    } else {
        Vec::new()
    };
    Ok(parse_branches(&output, &merged))
}

fn validate_branch_name(path: &Path, name: &str) -> GitResult<String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Give the branch a name first.".to_string());
    }
    run_git(Some(path), &["check-ref-format", "--branch", name])
        .map_err(|_| format!("“{name}” is not a valid branch name."))?;
    Ok(name.to_string())
}

/// Create a branch; optionally switch to it straight away (`git switch -c`).
pub fn create_branch(path: &Path, name: &str, checkout: bool) -> GitResult<String> {
    ensure_git_repo(path)?;
    let name = validate_branch_name(path, name)?;
    if checkout {
        run_git(Some(path), &["switch", "-c", &name])?;
        Ok(format!("Created branch “{name}” and switched to it."))
    } else {
        run_git(Some(path), &["branch", &name])?;
        Ok(format!("Created branch “{name}”."))
    }
}

/// Switch to a local branch (`git switch`).
pub fn switch_branch(path: &Path, name: &str) -> GitResult<String> {
    ensure_git_repo(path)?;
    let name = name.trim();
    if name.is_empty() {
        return Err("Choose a branch to switch to.".to_string());
    }
    if current_branch(path).as_deref() == Some(name) {
        return Ok(format!("Already on “{name}”."));
    }
    run_git(Some(path), &["switch", name])?;
    Ok(format!("Switched to branch “{name}”."))
}

/// Delete a local branch. Refuses the current branch, and unmerged branches
/// unless `force` is set (`git branch -d` vs `-D`).
pub fn delete_branch(path: &Path, name: &str, force: bool) -> GitResult<String> {
    ensure_git_repo(path)?;
    let name = name.trim();
    if name.is_empty() {
        return Err("Choose a branch to delete.".to_string());
    }
    if current_branch(path).as_deref() == Some(name) {
        return Err(format!("You are on “{name}” — switch to another branch before deleting it."));
    }
    let flag = if force { "-D" } else { "-d" };
    run_git(Some(path), &["branch", flag, name])
        .map_err(|e| {
            if force {
                e
            } else {
                format!("{e}\nTip: this branch is not fully merged yet. Use “force delete” only if you are sure you want to discard its unique commits.")
            }
        })?;
    Ok(format!("Deleted branch “{name}”."))
}

/// Parse `git log --format=%H%x1f%h%x1f%an%x1f%aI%x1f%s%x1e` output.
pub fn parse_commits(output: &str) -> Vec<CommitInfo> {
    output
        .split('\u{1e}')
        .map(|record| record.trim_matches(['\n', '\r']))
        .filter(|record| !record.trim().is_empty())
        .filter_map(|record| {
            let fields: Vec<&str> = record.split('\u{1f}').collect();
            if fields.len() < 5 {
                return None;
            }
            Some(CommitInfo {
                hash: fields[0].trim().to_string(),
                short_hash: fields[1].trim().to_string(),
                author: fields[2].trim().to_string(),
                date: fields[3].trim().to_string(),
                subject: fields[4].trim().to_string(),
            })
        })
        .collect()
}

fn log_format_args(limit: u32, extra_refspecs: &[&str]) -> Vec<String> {
    let limit = limit.clamp(1, 200);
    let mut args: Vec<String> = vec![
        "log".to_string(),
        format!("-n{limit}"),
        "--format=%H%x1f%h%x1f%an%x1f%aI%x1f%s%x1e".to_string(),
    ];
    args.extend(extra_refspecs.iter().map(|s| s.to_string()));
    args
}

/// Recent commits (newest first). An unborn branch (no commits yet) is an
/// empty history, not an error.
pub fn list_commits(path: &Path, limit: Option<u32>) -> GitResult<Vec<CommitInfo>> {
    ensure_git_repo(path)?;
    if run_git_full(Some(path), &["rev-parse", "--verify", "-q", "HEAD"])?.stdout.trim().is_empty() {
        // Combined check: rev-parse -q prints nothing & fails when unborn.
        let probe = run_git_full(Some(path), &["rev-parse", "--verify", "-q", "HEAD"])?;
        if !probe.success {
            return Ok(Vec::new());
        }
    }
    let args = log_format_args(limit.unwrap_or(30), &[]);
    let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let output = run_git(Some(path), &arg_refs)?;
    Ok(parse_commits(&output))
}

fn ref_exists(path: &Path, reference: &str) -> bool {
    run_git_full(
        Some(path),
        &["rev-parse", "--verify", "-q", &format!("{reference}^{{commit}}")],
    )
    .map(|o| o.success)
    .unwrap_or(false)
}

fn is_ancestor(path: &Path, maybe_ancestor: &str, descendant: &str) -> bool {
    run_git_full(
        Some(path),
        &["merge-base", "--is-ancestor", maybe_ancestor, descendant],
    )
    .map(|o| o.success)
    .unwrap_or(false)
}

fn rev_list_count(path: &Path, range: &str) -> GitResult<u32> {
    let output = run_git(Some(path), &["rev-list", "--count", range])?;
    Ok(output.trim().parse().unwrap_or(0))
}

/// Dry-run a merge: what would come in, whether it fast-forwards, and what
/// (if anything) blocks it — without touching the working tree.
pub fn preview_merge(path: &Path, source: &str) -> GitResult<MergePreview> {
    ensure_git_repo(path)?;
    let source = source.trim();
    if source.is_empty() {
        return Err("Choose a branch to merge first.".to_string());
    }
    let target = current_branch(path)
        .ok_or_else(|| "You are not on a branch (detached HEAD?) — switch to a branch before merging.".to_string())?;
    if source == target {
        return Err(format!("“{source}” is the branch you are already on."));
    }
    if !ref_exists(path, source) {
        return Err(format!("Branch or ref “{source}” was not found in this repository."));
    }

    let status = repo_status(path)?;
    let already_up_to_date = is_ancestor(path, source, &target);
    let fast_forward_possible = !already_up_to_date && is_ancestor(path, &target, source);
    let commits_ahead = rev_list_count(path, &format!("{target}..{source}"))?;
    let commits_behind = rev_list_count(path, &format!("{source}..{target}"))?;

    // Commits the merge would bring in (source history not in target).
    let range = format!("{target}..{source}");
    let args = log_format_args(50, &[&range]);
    let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let commits = parse_commits(&run_git(Some(path), &arg_refs)?);

    let files_output = run_git(Some(path), &["diff", "--name-only", &format!("{target}...{source}")])?;
    let files_changed: Vec<String> = files_output
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect();

    let blocked_reason = if status.merge_in_progress {
        Some("A merge is already in progress. Finish or abort it before starting another.".to_string())
    } else if !status.is_clean {
        Some("You have uncommitted changes. Commit or stash them first so the merge cannot tangle with your work.".to_string())
    } else if already_up_to_date {
        Some(format!("“{source}” is already fully contained in “{target}” — nothing to merge."))
    } else {
        None
    };

    let predicted_conflicts = if already_up_to_date {
        Vec::new()
    } else {
        predict_conflicts(path, &target, source)
    };

    Ok(MergePreview {
        source: source.to_string(),
        target,
        commits_ahead,
        commits_behind,
        fast_forward_possible,
        already_up_to_date,
        commits,
        files_changed,
        working_tree_clean: status.is_clean,
        merge_in_progress: status.merge_in_progress,
        blocked_reason,
        predicted_conflicts,
    })
}

/// Parse `git merge-tree --write-tree --name-only` output:
/// tree OID line, then conflicted filenames, then a blank line, then
/// informational messages. Pure, for testing.
pub fn parse_merge_tree_conflicts(output: &str) -> Vec<String> {
    let mut lines = output.lines();
    if lines.next().is_none() {
        return Vec::new(); // no OID line -> no parseable conflicts
    }
    let mut conflicts: Vec<String> = Vec::new();
    for line in lines {
        let name = line.trim();
        if name.is_empty() {
            break;
        }
        if !conflicts.iter().any(|c| c == name) {
            conflicts.push(name.to_string());
        }
    }
    conflicts
}

/// Predict conflicted files via `git merge-tree` without touching the
/// working tree. Any failure (old git, bad ref) degrades to "unknown".
fn predict_conflicts(path: &Path, target: &str, source: &str) -> Vec<String> {
    match run_git_full(
        Some(path),
        &["merge-tree", "--write-tree", "--name-only", target, source],
    ) {
        Ok(output) => parse_merge_tree_conflicts(&output.stdout),
        Err(_) => Vec::new(),
    }
}

/// Merge `source` into the current branch.
/// `strategy`: `"merge"` (default), `"no-ff"`, `"ff-only"`, or `"squash"`.
/// Conflicts are reported as a successful outcome with `status: "conflicts"`
/// so the UI can walk the user through resolving them.
pub fn merge_branch(path: &Path, source: &str, strategy: Option<&str>) -> GitResult<MergeOutcome> {
    ensure_git_repo(path)?;
    let preview = preview_merge(path, source)?;
    if let Some(reason) = &preview.blocked_reason {
        if !preview.already_up_to_date {
            return Err(reason.clone());
        }
    }
    let source = preview.source.clone();
    let target = preview.target.clone();
    let strategy = strategy.unwrap_or("merge");

    let mut args: Vec<String> = vec!["merge".to_string()];
    match strategy {
        "ff-only" => args.push("--ff-only".to_string()),
        "no-ff" => {
            args.push("--no-ff".to_string());
            args.push("--no-edit".to_string());
        }
        "squash" => args.push("--squash".to_string()),
        _ => args.push("--no-edit".to_string()),
    }
    args.push(source.clone());
    let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = run_git_full(Some(path), &arg_refs)?;
    let message = result.combined();

    if result.success {
        let (status, message) = if message.contains("Already up to date") {
            ("already_up_to_date".to_string(), format!("“{source}” is already up to date in “{target}”."))
        } else if strategy == "squash" {
            (
                "squash".to_string(),
                format!(
                    "Squashed “{source}” into “{target}”: its changes are now staged. Write one commit message and commit them from the Changes panel."
                ),
            )
        } else if message.contains("Fast-forward") {
            (
                "fast_forward".to_string(),
                format!("Fast-forwarded “{target}” to “{source}” — no merge commit needed."),
            )
        } else {
            (
                "merged".to_string(),
                format!("Merged “{source}” into “{target}”."),
            )
        };
        return Ok(MergeOutcome {
            status,
            message,
            source,
            target,
            conflicted_files: Vec::new(),
        });
    }

    // Failure: if git left us mid-merge with conflicts, surface them as a
    // first-class outcome instead of an error banner.
    let status_after = repo_status(path)?;
    if status_after.merge_in_progress && !status_after.conflicted.is_empty() {
        return Ok(MergeOutcome {
            status: "conflicts".to_string(),
            message: format!(
                "Merged most of “{source}” into “{target}”, but {} file(s) conflict. Pick which version to keep for each file below, then complete the merge.",
                status_after.conflicted.len()
            ),
            source,
            target,
            conflicted_files: status_after.conflicted,
        });
    }
    Err(format!("Merge of “{source}” into “{target}” failed: {message}"))
}

/// Abandon an in-progress merge and restore the pre-merge state.
pub fn abort_merge(path: &Path) -> GitResult<String> {
    ensure_git_repo(path)?;
    if !repo_status(path)?.merge_in_progress {
        return Err("No merge is in progress.".to_string());
    }
    run_git(Some(path), &["merge", "--abort"])?;
    Ok("Merge aborted — your branch is back to how it was before the merge.".to_string())
}

/// Resolve one conflicted file by keeping one side wholesale, then staging
/// the result. `side` is `"ours"` (your current branch) or `"theirs"`
/// (the branch being merged in). Fine-grained editing stays in your editor.
pub fn resolve_conflict(path: &Path, file: &str, side: &str) -> GitResult<String> {
    ensure_git_repo(path)?;
    let file = file.trim();
    if file.is_empty() {
        return Err("No file selected to resolve.".to_string());
    }
    let (flag, label) = match side {
        "ours" => ("--ours", "your version (current branch)"),
        "theirs" => ("--theirs", "their version (branch being merged)"),
        _ => return Err(format!("Unknown side “{side}” — expected “ours” or “theirs”.")),
    };
    run_git(Some(path), &["checkout", flag, "--", file])?;
    run_git(Some(path), &["add", "--", file])?;
    Ok(format!("Kept {label} of {file} and staged it."))
}

/// Finish a merge once every conflict is resolved (`git commit --no-edit`,
/// reusing git's prepared merge message).
pub fn continue_merge(path: &Path) -> GitResult<String> {
    ensure_git_repo(path)?;
    let status = repo_status(path)?;
    if !status.merge_in_progress {
        return Err("No merge is in progress.".to_string());
    }
    if !status.conflicted.is_empty() {
        return Err(format!(
            "{} file(s) still have conflicts: {}. Resolve each one first.",
            status.conflicted.len(),
            status.conflicted.join(", ")
        ));
    }
    let output = run_git(Some(path), &["commit", "--no-edit"])?;
    Ok(output.trim().to_string())
}

/// Shared outcome mapping for revert/cherry-pick/rebase: success -> done,
/// stopped mid-operation with conflicts -> conflicts outcome, else error.
fn outcome_from_full(
    path: &Path,
    result: &GitOutput,
    verb: &str,
    expected_op: &str,
) -> GitResult<OpOutcome> {
    if result.success {
        let combined = result.combined();
        return Ok(OpOutcome {
            status: "done".to_string(),
            message: if combined.is_empty() {
                format!("{verb} completed.")
            } else {
                combined
            },
            conflicted_files: Vec::new(),
        });
    }
    let status = repo_status(path)?;
    if status.operation.as_deref() == Some(expected_op) {
        let files = status.conflicted.clone();
        let where_ = if files.is_empty() {
            String::new()
        } else {
            format!(" in {}", files.join(", "))
        };
        return Ok(OpOutcome {
            status: "conflicts".to_string(),
            message: format!(
                "{verb} stopped with conflicts{where_} — resolve them (Branches & Merge tab or the conflict editor), then continue or abort."
            ),
            conflicted_files: files,
        });
    }
    Err(format!("{verb} failed: {}", result.combined()))
}

/// `git revert --no-edit <hash>` — undo a commit with a new commit.
pub fn revert_commit(path: &Path, hash: &str) -> GitResult<OpOutcome> {
    ensure_git_repo(path)?;
    let hash = validate_hash(hash)?;
    let result = run_git_full(Some(path), &["revert", "--no-edit", &hash])?;
    outcome_from_full(path, &result, "Revert", "revert")
}

/// `git cherry-pick <hash>` — replay one commit onto the current branch.
pub fn cherry_pick_commit(path: &Path, hash: &str) -> GitResult<OpOutcome> {
    ensure_git_repo(path)?;
    let hash = validate_hash(hash)?;
    let result = run_git_full(Some(path), &["cherry-pick", &hash])?;
    outcome_from_full(path, &result, "Cherry-pick", "cherry-pick")
}

/// Abort whichever operation (merge/rebase/revert/cherry-pick) is in progress.
pub fn abort_operation(path: &Path) -> GitResult<String> {
    ensure_git_repo(path)?;
    let operation = repo_status(path)?
        .operation
        .ok_or_else(|| "No merge, rebase, revert, or cherry-pick is in progress.".to_string())?;
    match operation.as_str() {
        "merge" => abort_merge(path),
        "rebase" => abort_rebase(path),
        "revert" => {
            run_git(Some(path), &["revert", "--abort"])?;
            Ok("Revert aborted — the repository is back to how it was before the revert.".to_string())
        }
        "cherry-pick" => {
            run_git(Some(path), &["cherry-pick", "--abort"])?;
            Ok("Cherry-pick aborted — the repository is back to how it was before the cherry-pick.".to_string())
        }
        other => Err(format!("Don't know how to abort a {other} operation from GooeyGit yet.")),
    }
}

/// Continue whichever operation is in progress, once conflicts are resolved.
pub fn continue_operation(path: &Path) -> GitResult<String> {
    ensure_git_repo(path)?;
    let status = repo_status(path)?;
    let operation = status
        .operation
        .clone()
        .ok_or_else(|| "No merge, rebase, revert, or cherry-pick is in progress.".to_string())?;
    if !status.conflicted.is_empty() {
        return Err(format!(
            "{} file(s) still conflicted: {}. Resolve each one first.",
            status.conflicted.len(),
            status.conflicted.join(", ")
        ));
    }
    match operation.as_str() {
        "merge" => continue_merge(path),
        "rebase" => Ok(continue_rebase(path)?.message),
        "revert" => {
            let result = run_git_full(Some(path), &["revert", "--continue"])?;
            Ok(outcome_from_full(path, &result, "Revert", "revert")?.message)
        }
        "cherry-pick" => {
            let result = run_git_full(Some(path), &["cherry-pick", "--continue"])?;
            Ok(outcome_from_full(path, &result, "Cherry-pick", "cherry-pick")?.message)
        }
        other => Err(format!("Don't know how to continue a {other} operation from GooeyGit yet.")),
    }
}

/// Dry-run rebasing `source` onto `onto`: commits that would replay,
/// files touched, and conflicts predicted by merge-tree (simulating the
/// merge of `onto` into `source`, which is what a rebase replays).
pub fn preview_rebase(path: &Path, source: &str, onto: &str) -> GitResult<RebasePreview> {
    ensure_git_repo(path)?;
    let source = source.trim();
    let onto = onto.trim();
    if source.is_empty() || onto.is_empty() {
        return Err("Choose both the branch to rebase and the branch to rebase onto.".to_string());
    }
    if source == onto {
        return Err("Choose two different branches.".to_string());
    }
    if !ref_exists(path, source) {
        return Err(format!("Branch or ref “{source}” was not found in this repository."));
    }
    if !ref_exists(path, onto) {
        return Err(format!("Branch or ref “{onto}” was not found in this repository."));
    }
    let status = repo_status(path)?;
    let already_up_to_date = is_ancestor(path, onto, source);
    let commits_to_replay = rev_list_count(path, &format!("{onto}..{source}"))?;
    let range = format!("{onto}..{source}");
    let args = log_format_args(50, &[&range]);
    let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let commits = parse_commits(&run_git(Some(path), &arg_refs)?);
    let files_output = run_git(Some(path), &["diff", "--name-only", &format!("{onto}...{source}")])?;
    let files_changed: Vec<String> = files_output
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect();
    let predicted_conflicts = if already_up_to_date {
        Vec::new()
    } else {
        predict_conflicts(path, source, onto)
    };
    let blocked_reason = if status.operation.is_some() {
        Some("Another operation (merge/rebase/revert/cherry-pick) is already in progress. Finish or abort it first.".to_string())
    } else if !status.is_clean {
        Some("You have uncommitted changes. Commit or stash them first so the rebase cannot tangle with your work.".to_string())
    } else if already_up_to_date {
        Some(format!("“{onto}” is already part of “{source}” — nothing to replay."))
    } else {
        None
    };
    Ok(RebasePreview {
        source: source.to_string(),
        onto: onto.to_string(),
        commits_to_replay,
        already_up_to_date,
        commits,
        files_changed,
        predicted_conflicts,
        working_tree_clean: status.is_clean,
        blocked_reason,
    })
}

/// Rebase `source` onto `onto`. If `source` is not the current branch,
/// git switches to it for the rebase and leaves you there.
pub fn rebase_branch(path: &Path, source: &str, onto: &str) -> GitResult<OpOutcome> {
    ensure_git_repo(path)?;
    let preview = preview_rebase(path, source, onto)?;
    if !preview.working_tree_clean {
        return Err("You have uncommitted changes. Commit or stash them before rebasing.".to_string());
    }
    if repo_status(path)?.operation.is_some() {
        return Err("Another operation is already in progress. Finish or abort it first.".to_string());
    }
    if preview.already_up_to_date {
        return Ok(OpOutcome {
            status: "done".to_string(),
            message: format!("“{}” is already up to date with “{}” — nothing to replay.", preview.source, preview.onto),
            conflicted_files: Vec::new(),
        });
    }
    let result = if current_branch(path).as_deref() == Some(preview.source.as_str()) {
        run_git_full(Some(path), &["rebase", &preview.onto])?
    } else {
        run_git_full(Some(path), &["rebase", &preview.onto, &preview.source])?
    };
    outcome_from_full(path, &result, "Rebase", "rebase")
}

/// Abandon an in-progress rebase, restoring the branch being rebased.
pub fn abort_rebase(path: &Path) -> GitResult<String> {
    ensure_git_repo(path)?;
    if repo_status(path)?.operation.as_deref() != Some("rebase") {
        return Err("No rebase is in progress.".to_string());
    }
    run_git(Some(path), &["rebase", "--abort"])?;
    match current_branch(path) {
        Some(branch) => Ok(format!("Rebase aborted — you are back on “{branch}” exactly as it was.")),
        None => Ok("Rebase aborted — repository restored.".to_string()),
    }
}

/// Continue a rebase after conflicts are resolved and staged. May stop
/// again at the next conflicting commit (reported as another conflict).
pub fn continue_rebase(path: &Path) -> GitResult<OpOutcome> {
    ensure_git_repo(path)?;
    let status = repo_status(path)?;
    if status.operation.as_deref() != Some("rebase") {
        return Err("No rebase is in progress.".to_string());
    }
    if !status.conflicted.is_empty() {
        return Err(format!(
            "{} file(s) still conflicted: {}. Resolve each one first.",
            status.conflicted.len(),
            status.conflicted.join(", ")
        ));
    }
    let result = run_git_full(Some(path), &["rebase", "--continue"])?;
    outcome_from_full(path, &result, "Rebase", "rebase")
}

/// `git fetch --all --prune` — update remote-tracking branches, touch nothing else.
pub fn fetch_repo(path: &Path) -> GitResult<String> {
    ensure_git_repo(path)?;
    let output = run_git_full(Some(path), &["fetch", "--all", "--prune"])?;
    if output.success {
        let msg = output.combined();
        Ok(if msg.is_empty() {
            "Fetched — everything is already up to date.".to_string()
        } else {
            msg
        })
    } else {
        Err(format!("Fetch failed: {}", output.combined()))
    }
}

/// `git pull --ff-only` — fast-forward to the upstream branch. Refuses to
/// invent a merge commit when branches have diverged; use the merge panel.
pub fn pull_repo(path: &Path) -> GitResult<String> {
    ensure_git_repo(path)?;
    let output = run_git_full(Some(path), &["pull", "--ff-only"])?;
    if output.success {
        let msg = output.combined();
        Ok(if msg.is_empty() {
            "Pulled — already up to date.".to_string()
        } else {
            msg
        })
    } else {
        Err(format!(
            "Pull failed: {}\nTip: if your branch and its upstream have diverged, fetch first, then use the Branches & merge panel to merge the remote branch in.",
            output.combined()
        ))
    }
}

/// `git remote add <name> <url>`.
pub fn add_remote(path: &Path, name: &str, url: &str) -> GitResult<String> {
    ensure_git_repo(path)?;
    let name = name.trim();
    let url = url.trim();
    if name.is_empty() || name.contains(char::is_whitespace) {
        return Err("Give the remote a short name with no spaces, e.g. `origin`.".to_string());
    }
    if url.is_empty() {
        return Err("Paste the remote URL, e.g. https://github.com/you/repo.git".to_string());
    }
    run_git(Some(path), &["remote", "add", name, url])?;
    Ok(format!("Added remote “{name}” → {url}"))
}

/// Parse `git stash list` lines (`stash@{0}: On main: wip ...`).
pub fn parse_stash_list(output: &str) -> Vec<StashEntry> {
    output
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|line| match line.split_once(':') {
            Some((label, message)) => StashEntry {
                label: label.trim().to_string(),
                message: message.trim().to_string(),
            },
            None => StashEntry {
                label: line.trim().to_string(),
                message: String::new(),
            },
        })
        .collect()
}

/// Current stash entries, newest first.
pub fn list_stash(path: &Path) -> GitResult<Vec<StashEntry>> {
    ensure_git_repo(path)?;
    let output = run_git(Some(path), &["stash", "list"])?;
    Ok(parse_stash_list(&output))
}

/// Shelve tracked working-tree changes (`git stash push`), optionally named.
pub fn stash_push(path: &Path, message: Option<&str>) -> GitResult<String> {
    ensure_git_repo(path)?;
    let mut args: Vec<String> = vec!["stash".to_string(), "push".to_string()];
    if let Some(message) = message.map(str::trim).filter(|m| !m.is_empty()) {
        args.push("-m".to_string());
        args.push(message.to_string());
    }
    let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
    run_git(Some(path), &arg_refs)?;
    Ok("Changes stashed — your working tree is clean. Pop the stash when you want them back.".to_string())
}

/// Re-apply and drop a stash entry (`git stash pop`, latest by default).
/// If applying it conflicts, git keeps the entry and we surface its output.
pub fn stash_pop(path: &Path, label: Option<&str>) -> GitResult<String> {
    ensure_git_repo(path)?;
    let mut args: Vec<String> = vec!["stash".to_string(), "pop".to_string()];
    if let Some(label) = label.map(str::trim).filter(|l| !l.is_empty()) {
        args.push(label.to_string());
    }
    let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = run_git_full(Some(path), &arg_refs)?;
    if result.success {
        Ok("Stash applied and removed from the stash list.".to_string())
    } else {
        Err(format!(
            "Could not apply the stash cleanly: {}\nYour stash entry is still kept — resolve the conflicts, or drop it from the terminal with `git stash drop`.",
            result.combined()
        ))
    }
}

/// True when `path` is inside a git working tree.
pub fn is_git_repo(path: &Path) -> bool {
    ensure_git_repo(path).is_ok()
}

/// `git remote remove <name>`.
pub fn remove_remote(path: &Path, name: &str) -> GitResult<String> {
    ensure_git_repo(path)?;
    let name = name.trim();
    if name.is_empty() {
        return Err("Choose a remote to remove.".to_string());
    }
    if !list_remotes(path)?.iter().any(|r| r.name == name) {
        return Err(format!("There is no remote named “{name}” in this repo."));
    }
    run_git(Some(path), &["remote", "remove", name])?;
    Ok(format!("Removed remote “{name}”."))
}

fn stage_content(path: &Path, stage: u8, file: &str) -> (String, bool) {
    let spec = format!(":{stage}:{file}");
    match run_git_full(Some(path), &["show", &spec]) {
        Ok(output) if output.success => (output.stdout, true),
        _ => (String::new(), false),
    }
}

/// True when any line starts with a conflict marker. Pure, for testing.
pub fn contains_conflict_markers(content: &str) -> bool {
    content
        .lines()
        .any(|l| l.starts_with("<<<<<<<") || l.starts_with(">>>>>>>"))
}

/// All versions of a conflicted file for the merge editor: the working-tree
/// content git produced (with markers, including already-auto-merged
/// hunks) and the base/ours/theirs versions from the index stages
/// (`:1:`/`:2:`/`:3:`). A stage is missing for add/add and
/// modify/delete conflicts.
pub fn get_conflict(path: &Path, file: &str) -> GitResult<crate::models::ConflictFile> {
    ensure_git_repo(path)?;
    let file = file.trim();
    if file.is_empty() {
        return Err("No conflicted file selected.".to_string());
    }
    let status = repo_status(path)?;
    if !status.conflicted.iter().any(|f| f == file) {
        return Err(format!(
            "“{file}” is not currently conflicted{} — nothing to edit (it may already be resolved).",
            if status.conflicted.is_empty() {
                String::new()
            } else {
                format!(" (conflicted now: {})", status.conflicted.join(", "))
            }
        ));
    }
    let working_path = path.join(file);
    let working = std::fs::read_to_string(&working_path).map_err(|e| {
        format!(
            "Could not read {file} as text ({e}). If it is a binary file, resolve it with the Keep mine / Keep theirs buttons instead."
        )
    })?;
    if working.contains('\0') {
        return Err(
            "This file looks binary, so the text editor can't help — use Keep mine / Keep theirs."
                .to_string(),
        );
    }
    let (base, base_available) = stage_content(path, 1, file);
    let (ours, ours_available) = stage_content(path, 2, file);
    let (theirs, theirs_available) = stage_content(path, 3, file);
    Ok(crate::models::ConflictFile {
        path: file.to_string(),
        working,
        ours,
        theirs,
        base,
        ours_available,
        theirs_available,
        base_available,
    })
}

/// Save the user's merged result for a conflicted file: write it to disk
/// and stage it. Refuses content that still contains conflict markers, so
/// `<<<<<<<` can never be committed by accident.
pub fn resolve_conflict_content(path: &Path, file: &str, content: &str) -> GitResult<String> {
    ensure_git_repo(path)?;
    let file = file.trim();
    if file.is_empty() {
        return Err("No conflicted file selected.".to_string());
    }
    if contains_conflict_markers(content) {
        return Err(
            "Your edited result still contains conflict markers (<<<<<<< / >>>>>>>). \
             Pick a version for every conflicted section — or edit those marker lines out \
             yourself — then save again."
                .to_string(),
        );
    }
    if content.contains('\0') {
        return Err("That content looks binary; the merge editor only handles text.".to_string());
    }
    let destination = path.join(file);
    if let Some(parent) = destination.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Could not create folders for {file}: {e}"))?;
    }
    std::fs::write(&destination, content)
        .map_err(|e| format!("Could not write {file}: {e}"))?;
    run_git(Some(path), &["add", "--", file])?;
    Ok(format!(
        "Saved your merged version of {file} and staged it."
    ))
}

/// Convenience for commands: turn a user-typed string into a `PathBuf`.
pub fn to_path(raw: &str) -> PathBuf {
    PathBuf::from(raw.trim())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_clean_repo_with_upstream() {
        let s = parse_status("## main...origin/main\n");
        assert_eq!(s.branch.as_deref(), Some("main"));
        assert_eq!(s.upstream.as_deref(), Some("origin/main"));
        assert_eq!(s.ahead, 0);
        assert_eq!(s.behind, 0);
        assert!(s.is_clean);
    }

    #[test]
    fn parses_ahead_behind_and_changes() {
        let s = parse_status(
            "## main...origin/main [ahead 2, behind 1]\nM  staged.txt\n M unstaged.txt\nMM both.txt\n?? new.txt\n",
        );
        assert_eq!(s.ahead, 2);
        assert_eq!(s.behind, 1);
        assert_eq!(s.staged, vec!["staged.txt", "both.txt"]);
        assert_eq!(s.unstaged, vec!["unstaged.txt", "both.txt"]);
        assert_eq!(s.untracked, vec!["new.txt"]);
        assert!(!s.is_clean);
    }

    #[test]
    fn parses_unborn_branch() {
        let s = parse_status("## No commits yet on main\n?? a.txt\n");
        assert_eq!(s.branch.as_deref(), Some("main"));
        assert_eq!(s.untracked, vec!["a.txt"]);
        // Detached HEAD (mid-rebase/cherry-pick) has no branch.
        let detached = parse_status("## HEAD (no branch)\nUU x.txt\n");
        assert_eq!(detached.branch, None);
        assert_eq!(detached.conflicted, vec!["x.txt"]);
    }

    #[test]
    fn parses_remotes_once_per_name() {
        let remotes = parse_remotes(
            "origin\thttps://example.com/repo.git (fetch)\norigin\thttps://example.com/repo.git (push)\nupstream\tgit@example.com:other.git (fetch)\n",
        );
        assert_eq!(remotes.len(), 2);
        assert_eq!(remotes[0].name, "origin");
        assert_eq!(remotes[0].url, "https://example.com/repo.git");
        assert_eq!(remotes[1].name, "upstream");
    }

    #[test]
    fn parses_conflicts_and_renames() {
        let s = parse_status("## main\nUU conflicted.txt\nAA both-added.txt\nR  old.txt -> new.txt\n");
        assert_eq!(s.conflicted, vec!["conflicted.txt", "both-added.txt"]);
        assert_eq!(s.staged, vec!["new.txt"]);
        assert!(!s.is_clean);
    }

    #[test]
    fn detects_conflict_markers() {
        assert!(contains_conflict_markers("a\n<<<<<<< HEAD\nx\n"));
        assert!(contains_conflict_markers("x\n>>>>>>> feature\n"));
        assert!(!contains_conflict_markers("plain\ncontent\n"));
        // Markers mid-line are ordinary text, not conflict markers.
        assert!(!contains_conflict_markers("const s = \"<<<<<<<\";\n"));
    }

    #[test]
    fn parses_merge_tree_conflicts() {
        let conflicted = "315e2aaf0b2e59419ea63daed7d7076070fa6050\nf.txt\nsrc/b.txt\n\nAuto-merging f.txt\nCONFLICT (content): Merge conflict in f.txt\n";
        assert_eq!(
            parse_merge_tree_conflicts(conflicted),
            vec!["f.txt", "src/b.txt"]
        );
        // Clean merge: only the OID line.
        assert!(parse_merge_tree_conflicts("d9963c3d7e543c48b44f4aefa607f5a3c604cd43\n").is_empty());
        assert!(parse_merge_tree_conflicts("").is_empty());
    }

    #[test]
    fn parses_merging_from_message() {
        assert_eq!(
            parse_merging_from("Merge branch 'feature-x' into main\n"),
            Some("feature-x".to_string())
        );
        assert_eq!(parse_merging_from("Merge remote-tracking branch\n"), None);
    }

    #[test]
    fn parses_branches_with_merged_flags() {
        let output = "feature\t\t\t\t\tb8d1c5c\tfeature change\nmain\t*\torigin/main\t[ahead 1]\tc3fa08a\tmain change\norigin/main\t\t\t\tc3fa08a\tmain change\n";
        let merged = vec!["feature".to_string(), "main".to_string()];
        let branches = parse_branches(output, &merged);
        assert_eq!(branches.len(), 3);
        assert!(branches[0].merged_into_current && !branches[0].is_remote);
        assert!(branches[1].is_current && !branches[1].merged_into_current);
        assert_eq!(branches[1].upstream.as_deref(), Some("origin/main"));
        assert_eq!(branches[1].tracking.as_deref(), Some("[ahead 1]"));
        assert!(branches[2].is_remote && !branches[2].merged_into_current);
    }

    #[test]
    fn parses_commits_and_stash() {
        let output = "abc123\x1fab1\x1fAda\x1f2026-01-02T03:04:05+00:00\x1fhello world\x1e\ndef456\x1fde4\x1fBo\x1f2026-01-01T00:00:00+00:00\x1fsecond\x1e";
        let commits = parse_commits(output);
        assert_eq!(commits.len(), 2);
        assert_eq!(commits[0].subject, "hello world");
        assert_eq!(commits[1].short_hash, "de4");

        let stash = parse_stash_list("stash@{0}: On main: wip: stuff\nstash@{1}: WIP on dev: abc\n");
        assert_eq!(stash[0].label, "stash@{0}");
        assert_eq!(stash[0].message, "On main: wip: stuff");
        assert_eq!(stash.len(), 2);
    }

    // ---- integration tests against real temp repos ----

    fn temp_repo(name: &str) -> PathBuf {
        let unique = format!(
            "gooeygit-test-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let dir = std::env::temp_dir().join(unique);
        std::fs::create_dir_all(&dir).unwrap();
        run_git(Some(&dir), &["init", "-q", "-b", "main"]).unwrap();
        run_git(Some(&dir), &["config", "user.email", "test@example.com"]).unwrap();
        run_git(Some(&dir), &["config", "user.name", "Test"]).unwrap();
        run_git(Some(&dir), &["config", "commit.gpgsign", "false"]).unwrap();
        dir
    }

    fn write(repo: &Path, name: &str, content: &str) {
        std::fs::write(repo.join(name), content).unwrap();
    }

    fn commit_all(repo: &Path, message: &str) {
        run_git(Some(repo), &["add", "-A"]).unwrap();
        run_git(Some(repo), &["commit", "-qm", message]).unwrap();
    }

    #[test]
    fn integration_commit_flow() {
        let repo = temp_repo("commit");
        write(&repo, "a.txt", "hello\n");
        let status = repo_status(&repo).unwrap();
        assert_eq!(status.untracked, vec!["a.txt"]);

        stage_files(&repo, &["a.txt".to_string()]).unwrap();
        let diff = get_diff(&repo, true, Some("a.txt")).unwrap();
        assert!(diff.contains("+hello"), "staged diff was: {diff}");
        let now = repo_status(&repo).unwrap();
        assert_eq!(now.staged, vec!["a.txt"]);

        create_commit(&repo, "first commit").unwrap();
        assert!(repo_status(&repo).unwrap().is_clean);
        let history = list_commits(&repo, Some(10)).unwrap();
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].subject, "first commit");
        let shown = commit_diff(&repo, &history[0].hash).unwrap();
        assert!(shown.contains("+hello"), "commit diff was: {shown}");
        assert!(commit_diff(&repo, "not-a-hash!!").is_err());
        let _ = std::fs::remove_dir_all(&repo);
    }

    #[test]
    fn integration_fresh_repo_refreshes_before_first_commit() {
        let repo = temp_repo("unborn");
        // Everything the UI loads right after `git init` must succeed — an
        // unborn HEAD is an empty repo, not an error.
        let status = repo_status(&repo).unwrap();
        assert_eq!(status.branch.as_deref(), Some("main"));
        assert!(list_remotes(&repo).unwrap().is_empty());
        assert!(list_branches(&repo).unwrap().is_empty());
        assert!(list_commits(&repo, Some(30)).unwrap().is_empty());
        assert!(list_stash(&repo).unwrap().is_empty());

        // The first commit makes the current branch show up.
        write(&repo, "first.txt", "hello\n");
        stage_files(&repo, &["first.txt".to_string()]).unwrap();
        create_commit(&repo, "first commit").unwrap();
        let branches = list_branches(&repo).unwrap();
        assert_eq!(branches.len(), 1);
        assert_eq!(branches[0].name, "main");
        assert!(branches[0].is_current);
        assert_eq!(branches[0].short_hash.as_deref().map(str::len), Some(7));
        let _ = std::fs::remove_dir_all(&repo);
    }

    #[test]
    fn integration_fast_forward_and_squash_merge() {
        let repo = temp_repo("ff");
        write(&repo, "base.txt", "base\n");
        commit_all(&repo, "base");

        create_branch(&repo, "feature", true).unwrap();
        write(&repo, "feat.txt", "feature work\n");
        commit_all(&repo, "feature work");
        switch_branch(&repo, "main").unwrap();

        let preview = preview_merge(&repo, "feature").unwrap();
        assert!(preview.fast_forward_possible);
        assert_eq!(preview.commits_ahead, 1);
        assert_eq!(preview.commits_behind, 0);
        assert_eq!(preview.files_changed, vec!["feat.txt"]);
        assert!(preview.blocked_reason.is_none());
        assert!(preview.predicted_conflicts.is_empty());

        let outcome = merge_branch(&repo, "feature", Some("merge")).unwrap();
        assert_eq!(outcome.status, "fast_forward");
        assert!(repo.join("feat.txt").exists());

        let branches = list_branches(&repo).unwrap();
        let feature = branches.iter().find(|b| b.name == "feature").unwrap();
        assert!(feature.merged_into_current);
        delete_branch(&repo, "feature", false).unwrap();

        // Squash: changes land staged, not committed.
        create_branch(&repo, "topic", true).unwrap();
        write(&repo, "topic.txt", "topic work\n");
        commit_all(&repo, "topic work");
        switch_branch(&repo, "main").unwrap();
        let outcome = merge_branch(&repo, "topic", Some("squash")).unwrap();
        assert_eq!(outcome.status, "squash");
        let status = repo_status(&repo).unwrap();
        assert_eq!(status.staged, vec!["topic.txt"]);
        create_commit(&repo, "topic (squashed)").unwrap();
        assert!(repo_status(&repo).unwrap().is_clean);
        let _ = std::fs::remove_dir_all(&repo);
    }

    #[test]
    fn integration_merge_conflict_resolve_and_complete() {
        let repo = temp_repo("conflict");
        write(&repo, "f.txt", "base\n");
        commit_all(&repo, "base");

        create_branch(&repo, "feature", true).unwrap();
        write(&repo, "f.txt", "feature version\n");
        commit_all(&repo, "feature change");

        switch_branch(&repo, "main").unwrap();
        write(&repo, "f.txt", "main version\n");
        commit_all(&repo, "main change");

        let preview = preview_merge(&repo, "feature").unwrap();
        assert!(!preview.fast_forward_possible);
        assert_eq!(preview.commits_ahead, 1);
        assert_eq!(preview.commits_behind, 1);
        assert_eq!(preview.predicted_conflicts, vec!["f.txt"]);

        let outcome = merge_branch(&repo, "feature", Some("merge")).unwrap();
        assert_eq!(outcome.status, "conflicts");
        assert_eq!(outcome.conflicted_files, vec!["f.txt"]);

        let mid = repo_status(&repo).unwrap();
        assert!(mid.merge_in_progress);
        assert_eq!(mid.operation.as_deref(), Some("merge"));
        assert_eq!(mid.merging_from.as_deref(), Some("feature"));
        assert_eq!(mid.conflicted, vec!["f.txt"]);

        // Completing too early is refused with guidance.
        assert!(continue_merge(&repo).is_err());

        resolve_conflict(&repo, "f.txt", "ours").unwrap();
        assert_eq!(
            std::fs::read_to_string(repo.join("f.txt")).unwrap().replace("\r\n", "\n"),
            "main version\n"
        );
        assert!(repo_status(&repo).unwrap().conflicted.is_empty());

        continue_merge(&repo).unwrap();
        let after = repo_status(&repo).unwrap();
        assert!(after.is_clean && !after.merge_in_progress);
        let history = list_commits(&repo, Some(10)).unwrap();
        assert!(history[0].subject.starts_with("Merge branch 'feature'"));
        let _ = std::fs::remove_dir_all(&repo);
    }

    #[test]
    fn integration_merge_abort_and_theirs_resolution() {
        let repo = temp_repo("abort");
        write(&repo, "f.txt", "base\n");
        commit_all(&repo, "base");
        create_branch(&repo, "feature", true).unwrap();
        write(&repo, "f.txt", "feature version\n");
        commit_all(&repo, "feature change");
        switch_branch(&repo, "main").unwrap();
        write(&repo, "f.txt", "main version\n");
        commit_all(&repo, "main change");

        let outcome = merge_branch(&repo, "feature", Some("merge")).unwrap();
        assert_eq!(outcome.status, "conflicts");
        resolve_conflict(&repo, "f.txt", "theirs").unwrap();
        assert_eq!(
            std::fs::read_to_string(repo.join("f.txt")).unwrap().replace("\r\n", "\n"),
            "feature version\n"
        );
        abort_merge(&repo).unwrap();
        let after = repo_status(&repo).unwrap();
        assert!(after.is_clean && !after.merge_in_progress);
        assert_eq!(
            std::fs::read_to_string(repo.join("f.txt")).unwrap().replace("\r\n", "\n"),
            "main version\n"
        );
        let _ = std::fs::remove_dir_all(&repo);
    }

    #[test]
    fn integration_stash_push_pop_and_unstage() {
        let repo = temp_repo("stash");
        write(&repo, "f.txt", "original\n");
        commit_all(&repo, "base");

        write(&repo, "f.txt", "work in progress\n");

        // Merging with a dirty tree is blocked with a plain-English reason.
        create_branch(&repo, "other", false).unwrap();
        let preview = preview_merge(&repo, "other").unwrap();
        assert!(preview
            .blocked_reason
            .as_deref()
            .unwrap_or_default()
            .contains("uncommitted changes"));

        stash_push(&repo, Some("wip")).unwrap();
        assert!(repo_status(&repo).unwrap().is_clean);
        let entries = list_stash(&repo).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].label, "stash@{0}");
        assert!(entries[0].message.contains("wip"));

        stash_pop(&repo, None).unwrap();
        assert_eq!(
            std::fs::read_to_string(repo.join("f.txt")).unwrap().replace("\r\n", "\n"),
            "work in progress\n"
        );
        assert!(list_stash(&repo).unwrap().is_empty());

        stage_files(&repo, &["f.txt".to_string()]).unwrap();
        unstage_files(&repo, &["f.txt".to_string()]).unwrap();
        let status = repo_status(&repo).unwrap();
        assert!(status.staged.is_empty() && status.unstaged == vec!["f.txt"]);

        // Discard throws the modification away entirely.
        discard_changes(&repo, &["f.txt".to_string()]).unwrap();
        assert_eq!(
            std::fs::read_to_string(repo.join("f.txt")).unwrap().replace("\r\n", "\n"),
            "original\n"
        );
        assert!(repo_status(&repo).unwrap().is_clean);
        let _ = std::fs::remove_dir_all(&repo);
    }

    #[test]
    fn integration_remote_add_fetch_pull_against_local_bare() {
        let suffix = format!(
            "{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let bare = std::env::temp_dir().join(format!("gooeygit-test-bare-{suffix}"));
        run_git(
            None,
            &["init", "--bare", "-q", "-b", "main", bare.to_str().unwrap()],
        )
        .unwrap();

        let repo = temp_repo("remote");
        write(&repo, "f.txt", "v1\n");
        commit_all(&repo, "v1");
        add_remote(&repo, "origin", bare.to_str().unwrap()).unwrap();
        push_repo(&repo, Some("origin"), Some("main")).unwrap();

        // A second clone advances origin/main.
        let clone_dir = std::env::temp_dir().join(format!("gooeygit-test-clone-{suffix}"));
        run_git(
            None,
            &["clone", "-q", bare.to_str().unwrap(), clone_dir.to_str().unwrap()],
        )
        .unwrap();
        run_git(Some(&clone_dir), &["config", "user.email", "t2@example.com"]).unwrap();
        run_git(Some(&clone_dir), &["config", "user.name", "Two"]).unwrap();
        run_git(Some(&clone_dir), &["config", "commit.gpgsign", "false"]).unwrap();
        write(&clone_dir, "from-clone.txt", "hello from clone\n");
        commit_all(&clone_dir, "from clone");
        push_repo(&clone_dir, Some("origin"), Some("main")).unwrap();

        // Fetch only updates remote-tracking state; pull fast-forwards files.
        fetch_repo(&repo).unwrap();
        let after_fetch = repo_status(&repo).unwrap();
        assert_eq!(after_fetch.behind, 1);
        assert!(!repo.join("from-clone.txt").exists());

        pull_repo(&repo).unwrap();
        assert!(repo.join("from-clone.txt").exists());
        let after_pull = repo_status(&repo).unwrap();
        assert_eq!(after_pull.behind, 0);
        assert!(after_pull.is_clean);

        let remotes = list_remotes(&repo).unwrap();
        assert_eq!(remotes.len(), 1);
        assert_eq!(remotes[0].name, "origin");

        let _ = std::fs::remove_dir_all(&repo);
        let _ = std::fs::remove_dir_all(&clone_dir);
        let _ = std::fs::remove_dir_all(&bare);
    }

    #[test]
    fn integration_conflict_editor_content_resolution() {
        let repo = temp_repo("editor");
        write(&repo, "f.txt", "line1\nbase middle\nline3\n");
        commit_all(&repo, "base");

        create_branch(&repo, "feature", true).unwrap();
        write(&repo, "f.txt", "line1\nfeature middle\nline3\n");
        commit_all(&repo, "feature change");

        switch_branch(&repo, "main").unwrap();
        write(&repo, "f.txt", "line1\nmain middle\nline3\n");
        commit_all(&repo, "main change");

        let outcome = merge_branch(&repo, "feature", Some("merge")).unwrap();
        assert_eq!(outcome.status, "conflicts");

        // The editor view exposes all three versions.
        let conflict = get_conflict(&repo, "f.txt").unwrap();
        assert!(conflict.working.contains("<<<<<<< HEAD"), "working was:\n{}", conflict.working);
        assert!(conflict.working.contains(">>>>>>> feature"));
        assert!(conflict.ours.contains("main middle"));
        assert!(conflict.theirs.contains("feature middle"));
        assert!(conflict.base.contains("base middle"));
        assert!(conflict.ours_available && conflict.theirs_available && conflict.base_available);

        // Saving content that still has markers is refused.
        let refusal = resolve_conflict_content(&repo, "f.txt", &conflict.working).unwrap_err();
        assert!(refusal.contains("conflict markers"), "refusal was: {refusal}");
        assert_eq!(repo_status(&repo).unwrap().conflicted, vec!["f.txt"]);

        // A hand-merged result saves, stages, and clears the conflict.
        let merged = "line1\nmain + feature middle combined\nline3\n";
        resolve_conflict_content(&repo, "f.txt", merged).unwrap();
        assert_eq!(
            std::fs::read_to_string(repo.join("f.txt")).unwrap().replace("\r\n", "\n"),
            merged
        );
        let status = repo_status(&repo).unwrap();
        assert!(status.conflicted.is_empty() && status.merge_in_progress);
        continue_merge(&repo).unwrap();
        assert!(repo_status(&repo).unwrap().is_clean);
        let _ = std::fs::remove_dir_all(&repo);
    }

    #[test]
    fn integration_revert_and_cherry_pick() {
        let repo = temp_repo("history-ops");
        write(&repo, "f.txt", "v1\n");
        commit_all(&repo, "v1");

        create_branch(&repo, "topic", true).unwrap();
        write(&repo, "feat.txt", "feature work\n");
        commit_all(&repo, "feature work");
        let feat_hash = list_commits(&repo, Some(1)).unwrap()[0].hash.clone();

        switch_branch(&repo, "main").unwrap();
        write(&repo, "main.txt", "main work\n");
        commit_all(&repo, "main work");

        let picked = cherry_pick_commit(&repo, &feat_hash).unwrap();
        assert_eq!(picked.status, "done");
        assert!(repo.join("feat.txt").exists());

        let top = list_commits(&repo, Some(1)).unwrap()[0].hash.clone();
        let reverted = revert_commit(&repo, &top).unwrap();
        assert_eq!(reverted.status, "done");
        assert!(!repo.join("feat.txt").exists());
        let history = list_commits(&repo, Some(10)).unwrap();
        assert!(history[0].subject.starts_with("Revert"));
        assert!(repo_status(&repo).unwrap().is_clean);
        let _ = std::fs::remove_dir_all(&repo);
    }

    #[test]
    fn integration_rebase_conflict_resolve_and_continue() {
        let repo = temp_repo("rebase");
        write(&repo, "f.txt", "base\n");
        write(&repo, "g.txt", "base\n");
        commit_all(&repo, "base");

        create_branch(&repo, "feature", true).unwrap();
        write(&repo, "f.txt", "feature version\n");
        commit_all(&repo, "feature change");

        switch_branch(&repo, "main").unwrap();
        write(&repo, "f.txt", "main version\n");
        write(&repo, "g.txt", "main also\n");
        commit_all(&repo, "main change");

        switch_branch(&repo, "feature").unwrap();
        let preview = preview_rebase(&repo, "feature", "main").unwrap();
        assert_eq!(preview.commits_to_replay, 1);
        assert!(!preview.already_up_to_date);
        assert_eq!(preview.predicted_conflicts, vec!["f.txt"]);

        let outcome = rebase_branch(&repo, "feature", "main").unwrap();
        assert_eq!(outcome.status, "conflicts");
        assert_eq!(outcome.conflicted_files, vec!["f.txt"]);

        let mid = repo_status(&repo).unwrap();
        assert_eq!(mid.operation.as_deref(), Some("rebase"));
        assert_eq!(mid.branch, None);

        // During a rebase, --ours is the branch being rebased ONTO (main).
        resolve_conflict(&repo, "f.txt", "ours").unwrap();
        assert_eq!(
            std::fs::read_to_string(repo.join("f.txt")).unwrap().replace("\r\n", "\n"),
            "main version\n"
        );
        let continued = continue_rebase(&repo).unwrap();
        assert_eq!(continued.status, "done");

        let after = repo_status(&repo).unwrap();
        assert!(after.is_clean);
        assert_eq!(after.branch.as_deref(), Some("feature"));
        assert_eq!(
            std::fs::read_to_string(repo.join("g.txt")).unwrap().replace("\r\n", "\n"),
            "main also\n"
        );
        // Feature now contains main, so rebasing main onto feature is a no-op.
        assert!(preview_rebase(&repo, "main", "feature").unwrap().already_up_to_date);
        let _ = std::fs::remove_dir_all(&repo);
    }
}
