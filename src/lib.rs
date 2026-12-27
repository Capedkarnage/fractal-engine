pub mod core;
pub mod game;
pub use egui;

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
    transform::{Transform2D, Transform3D},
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
    EditorCommand, EditorObjectKind, FrameDiagnostics, Game, RenderMode, SimulationState,
    WindowCommand, WindowMode, WindowSettings,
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
    egui_context: egui::Context,
    egui_state: egui_winit::State,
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
        let egui_context = egui::Context::default();
        egui_context.set_visuals(egui::Visuals::dark());
        let egui_state = egui_winit::State::new(
            egui_context.clone(),
            egui::ViewportId::ROOT,
            window.as_ref(),
            Some(window.scale_factor() as f32),
            window.theme(),
            None,
        );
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
            egui_context,
            egui_state,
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

        let diagnostics = FrameDiagnostics {
            fps: self.renderer.fps(),
            fps_stats: self.renderer.take_fps_stats(),
            wireframe_enabled: self.renderer.wireframe_enabled(),
            collider_view_enabled: self.renderer.collider_view_enabled(),
            wireframe_overlay_enabled: self.renderer.wireframe_overlay_enabled(),
        };
        self.game
            .update(&self.scene, &self.input, delta, &diagnostics);
        let egui_input = self.egui_state.take_egui_input(&self.window);
        let egui_output = {
            let game = &mut self.game;
            let scene = &self.scene;
            self.egui_context
                .run_ui(egui_input, |ui| game.egui_ui(ui, scene))
        };
        self.egui_state
            .handle_platform_output(&self.window, egui_output.platform_output.clone());
        let viewport_rect = self.game.egui_viewport_rect();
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
        self.renderer.render_with_egui_and_viewport(
            &self.scene,
            &self.egui_context,
            egui_output,
            viewport_rect,
        )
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
            let silent_success = matches!(&command, EditorCommand::PrepareSceneAssets);
            let (message, result, changes_scene) = match command {
                EditorCommand::PrepareSceneAssets => {
                    #[cfg(not(target_arch = "wasm32"))]
                    let result = pollster::block_on(self.scene.prepare_assets(&self.renderer))
                        .map_err(|error| error.to_string());

                    #[cfg(target_arch = "wasm32")]
                    let result: Result<(), String> = Err(
                        "Preparing editor scene assets is unavailable in the browser".to_owned(),
                    );

                    ("Scene assets prepared".to_string(), result, false)
                }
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
                EditorCommand::SaveSceneExcludingRoots {
                    path,
                    excluded_roots,
                } => (
                    "Scene saved".to_string(),
                    self.scene
                        .save_excluding_roots(path, &excluded_roots)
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
                                            "Could not restore a preserved editor object"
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
                EditorCommand::RestoreScene {
                    serialized,
                    preserved_roots,
                } => {
                    #[cfg(not(target_arch = "wasm32"))]
                    let result = pollster::block_on(self.scene.restore_from_ron(
                        &serialized,
                        &self.renderer,
                        preserved_roots,
                    ))
                    .map_err(|error| error.to_string());

                    #[cfg(target_arch = "wasm32")]
                    let result: Result<(), String> = Err(
                        "Restoring editor scene snapshots is unavailable in the browser"
                            .to_string(),
                    );

                    if result.is_ok() {
                        self.physics_2d = PhysicsWorld2D::new();
                        self.physics_3d = PhysicsWorld3D::new();
                        self.fixed_accumulator = Duration::ZERO;
                    }
                    ("Scene restored".to_string(), result, true)
                }
                EditorCommand::CreateObject {
                    mut parent,
                    name,
                    kind,
                    position,
                } => {
                    let object = parent.create_object(name);
                    match kind {
                        EditorObjectKind::Empty => {}
                        EditorObjectKind::Cube => {
                            let mut transform = Transform3D::new();
                            transform.override_position(position);
                            object.add_component(transform);
                            object.add_component(Mesh3D::cube(Vector3::new(1.0, 1.0, 1.0)));
                        }
                        EditorObjectKind::Sphere => {
                            let mut transform = Transform3D::new();
                            transform.override_position(position);
                            object.add_component(transform);
                            object.add_component(Mesh3D::sphere(0.5));
                        }
                    }
                    self.game.editor_object_created(&object);
                    ("Object created".to_string(), Ok(()), true)
                }
                EditorCommand::CreateRootObject { name } => {
                    let object = self.scene.create_object(name);
                    self.game.editor_object_created(&object);
                    ("Root object created".to_string(), Ok(()), true)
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
                EditorCommand::RenameObject { object, name } => {
                    if name.trim().is_empty() {
                        (
                            "Object renamed".to_string(),
                            Err("Object name cannot be empty".to_owned()),
                            true,
                        )
                    } else {
                        object.set_name(name);
                        ("Object renamed".to_string(), Ok(()), true)
                    }
                }
                EditorCommand::AddComponent {
                    object,
                    name,
                    component,
                } => {
                    let status = object.add_boxed_component(component);
                    (format!("{name}: {status}"), Ok(()), true)
                }
                EditorCommand::RemoveComponent {
                    object,
                    component_type,
                } => {
                    let name = component_type.name();
                    let result = if object.remove_component_type(component_type) {
                        Ok(())
                    } else {
                        Err(format!("Object does not have component {name}"))
                    };
                    (format!("Removed component {name}"), result, true)
                }
                EditorCommand::LoadMeshAsset { object, asset_path } => {
                    let result = self.load_mesh_asset(&object, asset_path);
                    ("Mesh loaded".to_string(), result, true)
                }
                EditorCommand::InstantiatePrefab {
                    mut parent,
                    prefab_path,
                } => {
                    #[cfg(not(target_arch = "wasm32"))]
                    let result = pollster::block_on(self.scene.instantiate_prefab(
                        &mut parent,
                        prefab_path,
                        &self.renderer,
                    ))
                    .map(|instance| self.game.editor_object_created(&instance))
                    .map_err(|error| error.to_string());

                    #[cfg(target_arch = "wasm32")]
                    let result: Result<(), String> = Err(
                        "Instantiating local prefab assets is unavailable in the browser"
                            .to_owned(),
                    );

                    ("Prefab instantiated".to_string(), result, true)
                }
                EditorCommand::ReparentObject { object, new_parent } => {
                    let result = if self.scene.reparent_object(&object, new_parent.as_ref()) {
                        Ok(())
                    } else {
                        Err("The object cannot be moved to that location".to_owned())
                    };
                    ("Object reparented".to_string(), result, true)
                }
                EditorCommand::ToggleRenderMode(mode) => {
                    match mode {
                        RenderMode::Wireframe => self
                            .renderer
                            .set_wireframe_enabled(!self.renderer.wireframe_enabled()),
                        RenderMode::ColliderView => self
                            .renderer
                            .set_collider_view_enabled(!self.renderer.collider_view_enabled()),
                        RenderMode::WireframeOverlay => {
                            self.renderer.set_wireframe_overlay_enabled(
                                !self.renderer.wireframe_overlay_enabled(),
                            )
                        }
                    }
                    ("Render mode updated".to_string(), Ok(()), false)
                }
                EditorCommand::SetChunkSizes {
                    chunk_size_2d,
                    chunk_size_3d,
                } => {
                    core::transform::set_chunk_sizes(chunk_size_2d, chunk_size_3d);
                    for object in self.scene.descendants() {
                        if let Some(mut transform) = object.get_component_mut::<Transform2D>() {
                            transform.set_chunk_size(chunk_size_2d);
                        }
                        if let Some(mut transform) = object.get_component_mut::<Transform3D>() {
                            transform.set_chunk_size(chunk_size_3d);
                        }
                    }
                    ("Game settings updated".to_string(), Ok(()), true)
                }
            };
            if changes_scene && result.is_ok() {
                scene_changed = true;
            }
            if let Err(error) = &result {
                log::error!("{message}: {error}");
            }
            if !silent_success || result.is_err() {
                self.game.editor_command_result(&message, result);
            }
        }
        if scene_changed {
            self.game.scene_changed(&self.scene);
        }
    }

    fn load_mesh_asset(
        &mut self,
        object: &crate::core::scene::Object,
        asset_path: String,
    ) -> Result<(), String> {
        #[cfg(target_arch = "wasm32")]
        {
            let _ = (object, asset_path);
            return Err(
                "Loading meshes from the local filesystem is unavailable in the browser".to_owned(),
            );
        }

        #[cfg(not(target_arch = "wasm32"))]
        {
            if !self
                .scene
                .descendants()
                .any(|candidate| candidate.is_same_object(object))
            {
                return Err("The target object is not in the active scene".to_owned());
            }

            let mesh_template = Mesh3D::from_asset(asset_path.clone());
            if !object.is_component_compatible(&mesh_template) {
                return Err(
                    "The target object has components incompatible with a 3D mesh".to_owned(),
                );
            }
            let needs_transform = object.get_component::<Transform3D>().is_none();
            if needs_transform && !object.is_component_compatible(&Transform3D::new()) {
                return Err("The target object cannot accept a 3D transform".to_owned());
            }

            let model = pollster::block_on(self.renderer.load_model(&asset_path))
                .map_err(|error| format!("Could not load mesh '{asset_path}': {error}"))?;
            let materials = object
                .get_component::<Mesh3D>()
                .map(|mesh| {
                    mesh.material_slots()
                        .iter()
                        .flatten()
                        .cloned()
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            for material in materials {
                pollster::block_on(self.renderer.load_material_asset(&material))
                    .map_err(|error| format!("Could not load mesh material: {error}"))?;
            }

            if needs_transform {
                object.add_component(Transform3D::new());
            }
            if let Some(mut mesh) = object.get_component_mut::<Mesh3D>() {
                mesh.set_model_path(Some(asset_path));
                mesh.set_model(model);
            } else {
                let mut mesh = Mesh3D::from_asset(asset_path);
                mesh.set_model(model);
                object.add_component(mesh);
            }
            Ok(())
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
        let egui_response = state.egui_state.on_window_event(&state.window, &event);
        if !egui_response.consumed {
            state.input.process_window_event(&event);
        }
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
