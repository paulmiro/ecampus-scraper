use anyhow::{Context, Result};
use colored::{Color, Colorize};
use directories::{BaseDirs, ProjectDirs};
use serde::{Deserialize, Serialize};
use std::{
    fmt,
    path::{Path, PathBuf},
};

use crate::course::{Course, parse_course_id};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    #[serde(default)]
    pub courses: Vec<CourseConfig>,

    #[serde(skip)]
    file: PathBuf,
}

impl Config {
    pub fn load(file_path: &Path) -> Result<Config> {
        let mut text = std::fs::read_to_string(file_path)
            .with_context(|| format!("Could not open config file {}", file_path.display()))?;

        if let Some(normalized) = replace_course_urls(&text)
            .with_context(|| format!("Invalid config file {}", file_path.display()))?
        {
            // a read-only config (e.g. from home-manager) still works with the parsed IDs
            let _ = std::fs::write(file_path, &normalized);
            text = normalized;
        }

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

    /// Removes the configured course with this name, ID or URL and returns it.
    pub fn remove_course(&mut self, course: &str) -> Result<CourseConfig> {
        let index = self.find_course(course)?;
        Ok(self.courses.remove(index))
    }

    /// The configured course with this name, ID or URL.
    pub fn get_course(&mut self, course: &str) -> Result<&mut CourseConfig> {
        let index = self.find_course(course)?;
        self.courses
            .get_mut(index)
            .context("Course index out of bounds")
    }

    /// Names are matched case-insensitively, and take precedence over IDs.
    pub(crate) fn find_course(&self, course: &str) -> Result<usize> {
        let query = course.trim().to_lowercase();
        let mut by_name = self
            .courses
            .iter()
            .enumerate()
            .filter(|(_, c)| {
                c.name
                    .as_ref()
                    .is_some_and(|name| name.to_lowercase() == query)
            })
            .map(|(index, _)| index);

        if let Some(index) = by_name.next() {
            if by_name.next().is_some() {
                anyhow::bail!(
                    "Several courses are named {:?}, use the ID instead.",
                    course
                );
            }
            return Ok(index);
        }

        parse_course_id(course)
            .ok()
            .and_then(|id| self.courses.iter().position(|c| c.id == id))
            .with_context(|| format!("No configured course has the name or ID {:?}.", course))
    }
}

impl fmt::Display for Config {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "Courses:")?;

        for course in &self.courses {
            writeln!(
                f,
                "  - {} ({}) -> {}",
                course.display_name(),
                course.id,
                course.path.display()
            )?;
        }

        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CourseConfig {
    /// Shown in output, and usable instead of the ID in commands
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub id: u32,
    /// Directory the course is downloaded into; absolute or starting with `~/`
    pub path: PathBuf,
    /// Download videos, unless `--no-videos` is given; on if missing
    #[serde(default = "videos_default", skip_serializing_if = "is_videos_default")]
    pub videos: bool,
}

fn videos_default() -> bool {
    true
}

fn is_videos_default(videos: &bool) -> bool {
    *videos
}

impl CourseConfig {
    /// The name of the course, or its ID if it has none.
    pub fn display_name(&self) -> String {
        self.name.clone().unwrap_or_else(|| self.id.to_string())
    }

