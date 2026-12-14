use anyhow::Result;
use clap::{Args, Parser, Subcommand, ValueEnum};
use colored::{Color, Colorize};
use std::path::PathBuf;

use crate::auth::provider::{AuthProvider, AuthProviderFactory};
use crate::config::{CourseConfig, absolute_path};
use crate::course::{SyncOptions, parse_course_id};
use crate::ecampus::{Ecampus, print_sync_hint};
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
    /// Skip videos, also for courses whose config includes them; with `download --save`, saved to the config
    #[arg(long)]
    no_videos: bool,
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

    /// Find the courses you are a member of, and pick which ones to add to the config
    Discover {
        /// Directory to download the courses into, each into a directory named after it
        path: PathBuf,
    },

    /// Print the tree of the configured courses
    Tree {
        /// Source to scrape from
        #[arg(value_enum)]
        source: TreeSource,

        /// Only show the configured course with this name, ID or URL
        course: Option<String>,

        #[command(flatten)]
        scrape: ScrapeArgs,
    },

    /// Download new and changed files of the configured courses
    Sync {
        /// Only sync the configured course with this name, ID or URL
        course: Option<String>,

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
        /// Course ID or URL
        #[arg(value_parser = parse_course_id)]
        id: u32,

        /// Directory to download the course's contents into
        path: PathBuf,

        /// Course name, shown in output and usable instead of the ID in other commands
        #[arg(long)]
        name: Option<String>,

        /// Never download the course's videos, as if `--no-videos` was given
        #[arg(long)]
        no_videos: bool,
    },

    /// Remove a course
    Remove {
        /// Name, ID or URL of the configured course
        course: String,
    },

    /// Rename a course
    Rename {
        /// Name, ID or URL of the configured course
        course: String,

        /// New name
        name: String,
    },

    /// Change the ID of a course
    UpdateId {
        /// Name, ID or URL of the configured course
        course: String,

        /// New course ID or URL
        #[arg(value_parser = parse_course_id)]
        new_id: u32,
    },

    /// Change the download directory of a course
    SetPath {
        /// Name, ID or URL of the configured course
        course: String,

        /// New directory
        path: PathBuf,
    },
}

impl<AuthProviderType: AuthProvider + AuthProviderFactory> Ecampus<AuthProviderType> {
    fn scrape_options(&self, args: &ScrapeArgs) -> ScrapeOptions {
        ScrapeOptions {
            videos: !args.no_videos,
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
            Commands::Discover { path } => self.discover(&path).await?,
            Commands::Tree {
                source,
                course,
                scrape,
            } => match source {
                TreeSource::Ecampus => {
                    let options = self.scrape_options(&scrape);
                    self.remote_tree(course.as_deref(), &options).await?.print();
                }
                TreeSource::Local => {
                    self.local_tree(course.as_deref())?.print();
                }
            },
            Commands::Sync {
                course,
                scrape,
                sync,
            } => {
                let options = self.scrape_options(&scrape);
                self.sync(course.as_deref(), &options, &(&sync).into())
                    .await?;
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
                            course.display_name().color(Color::Green),
                            course.id.to_string().color(Color::Blue),
                            course.path.display()
                        );
                    }
                }
                ConfigCoursesCommands::Add {
                    id,
                    path,
                    name,
                    no_videos,
                } => {
                    let mut config = self.get_config_or_default()?;
                    let course = CourseConfig {
                        name,
                        id,
                        path: absolute_path(&path)?,
                        videos: !no_videos,
                    };
                    let display_name = course.display_name();

                    config.add_course(course)?;

                    config.save()?;
                    println!(
                        "Added course: {} ({})",
                        display_name.color(Color::Green),
                        id.to_string().color(Color::Blue)
                    );
                    print_sync_hint();
                }
                ConfigCoursesCommands::Remove { course } => {
                    let mut config = self.get_config()?;

                    let course = config.remove_course(&course)?;

                    config.save()?;
                    println!(
                        "Removed course: {} ({})",
                        course.display_name().color(Color::Green),
                        course.id.to_string().color(Color::Blue)
                    );
                }
                ConfigCoursesCommands::Rename { course, name } => {
                    let mut config = self.get_config()?;

                    let course = config.get_course(&course)?;
                    let old_name = course.display_name();
                    course.name = Some(name.clone());

                    config.save()?;
                    println!(
                        "Renamed course {} to {}",
                        old_name.color(Color::Green),
                        name.color(Color::Green)
                    );
                }
                ConfigCoursesCommands::UpdateId { course, new_id } => {
                    let mut config = self.get_config()?;

                    let course = config.get_course(&course)?;
                    let old_id = std::mem::replace(&mut course.id, new_id);
                    let name = course.display_name();

                    config.save()?;
                    println!(
                        "Updated the ID of course {} from {} to {}",
                        name.color(Color::Green),
                        old_id.to_string().color(Color::Blue),
                        new_id.to_string().color(Color::Blue)
                    );
                    print_sync_hint();
                }
                ConfigCoursesCommands::SetPath { course, path } => {
                    let mut config = self.get_config()?;
                    let path = absolute_path(&path)?;

                    let course = config.get_course(&course)?;
                    course.path = path.clone();
                    let name = course.display_name();

                    config.save()?;
                    println!(
                        "Course {} now downloads to {}",
                        name.color(Color::Green),
                        path.display()
                    );
                    print_sync_hint();
                }
            },
        }

        Ok(())
    }
}
