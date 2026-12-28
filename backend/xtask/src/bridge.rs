//! The `bridge` task: regenerates or checks the Flutter Rust bridge bindings.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context as _, Result, bail};

const FRB_TOOL: &str = "flutter_rust_bridge_codegen";
const FRB_VERSION: &str = "2.13.0";
const EXPAND_TOOL: &str = "cargo-expand";
const EXPAND_VERSION: &str = "1.0.131";
const CHECK_DIR: &str = "backend/target/bridge-check";

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct BridgeOptions {
    pub check: bool,
}

pub(crate) fn parse_args(args: &[&str]) -> Result<BridgeOptions, String> {
    let mut options = BridgeOptions::default();
    for arg in args {
        match *arg {
            "--check" => {
                if options.check {
                    return Err("duplicate option '--check'".to_owned());
                }
                options.check = true;
            }
            raw if raw.starts_with('-') => return Err(format!("unknown option '{raw}'")),
            raw => return Err(format!("unexpected argument '{raw}'")),
        }
    }
    Ok(options)
}

/// Checks the pinned tools, then calls `run_with` with the real codegen.
pub(crate) fn run(root: &Path, options: &BridgeOptions) -> Result<bool> {
    let frb_output = tool_output(Command::new(FRB_TOOL).arg("--version"))?;
    check_tool_version(FRB_TOOL, FRB_VERSION, frb_output.as_deref())?;
    let expand_output = tool_output(Command::new("cargo").args(["expand", "--version"]))?;
    check_tool_version(EXPAND_TOOL, EXPAND_VERSION, expand_output.as_deref())?;
    run_with(root, options, &real_codegen)
}

fn tool_output(command: &mut Command) -> Result<Option<String>> {
    match command.output() {
        Ok(output) if output.status.success() => {
            Ok(Some(String::from_utf8_lossy(&output.stdout).into_owned()))
        }
        Ok(_) => Ok(None),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).context("cannot run the tool version check"),
    }
}

/// Checks that `tool --version` output reports `expected`, or fails with the install command.
fn check_tool_version(tool: &str, expected: &str, output: Option<&str>) -> Result<()> {
    let install = format!("cargo install {tool} --version {expected} --locked");
    let Some(output) = output else {
        bail!("{tool} is not installed; run `{install}`");
    };
    let version = output
        .split_whitespace()
        .find(|token| token.chars().next().is_some_and(|ch| ch.is_ascii_digit()))
        .unwrap_or("");
    if version != expected {
        bail!("{tool} {version} is installed, but {expected} is required; run `{install}`");
    }
    Ok(())
}

fn real_codegen(app: &Path) -> Result<()> {
    let status = Command::new(FRB_TOOL)
        .args(["generate", "--config-file", "flutter_rust_bridge.yaml"])
        .current_dir(app)
        .status()
        .with_context(|| format!("cannot run {FRB_TOOL}"))?;
    if !status.success() {
        bail!("{FRB_TOOL} generate failed");
    }
    Ok(())
}

/// `codegen` gets the `app/` directory to generate in: the real one, or the copy under
/// `backend/target/bridge-check/src/`.
fn run_with(
    root: &Path,
    options: &BridgeOptions,
    codegen: &dyn Fn(&Path) -> Result<()>,
) -> Result<bool> {
    if !options.check {
        let app = root.join("app");
        regenerate(&app, codegen)?;
        normalize_generated(&app)?;
        return Ok(true);
    }

    let check_dir = root.join(CHECK_DIR);
    fs::create_dir_all(&check_dir)
        .with_context(|| format!("cannot create {}", check_dir.display()))?;
    let lock_path = check_dir.join("lock");
    let lock_file = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(&lock_path)
        .with_context(|| format!("cannot open {}", lock_path.display()))?;
    lock_file
        .lock()
        .with_context(|| format!("cannot lock {}", lock_path.display()))?;

    let mirror = check_dir.join("src");
    sync_mirror(root, &mirror)?;
    let app = mirror.join("app");
    let bridge_output = app.join("lib/bridge");
    if bridge_output.exists() {
        fs::remove_dir_all(&bridge_output)
            .with_context(|| format!("cannot empty {}", bridge_output.display()))?;
    }
    fs::create_dir_all(&bridge_output)
        .with_context(|| format!("cannot create {}", bridge_output.display()))?;
    codegen(&app)?;
    normalize_generated(&app)?;
    compare_generated(root, &app)
}

