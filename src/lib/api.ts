import { invoke } from "@tauri-apps/api/core";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { openUrl } from "@tauri-apps/plugin-opener";
import type {
  AgentChatResult,
  AgentFileReview,
  AgentSupervision,
  AiConnectionTest,
  AiSettings,
  AppInfo,
  BranchInfo,
  ChatMsg,
  CommitInfo,
  ConflictFile,
  ConflictSide,
  CreatedRepo,
  ForgeStatus,
  GithubStatus,
  McpStatus,
  OpOutcome,
  MergeOutcome,
  MergePreview,
  MergeStrategy,
  RebasePreview,
  Remote,
  RepoStatus,
  RepoSummary,
  StashEntry,
} from "../types";

/**
 * Native folder picker (Tauri dialog plugin). In browser preview there is
 * no native dialog, so fall back to a prompt for the path text.
 */
export async function pickFolder(current: string): Promise<string> {
  if (!inTauri) {
    const entered = window.prompt("Folder path (browser preview — type a path):", current);
    return entered ?? current;
  }
  const selected = await openDialog({
    directory: true,
    multiple: false,
    title: "Choose a repository folder",
    defaultPath: current || undefined,
  });
  return typeof selected === "string" ? selected : current;
}

/** Open an external URL in the user's browser (desktop or preview). */
export async function openExternal(url: string): Promise<void> {
  if (!inTauri) {
    window.open(url, "_blank", "noopener");
    return;
  }
  try {
    await openUrl(url);
  } catch {
    window.open(url, "_blank", "noopener");
  }
}

/**
 * All backend calls go through here — the UI never calls `invoke` directly.
 *
 * When the page is opened in a plain browser (`npm run dev` without Tauri)
 * there is no backend, so we return a small *stateful* mock instead of
 * crashing: staging, committing, branching, merging (including a deliberate
 * `feature/conflicting` branch that produces conflicts) and resolving them
 * all behave recognisably, so the layout and flows can be explored.
 */
const inTauri = "__TAURI_INTERNALS__" in window || "__TAURI__" in window;

export const isTauri = inTauri;

function repoNameFromPath(path: string): string {
  const trimmed = path.replace(/[\\/]+$/, "");
  const parts = trimmed.split(/[\\/]/);
  return parts[parts.length - 1] || trimmed;
}

function summary(path: string): RepoSummary {
  return { path, name: repoNameFromPath(path), branch: mock.status.branch, isGitRepo: true };
}

/* ---------------- browser-preview mock state ---------------- */

let commitCounter = 0xabc1234;

const mock = {
  status: {
    branch: "main",
    upstream: "origin/main",
    ahead: 1,
    behind: 0,
    staged: ["src/App.tsx"],
    unstaged: [],
    untracked: ["notes.md"],
    conflicted: [],
    mergeInProgress: false,
    mergingFrom: null,
    operation: null,
    isClean: false,
  } as RepoStatus,
  branches: [
    {
      name: "main",
      isCurrent: true,
      isRemote: false,
      upstream: "origin/main",
      tracking: "[ahead 1]",
      shortHash: "a1b2c3d",
      lastCommitSubject: "main: tidy settings page",
      mergedIntoCurrent: false,
    },
    {
      name: "feature/login",
      isCurrent: false,
      isRemote: false,
      upstream: null,
      tracking: null,
      shortHash: "b2c3d4e",
      lastCommitSubject: "login: add form validation",
      mergedIntoCurrent: true,
    },
    {
      name: "feature/conflicting",
      isCurrent: false,
      isRemote: false,
      upstream: null,
      tracking: null,
      shortHash: "c3d4e5f",
      lastCommitSubject: "shared config rework",
      mergedIntoCurrent: false,
    },
    {
      name: "origin/main",
      isCurrent: false,
      isRemote: true,
      upstream: null,
      tracking: null,
      shortHash: "a1b2c3d",
      lastCommitSubject: "main: tidy settings page",
      mergedIntoCurrent: false,
    },
  ] as BranchInfo[],
  commits: [
    { hash: "a1b2c3d4e5f6", shortHash: "a1b2c3d", subject: "main: tidy settings page", author: "Ada", date: "2026-12-10T09:30:00+00:00" },
    { hash: "b2c3d4e5f6a7", shortHash: "b2c3d4e", subject: "login: add form validation", author: "Bo", date: "2026-12-09T15:04:00+00:00" },
    { hash: "c3d4e5f6a7b8", shortHash: "c3d4e5f", subject: "initial commit", author: "Ada", date: "2026-12-01T08:00:00+00:00" },
  ] as CommitInfo[],
  remotes: [{ name: "origin", url: "https://github.com/example/preview-only.git" }] as Remote[],
  stashes: [
    { label: "stash@{0}", message: "On main: wip: half-finished settings page" },
  ] as StashEntry[],
};

function refreshMockClean() {
  mock.status.isClean =
    mock.status.staged.length === 0 &&
    mock.status.unstaged.length === 0 &&
    mock.status.untracked.length === 0 &&
    mock.status.conflicted.length === 0;
}

function setCurrentBranch(name: string) {
  for (const b of mock.branches) b.isCurrent = b.name === name;
  mock.status.branch = name;
}

function clone<T>(value: T): T {
  return JSON.parse(JSON.stringify(value)) as T;
}

/* ---------------- app / repo basics ---------------- */

export async function getAppInfo(): Promise<AppInfo> {
  if (!inTauri) {
    return {
      name: "gooeygit",
      version: "0.1.0",
      gitAvailable: true,
      gitVersion: "git version 2.49.0 (browser preview — backend offline)",
    };
  }
  return invoke<AppInfo>("get_app_info");
}

