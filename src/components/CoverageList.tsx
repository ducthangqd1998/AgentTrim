import { providerNames } from "../inventory";
import type { Coverage } from "../inventory";

export const issues: Record<string, string> = {
  missingPath: "Folder missing or changed",
  permissionDenied: "Permission denied",
  unsafeOrUnsupportedRoot: "Folder path is not supported",
  unsupportedLayout: "Storage layout was not recognized",
  unsupportedPlatform: "Scanning is not supported on this OS",
  skippedSpecialFile: "Special file skipped",
  depthLimit: "Directory depth limit reached",
  entryLimit: "Scan entry limit reached",
  ioError: "Filesystem error",
};

export function CoverageList({ sources }: { sources: Coverage[] }) {
  const rows = sources.flatMap((source) =>
    Object.entries(source.issues)
      .filter(([key]) => key in issues)
      .map(([key, count]) => ({ provider: source.provider, key, count })),
  );
  if (!rows.length) return null;
  return (
    <ul class="coverage" aria-label="Scan coverage issues">
      {rows.map(({ provider, key, count }) => (
        <li key={`${provider}:${key}`}>
          <strong>{providerNames[provider]}</strong> · {issues[key]}{" "}
          {count > 1 ? `(${count})` : ""}
        </li>
      ))}
    </ul>
  );
}
