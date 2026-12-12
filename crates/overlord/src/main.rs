//! `overlord <verb> …`.

use std::io::Write;
use std::process::ExitCode;

use overlord::cli::registry;
use overlord_core::Env;

fn main() -> ExitCode {
    // One subscriber for every verb: overlordd and the CLI's write their log lines through it.
    overlord::telemetry::subscriber::init();
    let env = Env::process();
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let code = match registry(&env) {
        Ok(registry) => overlord::client::main(&registry, &argv, &env),
        Err(e) => {
            // The registry is wired at build time: an error here is a bug in a layer's registration.
            let _ = writeln!(std::io::stderr(), "overlord: {e}");
            1
        }
    };
    ExitCode::from(u8::try_from(code).unwrap_or(1))
}