export async function initRepo(path: string): Promise<RepoSummary> {
  if (!inTauri) return summary(path);
  return invoke<RepoSummary>("init_repo", { path });
}

export async function openRepo(path: string): Promise<RepoSummary> {
  if (!inTauri) return summary(path);
  return invoke<RepoSummary>("open_repo", { path });
}

export async function getRepoStatus(_path: string): Promise<RepoStatus> {
  if (!inTauri) return clone(mock.status);
  return invoke<RepoStatus>("get_repo_status", { path: _path });
}

export async function listRemotes(path: string): Promise<Remote[]> {
  if (!inTauri) return clone(mock.remotes);
  return invoke<Remote[]>("list_remotes", { path });
}

export async function pushRepo(
  path: string,
  remote?: string | null,
  branch?: string | null,
): Promise<string> {
  if (!inTauri) return `Pushed ${branch ?? "main"} to ${remote ?? "origin"} (browser preview — nothing was sent).`;
  return invoke<string>("push_repo", { path, remote, branch });
}

/* ---------------- staging / committing / diffs ---------------- */

export async function stageFiles(path: string, files: string[]): Promise<string> {
  if (!inTauri) {
    for (const f of files) {
      mock.status.untracked = mock.status.untracked.filter((x) => x !== f);
      mock.status.unstaged = mock.status.unstaged.filter((x) => x !== f);
      if (!mock.status.staged.includes(f)) mock.status.staged.push(f);
    }
    refreshMockClean();
    return `Staged ${files.length} file(s). (browser preview)`;
  }
  return invoke<string>("stage_files", { path, files });
}

export async function unstageFiles(path: string, files: string[]): Promise<string> {
  if (!inTauri) {
    mock.status.staged = mock.status.staged.filter((x) => !files.includes(x));
    for (const f of files) if (!mock.status.unstaged.includes(f)) mock.status.unstaged.push(f);
    refreshMockClean();
    return `Unstaged ${files.length} file(s). (browser preview)`;
  }
  return invoke<string>("unstage_files", { path, files });
}

export async function discardChanges(path: string, files: string[]): Promise<string> {
  if (!inTauri) {
    mock.status.unstaged = mock.status.unstaged.filter((x) => !files.includes(x));
    mock.status.untracked = mock.status.untracked.filter((x) => !files.includes(x));
    refreshMockClean();
    return `Discarded changes to ${files.length} file(s). (browser preview)`;
  }
  return invoke<string>("discard_changes", { path, files });
}

export async function createCommit(path: string, message: string): Promise<string> {
  if (!inTauri) {
    if (!message.trim()) throw new Error("Write a commit message first.");
    if (mock.status.staged.length === 0) throw new Error("Nothing is staged yet. Stage at least one file, then commit.");
    commitCounter += 1;
    const short = commitCounter.toString(16);
    mock.commits.unshift({
      hash: short + "0000000",
      shortHash: short,
      subject: message.trim(),
      author: "You (preview)",
      date: new Date().toISOString(),
    });
    mock.status.ahead += 1;
    mock.status.staged = [];
    refreshMockClean();
    return `[${mock.status.branch ?? "main"} ${short}] ${message.trim()} (browser preview)`;
  }
  return invoke<string>("create_commit", { path, message });
}

export async function getDiff(path: string, staged: boolean, file?: string | null): Promise<string> {
  if (!inTauri) {
    const name = file ?? "src/App.tsx";
    return [
      `diff --git a/${name} b/${name} ${staged ? "(staged)" : "(working tree)"}`,
      "--- a/" + name,
      "+++ b/" + name,
      "@@ -1,3 +1,4 @@",
      " export default function App() {",
      '+   // preview diff — run `npm run tauri dev` for real diffs',
      "     return <main>GooeyGit</main>;",
      " }",
      "",
      "(browser preview — placeholder diff)",
    ].join("\n");
  }
  return invoke<string>("get_diff", { path, staged, file });
}

/* ---------------- branches & merging ---------------- */

export async function getCommitDiff(path: string, hash: string): Promise<string> {
  if (!inTauri) {
    return [
      `commit ${hash} (browser preview)`,
      "diff --git a/src/App.tsx b/src/App.tsx",
      "--- a/src/App.tsx",
      "+++ b/src/App.tsx",
      "@@ -1,3 +1,4 @@",
      " export default function App() {",
      "+   // preview commit diff",
      "     return <main>GooeyGit</main>;",
      " }",
      "",
      "(browser preview — placeholder diff)",
    ].join("\n");
  }
  return invoke<string>("get_commit_diff", { path, hash });
}

export async function listBranches(path: string): Promise<BranchInfo[]> {
  if (!inTauri) return clone(mock.branches);
  return invoke<BranchInfo[]>("list_branches", { path });
}

export async function createBranch(path: string, name: string, checkout: boolean): Promise<string> {
  if (!inTauri) {
    if (!name.trim()) throw new Error("Give the branch a name first.");
    if (mock.branches.some((b) => b.name === name.trim())) throw new Error(`Branch “${name.trim()}” already exists.`);
    mock.branches.push({
      name: name.trim(), isCurrent: false, isRemote: false, upstream: null, tracking: null,
      shortHash: mock.commits[0]?.shortHash ?? null, lastCommitSubject: mock.commits[0]?.subject ?? null,
      mergedIntoCurrent: false,
    });
    if (checkout) setCurrentBranch(name.trim());
    return checkout ? `Created branch “${name.trim()}” and switched to it. (browser preview)` : `Created branch “${name.trim()}”. (browser preview)`;
  }
  return invoke<string>("create_branch", { path, name, checkout });
}

