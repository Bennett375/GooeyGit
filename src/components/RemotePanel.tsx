import { useState } from "react";
import Icon from "./Icon";
import { addRemote, fetchRepo, pullRepo, removeRemote } from "../lib/api";
import type { RepoPath, RunAction } from "./types";
import type { Remote } from "../types";

interface RemotePanelProps {
  repoPath: RepoPath;
  remotes: Remote[];
  selectedRemote: string;
  onSelectedRemoteChange: (name: string) => void;
  onPush: () => void;
  busy: boolean;
  run: RunAction;
}

export default function RemotePanel({
  repoPath,
  remotes,
  selectedRemote,
  onSelectedRemoteChange,
  onPush,
  busy,
  run,
}: RemotePanelProps) {
  const [remoteName, setRemoteName] = useState("origin");
  const [remoteUrl, setRemoteUrl] = useState("");
  const [confirmRemoveFor, setConfirmRemoveFor] = useState<string | null>(null);
  const hasRemote = remotes.length > 0;

  return (
    <section className="card">
      <h3>Remotes &amp; publishing</h3>

      {hasRemote ? (
        <>
          <ul className="remote-list">
            {remotes.map((remote) => (
              <li key={remote.name}>
                <label>
                  <input
                    type="radio"
                    name="remote"
                    checked={selectedRemote === remote.name}
                    onChange={() => onSelectedRemoteChange(remote.name)}
                  />
                  <strong>{remote.name}</strong>{" "}
                  <span className="repo-path">{remote.url}</span>
                </label>
                {confirmRemoveFor === remote.name ? (
                  <span className="row gap">
                    <button
                      type="button"
                      className="small danger"
                      disabled={busy}
                      onClick={() => {
                        setConfirmRemoveFor(null);
                        void run(() => removeRemote(repoPath, remote.name));
                      }}
                    >
                      Confirm remove
                    </button>
                    <button type="button" className="small" onClick={() => setConfirmRemoveFor(null)}>
                      Cancel
                    </button>
                  </span>
                ) : (
                  <button
                    type="button"
                    className="small danger"
                    disabled={busy}
                    onClick={() => setConfirmRemoveFor(remote.name)}
                    title={`git remote remove ${remote.name}`}
                  >
                    Remove
                  </button>
                )}
              </li>
            ))}
          </ul>
          <p className="hint">
            Push/fetch/pull use your existing Git credentials (SSH key or credential helper).
          </p>
        </>
      ) : (
        <p className="hint">
          No remote configured yet. Add one below — e.g. create a repository on GitHub/GitLab
          first, then paste its URL here as <code>origin</code>.
        </p>
      )}

      <div className="row gap sync-actions">
        <button type="button" disabled={busy || !hasRemote} onClick={() => void run(() => fetchRepo(repoPath))} title="git fetch --all --prune — updates remote info, changes no files">
          Fetch
        </button>
        <button type="button" disabled={busy || !hasRemote} onClick={() => void run(() => pullRepo(repoPath))} title="git pull --ff-only — refuses to invent a merge commit if branches diverged">
          <Icon name="arrowDown" size={15} /> Pull (fast-forward)
        </button>
        <button type="button" className="primary" onClick={onPush} disabled={busy || !hasRemote}>
          <Icon name="arrowUp" size={15} /> Push to {selectedRemote || "remote"}
        </button>
      </div>
      <p className="hint">
        <strong>Fetch</strong> only checks what's online. <strong>Pull</strong> fast-forwards your
        branch when that's all that's needed; if things diverged, merge the remote branch from the
        Branches panel so you stay in control.
      </p>

      <details className="add-remote-details">
        <summary>Add a remote manually</summary>
        <form
          className="add-remote"
          onSubmit={(e) => {
            e.preventDefault();
            void run(async () => {
              const message = await addRemote(repoPath, remoteName, remoteUrl);
              setRemoteUrl("");
              return message;
            });
          }}
        >
          <input
            value={remoteName}
            onChange={(e) => setRemoteName(e.target.value)}
            placeholder="name (origin)"
            aria-label="Remote name"
            className="remote-name-input"
          />
          <input
            value={remoteUrl}
            onChange={(e) => setRemoteUrl(e.target.value)}
            placeholder="https://github.com/you/repo.git"
            aria-label="Remote URL"
            spellCheck={false}
          />
          <button type="submit" disabled={busy || !remoteName.trim() || !remoteUrl.trim()}>
            + Add remote
          </button>
        </form>
      </details>
    </section>
  );
}
