use anyhow::{Context, Result};
use colored::{Color, Colorize};
use reqwest::Client;
use reqwest::redirect::Policy;
use std::fs::create_dir_all;
use std::path::{Path, PathBuf};

use crate::auth::provider::{AuthProvider, AuthProviderFactory};
use crate::cli::select::{Choice, select};
use crate::config::{Config, CourseConfig, absolute_path, display_path, get_config_dir};
use crate::course::{Course, SyncOptions};
use crate::discover::fetch_memberships;
use crate::scraper::crawler::scrape_courses;
use crate::scraper::scrape_object::ScrapeObject;
use crate::scraper::scrape_options::ScrapeOptions;
use crate::tree::local_tree_node::LocalTreeNode;
use crate::tree::tree_connector::{TreeConnectorNode, connect_trees};
use crate::utils::sanitize::sanitize_name;

/// Root of the eCampus ILIAS installation; relative links are resolved against it.
pub fn base_url() -> Result<reqwest::Url> {
    reqwest::Url::parse("https://ecampus.uni-bonn.de/").context("Invalid eCampus base url")
}

/// For after changing the config in a way that the next sync acts on.
pub fn print_sync_hint() {
    println!("Run `ecampus-scraper sync` next to download the courses.");
}

#[derive(Clone, Debug)]
pub struct Ecampus<AuthProviderType: AuthProvider + AuthProviderFactory> {
    client: Option<Client>,
    auth_provider: AuthProviderType,

    pub config_file: PathBuf,
}

impl<AuthProviderType: AuthProvider + AuthProviderFactory> Ecampus<AuthProviderType> {
    /// Credentials and session are stored next to the config file, which does not need to exist.
    pub fn new(config_file: Option<PathBuf>) -> Result<Ecampus<AuthProviderType>> {
        let config_file = match config_file {
            Some(file) => absolute_path(&file)?,
            None => get_config_dir()
                .context("Could not get config directory")?
                .join("config.toml"),
        };
        let config_dir = config_file
            .parent()
            .context("Config file path has no parent directory")?
            .to_path_buf();

        create_dir_all(&config_dir).context("Could not create config directory")?;

        let auth_provider =
            AuthProviderType::new(config_dir.clone(), config_dir.join("session.toml"));

        Ok(Ecampus {
            client: None,
            auth_provider,
            config_file,
        })
    }

    async fn get_client(&mut self) -> Result<Client> {
        if let Some(client) = &self.client {
            return Ok(client.clone());
        }

        let client = self.auth_provider.authenticate(Policy::default()).await?;
        self.client = Some(client.clone());

        Ok(client)
    }

    pub fn get_config(&self) -> Result<Config> {
        Config::load(&self.config_file).with_context(|| {
            format!(
                "Failed to load configuration. Add a course with `config course add` \
                 or `download --save` to create {}",
                self.config_file.display()
            )
        })
    }

    pub fn get_config_or_default(&self) -> Result<Config> {
        Config::load_or_default(&self.config_file).context("Failed to load configuration")
    }

    pub fn get_auth_provider(&self) -> &AuthProviderType {
        &self.auth_provider
    }

    /// The configured courses, or only the one with `course_id` if given.
    fn configured_courses(&self, course: Option<&str>) -> Result<Vec<Course>> {
        let config = self.get_config()?;

        match course {
            None => config.courses(),
            Some(course) => {
                let index = config.find_course(course)?;
                let course = config
                    .courses
                    .get(index)
                    .context("Course index out of bounds")?;
                Ok(vec![course.clone().into_course()?])
            }
        }
    }

    async fn sync_courses(
        &mut self,
        courses: &[Course],
        options: &ScrapeOptions,
        sync_options: &SyncOptions,
    ) -> Result<()> {
        let client = self.get_client().await?;

        let scraped = scrape_courses(&client, courses.iter().collect(), options).await;
        let mut not_updated = Vec::new();
        for (course, root) in scraped {
            not_updated.extend(
                course
                    .sync(&client, root, &course.scrape_options(options), sync_options)
                    .await?,
            );
        }

        if !not_updated.is_empty() {
            println!(
                "\n{}",
                "Warning: these files have a newer version on eCampus, but were not updated \
                 because they may have been changed locally:"
                    .color(Color::Yellow)
            );
            for file in &not_updated {
                println!("  {}", file.display());
            }
            println!(
                "Delete a file and sync again to get its new version, \
                 or use --force to overwrite all of them."
            );
        }

        Ok(())
    }

    pub async fn sync(
        &mut self,
        course: Option<&str>,
        options: &ScrapeOptions,
        sync_options: &SyncOptions,
    ) -> Result<()> {
        let courses = self.configured_courses(course)?;
        self.sync_courses(&courses, options, sync_options).await
    }

