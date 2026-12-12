//! Codex: deleting threads through `codex app-server`, and backing up the threads a deletion can take along.

use super::*;
use crate::error::short_reason;

/// `thread/delete` requests written to the Codex app server before reading their answers.
/// Pipelining hides the per-request round trip; a small window keeps a hung server cheap.
pub(super) const CODEX_BATCH: usize = 16;

/// Deletes Codex threads by ID under a Codex home; one outcome per ID, in order.
pub(super) type CodexDelete =
    fn(&Path, &Path, &[&str], &mut dyn FnMut(usize, usize, &str)) -> Vec<Result<(), String>>;

/// Most bytes copied, rather than hard-linked, when backing up the Codex rollouts outside a
/// selection. Past this the cleanup is refused instead of filling the disk.
pub(super) const CODEX_COPY_BUDGET: u64 = 2 * 1024 * 1024 * 1024;

/// Most rollouts and folders examined when backing up the rest of a Codex home.
pub(super) const CODEX_REST_LIMIT: usize = 200_000;

/// Hard-links (or, within a budget, copies) every Codex rollout not in `selected` into the
/// backup, keeping its path. Returns their paths relative to the root. Any failure removes
/// what was staged and refuses the cleanup.
pub(super) fn back_up_codex_rest(
    root: &Path,
    staging: &Path,
    selected: &HashSet<&str>,
) -> Result<Vec<String>, String> {
    let mut staged = Vec::new();
    let mut copied = 0u64;
    let mut seen = 0usize;
    let result = (|| {
        let mut pending: Vec<PathBuf> = ["sessions", "archived_sessions"]
            .iter()
            .map(PathBuf::from)
            .collect();
        while let Some(relative) = pending.pop() {
            let dir = inside(root, &relative.to_string_lossy())?;
            let items = match fs::read_dir(&dir) {
                Ok(items) => items,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(_) => return Err(CODEX_REST_FAILED.to_owned()),
            };
            for item in items {
                seen += 1;
                if seen > CODEX_REST_LIMIT {
                    return Err(CODEX_REST_FAILED.to_owned());
                }
                let item = item.map_err(|_| CODEX_REST_FAILED.to_owned())?;
                let kind = item.file_type().map_err(|_| CODEX_REST_FAILED.to_owned())?;
                let child = relative.join(item.file_name());
                if kind.is_dir() {
                    pending.push(child);
                    continue;
                }
                let name = item.file_name();
                let name = name.to_string_lossy();
                let text = child.to_string_lossy().into_owned();
                if !kind.is_file() || !name.starts_with("rollout-") || selected.contains(&*text) {
                    continue;
                }
                let target = staging.join(folder_name(Provider::Codex)).join(&child);
                if let Some(parent) = target.parent() {
                    fs::create_dir_all(parent).map_err(|_| CODEX_REST_FAILED.to_owned())?;
                }
                if fs::hard_link(item.path(), &target).is_err() {
                    let len = item.metadata().map(|meta| meta.len()).unwrap_or(u64::MAX);
                    copied = copied.saturating_add(len);
                    if copied > CODEX_COPY_BUDGET {
                        return Err(CODEX_REST_FAILED.to_owned());
                    }
                    fs::copy(item.path(), &target).map_err(|_| CODEX_REST_FAILED.to_owned())?;
                }
                staged.push(text);
            }
        }
        Ok(())
    })();
    match result {
        Ok(()) => Ok(staged),
        Err(reason) => {
            for relative in &staged {
                let _ = fs::remove_file(staging.join(folder_name(Provider::Codex)).join(relative));
            }
            Err(reason)
        }
    }
}

pub(super) use crate::error::CODEX_REST_FAILED;

/// After a Codex deletion: drops the backup of each rollout outside the selection that is
/// still in place, and returns the IDs of those Codex removed, whose backup stays.
pub(super) fn settle_codex_rest(root: &Path, staging: &Path, rest: &[String]) -> Vec<String> {
    let mut removed = Vec::new();
    for relative in rest {
        let still_there =
            inside(root, relative).is_ok_and(|path| fs::symlink_metadata(path).is_ok());
        if still_there {
            let _ = fs::remove_file(staging.join(folder_name(Provider::Codex)).join(relative));
        } else if let Some(id) = rollout_id(relative)
            && !removed.contains(&id)
        {
            removed.push(id);
        }
    }
    removed
}

