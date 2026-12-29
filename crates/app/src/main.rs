use std::process::ExitCode;

use mlock::{
    cli::{self, Command},
    ready,
};

fn main() -> ExitCode {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn,mlock=info"))
        .init();
    let result = match cli::parse(std::env::args().skip(1)) {
        Ok(Command::Help) => {
            println!("{}", cli::HELP);
            return ExitCode::SUCCESS;
        }
        Ok(Command::Version) => {
            println!("mlock {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        Ok(Command::Run {
            mode,
            config,
            ready_fd,
        }) => {
            ready::from_fd(ready_fd).and_then(|ready| mlock::start(mode, config.as_deref(), ready))
        }
        Ok(Command::Daemonize { config }) => ready::daemonize(config.as_deref()),
        Err(message) => {
            eprintln!("mlock: {message}\n\n{}", cli::HELP);
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            log::error!("{error:#}");
            ExitCode::FAILURE
        }
    }
}
