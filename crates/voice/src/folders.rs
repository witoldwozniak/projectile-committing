//! Where the files of this program are.

use std::path::PathBuf;

const NAME: &str = "projectile-committing";

/// `~/.local/share`, or what the system has instead.
pub fn data() -> Result<PathBuf, String> {
    folder("XDG_DATA_HOME", ".local/share")
}

/// The models. They are big and can be downloaded again.
pub fn models() -> Result<PathBuf, String> {
    match std::env::var_os("PROJECTILE_VOICES") {
        Some(folder) => Ok(folder.into()),
        None => Ok(data()?.join(NAME).join("voices")),
    }
}

/// What the user chose.
pub fn choices() -> Result<PathBuf, String> {
    Ok(folder("XDG_CONFIG_HOME", ".config")?.join(NAME).join("voice.json"))
}

fn folder(variable: &str, usual: &str) -> Result<PathBuf, String> {
    if let Some(folder) = std::env::var_os(variable).filter(|folder| !folder.is_empty()) {
        return Ok(folder.into());
    }
    let home = std::env::var_os("HOME").ok_or("The variable HOME isn't set, so there is no place for the voices")?;
    Ok(PathBuf::from(home).join(usual))
}
