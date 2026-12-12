//! Antigravity: deleting conversations with `agy conversations clean`.

use super::*;
use crate::error::short_reason;

pub(super) fn agy_clean(agy: &Path, app_data_dir: &str, id: &str) -> Result<(), String> {
    let mut command = Command::new(agy);
    command
        .arg(format!("--app_data_dir={app_data_dir}"))
        .args(["conversations", "clean", "--yes", id])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    hide_window(&mut command);
    let mut child = command
        .spawn()
        .map_err(|error| format!("Could not start Antigravity: {error}"))?;
    // Read stderr on the side, so a full pipe never stalls agy.
    let (send, receive) = mpsc::channel();
    if let Some(mut stderr) = child.stderr.take() {
        thread::spawn(move || {
            let mut text = Vec::new();
            let _ = std::io::Read::read_to_end(&mut stderr, &mut text);
            let _ = send.send(text);
        });
    }
    let status =
        wait_or_kill(&mut child, CALL_TIMEOUT).map_err(|reason| format!("Antigravity {reason}"))?;
    if status.success() {
        Ok(())
    } else {
        let stderr = receive
            .recv_timeout(Duration::from_secs(1))
            .unwrap_or_default();
        let text = String::from_utf8_lossy(&stderr);
        let line = text
            .lines()
            .find(|line| !line.trim().is_empty())
            .unwrap_or("unknown error");
        Err(format!("Antigravity refused: {}", short_reason(line)))
    }
}

pub(super) fn find_agy(home: &Path) -> Result<PathBuf, String> {
    let mut candidates = vec![home.join(".gemini/bin").join(exe("agy"))];
    candidates.extend(
        common_bins(home)
            .into_iter()
            .map(|dir| dir.join(exe("agy"))),
    );
    candidates
        .into_iter()
        .find(|path| path.is_file())
        .ok_or_else(|| {
            "The Antigravity CLI (agy) was not found. Install it from Antigravity, then try again."
                .into()
        })
}
