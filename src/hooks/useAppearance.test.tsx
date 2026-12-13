import { renderHook } from "@testing-library/preact";
import { describe, expect, it } from "vitest";
import { appearanceKey, normalizeAccent, savedAppearance, useAppearance } from "./useAppearance";

describe("useAppearance", () => {
  it("applies the appearance and caches it for the next launch", () => {
    const appearance = { theme: "dark" as const, transparency: false, accent: "amber" as const };
    renderHook(() => useAppearance(appearance));
    expect(document.documentElement.dataset.theme).toBe("dark");
    expect(document.documentElement.dataset.transparency).toBe("off");
    expect(document.documentElement.dataset.accent).toBe("amber");
    expect(savedAppearance()).toEqual(appearance);
  });

  it("ignores a broken cache and maps renamed accents", () => {
    localStorage.setItem(appearanceKey, "{");
    expect(savedAppearance()).toBeNull();
    localStorage.setItem(appearanceKey, JSON.stringify({ theme: "neon", transparency: true }));
    expect(savedAppearance()).toBeNull();
    expect(normalizeAccent("teal")).toBe("sky");
    expect(normalizeAccent("rose")).toBe("coral");
    expect(normalizeAccent(42)).toBe("blue");
  });
});
