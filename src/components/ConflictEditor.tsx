import { useEffect, useMemo, useState } from "react";
import Icon from "./Icon";
import { getConflict, resolveConflictContent } from "../lib/api";
import type { ConflictFile, ConflictSide } from "../types";

interface ConflictEditorProps {
  repoPath: string;
  file: string;
  currentBranch: string | null;
  /** Optional agent-proposed merged content to start from. */
  initialOverride?: string | null;
  /** During a rebase, ours = onto branch and theirs = replayed commit. */
  rebaseMode?: boolean;
  busy: boolean;
  onRefresh: () => Promise<void>;
  onNotice: (message: string | null) => void;
  onClose: () => void;
}

type Segment =
  | { kind: "common"; lines: string[] }
  | {
      kind: "conflict";
      ours: string[];
      theirs: string[];
      oursLabel: string;
      theirsLabel: string;
      raw: string[];
    };

type Choice = ConflictSide | null;

/**
 * Split git's working-tree file (with markers) into common sections and
 * conflict hunks. Lines are split on \n (with \r stripped) — saving writes
 * LF endings, which git handles fine on every platform.
 */
function parseWorking(text: string): Segment[] {
  const lines = text.split("\n").map((l) => (l.endsWith("\r") ? l.slice(0, -1) : l));
  const segments: Segment[] = [];
  let common: string[] = [];
  let i = 0;
  const flushCommon = () => {
    if (common.length > 0) {
      segments.push({ kind: "common", lines: common });
      common = [];
    }
  };
  while (i < lines.length) {
    if (!lines[i].startsWith("<<<<<<<")) {
      common.push(lines[i]);
      i += 1;
      continue;
    }
    flushCommon();
    const oursLabel = lines[i].slice("<<<<<<<".length).trim();
    const raw = [lines[i]];
    i += 1;
    const ours: string[] = [];
    while (i < lines.length && !lines[i].startsWith("=======")) {
      ours.push(lines[i]);
      raw.push(lines[i]);
      i += 1;
    }
    if (i < lines.length) {
      raw.push(lines[i]); // the ======= separator
      i += 1;
    }
    const theirs: string[] = [];
    let theirsLabel = "";
    while (i < lines.length && !lines[i].startsWith(">>>>>>>")) {
      theirs.push(lines[i]);
      raw.push(lines[i]);
      i += 1;
    }
    if (i < lines.length) {
      theirsLabel = lines[i].slice(">>>>>>>".length).trim();
      raw.push(lines[i]);
      i += 1;
    }
    segments.push({ kind: "conflict", ours, theirs, oursLabel, theirsLabel, raw });
  }
  flushCommon();
  return segments;
}

function splitLines(text: string): string[] {
  return text.split("\n").map((l) => (l.endsWith("\r") ? l.slice(0, -1) : l));
}

/** Longest-common-subsequence alignment: base index -> other index. */
function lcsMatchMap(a: string[], b: string[]): Map<number, number> {
  const n = a.length;
  const m = b.length;
  const dp: number[][] = Array.from({ length: n + 1 }, () => new Array<number>(m + 1).fill(0));
  for (let i = n - 1; i >= 0; i--) {
    for (let j = m - 1; j >= 0; j--) {
      dp[i][j] = a[i] === b[j] ? dp[i + 1][j + 1] + 1 : Math.max(dp[i + 1][j], dp[i][j + 1]);
    }
  }
  const matches = new Map<number, number>();
  let i = 0;
  let j = 0;
  while (i < n && j < m) {
    if (a[i] === b[j]) {
      matches.set(i, j);
      i++;
      j++;
    } else if (dp[i + 1][j] >= dp[i][j + 1]) {
      i++;
    } else {
      j++;
    }
  }
  return matches;
}

type Region =
  | { kind: "common"; lines: string[] }
  | { kind: "conflict"; base: string[]; ours: string[]; theirs: string[] };

/**
 * Classic diff3 chunking: align base->ours and base->theirs by LCS, then
 * walk anchors (base lines matched in both). Regions where only one side
 * changed auto-resolve to that side; where both changed differently the
 * region is a conflict carrying all three versions — including the base
 * section the marker format doesn't provide. Returns null when any input
 * is too large for the quadratic alignment.
 */
