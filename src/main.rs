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

fn print_man_page() -> ExitCode {
    match clap_mangen::Man::new(Cli::command()).render(&mut io::stdout()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: cannot write the man page: {err}");
            ExitCode::FAILURE
        }
    }
}
