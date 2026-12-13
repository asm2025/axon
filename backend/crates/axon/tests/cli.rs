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
    for arg in ["--bogus", "frobnicate"] {
        let out = axon().arg(arg).output().unwrap();
        assert_eq!(out.status.code(), Some(2), "{arg}");
    }
}

#[cfg(feature = "server")]
#[test]
fn serve_refuses_an_unknown_environment() {
    let out = axon()
        .arg("serve")
        .env("AXON_ENV", "staging")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.starts_with("error: "), "{stderr}");
    assert!(stderr.contains("AXON_ENV"), "{stderr}");
}

#[cfg(feature = "server")]
#[test]
fn serve_refuses_an_unknown_role() {
    let out = clean_axon("serve")
        .env("AXON_ROLE", "both")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("AXON_ROLE"), "{stderr}");
}

/// The command with a clean environment: no `AXON_*` variable of the developer's, so neither a
/// dev server on 44410 nor the vault file (`AXON_SECRETS_FILE`) decides the result. `PATH` and
/// `SystemRoot` stay, which Windows needs for its sockets. What is set is what a complete
/// development configuration needs (`axon-config`'s `tests/common::base_vars`).
#[cfg(feature = "server")]
fn clean_axon(subcommand: &str) -> Command {
    let mut command = axon();
    command.arg(subcommand).env_clear();
    for name in ["PATH", "SystemRoot"] {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    for (name, value) in [
        ("AXON_ENV", "development"),
        ("AXON__DATABASE__USERNAME", "axon"),
        ("AXON__DATABASE__PASSWORD", "test-password"),
        (
            "AXON__CRYPTO__KEYS",
            "v1:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=",
        ),
        ("AXON__SERVER__TLS__ENABLED", "false"),
        ("AXON__HTTP__EXTRA_CA_FILES", ""),
        ("AXON__AUTH__OIDC__AUDIENCES", "axon-api"),
        ("AXON__AUTH__OIDC__WEB_CLIENT_ID", "axon-web"),
    ] {
        command.env(name, value);
    }
    command
}

#[cfg(feature = "server")]
#[test]
fn healthcheck_fails_when_nothing_listens() {
    // A port that was free a moment ago.
    let port = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().port()
    };

    let out = clean_axon("healthcheck")
        .env("AXON__SERVER__API_BIND", format!("127.0.0.1:{port}"))
        .output()
        .unwrap();

    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.starts_with("error: "), "{stderr}");
    // It got as far as the connection: the configuration loaded, and nothing answered.
    assert!(stderr.contains("cannot connect"), "{stderr}");
}

#[cfg(feature = "server")]
#[test]
fn healthcheck_succeeds_when_something_answers() {
    use std::io::{Read as _, Write as _};

    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = [0; 1024];
        let read = stream.read(&mut request).unwrap();
        assert!(request[..read].starts_with(b"GET /health "));
        stream
            .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 15\r\nconnection: close\r\n\r\n{\"status\":\"ok\"}")
            .unwrap();
    });

    let out = clean_axon("healthcheck")
        .env("AXON__SERVER__API_BIND", format!("127.0.0.1:{port}"))
        .output()
        .unwrap();

    server.join().unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[cfg(not(feature = "server"))]
#[test]
fn the_cli_build_has_no_serve() {
    for subcommand in ["serve", "healthcheck"] {
        let out = axon().arg(subcommand).output().unwrap();
        assert_eq!(out.status.code(), Some(2), "{subcommand}");
    }
}
