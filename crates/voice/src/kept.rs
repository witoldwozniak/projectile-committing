//! What is kept from one time to the next: the choices, what each voice did on this computer, and the voices that the
//! user added.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use voice_wire::{Choices, Measured};

use crate::store::Entry;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    pub choices: Choices,
    pub measured: BTreeMap<String, Measured>,
    pub added: Vec<Entry>,
}

impl Kept {
    /// A file that can't be read is an error and not an empty one, because the next change would overwrite it.
    pub fn read(path: &Path) -> Result<Kept, String> {
        match fs::read_to_string(path) {
            Ok(text) => serde_json::from_str(&text)
                .map_err(|why| format!("The voice settings in {} can't be read: {why}", path.display())),
            Err(why) if why.kind() == std::io::ErrorKind::NotFound => Ok(Kept::default()),
            Err(why) => Err(format!("The voice settings in {} can't be read: {why}", path.display())),
        }
    }

    pub fn write(&self, path: &Path) -> Result<(), String> {
        let failed = |why| format!("The voice settings can't be saved to {}: {why}", path.display());
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder).map_err(failed)?;
        }
        let part = PathBuf::from(format!("{}.part", path.display()));
        let text = serde_json::to_string_pretty(self).expect("settings can be written");
        fs::write(&part, text + "\n").map_err(failed)?;
        fs::rename(&part, path).map_err(failed)
    }
}
