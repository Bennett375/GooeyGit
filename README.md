# GooeyGit

A friendly desktop app for creating and managing Git repositories and
publishing them to an online remote (e.g. GitHub) — without living in the
terminal.

Built with [Tauri 2](https://tauri.app) (Rust backend) + React TypeScript
(frontend).

## Status

The everyday Git workflow is wired end-to-end (frontend ↔ Rust backend ↔ the
`git` CLI):

- **Open / create a repo** — sidebar takes a folder path (with a native folder
  picker via *Browse…*); *Open repo* validates it is a Git repository,
  *Create repo here* runs `git init` (creating the folder if needed).
- **Review & commit** — staged / unstaged / untracked files with per-file
  stage, unstage and discard (with confirmation), click-to-view unified diffs,
  and a commit box that explains itself when nothing is staged.
- **Stash** — shelve tracked changes (`git stash push`) and pop them back from
  a list, no terminal needed.
- **Branches** — list local + remote-tracking branches (current, upstream
  tracking, last commit, “merged” badges), create/switch/delete branches
  (with a force-delete guard for unmerged work).
- **Intuitive merging** — *Preview* a merge before committing to it: commits
  coming in, files touched, whether it can fast-forward, conflicts predicted
  by `git merge-tree`, and plain-English blockers (“you have uncommitted
  changes…”). *Use agent to supervise merge* asks the configured agent to
  review the preview and recommend a strategy with risks — nothing merges
  until you confirm. Four strategies with friendly descriptions: merge
  commit, always-merge-commit (`--no-ff`), fast-forward only, and squash.
  If conflicts occur, a step-by-step panel offers
  **Keep mine / Keep theirs** per file, *Complete merge*, or *Abort merge* to
  rewind safely.
- **Conflict editor** — for anything trickier, *Edit merged result…* opens a
  two-column hunk-by-hunk editor: each conflicted section shows your version,
  theirs, and the **base (common ancestor)** side by side (derived by a diff3
  alignment when it agrees with git's markers), with bulk accept-all actions,
  the assembled result stays editable in a sticky pane, and saving is refused
  while any `<<<<<<<` markers remain. During a rebase the editor labels
  ours/theirs correctly (flipped vs. a merge).
- **Rebase** — preview replaying a branch onto another (commits, predicted
  conflicts via merge-tree), then execute with a step-by-step conflict flow
  whose ours/theirs semantics are explained in-context; continue/abort
  supported throughout.
- **AI agent (Agent tab)** — connect a local **Ollama** (`http://localhost:11434/v1`) or any
  **OpenAI-compatible API** (base URL + token stored in the OS credential store, never shown
  back to the frontend). Chat with the agent: it inspects the repo through bound tools (status,
  diffs, branches, conflicts, merge previews) and can stage, commit, merge, or write merged
  conflict resolutions when asked — push/pull/delete/discard are deliberately not exposed.
  Chat responses **stream** token-by-token in the desktop app, and every write
  action pauses for an **approval prompt** unless you opt into auto-approve
  in settings. **Agent conflict review** drafts a merged version per conflicted file from your saved
  merge instructions (optionally auto-applying + staging them), ready to preview, tweak in the
  conflict editor, or apply as-is.
- **Embedded MCP server** — optionally serve the same git tools over MCP
  (`http://127.0.0.1:<port>/mcp`, loopback only) so external MCP clients/models
  (Claude Desktop, Cursor, MCP-capable Ollama hosts…) can drive GooeyGit;
  the Agent tab shows a ready-to-paste client config snippet.
- **Create online repositories (GitHub / GitLab / Gitea)** — connect with a
  personal access token (validated against the host API, then stored only in
  your OS credential store — Windows Credential Manager / macOS Keychain /
  Linux Secret Service — and never sent back to the frontend). Create a public
  or private repo under your account, an org, or a GitLab namespace (with a
  namespace/org picker fed by the host API), link it as `origin` via HTTPS or
  SSH, and optionally push the current branch in the same flow. GitLab and
  self-hosted Gitea instances are configurable by instance URL.
- **History** — recent commit list (hash, subject, author, date); click a commit
  to expand its diff inline, and **Revert** or **Cherry-pick** it from there
  (two-step confirm; conflicts land in the operation panel with
  continue/abort).
- **Sync & publish** — add remotes, **Fetch** (`--all --prune`), **Pull**
  (fast-forward only, so it never invents a merge commit on you), and **Push**
  (`git push -u`), all using your existing Git credentials (SSH agent /
  credential helper).

## Layout

```
src/                  React frontend
  App.tsx             app state + layout
  components/
    Sidebar.tsx            open/create repo + repo list
    RepoDetail.tsx         header chips + quick sync, workflow tabs (Changes / Branches & Merge / History / Agent / Publish), shared action runner
    ChangesPanel.tsx       master-detail file list + diff pane, commit bar, stash disclosure
    BranchesMergePanel.tsx branches, merge composer (strategy select + collapsible preview), conflict resolver
    ConflictEditor.tsx     two-column hunk-by-hunk merge editor (bulk accept, sticky result pane)
    DiffView.tsx           syntax-tinted unified-diff renderer (shared)
    AgentPanel.tsx         provider/token settings, MCP controls, agent review + chat
    HistoryPanel.tsx       expandable commit list (per-commit diffs)
    OnlineRepoPanel.tsx    GitHub token connect + create online repo
    RemotePanel.tsx        remotes, sync actions, add-remote disclosure
  lib/api.ts          typed wrappers around Tauri invoke() (+ browser-preview mocks)
  types.ts            TS mirrors of the Rust models
src-tauri/            Rust backend
  src/
    lib.rs            Tauri builder + command registration
    commands.rs       thin #[tauri::command] wrappers callable from the frontend
    git.rs            git operations (shell out to the `git` CLI) + parsing + tests
    github.rs         GitHub token keychain storage + REST API (validate, create repo)
    agent.rs          AI provider settings/token, OpenAI-compatible chat + tool loop, conflict review
    mcp.rs            embedded MCP (JSON-RPC over HTTP, loopback) server exposing the same tools
    models.rs         serde structs shared with the frontend
  tauri.conf.json     window / bundle configuration
```

The backend shells out to the installed `git` executable for now; the
functions in `git.rs` are the stable boundary, so swapping to the `git2`
crate later won't change the frontend or the commands.

## Prerequisites

- [Rust](https://www.rust-lang.org/tools/install) (cargo/rustc)
- [Node.js](https://nodejs.org/) 18+ (npm)
- Git on `PATH` (`git --version`)
- Tauri's [system prerequisites](https://v2.tauri.app/start/prerequisites/)
  (on Windows: the Microsoft C++ Build Tools / WebView2 — the Tauri CLI
  reports anything missing when you run `tauri dev`)

## Run it

```sh
npm install
npm run tauri dev     # desktop app: Vite frontend + Rust backend
```

Other commands:

```sh
npm run dev           # frontend only in a browser (placeholder data, no backend)
npm run build         # type-check + build the frontend into dist/
npm run tauri build   # produce a distributable desktop app
cargo test --manifest-path src-tauri/Cargo.toml   # Rust tests: parsers + real-git integration tests (commit, merge FF/squash/conflict/abort, stash, fetch/pull vs a local bare repo)
```

## Recommended IDE setup

- VS Code + [Tauri extension](https://marketplace.visualstudio.com/items?itemName=tauri-apps.tauri-vscode) + [rust-analyzer](https://marketplace.visualstudio.com/items?itemName=rust-lang.rust-analyzer)

## Next steps

1. Inline code editing in the diff pane (edit staged/unstaged content without a terminal)
2. Interactive rebase todo list (reorder/edit/squash commits via GUI)
3. Remember per-tool approval choices (“always allow stage_files”)
4. MCP resources/prompts and a streaming GET channel for MCP clients
5. Recent-folders dropdown for the path picker
