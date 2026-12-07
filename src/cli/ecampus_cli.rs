use anyhow::Result;
use clap::{Args, Parser, Subcommand, ValueEnum};
use colored::{Color, Colorize};
use std::path::PathBuf;

use crate::auth::provider::{AuthProvider, AuthProviderFactory};
use crate::config::{CourseConfig, absolute_path};
use crate::course::{SyncOptions, parse_course_id};
use crate::ecampus::Ecampus;
use crate::scraper::scrape_options::ScrapeOptions;
use crate::tree::printable::Printable;

#[derive(Parser)]
#[command(name = "ecampus-scraper")]
#[command(author, version, about)]
pub struct Cli {
    /// Path to config.toml (credentials.toml and session.toml are stored next to it)
    #[arg(long, value_name = "FILE", global = true)]
    pub config: Option<PathBuf>,

    #[command(subcommand)]
    pub command: Commands,
}

#[derive(Copy, Clone, Debug, ValueEnum)]
pub enum TreeSource {
    Ecampus,
    Local,
}

#[derive(Args, Debug)]
pub struct ScrapeArgs {
    /// Enable verbose logging
    #[arg(short, long)]
    verbose: bool,

    /// Include videos
    #[arg(long)]
    videos: bool,
}

#[derive(Args, Debug)]
pub struct SyncArgs {
    /// Overwrite files that have a newer version on eCampus, even if they were changed locally
    #[arg(long)]
    force: bool,

    /// Download everything again, overwriting existing files
    #[arg(long)]
    redownload: bool,
}

impl From<&SyncArgs> for SyncOptions {
    fn from(args: &SyncArgs) -> SyncOptions {
        SyncOptions {
            force: args.force,
            redownload: args.redownload,
        }
    }
}

#[derive(Subcommand, Debug)]
pub enum Commands {
    /// Log in and store the session and credentials in the config directory
    ///
    /// The Uni-ID and password are taken from ECAMPUS_USERNAME and
    /// ECAMPUS_PASSWORD if both are set, and asked for otherwise.
    Login,

    /// Download a course once, without it being configured
    Download {
        /// ID or URL of the course
        #[arg(value_parser = parse_course_id)]
        id: u32,

        /// Directory to download the course's contents into
        path: PathBuf,

        /// Also add the course to the config, so that `sync` includes it
        #[arg(long)]
        save: bool,

        /// Name of the course in the config (defaults to its title on eCampus)
        #[arg(long, requires = "save")]
        name: Option<String>,

        #[command(flatten)]
        scrape: ScrapeArgs,

        #[command(flatten)]
        sync: SyncArgs,
    },

    /// Print the tree of the configured courses
    Tree {
        /// Source to scrape from
        #[arg(value_enum)]
        source: TreeSource,

        /// Only show the configured course with this ID or URL
        #[arg(long, value_parser = parse_course_id)]
        course: Option<u32>,

        #[command(flatten)]
        scrape: ScrapeArgs,
    },

    /// Download new and changed files of the configured courses
    Sync {
        /// Only sync the configured course with this ID or URL
        #[arg(long, value_parser = parse_course_id)]
        course: Option<u32>,

        #[command(flatten)]
        scrape: ScrapeArgs,

        #[command(flatten)]
        sync: SyncArgs,
    },

    /// Show or edit configuration
    Config {
        #[command(subcommand)]
        command: ConfigCommands,
    },
}

#[derive(Subcommand, Debug)]
pub enum ConfigCommands {
    /// Show configuration
    Show,

    /// Manage configured courses
    Course {
        #[command(subcommand)]
        command: ConfigCoursesCommands,
    },

    /// Show path to configuration file
    Path,
}

#[derive(Subcommand, Debug)]
pub enum ConfigCoursesCommands {
    /// List all courses
    Ls,

    /// Add a course
    Add {
        /// Course name, only used for display
        name: String,

        /// Course ID or URL
        #[arg(value_parser = parse_course_id)]
        id: u32,

        /// Directory to download the course's contents into
        path: PathBuf,
    },

    /// Remove a course
    Remove {
        /// Course ID or URL
        #[arg(value_parser = parse_course_id)]
        id: u32,
    },

    /// Rename a course
    Rename {
        /// Course ID or URL
        #[arg(value_parser = parse_course_id)]
        id: u32,

        /// New name
        name: String,
    },

