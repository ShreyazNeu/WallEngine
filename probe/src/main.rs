use std::process::ExitCode;
use wallengine_platform_win::{desktop::startup, run_probe};

fn main() -> ExitCode {
    tracing_subscriber::fmt().without_time().init();
    let simulate = std::env::args_os().skip(1).any(|a| a == "--simulate");
    match startup(|| run_probe(simulate)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            tracing::error!(%err,"attachment probe failed");
            ExitCode::FAILURE
        }
    }
}
