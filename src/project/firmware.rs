//! The firmware: the app's package, built for the board by cargo.

use std::env;
use std::error::Error;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// The board's target.
const TARGET: &str = "thumbv7em-none-eabihf";

/// Builds the firmware of the app's package, in `root`, and gives its ELF: the executable that
/// cargo reports.
///
/// It runs `cargo build --bin app --target thumbv7em-none-eabihf --profile board`: the package's
/// binary `app`, with its profile `board`, as mseq_app_template names them. Cargo's errors go to
/// stderr.
pub fn build_firmware(root: &Path) -> Result<PathBuf, Box<dyn Error>> {
    // The cargo that runs this program, if cargo runs it.
    let cargo = env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let output = Command::new(cargo)
        .args(["build", "--bin", "app"])
        .args(["--target", TARGET, "--profile", "board"])
        .arg("--message-format=json-render-diagnostics")
        .arg("--manifest-path")
        .arg(root.join("Cargo.toml"))
        .stderr(Stdio::inherit())
        .output()?;
    if !output.status.success() {
        return Err("the app doesn't build for the board".into());
    }
    let mut elf = None;
    for line in output.stdout.split(|&byte| byte == b'\n') {
        if line.is_empty() {
            continue;
        }
        let message: serde_json::Value = serde_json::from_slice(line)?;
        if message["reason"] == "compiler-artifact"
            && let Some(path) = message["executable"].as_str()
        {
            elf = Some(PathBuf::from(path));
        }
    }
    elf.ok_or_else(|| "cargo built no executable for the board".into())
}