export async function switchBranch(path: string, name: string): Promise<string> {
  if (!inTauri) {
    setCurrentBranch(name);
    return `Switched to branch “${name}”. (browser preview)`;
  }
  return invoke<string>("switch_branch", { path, name });
}

export async function deleteBranch(path: string, name: string, force: boolean): Promise<string> {
  if (!inTauri) {
    const branch = mock.branches.find((b) => b.name === name);
    if (!branch) throw new Error(`Branch “${name}” not found.`);
    if (branch.isCurrent) throw new Error(`You are on “${name}” — switch away before deleting it.`);
    if (!force && !branch.mergedIntoCurrent) throw new Error(`git branch -d failed: not fully merged.\nTip: tick “force delete” only if you're sure.`);
    mock.branches = mock.branches.filter((b) => b.name !== name);
    return `Deleted branch “${name}”. (browser preview)`;
  }
  return invoke<string>("delete_branch", { path, name, force });
}

export async function listCommits(path: string, limit?: number | null): Promise<CommitInfo[]> {
  if (!inTauri) return clone(mock.commits).slice(0, limit ?? 30);
  return invoke<CommitInfo[]>("list_commits", { path, limit });
}

function mockPreviewFor(source: string): MergePreview {
  const isConflicting = source === "feature/conflicting";
  const commitsAhead = isConflicting ? 1 : 2;
  const commitsBehind = isConflicting ? 1 : 0;
  const blockedReason = mock.status.mergeInProgress
    ? "A merge is already in progress. Finish or abort it before starting another."
    : !mock.status.isClean
      ? "You have uncommitted changes. Commit or stash them first so the merge cannot tangle with your work."
      : null;
  return {
    source,
    target: mock.status.branch ?? "main",
    commitsAhead,
    commitsBehind,
    fastForwardPossible: commitsBehind === 0,
    alreadyUpToDate: false,
    commits: mock.commits.slice(0, commitsAhead),
    filesChanged: isConflicting ? ["src/shared.ts"] : ["src/login.ts", "src/auth.ts"],
    workingTreeClean: mock.status.isClean,
    mergeInProgress: mock.status.mergeInProgress,
    blockedReason,
    predictedConflicts: isConflicting ? ["src/shared.ts"] : [],
  };
}

export async function previewMerge(path: string, source: string): Promise<MergePreview> {
  if (!inTauri) {
    if (source === mock.status.branch) throw new Error(`“${source}” is the branch you are already on.`);
    return mockPreviewFor(source);
  }
  return invoke<MergePreview>("preview_merge", { path, source });
}

export async function mergeBranch(path: string, source: string, strategy?: MergeStrategy | null): Promise<MergeOutcome> {
  if (!inTauri) {
    const preview = mockPreviewFor(source);
    if (preview.blockedReason) throw new Error(preview.blockedReason);
    if (strategy === "ff-only" && !preview.fastForwardPossible) {
      throw new Error("Not possible to fast-forward: your branches have diverged. Pick a different strategy.");
    }
    if (source === "feature/conflicting") {
      mock.status.mergeInProgress = true;
      mock.status.operation = "merge";
      mock.status.mergingFrom = source;
      mock.status.conflicted = ["src/shared.ts"];
      mock.status.staged = ["src/login.ts"];
      refreshMockClean();
      return {
        status: "conflicts",
        message: `Merged most of “${source}”, but 1 file conflicts. Pick a version for it below, then complete the merge. (browser preview)`,
        source,
        target: preview.target,
        conflictedFiles: ["src/shared.ts"],
      };
    }
    const branch = mock.branches.find((b) => b.name === source);
    if (branch) branch.mergedIntoCurrent = true;
    if (strategy === "squash") {
      for (const f of preview.filesChanged) if (!mock.status.staged.includes(f)) mock.status.staged.push(f);
      refreshMockClean();
      return {
        status: "squash",
        message: `Squashed “${source}” — its changes are staged. Commit them from the Changes panel. (browser preview)`,
        source, target: preview.target, conflictedFiles: [],
      };
    }
    return {
      status: preview.fastForwardPossible && strategy !== "no-ff" ? "fast_forward" : "merged",
      message: `Merged “${source}” into “${preview.target}”. (browser preview)`,
      source, target: preview.target, conflictedFiles: [],
    };
  }
  return invoke<MergeOutcome>("merge_branch", { path, source, strategy });
}

export async function abortMerge(path: string): Promise<string> {
  if (!inTauri) {
    mock.status.mergeInProgress = false;
    mock.status.operation = null;
    mock.status.mergingFrom = null;
    mock.status.conflicted = [];
    mock.status.staged = mock.status.staged.filter((f) => f !== "src/login.ts");
    refreshMockClean();
    return "Merge aborted — back to how it was before the merge. (browser preview)";
  }
  return invoke<string>("abort_merge", { path });
}

export async function resolveConflict(path: string, file: string, side: ConflictSide): Promise<string> {
  if (!inTauri) {
    mock.status.conflicted = mock.status.conflicted.filter((f) => f !== file);
    if (!mock.status.staged.includes(file)) mock.status.staged.push(file);
    refreshMockClean();
    return `Kept the ${side === "ours" ? "your-branch" : "their-branch"} version of ${file} and staged it. (browser preview)`;
  }
  return invoke<string>("resolve_conflict", { path, file, side });
}

