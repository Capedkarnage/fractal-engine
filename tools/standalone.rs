// SPDX-License-Identifier: GPL-3.0-only
//
// Build with: rustc --edition 2024 -O tools/standalone.rs -o fractal-packager
mod standalone_progress;

use std::{
    env,
    ffi::OsString,
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    path::{Component, Path, PathBuf},
    process::{Command, ExitCode, Stdio},
    time::{SystemTime, UNIX_EPOCH},
};

const MAGIC: &[u8; 8] = b"FRST0001";
const FOOTER_LEN: u64 = 32;
const DRIVERS: &[&str] = &[
    "fractal-cc",
    "fractal-cc-linux",
    "fractal-cc-windows",
    "fractal-ar",
    "dlltool",
    "x86_64-w64-mingw32-dlltool",
    "cc",
    "gcc",
    "ar",
    "x86_64-w64-mingw32-gcc",
];

fn main() -> ExitCode {
    match run() {
        Ok(code) => code,
        Err(error) => {
            eprintln!("Fractal standalone: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<ExitCode, Box<dyn std::error::Error>> {
    let executable = env::current_exe()?;
    let name = executable.file_stem().and_then(|value| value.to_str());
    if matches!(
        name,
        Some(
            "fractal-cc"
                | "fractal-cc-linux"
                | "fractal-cc-windows"
                | "fractal-ar"
                | "dlltool"
                | "x86_64-w64-mingw32-dlltool"
                | "cc"
                | "gcc"
                | "ar"
                | "x86_64-w64-mingw32-gcc"
        )
    ) {
        return compiler_driver(&executable);
    }
    let mut args = env::args_os().skip(1).peekable();
    if args.next_if_eq("--package").is_some() {
        let source = required_arg(&mut args, "engine source directory")?;
        let rust = required_arg(&mut args, "Rust toolchain directory")?;
        let zig = required_arg(&mut args, "Zig distribution directory")?;
        let vendor = required_arg(&mut args, "Cargo vendor directory")?;
        let windows_runtime = required_arg(&mut args, "Windows GNU runtime directory")?;
        let output = required_arg(&mut args, "output executable")?;
        if args.next().is_some() {
            return Err("Unexpected packaging argument".into());
        }
        package(
            &executable,
            Path::new(&source),
            Path::new(&rust),
            Path::new(&zig),
            Path::new(&vendor),
            Path::new(&windows_runtime),
            Path::new(&output),
        )?;
        return Ok(ExitCode::SUCCESS);
    }
    launch(&executable)
}

fn required_arg(args: &mut impl Iterator<Item = OsString>, name: &str) -> io::Result<OsString> {
    args.next()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, format!("Missing {name}")))
}

fn package(
    stub: &Path,
    source: &Path,
    rust: &Path,
    zig: &Path,
    vendor: &Path,
    windows_runtime: &Path,
    output: &Path,
) -> Result<(), Box<dyn std::error::Error>> {
    for path in [
        source.join("Cargo.toml"),
        source.join("Cargo.lock"),
        source.join("src/build.rs"),
        source.join("script-library/Cargo.toml"),
        rust.join("bin").join(exe("rustc")),
        rust.join("bin").join(exe("cargo")),
        zig.join(exe("zig")),
        windows_runtime.join("libgcc_s_seh-1.dll"),
        windows_runtime.join("libwinpthread-1.dll"),
    ] {
        if !path.is_file() {
            return Err(format!("Required release input is missing: {}", path.display()).into());
        }
    }
    if !vendor.is_dir() {
        return Err(format!("Cargo vendor directory is missing: {}", vendor.display()).into());
    }
    let rust_source = rust.join("lib/rustlib/src/rust/library");
    if !rust_source.is_dir() {
        return Err(format!(
            "Rust standard-library sources are missing: {}",
            rust_source.display()
        )
        .into());
    }
    for target in ["x86_64-unknown-linux-gnu", "x86_64-pc-windows-gnu"] {
        let libraries = rust.join("lib/rustlib").join(target).join("lib");
        if !libraries.is_dir() {
            return Err(
                format!("Rust target libraries are missing: {}", libraries.display()).into(),
            );
        }
    }
    let id = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let mut output_file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(output)?;
    let result = (|| -> io::Result<()> {
        io::copy(&mut File::open(stub)?, &mut output_file)?;
        let offset = output_file.stream_position()?;
        for (root, path) in [
            (source, "Cargo.toml"),
            (source, "Cargo.lock"),
            (source, "LICENSE"),
            (source, "LICENSE-RUNTIME"),
            (source, "src"),
            (source, "script-library"),
            (source, "tests"),
        ] {
            append_path(
                &mut output_file,
                &root.join(path),
                &Path::new("engine").join(path),
            )?;
        }
        append_path(&mut output_file, rust, Path::new("rust"))?;
        append_path(&mut output_file, zig, Path::new("zig"))?;
        append_path(&mut output_file, vendor, Path::new("engine/vendor"))?;
        for name in ["libgcc_s_seh-1.dll", "libwinpthread-1.dll"] {
            append_path(
                &mut output_file,
                &windows_runtime.join(name),
                &Path::new("windows-runtime").join(name),
            )?;
        }
        let cargo_config = b"[build]\nrustflags = [\"-C\", \"prefer-dynamic\", \"-C\", \"rpath\"]\n[source.crates-io]\nreplace-with = \"vendored-sources\"\n[source.vendored-sources]\ndirectory = \"vendor\"\n[net]\noffline = true\n";
        append_bytes(
            &mut output_file,
            Path::new("engine/.cargo/config.toml"),
            cargo_config,
        )?;
        output_file.write_all(&0u32.to_le_bytes())?;
        output_file.write_all(MAGIC)?;
        output_file.write_all(&offset.to_le_bytes())?;
        output_file.write_all(&id.to_le_bytes())?;
        output_file.sync_all()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(output, fs::Permissions::from_mode(0o755))?;
        }
        Ok(())
    })();
    drop(output_file);
    if let Err(error) = result {
        if let Err(cleanup) = fs::remove_file(output) {
            return Err(format!("{error}; cannot remove incomplete package: {cleanup}").into());
        }
        return Err(error.into());
    }
    println!("Created {}", output.display());
    Ok(())
}

