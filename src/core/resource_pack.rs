// SPDX-License-Identifier: MPL-2.0
use std::{
    collections::HashMap,
    fs::{self, File},
    io::{self, Read, Seek, SeekFrom, Write},
    path::{Component, Path, PathBuf},
    sync::OnceLock,
};

use anyhow::{Context, Result, bail};
use flate2::{Compression, read::ZlibDecoder, write::ZlibEncoder};

pub const FILE_NAME: &str = "resources.fpak";
const MAGIC: &[u8; 8] = b"FRAKPK01";
const MASK: u8 = 0xa7;

struct Entry {
    offset: u64,
    length: u64,
}

pub struct ResourcePack {
    path: PathBuf,
    entries: HashMap<String, Entry>,
}

static MOUNTED: OnceLock<ResourcePack> = OnceLock::new();

fn resource_key(path: &Path) -> Result<String> {
    let mut parts = Vec::new();
    for component in path.components() {
        match component {
            Component::Normal(name) => {
                let name = name
                    .to_str()
                    .context("Resource paths must be valid Unicode")?;
                if name.contains('\\') {
                    bail!("Resource names cannot contain backslashes");
                }
                parts.push(name);
            }
            Component::CurDir => {}
            _ => bail!("Invalid resource path '{}'", path.display()),
        }
    }
    if parts.is_empty() {
        bail!("Resource path is empty");
    }
    Ok(parts.join("/"))
}

fn collect_files(root: &Path, directory: &Path, files: &mut Vec<(String, PathBuf)>) -> Result<()> {
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let path = entry.path();
        if kind.is_dir() {
            collect_files(root, &path, files)?;
        } else if kind.is_file() {
            files.push((resource_key(path.strip_prefix(root)?)?, path));
        } else {
            bail!(
                "Cannot export symbolic links or special files: '{}'",
                path.display()
            );
        }
    }
    Ok(())
}

pub fn write_pack(resources: &Path, destination: &Path) -> Result<()> {
    let mut files = Vec::new();
    collect_files(resources, resources, &mut files)?;
    write_pack_files(files, destination)
}

/// Writes project resources and settings into one resource bundle.
pub fn write_pack_with_project_settings(
    resources: &Path,
    settings: &Path,
    destination: &Path,
) -> Result<()> {
    let mut files = Vec::new();
    collect_files(resources, resources, &mut files)?;
    let settings_metadata = fs::symlink_metadata(settings)
        .with_context(|| format!("Cannot inspect project settings '{}'", settings.display()))?;
    if !settings_metadata.file_type().is_file() {
        bail!(
            "Project settings must be a regular file: '{}'",
            settings.display()
        );
    }
    let settings_name = crate::ProjectSettings::FILE_NAME.to_owned();
    if files.iter().any(|(name, _)| name == &settings_name) {
        bail!(
            "Project resource '{}' conflicts with the bundled project settings",
            settings_name
        );
    }
    files.push((settings_name, settings.to_path_buf()));
    write_pack_files(files, destination)
}

fn write_pack_files(mut files: Vec<(String, PathBuf)>, destination: &Path) -> Result<()> {
    files.sort_by(|a, b| a.0.cmp(&b.0));
    let count = u32::try_from(files.len()).context("Too many resource files")?;
    let mut output = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(destination)?;
    output.write_all(MAGIC)?;
    output.write_all(&count.to_le_bytes())?;
    for (name, path) in files {
        let name = name.as_bytes();
        let name_len = u32::try_from(name.len()).context("Resource path is too long")?;
        if name_len > 16_384 {
            bail!("Resource path is too long: '{}'", path.display());
        }
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
        io::copy(&mut File::open(&path)?, &mut encoder)
            .with_context(|| format!("Cannot package resource '{}'", path.display()))?;
        let mut bytes = encoder.finish()?;
        output.write_all(&name_len.to_le_bytes())?;
        output.write_all(&(bytes.len() as u64).to_le_bytes())?;
        output.write_all(&name.iter().map(|byte| byte ^ MASK).collect::<Vec<_>>())?;
        for byte in &mut bytes {
            *byte ^= MASK;
        }
        output.write_all(&bytes)?;
    }
    output.sync_all()?;
    Ok(())
}

