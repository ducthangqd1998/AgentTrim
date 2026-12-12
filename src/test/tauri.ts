// A scriptable stand-in for the Tauri IPC bridge. Tests register a handler per command and
// inspect the calls made; event listeners are tracked so tests can emit events and check
// that every listener was removed.
type Handler = (args: Record<string, unknown>) => unknown;
type Listener = (event: { payload: unknown }) => void;

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason: unknown) => void;
  const promise = new Promise<T>((done, fail) => {
    resolve = done;
    reject = fail;
  });
  return { promise, resolve, reject };
}

class FakeTauri {
  handlers = new Map<string, Handler>();
  calls: { command: string; args: Record<string, unknown> }[] = [];
  listeners = new Map<string, Set<Listener>>();

  reset() {
    this.handlers.clear();
    this.calls = [];
    this.listeners.clear();
  }

  /** Answers `command` with `handler`, or with a fixed value. */
  on(command: string, handler: Handler | unknown) {
    this.handlers.set(
      command,
      typeof handler === "function" ? (handler as Handler) : () => handler,
    );
  }

  /** Answers `command` later: returns controls to resolve or reject each call. */
  hold(command: string) {
    const pending: ReturnType<typeof deferred<unknown>>[] = [];
    this.on(command, () => {
      const next = deferred<unknown>();
      pending.push(next);
      return next.promise;
    });
    return pending;
  }

  callsTo(command: string) {
    return this.calls.filter((call) => call.command === command);
  }

  async invoke(command: string, args: Record<string, unknown> = {}) {
    this.calls.push({ command, args });
    const handler = this.handlers.get(command);
    if (!handler) throw new Error(`Unexpected IPC call: ${command}`);
    return handler(args);
  }

  async listen(event: string, listener: Listener) {
    const set = this.listeners.get(event) ?? new Set();
    set.add(listener);
    this.listeners.set(event, set);
    return () => {
      set.delete(listener);
    };
  }

  emit(event: string, payload: unknown) {
    for (const listener of this.listeners.get(event) ?? []) listener({ payload });
  }

  listenerCount(event: string) {
    return this.listeners.get(event)?.size ?? 0;
  }
}

export const tauri = new FakeTauri();