fn append_path(output: &mut File, source: &Path, name: &Path) -> io::Result<()> {
    let metadata = fs::symlink_metadata(source)?;
    if metadata.is_dir() {
        let mut entries = fs::read_dir(source)?.collect::<Result<Vec<_>, _>>()?;
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            append_path(output, &entry.path(), &name.join(entry.file_name()))?;
        }
    } else {
        let metadata = fs::metadata(source)?;
        if !metadata.is_file() {
            return Err(io::Error::other(format!(
                "Unsupported release input: {}",
                source.display()
            )));
        }
        #[cfg(unix)]
        let executable = {
            use std::os::unix::fs::PermissionsExt;
            metadata.permissions().mode() & 0o111 != 0
        };
        #[cfg(not(unix))]
        let executable = false;
        write_header(output, name, metadata.len(), executable)?;
        io::copy(&mut File::open(source)?, output)?;
    }
    Ok(())
}

fn append_bytes(output: &mut File, name: &Path, bytes: &[u8]) -> io::Result<()> {
    write_header(output, name, bytes.len() as u64, false)?;
    output.write_all(bytes)
}

fn write_header(output: &mut File, path: &Path, len: u64, executable: bool) -> io::Result<()> {
    let path = path
        .to_str()
        .ok_or_else(|| io::Error::other("Release path is not UTF-8"))?
        .replace('\\', "/");
    let path_len =
        u32::try_from(path.len()).map_err(|_| io::Error::other("Release path is too long"))?;
    output.write_all(&path_len.to_le_bytes())?;
    output.write_all(&len.to_le_bytes())?;
    output.write_all(&[u8::from(executable)])?;
    output.write_all(path.as_bytes())
}

fn launch(executable: &Path) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut progress = None;
    let result = launch_inner(executable, &mut progress);
    if let (Err(error), Some(progress)) = (&result, &mut progress) {
        progress.fail(&error.to_string());
    }
    result
}

