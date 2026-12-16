//! `cargo xtask package` release builder for LayerBench (zero external dependencies).

mod zip;

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("xtask error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let args: Vec<String> = env::args().collect();
    if args.len() < 2 || args[1] != "package" {
        println!("Usage: cargo xtask package [--version X.Y.Z]");
        return Ok(());
    }

    let mut version = env!("CARGO_PKG_VERSION").to_string();
    let mut i = 2usize;
    while i < args.len() {
        if args[i] == "--version" {
            i += 1;
            let v = args
                .get(i)
                .ok_or_else(|| "--version requires an argument".to_string())?;
            version = v.trim_start_matches('v').to_string();
        } else {
            return Err(format!("Unknown argument: {}", args[i]));
        }
        i += 1;
    }

    let root = workspace_root()?;
    let target_dir = env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target"));
    let cargo_bin = env::var_os("CARGO").unwrap_or_else(|| "cargo".into());

    println!("[xtask] Building release LayerBench binary...");
    let status = Command::new(&cargo_bin)
        .current_dir(&root)
        .args(["build", "--release", "--package", "layerbench"])
        .status()
        .map_err(|e| format!("Failed invoking cargo build: {e}"))?;
    if !status.success() {
        return Err("Release build failed".to_string());
    }

    let exe_name = if cfg!(windows) {
        "LayerBench.exe"
    } else {
        "LayerBench"
    };
    let exe_path = target_dir.join("release").join(exe_name);
    if !exe_path.is_file() {
        return Err(format!(
            "Missing built executable at {}",
            exe_path.display()
        ));
    }

    let pak_path = root.join("assets").join("layerbench_scene.pak");
    println!(
        "[xtask] Generating deterministic asset pack {}...",
        pak_path.display()
    );
    let gen_status = Command::new(&exe_path)
        .current_dir(&root)
        .args(["--generate-pak", "--pak", &pak_path.to_string_lossy()])
        .status()
        .map_err(|e| format!("Failed running --generate-pak: {e}"))?;
    if !gen_status.success() {
        return Err("--generate-pak failed".to_string());
    }

    let exe_bytes = fs::read(&exe_path).map_err(|e| format!("Read exe failed: {e}"))?;
    let pak_bytes = fs::read(&pak_path).map_err(|e| format!("Read pak failed: {e}"))?;
    let readme_bytes =
        fs::read(root.join("README.md")).map_err(|e| format!("Read README.md failed: {e}"))?;
    let mit_bytes =
        fs::read(root.join("LICENSE-MIT")).map_err(|e| format!("Read LICENSE-MIT failed: {e}"))?;
    let apache_bytes = fs::read(root.join("LICENSE-APACHE"))
        .map_err(|e| format!("Read LICENSE-APACHE failed: {e}"))?;

    let zip_name = format!("LayerBench-v{version}-windows-x86_64.zip");
    let dist_dir = root.join("dist");
    fs::create_dir_all(&dist_dir).map_err(|e| format!("Create dist dir failed: {e}"))?;
    let zip_path = dist_dir.join(&zip_name);

    let zip_bytes = zip::build_zip(&[
        (exe_name, &exe_bytes),
        ("assets/layerbench_scene.pak", &pak_bytes),
        ("README.md", &readme_bytes),
        ("LICENSE-MIT", &mit_bytes),
        ("LICENSE-APACHE", &apache_bytes),
    ]);
    fs::write(&zip_path, &zip_bytes).map_err(|e| format!("Write zip failed: {e}"))?;

    let zip_sha = zip::sha256_hex(&zip_bytes);
    let exe_sha = zip::sha256_hex(&exe_bytes);
    let pak_sha = zip::sha256_hex(&pak_bytes);
    let sums_path = dist_dir.join("SHA256SUMS.txt");
    let sums_content = format!("{zip_sha}  {zip_name}\n");
    fs::write(&sums_path, &sums_content)
        .map_err(|e| format!("Write SHA256SUMS.txt failed: {e}"))?;

    println!(
        "[xtask] Packaged: {} ({} bytes)",
        zip_path.display(),
        zip_bytes.len()
    );
    println!("[xtask]   {zip_name}: {zip_sha}");
    println!(
        "[xtask]   {exe_name} ({} bytes): {exe_sha}",
        exe_bytes.len()
    );
    println!(
        "[xtask]   assets/layerbench_scene.pak ({} bytes): {pak_sha}",
        pak_bytes.len()
    );
    Ok(())
}

fn workspace_root() -> Result<PathBuf, String> {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    manifest_dir
        .parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| "Failed to locate workspace root".to_string())
}