    pub fn into_course(self) -> Result<Course> {
        let path = expand_path(&self.path).with_context(|| {
            format!(
                "Invalid path for course {} ({})",
                self.display_name(),
                self.id
            )
        })?;

        Ok(Course::new(self.display_name(), self.id, path, self.videos))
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

/// `path` with the home directory shortened to `~`.
pub fn display_path(path: &Path) -> String {
    let home = BaseDirs::new().map(|dirs| dirs.home_dir().to_path_buf());
    match home.and_then(|home| path.strip_prefix(&home).ok().map(Path::to_path_buf)) {
        Some(relative) if relative.as_os_str().is_empty() => "~".to_string(),
        Some(relative) => format!("~/{}", relative.display()),
        None => path.display().to_string(),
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

/// Replaces course URLs given as `id` with the IDs they contain, keeping the
/// rest of the file as it is. `None` if there was nothing to replace.
fn replace_course_urls(text: &str) -> Result<Option<String>> {
    let mut document: toml_edit::DocumentMut = text.parse()?;
    let mut changed = false;

    let mut replace = |id: &mut toml_edit::Value| -> Result<()> {
        if let Some(url) = id.as_str() {
            let decor = id.decor().clone();
            *id = toml_edit::Value::from(i64::from(parse_course_id(url)?));
            *id.decor_mut() = decor;
            changed = true;
        }
        Ok(())
    };

    match document.get_mut("courses") {
        Some(toml_edit::Item::ArrayOfTables(courses)) => {
            for course in courses.iter_mut() {
                if let Some(id) = course.get_mut("id").and_then(|id| id.as_value_mut()) {
                    replace(id)?;
                }
            }
        }
        Some(toml_edit::Item::Value(toml_edit::Value::Array(courses))) => {
            for course in courses.iter_mut() {
                if let Some(id) = course.as_inline_table_mut().and_then(|c| c.get_mut("id")) {
                    replace(id)?;
                }
            }
        }
        _ => {}
    }

    Ok(changed.then(|| document.to_string()))
}

#[cfg(test)]
mod tests {
    use super::{Config, CourseConfig, replace_course_urls};
    use std::path::PathBuf;

    fn config(courses: &[(&str, u32)]) -> Config {
        Config {
            courses: courses
                .iter()
                .map(|(name, id)| CourseConfig {
                    name: Some(name.to_string()),
                    id: *id,
                    path: PathBuf::from("/courses"),
                    videos: true,
                })
                .collect(),
            file: PathBuf::new(),
        }
    }

    #[test]
    fn names_are_optional() {
        let config: Config = toml::from_str("[[courses]]\nid = 7\npath = \"/a\"\n").unwrap();
        let course = config.courses.first().unwrap();

        assert_eq!(course.name, None);
        assert_eq!(course.display_name(), "7");
        assert_eq!(
            toml::to_string(&config).unwrap(),
            "[[courses]]\nid = 7\npath = \"/a\"\n"
        );
    }

    #[test]
    fn videos_are_on_unless_turned_off() {
        let text = "[[courses]]\nid = 7\npath = \"/a\"\n\n\
                    [[courses]]\nid = 8\npath = \"/b\"\nvideos = false\n\n\
                    [[courses]]\nid = 9\npath = \"/c\"\nvideos = true\n";
        let config: Config = toml::from_str(text).unwrap();

        assert_eq!(
            config.courses.iter().map(|c| c.videos).collect::<Vec<_>>(),
            vec![true, false, true]
        );
        assert_eq!(
            toml::to_string(&config).unwrap(),
            text.replace("\nvideos = true\n", "\n")
        );
    }

    #[test]
    fn finds_courses_by_name_or_id() {
        let mut config = config(&[("DGS III", 1), ("Analysis", 2), ("analysis", 3), ("2", 4)]);

        assert_eq!(config.get_course("dgs iii").unwrap().id, 1);
        assert_eq!(config.get_course("1").unwrap().id, 1);
        assert_eq!(
            config
                .get_course("https://ecampus.uni-bonn.de/goto.php/crs/1")
                .unwrap()
                .id,
            1
        );
        assert_eq!(config.get_course("2").unwrap().id, 4);
        assert!(config.get_course("DGS").is_err());
        assert!(config.get_course("Analysis").is_err());
        assert!(config.get_course("5").is_err());
        assert_eq!(config.remove_course("DGS III").unwrap().id, 1);
        assert_eq!(config.courses.len(), 3);
    }

    #[test]
    fn replaces_urls_and_keeps_formatting() {
        let text = r#"# my courses
[[courses]]
name = "Geo"
id = "https://ecampus.uni-bonn.de/ilias.php?baseClass=ilrepositorygui&ref_id=1234567"
path = "~/geo"

[[courses]]
name = "Other"
id = 7
path = "~/other"
"#;
        let expected = text.replace(
            r#""https://ecampus.uni-bonn.de/ilias.php?baseClass=ilrepositorygui&ref_id=1234567""#,
            "1234567",
        );
        assert_eq!(replace_course_urls(text).unwrap(), Some(expected));
    }

    #[test]
    fn leaves_ids_alone() {
        let text = "[[courses]]\nname = \"Geo\"\nid = 1234567\npath = \"~/geo\"\n";
        assert_eq!(replace_course_urls(text).unwrap(), None);
        assert_eq!(
            replace_course_urls("courses = [{ name = \"a\", id = \"ref_id=5\", path = \"/a\" }]")
                .unwrap(),
            Some("courses = [{ name = \"a\", id = 5, path = \"/a\" }]\n".to_string())
        );
    }
}
