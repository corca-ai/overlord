//! CLI subcommands for extension management (`overlord ext list|check|add|remove|enable|disable`).

use super::{check_static_dir, extensions_config_path, extensions_dir, is_builtin_id, secrets_path};
use overlord_core::config::resolve_runtime_config;
use overlord_core::{
    DEFAULT_MAX_STDOUT, ExtensionEntry, ExtensionKind, LoadedExtension, discover_extensions, load_extensions_config,
    load_secrets, run_cli, save_extensions_config, save_secrets,
};
use serde_json::json;
use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;
use std::time::Instant;

const EXT_USAGE: &str = "usage:
  overlord ext list
  overlord ext check <id>
  overlord ext add <path|git-url>
  overlord ext remove <id>
  overlord ext enable <id>
  overlord ext disable <id>";

pub fn run(args: &[String]) -> Result<(), String> {
    match args.first().map(String::as_str) {
        Some("list") => cmd_list(),
        Some("check") => cmd_check(arg(args, 1)?),
        Some("add") => cmd_add(arg(args, 1)?),
        Some("remove") => cmd_remove(arg(args, 1)?),
        Some("enable") => cmd_toggle(arg(args, 1)?, true),
        Some("disable") => cmd_toggle(arg(args, 1)?, false),
        _ => Err(EXT_USAGE.into()),
    }
}

fn arg(args: &[String], idx: usize) -> Result<&str, String> {
    args.get(idx).map(String::as_str).ok_or_else(|| EXT_USAGE.into())
}

fn cmd_list() -> Result<(), String> {
    let cfg = load_extensions_config(&extensions_config_path());
    let found = discover_extensions(&extensions_dir(), &cfg);
    report_broken(&found);
    if found.is_empty() {
        println!("No external extensions installed in {}", extensions_dir().display());
        return Ok(());
    }
    for ext in found {
        let status = if ext.enabled { "enabled" } else { "disabled" };
        let missing = if ext.missing_requires.is_empty() {
            String::new()
        } else {
            format!(" [missing: {}]", ext.missing_requires.join(", "))
        };
        let desc = ext.manifest.description.as_deref().unwrap_or("");
        println!(
            "{:<20} {:<10} {:<8} {}{}",
            ext.manifest.id,
            format!("{:?}", ext.manifest.kind).to_lowercase(),
            status,
            desc,
            missing
        );
    }
    Ok(())
}

/// Tells of the folders that hold no extension the daemon could load.
fn report_broken(found: &[LoadedExtension]) {
    for entry in std::fs::read_dir(extensions_dir()).into_iter().flatten().flatten() {
        let (name, dir) = (entry.file_name().to_string_lossy().into_owned(), entry.path());
        if name.starts_with('.') || !dir.is_dir() || found.iter().any(|e| e.manifest.id == name) {
            continue;
        }
        let why = match check_static_dir(&dir) {
            Ok((manifest, _)) => format!("its extension.json says {:?}", manifest.id),
            Err(e) => e,
        };
        eprintln!("{name}: not loaded: {why}");
    }
}

fn cmd_check(id: &str) -> Result<(), String> {
    if !overlord_core::manifest::is_valid_id(id) {
        return Err(format!("invalid extension id {id:?}"));
    }
    let dir = extensions_dir().join(id);
    let (manifest, missing) = check_static_dir(&dir)?;
    if !missing.is_empty() {
        return Err(format!("missing dependencies in PATH: {}", missing.join(", ")));
    }
    let Some(cmd) = manifest.command.as_deref() else {
        println!(
            "ok: {} ({:?}, static entry {:?})",
            manifest.id, manifest.kind, manifest.entry
        );
        return Ok(());
    };
    let cfg = load_extensions_config(&extensions_config_path());
    let secrets = load_secrets(&secrets_path());
    let input = sample_input(manifest.kind, resolve_runtime_config(&manifest, &cfg, &secrets));
    let started = Instant::now();
    let out = run_cli(&dir, cmd, &input, manifest.timeout_ms, DEFAULT_MAX_STDOUT)?;
    println!(
        "ok: {} ({}ms)\n{}",
        manifest.id,
        started.elapsed().as_millis(),
        serde_json::to_string_pretty(&out).unwrap_or_default()
    );
    Ok(())
}

