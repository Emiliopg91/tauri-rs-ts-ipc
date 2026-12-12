use std::{path::PathBuf, process::exit};

use tauri_rs_ts_ipc::inner_build;

/// `tauri-rs-ts-ipc <crate dir> [<output dir>]`: generates the bindings of the Tauri crate in
/// `<crate dir>` (usually `src-tauri`) into `<output dir>`, by default
/// `<project>/src/utils/backend`
fn main() {
    let mut args = std::env::args().skip(1);
    let Some(crate_dir) = args.next().map(PathBuf::from) else {
        eprintln!("Usage: tauri-rs-ts-ipc <crate dir> [<output dir>]");
        exit(2);
    };
    let crate_dir = crate_dir.canonicalize().unwrap_or_else(|e| {
        eprintln!("Invalid crate dir '{}': {e}", crate_dir.display());
        exit(2);
    });
    let project_dir = crate_dir.parent().unwrap_or(&crate_dir).to_path_buf();
    let backend_dir = args
        .next()
        .map(PathBuf::from)
        .unwrap_or_else(|| project_dir.join("src").join("utils").join("backend"));

    inner_build(
        &project_dir,
        &backend_dir,
        &crate_dir.join("src"),
        &backend_dir.join("models.ts"),
        &backend_dir.join("client.ts"),
        &backend_dir.join("listener.ts"),
    );
}
