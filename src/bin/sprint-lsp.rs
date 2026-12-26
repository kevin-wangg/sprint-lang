use std::env;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    if let Some(arg) = args.first().map(String::as_str) {
        match arg {
            "--version" | "-V" => {
                println!("sprint-lsp {}", env!("CARGO_PKG_VERSION"));
                return ExitCode::SUCCESS;
            }
            "--help" | "-h" => {
                println!(
                    "sprint-lsp {} — Language Server Protocol server for Sprint\n\
                     Runs over stdio (JSON-RPC 2.0).\n\n\
                     Options:\n\
                       -h, --help     Print help\n\
                       -V, --version  Print version",
                    env!("CARGO_PKG_VERSION")
                );
                return ExitCode::SUCCESS;
            }
            "--stdio" => {}
            other => {
                eprintln!("sprint-lsp: unknown argument '{other}'");
                return ExitCode::from(2);
            }
        }
    }

    let mut server = sprint::lsp::server::LspServer::new();
    match server.run_stdio() {
        Ok(code) => ExitCode::from(code as u8),
        Err(err) => {
            eprintln!("sprint-lsp error: {err}");
            ExitCode::from(1)
        }
    }
}
