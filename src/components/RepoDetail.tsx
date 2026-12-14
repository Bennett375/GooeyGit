import { useEffect, useRef, useState } from "react";
import AgentPanel from "./AgentPanel";
import BranchesMergePanel from "./BranchesMergePanel";
import ChangesPanel from "./ChangesPanel";
import HistoryPanel from "./HistoryPanel";
import Icon from "./Icon";
import OnlineRepoPanel from "./OnlineRepoPanel";
import RemotePanel from "./RemotePanel";
import { fetchRepo, pullRepo } from "../lib/api";
import type { RunAction } from "./types";
import type {
  BranchInfo,
  CommitInfo,
  Remote,
  RepoStatus,
  RepoSummary,
  StashEntry,
} from "../types";

interface RepoDetailProps {
  repo: RepoSummary;
  status: RepoStatus | null;
  remotes: Remote[];
  branches: BranchInfo[];
  commits: CommitInfo[];
  stashes: StashEntry[];
  selectedRemote: string;
  onSelectedRemoteChange: (name: string) => void;
  onRefresh: () => Promise<void>;
  onPush: () => void;
  busy: boolean;
  setBusy: (busy: boolean) => void;
  onNotice: (message: string | null) => void;
  onError: (message: string | null) => void;
}

type TabId = "changes" | "branches" | "history" | "agent" | "publish";

