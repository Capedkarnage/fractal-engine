pub mod core;
pub mod game;

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use anyhow::{Result, anyhow};
use cgmath::Vector3;
use core::{
    components::mesh3d::Mesh3D,
    input::Input,
    physics::{PhysicsWorld2D, PhysicsWorld3D},
    render::Renderer,
    scene::Scene,
    transform::Transform3D,
};
use winit::dpi::PhysicalSize;
#[cfg(target_arch = "wasm32")]
use winit::event_loop::EventLoopProxy;
use winit::{
    application::ApplicationHandler,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, EventLoop},
    keyboard::KeyCode,
    window::{Fullscreen, Window, WindowId},
};

pub use game::{
    EditorCommand, EditorObjectKind, FrameDiagnostics, Game, SimulationState, WindowCommand,
    WindowMode, WindowSettings,
};

pub struct Engine;

impl Engine {
    pub fn run<G: Game>(game: G) -> Result<()> {
        run(game)
    }
}

pub fn run<G: Game>(game: G) -> Result<()> {
    core::transform::set_chunk_sizes(G::CHUNK_SIZE_2D, G::CHUNK_SIZE_3D);

    #[cfg(not(target_arch = "wasm32"))]
    let _ = env_logger::try_init();

    #[cfg(target_arch = "wasm32")]
    console_log::init_with_level(log::Level::Info)
        .map_err(|error| anyhow!("Unable to initialize browser logging: {error}"))?;

    let event_loop = EventLoop::<EngineEvent<G>>::with_user_event().build()?;

    #[cfg(not(target_arch = "wasm32"))]
    {
        let mut app = App::new(game);
        event_loop.run_app(&mut app)?;
        if let Some(error) = app.error {
            return Err(error);
        }
    }

    #[cfg(target_arch = "wasm32")]
    {
        let app = App::new(game, &event_loop);
        event_loop.spawn_app(app);
    }

    Ok(())
}

struct State<G: Game> {
    window: Arc<Window>,
    renderer: Renderer,
    scene: Scene,
    game: G,
    input: Input,
    last_frame: Instant,
    fixed_accumulator: Duration,
    physics_2d: PhysicsWorld2D,
    physics_3d: PhysicsWorld3D,
}

impl<G: Game> State<G> {
    async fn new(window: Arc<Window>, mut game: G) -> Result<Self> {
        let size = window.inner_size();
        let mut renderer = Renderer::new(window.clone()).await?;
        renderer.resize(size.width, size.height);
        renderer.set_anti_aliasing(G::ANTI_ALIASING)?;
        renderer.set_chunk_render_distance(G::CHUNK_RENDER_DISTANCE);

        let mut scene = Scene::new();
        let physics_2d = PhysicsWorld2D::new();
        let physics_3d = PhysicsWorld3D::new();
        if let Some(scene_path) = G::DEFAULT_SCENE_PATH {
            scene.load(scene_path, &renderer).await?;
        }
        game.initialize(&mut scene, size, &physics_2d, &physics_3d)?;
        scene.prepare_assets(&renderer).await?;
        game.scene_changed(&scene);

        Ok(Self {
            window,
            renderer,
            scene,
            game,
            input: Input::default(),
            last_frame: Instant::now(),
            fixed_accumulator: Duration::ZERO,
            physics_2d,
            physics_3d,
        })
    }

    fn resize(&mut self, width: u32, height: u32) {
        self.renderer.resize(width, height);
        self.game.resize(&self.scene, width, height);
    }

    fn update_and_render(&mut self) -> Result<()> {
        let delta = self.last_frame.elapsed();
        self.last_frame = Instant::now();

        if self.input.was_key_just_pressed(KeyCode::F1) {
            self.renderer
                .set_wireframe_enabled(!self.renderer.wireframe_enabled());
        }
        if self.input.was_key_just_pressed(KeyCode::F2) {
            self.renderer
                .set_collider_view_enabled(!self.renderer.collider_view_enabled());
        }
        if self.input.was_key_just_pressed(KeyCode::F3) {
            self.renderer
                .set_wireframe_overlay_enabled(!self.renderer.wireframe_overlay_enabled());
        }

        let diagnostics = FrameDiagnostics {
            fps: self.renderer.fps(),
            fps_stats: self.renderer.take_fps_stats(),
            wireframe_enabled: self.renderer.wireframe_enabled(),
            collider_view_enabled: self.renderer.collider_view_enabled(),
            wireframe_overlay_enabled: self.renderer.wireframe_overlay_enabled(),
        };
        let window_size = self.window.inner_size();
        self.scene
            .update_ui(&self.input, window_size.width, window_size.height);
        self.game
            .update(&self.scene, &self.input, delta, &diagnostics);
        self.process_editor_commands();
        self.process_window_commands();

        if self.game.simulation_state() == SimulationState::Running {
            self.scene.update(delta);

            let fixed_delta = Duration::from_secs_f64(1.0 / G::FIXED_UPDATE_HZ.max(1) as f64);
            self.fixed_accumulator += delta.min(Duration::from_millis(250));
            while self.fixed_accumulator >= fixed_delta {
                self.game.fixed_update(
                    &self.scene,
                    &self.input,
                    &mut self.physics_2d,
                    &mut self.physics_3d,
                    fixed_delta,
                );
                self.scene.fixed_update(fixed_delta);
                self.physics_2d.step(&self.scene, fixed_delta);
                self.physics_3d.step(&self.scene, fixed_delta);
                self.fixed_accumulator -= fixed_delta;
            }
        } else {
            self.fixed_accumulator = Duration::ZERO;
        }

        self.input.clear_frame_state();
        self.renderer.render(&self.scene)
    }

