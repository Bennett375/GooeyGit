import { useState } from "react";
import DiffView from "./DiffView";
import Icon from "./Icon";
import { cherryPickCommit, getCommitDiff, revertCommit } from "../lib/api";
import type { RepoPath } from "./types";
import type { CommitInfo } from "../types";

interface HistoryPanelProps {
  repoPath: RepoPath;
  commits: CommitInfo[];
  onRefresh: () => Promise<void>;
  onNotice: (message: string | null) => void;
  onError: (message: string | null) => void;
}

function formatDate(iso: string): string {
  const date = new Date(iso);
  return Number.isNaN(date.getTime()) ? iso : date.toLocaleDateString();
}

type HistoryOp = "revert" | "cherry-pick";

export default function HistoryPanel({
  repoPath,
  commits,
  onRefresh,
  onNotice,
  onError,
}: HistoryPanelProps) {
  const [expandedHash, setExpandedHash] = useState<string | null>(null);
  const [expandedDiff, setExpandedDiff] = useState<string | null>(null);
  const [loadingHash, setLoadingHash] = useState<string | null>(null);
  const [confirmOp, setConfirmOp] = useState<{ hash: string; kind: HistoryOp } | null>(null);
  const [opBusyHash, setOpBusyHash] = useState<string | null>(null);

  async function toggle(commit: CommitInfo) {
    if (expandedHash === commit.hash) {
      setExpandedHash(null);
      setExpandedDiff(null);
      setConfirmOp(null);
      return;
    }
    setExpandedHash(commit.hash);
    setExpandedDiff(null);
    setConfirmOp(null);
    setLoadingHash(commit.hash);
    onError(null);
    try {
      setExpandedDiff(await getCommitDiff(repoPath, commit.hash));
    } catch (e) {
      onError(e instanceof Error ? e.message : String(e));
      setExpandedHash(null);
    } finally {
      setLoadingHash(null);
    }
  }

  async function runOp(commit: CommitInfo, kind: HistoryOp) {
    setOpBusyHash(commit.hash);
    setConfirmOp(null);
    onError(null);
    onNotice(null);
    try {
      const outcome =
        kind === "revert"
          ? await revertCommit(repoPath, commit.hash)
          : await cherryPickCommit(repoPath, commit.hash);
      await onRefresh();
      if (outcome.status === "conflicts") {
        onError(outcome.message);
      } else {
        onNotice(outcome.message);
        setExpandedHash(null);
        setExpandedDiff(null);
      }
    } catch (e) {
      onError(e instanceof Error ? e.message : String(e));
    } finally {
      setOpBusyHash(null);
    }
  }

  return (
    <section className="card">
      <h3>History</h3>
      {commits.length === 0 ? (
        <p className="hint">No commits yet. Stage a file and make your first commit in Changes.</p>
      ) : (
        <ul className="history-list">
          {commits.map((commit) => {
            const expanded = expandedHash === commit.hash;
            const confirming = confirmOp?.hash === commit.hash;
            return (
              <li key={commit.hash} className={expanded ? "expanded" : ""}>
                <button
                  type="button"
                  className="history-row"
                  onClick={() => void toggle(commit)}
                  aria-expanded={expanded}
                  title={expanded ? "Hide this commit’s diff" : "Show this commit’s diff"}
                >
                  <span className="history-toggle" aria-hidden="true">
                    {expanded ? <Icon name="chevronDown" size={14} /> : <Icon name="chevronRight" size={14} />}
                  </span>
                  <span className="mono dim">{commit.shortHash}</span>
                  <span className="history-main">
                    <strong>{commit.subject}</strong>
                    <span className="hint">
                      {commit.author} · {formatDate(commit.date)}
                    </span>
                  </span>
                </button>
                {expanded && (
                  <>
                    <div className="history-diff">
                      {loadingHash === commit.hash ? (
                        <p className="hint">Loading diff…</p>
                      ) : expandedDiff ? (
                        <DiffView text={expandedDiff} />
                      ) : null}
                    </div>
                    <div className="row gap history-actions">
                      {confirming ? (
                        <>
                          <span className="hint">
                            {confirmOp.kind === "revert"
                              ? "Create a new commit that undoes this one?"
                              : "Copy this commit onto the current branch?"}
                          </span>
                          <button
                            type="button"
                            className="small danger"
                            disabled={opBusyHash === commit.hash}
                            onClick={() => void runOp(commit, confirmOp.kind)}
                          >
                            Confirm {confirmOp.kind === "revert" ? "revert" : "cherry-pick"}
                          </button>
                          <button
                            type="button"
                            className="small"
                            disabled={opBusyHash === commit.hash}
                            onClick={() => setConfirmOp(null)}
                          >
                            Cancel
                          </button>
                        </>
                      ) : (
                        <>
                          <button
                            type="button"
                            className="small"
                            disabled={opBusyHash === commit.hash}
                            onClick={() => setConfirmOp({ hash: commit.hash, kind: "revert" })}
                            title="Create a new commit that undoes this commit"
                          >
                            Revert
                          </button>
                          <button
                            type="button"
                            className="small"
                            disabled={opBusyHash === commit.hash}
                            onClick={() => setConfirmOp({ hash: commit.hash, kind: "cherry-pick" })}
                            title="Copy this commit onto the current branch"
                          >
                            Cherry-pick
                          </button>
                          {opBusyHash === commit.hash && <span className="hint">Working…</span>}
                        </>
                      )}
                    </div>
                  </>
                )}
              </li>
            );
          })}
        </ul>
      )}
    </section>
  );
}
