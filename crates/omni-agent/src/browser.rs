//! Talks to the Playwright sidecar (sidecar/agent-browser.mjs) over JSON lines on stdio.
//! The sidecar keeps a persistent Chromium profile at
//! ~/.local/share/grok-omni/browser-profile so logins you do once stay logged in.

use anyhow::{anyhow, bail, Context, Result};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::process::Stdio;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};

pub struct Browser {
    child: Child,
    stdin: ChildStdin,
    lines: Lines<BufReader<ChildStdout>>,
    next_id: u64,
}

pub fn data_dir() -> PathBuf {
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".local/share/grok-omni")
}

/// Find agent-browser.mjs: $OMNI_SIDECAR_DIR, ~/.local/share/grok-omni/sidecar,
/// <exe>/../share/grok-omni/sidecar, or ./sidecar (dev checkout).
pub fn sidecar_dir() -> Option<PathBuf> {
    let mut c: Vec<PathBuf> = vec![];
    if let Ok(d) = std::env::var("OMNI_SIDECAR_DIR") {
        c.push(d.into());
    }
    c.push(data_dir().join("sidecar"));
    if let Ok(exe) = std::env::current_exe() {
        if let Some(bin) = exe.parent() {
            c.push(bin.join("../share/grok-omni/sidecar"));
        }
    }
    c.push(PathBuf::from("sidecar"));
    c.into_iter().find(|d| d.join("agent-browser.mjs").exists())
}

impl Browser {
    pub async fn launch(headed: bool) -> Result<Self> {
        let dir = sidecar_dir().ok_or_else(|| {
            anyhow!("Playwright sidecar not found. Re-run install.sh, or set OMNI_SIDECAR_DIR to the repo's sidecar/ folder and run 'npm install && npx playwright install chromium' there.")
        })?;
        let profile = data_dir().join("browser-profile");
        std::fs::create_dir_all(&profile).ok();
        let mut child = Command::new("node")
            .arg(dir.join("agent-browser.mjs"))
            .current_dir(&dir)
            .env("OMNI_PROFILE_DIR", &profile)
            .env("OMNI_HEADED", if headed { "1" } else { "0" })
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .kill_on_drop(true)
            .spawn()
            .context("starting node (is Node.js installed?)")?;
        let stdin = child.stdin.take().unwrap();
        let stdout = child.stdout.take().unwrap();
        let mut b = Self { child, stdin, lines: BufReader::new(stdout).lines(), next_id: 1 };
        b.call(json!({"action": "ping"})).await.context("sidecar did not start")?;
        Ok(b)
    }

    pub async fn call(&mut self, mut req: Value) -> Result<Value> {
        let id = self.next_id;
        self.next_id += 1;
        req["id"] = json!(id);
        let mut line = serde_json::to_string(&req)?;
        line.push('\n');
        self.stdin.write_all(line.as_bytes()).await?;
        self.stdin.flush().await?;
        loop {
            let Some(l) = self.lines.next_line().await? else {
                bail!("browser sidecar exited");
            };
            let Ok(v) = serde_json::from_str::<Value>(&l) else { continue };
            if v["id"].as_u64() != Some(id) {
                continue;
            }
            if v["ok"].as_bool() == Some(true) {
                return Ok(v["result"].clone());
            }
            bail!("{}", v["error"].as_str().unwrap_or("browser action failed"));
        }
    }

    pub async fn close(mut self) {
        let _ = self.call(json!({"action": "close"})).await;
        let _ = self.child.wait().await;
    }
}