export async function continueMerge(path: string): Promise<string> {
  if (!inTauri) {
    if (mock.status.conflicted.length > 0) throw new Error("Resolve every conflicted file first.");
    const from = mock.status.mergingFrom;
    mock.status.mergeInProgress = false;
    mock.status.operation = null;
    mock.status.mergingFrom = null;
    mock.status.staged = [];
    commitCounter += 1;
    mock.commits.unshift({
      hash: commitCounter.toString(16) + "1111111", shortHash: commitCounter.toString(16),
      subject: `Merge branch '${from ?? "feature"}'`, author: "You (preview)", date: new Date().toISOString(),
    });
    refreshMockClean();
    return `Merge committed. (browser preview)`;
  }
  return invoke<string>("continue_merge", { path });
}

/* ---------------- fetching / pulling / remotes / stash ---------------- */

export async function fetchRepo(path: string): Promise<string> {
  if (!inTauri) return "Fetched — everything is already up to date. (browser preview)";
  return invoke<string>("fetch_repo", { path });
}

export async function pullRepo(path: string): Promise<string> {
  if (!inTauri) return "Already up to date. (browser preview)";
  return invoke<string>("pull_repo", { path });
}

export async function addRemote(path: string, name: string, url: string): Promise<string> {
  if (!inTauri) {
    mock.remotes.push({ name: name.trim(), url: url.trim() });
    return `Added remote “${name.trim()}” → ${url.trim()} (browser preview)`;
  }
  return invoke<string>("add_remote", { path, name, url });
}

export async function listStash(path: string): Promise<StashEntry[]> {
  if (!inTauri) return clone(mock.stashes);
  return invoke<StashEntry[]>("list_stash", { path });
}

export async function stashPush(path: string, message?: string | null): Promise<string> {
  if (!inTauri) {
    if (mock.status.staged.length === 0 && mock.status.unstaged.length === 0) {
      throw new Error("No tracked changes to stash.");
    }
    mock.stashes.unshift({
      label: `stash@{${mock.stashes.length}}`,
      message: `On ${mock.status.branch ?? "main"}: ${message?.trim() ? message.trim() : "WIP"}`,
    });
    // Renumber labels newest-first like git does.
    mock.stashes.forEach((s, i) => (s.label = `stash@{${i}}`));
    mock.status.staged = [];
    mock.status.unstaged = [];
    refreshMockClean();
    return "Changes stashed — your working tree is clean. (browser preview)";
  }
  return invoke<string>("stash_push", { path, message });
}

export async function stashPop(path: string, label?: string | null): Promise<string> {
  if (!inTauri) {
    const idx = label ? mock.stashes.findIndex((s) => s.label === label) : 0;
    if (idx < 0 || mock.stashes.length === 0) throw new Error("That stash entry no longer exists.");
    mock.stashes.splice(idx, 1);
    mock.stashes.forEach((s, i) => (s.label = `stash@{${i}}`));
    if (!mock.status.unstaged.includes("src/App.tsx")) mock.status.unstaged.push("src/App.tsx");
    refreshMockClean();
    return "Stash applied and removed from the list. (browser preview)";
  }
  return invoke<string>("stash_pop", { path, label });
}

export async function removeRemote(path: string, name: string): Promise<string> {
  if (!inTauri) {
    if (!mock.remotes.some((r) => r.name === name)) throw new Error(`There is no remote named “${name}”.`);
    mock.remotes = mock.remotes.filter((r) => r.name !== name);
    return `Removed remote “${name}”. (browser preview)`;
  }
  return invoke<string>("remove_remote", { path, name });
}

/* ---------------- conflict editor ---------------- */

const mockConflict: ConflictFile = {
  path: "src/shared.ts",
  working: [
    "alpha",
    "<<<<<<< HEAD",
    "ours shared line",
    "=======",
    "theirs shared line",
    ">>>>>>> feature/conflicting",
    "beta",
    "<<<<<<< HEAD",
    "ours second line",
    "=======",
    "theirs second line",
    ">>>>>>> feature/conflicting",
    "omega",
    "",
  ].join("\n"),
  ours: "alpha\nours shared line\nbeta\nours second line\nomega\n",
  theirs: "alpha\ntheirs shared line\nbeta\ntheirs second line\nomega\n",
  base: "alpha\nbase shared line\nbeta\nbase second line\nomega\n",
  oursAvailable: true,
  theirsAvailable: true,
  baseAvailable: true,
};

export async function getConflict(path: string, file: string): Promise<ConflictFile> {
  if (!inTauri) return { ...clone(mockConflict), path: file };
  return invoke<ConflictFile>("get_conflict", { path, file });
}

export async function resolveConflictContent(
  path: string,
  file: string,
  content: string,
): Promise<string> {
  if (!inTauri) {
    if (content.includes("<<<<<<<") || content.includes(">>>>>>>")) {
      throw new Error(
        "Your edited result still contains conflict markers (<<<<<<< / >>>>>>>). Pick a version for every conflicted section — or edit those marker lines out yourself — then save again. (browser preview)",
      );
    }
    mock.status.conflicted = mock.status.conflicted.filter((f) => f !== file);
    if (!mock.status.staged.includes(file)) mock.status.staged.push(file);
    refreshMockClean();
    return `Saved your merged version of ${file} and staged it. (browser preview)`;
  }
  return invoke<string>("resolve_conflict_content", { path, file, content });
}

/* ---------------- GitHub: token + create online repo ---------------- */

const mockGithub: GithubStatus = { connected: false, login: null };

export async function getGithubStatus(): Promise<GithubStatus> {
  if (!inTauri) return clone(mockGithub);
  return invoke<GithubStatus>("get_github_status");
}

