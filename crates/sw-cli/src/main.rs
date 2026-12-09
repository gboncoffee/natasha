//! `sw`: command line front end for The Software (see the library).

fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    sw_cli::run(&args)
}
