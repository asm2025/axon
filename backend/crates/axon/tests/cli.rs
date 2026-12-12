use std::process::Command;

fn axon() -> Command {
    Command::new(env!("CARGO_BIN_EXE_axon"))
}

fn expected_features() -> &'static str {
    if cfg!(all(feature = "server", feature = "cli")) {
        "server, cli"
    } else if cfg!(feature = "server") {
        "server"
    } else if cfg!(feature = "cli") {
        "cli"
    } else {
        "none"
    }
}

#[test]
fn version_prints_version_and_features() {
    let out = axon().arg("--version").output().unwrap();
    assert!(out.status.success());
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        format!(
            "axon {} (features: {})\n",
            env!("CARGO_PKG_VERSION"),
            expected_features()
        )
    );
}

#[test]
fn no_arguments_prints_help_and_exits_2() {
    let out = axon().output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(text.contains("Usage: axon"), "{text}");
}

#[test]
fn unknown_argument_exits_2() {
    for arg in ["serve", "--bogus"] {
        let out = axon().arg(arg).output().unwrap();
        assert_eq!(out.status.code(), Some(2), "{arg}");
    }
}
