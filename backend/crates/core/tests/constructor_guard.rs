//! Guard: production code builds an `Actor`, a team `OwnerScope` or a `reqwest` client only where the
//! contracts allow.
//!
//! The constructors are public because `axon-core` sits below every crate that calls them, and Rust
//! cannot limit a public function to one downstream crate. `clippy.toml` disallows every guarded
//! constructor and method through `disallowed-methods`, which resolves names, so a type alias, a
//! renamed import, `<Actor>::new` or a function pointer is still caught. Each allowed call site carries a scoped
//! `#[expect(clippy::disallowed_methods, reason = "…")]`. Clippy cannot say where that expect may
//! appear, so this test does, together with what keeps the lint itself in force:
//!
//! - `clippy::disallowed_methods` is named only in `axon-auth` (it builds an `Actor` from a verified
//!   `Principal`, F5, and holds the team services), `crates/api/src/auth/scope.rs` (the `TeamScope`
//!   extractor, F6, the one place that builds a team `OwnerScope` outside `axon-auth`) and the two
//!   files of `axon-http` that wrap `reqwest`: one builds its client and sends through it, the other
//!   reads response bodies.
//! - `Actor::new` is written only in `axon-auth`, so `axon-api` cannot use its expect to build actors.
//! - No production code names `clippy::all` or `clippy::style`, the groups `disallowed_methods`
//!   belongs to, so no group-level allow switches it off.
//! - Every member crate inherits the workspace lints and adds no lint table of its own, and the
//!   workspace lints do not lower `disallowed_methods` or `style`.
//! - The `clippy.toml` entries still match the sources: a path clippy cannot resolve is only a
//!   warning, so a moved or renamed constructor would otherwise drop its rule without a failure.
//!
//! `clippy.toml` also disallows the `reqwest` constructors, so every client comes from `axon-http`
//! with its TLS roots and timeouts, and the `reqwest` methods that send a request or read a
//! response, so both go through `axon-http`, which redacts the URL of every error. The manifests
//! keep it that way:
//!
//! - No member but `axon-http` depends on `reqwest`, under its own name or another.
//! - The workspace `reqwest` entry turns default features off, and neither it nor `axon-http` turns
//!   on `blocking` or `cookies`.
//!
//! Test code is exempt: files under a `tests/` or `benches/` directory, and every line from a file's
//! first `#[cfg(test)]` on (the test module ends the file by convention). A phase that adds an
//! allowed call site in another crate extends `RULES` in the same change, with the narrowest path
//! prefix, where review sees it.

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
        needle: "clippy::disallowed_methods",
        allowed: &[
            "crates/auth/src/",
            "crates/api/src/auth/scope.rs",
            "crates/http/src/body.rs",
            "crates/http/src/client.rs",
        ],
    },
    Rule {
        needle: "Actor::new",
        allowed: &["crates/core/src/", "crates/auth/src/"],
    },
    Rule {
        needle: "clippy::all",
        allowed: &[],
    },
    Rule {
        needle: "clippy::style",
        allowed: &[],
    },
];

/// Each `clippy.toml` path with the source file and the texts that show it still resolves.
const DISALLOWED: &[(&str, &str, &[&str])] = &[
    (
        "axon_core::identity::Actor::new",
        "crates/core/src/identity.rs",
        &["impl Actor {", "pub const fn new("],
    ),
    (
        "axon_core::OwnerScope::team",
        "crates/core/src/scope.rs",
        &["impl OwnerScope {", "pub fn team("],
    ),
];

/// The `reqwest` constructors and methods. They are external, so there is no source marker to check
/// them against.
const REQWEST_DISALLOWED: &[&str] = &[
    "reqwest::Client::new",
    "reqwest::Client::builder",
    "reqwest::ClientBuilder::new",
    "reqwest::get",
    "reqwest::Client::execute",
    "reqwest::RequestBuilder::send",
    "reqwest::Response::text",
    "reqwest::Response::text_with_charset",
    "reqwest::Response::json",
    "reqwest::Response::bytes",
    "reqwest::Response::chunk",
    "reqwest::Response::error_for_status",
    "reqwest::Response::error_for_status_ref",
];