/// Puts a thread's rollouts back from the backup, where Codex removed them along with a
/// selected thread. Only paths that are gone are written, so nothing is overwritten.
pub(super) fn put_back_codex(
    root: &Path,
    staging: &Path,
    rest: &[String],
    id: &str,
) -> Result<(), String> {
    let mut found = false;
    for relative in rest
        .iter()
        .filter(|relative| rollout_id(relative).as_deref() == Some(id))
    {
        let target = inside(root, relative)?;
        if fs::symlink_metadata(&target).is_ok() {
            continue;
        }
        let saved = staging.join(folder_name(Provider::Codex)).join(relative);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|_| PUT_BACK_FAILED.to_owned())?;
        }
        if fs::hard_link(&saved, &target).is_err() {
            fs::copy(&saved, &target).map_err(|_| PUT_BACK_FAILED.to_owned())?;
        }
        found = true;
    }
    if found {
        Ok(())
    } else {
        Err(PUT_BACK_FAILED.to_owned())
    }
}

const PUT_BACK_FAILED: &str = "A pinned thread could not be put back; it is in the backup.";

/// The thread ID at the end of a rollout file name.
pub(super) fn rollout_id(relative: &str) -> Option<String> {
    let name = Path::new(relative).file_name()?.to_str()?;
    let stem = name
        .strip_suffix(".jsonl.zst")
        .or_else(|| name.strip_suffix(".jsonl"))?;
    let id = stem.get(stem.len().checked_sub(36)?..)?;
    is_uuid(id).then(|| id.to_owned())
}

/// Deletes threads with the Codex app server, one `thread/delete` request each.
pub(super) fn codex_delete(
    codex: &Path,
    codex_home: &Path,
    ids: &[&str],
    on_progress: &mut dyn FnMut(usize, usize, &str),
) -> Vec<Result<(), String>> {
    if ids.is_empty() {
        return Vec::new();
    }
    let failure = |message: String| ids.iter().map(|_| Err(message.clone())).collect();
    let mut command = Command::new(codex);
    command
        .arg("app-server")
        .env("CODEX_HOME", codex_home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    hide_window(&mut command);
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => return failure(format!("Could not start Codex: {error}")),
    };
    let mut server = Server::new(&mut child);
    let outcome = (|| {
        server.call(
            "initialize",
            serde_json::json!({
                "clientInfo": { "name": "agenttrim", "title": "AgentTrim", "version": env!("CARGO_PKG_VERSION") }
            }),
        )?;
        server.notify("initialized")?;
        let total = ids.len();
        let mut results: Vec<Option<Result<(), String>>> = vec![None; total];
        let mut completed = 0usize;
        let mut stopped = None;
        for (chunk_idx, chunk) in ids.chunks(CODEX_BATCH).enumerate() {
            let offset = chunk_idx * CODEX_BATCH;
            let batch: Vec<serde_json::Value> = chunk
                .iter()
                .map(|id| serde_json::json!({ "threadId": id }))
                .collect();
            let status = server.call_batch("thread/delete", &batch, |local, outcome| {
                results[offset + local] = Some(outcome.map(|_| ()));
                completed += 1;
                on_progress(completed, total, chunk[local]);
            });
            // A dead or hung server would fail every later batch too; stop asking it.
            if let Err(message) = status {
                stopped = Some(message);
                break;
            }
        }
        let unanswered = stopped.unwrap_or_else(|| "Codex did not answer.".to_owned());
        Ok::<_, String>(
            results
                .into_iter()
                .map(|result| result.unwrap_or_else(|| Err(unanswered.clone())))
                .collect(),
        )
    })();
    drop(server);
    let _ = child.kill();
    let _ = child.wait();
    outcome.unwrap_or_else(failure)
}

/// A minimal JSON-RPC client over the app server's stdio, one JSON object per line.
pub(super) struct Server<'a> {
    stdin: Option<std::process::ChildStdin>,
    lines: mpsc::Receiver<String>,
    next: u64,
    _child: std::marker::PhantomData<&'a mut Child>,
}

