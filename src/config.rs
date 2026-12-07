use anyhow::{Context, Result};
use colored::{Color, Colorize};
use directories::{BaseDirs, ProjectDirs};
use serde::{Deserialize, Serialize};
use std::{
    fmt,
    path::{Path, PathBuf},
};

use crate::course::Course;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    #[serde(default)]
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

    /// Like [`Config::load`], but an empty config if the file does not exist yet.
    pub fn load_or_default(file_path: &Path) -> Result<Config> {
        if file_path.exists() {
            return Self::load(file_path);
        }

        Ok(Config {
            courses: Vec::new(),
            file: file_path.to_path_buf(),
        })
    }

    pub fn save(&self) -> Result<()> {
        let text = toml::to_string_pretty(&self).context("Failed to serialize config")?;
        std::fs::write(&self.file, text)
            .with_context(|| format!("Failed to write config file {}", self.file.display()))?;

        Ok(())
    }

    pub fn courses(&self) -> Result<Vec<Course>> {
        self.courses
            .iter()
            .map(|course| course.clone().into_course())
            .collect()
    }

    pub fn add_course(&mut self, course: CourseConfig) -> Result<()> {
        if self.courses.iter().any(|c| c.id == course.id) {
            anyhow::bail!(
                "Course with ID {} already exists.",
                course.id.to_string().color(Color::Blue)
            );
        }

        course.clone().into_course()?;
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
        writeln!(f, "Courses:")?;

        for course in &self.courses {
            writeln!(
                f,
                "  - {} ({}) -> {}",
                course.name,
                course.id,
                course.path.display()
            )?;
        }

        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CourseConfig {
    /// Only used for display
    pub name: String,
    pub id: u32,
    /// Directory the course is downloaded into; absolute or starting with `~/`
    pub path: PathBuf,
}

impl CourseConfig {
    pub fn into_course(self) -> Result<Course> {
        let path = expand_path(&self.path)
            .with_context(|| format!("Invalid path for course {} ({})", self.name, self.id))?;

        Ok(Course::new(self.name, self.id, path))
    }
}

/// Expands a leading `~` and rejects relative paths, so a config file means
/// the same thing regardless of the directory the program is run from.
fn expand_path(path: &Path) -> Result<PathBuf> {
    if let Ok(rest) = path.strip_prefix("~") {
        let home = BaseDirs::new().context("Could not determine home directory")?;
        return Ok(home.home_dir().join(rest));
    }

    if !path.is_absolute() {
        anyhow::bail!(
            "{} is not an absolute path (or one starting with ~/)",
            path.display()
        );
    }

    Ok(path.to_path_buf())
}

/// Turns a path given on the command line into an absolute one.
pub fn absolute_path(path: &Path) -> Result<PathBuf> {
    if path.starts_with("~") {
        return expand_path(path);
    }

    std::path::absolute(path).with_context(|| format!("Invalid path {}", path.display()))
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