export async function setGithubToken(token: string): Promise<GithubStatus> {
  if (!inTauri) {
    const trimmed = token.trim();
    if (!trimmed) throw new Error("Paste your GitHub personal access token first.");
    if (/bad|invalid/i.test(trimmed)) {
      throw new Error(
        "GitHub rejected this token (401). It may be expired, mistyped, or revoked — create a new one under GitHub → Settings → Developer settings → Personal access tokens (classic tokens need the `repo` scope). (browser preview)",
      );
    }
    mockGithub.connected = true;
    mockGithub.login = "preview-dev";
    return clone(mockGithub);
  }
  return invoke<GithubStatus>("set_github_token", { token });
}

export async function deleteGithubToken(): Promise<GithubStatus> {
  if (!inTauri) {
    mockGithub.connected = false;
    mockGithub.login = null;
    return clone(mockGithub);
  }
  return invoke<GithubStatus>("delete_github_token");
}

export async function createGithubRepo(
  localPath: string | null,
  name: string,
  description: string | null,
  isPrivate: boolean,
  owner: string | null,
  protocol: string,
  pushAfter: boolean,
): Promise<CreatedRepo> {
  void description;
  void isPrivate;
  if (!inTauri) {
    if (!mockGithub.connected) throw new Error("Connect GitHub first: add a personal access token in the panel above.");
    const trimmed = name.trim();
    if (!trimmed) throw new Error("Give the repository a name first.");
    if (/[^A-Za-z0-9._-]/.test(trimmed)) {
      throw new Error("Repository names may only contain letters, numbers, `.`, `-` and `_`.");
    }
    if (localPath && mock.remotes.some((r) => r.name === "origin")) {
      const existing = mock.remotes.find((r) => r.name === "origin")!;
      throw new Error(
        `This folder already has an “origin” remote (${existing.url}) — it is already linked to a host. Remove that remote below if you really want to repoint it. (browser preview)`,
      );
    }
    const fullName = `${owner?.trim() || "preview-dev"}/${trimmed}`;
    const cloneUrl = `https://github.com/${fullName}.git`;
    const sshUrl = `git@github.com:${fullName}.git`;
    const remoteUrl = protocol === "ssh" ? sshUrl : cloneUrl;
    if (localPath) mock.remotes.push({ name: "origin", url: remoteUrl });
    const pushed = Boolean(localPath && pushAfter);
    return {
      fullName,
      htmlUrl: `https://github.com/${fullName}`,
      cloneUrl,
      sshUrl,
      remoteName: localPath ? "origin" : null,
      remoteUrl: localPath ? remoteUrl : null,
      pushed,
      pushMessage: localPath
        ? pushed
          ? `Pushed to origin (browser preview — nothing was sent).`
          : "Repository created and linked as origin. Press Push below when you're ready."
        : null,
    };
  }
  return invoke<CreatedRepo>("create_github_repo", {
    localPath,
    name,
    description,
    private: isPrivate,
    owner,
    protocol,
    pushAfter,
  });
}

/* ---------------- AI agent + MCP server ---------------- */

const mockAiSettings: AiSettings = {
  provider: "ollama",
  baseUrl: "http://localhost:11434/v1",
  model: "llama3.1",
  mergeInstructions: "",
  autoApplyProposals: false,
  autoApproveWrites: false,
  mcpPort: 7337,
  hasApiToken: false,
};

const mockMcp: McpStatus = { running: false, port: 7337, url: "http://127.0.0.1:7337/mcp" };

const mockOllamaModels = ["llama3.1", "mistral", "qwen2.5-coder:7b"];
const mockCloudModels = ["gpt-4o-mini", "gpt-4o"];

export async function getAiSettings(): Promise<AiSettings> {
  if (!inTauri) return clone(mockAiSettings);
  return invoke<AiSettings>("get_ai_settings");
}

export async function setAiSettings(
  settings: Omit<AiSettings, "hasApiToken">,
): Promise<AiSettings> {
  if (!inTauri) {
    Object.assign(mockAiSettings, settings);
    return clone(mockAiSettings);
  }
  return invoke<AiSettings>("set_ai_settings", { settings });
}

export async function setAiToken(token: string): Promise<boolean> {
  if (!inTauri) {
    if (!token.trim()) throw new Error("Paste an API token first.");
    if (/bad|invalid/i.test(token)) {
      throw new Error("The AI provider returned HTTP 401: invalid token (browser preview).");
    }
    mockAiSettings.hasApiToken = true;
    return true;
  }
  return invoke<boolean>("set_ai_token", { token });
}

export async function deleteAiToken(): Promise<boolean> {
  if (!inTauri) {
    mockAiSettings.hasApiToken = false;
    return true;
  }
  return invoke<boolean>("delete_ai_token");
}

export async function testAiConnection(): Promise<AiConnectionTest> {
  if (!inTauri) {
    if (mockAiSettings.provider === "ollama") {
      return {
        ok: true,
        message: `Connected to Ollama at ${mockAiSettings.baseUrl} — ${mockOllamaModels.length} model(s) available; selected model is in the list. (browser preview — no real connection was made)`,
        models: [...mockOllamaModels],
      };
    }
    if (!mockAiSettings.hasApiToken) {
      return { ok: false, message: "No API token stored yet — add one, then test again. (browser preview)", models: [] };
    }
    return {
      ok: true,
      message: `Connected to the provider at ${mockAiSettings.baseUrl} — ${mockCloudModels.length} model(s) available. (browser preview)`,
      models: [...mockCloudModels],
    };
  }
  return invoke<AiConnectionTest>("test_ai_connection");
}

export async function listAiModels(): Promise<string[]> {
  if (!inTauri) {
    if (mockAiSettings.provider === "openai-compatible" && !mockAiSettings.hasApiToken) {
      throw new Error("No API token stored yet — add one first. (browser preview)");
    }
    return [...(mockAiSettings.provider === "ollama" ? mockOllamaModels : mockCloudModels)];
  }
  return invoke<string[]>("list_ai_models");
}

