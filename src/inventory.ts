// Stable import path for the UI while modules move: re-exports the typed model, IPC
// wrappers, formatting, platform helpers and demo data.
export * from "./lib/types";
export * from "./lib/ipc";
export * from "./lib/errors";
export * from "./lib/format";
export * from "./lib/platform";
export * from "./demo/inventory";
export * from "./demo/history";