    fn process_window_commands(&mut self) {
        for command in self.game.take_window_commands() {
            match command {
                WindowCommand::SetSettings(settings) => {
                    if !settings.is_valid() {
                        log::error!(
                            "Ignoring invalid window size {}x{}",
                            settings.width,
                            settings.height
                        );
                        continue;
                    }

                    match settings.mode {
                        WindowMode::Windowed => {
                            self.window.set_fullscreen(None);
                            if let Some(size) = self.window.request_inner_size(PhysicalSize::new(
                                settings.width,
                                settings.height,
                            )) {
                                self.resize(size.width, size.height);
                            }
                        }
                        WindowMode::Fullscreen => {
                            self.window
                                .set_fullscreen(Some(Fullscreen::Borderless(None)));
                        }
                    }
                }
            }
        }
    }

    fn process_editor_commands(&mut self) {
        let commands = self.game.take_editor_commands();
        let mut scene_changed = false;
        for command in commands {
            let (message, result, changes_scene) = match command {
                EditorCommand::SaveScene {
                    path,
                    excluded_objects,
                } => (
                    "Scene saved".to_string(),
                    self.scene
                        .save_excluding_objects(path, &excluded_objects)
                        .map_err(|error| error.to_string()),
                    false,
                ),
                EditorCommand::LoadScene {
                    path,
                    preserved_roots,
                } => {
                    #[cfg(not(target_arch = "wasm32"))]
                    let result =
                        pollster::block_on(self.scene.load_from_path(path, &self.renderer))
                            .and_then(|()| {
                                for root in preserved_roots {
                                    if !self.scene.add_root(root) {
                                        anyhow::bail!(
                                            "Could not restore a preserved editor UI root"
                                        );
                                    }
                                }
                                Ok(())
                            })
                            .map_err(|error: anyhow::Error| error.to_string());

                    #[cfg(target_arch = "wasm32")]
                    let result: Result<(), String> = Err(
                        "Loading editor scenes from the local filesystem is unavailable in the browser"
                            .to_string(),
                    );

                    if result.is_ok() {
                        self.physics_2d = PhysicsWorld2D::new();
                        self.physics_3d = PhysicsWorld3D::new();
                        self.fixed_accumulator = Duration::ZERO;
                    }
                    ("Scene loaded".to_string(), result, true)
                }
                EditorCommand::CreateChild { mut parent, name } => {
                    let object = parent.create_object(name);
                    self.game.editor_object_created(&object);
                    ("Object added".to_string(), Ok(()), true)
                }
                EditorCommand::CreateObject {
                    mut parent,
                    name,
                    kind,
                    position,
                } => {
                    let object = parent.create_object(name);
                    let mut transform = Transform3D::new();
                    transform.override_position(position);
                    object.add_component(transform);
                    match kind {
                        EditorObjectKind::Empty => {}
                        EditorObjectKind::Cube => {
                            object.add_component(Mesh3D::cube(Vector3::new(1.0, 1.0, 1.0)));
                        }
                        EditorObjectKind::Sphere => {
                            object.add_component(Mesh3D::sphere(0.5));
                        }
                    }
                    self.game.editor_object_created(&object);
                    ("Object created".to_string(), Ok(()), true)
                }
                EditorCommand::CreateCube { mut parent, name } => {
                    let cube = parent.create_object(name);
                    cube.add_component(Transform3D::new());
                    cube.add_component(Mesh3D::cube(Vector3::new(1.0, 1.0, 1.0)));
                    self.game.editor_object_created(&cube);
                    ("Cube added".to_string(), Ok(()), true)
                }
                EditorCommand::DestroyObject(object) => {
                    self.scene.destroy_object(&object);
                    ("Object removed".to_string(), Ok(()), true)
                }
                EditorCommand::AddComponent {
                    object,
                    name,
                    component,
                } => {
                    let status = object.add_boxed_component(component);
                    (format!("{name}: {status}"), Ok(()), true)
                }
            };
            if changes_scene && result.is_ok() {
                scene_changed = true;
            }
            if let Err(error) = &result {
                log::error!("{message}: {error}");
            }
            self.game.editor_command_result(&message, result);
        }
        if scene_changed {
            self.game.scene_changed(&self.scene);
        }
    }
}