function diff3Regions(base: string[], ours: string[], theirs: string[]): Region[] | null {
  if (base.length > 1500 || ours.length > 1500 || theirs.length > 1500) return null;
  const matchOurs = lcsMatchMap(base, ours);
  const matchTheirs = lcsMatchMap(base, theirs);
  const regions: Region[] = [];
  let common: string[] = [];
  const flushCommon = () => {
    if (common.length > 0) {
      regions.push({ kind: "common", lines: common });
      common = [];
    }
  };
  const sameLines = (x: string[], y: string[]) =>
    x.length === y.length && x.every((v, idx) => v === y[idx]);
  const emitRegion = (bSeg: string[], oSeg: string[], tSeg: string[]) => {
    if (sameLines(oSeg, tSeg)) {
      common.push(...oSeg);
      return;
    }
    if (sameLines(oSeg, bSeg)) {
      common.push(...tSeg);
      return;
    }
    if (sameLines(tSeg, bSeg)) {
      common.push(...oSeg);
      return;
    }
    flushCommon();
    regions.push({ kind: "conflict", base: bSeg, ours: oSeg, theirs: tSeg });
  };

  let bi = 0;
  let oi = 0;
  let ti = 0;
  while (bi < base.length) {
    let anchor = -1;
    for (let k = bi; k < base.length; k++) {
      const o = matchOurs.get(k);
      const t = matchTheirs.get(k);
      if (o !== undefined && t !== undefined && o >= oi && t >= ti) {
        anchor = k;
        break;
      }
    }
    if (anchor === -1) break;
    emitRegion(
      base.slice(bi, anchor),
      ours.slice(oi, matchOurs.get(anchor)!),
      theirs.slice(ti, matchTheirs.get(anchor)!),
    );
    common.push(base[anchor]);
    bi = anchor + 1;
    oi = matchOurs.get(anchor)! + 1;
    ti = matchTheirs.get(anchor)! + 1;
  }
  emitRegion(base.slice(bi), ours.slice(oi), theirs.slice(ti));
  flushCommon();
  return regions;
}

function assemble(segments: Segment[], choices: Choice[]): string {
  let hunk = 0;
  const lines: string[] = [];
  for (const segment of segments) {
    if (segment.kind === "common") {
      lines.push(...segment.lines);
    } else {
      const choice = choices[hunk];
      hunk += 1;
      if (choice === "ours") lines.push(...segment.ours);
      else if (choice === "theirs") lines.push(...segment.theirs);
      else lines.push(...segment.raw);
    }
  }
  return lines.join("\n");
}

