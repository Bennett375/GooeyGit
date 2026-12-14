import { useState } from "react";
import DiffView from "./DiffView";
import Icon from "./Icon";
import {
  createCommit,
  discardChanges,
  getDiff,
  stageFiles,
  stashPop,
  stashPush,
  unstageFiles,
} from "../lib/api";
import type { RepoPath, RunAction } from "./types";
import type { RepoStatus, StashEntry } from "../types";

interface ChangesPanelProps {
  repoPath: RepoPath;
  status: RepoStatus;
  stashes: StashEntry[];
  busy: boolean;
  run: RunAction;
  onError: (message: string | null) => void;
  onOpenBranches?: () => void;
}

type FileGroup = "staged" | "unstaged" | "untracked" | "conflicted";

interface DiffSelection {
  file: string;
  group: FileGroup;
}

const GROUP_LABELS: Record<FileGroup, string> = {
  staged: "Staged — ready to commit",
  unstaged: "Modified, not staged",
  untracked: "Untracked (new files)",
  conflicted: "Conflicted",
};

export default function ChangesPanel({
  repoPath,
  status,
  stashes,
  busy,
  run,
  onError,
  onOpenBranches,
}: ChangesPanelProps) {
  const [commitMessage, setCommitMessage] = useState("");
  const [stashMessage, setStashMessage] = useState("");
  const [selection, setSelection] = useState<DiffSelection | null>(null);
  const [diffText, setDiffText] = useState<string | null>(null);
  const [diffLoading, setDiffLoading] = useState(false);

  const hasTrackedChanges = status.staged.length > 0 || status.unstaged.length > 0;
  const canCommit =
    !busy &&
    status.staged.length > 0 &&
    status.conflicted.length === 0 &&
    !status.mergeInProgress &&
    commitMessage.trim().length > 0;
  const totalChanges =
    status.staged.length +
    status.unstaged.length +
    status.untracked.length +
    status.conflicted.length;

  async function selectFile(file: string, group: FileGroup) {
    setSelection({ file, group });
    setDiffText(null);
    if (group === "conflicted") {
      return; // detail pane explains; no diff load for conflicted files
    }
    setDiffLoading(true);
    onError(null);
    try {
      setDiffText(await getDiff(repoPath, group === "staged", file));
    } catch (e) {
      onError(e instanceof Error ? e.message : String(e));
    } finally {
      setDiffLoading(false);
    }
  }

  function afterAction(action: () => Promise<string>) {
    setSelection(null);
    setDiffText(null);
    return run(action);
  }

  function confirmDiscard(files: string[], untracked: boolean): boolean {
    return window.confirm(
      untracked
        ? `Delete ${files.join(", ")}? Untracked files are deleted permanently — this cannot be undone.`
        : `Discard changes to ${files.join(", ")}? Your edits to these files will be lost. This cannot be undone.`,
    );
  }

  function renderGroup(
    group: FileGroup,
    files: string[],
    bulkLabel: string | null,
    onBulk: (() => void) | null,
  ) {
    if (files.length === 0) return null;
    return (
      <div className="file-group" key={group}>
        <h4>
          {GROUP_LABELS[group]} <span className="count">{files.length}</span>
          {bulkLabel && onBulk && (
            <button type="button" className="small" disabled={busy} onClick={onBulk}>
              {bulkLabel}
            </button>
          )}
        </h4>
        <div className="change-rows">
          {files.map((f) => (
            <button
              key={f}
              type="button"
              className={`change-row${
                selection?.file === f && selection?.group === group ? " selected" : ""
              }`}
              onClick={() => void selectFile(f, group)}
              title={f}
            >
              <span className={`state-dot ${group}`} aria-hidden="true" />
              <span className="change-row-name">{f}</span>
            </button>
          ))}
        </div>
      </div>
    );
  }

  function renderDetailActions() {
    if (!selection) return null;
    const { file, group } = selection;
    if (group === "staged") {
      return (
        <button
          type="button"
          className="small"
          disabled={busy}
          onClick={() => void afterAction(() => unstageFiles(repoPath, [file]))}
        >
          Unstage
        </button>
      );
    }
    if (group === "unstaged" || group === "untracked") {
      const untracked = group === "untracked";
      return (
        <>
          <button
            type="button"
            className="small primary"
            disabled={busy}
            onClick={() => void afterAction(() => stageFiles(repoPath, [file]))}
          >
            Stage
          </button>
          <button
            type="button"
            className="small danger"
            disabled={busy}
            onClick={() => {
              if (confirmDiscard([file], untracked)) {
                void afterAction(() => discardChanges(repoPath, [file]));
              }
            }}
          >
            {untracked ? "Delete" : "Discard"}
          </button>
        </>
      );
    }
    return null;
  }

  return (
    <section className="card">
      <div className="card-head">
        <h3>Changes</h3>
        <span className="hint">
          {status.isClean && !status.mergeInProgress
            ? "working tree clean"
            : `${totalChanges} changed file${totalChanges === 1 ? "" : "s"}`}
        </span>
      </div>

      {status.isClean && !status.mergeInProgress ? (
        <p className="hint">
          Nothing to commit — the working tree is clean. New or edited files will show up here.
        </p>
      ) : (
        <div className="changes-layout">
          <div className="file-list-pane">
            {renderGroup("conflicted", status.conflicted, null, null)}
            {renderGroup("staged", status.staged, "Unstage all", () =>
              void afterAction(() => unstageFiles(repoPath, status.staged)),
            )}
            {renderGroup("unstaged", status.unstaged, "Stage all", () =>
              void afterAction(() => stageFiles(repoPath, status.unstaged)),
            )}
            {renderGroup("untracked", status.untracked, "Stage all", () =>
              void afterAction(() => stageFiles(repoPath, status.untracked)),
            )}
          </div>

          <div className="diff-pane">
            {selection ? (
              <>
                <div className="diff-pane-head">
                  <span className="diff-pane-title">
                    <span className="mono">{selection.file}</span>
                    <span className="badge">
                      {selection.group === "staged"
                        ? "staged version"
                        : selection.group === "untracked"
                          ? "untracked"
                          : selection.group === "conflicted"
                            ? "conflicted"
                            : "working tree"}
                    </span>
                  </span>
                  <span className="row gap">{renderDetailActions()}</span>
                </div>
                {selection.group === "conflicted" ? (
                  <div className="diff-pane-empty">
                    <p className="hint">
                      This file has unresolved merge conflicts. Resolve it with “Keep mine /
                      Keep theirs” or the merge editor in the Branches &amp; Merge tab.
                    </p>
                    {onOpenBranches && (
                      <button type="button" className="small primary" onClick={onOpenBranches}>
                        Go to Branches &amp; Merge →
                      </button>
                    )}
                  </div>
                ) : diffLoading ? (
                  <p className="hint">Loading diff…</p>
                ) : diffText ? (
                  <DiffView text={diffText} />
                ) : (
                  <p className="hint">No diff available.</p>
                )}
              </>
            ) : (
              <div className="diff-pane-empty">
                <p className="hint">
                  ← Select a file on the left to see its diff and staging actions here.
                </p>
              </div>
            )}
          </div>
        </div>
      )}

      <div className="commit-bar">
        <div className="commit-bar-main">
          <label htmlFor="commit-message">Commit message</label>
          <textarea
            id="commit-message"
            rows={2}
            value={commitMessage}
            onChange={(e) => setCommitMessage(e.target.value)}
            placeholder="Describe what changed, e.g. “Add login form validation”"
            disabled={status.mergeInProgress}
          />
        </div>
        <div className="commit-bar-side">
          <button
            type="button"
            className="primary"
            disabled={!canCommit}
            onClick={async () => {
              const ok = await afterAction(() => createCommit(repoPath, commitMessage));
              if (ok) setCommitMessage("");
            }}
          >
            <Icon name="check" size={15} /> Commit staged changes
          </button>
          <span className="hint">
            {status.mergeInProgress
              ? "Finish the merge in Branches & Merge instead."
              : status.staged.length === 0
                ? "Stage at least one file to enable committing."
                : `${status.staged.length} file(s) will be included.`}
          </span>
        </div>
      </div>

      <details className="stash-details">
        <summary>
          Shelve changes (stash)
          {stashes.length > 0 && <span className="count">{stashes.length} stashed</span>}
        </summary>
        <div className="stash-details-body">
          <div className="row gap">
            <input
              value={stashMessage}
              onChange={(e) => setStashMessage(e.target.value)}
              placeholder="Optional stash label, e.g. “wip: settings page”"
              aria-label="Stash label"
            />
            <button
              type="button"
              disabled={busy || !hasTrackedChanges || status.mergeInProgress}
              onClick={async () => {
                const ok = await afterAction(() => stashPush(repoPath, stashMessage || null));
                if (ok) setStashMessage("");
              }}
            >
              Stash changes
            </button>
          </div>
          <p className="hint">
            Stashing tidies the working tree without committing — handy before switching branches
            or merging. Untracked files are not stashed.
          </p>
          {stashes.length > 0 ? (
            <ul className="stash-list">
              {stashes.map((entry) => (
                <li key={entry.label}>
                  <span className="mono">{entry.label}</span>
                  <span className="stash-message">{entry.message}</span>
                  <button
                    type="button"
                    className="small"
                    disabled={busy}
                    onClick={() => void run(() => stashPop(repoPath, entry.label))}
                  >
                    Pop
                  </button>
                </li>
              ))}
            </ul>
          ) : (
            <p className="hint">No stashed changes.</p>
          )}
        </div>
      </details>
    </section>
  );
}