fn sample_input(kind: ExtensionKind, config: serde_json::Value) -> serde_json::Value {
    match kind {
        ExtensionKind::Notifier => {
            json!({"event":"idle","from":"working","host":"local","pane":"%0","agent":"claude","cwd":"/tmp","message":"dry-run check","timestamp":crate::now_ms(),"config":config})
        }
        _ => json!({"config":config,"now_ms":crate::now_ms()}),
    }
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dst).map_err(|e| e.to_string())?;
    for entry in std::fs::read_dir(src).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let name = entry.file_name();
        if name == ".git" {
            continue;
        }
        let ft = entry.file_type().map_err(|e| e.to_string())?;
        if ft.is_symlink() {
            continue;
        }
        let target = dst.join(name);
        if ft.is_dir() {
            copy_dir_recursive(&entry.path(), &target)?;
        } else if ft.is_file() {
            std::fs::copy(entry.path(), &target).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

fn stage_source(source: &str, tmp: &Path) -> Result<(), String> {
    let src_path = Path::new(source);
    if src_path.is_dir() {
        return copy_dir_recursive(src_path, tmp);
    }
    let status = Command::new("git")
        .args(["clone", "--depth", "1", "--", source])
        .arg(tmp)
        .status()
        .map_err(|e| format!("git clone failed: {e}"))?;
    if !status.success() {
        return Err("git clone exited non-zero".into());
    }
    let _ = std::fs::remove_dir_all(tmp.join(".git"));
    Ok(())
}

fn print_added_summary(manifest: &overlord_core::ExtensionManifest, dest: &Path, missing: &[String]) {
    println!(
        "Added {} ({:?}) to {} [disabled by default]",
        manifest.id,
        manifest.kind,
        dest.display()
    );
    if let Some(desc) = &manifest.description {
        println!("  description: {desc}");
    }
    if let Some(cmd) = &manifest.command {
        println!("  command:     {cmd}");
    }
    if !missing.is_empty() {
        println!("  missing:     {}", missing.join(", "));
    }
    println!(
        "Review extension.json, then run: overlord ext check {} && overlord ext enable {}",
        manifest.id, manifest.id
    );
}

/// One of the same name may have been enabled, and its folder removed by hand. What comes now has
/// not been reviewed.
fn forget_enabled(id: &str) -> Result<(), String> {
    let mut cfg = load_extensions_config(&extensions_config_path());
    match cfg.extensions.get_mut(id).filter(|entry| entry.enabled) {
        Some(entry) => entry.enabled = false,
        None => return Ok(()),
    }
    save_extensions_config(&extensions_config_path(), &cfg)
}

fn add_staged(source: &str, root: &Path, tmp: &Path) -> Result<(), String> {
    stage_source(source, tmp)?;
    let (manifest, missing) = check_static_dir(tmp)?;
    let id = &manifest.id;
    if is_builtin_id(id) {
        return Err(format!("extension id {id:?} conflicts with a built-in extension"));
    }
    let dest = root.join(id);
    if dest.exists() {
        return Err(format!("extension {id:?} already exists; remove it first"));
    }
    forget_enabled(id)?;
    std::fs::rename(tmp, &dest).map_err(|e| e.to_string())?;
    print_added_summary(&manifest, &dest, &missing);
    Ok(())
}

fn cmd_add(source: &str) -> Result<(), String> {
    let root = extensions_dir();
    std::fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    let tmp = root.join(format!(".staging-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let added = add_staged(source, &root, &tmp);
    if added.is_err() {
        let _ = std::fs::remove_dir_all(&tmp);
    }
    added
}

fn cmd_remove(id: &str) -> Result<(), String> {
    if !overlord_core::manifest::is_valid_id(id) {
        return Err(format!("invalid extension id {id:?}"));
    }
    let dir = extensions_dir().join(id);
    if !dir.exists() {
        return Err(format!("extension {id:?} not found"));
    }
    // Its folder last: while that is there, a removal that failed can be repeated.
    let mut cfg = load_extensions_config(&extensions_config_path());
    cfg.extensions.remove(id);
    save_extensions_config(&extensions_config_path(), &cfg)?;
    let mut secrets = load_secrets(&secrets_path());
    if secrets.secrets.remove(id).is_some() {
        save_secrets(&secrets_path(), &secrets)?;
    }
    std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
    println!("Removed {id}");
    Ok(())
}

fn cmd_toggle(id: &str, enable: bool) -> Result<(), String> {
    if !overlord_core::manifest::is_valid_id(id) {
        return Err(format!("invalid extension id {id:?}"));
    }
    let dir = extensions_dir().join(id);
    if !is_builtin_id(id) && !dir.exists() {
        return Err(format!("extension {id:?} not found"));
    }
    // One that is broken can still be turned off.
    if enable && !is_builtin_id(id) {
        let (manifest, missing) = check_static_dir(&dir)?;
        if manifest.id != id {
            return Err(format!(
                "its folder is named {id:?}, but its extension.json says {:?}",
                manifest.id
            ));
        }
        if !missing.is_empty() {
            return Err(format!("missing dependencies in PATH: {}", missing.join(", ")));
        }
    }
    let mut cfg = load_extensions_config(&extensions_config_path());
    let entry = cfg.extensions.entry(id.into()).or_insert_with(|| ExtensionEntry {
        enabled: false,
        config: BTreeMap::new(),
    });
    entry.enabled = enable;
    save_extensions_config(&extensions_config_path(), &cfg)?;
    println!("{} {}", if enable { "Enabled" } else { "Disabled" }, id);
    println!("A running daemon follows after Reload in its Settings.");
    Ok(())
}
