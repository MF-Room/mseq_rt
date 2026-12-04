//! The board, running its firmware through probe-rs.

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};

const CHIP: &str = "STM32F413CHUx";

/// The board, until its firmware halts.
pub struct Board {
    probe_rs: Child,
    log: PathBuf,
}

impl Board {
    /// Flashes `elf` and runs it, with its RTT output in `log`.
    pub fn run(elf: &Path, log: &Path) -> Result<Self> {
        let file = File::create(log).with_context(|| format!("{}", log.display()))?;
        let probe_rs = Command::new("probe-rs")
            .args(["run", "--chip", CHIP])
            .arg(elf)
            .stdin(Stdio::null())
            .stdout(file.try_clone()?)
            .stderr(file)
            .spawn()
            .context("probe-rs")?;
        Ok(Self {
            probe_rs,
            log: log.to_owned(),
        })
    }

    /// What the firmware and probe-rs have logged so far.
    pub fn log(&self) -> String {
        fs::read_to_string(&self.log).unwrap_or_default()
    }

    /// Waits until the firmware logs `text`, for at most `timeout`.
    pub fn wait_log(&self, text: &str, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            if fs::read_to_string(&self.log).is_ok_and(|log| log.contains(text)) {
                return true;
            }
            thread::sleep(Duration::from_millis(50));
        }
        false
    }

    /// Waits until the firmware halts, for at most `timeout`: probe-rs exits on the breakpoint
    /// the firmware halts on.
    pub fn wait_halt(&mut self, timeout: Duration) -> Result<bool> {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            if self.probe_rs.try_wait()?.is_some() {
                return Ok(true);
            }
            thread::sleep(Duration::from_millis(50));
        }
        Ok(false)
    }
}

impl Drop for Board {
    /// Stops probe-rs if it still runs. SIGTERM, not SIGKILL, so that it detaches from the probe.
    fn drop(&mut self) {
        if let Ok(None) = self.probe_rs.try_wait() {
            let _ = Command::new("kill")
                .arg(self.probe_rs.id().to_string())
                .status();
            let _ = self.probe_rs.wait();
        }
    }
}
