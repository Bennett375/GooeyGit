import type { FormEvent } from "react";
import Icon from "./Icon";
import { pickFolder } from "../lib/api";
import type { RepoSummary } from "../types";

interface SidebarProps {
  repos: RepoSummary[];
  selectedPath: string | null;
  onSelect: (path: string) => void;
  pathInput: string;
  onPathInputChange: (value: string) => void;
  onOpen: () => void;
  onInit: () => void;
  busy: boolean;
  onError?: (message: string | null) => void;
}

export default function Sidebar({
  repos,
  selectedPath,
  onSelect,
  pathInput,
  onPathInputChange,
  onOpen,
  onInit,
  busy,
  onError,
}: SidebarProps) {
  const submit = (action: () => void) => (e: FormEvent) => {
    e.preventDefault();
    action();
  };

  return (
    <aside className="sidebar">
      <header className="brand">
        <span className="brand-mark" aria-hidden="true">
          G
        </span>
        <div>
          <h1>GooeyGit</h1>
          <p>Repos, without the command line</p>
        </div>
      </header>

      <section className="panel grow">
        <h2>Repositories</h2>
        {repos.length === 0 ? (
          <p className="hint">No repositories open yet. Add one below to get started.</p>
        ) : (
          <ul className="repo-list">
            {repos.map((repo) => (
              <li key={repo.path}>
                <button
                  type="button"
                  className={`repo-item${repo.path === selectedPath ? " selected" : ""}`}
                  onClick={() => onSelect(repo.path)}
                >
                  <span className="repo-name">{repo.name}</span>
                  {repo.branch && (
                    <span className="chip">
                      <Icon name="branch" size={12} /> {repo.branch}
                    </span>
                  )}
                  <span className="repo-path">{repo.path}</span>
                </button>
              </li>
            ))}
          </ul>
        )}
      </section>

      <section className="panel">
        <h2>Add a repository</h2>
        <form onSubmit={submit(onOpen)}>
          <label htmlFor="repo-path">Folder path</label>
          <div className="row gap path-row">
            <input
              id="repo-path"
              value={pathInput}
              onChange={(e) => onPathInputChange(e.target.value)}
              placeholder={"C:\\Users\\you\\Projects\\my-app"}
              spellCheck={false}
            />
            <button
              type="button"
              disabled={busy}
              onClick={async () => {
                onError?.(null);
                try {
                  const picked = await pickFolder(pathInput.trim());
                  if (picked) onPathInputChange(picked);
                } catch (e) {
                  onError?.(e instanceof Error ? e.message : String(e));
                }
              }}
            >
              Browse…
            </button>
          </div>
          <div className="row gap">
            <button type="submit" className="primary" disabled={busy || !pathInput.trim()}>
              Open repo…
            </button>
            <button
              type="button"
              onClick={onInit}
              disabled={busy || !pathInput.trim()}
              title="Run git init in this folder (creating it if needed)"
            >
              + Create repo here
            </button>
          </div>
        </form>
        <p className="hint">
          Tip: in the desktop app, paste any local folder path. “Create repo
          here” runs <code>git init</code> in it.
        </p>
      </section>
    </aside>
  );
}
