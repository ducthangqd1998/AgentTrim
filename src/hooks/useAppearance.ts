// Theme, transparency and accent: applied to the document and cached for the next launch,
// so the first frame already uses the chosen theme. Nothing here touches scans or IPC.
import { useEffect } from "preact/hooks";
import type { Accent, Appearance } from "../inventory";

export const appearanceKey = "agenttrim.appearance";

const accents: readonly Accent[] = ["blue", "sky", "emerald", "amber", "coral", "graphite"];

export function normalizeAccent(value: unknown): Accent {
  if (value === "teal") return "sky";
  if (value === "rose") return "coral";
  return typeof value === "string" && (accents as readonly string[]).includes(value)
    ? (value as Accent)
    : "blue";
}

/** The appearance cached from the last session, so the first frame uses the chosen theme. */
export function savedAppearance(): Appearance | null {
  try {
    const saved = JSON.parse(localStorage.getItem(appearanceKey) ?? "null");
    if (
      !saved ||
      !["system", "light", "dark"].includes(saved.theme) ||
      typeof saved.transparency !== "boolean"
    ) {
      return null;
    }
    const accent = normalizeAccent(saved.accent);
    return { theme: saved.theme, transparency: saved.transparency, accent };
  } catch {
    return null;
  }
}

export function applyAppearance({ theme, transparency, accent }: Appearance) {
  document.documentElement.dataset.theme = theme;
  document.documentElement.dataset.transparency = transparency ? "on" : "off";
  document.documentElement.dataset.accent = normalizeAccent(accent);
}

/** Applies `appearance` whenever it changes and caches it for the next launch. */
export function useAppearance(appearance: Appearance) {
  useEffect(() => {
    applyAppearance(appearance);
    try {
      localStorage.setItem(appearanceKey, JSON.stringify(appearance));
    } catch {
      // Storage can be unavailable; the theme then resolves after settings load.
    }
  }, [appearance]);
}
