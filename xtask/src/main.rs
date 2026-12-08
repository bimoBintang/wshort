//! Build helpers: snapshot, codegen, bench, and vendored V8 sync.

mod sync_vendor_v8;

use std::process::ExitCode;

fn main() -> ExitCode {
    let mut arguments = std::env::args().skip(1);
    let task = arguments.next();

    match task.as_deref() {
        Some("sync-vendor-v8") => match sync_vendor_v8::run(arguments) {
            Ok(outcome) => sync_vendor_v8::exit_code(&outcome),
            Err(error) => {
                eprintln!("error: {error}");
                ExitCode::from(1)
            }
        },
        Some("help") | None => {
            println!("tasks: help | snapshot | codegen | bench | sync-vendor-v8");
            ExitCode::SUCCESS
        }
        Some(other) => {
            eprintln!("unknown task '{other}'");
            eprintln!("tasks: help | snapshot | codegen | bench | sync-vendor-v8");
            ExitCode::from(1)
        }
    }
}
