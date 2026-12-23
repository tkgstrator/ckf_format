use clap::Parser;

fn main() {
    if let Err(err) = ckf::cli::run(ckf::cli::Cli::parse()) {
        eprintln!("ckf: {err:#}");
        std::process::exit(1);
    }
}
