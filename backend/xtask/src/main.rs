use std::process::ExitCode;

fn main() -> ExitCode {
    eprintln!("usage: cargo xtask <task>");
    eprintln!("no tasks yet");
    ExitCode::from(2)
}
