//! The client subcommands and their flags.

/// The five client subcommands of the `axon` binary.
#[derive(clap::Subcommand, Debug)]
pub enum CliCommand {
    /// Sign in to a server.
    Login(LoginArgs),
    /// Clear the stored session and revoke the refresh token where possible.
    Logout(LogoutArgs),
    /// Show the signed-in user, role, status and teams.
    Whoami(WhoamiArgs),
    /// Show the server URL, probes, auth mode and signed-in identity.
    Status(StatusArgs),
    /// Manage gateway tokens.
    Tokens {
        /// The token subcommand.
        #[command(subcommand)]
        command: TokensCommand,
    },
}

/// Flags of `axon login`.
#[derive(clap::Args, Debug)]
pub struct LoginArgs {
    /// The server URL.
    #[arg(long)]
    pub server: Option<String>,
    /// Read the local API key from standard input instead of a hidden prompt.
    #[arg(long)]
    pub api_key_stdin: bool,
    /// Do not open the browser for the device sign-in.
    #[arg(long)]
    pub no_browser: bool,
    /// Store the session in an owner-only file instead of the OS keyring.
    #[arg(long)]
    pub insecure_file_store: bool,
}

/// Flags of `axon logout`.
#[derive(clap::Args, Debug)]
pub struct LogoutArgs {
    /// The server URL.
    #[arg(long)]
    pub server: Option<String>,
    /// Print the result as JSON.
    #[arg(long)]
    pub json: bool,
}

/// Flags of `axon whoami`.
#[derive(clap::Args, Debug)]
pub struct WhoamiArgs {
    /// The server URL.
    #[arg(long)]
    pub server: Option<String>,
    /// Print the identity as JSON.
    #[arg(long)]
    pub json: bool,
}

/// Flags of `axon status`.
#[derive(clap::Args, Debug)]
pub struct StatusArgs {
    /// The server URL.
    #[arg(long)]
    pub server: Option<String>,
    /// Print the report as JSON.
    #[arg(long)]
    pub json: bool,
}

/// The subcommands of `axon tokens`.
#[derive(clap::Subcommand, Debug)]
pub enum TokensCommand {
    /// List the live gateway tokens.
    List(TokensListArgs),
    /// Create a gateway token and show its secret once.
    Create(TokensCreateArgs),
    /// Revoke a gateway token.
    Revoke(TokensRevokeArgs),
}

/// Flags of `axon tokens list`.
#[derive(clap::Args, Debug)]
pub struct TokensListArgs {
    /// The server URL.
    #[arg(long)]
    pub server: Option<String>,
    /// Print the tokens as JSON.
    #[arg(long)]
    pub json: bool,
}

/// Arguments of `axon tokens create`.
#[derive(clap::Args, Debug)]
pub struct TokensCreateArgs {
    /// The name of the token.
    pub name: String,
    /// The team the token acts for, as an id or a name; omitted for a personal token.
    #[arg(long)]
    pub team: Option<String>,
    /// Days until the token expires; omitted for never.
    #[arg(long)]
    pub expires: Option<u32>,
    /// The server URL.
    #[arg(long)]
    pub server: Option<String>,
    /// Print the created token as JSON.
    #[arg(long)]
    pub json: bool,
}

/// Arguments of `axon tokens revoke`.
#[derive(clap::Args, Debug)]
pub struct TokensRevokeArgs {
    /// The id of the token to revoke.
    pub id: String,
    /// The server URL.
    #[arg(long)]
    pub server: Option<String>,
    /// Print the result as JSON.
    #[arg(long)]
    pub json: bool,
}

#[cfg(test)]
mod tests {
    use clap::Parser as _;

    use super::{
        CliCommand, LoginArgs, LogoutArgs, StatusArgs, TokensCommand, TokensCreateArgs,
        TokensListArgs, TokensRevokeArgs, WhoamiArgs,
    };

    #[derive(clap::Parser)]
    struct Wrapper {
        #[command(subcommand)]
        command: CliCommand,
    }

    fn parse(args: &[&str]) -> Result<CliCommand, clap::Error> {
        Wrapper::try_parse_from(std::iter::once("axon").chain(args.iter().copied()))
            .map(|wrapper| wrapper.command)
    }

    #[test]
    fn clap_parses_all_cli_subcommands_and_flags() {
        let command = parse(&[
            "login",
            "--server",
            "https://axongw.local:44410",
            "--api-key-stdin",
            "--no-browser",
            "--insecure-file-store",
        ])
        .unwrap();
        assert!(matches!(
            command,
            CliCommand::Login(LoginArgs {
                server: Some(ref server),
                api_key_stdin: true,
                no_browser: true,
                insecure_file_store: true,
            }) if server == "https://axongw.local:44410"
        ));

        assert!(matches!(
            parse(&["logout", "--json"]).unwrap(),
            CliCommand::Logout(LogoutArgs {
                server: None,
                json: true
            })
        ));
        assert!(matches!(
            parse(&["whoami", "--json"]).unwrap(),
            CliCommand::Whoami(WhoamiArgs {
                server: None,
                json: true
            })
        ));
        assert!(matches!(
            parse(&["status", "--json"]).unwrap(),
            CliCommand::Status(StatusArgs {
                server: None,
                json: true
            })
        ));
        assert!(matches!(
            parse(&["tokens", "list", "--json"]).unwrap(),
            CliCommand::Tokens {
                command: TokensCommand::List(TokensListArgs {
                    server: None,
                    json: true
                })
            }
        ));
        assert!(matches!(
            parse(&["tokens", "create", "ci", "--expires", "30"]).unwrap(),
            CliCommand::Tokens {
                command: TokensCommand::Create(TokensCreateArgs {
                    ref name,
                    ref team,
                    expires: Some(30),
                    server: None,
                    json: false
                })
            } if name == "ci" && team.is_none()
        ));
        assert!(matches!(
            parse(&["tokens", "create", "ci", "--team", "Platform", "--expires", "30"]).unwrap(),
            CliCommand::Tokens {
                command: TokensCommand::Create(TokensCreateArgs {
                    ref name,
                    team: Some(ref team),
                    expires: Some(30),
                    server: None,
                    json: false
                })
            } if name == "ci" && team == "Platform"
        ));
        let id = "0190e8a0-0000-7000-8000-000000000201";
        assert!(matches!(
            parse(&["tokens", "revoke", id]).unwrap(),
            CliCommand::Tokens {
                command: TokensCommand::Revoke(TokensRevokeArgs {
                    ref id,
                    server: None,
                    json: false
                })
            } if id == "0190e8a0-0000-7000-8000-000000000201"
        ));

        assert!(parse(&["whoami", "--insecure-file-store"]).is_err());
    }
}