#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
enum EngineEvent<G: Game> {
    Ready(State<G>),
    Failed(String),
}

struct App<G: Game> {
    #[cfg(target_arch = "wasm32")]
    proxy: Option<EventLoopProxy<EngineEvent<G>>>,
    game: Option<G>,
    state: Option<State<G>>,
    error: Option<anyhow::Error>,
}

impl<G: Game> App<G> {
    #[cfg(not(target_arch = "wasm32"))]
    fn new(game: G) -> Self {
        Self {
            game: Some(game),
            state: None,
            error: None,
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn new(game: G, event_loop: &EventLoop<EngineEvent<G>>) -> Self {
        Self {
            proxy: Some(event_loop.create_proxy()),
            game: Some(game),
            state: None,
            error: None,
        }
    }

    fn create_window(&mut self, event_loop: &ActiveEventLoop) -> Option<Arc<Window>> {
        #[allow(unused_mut)]
        let mut attributes = Window::default_attributes();

        let settings = G::DEFAULT_WINDOW_SETTINGS;
        if !settings.is_valid() {
            self.error = Some(anyhow!(
                "Invalid initial window size {}x{}",
                settings.width,
                settings.height
            ));
            event_loop.exit();
            return None;
        }

        #[cfg(not(target_arch = "wasm32"))]
        {
            let fullscreen = match settings.mode {
                WindowMode::Windowed => None,
                WindowMode::Fullscreen => Some(Fullscreen::Borderless(None)),
            };
            attributes = attributes
                .with_inner_size(PhysicalSize::new(settings.width, settings.height))
                .with_fullscreen(fullscreen);
        }

        #[cfg(target_arch = "wasm32")]
        {
            use wasm_bindgen::JsCast;
            use winit::platform::web::WindowAttributesExtWebSys;

            const CANVAS_ID: &str = "canvas";
            let Some(browser_window) = wgpu::web_sys::window() else {
                let error = anyhow!("The browser window is unavailable");
                log::error!("{error}");
                self.error = Some(error);
                event_loop.exit();
                return None;
            };
            let Some(document) = browser_window.document() else {
                let error = anyhow!("The browser document is unavailable");
                log::error!("{error}");
                self.error = Some(error);
                event_loop.exit();
                return None;
            };
            let Some(canvas) = document.get_element_by_id(CANVAS_ID) else {
                let error = anyhow!("The browser document has no #{CANVAS_ID} canvas");
                log::error!("{error}");
                self.error = Some(error);
                event_loop.exit();
                return None;
            };
            attributes = attributes.with_canvas(Some(canvas.unchecked_into()));
        }

        match event_loop.create_window(attributes) {
            Ok(window) => Some(Arc::new(window)),
            Err(error) => {
                self.error = Some(error.into());
                event_loop.exit();
                None
            }
        }
    }
}

impl<G: Game> ApplicationHandler<EngineEvent<G>> for App<G> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.state.is_some() {
            return;
        }
        let Some(window) = self.create_window(event_loop) else {
            return;
        };
        let Some(game) = self.game.take() else {
            self.error = Some(anyhow!("Game initialization was requested more than once"));
            event_loop.exit();
            return;
        };

        #[cfg(not(target_arch = "wasm32"))]
        match pollster::block_on(State::new(window, game)) {
            Ok(state) => self.state = Some(state),
            Err(error) => {
                self.error = Some(error);
                event_loop.exit();
            }
        }

        #[cfg(target_arch = "wasm32")]
        if let Some(proxy) = self.proxy.take() {
            wasm_bindgen_futures::spawn_local(async move {
                let event = match State::new(window, game).await {
                    Ok(state) => EngineEvent::Ready(state),
                    Err(error) => EngineEvent::Failed(error.to_string()),
                };
                let _ = proxy.send_event(event);
            });
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: EngineEvent<G>) {
        match event {
            EngineEvent::Ready(state) => {
                let size = state.window.inner_size();
                let mut state = state;
                state.resize(size.width, size.height);
                state.window.request_redraw();
                self.state = Some(state);
            }
            EngineEvent::Failed(message) => {
                log::error!("{message}");
                self.error = Some(anyhow!(message));
                event_loop.exit();
            }
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        event: WindowEvent,
    ) {
        let Some(state) = &mut self.state else {
            return;
        };
        state.input.process_window_event(&event);
        if state.input.was_key_just_pressed(KeyCode::Escape) {
            event_loop.exit();
            return;
        }

        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => state.resize(size.width, size.height),
            WindowEvent::RedrawRequested => {
                if let Err(error) = state.update_and_render() {
                    self.error = Some(error);
                    event_loop.exit();
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(state) = &self.state {
            state.window.request_redraw();
        }
    }
}