/// The one member manifest that may depend on `reqwest`.
const REQWEST_MANIFEST: &str = "crates/http/Cargo.toml";

/// Whether a trimmed manifest line declares a dependency named `reqwest`, as a key or a table.
fn declares_reqwest(line: &str) -> bool {
    let line = line.replace(['"', '\''], "");
    let key = line
        .strip_prefix("reqwest")
        .is_some_and(|rest| rest.starts_with([' ', '.', '=']));
    key || (line.starts_with('[') && line.ends_with(".reqwest]"))
}

/// Whether a manifest line depends on `reqwest` under another name.
fn renames_reqwest(line: &str) -> bool {
    line.replace(' ', "")
        .replace('\'', "\"")
        .contains("package=\"reqwest\"")
}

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

/// The violations in one Rust file; `path` is relative to `backend/` with `/` separators.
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

/// Whether a manifest line of `axon-http` turns on `blocking` or `cookies`: as a feature of its
/// `reqwest` dependency, or forwarded from a feature of its own.
fn turns_on_forbidden_feature(line: &str) -> bool {
    let line = line.replace('\'', "\"");
    ["blocking", "cookies"].iter().any(|feature| {
        [
            format!("\"{feature}\""),
            format!("reqwest/{feature}"),
            format!("reqwest?/{feature}"),
        ]
        .iter()
        .any(|form| line.contains(form.as_str()))
    })
}

/// The violations in a member crate's `Cargo.toml`: it must inherit the workspace lints and add no
/// lint table of its own, only `axon-http` may depend on `reqwest`, and it may not turn on
/// `blocking` or `cookies`.
fn member_manifest_violations(path: &str, text: &str) -> Vec<String> {
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    let mut found = Vec::new();
    let inherits = lines
        .windows(2)
        .any(|pair| pair[0] == "[lints]" && pair[1] == "workspace = true");
    if !inherits {
        found.push(format!("{path}: no `[lints] workspace = true`"));
    }
    for (index, line) in lines.iter().enumerate() {
        if line.starts_with("[lints.") {
            found.push(format!("{path}:{}: own lint table `{line}`", index + 1));
        }
        if path != REQWEST_MANIFEST {
            if declares_reqwest(line) || renames_reqwest(line) {
                found.push(format!(
                    "{path}:{}: only `axon-http` depends on `reqwest`: `{line}`",
                    index + 1
                ));
            }
        } else if turns_on_forbidden_feature(line) {
            // A member's `features` add to those of the workspace entry.
            found.push(format!(
                "{path}:{}: forbidden `reqwest` feature: `{line}`",
                index + 1
            ));
        }
    }
    found
}

/// The violations in the workspace `Cargo.toml`: its lints must not lower `disallowed_methods` or
/// the `style` group, and its `reqwest` entry must keep the features narrow.
fn workspace_manifest_violations(text: &str) -> Vec<String> {
    let mut found: Vec<String> = text
        .lines()
        .enumerate()
        .filter(|(_, line)| {
            let key = line.trim_start();
            ["disallowed_methods", "disallowed-methods", "style"]
                .iter()
                .any(|name| key.starts_with(name))
        })
        .map(|(index, line)| format!("Cargo.toml:{}: `{}`", index + 1, line.trim()))
        .collect();
    for (index, line) in text.lines().map(str::trim).enumerate() {
        if declares_reqwest(line) {
            let entry = line.replace(' ', "");
            let narrow = entry.starts_with("reqwest={")
                && entry.ends_with('}')
                && entry.contains("default-features=false")
                && !entry.contains("blocking")
                && !entry.contains("cookies");
            if !narrow {
                found.push(format!(
                    "Cargo.toml:{}: `reqwest` must be one line with `default-features = false` and \
                     neither `blocking` nor `cookies`: `{line}`",
                    index + 1
                ));
            }
        } else if renames_reqwest(line) {
            found.push(format!(
                "Cargo.toml:{}: only `axon-http` depends on `reqwest`: `{line}`",
                index + 1
            ));
        }
    }
    found
}