/// Generates into an empty `lib/bridge`, because the codegen keeps the files of removed modules.
/// Puts the previous files back when it fails.
fn regenerate(app: &Path, codegen: &dyn Fn(&Path) -> Result<()>) -> Result<()> {
    let output = app.join("lib/bridge");
    let mut paths = Vec::new();
    collect_files(&output, &mut paths)?;
    let mut previous = Vec::new();
    for path in paths {
        let bytes = fs::read(&path).with_context(|| format!("cannot read {}", path.display()))?;
        previous.push((path, bytes));
    }
    if output.exists() {
        fs::remove_dir_all(&output)
            .with_context(|| format!("cannot empty {}", output.display()))?;
    }
    fs::create_dir_all(&output).with_context(|| format!("cannot create {}", output.display()))?;
    let result = codegen(app);
    if result.is_err() {
        for (path, bytes) in previous {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)
                    .with_context(|| format!("cannot create {}", parent.display()))?;
            }
            fs::write(&path, bytes)
                .with_context(|| format!("cannot restore {}", path.display()))?;
        }
    }
    result
}

fn normalize_generated(app: &Path) -> Result<()> {
    let mut files = Vec::new();
    collect_files(&app.join("lib/bridge"), &mut files)?;
    let rust_output = app.join("rust/src/frb_generated.rs");
    if rust_output.is_file() {
        files.push(rust_output);
    }
    for path in files {
        let bytes = fs::read(&path).with_context(|| format!("cannot read {}", path.display()))?;
        if bytes.windows(2).any(|pair| pair == b"\r\n") {
            let mut normalized = Vec::with_capacity(bytes.len());
            let mut index = 0;
            while index < bytes.len() {
                if index + 1 < bytes.len() && bytes[index] == b'\r' && bytes[index + 1] == b'\n' {
                    normalized.push(b'\n');
                    index += 2;
                } else {
                    normalized.push(bytes[index]);
                    index += 1;
                }
            }
            fs::write(&path, normalized)
                .with_context(|| format!("cannot write {}", path.display()))?;
        }
    }
    Ok(())
}

fn compare_generated(root: &Path, generated_app: &Path) -> Result<bool> {
    let generated = generated_files(generated_app)?;
    let committed = committed_files(root)?;
    let keys: BTreeSet<&String> = generated.keys().chain(committed.keys()).collect();
    let mut ok = true;
    for key in keys {
        match (generated.get(key), committed.get(key)) {
            (Some(actual), Some(expected)) => {
                if actual != expected {
                    eprintln!("{key} is stale; run cargo xtask bridge");
                    ok = false;
                }
            }
            (Some(_), None) => {
                eprintln!("{key} is missing; run cargo xtask bridge");
                ok = false;
            }
            (None, Some(_)) => {
                eprintln!("{key} is extra; run cargo xtask bridge");
                ok = false;
            }
            (None, None) => {}
        }
    }
    Ok(ok)
}

fn generated_files(app: &Path) -> Result<BTreeMap<String, Vec<u8>>> {
    let mut files = BTreeMap::new();
    let bridge = app.join("lib/bridge");
    let mut paths = Vec::new();
    collect_files(&bridge, &mut paths)?;
    for path in paths {
        let relative = path
            .strip_prefix(app)
            .with_context(|| format!("cannot relativize {}", path.display()))?;
        let key = format!("app/{}", display_key(relative));
        files.insert(key, fs::read(&path)?);
    }
    let rust_output = app.join("rust/src/frb_generated.rs");
    if rust_output.is_file() {
        files.insert(
            "app/rust/src/frb_generated.rs".to_owned(),
            fs::read(&rust_output)?,
        );
    }
    Ok(files)
}

fn committed_files(root: &Path) -> Result<BTreeMap<String, Vec<u8>>> {
    let mut files = BTreeMap::new();
    let mut paths = Vec::new();
    collect_files(&root.join("app/lib/bridge"), &mut paths)?;
    for path in paths {
        let relative = path
            .strip_prefix(root)
            .with_context(|| format!("cannot relativize {}", path.display()))?;
        files.insert(display_key(relative), fs::read(&path)?);
    }
    let rust_output = root.join("app/rust/src/frb_generated.rs");
    if rust_output.is_file() {
        files.insert(
            "app/rust/src/frb_generated.rs".to_owned(),
            fs::read(&rust_output)?,
        );
    }
    Ok(files)
}