impl ResourcePack {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref().to_path_buf();
        let mut file = File::open(&path).context("Cannot open resource bundle")?;
        let file_size = file.metadata()?.len();
        let mut magic = [0; 8];
        file.read_exact(&mut magic)?;
        if &magic != MAGIC {
            bail!("Invalid resource bundle header");
        }
        let mut number = [0; 4];
        file.read_exact(&mut number)?;
        let count = u32::from_le_bytes(number);
        if count > 1_000_000 {
            bail!("Invalid resource bundle entry count");
        }
        let mut entries = HashMap::new();
        for _ in 0..count {
            file.read_exact(&mut number)?;
            let name_len = u32::from_le_bytes(number);
            if name_len == 0 || name_len > 16_384 {
                bail!("Invalid resource bundle path length");
            }
            let mut length = [0; 8];
            file.read_exact(&mut length)?;
            let length = u64::from_le_bytes(length);
            let mut name = vec![0; name_len as usize];
            file.read_exact(&mut name)?;
            for byte in &mut name {
                *byte ^= MASK;
            }
            let name = String::from_utf8(name)?;
            if resource_key(Path::new(&name))? != name {
                bail!("Invalid resource bundle path");
            }
            let offset = file.stream_position()?;
            let end = offset
                .checked_add(length)
                .context("Invalid resource bundle entry size")?;
            if end > file_size || entries.insert(name, Entry { offset, length }).is_some() {
                bail!("Invalid or duplicate resource bundle entry");
            }
            file.seek(SeekFrom::Start(end))?;
        }
        Ok(Self { path, entries })
    }

    pub fn read(&self, path: &Path) -> Result<Vec<u8>> {
        let key = resource_key(path)?;
        let entry = self
            .entries
            .get(&key)
            .with_context(|| format!("Resource '{key}' is missing from the bundle"))?;
        let mut file = File::open(&self.path)?;
        file.seek(SeekFrom::Start(entry.offset))?;
        let mut bytes = Vec::new();
        file.take(entry.length).read_to_end(&mut bytes)?;
        if bytes.len() as u64 != entry.length {
            bail!("Resource bundle entry is truncated");
        }
        for byte in &mut bytes {
            *byte ^= MASK;
        }
        let mut result = Vec::new();
        ZlibDecoder::new(bytes.as_slice()).read_to_end(&mut result)?;
        Ok(result)
    }
}

pub fn mount(path: impl AsRef<Path>) -> Result<()> {
    let pack = ResourcePack::open(path)?;
    MOUNTED
        .set(pack)
        .map_err(|_| anyhow::anyhow!("A resource bundle is already mounted"))
}

/// Reads project files, including bundled `res/` files and settings in exported games.
pub fn read_project_file(path: &Path) -> Result<Vec<u8>> {
    if let Some(pack) = MOUNTED.get() {
        if path == Path::new(crate::ProjectSettings::FILE_NAME) {
            return pack.read(path);
        }
        if let Ok(relative) = path.strip_prefix("res") {
            return pack.read(relative);
        }
    }
    Ok(fs::read(path)?)
}

/// Reads a UTF-8 project file, including bundled `res/` files in exported games.
pub fn read_project_text(path: &Path) -> Result<String> {
    Ok(String::from_utf8(read_project_file(path)?)?)
}

