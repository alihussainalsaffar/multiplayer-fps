//! "Practice vs bots": start a private server on this machine and join it.
//!
//! The server is the ordinary server binary, run as a child process, so a
//! practice match plays by exactly the same rules as an online one. It is
//! killed when the practice session ends.

use std::net::UdpSocket;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};

pub struct PracticeOptions {
    pub bots: u32,
    pub level: u32,
    pub mode: &'static str,
    pub skill: &'static str,
}

impl Default for PracticeOptions {
    fn default() -> Self {
        PracticeOptions {
            bots: 5,
            level: 2,
            mode: "dm",
            skill: "normal",
        }
    }
}

/// A running local server. Dropping it stops the server.
pub struct LocalServer {
    child: Child,
    pub address: String,
}

impl LocalServer {
    pub fn start(options: &PracticeOptions) -> Result<LocalServer, String> {
        let exe = server_executable()?;
        // Let the OS pick a free port, then hand it to the server. There is a
        // tiny window where something else could take it; retrying covers it.
        let port = UdpSocket::bind("127.0.0.1:0")
            .and_then(|s| s.local_addr())
            .map_err(|e| format!("no free port: {e}"))?
            .port();
        let child = Command::new(&exe)
            .args([
                "--port",
                &port.to_string(),
                "--bots",
                &options.bots.to_string(),
                "--level",
                &options.level.to_string(),
                "--mode",
                options.mode,
                "--bot-skill",
                options.skill,
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("cannot start {}: {e}", exe.display()))?;
        Ok(LocalServer {
            child,
            address: format!("127.0.0.1:{port}"),
        })
    }

    pub fn stop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for LocalServer {
    fn drop(&mut self) {
        self.stop();
    }
}

/// The server binary built alongside this client.
fn server_executable() -> Result<PathBuf, String> {
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let dir = me.parent().ok_or("the client has no folder")?;
    let name = if cfg!(windows) { "server.exe" } else { "server" };
    let path = dir.join(name);
    if path.exists() {
        Ok(path)
    } else {
        Err(format!(
            "{} not found - build it with `cargo build --release --bin server`",
            path.display()
        ))
    }
}
