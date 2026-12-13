use std::{env, io, process::ExitCode};

use clap::{CommandFactory, Parser};
use git_safe_delete::{
    cli::Cli,
    delete::{self, Outcome},
};

/// Hidden flag that prints the man page (roff) and exits.  The man page is
/// what `git safe-delete --help` opens, because git turns `--help` into
/// `git help safe-delete`.  The flag is not part of `Cli`, so it does not
/// show in `--help` and does not make the branch argument optional.
const MAN_PAGE_FLAG: &str = "--man-page";

fn main() -> ExitCode {
    let args: Vec<_> = env::args_os().skip(1).collect();
    if args.len() == 1 && args[0] == MAN_PAGE_FLAG {
        return print_man_page();
    }

    let cli = Cli::parse();
    let results = match delete::run(&cli) {
        Ok(results) => results,
        Err(err) => {
            eprintln!("error: {err:#}");
            return ExitCode::FAILURE;
        }
    };
    // With --all, a branch that is not merged is a normal result, not a
    // failure.
    let mut failed = false;
    for result in results {
        match result {
            Ok(Outcome::Deleted(msg) | Outcome::WouldDelete(msg)) => println!("{msg}"),
            Ok(Outcome::Refused(msg)) if cli.all => println!("keeping: {msg}"),
            Ok(Outcome::Refused(msg)) => {
                eprintln!("refusing: {msg}");
                failed = true;
            }
            Err(err) => {
                eprintln!("error: {err:#}");
                failed = true;
            }
        }
    }
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

fn print_man_page() -> ExitCode {
    match clap_mangen::Man::new(Cli::command()).render(&mut io::stdout()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: cannot write the man page: {err}");
            ExitCode::FAILURE
        }
    }
}
