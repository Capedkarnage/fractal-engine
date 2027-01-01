// SPDX-License-Identifier: GPL-3.0-only
use std::path::{Component, Path, PathBuf};

#[derive(Clone, Debug)]
pub(super) struct DeleteRequest {
    pub paths: Vec<PathBuf>,
    pub permanent: bool,
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn delete_assets(
    root: &Path,
    request: &DeleteRequest,
) -> Result<usize, (usize, String)> {
    let root = root
        .canonicalize()
        .map_err(|error| (0, format!("Cannot access asset root: {error}")))?;
    let mut targets = Vec::new();
    for relative in &request.paths {
        if relative.as_os_str().is_empty()
            || !relative
                .components()
                .all(|component| matches!(component, Component::Normal(_)))
        {
            return Err((0, format!("Invalid asset path '{}'", relative.display())));
        }
        let path = root.join(relative);
        let metadata = std::fs::symlink_metadata(&path).map_err(|error| {
            (
                0,
                format!("Cannot access '{}': {error}", relative.display()),
            )
        })?;
        if metadata.file_type().is_symlink() || !(metadata.is_file() || metadata.is_dir()) {
            return Err((0, format!("Unsupported asset '{}'", relative.display())));
        }
        let resolved = path.canonicalize().map_err(|error| {
            (
                0,
                format!("Cannot resolve '{}': {error}", relative.display()),
            )
        })?;
        if resolved == root || !resolved.starts_with(&root) {
            return Err((
                0,
                format!(
                    "Asset is outside the resource folder: '{}'",
                    relative.display()
                ),
            ));
        }
        targets.push((relative, resolved, metadata.is_dir()));
    }

    for (count, (relative, path, is_directory)) in targets.iter().enumerate() {
        let result = if request.permanent {
            if *is_directory {
                std::fs::remove_dir_all(path)
            } else {
                std::fs::remove_file(path)
            }
            .map_err(|error| error.to_string())
        } else {
            #[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
            {
                trash::delete(path).map_err(|error| error.to_string())
            }
            #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
            {
                Err("The system trash is unavailable on this platform".to_owned())
            }
        };
        if let Err(error) = result {
            return Err((
                count,
                format!("Cannot delete '{}': {error}", relative.display()),
            ));
        }
    }
    Ok(targets.len())
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    #[test]
    fn permanent_deletion_is_confined_to_selected_assets() {
        let root =
            std::env::temp_dir().join(format!("fractal-asset-delete-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(root.join("folder")).unwrap();
        std::fs::write(root.join("folder/asset.txt"), "asset").unwrap();
        std::fs::write(root.join("keep.txt"), "keep").unwrap();
        let invalid = DeleteRequest {
            paths: vec![PathBuf::from("../keep.txt")],
            permanent: true,
        };
        assert!(delete_assets(&root, &invalid).is_err());
        let request = DeleteRequest {
            paths: vec![PathBuf::from("folder")],
            permanent: true,
        };
        assert_eq!(delete_assets(&root, &request).unwrap(), 1);
        assert!(root.join("keep.txt").is_file());
        std::fs::remove_file(root.join("keep.txt")).unwrap();
        std::fs::remove_dir(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn deletion_rejects_symlinks_and_checks_all_targets_before_removal() {
        let base =
            std::env::temp_dir().join(format!("fractal-asset-symlink-{}", uuid::Uuid::new_v4()));
        let root = base.join("res");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir(base.join("outside")).unwrap();
        std::fs::write(root.join("keep.txt"), "keep").unwrap();
        std::fs::write(base.join("outside/asset.txt"), "outside").unwrap();
        std::os::unix::fs::symlink(base.join("outside"), root.join("link")).unwrap();
        for path in ["link", "link/asset.txt", "../outside/asset.txt", "."] {
            let request = DeleteRequest {
                paths: vec![PathBuf::from("keep.txt"), PathBuf::from(path)],
                permanent: true,
            };
            assert!(delete_assets(&root, &request).is_err());
            assert!(root.join("keep.txt").is_file());
            assert!(base.join("outside/asset.txt").is_file());
        }
        std::fs::remove_file(root.join("link")).unwrap();
        std::fs::remove_file(root.join("keep.txt")).unwrap();
        std::fs::remove_file(base.join("outside/asset.txt")).unwrap();
        std::fs::remove_dir(base.join("outside")).unwrap();
        std::fs::remove_dir(root).unwrap();
        std::fs::remove_dir(base).unwrap();
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "requires an isolated XDG_DATA_HOME and FRACTAL_ISOLATED_TRASH_TEST directory"]
    fn moves_assets_to_isolated_system_trash() {
        let base = PathBuf::from(
            std::env::var_os("FRACTAL_ISOLATED_TRASH_TEST").expect("isolated test directory"),
        );
        assert_eq!(
            std::env::var_os("XDG_DATA_HOME").as_deref(),
            Some(base.as_os_str())
        );
        assert!(base.is_absolute() && base.is_dir());
        let root = base.join("res");
        std::fs::create_dir(&root).unwrap();
        std::fs::write(root.join("asset.txt"), "asset").unwrap();
        let request = DeleteRequest {
            paths: vec![PathBuf::from("asset.txt")],
            permanent: false,
        };
        assert_eq!(delete_assets(&root, &request).unwrap(), 1);
        assert!(!root.join("asset.txt").exists());
        assert_eq!(
            std::fs::read_to_string(base.join("Trash/files/asset.txt")).unwrap(),
            "asset"
        );
        assert!(base.join("Trash/info/asset.txt.trashinfo").is_file());
        std::fs::remove_file(base.join("Trash/files/asset.txt")).unwrap();
        std::fs::remove_file(base.join("Trash/info/asset.txt.trashinfo")).unwrap();
        std::fs::remove_dir(base.join("Trash/files")).unwrap();
        std::fs::remove_dir(base.join("Trash/info")).unwrap();
        std::fs::remove_dir(base.join("Trash")).unwrap();
        std::fs::remove_dir(root).unwrap();
    }
}
