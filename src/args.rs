use clap::{Args, Parser, Subcommand};
use std::path::PathBuf;

#[derive(Debug, Parser)]
#[command(
    author,
    version,
    about = "Train, watch, race against and distil neural-network car drivers",
    propagate_version = true,
    arg_required_else_help = true
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Commands,
}

#[derive(Debug, Subcommand)]
pub enum Commands {
    /// Train a new model, or continue training an existing one
    Train(TrainArgs),
    /// Watch an existing model drive on its own
    Run(RunArgs),
    /// Race alone or against an existing model yourself
    Play(PlayArgs),
    /// Distil an existing model into a smaller one (runs a Python script)
    Distil(DistilArgs),
}

#[derive(Debug, Args)]
pub struct TrainArgs {
    /// Where to save the log of the training process
    #[arg(short, long, value_name = "PATH", default_value = "models/latest.log")]
    pub output: PathBuf,

    /// Start training from an existing log file
    #[arg(long, value_name = "PATH")]
    pub resume: Option<PathBuf>,

    /// Number of generations to train for
    #[arg(short, long, default_value_t = 100, value_parser = clap::value_parser!(u32).range(1..))]
    pub generations: u32,

    /*
    /// Seed for reproducible training runs
    #[arg(long)]
    pub seed: Option<u64>,
    */
    /// Train without opening a window
    #[arg(long)]
    pub nodisplay: bool,
}

#[derive(Debug, Args)]
pub struct RunArgs {
    /// Path to a model file (multiple models can be provided)
    #[arg(short, long, value_name = "PATH")]
    pub model: Vec<PathBuf>,
    /*
    /// Simulation speed multiplier
    #[arg(long, default_value_t = 1.0)]
    pub speed: f32,
    */
}

#[derive(Debug, Args)]
pub struct PlayArgs {
    /// Path to a model file (race alone if not provided, multiple models can be provided)
    #[arg(short, long, value_name = "PATH")]
    pub model: Option<Vec<PathBuf>>,
}

#[derive(Debug, Args)]
pub struct DistilArgs {
    /// Model to distil (the "teacher")
    #[arg(short, long, value_name = "PATH")]
    pub model: PathBuf,

    /// Where to save the distilled model
    #[arg(
        short,
        long,
        value_name = "PATH",
        default_value = "models/distilled.model"
    )]
    pub output: PathBuf,
}