export async function getMcpStatus(): Promise<McpStatus> {
  if (!inTauri) return clone(mockMcp);
  return invoke<McpStatus>("get_mcp_status");
}

export async function startMcpServer(port: number): Promise<McpStatus> {
  if (!inTauri) {
    mockMcp.running = true;
    mockMcp.port = port;
    mockMcp.url = `http://127.0.0.1:${port}/mcp`;
    return clone(mockMcp);
  }
  return invoke<McpStatus>("start_mcp_server", { port });
}

export async function stopMcpServer(): Promise<McpStatus> {
  if (!inTauri) {
    mockMcp.running = false;
    return clone(mockMcp);
  }
  return invoke<McpStatus>("stop_mcp_server");
}

export async function agentChat(path: string, messages: ChatMsg[]): Promise<AgentChatResult> {
  if (!inTauri) {
    const lastUser = [...messages].reverse().find((m) => m.role === "user")?.content ?? "";
    const lower = lastUser.toLowerCase();
    const s = mock.status;
    if (lower.includes("conflict")) {
      const steps = [
        { tool: "get_repo_status", ok: true, summary: `{"conflicted":${JSON.stringify(s.conflicted)}}` },
      ];
      if (s.conflicted.length > 0) steps.push({ tool: "get_conflict", ok: true, summary: s.conflicted[0] });
      return {
        reply:
          s.conflicted.length > 0
            ? `You have ${s.conflicted.length} conflicted file(s): ${s.conflicted.join(", ")}. Both sides rewrote the same sections. My recommendation: keep the current branch's version unless the incoming change adds behaviour you need — or use “Review conflicts with agent” below to get a blended proposal per file, then fine-tune it in the conflict editor. (browser preview — canned reply)`
            : "No merge conflicts right now. When a merge produces conflicts, I can inspect each file (base/ours/theirs) and propose a resolution. (browser preview — canned reply)",
        steps,
      };
    }
    if (lower.includes("commit")) {
      return {
        reply:
          s.staged.length > 0
            ? `Staged right now: ${s.staged.join(", ")}. Suggested commit message:\n\n“${s.staged.map((f) => f.split("/").pop()).join(", ")}: update”\n\nAdjust the wording, then commit from the Changes tab. (browser preview — canned reply)`
            : "Nothing is staged yet, so there is nothing to commit. Stage the files that belong together first (Changes tab), and I'll suggest a message. (browser preview — canned reply)",
        steps: [{ tool: "get_repo_status", ok: true, summary: `staged: ${s.staged.length}, unstaged: ${s.unstaged.length}, untracked: ${s.untracked.length}` }],
      };
    }
    if (lower.includes("merged") || lower.includes("branches")) {
      return {
        reply: `Already merged into ${s.branch ?? "main"}: feature/login. Not merged yet: feature/conflicting. (browser preview — canned reply)`,
        steps: [{ tool: "list_branches", ok: true, summary: "main*, feature/login (merged), feature/conflicting" }],
      };
    }
    return {
      reply: `On ${s.branch ?? "main"}: ${s.staged.length} staged, ${s.unstaged.length} unstaged, ${s.untracked.length} untracked${s.conflicted.length ? `, and ${s.conflicted.length} conflict(s)` : ""}. Ask me about conflicts, a commit message, or which branches are merged. (browser preview — canned reply)`,
      steps: [{ tool: "get_repo_status", ok: true, summary: `branch=${s.branch}, clean=${s.isClean}` }],
    };
  }
  return invoke<AgentChatResult>("agent_chat", { path, messages });
}

export async function agentReviewConflicts(
  path: string,
  file: string | null,
  instructions: string | null,
): Promise<AgentFileReview[]> {
  if (!inTauri) {
    void path;
    const files = file ? [file] : [...mock.status.conflicted];
    if (files.length === 0) {
      throw new Error(
        "No merge conflicts to review right now. Start a merge (Branches & Merge tab) and the agent can review the conflicts it produces. (browser preview)",
      );
    }
    const appliedAll = mockAiSettings.autoApplyProposals;
    return files.map((f) => {
      if (appliedAll) {
        mock.status.conflicted = mock.status.conflicted.filter((x) => x !== f);
        if (!mock.status.staged.includes(f)) mock.status.staged.push(f);
      }
      return {
        file: f,
        proposal: "alpha\nours shared line\nbeta\nours second line\nomega\n",
        explanation: `Kept the current branch's version in both sections${instructions?.trim() ? `, following your instructions (“${instructions.trim().slice(0, 60)}…”)` : ""}. The incoming edits looked cosmetic next to the rework on this branch. (browser preview — mock proposal)`,
        applied: appliedAll,
        error: null,
      };
    });
  }
  return invoke<AgentFileReview[]>("agent_review_conflicts", { path, file, instructions });
}

