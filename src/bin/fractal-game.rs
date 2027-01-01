// SPDX-License-Identifier: MPL-2.0
use anyhow::{Context, Result};
use fractal_engine_runtime::{
    Game, ProjectSettings, StartupScene,
    core::{components::script_runtime, scene::Scene},
};

struct ExportedGame;

impl Game for ExportedGame {
    const WINDOW_TITLE: &'static str = "Fractal Game";
}

fn main() -> Result<()> {
    let executable = std::env::current_exe().context("Cannot locate the game executable")?;
    let directory = executable
        .parent()
        .context("The game executable has no directory")?;
    std::env::set_current_dir(directory).context("Cannot set the game directory")?;

    let bundle = directory.join(fractal_engine_runtime::core::resource_pack::FILE_NAME);
    if bundle.exists() {
        fractal_engine_runtime::core::resource_pack::mount(&bundle)
            .context("Cannot load exported resources")?;
    }

    let library = directory.join(format!(
        "{}fractal_user_scripts{}",
        std::env::consts::DLL_PREFIX,
        std::env::consts::DLL_SUFFIX
    ));
    let script_count = script_runtime::load_bundled_library(&library)
        .map_err(|error| anyhow::anyhow!("Cannot load game scripts: {error}"))?;

    if std::env::args_os().skip(1).any(|arg| arg == "--self-check") {
        let settings = ProjectSettings::load_optional(ProjectSettings::FILE_NAME)?
            .context("The exported game has no project.fproj")?;
        if let StartupScene::File(path) = settings.startup_scene {
            let text = fractal_engine_runtime::core::resource_pack::read_project_text(
                std::path::Path::new(&path),
            )
            .with_context(|| format!("Cannot read main scene '{path}'"))?;
            let _: Scene =
                ron::from_str(&text).with_context(|| format!("Cannot load main scene '{path}'"))?;
        }
        println!("Loaded {script_count} script component(s).");
        for name in script_runtime::component_names() {
            println!("{name}");
        }
        return Ok(());
    }

    fractal_engine_runtime::run(ExportedGame)
}
