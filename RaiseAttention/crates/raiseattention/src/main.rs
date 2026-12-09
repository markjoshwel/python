//! the raiseattention command

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand, ValueEnum};

use raiseattention::flow::{Analysis, analyse};
use raiseattention::know::Level;
use raiseattention::world::{Cache, Config, Roots, World, find_root};
use raiseattention::{lsp, report};

/// where haven't you caught your exceptions?
#[derive(Parser)]
#[command(name = "raiseattention", version, max_term_width = 100)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// report exceptions that nothing catches on some way out of the project
    Check {
        #[command(flatten)]
        project: Project,

        /// print json instead of text
        #[arg(long)]
        json: bool,

        /// print how much of the project was understood
        #[arg(long)]
        stats: bool,

        /// list the calls it couldn't place, which it says nothing about
        #[arg(long)]
        unplaced: bool,

        /// group the findings by the root they get out of, where a handler would catch them
        #[arg(long)]
        by_root: bool,
    },

    /// list what can leave each function, caught further up or not
    Raises {
        #[command(flatten)]
        project: Project,
    },

    /// serve editors over stdio
    Lsp,
}

#[derive(Args)]
struct Project {
    /// files or directories to report on. the whole project they're in is read either way
    #[arg(default_value = ".")]
    paths: Vec<PathBuf>,

    /// how much to report, over the configuration: conditions, and maybes, and bugs, and
    /// whatever can't be shown not to raise
    #[arg(long, value_enum)]
    level: Option<LevelArg>,

    /// which functions nothing may escape, over the configuration
    #[arg(long, value_enum)]
    roots: Option<RootsArg>,

    /// don't read installed packages' source
    #[arg(long)]
    no_external: bool,
}

#[derive(Clone, Copy, ValueEnum)]
enum LevelArg {
    Normal,
    Strict,
    Pedantic,
    Demonic,
}

#[derive(Clone, Copy, ValueEnum)]
enum RootsArg {
    Uncalled,
    Public,
}

/// read and analyse the project the paths are in. also gives a test for being under the paths
fn open(project: &Project) -> Result<(World, Analysis, impl Fn(&Path) -> bool), String> {
    let mut paths = Vec::new();
    for path in &project.paths {
        paths.push(
            path.canonicalize()
                .map_err(|error| format!("{}: {error}", path.display()))?,
        );
    }

    let root = find_root(&paths[0]);
    let mut config = Config::load(&root)?;

    // a level on the command line is for everywhere, whatever the overrides say
    if let Some(level) = project.level {
        config.overrides.clear();
        config.level = match level {
            LevelArg::Normal => Level::Normal,
            LevelArg::Strict => Level::Strict,
            LevelArg::Pedantic => Level::Pedantic,
            LevelArg::Demonic => Level::Demonic,
        };
    }
    if let Some(roots) = project.roots {
        config.roots = match roots {
            RootsArg::Uncalled => Roots::Uncalled,
            RootsArg::Public => Roots::Public,
        };
    }
    config.external &= !project.no_external;

    let mut world = World::open(&root, config, &HashMap::new(), Cache::new())?;
    let analysis = analyse(&mut world);

    Ok((world, analysis, move |path: &Path| {
        paths.iter().any(|wanted| path.starts_with(wanted))
    }))
}

fn run(cli: Cli) -> Result<ExitCode, String> {
    match cli.command {
        Command::Check {
            project,
            json,
            stats,
            unplaced,
            by_root,
        } => {
            let (world, mut analysis, wanted) = open(&project)?;

            analysis.findings.retain(|finding| {
                wanted(&world.modules[finding.origin.function.module as usize].path)
            });
            analysis
                .complaints
                .retain(|complaint| wanted(&world.modules[complaint.module as usize].path));
            analysis
                .unplaced
                .retain(|call| wanted(&world.modules[call.module as usize].path));

            print!(
                "{}",
                if json {
                    report::json(&world, &analysis, unplaced)
                } else if by_root {
                    report::by_root(&world, &analysis, stats, unplaced)
                } else {
                    report::text(&world, &analysis, stats, unplaced)
                }
            );

            let clean = analysis.findings.is_empty()
                && analysis.complaints.is_empty()
                && world.unlearnt.is_empty();
            Ok(if clean {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(1)
            })
        }

        Command::Raises { project } => {
            let (world, analysis, wanted) = open(&project)?;
            print!("{}", report::raises(&world, &analysis, &wanted));

            Ok(ExitCode::SUCCESS)
        }

        Command::Lsp => lsp::serve().map(|()| ExitCode::SUCCESS),
    }
}

fn main() -> ExitCode {
    run(Cli::parse()).unwrap_or_else(|error| {
        eprintln!("raiseattention: {error}");
        ExitCode::from(2)
    })
}
