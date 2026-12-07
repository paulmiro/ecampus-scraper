extern crate core;

use crate::auth::shibboleth::provider::ShibbolethAuthProvider;
use crate::cli::ecampus_cli::Cli;
use clap::Parser;
use ecampus::Ecampus;

mod auth;
mod cache;
mod cli;
mod config;
mod course;
mod discover;
pub(crate) mod ecampus;
mod scraper;
mod tree;
mod utils;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    let mut ecampus = Ecampus::<ShibbolethAuthProvider>::new(cli.config.clone())?;

    ecampus.run(cli.command).await?;

    Ok(())
}