export default function ConflictEditor({
  repoPath,
  file,
  currentBranch,
  initialOverride,
  rebaseMode,
  busy,
  onRefresh,
  onNotice,
  onClose,
}: ConflictEditorProps) {
  const [conflict, setConflict] = useState<ConflictFile | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [choices, setChoices] = useState<Choice[]>([]);
  const [override, setOverride] = useState<string | null>(null);
  const [saveError, setSaveError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    let cancelled = false;
    getConflict(repoPath, file)
      .then((loaded) => {
        if (cancelled) return;
        setConflict(loaded);
        const hunks = parseWorking(loaded.working).filter((s) => s.kind === "conflict").length;
        setChoices(Array<Choice>(hunks).fill(null));
        setOverride(initialOverride ?? null);
      })
      .catch((e) => {
        if (!cancelled) setLoadError(e instanceof Error ? e.message : String(e));
      });
    return () => {
      cancelled = true;
    };
  }, [repoPath, file, initialOverride]);

  const segments = useMemo(
    () => (conflict ? parseWorking(conflict.working) : []),
    [conflict],
  );
  const hunkCount = segments.filter((s) => s.kind === "conflict").length;
  // Base sections per hunk, derived by diff3 over the full stage contents.
  // Only shown when the alignment agrees with git's marker hunks.
  const baseRegions = useMemo(() => {
    if (!conflict?.baseAvailable) return null;
    return diff3Regions(
      splitLines(conflict.base),
      splitLines(conflict.ours),
      splitLines(conflict.theirs),
    );
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [conflict?.base, conflict?.ours, conflict?.theirs, conflict?.baseAvailable]);
  const conflictRegions = (baseRegions ?? []).filter(
    (r): r is Extract<Region, { kind: "conflict" }> => r.kind === "conflict",
  );
  const hasBasePanes = Boolean(
    conflict?.baseAvailable && baseRegions && hunkCount > 0 && conflictRegions.length === hunkCount,
  );
  const resultText = override ?? assemble(segments, choices);
  const undecided = choices.filter((c) => c === null).length;
  const actionsDisabled = busy || saving;

  function choose(hunkIndex: number, side: ConflictSide) {
    setOverride(null);
    setSaveError(null);
    setChoices((prev) => prev.map((c, i) => (i === hunkIndex ? side : c)));
  }

  function chooseAll(side: ConflictSide) {
    setOverride(null);
    setSaveError(null);
    setChoices(Array<Choice>(hunkCount).fill(side));
  }

  async function save() {
    setSaving(true);
    setSaveError(null);
    try {
      const message = await resolveConflictContent(repoPath, file, resultText);
      await onRefresh();
      onNotice(message);
      onClose();
    } catch (e) {
      setSaveError(e instanceof Error ? e.message : String(e));
    } finally {
      setSaving(false);
    }
  }

  let hunkCounter = -1;

  return (
    <div className="modal-overlay" role="dialog" aria-modal="true" aria-label={`Merge editor for ${file}`}>
      <div className="modal-panel">
        <header className="modal-header">
          <h3>Merge editor — <span className="mono">{file}</span></h3>
          <span className="row gap">
            {hunkCount > 0 && (
              <>
                <button type="button" className="small" disabled={actionsDisabled} onClick={() => chooseAll("ours")}>
                  Accept all mine
                </button>
                <button type="button" className="small" disabled={actionsDisabled} onClick={() => chooseAll("theirs")}>
                  Accept all theirs
                </button>
              </>
            )}
            <button type="button" className="small" onClick={onClose}>
              <Icon name="x" size={14} /> Close
            </button>
          </span>
        </header>

        {loadError ? (
          <>
            <div className="banner warn">{loadError}</div>
            <p className="hint">
              You can still resolve this file with the Keep mine / Keep theirs buttons in the
              merge panel.
            </p>
          </>
        ) : !conflict ? (
          <p className="hint">Loading conflicted file…</p>
        ) : (
          <>
            <p className="hint">
              Git already merged everything that only one side changed. Below are the{" "}
              {hunkCount} section(s) where both sides changed the same lines — pick a version for
              each, or edit the merged result directly.{" "}
              {conflict.baseAvailable
                ? "Sections you don't touch keep their conflict markers, and saving is blocked until every marker is gone."
                : "Note: this file has no common ancestor version (both sides created it), so only the two new versions are shown."}
              {rebaseMode && (
                <>
                  {" "}
                  <strong>Rebase semantics:</strong> ours is the branch you are rebasing onto,
                  theirs is your commit being replayed — flipped from a merge.
                </>
              )}
            </p>

            {hunkCount === 0 && (
              <div className="banner warn">
                This file contains no conflict markers — git may have left it in a delete/modify
                state. Use Keep mine / Keep theirs in the merge panel instead.
              </div>
            )}

            <div className="editor-layout">
            <div className="hunk-list">
              {segments.map((segment, i) => {
                if (segment.kind === "common") return null;
                hunkCounter += 1;
                const hunkIndex = hunkCounter;
                const choice = choices[hunkIndex] ?? null;
                const baseLines = hasBasePanes ? (conflictRegions[hunkIndex]?.base ?? []) : [];
                return (
                  <section className="hunk-card" key={i}>
                    <header className="hunk-header">
                      <strong>Conflict section {hunkIndex + 1}</strong>
                      <span className={`badge ${choice ? "ok" : ""}`}>
                        {choice === "ours"
                          ? rebaseMode
                            ? `Keeping onto version${segment.oursLabel ? ` (${segment.oursLabel})` : ""}`
                            : `Keeping mine${segment.oursLabel ? ` (${segment.oursLabel})` : ""}`
                          : choice === "theirs"
                            ? rebaseMode
                              ? `Keeping my commit${segment.theirsLabel ? ` (${segment.theirsLabel})` : ""}`
                              : `Keeping theirs${segment.theirsLabel ? ` (${segment.theirsLabel})` : ""}`
                            : "Undecided"}
                      </span>
                    </header>
                    <div className={`hunk-columns${hasBasePanes ? " three" : ""}`}>
                      <div className={`hunk-col ours${choice === "ours" ? " chosen" : ""}`}>
                        <div className="row gap hunk-col-head">
                          <strong>
                            {rebaseMode
                              ? "Onto branch (ours)"
                              : `Mine${currentBranch ? ` — ${currentBranch}` : segment.oursLabel ? ` — ${segment.oursLabel}` : ""}`}
                          </strong>
                          <button
                            type="button"
                            className={`small${choice === "ours" ? " primary" : ""}`}
                            disabled={actionsDisabled}
                            onClick={() => choose(hunkIndex, "ours")}
                          >
                            {rebaseMode ? "Use onto version" : "Use mine"}
                          </button>
                        </div>
                        <pre>{segment.ours.join("\n") || "(empty)"}</pre>
                      </div>
                      <div className={`hunk-col theirs${choice === "theirs" ? " chosen" : ""}`}>
                        <div className="row gap hunk-col-head">
                          <strong>
                            {rebaseMode
                              ? "My commit being replayed (theirs)"
                              : `Theirs${segment.theirsLabel ? ` — ${segment.theirsLabel}` : ""}`}
                          </strong>
                          <button
                            type="button"
                            className={`small${choice === "theirs" ? " primary" : ""}`}
                            disabled={actionsDisabled}
                            onClick={() => choose(hunkIndex, "theirs")}
                          >
                            {rebaseMode ? "Use my commit" : "Use theirs"}
                          </button>
                        </div>
                        <pre>{segment.theirs.join("\n") || "(empty)"}</pre>
                      </div>
                      {hasBasePanes && (
                        <div className="hunk-col base">
                          <div className="row gap hunk-col-head">
                            <strong>Base (common ancestor)</strong>
                          </div>
                          <pre>{baseLines.join("\n") || "(empty)"}</pre>
                        </div>
                      )}
                    </div>
                  </section>
                );
              })}
            </div>

            <div className="editor-result">
            {override !== null && (
              <div className="banner warn">
                This merged result has been customized (by you or the agent) — section buttons are paused.{" "}
                <button
                  type="button"
                  className="small"
                  onClick={() => {
                    setOverride(null);
                    setSaveError(null);
                  }}
                >
                  Reset to section choices
                </button>
              </div>
            )}
            {override === null && undecided > 0 && hunkCount > 0 && (
              <p className="hint">
                <Icon name="alert" size={13} /> {undecided} section(s) undecided — they still contain conflict markers, so
                saving will be blocked until you choose a side or edit them out below.
              </p>
            )}

            <label className="merge-result-label" htmlFor="merge-result">
              Merged result for {file}
            </label>
            <textarea
              id="merge-result"
              className="merge-result mono"
              rows={18}
              value={resultText}
              onChange={(e) => {
                setSaveError(null);
                setOverride(e.target.value);
              }}
              spellCheck={false}
            />

            {saveError && (
              <div className="banner error" role="alert">
                {saveError}
              </div>
            )}
            </div>
            </div>

            <footer className="modal-footer">
              <button type="button" onClick={onClose} disabled={saving}>
                Cancel
              </button>
              <button
                type="button"
                className="primary"
                disabled={actionsDisabled || hunkCount === 0}
                onClick={() => void save()}
              >
                {saving ? "Saving…" : "Save merged result & stage"}
              </button>
            </footer>
          </>
        )}
      </div>
    </div>
  );
}
