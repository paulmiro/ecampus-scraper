pub(crate) mod date;
pub mod sanitize;

use std::io::Write;
use std::path::Path;

/// Writes a file only the current user can read, for passwords and session cookies.
pub fn write_private_file(path: &Path, contents: &str) -> std::io::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);

    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        options.mode(0o600);
        // mode only applies to newly created files
        if path.exists() {
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
        }
    }

    options.open(path)?.write_all(contents.as_bytes())
}

/// Parses a CSS selector, turning the borrowed parse error into an owned one.
pub fn selector(css: &str) -> anyhow::Result<scraper::Selector> {
    scraper::Selector::parse(css).map_err(|e| anyhow::anyhow!("Invalid selector {:?}: {}", css, e))
}

/// The text between the first `start` and the following `end`.
pub fn between<'a>(text: &'a str, start: &str, end: &str) -> Option<&'a str> {
    let (_, rest) = text.split_once(start)?;
    let (inner, _) = rest.split_once(end)?;
    Some(inner)
}

#[cfg(test)]
mod tests {
    use super::between;

    #[test]
    fn between_finds_end_after_start() {
        assert_eq!(between("b] [a] [b]", "[", "]"), Some("a"));
        assert_eq!(between("[a", "[", "]"), None);
        assert_eq!(between("a]", "[", "]"), None);
    }
}