impl<'a> Server<'a> {
    fn new(child: &'a mut Child) -> Self {
        let (send, lines) = mpsc::channel();
        if let Some(stdout) = child.stdout.take() {
            thread::spawn(move || {
                for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                    if send.send(line).is_err() {
                        break;
                    }
                }
            });
        }
        Self {
            stdin: child.stdin.take(),
            lines,
            next: 0,
            _child: std::marker::PhantomData,
        }
    }

    fn write(&mut self, message: serde_json::Value) -> Result<(), String> {
        let stdin = self.stdin.as_mut().ok_or("Codex closed its input.")?;
        writeln!(stdin, "{message}")
            .and_then(|()| stdin.flush())
            .map_err(|_| "Codex stopped responding.".to_owned())
    }

    fn notify(&mut self, method: &str) -> Result<(), String> {
        self.write(serde_json::json!({ "method": method }))
    }

    fn call(
        &mut self,
        method: &str,
        params: serde_json::Value,
    ) -> Result<serde_json::Value, String> {
        self.next += 1;
        let id = self.next;
        self.write(serde_json::json!({ "id": id, "method": method, "params": params }))?;
        loop {
            let line = self
                .lines
                .recv_timeout(CALL_TIMEOUT)
                .map_err(|_| "Codex did not answer in time.".to_owned())?;
            let Ok(message) = serde_json::from_str::<serde_json::Value>(&line) else {
                continue;
            };
            if message.get("id").and_then(serde_json::Value::as_u64) != Some(id) {
                continue;
            }
            if let Some(error) = message.get("error") {
                let text = error
                    .get("message")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("unknown error");
                return Err(format!("Codex refused: {}", short_reason(text)));
            }
            return Ok(message.get("result").cloned().unwrap_or_default());
        }
    }

    /// Writes every request before reading any answer, then reports each answer through
    /// `on_answer` with the request's index. `Err` means the server stopped answering: the
    /// requests not yet reported got no answer and may or may not have run.
    fn call_batch(
        &mut self,
        method: &str,
        params_list: &[serde_json::Value],
        mut on_answer: impl FnMut(usize, Result<serde_json::Value, String>),
    ) -> Result<(), String> {
        let mut pending = HashMap::with_capacity(params_list.len());
        for params in params_list {
            self.next += 1;
            pending.insert(self.next, pending.len());
            let message =
                serde_json::json!({ "id": self.next, "method": method, "params": params });
            let stdin = self.stdin.as_mut().ok_or("Codex closed its input.")?;
            writeln!(stdin, "{message}").map_err(|_| "Codex stopped responding.".to_owned())?;
        }
        self.stdin
            .as_mut()
            .ok_or("Codex closed its input.")?
            .flush()
            .map_err(|_| "Codex stopped responding.".to_owned())?;
        while !pending.is_empty() {
            let line = self
                .lines
                .recv_timeout(CALL_TIMEOUT)
                .map_err(|_| "Codex did not answer in time.".to_owned())?;
            let Ok(message) = serde_json::from_str::<serde_json::Value>(&line) else {
                continue;
            };
            let Some(index) = message
                .get("id")
                .and_then(serde_json::Value::as_u64)
                .and_then(|id| pending.remove(&id))
            else {
                continue;
            };
            let outcome = match message.get("error") {
                Some(error) => Err(format!(
                    "Codex refused: {}",
                    short_reason(
                        error
                            .get("message")
                            .and_then(serde_json::Value::as_str)
                            .unwrap_or("unknown error")
                    )
                )),
                None => Ok(message.get("result").cloned().unwrap_or_default()),
            };
            on_answer(index, outcome);
        }
        Ok(())
    }
}

/// Whether a Codex app server is running. A second server on the same home could race it.
pub(super) fn codex_server_running() -> bool {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
    // If the process list is unavailable, the provider's own locks remain the safeguard.
    let Ok(mut system) = System::new() else {
        return false;
    };
    system.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing()
            .with_cmd(UpdateKind::Always)
            .with_exe(UpdateKind::Always),
    );
    system.processes().values().any(|process| {
        let name = process.name().to_string_lossy().to_ascii_lowercase();
        (name == "codex" || name == "codex.exe")
            && process.cmd().iter().any(|arg| arg == "app-server")
    })
}

pub(super) fn find_codex(home: &Path) -> Result<PathBuf, String> {
    let mut candidates = vec![
        PathBuf::from("/Applications/ChatGPT.app/Contents/Resources/codex-cli/bin/codex"),
        PathBuf::from("/Applications/Codex.app/Contents/Resources/codex"),
        home.join("Applications/ChatGPT.app/Contents/Resources/codex-cli/bin/codex"),
    ];
    candidates.extend(
        common_bins(home)
            .into_iter()
            .map(|dir| dir.join(exe("codex"))),
    );
    candidates
        .into_iter()
        .find(|path| path.is_file())
        .ok_or_else(|| "Codex was not found. Install the Codex CLI or the ChatGPT app.".into())
}
