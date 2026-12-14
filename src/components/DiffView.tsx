/** Renders unified-diff text with per-line coloring (add/del/hunk/header). */

function lineClass(line: string): string {
  if (
    line.startsWith("diff --git") ||
    line.startsWith("index ") ||
    line.startsWith("--- ") ||
    line.startsWith("+++ ")
  ) {
    return "diff-file";
  }
  if (line.startsWith("@@")) return "diff-hunk";
  if (line.startsWith("+")) return "diff-add";
  if (line.startsWith("-")) return "diff-del";
  return "diff-ctx";
}

export default function DiffView({ text }: { text: string }) {
  const lines = text.split("\n");
  return (
    <div className="diff-view" role="log" aria-label="Diff">
      {lines.map((line, i) => (
        <div key={i} className={lineClass(line)}>
          {line || " "}
        </div>
      ))}
    </div>
  );
}
