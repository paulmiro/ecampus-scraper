extern crate core;

use crate::auth::shibboleth::provider::ShibbolethAuthProvider;
use crate::cli::ilias_cli::Cli;
use clap::Parser;
use ilias::Ilias;

mod auth;
mod cli;
mod config;
mod course;
pub(crate) mod ilias;
mod scraper;
mod tree;
mod utils;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    let mut ilias = Ilias::<ShibbolethAuthProvider>::new(cli.config.clone())?;

    ilias.handle_cli(cli).await?;

    Ok(())
}