fn display_key(path: &Path) -> String {
    path.components()
        .map(|component| component.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

fn sync_mirror(root: &Path, mirror: &Path) -> Result<()> {
    fs::create_dir_all(mirror).with_context(|| format!("cannot create {}", mirror.display()))?;
    let desired = collect_inputs(root)?;
    let mut existing = Vec::new();
    collect_all_files(mirror, &mut existing)?;
    let desired_keys: BTreeSet<&PathBuf> = desired.keys().collect();
    let mut existing_rel = BTreeSet::new();
    for path in &existing {
        let relative = path
            .strip_prefix(mirror)
            .with_context(|| format!("cannot relativize {}", path.display()))?
            .to_path_buf();
        existing_rel.insert(relative);
    }
    for relative in &existing_rel {
        if !desired_keys.contains(relative) {
            fs::remove_file(mirror.join(relative))
                .with_context(|| format!("cannot remove mirrored {}", relative.display()))?;
        }
    }
    for (relative, source) in desired {
        let target = mirror.join(&relative);
        let source_bytes =
            fs::read(&source).with_context(|| format!("cannot read {}", source.display()))?;
        let unchanged = fs::read(&target).is_ok_and(|existing| existing == source_bytes);
        if unchanged {
            continue;
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("cannot create {}", parent.display()))?;
        }
        fs::write(&target, source_bytes)
            .with_context(|| format!("cannot write {}", target.display()))?;
    }
    Ok(())
}

fn collect_inputs(root: &Path) -> Result<BTreeMap<PathBuf, PathBuf>> {
    let mut files = BTreeMap::new();
    for relative in [
        "app/flutter_rust_bridge.yaml",
        "app/pubspec.yaml",
        "app/pubspec.lock",
    ] {
        let path = root.join(relative);
        if path.is_file() {
            files.insert(PathBuf::from(relative), path);
        }
    }
    collect_input_tree(root, Path::new("app/rust"), &mut files, &|relative| {
        !relative
            .components()
            .any(|part| part.as_os_str() == "target")
    })?;
    collect_input_tree(root, Path::new("backend"), &mut files, &|relative| {
        if relative
            .components()
            .any(|part| part.as_os_str() == "target")
        {
            return false;
        }
        if relative == Path::new("backend/config/local.toml") {
            return false;
        }
        !relative
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with(".env"))
    })?;
    Ok(files)
}

fn collect_input_tree(
    root: &Path,
    relative: &Path,
    files: &mut BTreeMap<PathBuf, PathBuf>,
    keep: &dyn Fn(&Path) -> bool,
) -> Result<()> {
    let directory = root.join(relative);
    if !directory.is_dir() {
        return Ok(());
    }
    let mut entries = fs::read_dir(&directory)
        .with_context(|| format!("cannot read {}", directory.display()))?
        .collect::<io::Result<Vec<_>>>()?;
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for entry in entries {
        let path = entry.path();
        let child_relative = relative.join(entry.file_name());
        if !keep(&child_relative) {
            continue;
        }
        let file_type = entry.file_type()?;
        if file_type.is_dir() {
            collect_input_tree(root, &child_relative, files, keep)?;
        } else if file_type.is_file() {
            files.insert(child_relative, path);
        }
    }
    Ok(())
}

fn collect_files(directory: &Path, files: &mut Vec<PathBuf>) -> Result<()> {
    if !directory.is_dir() {
        return Ok(());
    }
    let mut entries = fs::read_dir(directory)
        .with_context(|| format!("cannot read {}", directory.display()))?
        .collect::<io::Result<Vec<_>>>()?;
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for entry in entries {
        let path = entry.path();
        let file_type = entry.file_type()?;
        if file_type.is_dir() {
            collect_files(&path, files)?;
        } else if file_type.is_file() {
            files.push(path);
        }
    }
    Ok(())
}