export default function RepoDetail({
  repo,
  status,
  remotes,
  branches,
  commits,
  stashes,
  selectedRemote,
  onSelectedRemoteChange,
  onRefresh,
  onPush,
  busy,
  setBusy,
  onNotice,
  onError,
}: RepoDetailProps) {
  const [tab, setTab] = useState<TabId>("changes");
  const tabInitialised = useRef(false);
  // Conflict editor state lives here so the Agent tab can open the editor
  // on the Branches tab with an agent proposal pre-filled.
  const [editing, setEditing] = useState<{
    file: string;
    initialOverride?: string | null;
  } | null>(null);

  function openEditor(file: string, initialOverride?: string) {
    setTab("branches");
    setEditing({ file, initialOverride: initialOverride ?? null });
  }

  // First status load for a newly opened repo: a merge already in progress
  // is where the user clearly needs to be, so open on Branches & Merge.
  useEffect(() => {
    if (status && !tabInitialised.current) {
      tabInitialised.current = true;
      if (status.mergeInProgress || status.conflicted.length > 0) {
        setTab("branches");
      }
    }
  }, [status]);

  /**
   * Shared action runner for every panel: run the backend call, refresh all
   * repo state, then surface the message. Returns false on error (already
   * shown via onError) so forms can keep their input.
   */
  const run: RunAction = async (action) => {
    setBusy(true);
    onNotice(null);
    onError(null);
    try {
      const message = await action();
      await onRefresh();
      if (message) onNotice(message);
      return true;
    } catch (e) {
      onError(e instanceof Error ? e.message : String(e));
      return false;
    } finally {
      setBusy(false);
    }
  };

  function refreshNow() {
    setBusy(true);
    onError(null);
    onRefresh()
      .catch((e) => onError(e instanceof Error ? e.message : String(e)))
      .finally(() => setBusy(false));
  }

  const changeCount = status
    ? status.staged.length +
      status.unstaged.length +
      status.untracked.length +
      status.conflicted.length
    : 0;
  const hasConflicts = (status?.conflicted.length ?? 0) > 0;
  const hasRemote = remotes.length > 0;

  const tabs: { id: TabId; label: string; badge?: string; badgeKind?: "warn" | "info" }[] = [
    {
      id: "changes",
      label: "Changes",
      badge: changeCount > 0 ? String(changeCount) : undefined,
    },
    {
      id: "branches",
      label: "Branches & Merge",
      badge: hasConflicts ? "conflicts" : status?.mergeInProgress ? "merging" : undefined,
      badgeKind: hasConflicts ? "warn" : "info",
    },
    { id: "history", label: "History" },
    {
      id: "agent",
      label: "Agent",
      badge: hasConflicts ? "review" : undefined,
      badgeKind: hasConflicts ? "warn" : undefined,
    },
    {
      id: "publish",
      label: "Publish",
      badge: status && status.ahead > 0 ? `↑${status.ahead} to push` : undefined,
      badgeKind: "info",
    },
  ];

  const onlinePanel = (
    <OnlineRepoPanel
      repoPath={repo.path}
      repoName={repo.name}
      busy={busy}
      onRefresh={onRefresh}
      onNotice={onNotice}
      onError={onError}
    />
  );
  const remotesPanel = (
    <RemotePanel
      repoPath={repo.path}
      remotes={remotes}
      selectedRemote={selectedRemote}
      onSelectedRemoteChange={onSelectedRemoteChange}
      onPush={onPush}
      busy={busy}
      run={run}
    />
  );

  return (
    <section className="detail">
      <header className="detail-header">
        <div>
          <h2>{repo.name}</h2>
          <p className="repo-path">{repo.path}</p>
          {status && (
            <div className="status-chips" aria-label="Repository status">
              <span className="status-chip" title="Current branch">
                <Icon name="branch" size={13} /> <strong>{status.branch ?? "—"}</strong>
              </span>
              {status.upstream && (
                <span className="status-chip muted" title="Upstream branch">
                  → {status.upstream}
                </span>
              )}
              {status.upstream ? (
                status.ahead > 0 || status.behind > 0 ? (
                  <span className="status-chip warn" title="Commits ahead/behind upstream">
                    ↑{status.ahead} ↓{status.behind}
                  </span>
                ) : (
                  <span className="status-chip ok" title="Local and remote match">
                    <Icon name="check" size={12} /> in sync
                  </span>
                )
              ) : (
                <span className="status-chip muted" title="No upstream branch set yet">
                  no upstream
                </span>
              )}
              {hasConflicts ? (
                <span className="status-chip danger">
                  <Icon name="alert" size={13} /> {status.conflicted.length} conflict(s)
                </span>
              ) : status.isClean ? (
                <span className="status-chip ok">
                  <Icon name="check" size={12} /> Clean
                </span>
              ) : (
                <span className="status-chip warn">
                  {changeCount} unsaved change{changeCount === 1 ? "" : "s"}
                </span>
              )}
              {status.operation && (
                <span className="status-chip warn">
                  <Icon name="alert" size={13} /> {status.operation} in progress
                </span>
              )}
            </div>
          )}
        </div>

        <div className="row gap header-actions">
          <button
            type="button"
            onClick={() => void run(() => fetchRepo(repo.path))}
            disabled={busy || !hasRemote}
            title="Fetch from all remotes (updates remote info only, changes no files)"
          >
            Fetch
          </button>
          <button
            type="button"
            onClick={() => void run(() => pullRepo(repo.path))}
            disabled={busy || !hasRemote}
            title="Pull — fast-forward to the upstream branch"
          >
            <Icon name="arrowDown" size={15} /> Pull
          </button>
          <button
            type="button"
            className="primary"
            onClick={onPush}
            disabled={busy || !hasRemote}
            title={`Push the current branch to ${selectedRemote || "the selected remote"}`}
          >
            <Icon name="arrowUp" size={15} /> Push
          </button>
          <button type="button" onClick={refreshNow} disabled={busy} title="Reload status from git">
            <Icon name="refresh" size={15} /> Refresh
          </button>
        </div>
      </header>

      {status ? (
        <>
          {status.mergeInProgress && (
            <div className="alert-bar conflict" role="alert">
              <span>
                <Icon name="alert" size={15} /> Merge in progress:{" "}
                <strong>{status.mergingFrom ?? "another branch"}</strong> →{" "}
                <strong>{status.branch ?? "current branch"}</strong>
                {hasConflicts
                  ? ` — ${status.conflicted.length} file(s) need a decision.`
                  : " — all conflicts resolved, ready to complete."}
              </span>
              <button type="button" className="small primary" onClick={() => setTab("branches")}>
                {hasConflicts ? "Resolve conflicts →" : "Finish the merge →"}
              </button>
            </div>
          )}
          {!status.mergeInProgress && status.operation && (
            <div className="alert-bar warn" role="alert">
              <span>
                <Icon name="alert" size={15} /> A <strong>{status.operation}</strong> is in progress (started outside
                GooeyGit) — finish it in your terminal, then refresh here.
              </span>
              <button type="button" className="small" onClick={() => setTab("branches")}>
                View details →
              </button>
            </div>
          )}

          <nav className="tab-bar" role="tablist" aria-label="Repository sections">
            {tabs.map((t) => (
              <button
                key={t.id}
                type="button"
                role="tab"
                aria-selected={tab === t.id}
                className={`tab-button${tab === t.id ? " active" : ""}`}
                onClick={() => setTab(t.id)}
              >
                {t.label}
                {t.badge && (
                  <span className={`tab-badge${t.badgeKind ? ` ${t.badgeKind}` : ""}`}>
                    {t.badge}
                  </span>
                )}
              </button>
            ))}
          </nav>

          {/* Panels stay mounted while hidden so in-progress form state
              (commit messages, merge previews, diffs) survives tab switches. */}
          <div className="tab-panel" role="tabpanel" hidden={tab !== "changes"}>
            <ChangesPanel
              repoPath={repo.path}
              status={status}
              stashes={stashes}
              busy={busy}
              run={run}
              onError={onError}
              onOpenBranches={() => setTab("branches")}
            />
          </div>

          <div className="tab-panel" role="tabpanel" hidden={tab !== "branches"}>
            <BranchesMergePanel
              repoPath={repo.path}
              status={status}
              branches={branches}
              busy={busy}
              run={run}
              onRefresh={onRefresh}
              onNotice={onNotice}
              onError={onError}
              editing={editing}
              onOpenEditor={openEditor}
              onCloseEditor={() => setEditing(null)}
            />
          </div>

          <div className="tab-panel" role="tabpanel" hidden={tab !== "history"}>
            <HistoryPanel
              repoPath={repo.path}
              commits={commits}
              onRefresh={onRefresh}
              onNotice={onNotice}
              onError={onError}
            />
          </div>

          <div className="tab-panel" role="tabpanel" hidden={tab !== "agent"}>
            <AgentPanel
              repoPath={repo.path}
              status={status}
              busy={busy}
              onRefresh={onRefresh}
              onNotice={onNotice}
              onError={onError}
              onOpenEditor={openEditor}
            />
          </div>

          <div className="tab-panel" role="tabpanel" hidden={tab !== "publish"}>
            {/* First-time publishers create the online repo first; everyone
                else manages their remotes and sync first. */}
            {remotes.length === 0 ? (
              <>
                {onlinePanel}
                {remotesPanel}
              </>
            ) : (
              <>
                {remotesPanel}
                {onlinePanel}
              </>
            )}
          </div>
        </>
      ) : (
        <div className="card">
          <p className="hint">Loading repository…</p>
        </div>
      )}
    </section>
  );
}