pub fn mounted() -> bool {
    MOUNTED.get().is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packaged_resources_round_trip_without_plain_names_or_contents() {
        let root = std::env::temp_dir().join(format!(
            "fractal-pack-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&root).unwrap();
        fs::create_dir(root.join("res")).unwrap();
        fs::write(root.join("res/secret.txt"), b"unique asset contents").unwrap();
        let path = root.join(FILE_NAME);
        write_pack(&root.join("res"), &path).unwrap();
        let data = fs::read(&path).unwrap();
        assert!(
            !data
                .windows(b"secret.txt".len())
                .any(|bytes| bytes == b"secret.txt")
        );
        assert!(
            !data
                .windows(b"unique asset contents".len())
                .any(|bytes| bytes == b"unique asset contents")
        );
        let pack = ResourcePack::open(&path).unwrap();
        assert_eq!(
            pack.read(Path::new("secret.txt")).unwrap(),
            b"unique asset contents"
        );
        assert!(pack.read(Path::new("missing")).is_err());
        fs::remove_file(path).unwrap();
        fs::remove_file(root.join("res/secret.txt")).unwrap();
        fs::remove_dir(root.join("res")).unwrap();
        fs::remove_dir(root).unwrap();
    }

    #[test]
    fn project_settings_are_embedded_in_the_resource_pack() {
        let root = std::env::temp_dir().join(format!(
            "fractal-pack-settings-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let resources = root.join("res");
        fs::create_dir_all(&resources).unwrap();
        let settings_path = root.join(crate::ProjectSettings::FILE_NAME);
        let settings = b"(name: \"Packed Game\", fixed_update_hz: 60)";
        fs::write(&settings_path, settings).unwrap();
        fs::write(resources.join("main.fscn"), b"scene data").unwrap();
        let bundle = root.join(FILE_NAME);

        write_pack_with_project_settings(&resources, &settings_path, &bundle).unwrap();

        let pack = ResourcePack::open(&bundle).unwrap();
        assert_eq!(
            pack.read(Path::new(crate::ProjectSettings::FILE_NAME))
                .unwrap(),
            settings
        );
        assert_eq!(pack.read(Path::new("main.fscn")).unwrap(), b"scene data");
        let bytes = fs::read(&bundle).unwrap();
        assert!(
            !bytes
                .windows(crate::ProjectSettings::FILE_NAME.len())
                .any(|window| window == crate::ProjectSettings::FILE_NAME.as_bytes())
        );
        assert!(
            !bytes
                .windows(settings.len())
                .any(|window| window == settings)
        );

        fs::remove_file(bundle).unwrap();
        fs::remove_file(resources.join("main.fscn")).unwrap();
        fs::remove_dir(resources).unwrap();
        fs::remove_file(settings_path).unwrap();
        fs::remove_dir(root).unwrap();
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "requires a working X11 display and GPU and mounts a global resource pack"]
    #[allow(deprecated)]
    fn bundled_scene_loads_prefabs_meshes_and_textures() {
        use crate::core::{
            components::mesh3d::Mesh3D,
            render::Renderer,
            scene::{
                Scene,
                serialize::{ObjectData, SceneData},
            },
        };
        use std::sync::Arc;
        use winit::{event_loop::EventLoop, platform::x11::EventLoopBuilderExtX11, window::Window};

        let root = std::env::temp_dir().join(format!(
            "fractal-pack-gpu-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let resources = root.join("res");
        fs::create_dir(&root).unwrap();
        fs::create_dir(&resources).unwrap();
        fs::create_dir(resources.join("nested")).unwrap();
        for name in [
            "cube.obj",
            "cube.mtl",
            "cube-normal.png",
            "cube-diffuse.jpg",
        ] {
            fs::copy(
                Path::new(env!("CARGO_MANIFEST_DIR")).join("res").join(name),
                resources.join(name),
            )
            .unwrap();
        }
        let mut prefab = Scene::new();
        prefab
            .create_object("Packed mesh")
            .add_component(Mesh3D::from_asset("cube.obj"));
        prefab.save(resources.join("nested/prefab.fscn")).unwrap();
        SceneData {
            children: vec![ObjectData {
                id: None,
                local_scopes: Vec::new(),
                name: "Instance".to_owned(),
                children: Vec::new(),
                components: Vec::new(),
                prefab_path: Some("nested/prefab.fscn".to_owned()),
            }],
        }
        .save_ron(resources.join("main.fscn"))
        .unwrap();
        let bundle = root.join(FILE_NAME);
        write_pack(&resources, &bundle).unwrap();
        mount(&bundle).unwrap();

        let event_loop = EventLoop::builder()
            .with_x11()
            .with_any_thread(true)
            .build()
            .unwrap();
        let window = Arc::new(
            event_loop
                .create_window(Window::default_attributes().with_visible(false))
                .unwrap(),
        );
        let renderer = pollster::block_on(Renderer::new(window)).unwrap();
        let mut scene = Scene::new();
        pollster::block_on(scene.load_from_path("res/main.fscn", &renderer)).unwrap();
        let mesh = scene.find_object("Packed mesh").unwrap();
        assert!(mesh.get_component::<Mesh3D>().unwrap().model().is_some());

        for name in [
            "cube.obj",
            "cube.mtl",
            "cube-normal.png",
            "cube-diffuse.jpg",
            "main.fscn",
        ] {
            fs::remove_file(resources.join(name)).unwrap();
        }
        fs::remove_file(resources.join("nested/prefab.fscn")).unwrap();
        fs::remove_dir(resources.join("nested")).unwrap();
        fs::remove_dir(resources).unwrap();
        fs::remove_file(bundle).unwrap();
        fs::remove_dir(root).unwrap();
    }
}
