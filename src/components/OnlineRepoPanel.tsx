import { useEffect, useState } from "react";
import type { FormEvent } from "react";
import Icon from "./Icon";
import {
  createForgeRepo,
  createGithubRepo,
  deleteForgeToken,
  deleteGithubToken,
  getForgeStatus,
  getGithubStatus,
  listForgeNamespaces,
  openExternal,
  setForgeToken,
  setGithubToken,
} from "../lib/api";
import type { CreatedRepo, ForgeStatus, GithubStatus } from "../types";

interface OnlineRepoPanelProps {
  repoPath: string;
  repoName: string;
  busy: boolean;
  onRefresh: () => Promise<void>;
  onNotice: (message: string | null) => void;
  onError: (message: string | null) => void;
}

function GitHubRepoPanel({
  repoPath,
  repoName,
  busy,
  onRefresh,
  onNotice,
  onError,
}: OnlineRepoPanelProps) {
  const [ghStatus, setGhStatus] = useState<GithubStatus | null>(null);
  const [tokenInput, setTokenInput] = useState("");
  const [tokenBusy, setTokenBusy] = useState(false);

  const [name, setName] = useState(repoName);
  const [description, setDescription] = useState("");
  const [visibility, setVisibility] = useState<"private" | "public">("private");
  const [owner, setOwner] = useState("");
  const [protocol, setProtocol] = useState<"https" | "ssh">("https");
  const [pushAfter, setPushAfter] = useState(true);
  const [creating, setCreating] = useState(false);
  const [outcome, setOutcome] = useState<CreatedRepo | null>(null);

  useEffect(() => {
    getGithubStatus()
      .then(setGhStatus)
      .catch((e) => onError(e instanceof Error ? e.message : String(e)));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const connected = ghStatus?.connected ?? false;
  const panelBusy = busy || tokenBusy || creating;

  async function connect(e: FormEvent) {
    e.preventDefault();
    setTokenBusy(true);
    onError(null);
    try {
      const status = await setGithubToken(tokenInput);
      setGhStatus(status);
      setTokenInput("");
      onNotice(`Connected to GitHub as @${status.login ?? "unknown user"}`);
    } catch (err) {
      onError(err instanceof Error ? err.message : String(err));
    } finally {
      setTokenBusy(false);
    }
  }

  async function disconnect() {
    setTokenBusy(true);
    onError(null);
    try {
      setGhStatus(await deleteGithubToken());
      setOutcome(null);
      onNotice("Disconnected from GitHub — the stored token was removed from your OS credential store.");
    } catch (err) {
      onError(err instanceof Error ? err.message : String(err));
    } finally {
      setTokenBusy(false);
    }
  }

  async function create(e: FormEvent) {
    e.preventDefault();
    setCreating(true);
    onError(null);
    setOutcome(null);
    try {
      const result = await createGithubRepo(
        repoPath,
        name,
        description.trim() || null,
        visibility === "private",
        owner.trim() || null,
        protocol,
        pushAfter,
      );
      setOutcome(result);
      await onRefresh();
      if (result.pushed) {
        onNotice(`Created ${result.fullName} on GitHub and pushed the current branch`);
      } else if (result.pushMessage) {
        onNotice(result.pushMessage);
      } else {
        onNotice(`Created ${result.fullName} on GitHub`);
      }
    } catch (err) {
      onError(err instanceof Error ? err.message : String(err));
    } finally {
      setCreating(false);
    }
  }

  return (
    <section className="card">
      <h3>Create an online repository (GitHub)</h3>

      {ghStatus === null ? (
        <p className="hint">Checking GitHub connection…</p>
      ) : connected ? (
        <div className="row gap github-connected">
          <span>
            Connected to GitHub as <strong>@{ghStatus.login ?? "unknown user"}</strong> <Icon name="check" size={14} />
          </span>
          <span className="hint">(token stored in your OS credential store)</span>
          <button type="button" className="small" disabled={panelBusy} onClick={() => void disconnect()}>
            Disconnect
          </button>
        </div>
      ) : (
        <form className="github-token-form" onSubmit={(e) => void connect(e)}>
          <label htmlFor="github-token">GitHub personal access token</label>
          <div className="row gap">
            <input
              id="github-token"
              type="password"
              value={tokenInput}
              onChange={(e) => setTokenInput(e.target.value)}
              placeholder="ghp_… or github_pat_…"
              autoComplete="off"
              spellCheck={false}
            />
            <button type="submit" className="primary" disabled={tokenBusy || !tokenInput.trim()}>
              {tokenBusy ? "Connecting…" : "Connect GitHub"}
            </button>
          </div>
          <p className="hint">
            GooeyGit validates the token with GitHub, then stores it in your OS credential store
            (Windows Credential Manager / macOS Keychain / Linux Secret Service). It is never
            shown again or sent anywhere except api.github.com over HTTPS. A classic token with
            the <code>repo</code> scope works; fine-grained tokens need repository administration
            rights.{" "}
            <button
              type="button"
              className="link-button"
              onClick={() => void openExternal("https://github.com/settings/tokens")}
            >
              Open GitHub token settings <Icon name="external" size={12} />
            </button>
          </p>
        </form>
      )}

      <form className="github-create-form" onSubmit={(e) => void create(e)}>
        <div className="form-row">
          <label htmlFor="online-repo-name">Repository name</label>
          <input
            id="online-repo-name"
            value={name}
            onChange={(e) => setName(e.target.value)}
            placeholder="my-awesome-project"
            spellCheck={false}
          />
        </div>
        <div className="form-row">
          <label htmlFor="online-repo-desc">Description (optional)</label>
          <input
            id="online-repo-desc"
            value={description}
            onChange={(e) => setDescription(e.target.value)}
            placeholder="What is this project?"
          />
        </div>
        <div className="row gap form-group">
          <span className="form-label">Visibility</span>
          <label className="checkbox-label">
            <input
              type="radio"
              name="repo-visibility"
              checked={visibility === "private"}
              onChange={() => setVisibility("private")}
            />
            <Icon name="lock" size={12} /> Private
          </label>
          <label className="checkbox-label">
            <input
              type="radio"
              name="repo-visibility"
              checked={visibility === "public"}
              onChange={() => setVisibility("public")}
            />
            Public
          </label>
        </div>
        <div className="form-row">
          <label htmlFor="online-repo-owner">Owner (optional)</label>
          <input
            id="online-repo-owner"
            value={owner}
            onChange={(e) => setOwner(e.target.value)}
            placeholder="blank = your account, or an organisation name"
            spellCheck={false}
          />
        </div>
        <div className="row gap form-group">
          <span className="form-label">Connect this folder via</span>
          <label className="checkbox-label">
            <input
              type="radio"
              name="repo-protocol"
              checked={protocol === "https"}
              onChange={() => setProtocol("https")}
            />
            HTTPS
          </label>
          <label className="checkbox-label">
            <input
              type="radio"
              name="repo-protocol"
              checked={protocol === "ssh"}
              onChange={() => setProtocol("ssh")}
            />
            SSH
          </label>
          <label className="checkbox-label">
            <input
              type="checkbox"
              checked={pushAfter}
              onChange={(e) => setPushAfter(e.target.checked)}
            />
            push the current branch afterwards
          </label>
        </div>
        <div className="row gap">
          <button type="submit" className="primary" disabled={!connected || panelBusy || !name.trim()}>
            {creating ? (
              "Creating on GitHub…"
            ) : (
              <>
                <Icon name="cloudUpload" size={16} /> Create online repo &amp; link as origin
              </>
            )}
          </button>
          {!connected && <span className="hint">Connect GitHub above first.</span>}
        </div>
        <p className="hint">
          Creates the repository on GitHub, adds it here as the <code>origin</code> remote, and
          (unless unticked) pushes your current branch using your usual Git credentials. If this
          folder already has an <code>origin</code>, creation is refused — remove it in Remotes
          below first.
        </p>
      </form>

      {outcome && (
        <div className={`banner ${outcome.pushed ? "notice" : "warn"}`}>
          <strong>{outcome.fullName}</strong> created on GitHub
          {outcome.remoteName && (
            <>
              {" "}and linked here as <code>{outcome.remoteName}</code> → {outcome.remoteUrl}
            </>
          )}
          {outcome.pushMessage && outcome.pushed && <> — {outcome.pushMessage}</>}
          {outcome.pushMessage && !outcome.pushed && <> — {outcome.pushMessage}</>}
          <span className="row gap">
            <button type="button" className="small" onClick={() => void openExternal(outcome.htmlUrl)}>
              Open on GitHub <Icon name="external" size={13} />
            </button>
          </span>
        </div>
      )}
    </section>
  );
}

type ForgeProvider = "gitlab" | "gitea";

const FORGE_DEFAULTS: Record<ForgeProvider, { label: string; instance: string; instanceHint: string; ownerHint: string }> = {
  gitlab: {
    label: "GitLab",
    instance: "https://gitlab.com",
    instanceHint: "GitLab.com, or your self-hosted GitLab URL.",
    ownerHint: "blank = your namespace, or a group path like my-group/subgroup",
  },
  gitea: {
    label: "Gitea",
    instance: "https://gitea.com",
    instanceHint: "Gitea.com or any Gitea/Forgejo instance URL.",
    ownerHint: "blank = your account, or an organisation name",
  },
};

function ForgeRepoPanel({
  provider,
  repoPath,
  repoName,
  busy,
  onRefresh,
  onNotice,
  onError,
}: OnlineRepoPanelProps & { provider: ForgeProvider }) {
  const defaults = FORGE_DEFAULTS[provider];
  const [instance, setInstance] = useState(defaults.instance);
  const [status, setStatus] = useState<ForgeStatus | null>(null);
  const [tokenInput, setTokenInput] = useState("");
  const [tokenBusy, setTokenBusy] = useState(false);

  const [name, setName] = useState(repoName);
  const [description, setDescription] = useState("");
  const [visibility, setVisibility] = useState<"private" | "public">("private");
  const [owner, setOwner] = useState("");
  const [protocol, setProtocol] = useState<"https" | "ssh">("https");
  const [pushAfter, setPushAfter] = useState(true);
  const [namespaces, setNamespaces] = useState<string[]>([]);
  const [nsBusy, setNsBusy] = useState(false);
  const [creating, setCreating] = useState(false);
  const [outcome, setOutcome] = useState<CreatedRepo | null>(null);

  useEffect(() => {
    setInstance(FORGE_DEFAULTS[provider].instance);
    setStatus(null);
    setOutcome(null);
    getForgeStatus(provider)
      .then(setStatus)
      .catch((e) => onError(e instanceof Error ? e.message : String(e)));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [provider]);

  const connected = status?.connected ?? false;
  const panelBusy = busy || tokenBusy || creating || nsBusy;

  async function connect(e: FormEvent) {
    e.preventDefault();
    setTokenBusy(true);
    onError(null);
    try {
      const next = await setForgeToken(provider, instance, tokenInput);
      setStatus(next);
      setTokenInput("");
      onNotice(`Connected to ${defaults.label} as @${next.login ?? "unknown user"}`);
    } catch (err) {
      onError(err instanceof Error ? err.message : String(err));
    } finally {
      setTokenBusy(false);
    }
  }

  async function disconnect() {
    setTokenBusy(true);
    onError(null);
    try {
      setStatus(await deleteForgeToken(provider));
      setOutcome(null);
      setNamespaces([]);
      onNotice(`${defaults.label} token removed from your OS credential store.`);
    } catch (err) {
      onError(err instanceof Error ? err.message : String(err));
    } finally {
      setTokenBusy(false);
    }
  }

  async function fetchNamespaces() {
    setNsBusy(true);
    onError(null);
    try {
      const list = await listForgeNamespaces(provider, instance);
      setNamespaces(list);
      onNotice(`Found ${list.length} namespace(s)/org(s) — pick one from the owner suggestions.`);
    } catch (err) {
      onError(err instanceof Error ? err.message : String(err));
    } finally {
      setNsBusy(false);
    }
  }

  async function create(e: FormEvent) {
    e.preventDefault();
    setCreating(true);
    onError(null);
    setOutcome(null);
    try {
      const result = await createForgeRepo(
        provider,
        instance,
        repoPath,
        name,
        description.trim() || null,
        visibility === "private",
        owner.trim() || null,
        protocol,
        pushAfter,
      );
      setOutcome(result);
      await onRefresh();
      if (result.pushed) {
        onNotice(`Created ${result.fullName} on ${defaults.label} and pushed the current branch`);
      } else if (result.pushMessage) {
        onNotice(result.pushMessage);
      } else {
        onNotice(`Created ${result.fullName} on ${defaults.label}`);
      }
    } catch (err) {
      onError(err instanceof Error ? err.message : String(err));
    } finally {
      setCreating(false);
    }
  }

  return (
    <section className="card">
      <h3>Create an online repository ({defaults.label})</h3>

      <div className="form-row">
        <label htmlFor={`forge-instance-${provider}`}>{defaults.label} instance</label>
        <input
          id={`forge-instance-${provider}`}
          value={instance}
          onChange={(e) => setInstance(e.target.value)}
          placeholder={defaults.instance}
          spellCheck={false}
        />
        <span className="hint">
          {defaults.instanceHint} Changing the instance means reconnecting the token for it.
        </span>
      </div>

      {status === null ? (
        <p className="hint">Checking {defaults.label} connection…</p>
      ) : connected ? (
        <div className="row gap github-connected">
          <span>
            Connected to {defaults.label} as <strong>@{status.login ?? "unknown user"}</strong>{" "}
            <Icon name="check" size={14} />
          </span>
          <span className="hint">(token stored in your OS credential store)</span>
          <button type="button" className="small" disabled={panelBusy} onClick={() => void disconnect()}>
            Disconnect
          </button>
        </div>
      ) : (
        <form className="github-token-form" onSubmit={(e) => void connect(e)}>
          <label htmlFor={`forge-token-${provider}`}>{defaults.label} access token</label>
          <div className="row gap">
            <input
              id={`forge-token-${provider}`}
              type="password"
              value={tokenInput}
              onChange={(e) => setTokenInput(e.target.value)}
              placeholder={provider === "gitlab" ? "glpat-…" : "access token…"}
              autoComplete="off"
              spellCheck={false}
            />
            <button type="submit" className="primary" disabled={tokenBusy || !tokenInput.trim()}>
              {tokenBusy ? "Connecting…" : `Connect ${defaults.label}`}
            </button>
          </div>
          <p className="hint">
            Validated against the instance, then stored in your OS credential store — never shown
            again.{" "}
            {provider === "gitlab" ? (
              <button
                type="button"
                className="link-button"
                onClick={() => void openExternal("https://gitlab.com/-/user_settings/personal_access_tokens")}
              >
                GitLab token settings <Icon name="external" size={12} />
              </button>
            ) : (
              <button
                type="button"
                className="link-button"
                onClick={() => void openExternal(`${instance.replace(/\/+$/, "")}/user/settings/applications`)}
              >
                Gitea token settings <Icon name="external" size={12} />
              </button>
            )}
          </p>
        </form>
      )}

      <form className="github-create-form" onSubmit={(e) => void create(e)}>
        <div className="form-row">
          <label htmlFor={`forge-name-${provider}`}>Repository name</label>
          <input
            id={`forge-name-${provider}`}
            value={name}
            onChange={(e) => setName(e.target.value)}
            placeholder="my-awesome-project"
            spellCheck={false}
          />
        </div>
        <div className="form-row">
          <label htmlFor={`forge-desc-${provider}`}>Description (optional)</label>
          <input
            id={`forge-desc-${provider}`}
            value={description}
            onChange={(e) => setDescription(e.target.value)}
            placeholder="What is this project?"
          />
        </div>
        <div className="row gap form-group">
          <span className="form-label">Visibility</span>
          <label className="checkbox-label">
            <input
              type="radio"
              name={`forge-visibility-${provider}`}
              checked={visibility === "private"}
              onChange={() => setVisibility("private")}
            />
            <Icon name="lock" size={12} /> Private
          </label>
          <label className="checkbox-label">
            <input
              type="radio"
              name={`forge-visibility-${provider}`}
              checked={visibility === "public"}
              onChange={() => setVisibility("public")}
            />
            Public
          </label>
        </div>
        <div className="form-row">
          <label htmlFor={`forge-owner-${provider}`}>Owner / namespace (optional)</label>
          <div className="row gap">
            <input
              id={`forge-owner-${provider}`}
              value={owner}
              onChange={(e) => setOwner(e.target.value)}
              placeholder={defaults.ownerHint}
              list={`forge-namespaces-${provider}`}
              spellCheck={false}
            />
            <datalist id={`forge-namespaces-${provider}`}>
              {namespaces.map((ns) => (
                <option key={ns} value={ns} />
              ))}
            </datalist>
            <button type="button" disabled={!connected || nsBusy} onClick={() => void fetchNamespaces()}>
              {nsBusy ? "Fetching…" : "List namespaces"}
            </button>
          </div>
          <span className="hint">
            {provider === "gitlab"
              ? "Creating under another group/namespace you belong to."
              : "Creating under another organisation you belong to."}
          </span>
        </div>
        <div className="row gap form-group">
          <span className="form-label">Connect this folder via</span>
          <label className="checkbox-label">
            <input
              type="radio"
              name={`forge-protocol-${provider}`}
              checked={protocol === "https"}
              onChange={() => setProtocol("https")}
            />
            HTTPS
          </label>
          <label className="checkbox-label">
            <input
              type="radio"
              name={`forge-protocol-${provider}`}
              checked={protocol === "ssh"}
              onChange={() => setProtocol("ssh")}
            />
            SSH
          </label>
          <label className="checkbox-label">
            <input
              type="checkbox"
              checked={pushAfter}
              onChange={(e) => setPushAfter(e.target.checked)}
            />
            push the current branch afterwards
          </label>
        </div>
        <div className="row gap">
          <button type="submit" className="primary" disabled={!connected || panelBusy || !name.trim()}>
            {creating ? `Creating on ${defaults.label}…` : (
              <>
                <Icon name="cloudUpload" size={16} /> Create {defaults.label} repo &amp; link as origin
              </>
            )}
          </button>
          {!connected && <span className="hint">Connect {defaults.label} above first.</span>}
        </div>
        <p className="hint">
          Creates the repository on {defaults.label}, adds it here as the <code>origin</code>{" "}
          remote, and (unless unticked) pushes your current branch using your usual Git
          credentials for that host.
        </p>
      </form>

      {outcome && (
        <div className={`banner ${outcome.pushed ? "notice" : "warn"}`}>
          <strong>{outcome.fullName}</strong> created on {defaults.label}
          {outcome.remoteName && (
            <>
              {" "}and linked here as <code>{outcome.remoteName}</code> → {outcome.remoteUrl}
            </>
          )}
          {outcome.pushMessage && <> — {outcome.pushMessage}</>}
          <span className="row gap">
            <button type="button" className="small" onClick={() => void openExternal(outcome.htmlUrl)}>
              Open on {defaults.label} <Icon name="external" size={13} />
            </button>
          </span>
        </div>
      )}
    </section>
  );
}

export default function OnlineRepoPanel(props: OnlineRepoPanelProps) {
  const [host, setHost] = useState<"github" | ForgeProvider>("github");
  return (
    <>
      <div className="row gap host-tabs" role="tablist" aria-label="Git host">
        {(["github", "gitlab", "gitea"] as const).map((h) => (
          <button
            key={h}
            type="button"
            role="tab"
            aria-selected={host === h}
            className={`small${host === h ? " primary" : ""}`}
            onClick={() => setHost(h)}
          >
            {h === "github" ? "GitHub" : h === "gitlab" ? "GitLab" : "Gitea"}
          </button>
        ))}
      </div>
      {host === "github" ? (
        <GitHubRepoPanel {...props} />
      ) : (
        <ForgeRepoPanel {...props} provider={host} />
      )}
    </>
  );
}
