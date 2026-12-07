use anyhow::{Context, Result};
use colored::{Color, Colorize};
use directories::ProjectDirs;
use serde::{Deserialize, Serialize};
use std::{
    fmt,
    path::{Path, PathBuf},
};

use crate::course::Course;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    pub path: PathBuf,
    pub courses: Vec<CourseConfig>,

    #[serde(skip)]
    file: PathBuf,
}

impl Config {
    pub fn load(file_path: &Path) -> Result<Config> {
        let text = std::fs::read_to_string(file_path)
            .with_context(|| format!("Could not open config file {}", file_path.display()))?;
        let mut config: Config = toml::from_str(&text)
            .with_context(|| format!("Failed to parse config file {}", file_path.display()))?;
        config.file = file_path.to_path_buf();

        Ok(config)
    }

    pub fn save(&self) -> Result<()> {
        let text = toml::to_string_pretty(&self).context("Failed to serialize config")?;
        std::fs::write(&self.file, text)
            .with_context(|| format!("Failed to write config file {}", self.file.display()))?;

        Ok(())
    }

    pub fn add_course(&mut self, course: CourseConfig) -> Result<()> {
        if self.courses.iter().any(|c| c.id == course.id) {
            println!(
                "Course with ID {} already exists.",
                course.id.to_string().color(Color::Blue)
            );
            return Ok(());
        }

        self.courses.push(course);
        Ok(())
    }

    pub fn remove_course(&mut self, course_id: &u32) -> Result<()> {
        if let Some(pos) = self.courses.iter().position(|c| &c.id == course_id) {
            self.courses.remove(pos);
            Ok(())
        } else {
            anyhow::bail!("Course with ID {} not found.", course_id);
        }
    }

    pub fn get_course(&mut self, course_id: &u32) -> Result<&mut CourseConfig> {
        if let Some(course) = self.courses.iter_mut().find(|c| &c.id == course_id) {
            Ok(course)
        } else {
            anyhow::bail!("Course with ID {} not found.", course_id);
        }
    }
}

impl fmt::Display for Config {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "Path: {}", self.path.display())?;
        writeln!(f, "Courses:")?;

        for course in &self.courses {
            writeln!(f, "  - {} ({})", course.name, course.id)?;
        }

        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CourseConfig {
    pub name: String,
    pub id: u32,
}

impl CourseConfig {
    pub fn into_course(self) -> Course {
        Course::new(self.name, self.id)
    }
}

pub fn get_config_dir() -> Result<PathBuf> {
    let qualifier = "";
    let organization = "";
    let application = "ecampus-scraper";

    // Get the config directory
    let proj_dirs = ProjectDirs::from(qualifier, organization, application)
        .context("Could not determine config directory")?;

    let mut config_dir = proj_dirs.config_dir().to_path_buf();
    // if on Windows remove /config
    if config_dir
        .file_name()
        .context("Could not get config directory file name")?
        == "config"
    {
        config_dir = config_dir
            .parent()
            .context("Could not get parent of config directory")?
            .to_path_buf()
    }

    Ok(config_dir)
}