    /// Downloads a single course into `path`, optionally adding it to the config.
    pub async fn download(
        &mut self,
        id: u32,
        path: &Path,
        name: Option<String>,
        save: bool,
        options: &ScrapeOptions,
        sync_options: &SyncOptions,
    ) -> Result<()> {
        let path = absolute_path(path)?;
        let mut course = Course::new(id.to_string(), id, path, options.videos);

        let name = match name {
            Some(name) => Some(name),
            None => {
                let client = self.get_client().await?;
                match course.fetch_title(&client).await {
                    Ok(title) => Some(title),
                    Err(e) => {
                        eprintln!("Could not get the course name, using its ID: {:?}", e);
                        None
                    }
                }
            }
        };
        if let Some(name) = &name {
            course.name = name.clone();
        }

        // check the config before downloading, so a failing save does not come as a surprise
        let config = if save {
            let mut config = self.get_config_or_default()?;
            config.add_course(CourseConfig {
                name,
                id,
                path: course.path.clone(),
                videos: course.videos,
            })?;
            Some(config)
        } else {
            None
        };

        self.sync_courses(std::slice::from_ref(&course), options, sync_options)
            .await?;

        if let Some(config) = config {
            config.save()?;
            println!(
                "Added course {} to {}",
                course.id,
                self.config_file.display()
            );
        }

        Ok(())
    }

    pub fn local_tree(&self, course: Option<&str>) -> Result<TreeConnectorNode<LocalTreeNode>> {
        Ok(connect_trees(
            self.configured_courses(course)?
                .iter()
                .map(|course| course.tree_local())
                .collect(),
            String::from("local"),
        ))
    }

    pub async fn remote_tree(
        &mut self,
        course: Option<&str>,
        options: &ScrapeOptions,
    ) -> Result<TreeConnectorNode<ScrapeObject>> {
        let courses = self.configured_courses(course)?;
        let client = self.get_client().await?;

        Ok(connect_trees(
            scrape_courses(&client, courses.iter().collect(), options)
                .await
                .into_iter()
                .map(|(_, root)| root)
                .collect::<Vec<ScrapeObject>>(),
            String::from("ecampus"),
        ))
    }

    /// Lets the user pick some of the courses they are a member of and adds them to the
    /// config, each downloading into a directory named after it in `path`.
    pub async fn discover(&mut self, path: &Path) -> Result<()> {
        let path = absolute_path(path)?;
        let mut config = self.get_config_or_default()?;
        let client = self.get_client().await?;

        let memberships = fetch_memberships(&client).await?;
        if memberships
            .iter()
            .all(|membership| config.courses.iter().any(|c| c.id == membership.id))
        {
            println!(
                "All {} courses you are a member of are configured already.",
                memberships.len()
            );
            return Ok(());
        }

        let choices = memberships
            .iter()
            .map(|membership| {
                let mut detail = membership.id.to_string();
                if membership.is_group {
                    detail.push_str(" · group");
                }
                let present = config.courses.iter().find(|c| c.id == membership.id);
                if let Some(course) = present {
                    detail.push_str(&format!(
                        " (already present at {})",
                        display_path(&course.path)
                    ));
                }
                Choice {
                    key: membership.id,
                    name: membership.name.clone(),
                    detail,
                    selected: false,
                    present: present.is_some(),
                }
            })
            .collect();
        let header = format!("Courses are downloaded to {}/<name>", display_path(&path));

        let taken: Vec<String> = config
            .courses
            .iter()
            .filter_map(|course| course.name.as_ref().map(|name| name.to_lowercase()))
            .collect();
        let validate = |selected: &[&Choice]| {
            let mut names = taken.clone();
            let mut directories = Vec::new();
            for choice in selected {
                let name = choice.name.to_lowercase();
                if names.contains(&name) {
                    return Err(format!(
                        "There is already a course named {:?}, press r to rename one",
                        choice.name
                    ));
                }
                let directory = sanitize_name(choice.name.clone());
                if directories.contains(&directory) {
                    return Err(format!(
                        "Several courses would be downloaded to {:?}, press r to rename one",
                        directory
                    ));
                }
                names.push(name);
                directories.push(directory);
            }
            Ok(())
        };

        let Some(selected) = select(&header, choices, validate)? else {
            println!("Cancelled, no courses were added.");
            return Ok(());
        };
        if selected.is_empty() {
            println!("No courses were selected.");
            return Ok(());
        }

        let mut added = Vec::new();
        for choice in &selected {
            config.add_course(CourseConfig {
                name: Some(choice.name.clone()),
                id: choice.key,
                path: path.join(sanitize_name(choice.name.clone())),
                videos: false,
            })?;
            added.push(choice.name.clone());
        }
        config.save()?;

        for name in &added {
            println!("Added course: {}", name.color(Color::Green));
        }
        print_sync_hint();
        Ok(())
    }
}
