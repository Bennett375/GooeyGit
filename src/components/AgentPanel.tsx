import { useEffect, useState } from "react";
import type { FormEvent } from "react";
import Icon from "./Icon";
import { listen } from "@tauri-apps/api/event";
import {
  agentChat,
  approveAgentAction,
  isTauri,
  agentReviewConflicts,
  deleteAiToken,
  getAiSettings,
  getMcpStatus,
  listAiModels,
  openExternal,
  resolveConflictContent,
  setAiSettings,
  setAiToken,
  startMcpServer,
  stopMcpServer,
  testAiConnection,
} from "../lib/api";
import type {
  AgentFileReview,
  AiConnectionTest,
  McpStatus,
  RepoStatus,
} from "../types";

interface AgentPanelProps {
  repoPath: string;
  status: RepoStatus | null;
  busy: boolean;
  onRefresh: () => Promise<void>;
  onNotice: (message: string | null) => void;
  onError: (message: string | null) => void;
  onOpenEditor: (file: string, initialOverride?: string) => void;
}

interface ApprovalRequest {
  id: string;
  tool: string;
  summary: string;
}

interface DisplayMsg {
  role: "user" | "assistant";
  content: string;
  steps?: { tool: string; ok: boolean; summary: string }[];
}

const PROVIDER_DEFAULTS: Record<string, { baseUrl: string; model: string }> = {
  ollama: { baseUrl: "http://localhost:11434/v1", model: "llama3.1" },
  "openai-compatible": { baseUrl: "https://api.openai.com/v1", model: "gpt-4o-mini" },
};

