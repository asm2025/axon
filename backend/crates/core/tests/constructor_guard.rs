//! Guard: production code builds an `Actor` or a team `OwnerScope` only where the contracts allow.
//!
//! The constructors are public because `axon-core` sits below every crate that needs them, and Rust
//! cannot limit a public function to one downstream crate. This test scans the workspace sources
//! instead. Outside `axon-core`, `Actor::new` may appear only in `axon-auth`, which builds an actor
//! from a verified `Principal` (F5), and `OwnerScope::team` only in `axon-auth` (the team services)
//! and `axon-api` (the `Scope` extractor, F6), after checking membership and team role. Importing
//! either type under another name would hide the calls, so that is refused too.
//!
//! Test code is exempt: files under a `tests/` or `benches/` directory, and every line from a file's
//! first `#[cfg(test)]` on (the test module ends the file by convention). A phase that adds services
//! in another crate extends `RULES` in the same change, where review sees it.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

struct Rule {
    needle: &'static str,
    /// Path prefixes, relative to `backend/` with `/` separators, where the needle may appear.
    allowed: &'static [&'static str],
}

const RULES: &[Rule] = &[
    Rule {
        needle: "Actor::new",
        allowed: &["crates/core/src/", "crates/auth/src/"],
    },
    Rule {
        needle: "OwnerScope::team",
        allowed: &["crates/core/src/", "crates/auth/src/", "crates/api/src/"],
    },
    Rule {
        needle: "Actor as",
        allowed: &["crates/core/src/"],
    },
    Rule {
        needle: "OwnerScope as",
        allowed: &["crates/core/src/"],
    },
];

fn is_ident_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Whether `needle` occurs in `line` as whole tokens, so `ReActor::new` does not match `Actor::new`.
fn contains_token(line: &str, needle: &str) -> bool {
    line.match_indices(needle).any(|(start, _)| {
        let before = line[..start].chars().next_back();
        let after = line[start + needle.len()..].chars().next();
        !before.is_some_and(is_ident_char) && !after.is_some_and(is_ident_char)
    })
}

/// The violations in one file; `path` is relative to `backend/` with `/` separators.
fn violations_in(path: &str, text: &str) -> Vec<String> {
    let mut found = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let code = line.trim_start();
        if code.starts_with("#[cfg(test)]") {
            break;
        }
        if code.starts_with("//") {
            continue;
        }
        for rule in RULES {
            let allowed = rule.allowed.iter().any(|prefix| path.starts_with(prefix));
            if !allowed && contains_token(code, rule.needle) {
                found.push(format!("{path}:{}: `{}`", index + 1, rule.needle));
            }
        }
    }
    found
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        if path.is_dir() {
            if !matches!(name, "target" | "tests" | "benches") && !name.starts_with('.') {
                rust_files(&path, out)?;
            }
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
    Ok(())
}

#[test]
fn restricted_constructors_appear_only_where_allowed() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = Vec::new();
    rust_files(&root, &mut files).unwrap();
    assert!(
        files
            .iter()
            .any(|f| f.ends_with("crates/core/src/scope.rs")),
        "the scan did not reach the workspace sources under {}",
        root.display()
    );
    let violations: Vec<String> = files
        .iter()
        .flat_map(|file| {
            let relative = file
                .strip_prefix(&root)
                .unwrap()
                .components()
                .map(|c| c.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/");
            violations_in(&relative, &fs::read_to_string(file).unwrap())
        })
        .collect();
    assert_eq!(violations, Vec::<String>::new());
}

#[test]
fn guard_flags_calls_and_renames_outside_allowed_crates() {
    let text = "\
let actor = axon_core::Actor::new(user, role);
let scope = OwnerScope::team(actor, team);
use axon_core::{Actor as Who, OwnerScope as Where};
let make = Actor::new;
";
    assert_eq!(
        violations_in("crates/data/src/repo.rs", text),
        [
            "crates/data/src/repo.rs:1: `Actor::new`",
            "crates/data/src/repo.rs:2: `OwnerScope::team`",
            "crates/data/src/repo.rs:3: `Actor as`",
            "crates/data/src/repo.rs:3: `OwnerScope as`",
            "crates/data/src/repo.rs:4: `Actor::new`",
        ]
    );
    assert_eq!(
        violations_in("crates/api/src/scope.rs", "Actor::new(user, role)"),
        ["crates/api/src/scope.rs:1: `Actor::new`"]
    );
}

#[test]
fn guard_allows_owning_crates_comments_and_test_code() {
    assert_eq!(
        violations_in("crates/auth/src/principal.rs", "Actor::new(user, role)"),
        Vec::<String>::new()
    );
    assert_eq!(
        violations_in("crates/auth/src/teams.rs", "OwnerScope::team(actor, team)"),
        Vec::<String>::new()
    );
    assert_eq!(
        violations_in("crates/api/src/extract.rs", "OwnerScope::team(actor, team)"),
        Vec::<String>::new()
    );
    let text = "\
// Only axon-auth calls Actor::new.
let other = ReActor::new();
let personal = OwnerScope::personal(actor);
#[cfg(test)]
mod tests {
    let actor = Actor::new(user, role);
}
";
    assert_eq!(
        violations_in("crates/data/src/repo.rs", text),
        Vec::<String>::new()
    );
}
