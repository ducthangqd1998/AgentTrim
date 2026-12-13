import { render, screen } from "@testing-library/preact";
import { expect, it, vi } from "vitest";

it("runs the browser preview on synthetic data without calling Tauri", async () => {
  vi.resetModules();
  const invoke = vi.fn(() => Promise.reject(new Error("no Tauri in the browser")));
  vi.doMock("@tauri-apps/api/core", () => ({
    isTauri: () => false,
    invoke,
    Channel: class {},
  }));
  const { App } = await import("./app");
  render(<App />);
  await screen.findAllByText(/atlas/);
  await new Promise((done) => setTimeout(done, 20));
  expect(invoke).not.toHaveBeenCalled();
  vi.doUnmock("@tauri-apps/api/core");
  // Importing the whole app fresh is slow when every test file runs at once.
}, 20_000);