fn launch_inner(
    executable: &Path,
    progress: &mut Option<standalone_progress::Progress>,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut archive = File::open(executable)?;
    let length = archive.metadata()?.len();
    if length < FOOTER_LEN {
        return Err("This is the packager, not a packaged editor. Use --package.".into());
    }
    archive.seek(SeekFrom::End(-(FOOTER_LEN as i64)))?;
    let mut footer = [0; FOOTER_LEN as usize];
    archive.read_exact(&mut footer)?;
    if &footer[..8] != MAGIC {
        return Err("This is the packager, not a packaged editor. Use --package.".into());
    }
    let offset = u64::from_le_bytes(footer[8..16].try_into()?);
    let id = u128::from_le_bytes(footer[16..].try_into()?);
    if offset >= length - FOOTER_LEN {
        return Err("Invalid standalone package offset".into());
    }
    let cache = cache_root()?.join("fractal-engine").join("standalone");
    fs::create_dir_all(&cache)?;
    let root = cache.join(format!("{id:032x}"));
    if !root.join(".ready").is_file() || !root.join(".built").is_file() {
        *progress = Some(standalone_progress::Progress::start());
        progress
            .as_mut()
            .unwrap()
            .update("Waiting to prepare the editor...");
    }
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(cache.join(format!("{id:032x}.lock")))?;
    lock.lock()?;
    if !root.join(".ready").is_file() {
        if let Some(progress) = progress.as_mut() {
            progress.update("Extracting editor and build tools...");
        }
        let stage = cache.join(format!(".{id:032x}-{}", std::process::id()));
        fs::create_dir(&stage)?;
        let result = extract(&mut archive, offset, length - FOOTER_LEN, &stage);
        if let Err(error) = result {
            fs::remove_dir_all(&stage)?;
            return Err(error.into());
        }
        fs::write(stage.join(".ready"), b"1")?;
        fs::rename(&stage, &root)?;
    }
    let engine = root.join("engine");
    let toolchain = root.join("rust").join("bin");
    let driver_dir = root.join("drivers");
    fs::create_dir_all(&driver_dir)?;
    for name in DRIVERS {
        let driver = driver_dir.join(exe(name));
        if !driver.is_file() {
            let mut input = File::open(executable)?;
            let mut output = File::create(driver)?;
            io::copy(&mut Read::by_ref(&mut input).take(offset), &mut output)?;
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for name in DRIVERS {
            fs::set_permissions(
                driver_dir.join(exe(name)),
                fs::Permissions::from_mode(0o755),
            )?;
        }
    }
    let host = if cfg!(target_os = "windows") {
        "x86_64-pc-windows-gnu"
    } else {
        "x86_64-unknown-linux-gnu"
    };
    let mut paths = vec![
        toolchain.clone(),
        driver_dir.clone(),
        root.join("rust/lib/rustlib").join(host).join("lib"),
    ];
    if let Some(path) = env::var_os("PATH") {
        paths.extend(env::split_paths(&path));
    }
    let path = env::join_paths(paths)?;
    let editor = engine.join("target/release").join(exe("fractal-editor"));
    if !root.join(".built").is_file() {
        if let Some(progress) = progress.as_mut() {
            progress.update("Building the editor. This may take several minutes...");
        }
        let mut build = Command::new(toolchain.join(exe("cargo")));
        build
            .args([
                "build",
                "--locked",
                "--offline",
                "--release",
                "--features",
                "editor",
                "--bin",
                "fractal-editor",
            ])
            .current_dir(&engine);
        configure(&mut build, &root, &path)?;
        let log_path = root.join("first-run-build.log");
        let log_to_file = progress
            .as_ref()
            .is_some_and(|progress| progress.has_window());
        if log_to_file {
            build.stderr(Stdio::from(File::create(&log_path)?));
        }
        let status = build.status()?;
        if !status.success() {
            if log_to_file {
                return Err(format!(
                    "Could not build the bundled editor: {status}\nBuild log: {}",
                    log_path.display()
                )
                .into());
            }
            return Err(format!("Could not build the bundled editor: {status}").into());
        }
        fs::write(root.join(".built"), b"1")?;
    }
    if !editor.is_file() {
        return Err("The bundled editor executable is missing".into());
    }
    #[cfg(target_os = "windows")]
    {
        let library_dir = root.join("rust/lib/rustlib/x86_64-pc-windows-gnu/lib");
        let destination = engine.join("target/release");
        for entry in fs::read_dir(library_dir)? {
            let entry = entry?;
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with("std-") && name.ends_with(".dll") {
                fs::copy(entry.path(), destination.join(entry.file_name()))?;
            }
        }
    }
    if env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--standalone-self-check")) {
        let mut build = Command::new(toolchain.join(exe("cargo")));
        build
            .args([
                "build",
                "--locked",
                "--offline",
                "--release",
                "--package",
                "fractal-engine-runtime",
                "--package",
                "fractal-user-scripts",
                "--features",
                "fractal-engine-runtime/editor,fractal-user-scripts/editor",
            ])
            .current_dir(&engine);
        configure(&mut build, &root, &path)?;
        build.env("FRACTAL_PROJECT_DIR", engine.join("tests"));
        let status = build.status()?;
        if !status.success() {
            return Err(format!("Could not build standalone test scripts: {status}").into());
        }
    }
    drop(lock);
    if let Some(progress) = progress.as_mut() {
        progress.update("Starting Fractal Editor...");
        progress.finish();
    }
    let mut command = Command::new(editor);
    command.args(env::args_os().skip(1)).current_dir(&engine);
    configure(&mut command, &root, &path)?;
    let status = command.status()?;
    Ok(ExitCode::from(status.code().unwrap_or(1) as u8))
}

