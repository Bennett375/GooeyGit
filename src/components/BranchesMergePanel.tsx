import { useEffect, useRef, useState } from "react";
import {
  abortMerge,
  abortOperation,
  abortRebase,
  continueMerge,
  continueOperation,
  continueRebase,
  createBranch,
  deleteBranch,
  mergeBranch,
  previewMerge,
  previewRebase,
  rebaseBranch,
  resolveConflict,
  superviseMerge,
  switchBranch,
} from "../lib/api";
import type { RunAction } from "./types";
import ConflictEditor from "./ConflictEditor";
import Icon from "./Icon";
import type {
  AgentSupervision,
  BranchInfo,
  ConflictSide,
  MergeOutcome,
  MergePreview,
  MergeStrategy,
  OpOutcome,
  RebasePreview,
  RepoStatus,
} from "../types";

interface BranchesMergePanelProps {
  repoPath: string;
  status: RepoStatus;
  branches: BranchInfo[];
  busy: boolean;
  run: RunAction;
  onRefresh: () => Promise<void>;
  onNotice: (message: string | null) => void;
  onError: (message: string | null) => void;
  /** Conflict currently open in the editor (owned by RepoDetail so the
   *  Agent tab can open it with an agent proposal pre-filled). */
  editing: { file: string; initialOverride?: string | null } | null;
  onOpenEditor: (file: string, initialOverride?: string) => void;
  onCloseEditor: () => void;
}

const STRATEGIES: { value: MergeStrategy; title: string; text: string }[] = [
  {
    value: "merge",
    title: "Merge commit (recommended)",
    text: "Bring the other branch in and record that it happened. Fast-forwards automatically when possible.",
  },
  {
    value: "no-ff",
    title: "Always create a merge commit",
    text: "Even when a fast-forward would do, keep a visible “these branches came together here” commit.",
  },
  {
    value: "ff-only",
    title: "Fast-forward only",
    text: "Move the branch pointer forward — never create a merge commit. Fails safely if the branches diverged.",
  },
  {
    value: "squash",
    title: "Squash into one commit",
    text: "Fold all of the other branch's commits into a single new commit, which you then write yourself.",
  },
];

const OUTCOME_TITLES: Record<string, string> = {
  merged: "Merged",
  fast_forward: "Fast-forwarded",
  already_up_to_date: "Already up to date",
  squash: "Squashed — review & commit",
  conflicts: "Conflicts need your attention",
};

