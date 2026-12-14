import { useCallback, useEffect, useState } from "react";
import RepoDetail from "./components/RepoDetail";
import Icon from "./components/Icon";
import Sidebar from "./components/Sidebar";
import {
  getAppInfo,
  getRepoStatus,
  initRepo,
  isTauri,
  listBranches,
  listCommits,
  listRemotes,
  listStash,
  openRepo,
  pushRepo,
} from "./lib/api";
import type {
  AppInfo,
  BranchInfo,
  CommitInfo,
  Remote,
  RepoStatus,
  RepoSummary,
  StashEntry,
} from "./types";
import "./App.css";

const STEPS = [
  { title: "1 · Open or create", text: "Point GooeyGit at a folder and open it — or run git init right from the sidebar." },
  { title: "2 · Changes tab", text: "Review staged/unstaged files with diffs, stage what belongs together, and commit with a message." },
  { title: "3 · Branches & Merge tab", text: "Create branches, preview a merge before it happens, pick a strategy, and resolve conflicts in the merge editor." },
  { title: "4 · Publish tab", text: "Create a GitHub repository or link a remote, then fetch, pull and push using your existing Git credentials." },
];

export default function App() {
  const [appInfo, setAppInfo] = useState<AppInfo | null>(null);
  const [repos, setRepos] = useState<RepoSummary[]>([]);
  const [selectedPath, setSelectedPath] = useState<string | null>(null);
  const [status, setStatus] = useState<RepoStatus | null>(null);
  const [remotes, setRemotes] = useState<Remote[]>([]);
  const [branches, setBranches] = useState<BranchInfo[]>([]);
  const [commits, setCommits] = useState<CommitInfo[]>([]);
  const [stashes, setStashes] = useState<StashEntry[]>([]);
  const [selectedRemote, setSelectedRemote] = useState("origin");

  const [pathInput, setPathInput] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  const selectedRepo = repos.find((r) => r.path === selectedPath) ?? null;

  useEffect(() => {
    getAppInfo()
      .then(setAppInfo)
      .catch((e) => setError(String(e)));
  }, []);

  const refreshRepo = useCallback(async (path: string) => {
    const [nextStatus, nextRemotes, nextBranches, nextCommits, nextStashes] =
      await Promise.all([
        getRepoStatus(path),
        listRemotes(path),
        listBranches(path),
        listCommits(path, 30),
        listStash(path),
      ]);
    setStatus(nextStatus);
    setRemotes(nextRemotes);
    setBranches(nextBranches);
    setCommits(nextCommits);
    setStashes(nextStashes);
    setSelectedRemote((current) =>
      nextRemotes.some((r) => r.name === current) ? current : (nextRemotes[0]?.name ?? "origin"),
    );
    setRepos((prev) =>
      prev.map((r) => (r.path === path ? { ...r, branch: nextStatus.branch ?? r.branch } : r)),
    );
  }, []);

  const selectRepo = useCallback(
    async (path: string) => {
      setSelectedPath(path);
      setStatus(null);
      setRemotes([]);
      setBranches([]);
      setCommits([]);
      setStashes([]);
      setError(null);
      setNotice(null);
      try {
        await refreshRepo(path);
      } catch (e) {
        setError(String(e));
      }
    },
    [refreshRepo],
  );

  async function addRepo(create: boolean) {
    const path = pathInput.trim();
    if (!path) return;
    setBusy(true);
    setError(null);
    setNotice(null);
    try {
      const repo = create ? await initRepo(path) : await openRepo(path);
      setRepos((prev) => [repo, ...prev.filter((r) => r.path !== repo.path)]);
      setPathInput("");
      await selectRepo(repo.path);
      setNotice(create ? `Initialised a new repository at ${repo.path}` : `Opened ${repo.name}`);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }

  async function handlePush() {
    if (!selectedRepo) return;
    setBusy(true);
    setError(null);
    setNotice(null);
    try {
      const output = await pushRepo(selectedRepo.path, selectedRemote, status?.branch ?? null);
      setNotice(output);
      await refreshRepo(selectedRepo.path);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="app-shell">
      <Sidebar
        repos={repos}
        selectedPath={selectedPath}
        onSelect={selectRepo}
        pathInput={pathInput}
        onPathInputChange={setPathInput}
        onOpen={() => addRepo(false)}
        onInit={() => addRepo(true)}
        busy={busy}
        onError={setError}
      />

      <main className="main">
        {error && (
          <div className="banner error" role="alert">
            {error}
          </div>
        )}
        {notice && <div className="banner notice">{notice}</div>}
        {!isTauri && (
          <div className="banner warn">
            Browser preview — the Rust backend isn’t connected. Run{" "}
            <code>npm run tauri dev</code> for the real app; the UI below uses placeholder data.
          </div>
        )}

        {selectedRepo ? (
          <RepoDetail
            key={selectedRepo.path}
            repo={selectedRepo}
            status={status}
            remotes={remotes}
            branches={branches}
            commits={commits}
            stashes={stashes}
            selectedRemote={selectedRemote}
            onSelectedRemoteChange={setSelectedRemote}
            onRefresh={() => refreshRepo(selectedRepo.path)}
            onPush={() => void handlePush()}
            busy={busy}
            setBusy={setBusy}
            onNotice={setNotice}
            onError={setError}
          />
        ) : (
          <section className="welcome">
            <h1 className="welcome-hero">Let’s git Gooey!</h1>
            <h2>Create, manage and publish Git repos — the easy way</h2>
            <p>
              GooeyGit wraps everyday Git behind a simple desktop interface: open a folder, see
              what’s changed, commit, and push to an online repository such as GitHub.
            </p>
            <ol className="steps">
              {STEPS.map((step) => (
                <li key={step.title}>
                  <strong>{step.title}</strong>
                  <span>{step.text}</span>
                </li>
              ))}
            </ol>
            <p className="hint">
              Start by opening or creating a repo in the sidebar
              {isTauri ? "." : " — try any path, e.g. C:\\Projects\\demo, to preview the flow."}
            </p>
          </section>
        )}

        <footer className="statusbar">
          {appInfo ? (
            <span>
              {appInfo.name} v{appInfo.version} ·{" "}
              {appInfo.gitAvailable ? (
                (appInfo.gitVersion ?? "git found")
              ) : (
                <>
                  <Icon name="alert" size={13} /> git not found on PATH
                </>
              )}
            </span>
          ) : (
            <span>Connecting to backend…</span>
          )}
          <span>{isTauri ? "desktop app" : "browser preview"}</span>
        </footer>
      </main>
    </div>
  );
}
