use anyhow::Result;
use engine::Game;

struct DemoGame;

impl Game for DemoGame {
    const CHUNK_SIZE_2D: i32 = 0;
    const CHUNK_SIZE_3D: i32 = 8192;
    const DEFAULT_SCENE_PATH: Option<&'static str> = Some("demo.fscn");
    const ANTI_ALIASING: engine::core::render::AntiAliasing = engine::core::render::AntiAliasing::Fxaa;
}

fn main() -> Result<()> {
    engine::run(DemoGame)
}