export async function superviseMerge(
  path: string,
  source: string,
  instructions?: string | null,
): Promise<AgentSupervision> {
  if (!inTauri) {
    void path;
    if (source === mock.status.branch) {
      throw new Error(`“${source}” is the branch you are already on.`);
    }
    const preview = mockPreviewFor(source);
    if (preview.blockedReason && !preview.alreadyUpToDate) {
      throw new Error(preview.blockedReason);
    }
    const conflicting = preview.predictedConflicts.length > 0;
    return {
      source: preview.source,
      target: preview.target,
      recommendedStrategy: "merge",
      summary: conflicting
        ? `These branches have diverged and ${preview.predictedConflicts.join(", ")} will likely conflict. A plain merge commit keeps both histories intact — merge, then resolve the conflict with the editor or agent review.${instructions?.trim() ? ` (Your instructions were considered: “${instructions.trim().slice(0, 60)}…”)` : ""} (browser preview — mock supervision)`
        : `This merge can fast-forward cleanly: ${preview.commitsAhead} commit(s) coming in, no conflicts predicted.${instructions?.trim() ? ` Your instructions were considered.` : ""} (browser preview — mock supervision)`,
      risks: conflicting
        ? [`Likely conflict in ${preview.predictedConflicts.join(", ")} — budget time to resolve it after merging.`]
        : [],
      predictedConflicts: preview.predictedConflicts,
    };
  }
  return invoke<AgentSupervision>("agent_supervise_merge", { path, source, instructions });
}

/** Resolve a pending agent write-action approval prompt. */
export async function approveAgentAction(id: string, approved: boolean): Promise<boolean> {
  if (!inTauri) return true;
  return invoke<boolean>("agent_approve", { id, approved });
}

/* ---------------- history operations + rebase ---------------- */

export async function revertCommit(path: string, hash: string): Promise<OpOutcome> {
  if (!inTauri) {
    const original = mock.commits.find((c) => c.hash === hash);
    commitCounter += 1;
    mock.commits.unshift({
      hash: commitCounter.toString(16) + "2222222",
      shortHash: commitCounter.toString(16),
      subject: `Revert "${original?.subject ?? hash}"`,
      author: "You (preview)",
      date: new Date().toISOString(),
    });
    return { status: "done", message: `Reverted ${original?.shortHash ?? hash} (browser preview)`, conflictedFiles: [] };
  }
  return invoke<OpOutcome>("revert_commit", { path, hash });
}

export async function cherryPickCommit(path: string, hash: string): Promise<OpOutcome> {
  if (!inTauri) {
    const original = mock.commits.find((c) => c.hash === hash);
    commitCounter += 1;
    mock.commits.unshift({
      hash: commitCounter.toString(16) + "3333333",
      shortHash: commitCounter.toString(16),
      subject: original?.subject ?? hash,
      author: original?.author ?? "Unknown",
      date: new Date().toISOString(),
    });
    return { status: "done", message: `Cherry-picked ${original?.shortHash ?? hash} (browser preview)`, conflictedFiles: [] };
  }
  return invoke<OpOutcome>("cherry_pick_commit", { path, hash });
}

export async function abortOperation(path: string): Promise<string> {
  if (!inTauri) {
    mock.status.operation = null;
    mock.status.mergeInProgress = false;
    mock.status.conflicted = [];
    mock.status.staged = [];
    refreshMockClean();
    return "Operation aborted (browser preview)";
  }
  return invoke<string>("abort_operation", { path });
}

export async function continueOperation(path: string): Promise<string> {
  if (!inTauri) {
    if (mock.status.conflicted.length > 0) {
      throw new Error(`Resolve every conflicted file first (browser preview).`);
    }
    mock.status.operation = null;
    mock.status.mergeInProgress = false;
    refreshMockClean();
    return "Operation continued and completed (browser preview)";
  }
  return invoke<string>("continue_operation", { path });
}

export async function previewRebase(
  path: string,
  source: string,
  onto: string,
): Promise<RebasePreview> {
  if (!inTauri) {
    void path;
    const conflicting = source.includes("conflicting");
    const alreadyUpToDate = source === "main" && onto === "feature/login";
    const blockedReason = mock.status.operation || mock.status.mergeInProgress
      ? "Another operation (merge/rebase/revert/cherry-pick) is already in progress. Finish or abort it first."
      : !mock.status.isClean
        ? "You have uncommitted changes. Commit or stash them first so the rebase cannot tangle with your work."
        : alreadyUpToDate
          ? `“${onto}” is already part of “${source}” — nothing to replay.`
          : null;
    return {
      source,
      onto,
      commitsToReplay: alreadyUpToDate ? 0 : conflicting ? 1 : 2,
      alreadyUpToDate,
      commits: mock.commits.slice(0, conflicting ? 1 : 2),
      filesChanged: conflicting ? ["src/shared.ts"] : ["src/login.ts", "src/auth.ts"],
      predictedConflicts: conflicting && !blockedReason ? ["src/shared.ts"] : [],
      workingTreeClean: mock.status.isClean,
      blockedReason,
    };
  }
  return invoke<RebasePreview>("preview_rebase", { path, source, onto });
}

export async function rebaseBranch(
  path: string,
  source: string,
  onto: string,
): Promise<OpOutcome> {
  if (!inTauri) {
    void path;
    if (source.includes("conflicting")) {
      mock.status.operation = "rebase";
      mock.status.conflicted = ["src/shared.ts"];
      refreshMockClean();
      return {
        status: "conflicts",
        message:
          "Rebase stopped with conflicts in src/shared.ts — resolve them (ours = the onto branch, theirs = your replayed commit), then continue or abort. (browser preview)",
        conflictedFiles: ["src/shared.ts"],
      };
    }
    commitCounter += 1;
    mock.commits.unshift({
      hash: commitCounter.toString(16) + "4444444",
      shortHash: commitCounter.toString(16),
      subject: `Rebase ${source} onto ${onto}`,
      author: "You (preview)",
      date: new Date().toISOString(),
    });
    refreshMockClean();
    return { status: "done", message: `Rebased ${source} onto ${onto} (browser preview)`, conflictedFiles: [] };
  }
  return invoke<OpOutcome>("rebase_branch", { path, source, onto });
}