export default function AgentPanel({
  repoPath,
  status,
  busy,
  onRefresh,
  onNotice,
  onError,
  onOpenEditor,
}: AgentPanelProps) {
  // Provider settings form state
  const [provider, setProvider] = useState("ollama");
  const [baseUrl, setBaseUrl] = useState(PROVIDER_DEFAULTS.ollama.baseUrl);
  const [model, setModel] = useState(PROVIDER_DEFAULTS.ollama.model);
  const [mergeInstructions, setMergeInstructions] = useState("");
  const [autoApply, setAutoApply] = useState(false);
  const [autoApproveWrites, setAutoApproveWrites] = useState(false);
  const [mcpPortInput, setMcpPortInput] = useState("7337");
  const [hasToken, setHasToken] = useState(false);
  const [settingsLoaded, setSettingsLoaded] = useState(false);
  const [providerExpanded, setProviderExpanded] = useState(false);
  const [saving, setSaving] = useState(false);

  // Token state
  const [tokenInput, setTokenInput] = useState("");
  const [tokenBusy, setTokenBusy] = useState(false);

  // Connection test / model list
  const [testResult, setTestResult] = useState<AiConnectionTest | null>(null);
  const [testing, setTesting] = useState(false);
  const [models, setModels] = useState<string[]>([]);
  const [modelsBusy, setModelsBusy] = useState(false);

  // MCP server state
  const [mcpStatus, setMcpStatus] = useState<McpStatus | null>(null);
  const [mcpBusy, setMcpBusy] = useState(false);
  const [copied, setCopied] = useState(false);

  // Conflict review state
  const [reviews, setReviews] = useState<AgentFileReview[]>([]);
  const [reviewing, setReviewing] = useState(false);
  const [applyingFile, setApplyingFile] = useState<string | null>(null);

  // Chat state
  const [chatMessages, setChatMessages] = useState<DisplayMsg[]>([]);
  const [chatInput, setChatInput] = useState("");
  const [sending, setSending] = useState(false);
  const [streamText, setStreamText] = useState("");
  const [pendingApproval, setPendingApproval] = useState<ApprovalRequest | null>(null);

  useEffect(() => {
    getAiSettings()
      .then((s) => {
        setProvider(s.provider);
        setBaseUrl(s.baseUrl);
        setModel(s.model);
        setMergeInstructions(s.mergeInstructions);
        setAutoApply(s.autoApplyProposals);
        setAutoApproveWrites(s.autoApproveWrites);
        setMcpPortInput(String(s.mcpPort));
        setHasToken(s.hasApiToken);
        setSettingsLoaded(true);
      })
      .catch((e) => onError(e instanceof Error ? e.message : String(e)));
    getMcpStatus()
      .then(setMcpStatus)
      .catch(() => setMcpStatus(null));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // Write-action approval prompts from the backend chat loop.
  useEffect(() => {
    if (!isTauri) return;
    let unlisten: (() => void) | undefined;
    let cancelled = false;
    listen<ApprovalRequest>("agent-approval-request", (e) => setPendingApproval(e.payload))
      .then((u) => {
        if (cancelled) u();
        else unlisten = u;
      })
      .catch(() => {});
    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, []);

  const conflictedFiles = status?.conflicted ?? [];
  const configured =
    settingsLoaded && model.trim().length > 0 && (provider === "ollama" || hasToken);
  const panelBusy = busy || saving || tokenBusy || testing || modelsBusy || reviewing || sending;

  function changeProvider(next: string) {
    setProvider(next);
    const defaults = PROVIDER_DEFAULTS[next];
    if (defaults) {
      setBaseUrl(defaults.baseUrl);
      setModel(defaults.model);
    }
    setTestResult(null);
    setModels([]);
  }

  async function saveSettings(e: FormEvent) {
    e.preventDefault();
    setSaving(true);
    onError(null);
    try {
      const saved = await setAiSettings({
        provider,
        baseUrl: baseUrl.trim(),
        model: model.trim(),
        mergeInstructions,
        autoApplyProposals: autoApply,
        autoApproveWrites,
        mcpPort: Number.parseInt(mcpPortInput, 10) || 7337,
      });
      setHasToken(saved.hasApiToken);
      setMcpPortInput(String(saved.mcpPort));
      onNotice(
        `Agent settings saved for ${saved.provider === "ollama" ? "Ollama" : "the OpenAI-compatible provider"} (${saved.model})`,
      );
    } catch (err) {
      onError(err instanceof Error ? err.message : String(err));
    } finally {
      setSaving(false);
    }
  }

  async function connectToken(e: FormEvent) {
    e.preventDefault();
    setTokenBusy(true);
    onError(null);
    try {
      await setAiToken(tokenInput);
      setHasToken(true);
      setTokenInput("");
      onNotice("AI token stored in your OS credential store (use “Test connection” to validate it)");
    } catch (err) {
      onError(err instanceof Error ? err.message : String(err));
    } finally {
      setTokenBusy(false);
    }
  }

  async function removeToken() {
    setTokenBusy(true);
    onError(null);
    try {
      await deleteAiToken();
      setHasToken(false);
      onNotice("AI token removed from your OS credential store.");
    } catch (err) {
      onError(err instanceof Error ? err.message : String(err));
    } finally {
      setTokenBusy(false);
    }
  }

  async function runTest() {
    setTesting(true);
    onError(null);
    try {
      const result = await testAiConnection();
      setTestResult(result);
      if (result.models.length > 0) setModels(result.models);
    } catch (err) {
      setTestResult({
        ok: false,
        message: err instanceof Error ? err.message : String(err),
        models: [],
      });
    } finally {
      setTesting(false);
    }
  }

  async function fetchModels() {
    setModelsBusy(true);
    onError(null);
    try {
      const list = await listAiModels();
      setModels(list);
      onNotice(`Found ${list.length} model(s) — pick one from the model field’s suggestions.`);
    } catch (err) {
      onError(err instanceof Error ? err.message : String(err));
    } finally {
      setModelsBusy(false);
    }
  }

  async function toggleMcp() {
    setMcpBusy(true);
    onError(null);
    try {
      const next = mcpStatus?.running
        ? await stopMcpServer()
        : await startMcpServer(Number.parseInt(mcpPortInput, 10) || 7337);
      setMcpStatus(next);
      onNotice(
        next.running
          ? `MCP server listening at ${next.url}`
          : "MCP server stopped.",
      );
    } catch (err) {
      onError(err instanceof Error ? err.message : String(err));
    } finally {
      setMcpBusy(false);
    }
  }

  const mcpUrl = mcpStatus?.url ?? `http://127.0.0.1:${mcpPortInput || "7337"}/mcp`;
  const mcpSnippet = JSON.stringify(
    { mcpServers: { gooeygit: { url: mcpUrl } } },
    null,
    2,
  );

  async function copySnippet() {
    try {
      await navigator.clipboard.writeText(mcpSnippet);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 2000);
    } catch {
      onError("Clipboard unavailable — copy the snippet manually.");
    }
  }

  async function runReview() {
    setReviewing(true);
    onError(null);
    try {
      const result = await agentReviewConflicts(
        repoPath,
        null,
        mergeInstructions.trim() || null,
      );
      setReviews(result);
      const applied = result.filter((r) => r.applied).length;
      const ok = result.filter((r) => !r.error).length;
      onNotice(
        applied > 0
          ? `Agent reviewed ${result.length} conflict(s) and applied ${applied} proposal(s)`
          : ok > 0
            ? `${ok} proposal(s) ready — review each one before applying.`
            : "The agent could not produce proposals — see the notes below.",
      );
      await onRefresh();
    } catch (err) {
      onError(err instanceof Error ? err.message : String(err));
    } finally {
      setReviewing(false);
    }
  }

  async function applyReview(review: AgentFileReview) {
    setApplyingFile(review.file);
    onError(null);
    try {
      const message = await resolveConflictContent(repoPath, review.file, review.proposal);
      setReviews((prev) =>
        prev.map((r) => (r.file === review.file ? { ...r, applied: true } : r)),
      );
      await onRefresh();
      onNotice(message);
    } catch (err) {
      onError(err instanceof Error ? err.message : String(err));
    } finally {
      setApplyingFile(null);
    }
  }

  async function respondApproval(approved: boolean) {
    const pending = pendingApproval;
    if (!pending) return;
    setPendingApproval(null);
    try {
      await approveAgentAction(pending.id, approved);
    } catch (err) {
      onError(err instanceof Error ? err.message : String(err));
    }
  }

  async function sendChat(overrideText?: string) {
    const text = (overrideText ?? chatInput).trim();
    if (!text || sending) return;
    const userMsg: DisplayMsg = { role: "user", content: text };
    const history = [...chatMessages, userMsg].map((m) => ({
      role: m.role,
      content: m.content,
    }));
    setChatMessages((prev) => [...prev, userMsg]);
    if (!overrideText) setChatInput("");
    setSending(true);
    setStreamText("");
    onError(null);
    // Subscribe to streamed token deltas (desktop only; the browser
    // preview uses the final reply from agentChat).
    let unlistenStream: (() => void) | undefined;
    if (isTauri) {
      try {
        unlistenStream = await listen<{ text: string }>("agent-stream", (e) =>
          setStreamText((prev) => prev + e.payload.text),
        );
      } catch {
        unlistenStream = undefined;
      }
    }
    try {
      const result = await agentChat(repoPath, history);
      setChatMessages((prev) => [
        ...prev,
        { role: "assistant", content: result.reply, steps: result.steps },
      ]);
      await onRefresh();
    } catch (err) {
      onError(err instanceof Error ? err.message : String(err));
    } finally {
      unlistenStream?.();
      setStreamText("");
      setSending(false);
    }
  }

  const suggestions = [
    "Explain the current conflicts and suggest how to resolve them",
    "Summarize the working tree and suggest a commit message",
    "Which branches are already merged?",
  ];

  return (
    <div className={`agent-stack${configured ? " configured" : ""}`}>
      <section className="card provider-card-sec">
        <div className="card-head">
          <h3><Icon name="bot" size={18} /> AI provider</h3>
          {configured && (
            <button
              type="button"
              className="small"
              onClick={() => setProviderExpanded((v) => !v)}
              aria-expanded={providerExpanded}
            >
              {providerExpanded ? "Hide settings" : "Settings"}
            </button>
          )}
        </div>
        <div hidden={configured && !providerExpanded}>
        {!settingsLoaded ? (
          <p className="hint">Loading agent settings…</p>
        ) : (
          <>
            <div className="row gap form-group" role="radiogroup" aria-label="AI provider">
              <label className="checkbox-label">
                <input
                  type="radio"
                  name="ai-provider"
                  checked={provider === "ollama"}
                  onChange={() => changeProvider("ollama")}
                />
                Ollama (local, no token)
              </label>
              <label className="checkbox-label">
                <input
                  type="radio"
                  name="ai-provider"
                  checked={provider === "openai-compatible"}
                  onChange={() => changeProvider("openai-compatible")}
                />
                OpenAI-compatible API (token required)
              </label>
            </div>

            <form className="github-create-form" onSubmit={(e) => void saveSettings(e)}>
              <div className="form-row">
                <label htmlFor="ai-base-url">Base URL</label>
                <input
                  id="ai-base-url"
                  value={baseUrl}
                  onChange={(e) => setBaseUrl(e.target.value)}
                  placeholder={
                    provider === "ollama"
                      ? "http://localhost:11434/v1"
                      : "https://api.openai.com/v1"
                  }
                  spellCheck={false}
                />
                <span className="hint">
                  {provider === "ollama"
                    ? "Ollama’s OpenAI-compatible endpoint. Start the server with `ollama serve`."
                    : "Any OpenAI-compatible chat-completions endpoint (OpenAI, OpenRouter, LM Studio, …). A trailing /v1 is fine."}
                </span>
              </div>

              <div className="form-row">
                <label htmlFor="ai-model">Model</label>
                <div className="row gap">
                  <input
                    id="ai-model"
                    value={model}
                    onChange={(e) => setModel(e.target.value)}
                    placeholder={provider === "ollama" ? "llama3.1" : "gpt-4o-mini"}
                    list="ai-model-options"
                    spellCheck={false}
                  />
                  <datalist id="ai-model-options">
                    {models.map((m) => (
                      <option key={m} value={m} />
                    ))}
                  </datalist>
                  <button
                    type="button"
                    disabled={panelBusy}
                    onClick={() => void fetchModels()}
                    title="Ask the provider which models are available"
                  >
                    {modelsBusy ? "Fetching…" : "Fetch models"}
                  </button>
                  <button
                    type="button"
                    disabled={panelBusy}
                    onClick={() => void runTest()}
                    title="Check reachability and credentials"
                  >
                    {testing ? "Testing…" : "Test connection"}
                  </button>
                </div>
                {testResult && (
                  <span className={testResult.ok ? "hint" : "error-text"} role="status">
                    {testResult.ok ? <Icon name="check" size={13} /> : <Icon name="x" size={13} />} 
                    {testResult.message}
                  </span>
                )}
              </div>

              <div className="form-row">
                <label htmlFor="ai-merge-instructions">
                  Merge-review instructions (saved with settings)
                </label>
                <textarea
                  id="ai-merge-instructions"
                  rows={3}
                  value={mergeInstructions}
                  onChange={(e) => setMergeInstructions(e.target.value)}
                  placeholder="e.g. Prefer the current branch when both sides only restyle logging; always keep the feature branch’s auth checks; keep comments from both sides."
                />
              </div>

              <label className="checkbox-label">
                <input
                  type="checkbox"
                  checked={autoApply}
                  onChange={(e) => setAutoApply(e.target.checked)}
                />
                Let the agent apply &amp; stage its conflict proposals automatically
                (you can still abort the merge afterwards)
              </label>

              <label className="checkbox-label">
                <input
                  type="checkbox"
                  checked={autoApproveWrites}
                  onChange={(e) => setAutoApproveWrites(e.target.checked)}
                />
                Auto-approve agent write actions in chat (stage, commit, merge, resolve,
                revert…) — otherwise you’ll approve each one in a prompt
              </label>

              <div className="row gap">
                <button type="submit" className="primary" disabled={panelBusy || !model.trim()}>
                  Save agent settings
                </button>
                {!configured && (
                  <span className="hint">
                    {provider === "ollama"
                      ? "Enter a model name to enable the agent."
                      : "Add an API token below to enable the agent."}
                  </span>
                )}
              </div>
            </form>

            {provider === "openai-compatible" && (
              <form className="github-token-form" onSubmit={(e) => void connectToken(e)}>
                <label htmlFor="ai-token">API token</label>
                <div className="row gap">
                  <input
                    id="ai-token"
                    type="password"
                    value={tokenInput}
                    onChange={(e) => setTokenInput(e.target.value)}
                    placeholder="sk-… (stored in your OS credential store, never shown again)"
                    autoComplete="off"
                    spellCheck={false}
                  />
                  <button type="submit" className="primary" disabled={tokenBusy || !tokenInput.trim()}>
                    {tokenBusy ? "Saving…" : "Save token"}
                  </button>
                  {hasToken && (
                    <button type="button" className="small danger" disabled={tokenBusy} onClick={() => void removeToken()}>
                      Remove token (stored)
                    </button>
                  )}
                </div>
                <p className="hint">
                  The token is validated when you press “Test connection”, and is only ever sent
                  to your configured provider endpoint over HTTPS.{" "}
                  <button
                    type="button"
                    className="link-button"
                    onClick={() => void openExternal("https://platform.openai.com/api-keys")}
                  >
                    OpenAI API keys <Icon name="external" size={12} />
                  </button>
                </p>
              </form>
            )}
          </>
        )}
        </div>
      </section>

      <section className="card mcp-card-sec">
        <h3><Icon name="plug" size={18} /> MCP server (let external models drive GooeyGit)</h3>
        <p className="hint">
          GooeyGit can serve its git tools (status, diffs, branches, merge preview, conflict
          content, staging, commits, merged-content saves) over MCP on localhost, so an
          MCP-capable client — Claude Desktop, Cursor, or an Ollama host with MCP support — can
          operate on this repository. Push/pull branch deletion are deliberately not exposed.
        </p>
        <div className="row gap">
          <span>
            Status:{" "}
            <strong>{mcpStatus?.running ? `running at ${mcpStatus.url}` : "stopped"}</strong>
          </span>
          <label className="checkbox-label">
            Port{" "}
            <input
              type="number"
              min={1}
              max={65535}
              value={mcpPortInput}
              onChange={(e) => setMcpPortInput(e.target.value)}
              className="mcp-port-input"
              aria-label="MCP port"
            />
          </label>
          <button
            type="button"
            className="primary"
            disabled={mcpBusy || busy}
            onClick={() => void toggleMcp()}
          >
            {mcpBusy ? "Working…" : mcpStatus?.running ? "Stop MCP server" : "Start MCP server"}
          </button>
        </div>
        <p className="hint">Client configuration snippet:</p>
        <pre className="diff mcp-snippet">{mcpSnippet}</pre>
        <button type="button" className="small" onClick={() => void copySnippet()}>
          {copied ? (
            <>
              <Icon name="check" size={12} /> Copied
            </>
          ) : (
            "Copy snippet"
          )}
        </button>
      </section>

      <section className="card review-card-sec">
        <h3><Icon name="bot" size={18} /> Agent conflict review</h3>
        {conflictedFiles.length === 0 ? (
          <p className="hint">
            No merge conflicts right now. When a merge produces conflicts, the agent can review
            each file against your instructions above and propose a resolution.
          </p>
        ) : (
          <>
            <p className="hint">
              Conflicted: <span className="mono">{conflictedFiles.join(", ")}</span>. The agent
              reads base/ours/theirs for each file and drafts a merged version — nothing is
              applied unless you (or the auto-apply setting) say so.
            </p>
            <div className="row gap">
              <button
                type="button"
                className="primary"
                disabled={!configured || reviewing || busy}
                onClick={() => void runReview()}
              >
                {reviewing ? "Agent is reviewing…" : "Review all conflicts with agent"}
              </button>
              {!configured && <span className="hint">Configure a provider above first.</span>}
            </div>
          </>
        )}

        {reviews.map((review) => (
          <div className="hunk-card review-card" key={review.file}>
            <header className="hunk-header">
              <strong className="mono">{review.file}</strong>
              {review.applied ? (
                <span className="badge ok">applied &amp; staged</span>
              ) : review.error ? (
                <span className="badge warn">needs attention</span>
              ) : (
                <span className="badge">proposal ready</span>
              )}
            </header>
            {review.error ? (
              <div className="banner warn">{review.error}</div>
            ) : (
              <>
                {review.explanation && <p className="review-explanation">{review.explanation}</p>}
                <details>
                  <summary>Proposed merged content</summary>
                  <pre className="diff">{review.proposal}</pre>
                </details>
                {!review.applied && (
                  <div className="row gap review-actions">
                    <button
                      type="button"
                      className="small primary"
                      disabled={applyingFile === review.file || busy}
                      onClick={() => void applyReview(review)}
                    >
                      {applyingFile === review.file ? "Applying…" : "Apply & stage proposal"}
                    </button>
                    <button
                      type="button"
                      className="small"
                      disabled={busy}
                      onClick={() => onOpenEditor(review.file, review.proposal)}
                    >
                      <Icon name="pencil" size={14} /> Open in conflict editor
                    </button>
                  </div>
                )}
              </>
            )}
          </div>
        ))}
      </section>

      <section className="card chat-card-sec">
        <h3><Icon name="chat" size={18} /> Chat with the agent</h3>
        <p className="hint">
          The agent can inspect this repository with tools (status, diffs, branches, conflicts,
          merge previews) and — when you ask — stage files, commit, merge, or write a merged
          conflict resolution. It cannot push, pull, or delete branches.
        </p>

        <div className="chat-messages" aria-live="polite">
          {chatMessages.length === 0 ? (
            <p className="hint">No messages yet. Try a suggestion below.</p>
          ) : (
            chatMessages.map((msg, i) => (
              <div key={i} className={`chat-msg ${msg.role}`}>
                <div>{msg.content}</div>
                {msg.steps && msg.steps.length > 0 && (
                  <div className="chat-steps">
                    {msg.steps.map((step, j) => (
                      <div key={j} className="mono">
                        <Icon name="tool" size={12} /> {step.tool} {step.ok ? <Icon name="check" size={12} /> : <Icon name="x" size={12} />} — {step.summary}
                      </div>
                    ))}
                  </div>
                )}
              </div>
            ))
          )}
          {sending && streamText && (
            <div className="chat-msg assistant streaming">
              {streamText}
              <span className="stream-cursor" aria-hidden="true" />
            </div>
          )}
          {sending && !streamText && (
            <p className="hint">Agent is thinking… (tool calls appear when it replies)</p>
          )}
        </div>

        <div className="row gap suggestion-row">
          {suggestions.map((s) => (
            <button
              key={s}
              type="button"
              className="small"
              disabled={!configured || sending}
              onClick={() => void sendChat(s)}
            >
              {s}
            </button>
          ))}
        </div>

        <form
          className="row gap chat-input-row"
          onSubmit={(e) => {
            e.preventDefault();
            void sendChat();
          }}
        >
          <input
            value={chatInput}
            onChange={(e) => setChatInput(e.target.value)}
            placeholder={
              configured
                ? "Ask the agent about this repo…"
                : "Configure a provider above to enable chat."
            }
            aria-label="Message to the agent"
          />
          <button type="submit" className="primary" disabled={!configured || sending || !chatInput.trim()}>
            {sending ? "Sending…" : "Send"}
          </button>
        </form>
      </section>

      {pendingApproval && (
        <div className="modal-overlay" role="alertdialog" aria-modal="true" aria-label="Agent action approval">
          <div className="modal-panel approval-panel">
            <header className="modal-header">
              <h3>
                <Icon name="alert" size={18} /> Agent wants to make a change
              </h3>
            </header>
            <p className="approval-summary">
              <strong className="mono">{pendingApproval.tool}</strong> — {pendingApproval.summary}
            </p>
            <p className="hint">
              The agent is paused until you decide. Denying skips this action and tells the agent
              not to retry it.
            </p>
            <footer className="modal-footer">
              <button type="button" onClick={() => void respondApproval(false)}>
                Deny
              </button>
              <button type="button" className="primary" onClick={() => void respondApproval(true)}>
                <Icon name="check" size={15} /> Approve
              </button>
            </footer>
          </div>
        </div>
      )}
    </div>
  );
}
