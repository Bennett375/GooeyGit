/** Mirrors the serde structs in `src-tauri/src/models.rs`. */

export interface AppInfo {
  name: string;
  version: string;
  gitAvailable: boolean;
  gitVersion: string | null;
}

export interface RepoSummary {
  path: string;
  name: string;
  branch: string | null;
  isGitRepo: boolean;
}

export interface RepoStatus {
  branch: string | null;
  upstream: string | null;
  ahead: number;
  behind: number;
  staged: string[];
  unstaged: string[];
  untracked: string[];
  /** Files with unresolved merge conflicts. */
  conflicted: string[];
  mergeInProgress: boolean;
  /** Branch being merged in, when known. */
  mergingFrom: string | null;
  /** e.g. "merge" | "rebase" | "cherry-pick" while one is in progress. */
  operation: string | null;
  isClean: boolean;
}

export interface Remote {
  name: string;
  url: string;
}

export interface BranchInfo {
  name: string;
  isCurrent: boolean;
  isRemote: boolean;
  upstream: string | null;
  tracking: string | null;
  shortHash: string | null;
  lastCommitSubject: string | null;
  mergedIntoCurrent: boolean;
}

export interface CommitInfo {
  hash: string;
  shortHash: string;
  subject: string;
  author: string;
  date: string;
}

export interface MergePreview {
  source: string;
  target: string;
  commitsAhead: number;
  commitsBehind: number;
  fastForwardPossible: boolean;
  alreadyUpToDate: boolean;
  commits: CommitInfo[];
  filesChanged: string[];
  workingTreeClean: boolean;
  mergeInProgress: boolean;
  blockedReason: string | null;
  predictedConflicts: string[];
}

export interface AgentSupervision {
  source: string;
  target: string;
  recommendedStrategy: string;
  summary: string;
  risks: string[];
  predictedConflicts: string[];
}

/** status: "merged" | "fast_forward" | "already_up_to_date" | "squash" | "conflicts" */
export interface MergeOutcome {
  status: string;
  message: string;
  source: string;
  target: string;
  conflictedFiles: string[];
}

export interface StashEntry {
  label: string;
  message: string;
}

export interface AiSettings {
  provider: string;
  baseUrl: string;
  model: string;
  mergeInstructions: string;
  autoApplyProposals: boolean;
  autoApproveWrites: boolean;
  mcpPort: number;
  hasApiToken: boolean;
}

export interface ForgeStatus {
  provider: string;
  connected: boolean;
  login: string | null;
}

export interface OpOutcome {
  status: string;
  message: string;
  conflictedFiles: string[];
}

export interface RebasePreview {
  source: string;
  onto: string;
  commitsToReplay: number;
  alreadyUpToDate: boolean;
  commits: CommitInfo[];
  filesChanged: string[];
  predictedConflicts: string[];
  workingTreeClean: boolean;
  blockedReason: string | null;
}

export interface AiConnectionTest {
  ok: boolean;
  message: string;
  models: string[];
}

export interface McpStatus {
  running: boolean;
  port: number;
  url: string;
}

export interface ChatMsg {
  role: string;
  content: string;
}

export interface AgentStep {
  tool: string;
  ok: boolean;
  summary: string;
}

export interface AgentChatResult {
  reply: string;
  steps: AgentStep[];
}

export interface AgentFileReview {
  file: string;
  proposal: string;
  explanation: string;
  applied: boolean;
  error: string | null;
}

export type MergeStrategy = "merge" | "no-ff" | "ff-only" | "squash";
export type ConflictSide = "ours" | "theirs";

export interface GithubStatus {
  connected: boolean;
  login: string | null;
}

export interface CreatedRepo {
  fullName: string;
  htmlUrl: string;
  cloneUrl: string;
  sshUrl: string;
  remoteName: string | null;
  remoteUrl: string | null;
  pushed: boolean;
  pushMessage: string | null;
}

export interface ConflictFile {
  path: string;
  working: string;
  ours: string;
  theirs: string;
  base: string;
  oursAvailable: boolean;
  theirsAvailable: boolean;
  baseAvailable: boolean;
}
