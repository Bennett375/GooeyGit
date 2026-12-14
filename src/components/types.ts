/** Shared prop types for the repo-detail panels. */

export type RepoPath = string;

/**
 * Runs a backend action that resolves to a user-facing message:
 * shows the message (or the error), then refreshes repo state.
 * Resolves to `true` on success so callers can clear form fields.
 */
export type RunAction = (action: () => Promise<string>) => Promise<boolean>;
