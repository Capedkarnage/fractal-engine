// SPDX-License-Identifier: MPL-2.0
use std::{
    io::Write,
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
};

use anyhow::{Context, Result};

#[doc(hidden)]
pub fn write_atomic(path: &Path, contents: &[u8]) -> Result<()> {
    static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

    let name = path.file_name().context("File path has no file name")?;
    let mut temp_name = name.to_os_string();
    temp_name.push(format!(
        ".{}.{}.tmp",
        std::process::id(),
        NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
    ));
    let temp_path = path.with_file_name(temp_name);
    let mut created = false;
    let result = (|| -> Result<()> {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp_path)?;
        created = true;
        file.write_all(contents)?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&temp_path, path)?;
        Ok(())
    })();
    if result.is_err()
        && created
        && let Err(error) = std::fs::remove_file(&temp_path)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        log::warn!(
            "Could not remove temporary file '{}': {error}",
            temp_path.display()
        );
    }
    result.with_context(|| format!("Cannot write '{}'", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atomic_write_replaces_files_and_cleans_up_after_failure() {
        let directory = std::env::temp_dir().join(format!(
            "fractal-atomic-write-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&directory).unwrap();
        let file = directory.join("scene.fscn");
        let blocked = directory.join("existing-directory");
        std::fs::create_dir(&blocked).unwrap();
        write_atomic(&file, b"old scene").unwrap();
        write_atomic(&file, b"new scene").unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"new scene");
        assert!(write_atomic(&blocked, b"not a directory").is_err());
        assert!(blocked.is_dir());
        assert_eq!(std::fs::read_dir(&directory).unwrap().count(), 2);
        std::fs::remove_file(file).unwrap();
        std::fs::remove_dir(blocked).unwrap();
        std::fs::remove_dir(directory).unwrap();
    }
}
