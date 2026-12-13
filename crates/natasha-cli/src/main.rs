//! `natasha`: command line front end for Natasha (see the library).

fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    natasha_cli::run(&args)
}
