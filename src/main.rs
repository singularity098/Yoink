//! Yoink on the command line, then the window.

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let first = args.first().map(String::as_str);
    let command = first.filter(|c| yoink::cli::COMMANDS.contains(c));
    // The window logs what it does; on the command line only what went wrong.
    let level = if first.is_none() { "info" } else { "warn" };
    if first.is_some() {
        // Piped into `head` and the like: end quietly when the reader stops,
        // as command-line tools do, rather than panic on a broken pipe.
        // SAFETY: setting a signal's disposition to the default, before any
        // threads start.
        unsafe {
            libc::signal(libc::SIGPIPE, libc::SIG_DFL);
        }
    }
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or(level)).init();
    let result = match (first, command) {
        (_, Some(c)) => yoink::cli::run(c, &args[1..]),
        (None, _) => yoink::run().map(|_| 0),
        (Some("--version" | "-V"), _) => {
            println!("yoink {}", yoink::VERSION);
            Ok(0)
        }
        (Some("--help" | "-h"), _) => {
            println!("{}", yoink::cli::USAGE);
            Ok(0)
        }
        (Some("--plasma-status"), _) => {
            let dirs = yoink::config::Settings::load().dirs;
            println!("{}", yoink::plasma::state(&dirs).describe());
            Ok(0)
        }
        (Some("--install-plasma-env"), _) => {
            let dirs = yoink::config::Settings::load().dirs;
            yoink::plasma::install(&dirs).map(|path| {
                println!("Wrote {} (takes effect at the next login)", path.display());
                0
            })
        }
        (Some("--remove-plasma-env"), _) => yoink::plasma::remove().map(|_| {
            println!("Removed the Plasma script (takes effect at the next login)");
            0
        }),
        // The older spellings of `probe` and `inspect`.
        (Some("--probe"), _) => yoink::cli::run("probe", &args[1..]),
        (Some("--inspect"), _) => yoink::cli::run("inspect", &args[1..]),
        (Some(other), _) => Err(anyhow::anyhow!("unknown command {other} (see yoink --help)")),
    };
    match result {
        Ok(code) => ExitCode::from(code),
        Err(e) => {
            eprintln!("yoink: {e:#}");
            ExitCode::FAILURE
        }
    }
}