    /// Change the ID of a course
    UpdateId {
        /// Old course ID or URL
        #[arg(value_parser = parse_course_id)]
        old_id: u32,

        /// New course ID or URL
        #[arg(value_parser = parse_course_id)]
        new_id: u32,
    },

    /// Change the download directory of a course
    SetPath {
        /// Course ID or URL
        #[arg(value_parser = parse_course_id)]
        id: u32,

        /// New directory
        path: PathBuf,
    },
}

impl<AuthProviderType: AuthProvider + AuthProviderFactory> Ecampus<AuthProviderType> {
    fn scrape_options(&self, args: &ScrapeArgs) -> ScrapeOptions {
        ScrapeOptions {
            videos: args.videos,
            verbose: args.verbose,
            auth: self.get_auth_provider().arc_clone(),
        }
    }

    pub async fn run(&mut self, command: Commands) -> Result<()> {
        match command {
            Commands::Login => {
                self.get_auth_provider().login().await?;
            }
            Commands::Download {
                id,
                path,
                save,
                name,
                scrape,
                sync,
            } => {
                let options = self.scrape_options(&scrape);
                self.download(id, &path, name, save, &options, &(&sync).into())
                    .await?;
            }
            Commands::Tree {
                source,
                course,
                scrape,
            } => match source {
                TreeSource::Ecampus => {
                    let options = self.scrape_options(&scrape);
                    self.remote_tree(course, &options).await?.print();
                }
                TreeSource::Local => {
                    self.local_tree(course)?.print();
                }
            },
            Commands::Sync {
                course,
                scrape,
                sync,
            } => {
                let options = self.scrape_options(&scrape);
                self.sync(course, &options, &(&sync).into()).await?;
            }
            Commands::Config { command } => self.run_config(command)?,
        }

        Ok(())
    }

    fn run_config(&self, command: ConfigCommands) -> Result<()> {
        match command {
            ConfigCommands::Path => {
                println!("Configuration file path: {}", self.config_file.display());
            }
            ConfigCommands::Show => {
                let config = self.get_config()?;
                println!("Current configuration:\n{}", config);
            }
            ConfigCommands::Course { command } => match command {
                ConfigCoursesCommands::Ls => {
                    println!("Configured courses:");
                    for course in self.get_config()?.courses {
                        println!(
                            "{} - {} - {}",
                            course.name.color(Color::Green),
                            course.id.to_string().color(Color::Blue),
                            course.path.display()
                        );
                    }
                }
                ConfigCoursesCommands::Add { name, id, path } => {
                    let mut config = self.get_config_or_default()?;

                    config.add_course(CourseConfig {
                        name: name.clone(),
                        id,
                        path: absolute_path(&path)?,
                    })?;

                    config.save()?;
                    println!(
                        "Added course: {} ({})",
                        name.color(Color::Green),
                        id.to_string().color(Color::Blue)
                    );
                }
                ConfigCoursesCommands::Remove { id } => {
                    let mut config = self.get_config()?;

                    config.remove_course(&id)?;

                    config.save()?;
                    println!(
                        "Removed course with ID: {}",
                        id.to_string().color(Color::Blue)
                    );
                }
                ConfigCoursesCommands::Rename { id, name } => {
                    let mut config = self.get_config()?;

                    config.get_course(&id)?.name = name.clone();

                    config.save()?;
                    println!(
                        "Renamed course ID {} to {}",
                        id.to_string().color(Color::Blue),
                        name.color(Color::Green)
                    );
                }
                ConfigCoursesCommands::UpdateId { old_id, new_id } => {
                    let mut config = self.get_config()?;

                    config.get_course(&old_id)?.id = new_id;

                    config.save()?;
                    println!(
                        "Updated course ID from {} to {}",
                        old_id.to_string().color(Color::Blue),
                        new_id.to_string().color(Color::Blue)
                    );
                }
                ConfigCoursesCommands::SetPath { id, path } => {
                    let mut config = self.get_config()?;
                    let path = absolute_path(&path)?;

                    config.get_course(&id)?.path = path.clone();

                    config.save()?;
                    println!(
                        "Course ID {} now downloads to {}",
                        id.to_string().color(Color::Blue),
                        path.display()
                    );
                }
            },
        }

        Ok(())
    }
}
