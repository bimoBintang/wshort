mod args;
mod error;
mod inventory;
mod lock;
mod patch;
mod registry;
mod stage;

use std::process::ExitCode;

pub use args::HELP;
pub use error::SyncError;
pub use stage::Outcome;

/// Run the command with already-split arguments (without the program name).
pub fn run(arguments: impl IntoIterator<Item = String>) -> Result<Outcome, SyncError> {
    match args::parse(arguments)? {
        args::Action::Help => {
            println!("{HELP}");
            Ok(Outcome::Success)
        }
        args::Action::Run(options) => match options.mode {
            args::Mode::Sync => {
                let outcome = stage::sync(&options)?;
                println!("vendor/wshort-v8 and vendor/deno-v8 synchronized");
                Ok(outcome)
            }
            args::Mode::Check => stage::check(&options),
            args::Mode::PatchOnly => {
                let changed = stage::patch_only()?;
                if changed {
                    println!("vendor patches applied");
                } else {
                    println!("vendor patches already applied");
                }
                Ok(Outcome::Success)
            }
        },
    }
}

/// Translate the outcome into a process exit code.
///
/// 0 = success, 1 = error, 2 = drift found by --check.
pub fn exit_code(outcome: &Outcome) -> ExitCode {
    match outcome {
        Outcome::Success => ExitCode::SUCCESS,
        Outcome::Drift(details) => {
            eprintln!("vendor drift detected:");
            for detail in details {
                eprintln!("  {detail}");
            }
            ExitCode::from(2)
        }
    }
}
