use std::process::ExitCode;

use clap::Parser;
use git_safe_delete::{
    cli::Cli,
    delete::{self, Outcome},
};

fn main() -> ExitCode {
    let cli = Cli::parse();
    match delete::run(&cli) {
        Ok(Outcome::Deleted(msg) | Outcome::WouldDelete(msg)) => {
            println!("{msg}");
            ExitCode::SUCCESS
        }
        Ok(Outcome::Refused(msg)) => {
            eprintln!("refusing: {msg}");
            ExitCode::FAILURE
        }
        Err(err) => {
            eprintln!("error: {err:#}");
            ExitCode::FAILURE
        }
    }
}