fn files_named(
    dir: &Path,
    wanted: &dyn Fn(&Path) -> bool,
    out: &mut Vec<PathBuf>,
) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        if path.is_dir() {
            if !matches!(name, "target" | "tests" | "benches") && !name.starts_with('.') {
                files_named(&path, wanted, out)?;
            }
        } else if wanted(&path) {
            out.push(path);
        }
    }
    Ok(())
}

fn backend_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn relative(root: &Path, file: &Path) -> String {
    // Every scanned file lies under `root`, because the walk starts there.
    file.strip_prefix(root)
        .unwrap_or(file)
        .components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

#[test]
fn restricted_constructors_and_their_lint_appear_only_where_allowed() {
    let root = backend_root();
    let mut files = Vec::new();
    files_named(
        &root,
        &|p| p.extension().is_some_and(|ext| ext == "rs"),
        &mut files,
    )
    .unwrap();
    assert!(
        files
            .iter()
            .any(|f| f.ends_with("crates/core/src/scope.rs")),
        "the scan did not reach the workspace sources under {}",
        root.display()
    );
    let violations: Vec<String> = files
        .iter()
        .flat_map(|file| violations_in(&relative(&root, file), &fs::read_to_string(file).unwrap()))
        .collect();
    assert_eq!(violations, Vec::<String>::new());
}

#[test]
fn every_crate_keeps_the_workspace_lints() {
    let root = backend_root();
    let mut manifests = Vec::new();
    files_named(
        &root,
        &|p| p.file_name().is_some_and(|n| n == "Cargo.toml"),
        &mut manifests,
    )
    .unwrap();
    let mut violations = Vec::new();
    for manifest in &manifests {
        let path = relative(&root, manifest);
        let text = fs::read_to_string(manifest).unwrap();
        if path == "Cargo.toml" {
            violations.extend(workspace_manifest_violations(&text));
        } else {
            violations.extend(member_manifest_violations(&path, &text));
        }
    }
    assert!(
        manifests.len() > 1,
        "no member manifests under {}",
        root.display()
    );
    assert_eq!(violations, Vec::<String>::new());
}

#[test]
fn clippy_toml_disallows_the_constructors_at_their_current_paths() {
    let root = backend_root();
    let clippy = fs::read_to_string(root.join("clippy.toml")).unwrap();
    for (path, source, markers) in DISALLOWED {
        assert!(
            clippy.contains(&format!("path = \"{path}\"")),
            "clippy.toml lacks `{path}`"
        );
        let text = fs::read_to_string(root.join(source)).unwrap();
        for marker in *markers {
            assert!(
                text.contains(marker),
                "`{path}` no longer matches {source}: `{marker}` is missing"
            );
        }
    }
    for path in REQWEST_DISALLOWED {
        assert!(
            clippy.contains(&format!("path = \"{path}\"")),
            "clippy.toml lacks `{path}`"
        );
    }
    let lib = fs::read_to_string(root.join("crates/core/src/lib.rs")).unwrap();
    assert!(
        lib.contains("pub use scope::OwnerScope;"),
        "`axon_core::OwnerScope` is no longer re-exported at the crate root"
    );
}

#[test]
fn guard_flags_lint_names_and_direct_calls_outside_allowed_crates() {
    let text = "\
#[expect(clippy::disallowed_methods, reason = \"forged\")]
let actor = axon_core::Actor::new(user, role);
#[allow(clippy::all)]
#![expect(clippy::style)]
";
    assert_eq!(
        violations_in("crates/data/src/repo.rs", text),
        [
            "crates/data/src/repo.rs:1: `clippy::disallowed_methods`",
            "crates/data/src/repo.rs:2: `Actor::new`",
            "crates/data/src/repo.rs:3: `clippy::all`",
            "crates/data/src/repo.rs:4: `clippy::style`",
        ]
    );
    assert_eq!(
        violations_in("crates/api/src/scope.rs", "Actor::new(user, role)"),
        ["crates/api/src/scope.rs:1: `Actor::new`"]
    );
    // Only the scope file of `axon-api` may name the lint, not its other files.
    let api = "#[expect(clippy::disallowed_methods, reason = \"membership checked\")]";
    assert_eq!(
        violations_in("crates/api/src/auth/extract.rs", api),
        ["crates/api/src/auth/extract.rs:1: `clippy::disallowed_methods`"]
    );
    assert_eq!(
        violations_in("crates/auth/src/lib.rs", "#![allow(clippy::all)]"),
        ["crates/auth/src/lib.rs:1: `clippy::all`"]
    );
    let factory = "#[expect(clippy::disallowed_methods, reason = \"the reqwest factory\")]";
    assert_eq!(
        violations_in("crates/http/src/client.rs", factory),
        Vec::<String>::new()
    );
    assert_eq!(
        violations_in("crates/http/src/tls.rs", factory),
        ["crates/http/src/tls.rs:1: `clippy::disallowed_methods`"]
    );
}

#[test]
fn guard_allows_owning_crates_comments_and_test_code() {
    let auth = "\
#[expect(clippy::disallowed_methods, reason = \"built from a verified Principal\")]
let actor = Actor::new(user, role);
";
    assert_eq!(
        violations_in("crates/auth/src/principal.rs", auth),
        Vec::<String>::new()
    );
    let api = "#[expect(clippy::disallowed_methods, reason = \"membership checked\")]";
    assert_eq!(
        violations_in("crates/api/src/auth/scope.rs", api),
        Vec::<String>::new()
    );
    let text = "\
// Only axon-auth calls Actor::new; clippy::disallowed_methods enforces it.
let other = ReActor::new();
let lints = clippy::all_things;
#[cfg(test)]
mod tests {
    #[expect(clippy::disallowed_methods, reason = \"test\")]
    fn make() { Actor::new(user, role); }
}
";
    assert_eq!(
        violations_in("crates/data/src/repo.rs", text),
        Vec::<String>::new()
    );
}

#[test]
fn guard_checks_member_and_workspace_manifests() {
    let good = "[package]\nname = \"x\"\n\n[lints]\nworkspace = true\n";
    assert_eq!(
        member_manifest_violations("crates/x/Cargo.toml", good),
        Vec::<String>::new()
    );
    let own = "[package]\nname = \"x\"\n\n[lints.clippy]\ndisallowed_methods = \"allow\"\n";
    assert_eq!(
        member_manifest_violations("crates/x/Cargo.toml", own),
        [
            "crates/x/Cargo.toml: no `[lints] workspace = true`",
            "crates/x/Cargo.toml:4: own lint table `[lints.clippy]`",
        ]
    );
    let workspace = "[workspace.lints.clippy]\npedantic = \"warn\"\nstyle = \"allow\"\ndisallowed_methods = \"allow\"\n";
    assert_eq!(
        workspace_manifest_violations(workspace),
        [
            "Cargo.toml:3: `style = \"allow\"`",
            "Cargo.toml:4: `disallowed_methods = \"allow\"`",
        ]
    );
}

#[test]
fn guard_keeps_reqwest_in_axon_http() {
    let manifest = |dependency: &str| format!("[lints]\nworkspace = true\n\n{dependency}\n");
    for (dependency, line) in [
        (
            "[dependencies]\nreqwest.workspace = true",
            "reqwest.workspace = true",
        ),
        ("[dependencies]\nreqwest = \"0.13\"", "reqwest = \"0.13\""),
        ("[dependencies.reqwest]", "[dependencies.reqwest]"),
        ("[dev-dependencies.reqwest]", "[dev-dependencies.reqwest]"),
        (
            "[target.'cfg(target_os = \"linux\")'.dependencies.reqwest]",
            "[target.'cfg(target_os = \"linux\")'.dependencies.reqwest]",
        ),
        (
            "[dependencies]\nhttp = { package = \"reqwest\", version = \"0.13\" }",
            "http = { package = \"reqwest\", version = \"0.13\" }",
        ),
    ] {
        let text = manifest(dependency);
        let number = text.lines().position(|l| l == line).unwrap() + 1;
        assert_eq!(
            member_manifest_violations("crates/data/Cargo.toml", &text),
            [format!(
                "crates/data/Cargo.toml:{number}: only `axon-http` depends on `reqwest`: `{line}`"
            )]
        );
    }
    let other = manifest("[dependencies]\nreqwest-retry = \"1.0\"\naxon-http.workspace = true");
    assert_eq!(
        member_manifest_violations("crates/data/Cargo.toml", &other),
        Vec::<String>::new()
    );
}

#[test]
fn guard_keeps_blocking_and_cookies_off() {
    let manifest =
        |dependency: &str| format!("[lints]\nworkspace = true\n\n[dependencies]\n{dependency}\n");
    let plain = manifest("reqwest.workspace = true");
    assert_eq!(
        member_manifest_violations("crates/http/Cargo.toml", &plain),
        Vec::<String>::new()
    );
    for feature in ["blocking", "cookies"] {
        let line = format!("reqwest = {{ workspace = true, features = [\"{feature}\"] }}");
        assert_eq!(
            member_manifest_violations("crates/http/Cargo.toml", &manifest(&line)),
            [format!(
                "crates/http/Cargo.toml:5: forbidden `reqwest` feature: `{line}`"
            )]
        );
        // Forwarded from a feature of `axon-http` itself.
        for form in [format!("reqwest/{feature}"), format!("reqwest?/{feature}")] {
            let line = format!("extra = ['{form}']");
            assert_eq!(
                member_manifest_violations(
                    "crates/http/Cargo.toml",
                    &manifest(&format!("[features]\n{line}"))
                ),
                [format!(
                    "crates/http/Cargo.toml:6: forbidden `reqwest` feature: `{line}`"
                )]
            );
        }
    }
    let allowed = manifest("[features]\nextra = [\"reqwest/json\"]");
    assert_eq!(
        member_manifest_violations("crates/http/Cargo.toml", &allowed),
        Vec::<String>::new()
    );

    let entry = |line: &str| format!("[workspace.dependencies]\n{line}\n");
    let good = "reqwest = { version = \"0.13\", default-features = false, features = [\"json\"] }";
    assert_eq!(
        workspace_manifest_violations(&entry(good)),
        Vec::<String>::new()
    );
    for bad in [
        "reqwest = \"0.13\"",
        "reqwest = { version = \"0.13\", features = [\"json\"] }",
        "reqwest = { version = \"0.13\", default-features = false, features = [\"blocking\"] }",
        "reqwest = { version = \"0.13\", default-features = false, features = [\"cookies\"] }",
        "reqwest = { version = \"0.13\", default-features = false, features = [",
    ] {
        assert_eq!(
            workspace_manifest_violations(&entry(bad)),
            [format!(
                "Cargo.toml:2: `reqwest` must be one line with `default-features = false` and \
                 neither `blocking` nor `cookies`: `{bad}`"
            )]
        );
    }
    let renamed = "http = { package = \"reqwest\", version = \"0.13\" }";
    assert_eq!(
        workspace_manifest_violations(&entry(renamed)),
        [format!(
            "Cargo.toml:2: only `axon-http` depends on `reqwest`: `{renamed}`"
        )]
    );
}
