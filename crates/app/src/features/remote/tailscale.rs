//! Asks the `tailscale` CLI where this computer is in its tailnet.

use std::path::PathBuf;

use gentle_core::remote::tailscale::{self, Node, Unavailable};

/// Why the bridge has no address to listen on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Missing {
    /// No `tailscale` CLI on the PATH or in Tailscale's app.
    NotInstalled,
    /// The CLI failed (Tailscale's service not running, …): its first line.
    Failed(String),
    Unavailable(Unavailable),
    /// The local network route, without a private IPv4 address.
    NoLocalAddress,
}

/// This computer's Tailscale node, from `tailscale status --json`.
pub fn node() -> Result<Node, Missing> {
    let program = program().ok_or(Missing::NotInstalled)?;
    let output = pi_rpc::command(&program)
        .args(["status", "--json"])
        .env("PATH", pi_rpc::child_path())
        .output()
        .map_err(|e| Missing::Failed(e.to_string()))?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    match tailscale::node(&stdout) {
        Ok(node) => Ok(node),
        // `status --json` still prints the state when Tailscale is stopped.
        Err(Unavailable::Unreadable) if !output.status.success() => {
            let stderr = String::from_utf8_lossy(&output.stderr);
            let line = stderr.lines().find(|line| !line.trim().is_empty());
            Err(Missing::Failed(
                line.unwrap_or("tailscale status failed").trim().to_owned(),
            ))
        }
        Err(unavailable) => Err(Missing::Unavailable(unavailable)),
    }
}

/// The CLI on the PATH, else the one inside Tailscale's app.
fn program() -> Option<PathBuf> {
    pi_rpc::find_program("tailscale").or_else(|| {
        let bundled = if cfg!(target_os = "macos") {
            Some(PathBuf::from(
                "/Applications/Tailscale.app/Contents/MacOS/Tailscale",
            ))
        } else if cfg!(windows) {
            std::env::var_os("ProgramFiles")
                .map(|dir| PathBuf::from(dir).join("Tailscale").join("tailscale.exe"))
        } else {
            None
        };
        bundled.filter(|path| path.is_file())
    })
}
