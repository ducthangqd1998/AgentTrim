import { formatSize, providerNames } from "../../inventory";
import type { AutoReport, CleanupReport } from "../../inventory";

export function shortFailureReason(reason: string) {
  return reason
    .replace(/^Codex refused:\s*/i, "")
    .replace(
      /\b([0-9a-f]{8})-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\b/gi,
      "$1…",
    );
}

export function autoNotice(result: AutoReport) {
  const parts: string[] = [];
  if (result.deleted > 0)
    parts.push(
      `Auto-deleted ${result.deleted.toLocaleString()} ${result.deleted === 1 ? "conversation" : "conversations"} (${formatSize(String(result.bytes))})`,
      result.backups.some((backup) => backup.kind === "folder")
        ? "Backup in app data folder"
        : "Backup in Trash",
    );
  if (result.failed > 0)
    parts.push(
      `${result.failed.toLocaleString()} failed${result.firstFailure ? ` (${shortFailureReason(result.firstFailure)})` : ""}`,
    );
  if (result.kept)
    parts.push(
      `${result.kept.toLocaleString()} kept (excluded path or no project)`,
    );
  for (const skip of result.skipped)
    parts.push(`Skipped ${providerNames[skip.provider]}: ${skip.reason}`);
  return {
    text: parts.join(" · "),
    error: result.failed > 0 || result.skipped.length > 0,
  };
}

export function cleanupNotice(result: CleanupReport) {
  const parts = [
    `Deleted ${result.deleted.toLocaleString()} ${result.deleted === 1 ? "conversation" : "conversations"} (${formatSize(result.bytes)})`,
  ];
  if (result.backup?.kind === "trash") parts.push("Backup in Trash");
  else if (result.backup?.kind === "folder")
    parts.push(`Backup at ${result.backup.path}`);
  if (result.alsoRemoved?.length)
    parts.push(
      `Codex also removed ${result.alsoRemoved.length.toLocaleString()} subagent ${result.alsoRemoved.length === 1 ? "thread" : "threads"} (in backup)`,
    );
  if (result.skipped?.length)
    parts.push(
      `${result.skipped.length.toLocaleString()} kept (excluded path)`,
    );
  if (result.failed.length)
    parts.push(
      `${result.failed.length.toLocaleString()} failed (${shortFailureReason(result.failed[0].reason)})`,
    );
  return { text: parts.join(" · "), error: result.failed.length > 0 };
}