export async function abortRebase(path: string): Promise<string> {
  if (!inTauri) {
    void path;
    if (mock.status.operation !== "rebase") throw new Error("No rebase is in progress. (browser preview)");
    mock.status.operation = null;
    mock.status.conflicted = [];
    mock.status.staged = [];
    refreshMockClean();
    return "Rebase aborted (browser preview)";
  }
  return invoke<string>("abort_rebase", { path });
}

export async function continueRebase(path: string): Promise<OpOutcome> {
  if (!inTauri) {
    void path;
    if (mock.status.operation !== "rebase") throw new Error("No rebase is in progress. (browser preview)");
    if (mock.status.conflicted.length > 0) throw new Error("Resolve every conflicted file first. (browser preview)");
    mock.status.operation = null;
    mock.status.staged = [];
    commitCounter += 1;
    mock.commits.unshift({
      hash: commitCounter.toString(16) + "5555555",
      shortHash: commitCounter.toString(16),
      subject: "Rebase continued",
      author: "You (preview)",
      date: new Date().toISOString(),
    });
    refreshMockClean();
    return { status: "done", message: "Rebase completed (browser preview)", conflictedFiles: [] };
  }
  return invoke<OpOutcome>("continue_rebase", { path });
}

/* ---------------- GitLab / Gitea forges ---------------- */

const mockForge: Record<string, { connected: boolean; login: string | null }> = {
  gitlab: { connected: false, login: null },
  gitea: { connected: false, login: null },
};

export async function getForgeStatus(provider: string): Promise<ForgeStatus> {
  if (!inTauri) {
    const s = mockForge[provider] ?? { connected: false, login: null };
    return { provider, connected: s.connected, login: s.login };
  }
  return invoke<ForgeStatus>("get_forge_status", { provider });
}

export async function setForgeToken(
  provider: string,
  instanceUrl: string,
  token: string,
): Promise<ForgeStatus> {
  void instanceUrl;
  if (!inTauri) {
    if (!token.trim()) throw new Error("Paste an access token first.");
    if (/bad|invalid/i.test(token)) {
      throw new Error("The forge rejected this token (401). It may be expired or lack access. (browser preview)");
    }
    const slot = (mockForge[provider] ??= { connected: false, login: null });
    slot.connected = true;
    slot.login = "preview-user";
    return { provider, connected: true, login: "preview-user" };
  }
  return invoke<ForgeStatus>("set_forge_token", { provider, instanceUrl, token });
}

export async function deleteForgeToken(provider: string): Promise<ForgeStatus> {
  if (!inTauri) {
    const slot = (mockForge[provider] ??= { connected: false, login: null });
    slot.connected = false;
    slot.login = null;
    return { provider, connected: false, login: null };
  }
  return invoke<ForgeStatus>("delete_forge_token", { provider });
}

export async function listForgeNamespaces(
  provider: string,
  instanceUrl: string,
): Promise<string[]> {
  if (!inTauri) {
    void instanceUrl;
    if (!mockForge[provider]?.connected) {
      throw new Error("Connect the forge first — listing namespaces needs a token. (browser preview)");
    }
    return provider === "gitlab"
      ? ["preview-user", "my-group", "my-group/subgroup"]
      : ["preview-user", "acme-org"];
  }
  return invoke<string[]>("list_forge_namespaces", { provider, instanceUrl });
}

export async function createForgeRepo(
  provider: string,
  instanceUrl: string,
  localPath: string | null,
  name: string,
  description: string | null,
  isPrivate: boolean,
  owner: string | null,
  protocol: string,
  pushAfter: boolean,
): Promise<CreatedRepo> {
  void description;
  void isPrivate;
  if (!inTauri) {
    if (!mockForge[provider]?.connected) {
      throw new Error("Connect the forge first: add its access token in the panel above. (browser preview)");
    }
    const trimmed = name.trim();
    if (!trimmed) throw new Error("Give the repository a name first.");
    if (/[^A-Za-z0-9._-]/.test(trimmed)) {
      throw new Error("Repository names may only contain letters, numbers, `.`, `-` and `_`.");
    }
    if (localPath && mock.remotes.some((r) => r.name === "origin")) {
      const existing = mock.remotes.find((r) => r.name === "origin")!;
      throw new Error(
        `This folder already has an “origin” remote (${existing.url}) — remove it in Remotes below if you really want to repoint it. (browser preview)`,
      );
    }
    const instance = (instanceUrl.trim() || (provider === "gitlab" ? "https://gitlab.com" : "https://gitea.com")).replace(/\/+$/, "");
    const host = instance.replace(/^https?:\/\//, "");
    const fullName = `${owner?.trim() || "preview-user"}/${trimmed}`;
    const cloneUrl = `${instance}/${fullName}.git`;
    const sshUrl = `git@${host}:${fullName}.git`;
    const remoteUrl = protocol === "ssh" ? sshUrl : cloneUrl;
    if (localPath) mock.remotes.push({ name: "origin", url: remoteUrl });
    const pushed = Boolean(localPath && pushAfter);
    return {
      fullName,
      htmlUrl: `${instance}/${fullName}`,
      cloneUrl,
      sshUrl,
      remoteName: localPath ? "origin" : null,
      remoteUrl: localPath ? remoteUrl : null,
      pushed,
      pushMessage: localPath
        ? pushed
          ? "Pushed to origin (browser preview — nothing was sent)."
          : "Repository created and linked as origin. Press Push below when you're ready."
        : null,
    };
  }
  return invoke<CreatedRepo>("create_forge_repo", {
    provider,
    instanceUrl,
    localPath,
    name,
    description,
    private: isPrivate,
    owner,
    protocol,
    pushAfter,
  });
}
