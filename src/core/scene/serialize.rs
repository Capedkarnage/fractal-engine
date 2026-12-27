use serde::{Deserialize, Serialize};
use std::path::Path;

use super::Component;

#[derive(Serialize, Deserialize)]
pub struct SceneData {
    pub children: Vec<ObjectData>,
}

#[derive(Serialize, Deserialize)]
pub struct ObjectData {
    pub name: String,
    pub children: Vec<ObjectData>,
    pub components: Vec<Box<dyn Component>>,
    #[serde(default)]
    pub prefab_path: Option<String>,
}

impl SceneData {
    pub fn from_ron(text: &str) -> Result<Self, ron::error::SpannedError> {
        ron::de::from_str(text)
    }

    pub fn save_ron(&self, path: impl AsRef<Path>) -> Result<(), anyhow::Error> {
        let text = ron::ser::to_string_pretty(self, ron::ser::PrettyConfig::new())?;
        std::fs::write(path, text)?;
        Ok(())
    }

    pub fn load_ron(path: impl AsRef<Path>) -> Result<Self, anyhow::Error> {
        let text = std::fs::read_to_string(path)?;
        Ok(Self::from_ron(&text)?)
    }
}