fn configure(command: &mut Command, root: &Path, path: &std::ffi::OsStr) -> io::Result<()> {
    let drivers = root.join("drivers");
    command
        .env("PATH", path)
        .env("FRACTAL_ENGINE_DIR", root.join("engine"))
        .env("FRACTAL_STANDALONE_ROOT", root)
        .env("FRACTAL_WINDOWS_RUNTIME_DIR", root.join("windows-runtime"))
        .env("CARGO_HOME", root.join("cargo-home"))
        .env("RUSTC", root.join("rust/bin").join(exe("rustc")))
        .env("RUSTDOC", root.join("rust/bin").join(exe("rustdoc")))
        .env("ZIG_GLOBAL_CACHE_DIR", root.join("zig-cache"))
        .env("ZIG_LOCAL_CACHE_DIR", root.join("zig-cache-local"))
        .env("CC", drivers.join(exe("fractal-cc")))
        .env("AR", drivers.join(exe("fractal-ar")))
        .env(
            "CC_x86_64_unknown_linux_gnu",
            drivers.join(exe("fractal-cc-linux")),
        )
        .env(
            "CC_x86_64_pc_windows_gnu",
            drivers.join(exe("fractal-cc-windows")),
        )
        .env(
            "AR_x86_64_unknown_linux_gnu",
            drivers.join(exe("fractal-ar")),
        )
        .env("AR_x86_64_pc_windows_gnu", drivers.join(exe("fractal-ar")))
        .env(
            "CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER",
            drivers.join(exe("fractal-cc-linux")),
        )
        .env(
            "CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER",
            drivers.join(exe("fractal-cc-windows")),
        )
        .env_remove("RUSTUP_TOOLCHAIN")
        .env_remove("RUSTUP_HOME")
        .env_remove("RUSTC_WRAPPER")
        .env_remove("RUSTC_WORKSPACE_WRAPPER")
        .env_remove("RUSTFLAGS")
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .env_remove("CARGO_BUILD_RUSTFLAGS")
        .env_remove("CARGO_BUILD_TARGET")
        .env_remove("CARGO_TARGET_DIR");
    #[cfg(target_os = "linux")]
    {
        let mut libraries = vec![root.join("rust/lib/rustlib/x86_64-unknown-linux-gnu/lib")];
        if let Some(path) = env::var_os("LD_LIBRARY_PATH") {
            libraries.extend(env::split_paths(&path));
        }
        let path = env::join_paths(libraries)
            .map_err(|error| io::Error::other(format!("Invalid library path: {error}")))?;
        command.env("LD_LIBRARY_PATH", path);
    }
    Ok(())
}

fn compiler_driver(executable: &Path) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let name = executable
        .file_stem()
        .and_then(|name| name.to_str())
        .ok_or("Invalid compiler driver name")?;
    let root = executable
        .parent()
        .and_then(Path::parent)
        .ok_or("Invalid compiler driver path")?;
    let mut command = Command::new(root.join("zig").join(exe("zig")));
    if matches!(name, "dlltool" | "x86_64-w64-mingw32-dlltool") {
        command.arg("dlltool");
    } else if matches!(name, "fractal-ar" | "ar") {
        command.arg("ar");
    } else {
        command.arg("cc");
        let target = match name {
            "fractal-cc-linux" => Some("x86_64-linux-gnu"),
            "fractal-cc-windows" | "x86_64-w64-mingw32-gcc" => Some("x86_64-windows-gnu"),
            _ => None,
        };
        if let Some(target) = target {
            command.args(["-target", target]);
        }
    }
    let windows_target = matches!(name, "fractal-cc-windows" | "x86_64-w64-mingw32-gcc")
        || (cfg!(target_os = "windows") && matches!(name, "fractal-cc" | "cc" | "gcc"));
    for arg in env::args_os().skip(1) {
        add_linker_argument(&mut command, arg, windows_target);
    }
    let status = command.status()?;
    Ok(ExitCode::from(status.code().unwrap_or(1) as u8))
}

fn add_linker_argument(command: &mut Command, arg: OsString, windows_target: bool) {
    let text = arg.to_string_lossy();
    if windows_target {
        // Zig accepts Rust's DLL export definition as an input file, not a -Wl flag.
        if text.starts_with("-Wl,") && text.ends_with("list.def") {
            command.arg(&text["-Wl,".len()..]);
            return;
        }
        match text.as_ref() {
            "-Wl,-Bdynamic" => {
                command.arg("-Wl,-search_paths_first");
                return;
            }
            "-lmsvcrt" | "-lgcc" | "-l:libpthread.a" | "-lwindows" => return,
            "-lsynchronization" => {
                command.arg("-lapi-ms-win-core-synch-l1-2-0");
                return;
            }
            _ => {}
        }
    }
    command.arg(arg);
}

