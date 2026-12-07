use anyhow::{Context, Result};
use inquire::{Password, PasswordDisplayMode, Text};
use serde::{Deserialize, Serialize};
use std::path::Path;

use crate::utils::write_private_file;

pub const USERNAME_VAR: &str = "ECAMPUS_USERNAME";
pub const PASSWORD_VAR: &str = "ECAMPUS_PASSWORD";

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Credentials {
    pub username: String,
    pub password: String,
}

impl Credentials {
    fn from_env() -> Option<Credentials> {
        Some(Credentials {
            username: std::env::var(USERNAME_VAR).ok()?,
            password: std::env::var(PASSWORD_VAR).ok()?,
        })
    }

    fn from_file(path: &Path) -> Result<Option<Credentials>> {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => {
                return Err(e).with_context(|| {
                    format!("Failed to read credentials file {}", path.display())
                });
            }
        };

        toml::from_str(&text)
            .map(Some)
            .with_context(|| format!("Invalid credentials file {}", path.display()))
    }

    fn ask() -> Result<Credentials> {
        let username = Text::new("Uni-ID:")
            .prompt()
            .context("Failed to read Uni-ID")?;
        let password = Password::new("Password:")
            .with_display_mode(PasswordDisplayMode::Hidden)
            .without_confirmation()
            .prompt()
            .context("Failed to read password")?;

        Ok(Credentials {
            username: username.trim().to_string(),
            password,
        })
    }

    /// Takes the credentials from the environment, then from the credentials
    /// file if it exists, and otherwise asks for them.
    pub fn load(path: &Path) -> Result<Credentials> {
        if let Some(credentials) = Self::from_env() {
            return Ok(credentials);
        }

        if let Some(credentials) = Self::from_file(path)? {
            return Ok(credentials);
        }

        Self::ask()
    }

    /// Takes the credentials from the environment, or asks for them.
    pub fn from_env_or_ask() -> Result<Credentials> {
        match Self::from_env() {
            Some(credentials) => Ok(credentials),
            None => Self::ask(),
        }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let text = toml::to_string(self).context("Failed to serialize credentials")?;
        write_private_file(path, &text)
            .with_context(|| format!("Failed to write credentials file {}", path.display()))
    }
}
