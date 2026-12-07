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