fn extract(input: &mut File, offset: u64, end: u64, destination: &Path) -> io::Result<()> {
    input.seek(SeekFrom::Start(offset))?;
    loop {
        let mut length = [0; 4];
        input.read_exact(&mut length)?;
        let path_len = u32::from_le_bytes(length) as usize;
        if path_len == 0 {
            if input.stream_position()? != end {
                return Err(io::Error::other("Invalid standalone archive length"));
            }
            return Ok(());
        }
        if path_len > 32768 {
            return Err(io::Error::other("Standalone archive path is too long"));
        }
        let mut size = [0; 8];
        input.read_exact(&mut size)?;
        let size = u64::from_le_bytes(size);
        let mut mode = [0; 1];
        input.read_exact(&mut mode)?;
        let mut path = vec![0; path_len];
        input.read_exact(&mut path)?;
        let path = std::str::from_utf8(&path).map_err(io::Error::other)?;
        let path = Path::new(path);
        if path
            .components()
            .any(|part| !matches!(part, Component::Normal(_)))
        {
            return Err(io::Error::other("Invalid standalone archive path"));
        }
        if input
            .stream_position()?
            .checked_add(size)
            .is_none_or(|position| position > end)
        {
            return Err(io::Error::other("Invalid standalone archive entry size"));
        }
        let target = destination.join(path);
        fs::create_dir_all(
            target
                .parent()
                .ok_or_else(|| io::Error::other("Invalid path"))?,
        )?;
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)?;
        if io::copy(&mut Read::by_ref(input).take(size), &mut file)? != size {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "Truncated standalone archive",
            ));
        }
        #[cfg(unix)]
        if mode[0] != 0 {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(target, fs::Permissions::from_mode(0o755))?;
        }
    }
}

fn cache_root() -> io::Result<PathBuf> {
    #[cfg(target_os = "windows")]
    let root = env::var_os("LOCALAPPDATA").map(PathBuf::from);
    #[cfg(not(target_os = "windows"))]
    let root = env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache")));
    root.ok_or_else(|| io::Error::other("Cannot locate the user cache directory"))
}

fn exe(name: &str) -> OsString {
    format!("{name}{}", env::consts::EXE_SUFFIX).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir() -> PathBuf {
        let path = env::temp_dir().join(format!(
            "fractal-standalone-test-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&path).unwrap();
        path
    }

    #[test]
    fn extracts_archived_files() {
        let root = temp_dir();
        let archive = root.join("archive");
        let mut output = File::create(&archive).unwrap();
        append_bytes(&mut output, Path::new("engine/res/script.rs"), b"script").unwrap();
        output.write_all(&0u32.to_le_bytes()).unwrap();
        let size = output.stream_position().unwrap();
        drop(output);
        let destination = root.join("extracted");
        fs::create_dir(&destination).unwrap();

        extract(&mut File::open(archive).unwrap(), 0, size, &destination).unwrap();
        assert_eq!(
            fs::read(destination.join("engine/res/script.rs")).unwrap(),
            b"script"
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn rejects_paths_outside_the_extraction_directory() {
        let root = temp_dir();
        let archive = root.join("archive");
        let mut output = File::create(&archive).unwrap();
        append_bytes(&mut output, Path::new("../outside"), b"unsafe").unwrap();
        output.write_all(&0u32.to_le_bytes()).unwrap();
        let size = output.stream_position().unwrap();
        drop(output);
        let destination = root.join("extracted");
        fs::create_dir(&destination).unwrap();

        assert!(extract(&mut File::open(archive).unwrap(), 0, size, &destination).is_err());
        assert!(!root.join("outside").exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn windows_linking_preserves_rust_dll_exports() {
        let mut command = Command::new("zig");
        for arg in [
            "-Wl,C:\\path with spaces\\list.def",
            "-Wl,-Bdynamic",
            "-lsynchronization",
            "-lmsvcrt",
            "object.o",
        ] {
            add_linker_argument(&mut command, arg.into(), true);
        }
        assert_eq!(
            command.get_args().collect::<Vec<_>>(),
            [
                std::ffi::OsStr::new("C:\\path with spaces\\list.def"),
                std::ffi::OsStr::new("-Wl,-search_paths_first"),
                std::ffi::OsStr::new("-lapi-ms-win-core-synch-l1-2-0"),
                std::ffi::OsStr::new("object.o"),
            ]
        );
    }
}
