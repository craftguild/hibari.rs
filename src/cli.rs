use clap::{CommandFactory, Parser, Subcommand};
use craftguild_cli::{Brand, BuildInfo};
use std::{io, process::ExitCode};

#[derive(Parser)]
#[command(
    name = "hibari",
    about = "Serve and play a home media library",
    disable_version_flag = true
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Index and serve the configured library over DLNA
    Server,
    /// Start the local browser player and administration UI
    Ui,
    /// Print the embedded CycloneDX SBOM
    Sbom,
    /// Print the bundled codec and Web UI licenses
    Licenses,
}

pub fn run(info: BuildInfo<'_>, sbom: &[u8]) -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let brand = Brand {
        banner: include_str!("../assets/banner.txt"),
        project: "hibari.rs",
    };
    let mut out = io::stdout().lock();
    let result = if args.is_empty() || (args.len() == 1 && (args[0] == "--help" || args[0] == "-h"))
    {
        craftguild_cli::help(
            &mut out,
            brand,
            &Cli::command().render_long_help().to_string(),
        )
    } else if args.len() == 1 && (args[0] == "--version" || args[0] == "-V") {
        craftguild_cli::version(&mut out, brand, info)
    } else {
        match Cli::parse().command {
            Command::Sbom => craftguild_cli::sbom(&mut out, sbom),
            Command::Licenses => {
                use io::Write;
                out.write_all(
                    concat!(
                        include_str!("../LICENSE-MIT"),
                        include_str!("../LICENSE-APACHE"),
                        include_str!("../assets/third-party/NOTICE.txt"),
                        include_str!("../assets/third-party/LGPL-3.0.txt"),
                        include_str!("../assets/third-party/GPL-3.0.txt"),
                        include_str!("../assets/third-party/LAME-COPYING.txt"),
                        include_str!("../assets/third-party/OPUS-COPYING.txt"),
                        include_str!("../assets/third-party/REACT.txt"),
                        include_str!("../assets/third-party/GRAPHQL-WS.txt"),
                        include_str!("../assets/third-party/LUCIDE.txt"),
                        include_str!("../assets/third-party/TAILWIND.txt"),
                        include_str!("../assets/third-party/IBM-PLEX.txt"),
                        include_str!("../assets/third-party/IBM-PLEX-JP.txt")
                    )
                    .as_bytes(),
                )
            }
            command => {
                drop(out);
                let component = if matches!(command, Command::Server) {
                    "server"
                } else {
                    "ui"
                };
                let logs = crate::logging::start(component);
                let result = tokio::runtime::Runtime::new()
                    .map_err(anyhow::Error::from)
                    .and_then(|runtime| {
                        let result = runtime.block_on(async {
                            let config = crate::config::Config::load()?;
                            match command {
                                Command::Server => crate::server::serve(config).await,
                                Command::Ui => crate::ui::serve(config).await,
                                _ => unreachable!(),
                            }
                        });
                        runtime.shutdown_timeout(std::time::Duration::from_secs(2));
                        result
                    });
                let code = match result {
                    Ok(()) => {
                        crate::logging::record!(INFO, Service, "stopped", "Service stopped");
                        ExitCode::SUCCESS
                    }
                    Err(error) => {
                        crate::logging::record!(ERROR, Service, "failed", reason = %format!("{error:#}"), "Service failed");
                        ExitCode::FAILURE
                    }
                };
                logs.finish();
                return code;
            }
        }
    };
    if result.is_ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
