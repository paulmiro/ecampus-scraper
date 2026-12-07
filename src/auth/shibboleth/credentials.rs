use anyhow::{Context, Result};
use inquire::{Password, PasswordDisplayMode, Text};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Credentials {
    pub username: String,
    pub password: String,
}

impl Credentials {
    fn ask(path: &Path) -> Result<Credentials> {
        let username = Text::new("Uni-ID:")
            .prompt()
            .context("Failed to read Uni-ID")?;
        let password = Password::new("Password:")
            .with_display_mode(PasswordDisplayMode::Hidden)
            .without_confirmation()
            .prompt()
            .context("Failed to read password")?;

        let credentials = Credentials {
            username: username.trim().to_string(),
            password,
        };

        let toml = toml::to_string(&credentials).context("Failed to serialize credentials")?;
        std::fs::write(path, toml)
            .with_context(|| format!("Failed to write credentials file {}", path.display()))?;

        Ok(credentials)
    }

    /// Reads the credentials file, asking for credentials if it is missing or invalid.
    pub fn load(path: &Path) -> Result<Credentials> {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                println!("Credentials file not found: {}", path.display());
                return Self::ask(path);
            }
            Err(e) => {
                return Err(e).with_context(|| {
                    format!("Failed to read credentials file {}", path.display())
                })
            }
        };

        match toml::from_str(&text) {
            Ok(credentials) => Ok(credentials),
            Err(e) => {
                println!("Invalid credentials file {}: {}", path.display(), e);
                Self::ask(path)
            }
        }
    }
}