fn collect_all_files(directory: &Path, files: &mut Vec<PathBuf>) -> Result<()> {
    collect_files(directory, files)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::thread;
    use std::time::Duration;

    use anyhow::Result;
    use tempfile::tempdir;

    use super::{BridgeOptions, check_tool_version, parse_args, run_with};

    fn write(path: &Path, content: &str) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, content).unwrap();
    }

    fn seed_inputs(root: &Path) {
        write(
            &root.join("app/flutter_rust_bridge.yaml"),
            "rust_root: rust\n",
        );
        write(&root.join("app/pubspec.yaml"), "name: axon\n");
        write(&root.join("app/pubspec.lock"), "packages: {}\n");
        write(
            &root.join("app/rust/Cargo.toml"),
            "[package]\nname = \"axon_app_bridge\"\n",
        );
        write(&root.join("app/rust/src/lib.rs"), "pub mod api;\n");
        write(&root.join("backend/Cargo.toml"), "[workspace]\n");
        write(
            &root.join("backend/crates/client/src/lib.rs"),
            "// client\n",
        );
    }

    fn seed_committed_outputs(root: &Path) {
        write(&root.join("app/lib/bridge/api.dart"), "generated dart\n");
        write(
            &root.join("app/rust/src/frb_generated.rs"),
            "generated rust\n",
        );
    }

    #[expect(
        clippy::unnecessary_wraps,
        reason = "matches the codegen closure Result signature"
    )]
    fn fake_codegen(app: &Path) -> Result<()> {
        write(&app.join("lib/bridge/api.dart"), "generated dart\n");
        write(&app.join("rust/src/frb_generated.rs"), "generated rust\n");
        Ok(())
    }

    #[test]
    fn parse_args_accepts_check_and_rejects_unknown_or_duplicate() {
        assert_eq!(parse_args(&[]).unwrap(), BridgeOptions::default());
        assert_eq!(
            parse_args(&["--check"]).unwrap(),
            BridgeOptions { check: true }
        );
        assert!(parse_args(&["--bogus"]).is_err());
        assert!(parse_args(&["--check", "--check"]).is_err());
        assert!(parse_args(&["extra"]).is_err());
    }

    #[test]
    fn missing_tool_fails_with_install_command() {
        let error = check_tool_version("flutter_rust_bridge_codegen", "2.13.0", None).unwrap_err();
        let shown = format!("{error:#}");
        assert!(
            shown.contains("cargo install flutter_rust_bridge_codegen --version 2.13.0 --locked"),
            "{shown}"
        );
        let error = check_tool_version("cargo-expand", "1.0.131", None).unwrap_err();
        let shown = format!("{error:#}");
        assert!(
            shown.contains("cargo install cargo-expand --version 1.0.131 --locked"),
            "{shown}"
        );
    }

    #[test]
    fn wrong_tool_version_fails_with_expected_version() {
        let error = check_tool_version(
            "flutter_rust_bridge_codegen",
            "2.13.0",
            Some("flutter_rust_bridge_codegen 2.12.0\n"),
        )
        .unwrap_err();
        let shown = format!("{error:#}");
        assert!(shown.contains("2.13.0"), "{shown}");
        assert!(
            shown.contains("cargo install flutter_rust_bridge_codegen --version 2.13.0 --locked"),
            "{shown}"
        );
        assert!(
            check_tool_version(
                "flutter_rust_bridge_codegen",
                "2.13.0",
                Some("flutter_rust_bridge_codegen 2.13.0\n")
            )
            .is_ok()
        );
    }

    #[test]
    fn check_passes_when_generated_files_match_and_fails_on_stale_missing_or_extra_file() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        seed_inputs(root);
        seed_committed_outputs(root);
        let options = BridgeOptions { check: true };

        assert!(run_with(root, &options, &fake_codegen).unwrap());

        let committed = root.join("app/lib/bridge/api.dart");
        let original = fs::read_to_string(&committed).unwrap();
        let committed_time = fs::metadata(&committed).unwrap().modified().unwrap();
        assert!(run_with(root, &options, &fake_codegen).unwrap());
        assert_eq!(
            fs::metadata(&committed).unwrap().modified().unwrap(),
            committed_time,
            "check must not write committed files"
        );
        fs::write(&committed, "stale dart\n").unwrap();
        assert!(!run_with(root, &options, &fake_codegen).unwrap());
        fs::write(&committed, &original).unwrap();

        let rust = root.join("app/rust/src/frb_generated.rs");
        fs::write(&rust, "stale rust\n").unwrap();
        assert!(!run_with(root, &options, &fake_codegen).unwrap());
        fs::write(&rust, "generated rust\n").unwrap();

        fs::remove_file(&committed).unwrap();
        assert!(!run_with(root, &options, &fake_codegen).unwrap());
        fs::write(&committed, &original).unwrap();

        write(&root.join("app/lib/bridge/extra.dart"), "extra\n");
        assert!(!run_with(root, &options, &fake_codegen).unwrap());
        fs::remove_file(root.join("app/lib/bridge/extra.dart")).unwrap();
        assert!(run_with(root, &options, &fake_codegen).unwrap());
    }

    #[test]
    fn check_copy_leaves_out_target_dirs_and_local_config() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        seed_inputs(root);
        seed_committed_outputs(root);
        write(&root.join("backend/target/huge.bin"), "target");
        write(&root.join("app/rust/target/huge.bin"), "target");
        write(&root.join("backend/config/local.toml"), "secret = \"x\"\n");
        write(&root.join("backend/.env"), "SECRET=x\n");
        write(&root.join("backend/crates/.env.local"), "SECRET=x\n");
        let options = BridgeOptions { check: true };

        assert!(run_with(root, &options, &fake_codegen).unwrap());

        let mirror = root.join("backend/target/bridge-check/src");
        assert!(!mirror.join("backend/target").exists());
        assert!(!mirror.join("app/rust/target").exists());
        assert!(!mirror.join("backend/config/local.toml").exists());
        assert!(!mirror.join("backend/.env").exists());
        assert!(!mirror.join("backend/crates/.env.local").exists());
        assert!(mirror.join("backend/crates/client/src/lib.rs").is_file());
    }

    #[test]
    fn check_copy_rewrites_only_changed_files_and_removes_deleted_ones() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        seed_inputs(root);
        seed_committed_outputs(root);
        write(&root.join("backend/unchanged.txt"), "same\n");
        write(&root.join("backend/changed.txt"), "one\n");
        write(&root.join("backend/deleted.txt"), "gone\n");
        let options = BridgeOptions { check: true };
        assert!(run_with(root, &options, &fake_codegen).unwrap());

        let mirror = root.join("backend/target/bridge-check/src");
        let unchanged = mirror.join("backend/unchanged.txt");
        let unchanged_time = fs::metadata(&unchanged).unwrap().modified().unwrap();
        thread::sleep(Duration::from_millis(30));
        write(&root.join("backend/changed.txt"), "two\n");
        fs::remove_file(root.join("backend/deleted.txt")).unwrap();
        assert!(run_with(root, &options, &fake_codegen).unwrap());

        assert_eq!(
            fs::metadata(&unchanged).unwrap().modified().unwrap(),
            unchanged_time,
            "unchanged file was rewritten"
        );
        assert_eq!(
            fs::read_to_string(mirror.join("backend/changed.txt")).unwrap(),
            "two\n"
        );
        assert!(!mirror.join("backend/deleted.txt").exists());
    }

    #[test]
    fn write_removes_stale_files_and_restores_them_when_codegen_fails() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        seed_inputs(root);
        seed_committed_outputs(root);
        let stale = root.join("app/lib/bridge/api/stale.dart");
        write(&stale, "stale\n");
        let options = BridgeOptions::default();

        assert!(run_with(root, &options, &|_| anyhow::bail!("codegen failed")).is_err());
        assert_eq!(fs::read_to_string(&stale).unwrap(), "stale\n");
        assert!(root.join("app/lib/bridge/api.dart").is_file());

        assert!(run_with(root, &options, &fake_codegen).unwrap());
        assert!(!stale.exists());
        assert!(run_with(root, &BridgeOptions { check: true }, &fake_codegen).unwrap());
    }

    #[test]
    fn write_normalizes_crlf_to_lf() {
        let dir = tempdir().unwrap();
        let root: PathBuf = dir.path().to_path_buf();
        seed_inputs(&root);
        let options = BridgeOptions::default();
        let codegen = |app: &Path| -> Result<()> {
            write(&app.join("lib/bridge/api.dart"), "line one\r\nline two\r\n");
            write(&app.join("rust/src/frb_generated.rs"), "rust\r\n");
            Ok(())
        };

        assert!(run_with(&root, &options, &codegen).unwrap());
        let dart = fs::read(root.join("app/lib/bridge/api.dart")).unwrap();
        assert_eq!(dart, b"line one\nline two\n");
        let rust = fs::read(root.join("app/rust/src/frb_generated.rs")).unwrap();
        assert_eq!(rust, b"rust\n");
    }
}
