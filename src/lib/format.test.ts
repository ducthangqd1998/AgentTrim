import { describe, expect, it } from "vitest";
import {
  compareGroups,
  formatDate,
  formatSize,
  groupLabels,
  shortPath,
} from "./format";
import type { Group } from "./types";

const group = (
  project: string | null,
  bytes = "1",
  provider: Group["provider"] = "codex",
): Group => ({
  provider,
  project,
  bytes,
  count: 1,
  modifiedAt: null,
});

describe("format", () => {
  it("formats byte counts beyond JavaScript's safe integers exactly", () => {
    expect(
      BigInt("18446744073709551615") > BigInt(Number.MAX_SAFE_INTEGER),
    ).toBe(true);
    expect(formatSize("18446744073709551615")).toBe("16 EiB");
    expect(formatSize("9007199254740993")).toBe("8 PiB");
    expect(formatSize("0")).toBe("0 B");
    expect(formatSize("1536")).toBe("1.5 KiB");
  });

  it("names a missing date instead of showing the epoch", () => {
    expect(formatDate(null)).toBe("Unknown");
    expect(formatDate(Math.floor(Date.now() / 1000))).toMatch(/^Today at /);
  });

  it("tells apart projects that share a folder name", () => {
    const groups = [
      group("/a/app"),
      group("/b/app"),
      group("/c/solo"),
      group(null, "1", "claude"),
    ];
    const label = groupLabels(groups);
    expect(label(groups[0])).toBe("a/app");
    expect(label(groups[1])).toBe("b/app");
    expect(label(groups[2])).toBe("solo");
    expect(label(groups[3])).toBe("Unassigned (Claude Code)");
  });

  it("sorts groups by exact size, larger first", () => {
    const big = group("/x", "18446744073709551615");
    const almost = group("/y", "18446744073709551614");
    expect(compareGroups(big, almost, "size")).toBeLessThan(0);
    expect(compareGroups(almost, big, "size")).toBeGreaterThan(0);
  });

  it("abbreviates home folders", () => {
    expect(shortPath("/Users/me/work")).toBe("~/work");
    expect(shortPath("/home/me")).toBe("~");
    expect(shortPath("C:\\Users\\me\\work")).toBe("~\\work");
    expect(shortPath("/opt/work")).toBe("/opt/work");
  });
});