export default function BranchesMergePanel({
  repoPath,
  status,
  branches,
  busy,
  run,
  onRefresh,
  onNotice,
  onError,
  editing,
  onOpenEditor,
  onCloseEditor,
}: BranchesMergePanelProps) {
  const currentBranch = status.branch ?? branches.find((b) => b.isCurrent)?.name ?? null;
  const mergeCandidates = branches.filter((b) => b.name !== currentBranch);

  const [newBranch, setNewBranch] = useState("");
  const [switchToNew, setSwitchToNew] = useState(true);
  const [forceDelete, setForceDelete] = useState(false);

  const [mergeSource, setMergeSource] = useState("");
  const [strategy, setStrategy] = useState<MergeStrategy>("merge");
  const [preview, setPreview] = useState<MergePreview | null>(null);
  const [previewBusy, setPreviewBusy] = useState(false);
  const [outcome, setOutcome] = useState<MergeOutcome | null>(null);
  const [supervision, setSupervision] = useState<AgentSupervision | null>(null);
  const [supervising, setSupervising] = useState(false);
  const [rebaseSourceSel, setRebaseSourceSel] = useState("");
  const [rebaseOntoSel, setRebaseOntoSel] = useState("");
  const [rebasePreview, setRebasePreview] = useState<RebasePreview | null>(null);
  const [rebasePreviewBusy, setRebasePreviewBusy] = useState(false);
  const [rebaseOutcome, setRebaseOutcome] = useState<OpOutcome | null>(null);
  const [confirmRebase, setConfirmRebase] = useState(false);
  const mergeSectionRef = useRef<HTMLElement | null>(null);

  // Keep the merge source valid as branches change (create/switch/delete).
  useEffect(() => {
    if (!mergeCandidates.some((b) => b.name === mergeSource)) {
      setMergeSource(mergeCandidates[0]?.name ?? "");
      setPreview(null);
      setOutcome(null);
    }
    // mergeCandidates is derived every render; keying on names is enough.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [branches.map((b) => b.name).join(","), currentBranch]);

  // Once a conflicted merge is completed/aborted, its outcome banner is stale.
  useEffect(() => {
    if (!status.mergeInProgress && outcome?.status === "conflicts") {
      setOutcome(null);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [status.mergeInProgress]);

  async function loadPreview(source: string) {
    if (!source) {
      setPreview(null);
      return;
    }
    setPreviewBusy(true);
    setSupervision(null);
    onError(null);
    try {
      setPreview(await previewMerge(repoPath, source));
    } catch (e) {
      setPreview(null);
      onError(e instanceof Error ? e.message : String(e));
    } finally {
      setPreviewBusy(false);
    }
  }

  async function executeMerge(withStrategy: MergeStrategy) {
    if (!preview) return;
    onError(null);
    setSupervision(null);
    const result = await mergeBranch(repoPath, preview.source, withStrategy).catch((e) => {
      onError(e instanceof Error ? e.message : String(e));
      return null;
    });
    if (result) {
      setOutcome(result);
      // Refresh through the shared runner with a no-op action so status,
      // branches and history reload — but keep our outcome card visible.
      await run(async () => "");
      setOutcome(result);
    }
  }

  async function supervise() {
    if (!preview) return;
    setSupervising(true);
    onError(null);
    try {
      setSupervision(await superviseMerge(repoPath, preview.source));
    } catch (e) {
      onError(e instanceof Error ? e.message : String(e));
    } finally {
      setSupervising(false);
    }
  }

  async function loadRebasePreview(source: string, onto: string) {
    if (!source || !onto) {
      setRebasePreview(null);
      return;
    }
    setRebasePreviewBusy(true);
    setRebaseOutcome(null);
    onError(null);
    try {
      setRebasePreview(await previewRebase(repoPath, source, onto));
    } catch (e) {
      setRebasePreview(null);
      onError(e instanceof Error ? e.message : String(e));
    } finally {
      setRebasePreviewBusy(false);
    }
  }

  async function executeRebase() {
    if (!rebasePreview) return;
    setConfirmRebase(false);
    onError(null);
    const result = await rebaseBranch(repoPath, rebasePreview.source, rebasePreview.onto).catch(
      (e) => {
        onError(e instanceof Error ? e.message : String(e));
        return null;
      },
    );
    if (result) {
      setRebaseOutcome(result);
      await run(async () => "");
      setRebaseOutcome(result);
    }
  }

  async function continueRebaseAction() {
    onError(null);
    const result = await continueRebase(repoPath).catch((e) => {
      onError(e instanceof Error ? e.message : String(e));
      return null;
    });
    if (result) {
      setRebaseOutcome(result);
      await run(async () => "");
      setRebaseOutcome(result);
    }
  }

  function pickSide(file: string, side: ConflictSide) {
    void run(() => resolveConflict(repoPath, file, side));
  }

  const mergingFrom = status.mergingFrom ?? "the other branch";
  const mergeBlocked = !preview || previewBusy || busy || (!!preview.blockedReason && !preview.alreadyUpToDate);

  // Rebase composer defaults: rebase the current branch onto `main` when
  // available, otherwise the first other local branch.
  const rebaseSource =
    rebaseSourceSel && branches.some((b) => b.name === rebaseSourceSel)
      ? rebaseSourceSel
      : (currentBranch ?? "");
  const rebaseOntoDefault =
    branches.find((b) => !b.isRemote && b.name === "main" && b.name !== rebaseSource)?.name ??
    branches.find((b) => !b.isRemote && b.name !== rebaseSource)?.name ??
    mergeCandidates.find((b) => b.name !== rebaseSource)?.name ??
    "";
  const rebaseOnto =
    rebaseOntoSel &&
    rebaseOntoSel !== rebaseSource &&
    branches.some((b) => b.name === rebaseOntoSel)
      ? rebaseOntoSel
      : rebaseOntoDefault;
  const rebaseBlocked =
    !rebasePreview ||
    rebasePreviewBusy ||
    busy ||
    (!!rebasePreview.blockedReason && !rebasePreview.alreadyUpToDate);

  return (
    <>
      {status.mergeInProgress ? (
        <section className="card conflict-card" aria-label="Merge in progress">
          <h3><Icon name="alert" size={18} /> Merge in progress: {mergingFrom} → {currentBranch ?? "current branch"}</h3>
          {status.conflicted.length > 0 ? (
            <>
              <p className="hint">
                Both branches changed these files differently. For each one, choose which version
                to keep — <strong>mine</strong> is your current branch ({currentBranch}),{" "}
                <strong>theirs</strong> is {mergingFrom}. Or open the merge editor to pick a
                version per conflicted section and fine-tune the result yourself.
              </p>
              <ul className="conflict-list">
                {status.conflicted.map((file) => (
                  <li key={file}>
                    <span className="file-name-static mono">{file}</span>
                    <span className="row gap">
                      <button
                        type="button"
                        className="small primary"
                        disabled={busy}
                        onClick={() => onOpenEditor(file)}
                      >
                        <Icon name="pencil" size={14} /> Edit merged result…
                      </button>
                      <button
                        type="button"
                        className="small"
                        disabled={busy}
                        onClick={() => pickSide(file, "ours")}
                      >
                        Keep mine ({currentBranch})
                      </button>
                      <button
                        type="button"
                        className="small"
                        disabled={busy}
                        onClick={() => pickSide(file, "theirs")}
                      >
                        Keep theirs ({mergingFrom})
                      </button>
                    </span>
                  </li>
                ))}
              </ul>
            </>
          ) : (
            <p className="hint">
              All conflicts are resolved and staged. Complete the merge to record it in history.
            </p>
          )}
          <div className="row gap">
            <button
              type="button"
              className="primary"
              disabled={busy || status.conflicted.length > 0}
              onClick={() => void run(continueMerge.bind(null, repoPath))}
            >
              <Icon name="check" size={15} /> Complete merge
            </button>
            <button
              type="button"
              className="danger-outline"
              disabled={busy}
              onClick={() => {
                if (window.confirm("Abort this merge? Your branch returns to exactly how it was before you started merging.")) {
                  void run(() => abortMerge(repoPath));
                }
              }}
            >
              Abort merge
            </button>
          </div>
        </section>
      ) : status.operation === "rebase" ? (
        <section className="card conflict-card" aria-label="Rebase in progress">
          <h3><Icon name="refresh" size={18} /> Rebase in progress</h3>
          <p className="hint">
            <strong>Ours/theirs are flipped during a rebase:</strong> <strong>ours</strong> is the
            branch you are rebasing <em>onto</em>, <strong>theirs</strong> is your commit being
            replayed. (In a merge, ours is your current branch.)
          </p>
          {status.conflicted.length > 0 ? (
            <ul className="conflict-list">
              {status.conflicted.map((file) => (
                <li key={file}>
                  <span className="file-name-static mono">{file}</span>
                  <span className="row gap">
                    <button
                      type="button"
                      className="small primary"
                      disabled={busy}
                      onClick={() => onOpenEditor(file)}
                    >
                      <Icon name="pencil" size={14} /> Edit merged result…
                    </button>
                    <button
                      type="button"
                      className="small"
                      disabled={busy}
                      onClick={() => pickSide(file, "ours")}
                    >
                      Keep onto version (ours)
                    </button>
                    <button
                      type="button"
                      className="small"
                      disabled={busy}
                      onClick={() => pickSide(file, "theirs")}
                    >
                      Keep my commit (theirs)
                    </button>
                  </span>
                </li>
              ))}
            </ul>
          ) : (
            <p className="hint">
              All conflicts are resolved and staged. Continue the rebase to replay the remaining
              commits.
            </p>
          )}
          <div className="row gap">
            <button
              type="button"
              className="primary"
              disabled={busy || status.conflicted.length > 0}
              onClick={() => void continueRebaseAction()}
            >
              <Icon name="check" size={15} /> Continue rebase
            </button>
            <button
              type="button"
              className="danger-outline"
              disabled={busy}
              onClick={() => {
                if (window.confirm("Abort this rebase? Your branch returns to exactly how it was before the rebase.")) {
                  void run(() => abortRebase(repoPath));
                }
              }}
            >
              Abort rebase
            </button>
          </div>
        </section>
      ) : status.operation ? (
        <section className="card warn-card" aria-label="Operation in progress">
          <h3><Icon name="alert" size={18} /> A {status.operation} is in progress</h3>
          <p className="hint">
            GooeyGit spotted an unfinished {status.operation} (probably started in a terminal).
            Resolve any conflicts below (or in your terminal), then continue or abort — the
            conflict editor works here too.
          </p>
          {status.conflicted.length > 0 && (
            <>
              <ul className="conflict-list">
                {status.conflicted.map((file) => (
                  <li key={file}>
                    <span className="file-name-static mono">{file}</span>
                    <button
                      type="button"
                      className="small primary"
                      disabled={busy}
                      onClick={() => onOpenEditor(file)}
                    >
                      <Icon name="pencil" size={14} /> Edit…
                    </button>
                  </li>
                ))}
              </ul>
            </>
          )}
          <div className="row gap">
            <button
              type="button"
              className="small primary"
              disabled={busy || status.conflicted.length > 0}
              onClick={() => void run(() => continueOperation(repoPath))}
            >
              <Icon name="check" size={14} /> Continue {status.operation}
            </button>
            <button
              type="button"
              className="small danger-outline"
              disabled={busy}
              onClick={() => {
                if (window.confirm(`Abort this ${status.operation}? The repository returns to how it was before it started.`)) {
                  void run(() => abortOperation(repoPath));
                }
              }}
            >
              Abort {status.operation}
            </button>
          </div>
        </section>
      ) : null}

      <section className="card">
        <h3>Branches</h3>
        {branches.length === 0 ? (
          <p className="hint">No branches yet — this repository has no commits so far.</p>
        ) : (
          <ul className="branch-list">
            {branches.map((branch) => (
              <li key={branch.name} className={branch.isCurrent ? "current" : ""}>
                <span className="branch-main">
                  <strong>{branch.isCurrent ? "● " : ""}{branch.name}</strong>
                  {branch.isRemote && <span className="badge">remote</span>}
                  {branch.mergedIntoCurrent && <span className="badge ok">merged</span>}
                  {branch.tracking && <span className="badge">{branch.tracking}</span>}
                  {branch.shortHash && <span className="mono dim">{branch.shortHash}</span>}
                </span>
                <span className="branch-subject">
                  {branch.upstream && <>tracks {branch.upstream} · </>}
                  {branch.lastCommitSubject ?? ""}
                </span>
                <span className="row gap branch-actions">
                  {!branch.isCurrent && !branch.isRemote && (
                    <button
                      type="button"
                      className="small"
                      disabled={busy}
                      onClick={() => void run(() => switchBranch(repoPath, branch.name))}
                    >
                      Switch
                    </button>
                  )}
                  {!branch.isCurrent && (
                    <button
                      type="button"
                      className="small"
                      disabled={busy}
                      onClick={() => {
                        setMergeSource(branch.name);
                        setOutcome(null);
                        void loadPreview(branch.name);
                        mergeSectionRef.current?.scrollIntoView({ behavior: "smooth", block: "start" });
                      }}
                    >
                      Merge into {currentBranch}…
                    </button>
                  )}
                  {!branch.isRemote && !branch.isCurrent && (
                    <button
                      type="button"
                      className="small danger"
                      disabled={busy}
                      onClick={() => {
                        const sure =
                          forceDelete || branch.mergedIntoCurrent ||
                          window.confirm(
                            `Delete branch “${branch.name}”? It is not fully merged into ${currentBranch ?? "here"} yet, so git will refuse unless you tick “force delete”.`,
                          );
                        if (sure) void run(() => deleteBranch(repoPath, branch.name, forceDelete));
                      }}
                    >
                      Delete
                    </button>
                  )}
                </span>
              </li>
            ))}
          </ul>
        )}

        <div className="create-branch">
          <input
            value={newBranch}
            onChange={(e) => setNewBranch(e.target.value)}
            placeholder="New branch name, e.g. feature/search"
            aria-label="New branch name"
          />
          <label className="checkbox-label">
            <input
              type="checkbox"
              checked={switchToNew}
              onChange={(e) => setSwitchToNew(e.target.checked)}
            />
            switch to it
          </label>
          <button
            type="button"
            disabled={busy || !newBranch.trim()}
            onClick={async () => {
              const ok = await run(() => createBranch(repoPath, newBranch.trim(), switchToNew));
              if (ok) setNewBranch("");
            }}
          >
            + Create branch
          </button>
        </div>
        <label className="checkbox-label">
          <input
            type="checkbox"
            checked={forceDelete}
            onChange={(e) => setForceDelete(e.target.checked)}
          />
          force-delete unmerged branches (discards their unique commits!)
        </label>
      </section>

      <section className="card" ref={mergeSectionRef}>
        <h3>Merge a branch into {currentBranch ?? "current"}</h3>

        <div className="row gap merge-picker">
          <label htmlFor="merge-source">Bring in</label>
          <select
            id="merge-source"
            value={mergeSource}
            onChange={(e) => {
              setMergeSource(e.target.value);
              setOutcome(null);
              void loadPreview(e.target.value);
            }}
            disabled={mergeCandidates.length === 0}
          >
            {mergeCandidates.map((b) => (
              <option key={b.name} value={b.name}>
                {b.name}
                {b.isRemote ? " (remote)" : ""}
                {b.mergedIntoCurrent ? " — already merged" : ""}
              </option>
            ))}
          </select>
          <button
            type="button"
            disabled={!mergeSource || previewBusy}
            onClick={() => void loadPreview(mergeSource)}
          >
            {previewBusy ? "Previewing…" : "Preview merge"}
          </button>
        </div>

        {!preview && mergeSource && (
          <p className="hint">Preview shows exactly what would happen — nothing changes until you merge.</p>
        )}
        {!mergeSource && <p className="hint">Create another branch first, then merge it in here.</p>}

        {preview && (
          <div className="merge-preview">
            <p>
              <strong>{preview.source}</strong> → <strong>{preview.target}</strong>:{" "}
              {preview.alreadyUpToDate ? (
                <>already up to date — nothing to do.</>
              ) : (
                <>
                  {preview.commitsAhead} commit(s) would come in
                  {preview.commitsBehind > 0 && <>; {preview.commitsBehind} commit(s) on {preview.target} are not in {preview.source} yet</>}
                  {preview.fastForwardPossible ? " · this can fast-forward (no merge commit needed)" : " · branches diverged, so this needs a merge commit"}.
                </>
              )}
            </p>
            {(preview.commits.length > 0 || preview.filesChanged.length > 0) && (
              <details className="preview-details">
                <summary>
                  Commits ({preview.commits.length}) &amp; files ({preview.filesChanged.length})
                </summary>
                {preview.commits.length > 0 && (
                  <ul className="preview-commits">
                    {preview.commits.map((c) => (
                      <li key={c.hash}>
                        <span className="mono dim">{c.shortHash}</span> {c.subject}
                      </li>
                    ))}
                  </ul>
                )}
                {preview.filesChanged.length > 0 && (
                  <p className="hint">
                    Files touched: {preview.filesChanged.join(", ")}
                  </p>
                )}
              </details>
            )}
            {preview.predictedConflicts.length > 0 && (
              <p className="hint predicted-conflicts">
                <Icon name="alert" size={13} /> Likely conflicts in:{" "}
                {preview.predictedConflicts.join(", ")}
              </p>
            )}
            {preview.blockedReason && (
              <div className="banner warn">{preview.blockedReason}</div>
            )}
          </div>
        )}

        <div className="row gap merge-picker">
          <label htmlFor="merge-strategy">Strategy</label>
          <select
            id="merge-strategy"
            value={strategy}
            onChange={(e) => setStrategy(e.target.value as MergeStrategy)}
          >
            {STRATEGIES.map((s) => (
              <option key={s.value} value={s.value}>
                {s.title}
              </option>
            ))}
          </select>
        </div>
        <p className="hint strategy-hint">
          {STRATEGIES.find((s) => s.value === strategy)?.text}
        </p>

        <div className="row gap">
          <button
            type="button"
            disabled={mergeBlocked || supervising}
            onClick={() => void supervise()}
            title="Ask the configured agent (Agent tab) to review this preview and recommend a strategy. Uses your saved merge instructions. Nothing merges until you confirm."
          >
            <Icon name="bot" size={15} />{" "}
            {supervising ? "Agent is supervising…" : "Use agent to supervise merge"}
          </button>
          <button
            type="button"
            className="primary"
            disabled={mergeBlocked}
            onClick={() => void executeMerge(strategy)}
          >
            <Icon name="branch" size={15} /> Merge {preview?.source ?? mergeSource} into {currentBranch}
          </button>
          {preview?.blockedReason && !preview.alreadyUpToDate && (
            <span className="hint">Resolve the note above to enable merging.</span>
          )}
        </div>

        {supervision && (
          <div className="supervision-card" role="status">
            <header className="hunk-header">
              <strong>
                <Icon name="bot" size={16} /> Agent supervision
              </strong>
              <span className="badge">
                recommends:{" "}
                {STRATEGIES.find((s) => s.value === supervision.recommendedStrategy)?.title ??
                  supervision.recommendedStrategy}
              </span>
            </header>
            <p className="review-explanation">{supervision.summary}</p>
            {supervision.risks.length > 0 && (
              <ul className="supervision-risks">
                {supervision.risks.map((risk, i) => (
                  <li key={i}>{risk}</li>
                ))}
              </ul>
            )}
            {supervision.predictedConflicts.length > 0 && (
              <p className="hint predicted-conflicts">
                <Icon name="alert" size={13} /> Likely conflicts in:{" "}
                {supervision.predictedConflicts.join(", ")}
              </p>
            )}
            <div className="row gap review-actions">
              <button
                type="button"
                className="small primary"
                disabled={busy}
                onClick={() =>
                  void executeMerge(supervision.recommendedStrategy as MergeStrategy)
                }
              >
                <Icon name="branch" size={14} /> Merge using agent recommendation
              </button>
              <button type="button" className="small" onClick={() => setSupervision(null)}>
                Dismiss
              </button>
            </div>
            <p className="hint">
              Supervision only recommends — nothing merges until you click. It used the preview
              above plus your merge instructions from the Agent tab.
            </p>
          </div>
        )}

        {outcome && (
          <div className={`banner ${outcome.status === "conflicts" ? "warn" : "notice"}`} role="status">
            <strong>{OUTCOME_TITLES[outcome.status] ?? outcome.status}:</strong> {outcome.message}
            {outcome.status === "conflicts" && (
              <> Use “Edit merged result…”, or the “Keep mine / Keep theirs” buttons, in the merge panel at the top.</>
            )}
          </div>
        )}
      </section>

      <section className="card">
        <h3><Icon name="refresh" size={18} /> Rebase a branch</h3>
        <p className="hint">
          Replay one branch’s commits on top of another for a linear history (no merge commit).
          If conflicts appear, remember: during a rebase <strong>ours</strong> is the onto branch
          and <strong>theirs</strong> is your commit being replayed — the opposite of a merge.
        </p>
        <div className="row gap merge-picker">
          <label htmlFor="rebase-source">Rebase</label>
          <select
            id="rebase-source"
            value={rebaseSource}
            onChange={(e) => {
              const next = e.target.value;
              setRebaseSourceSel(next);
              setConfirmRebase(false);
              void loadRebasePreview(next, rebaseOnto);
            }}
            disabled={branches.filter((b) => !b.isRemote).length === 0}
          >
            {branches
              .filter((b) => !b.isRemote)
              .map((b) => (
                <option key={b.name} value={b.name}>
                  {b.name}
                  {b.isCurrent ? " (current)" : ""}
                </option>
              ))}
          </select>
          <label htmlFor="rebase-onto">onto</label>
          <select
            id="rebase-onto"
            value={rebaseOnto}
            onChange={(e) => {
              const next = e.target.value;
              setRebaseOntoSel(next);
              setConfirmRebase(false);
              void loadRebasePreview(rebaseSource, next);
            }}
            disabled={!rebaseOnto}
          >
            {branches
              .filter((b) => b.name !== rebaseSource)
              .map((b) => (
                <option key={b.name} value={b.name}>
                  {b.name}
                  {b.isRemote ? " (remote)" : ""}
                </option>
              ))}
          </select>
          <button
            type="button"
            disabled={!rebaseSource || !rebaseOnto || rebasePreviewBusy}
            onClick={() => void loadRebasePreview(rebaseSource, rebaseOnto)}
          >
            {rebasePreviewBusy ? "Previewing…" : "Preview rebase"}
          </button>
        </div>

        {rebasePreview && (
          <div className="merge-preview">
            <p>
              <strong>{rebasePreview.source}</strong> onto <strong>{rebasePreview.onto}</strong>:{" "}
              {rebasePreview.alreadyUpToDate ? (
                <>already up to date — nothing to replay.</>
              ) : (
                <>{rebasePreview.commitsToReplay} commit(s) would replay on top.</>
              )}
            </p>
            {rebasePreview.predictedConflicts.length > 0 && (
              <p className="hint predicted-conflicts">
                <Icon name="alert" size={13} /> Likely conflicts in:{" "}
                {rebasePreview.predictedConflicts.join(", ")}
              </p>
            )}
            {(rebasePreview.commits.length > 0 || rebasePreview.filesChanged.length > 0) && (
              <details className="preview-details">
                <summary>
                  Commits ({rebasePreview.commits.length}) &amp; files ({rebasePreview.filesChanged.length})
                </summary>
                {rebasePreview.commits.length > 0 && (
                  <ul className="preview-commits">
                    {rebasePreview.commits.map((c) => (
                      <li key={c.hash}>
                        <span className="mono dim">{c.shortHash}</span> {c.subject}
                      </li>
                    ))}
                  </ul>
                )}
                {rebasePreview.filesChanged.length > 0 && (
                  <p className="hint">Files touched: {rebasePreview.filesChanged.join(", ")}</p>
                )}
              </details>
            )}
            {rebasePreview.blockedReason && (
              <div className="banner warn">{rebasePreview.blockedReason}</div>
            )}
          </div>
        )}

        <div className="row gap">
          {confirmRebase ? (
            <>
              <span className="hint">
                Rebasing {rebaseSource} switches you to that branch and rewrites its commits.
                Continue?
              </span>
              <button type="button" className="small danger" disabled={busy} onClick={() => void executeRebase()}>
                Confirm rebase
              </button>
              <button type="button" className="small" onClick={() => setConfirmRebase(false)}>
                Cancel
              </button>
            </>
          ) : (
            <button
              type="button"
              className="primary"
              disabled={rebaseBlocked}
              onClick={() => {
                if (rebaseSource !== currentBranch) {
                  setConfirmRebase(true);
                } else {
                  void executeRebase();
                }
              }}
            >
              <Icon name="refresh" size={15} /> Rebase {rebasePreview?.source ?? rebaseSource} onto{" "}
              {rebasePreview?.onto ?? rebaseOnto}
            </button>
          )}
          {rebasePreview?.blockedReason && !rebasePreview.alreadyUpToDate && (
            <span className="hint">Resolve the note above to enable rebasing.</span>
          )}
        </div>

        {rebaseOutcome && (
          <div
            className={`banner ${rebaseOutcome.status === "conflicts" ? "warn" : "notice"}`}
            role="status"
          >
            <strong>{rebaseOutcome.status === "conflicts" ? "Rebase stopped" : "Rebase"}:</strong>{" "}
            {rebaseOutcome.message}
            {rebaseOutcome.status === "conflicts" && (
              <> Use the rebase panel at the top — remember ours/theirs are flipped here.</>
            )}
          </div>
        )}
      </section>

      {editing && (
        <ConflictEditor
          key={`${editing.file}:${editing.initialOverride ? "agent" : "manual"}`}
          repoPath={repoPath}
          file={editing.file}
          currentBranch={currentBranch}
          rebaseMode={status.operation === "rebase"}
          initialOverride={editing.initialOverride ?? null}
          busy={busy}
          onRefresh={onRefresh}
          onNotice={onNotice}
          onClose={onCloseEditor}
        />
      )}
    </>
  );
}
