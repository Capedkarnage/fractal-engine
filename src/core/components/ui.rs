use egui::Ui;
use serde::{Deserialize, Serialize};
use std::{
    any::Any,
    cell::RefCell,
    collections::HashMap,
    path::{Component as PathComponent, Path, PathBuf},
    rc::Rc,
};

use crate::core::scene::{Component, ComponentField, Object};
use crate::{core::scene::Scene, theme::LIGHTACCENT};

mod asset_deletion;
pub(crate) mod component_properties;
mod script_tools;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DockPanelKind {
    Top,
    Left,
    Right,
    Bottom,
    Central,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum EguiAnchor {
    #[default]
    TopLeft,
    TopCenter,
    TopRight,
    CenterLeft,
    Center,
    CenterRight,
    BottomLeft,
    BottomCenter,
    BottomRight,
}

impl EguiAnchor {
    fn alignment(self) -> egui::Align2 {
        match self {
            Self::TopLeft => egui::Align2::LEFT_TOP,
            Self::TopCenter => egui::Align2::CENTER_TOP,
            Self::TopRight => egui::Align2::RIGHT_TOP,
            Self::CenterLeft => egui::Align2::LEFT_CENTER,
            Self::Center => egui::Align2::CENTER_CENTER,
            Self::CenterRight => egui::Align2::RIGHT_CENTER,
            Self::BottomLeft => egui::Align2::LEFT_BOTTOM,
            Self::BottomCenter => egui::Align2::CENTER_BOTTOM,
            Self::BottomRight => egui::Align2::RIGHT_BOTTOM,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct EguiPosition {
    pub anchor: EguiAnchor,
    pub offset: [f32; 2],
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum EguiWidgetKind {
    Panel {
        title: String,
    },
    Vertical,
    Horizontal,
    ScrollArea,
    Grid {
        columns: usize,
    },
    Label {
        text: String,
    },
    Button {
        text: String,
    },
    ToggleButton {
        text: String,
        selected: bool,
    },
    MenuButton {
        text: String,
    },
    TextInput {
        text: String,
        hint: String,
    },
    Separator,
    EditorRoot,
    DockPanel {
        position: DockPanelKind,
    },
    Viewport {
        width: f32,
        height: f32,
    },
    Toolbar,
    SceneTree {
        create_child_for: Option<usize>,
        delete_object: Option<usize>,
    },
    FileExplorer {
        current_directory: String,
    },
    Inspector,
    Console {
        lines: Vec<String>,
        #[serde(default)]
        fps: f32,
        #[serde(default)]
        min_fps: f32,
        #[serde(default)]
        max_fps: f32,
        #[serde(default)]
        average_fps: f32,
        #[serde(default)]
        frame_time_ms: f32,
        #[serde(default)]
        min_frame_time_ms: f32,
        #[serde(default)]
        max_frame_time_ms: f32,
        #[serde(default)]
        average_frame_time_ms: f32,
    },
    ComponentPicker {
        options: Vec<String>,
        search: String,
        selected_component: Option<String>,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ConsolePerformance {
    pub fps: f32,
    pub min_fps: f32,
    pub max_fps: f32,
    pub average_fps: f32,
    pub frame_time_ms: f32,
    pub min_frame_time_ms: f32,
    pub max_frame_time_ms: f32,
    pub average_frame_time_ms: f32,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EditorPanelLayout {
    pub toolbar: Option<f32>,
    pub inspector: Option<f32>,
    pub hierarchy: Option<f32>,
    pub assets: Option<f32>,
    pub console: Option<f32>,
}

impl EditorPanelLayout {
    pub fn is_valid(&self) -> bool {
        [
            self.toolbar,
            self.inspector,
            self.hierarchy,
            self.assets,
            self.console,
        ]
        .into_iter()
        .flatten()
        .all(|size| size.is_finite() && size > 0.0)
    }
}

fn editor_layout_id() -> egui::Id {
    egui::Id::unique("fractal.editor.panel-layout")
}

pub fn set_editor_panel_layout(context: &egui::Context, layout: EditorPanelLayout) {
    context.data_mut(|data| data.insert_temp(editor_layout_id(), layout));
}

pub fn editor_panel_layout(context: &egui::Context) -> Option<EditorPanelLayout> {
    context.data(|data| data.get_temp(editor_layout_id()))
}

fn update_editor_panel_size(context: &egui::Context, panel: &str, size: f32) {
    if !size.is_finite() || size <= 0.0 {
        return;
    }
    context.data_mut(|data| {
        if let Some(mut layout) = data.get_temp::<EditorPanelLayout>(editor_layout_id()) {
            match panel {
                "Toolbar" => layout.toolbar = Some(size),
                "Inspector Panel" => layout.inspector = Some(size),
                "Hierarchy" => layout.hierarchy = Some(size),
                "Asset Browser" => layout.assets = Some(size),
                "Status Panel" => layout.console = Some(size),
                _ => return,
            }
            data.insert_temp(editor_layout_id(), layout);
        }
    });
}

#[derive(Clone, Default)]
pub(crate) struct ViewportUiFrame {
    pub textures: HashMap<usize, egui::TextureId>,
    pub rects: HashMap<usize, egui::Rect>,
    pub sources: HashMap<usize, usize>,
    pub taa_surface_size: Option<[u32; 2]>,
}

fn viewport_frame_id() -> egui::Id {
    egui::Id::unique("engine.viewport_ui_frame")
}

pub(crate) fn set_viewport_ui_frame(context: &egui::Context, frame: ViewportUiFrame) {
    context.data_mut(|data| data.insert_temp(viewport_frame_id(), frame));
}

pub(crate) fn viewport_ui_frame(context: &egui::Context) -> ViewportUiFrame {
    context
        .data(|data| data.get_temp(viewport_frame_id()))
        .unwrap_or_default()
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EguiWidget {
    kind: EguiWidgetKind,
    #[serde(default)]
    position: Option<EguiPosition>,
    #[serde(default)]
    size: Option<[f32; 2]>,
    #[serde(default)]
    excluded_root_names: Vec<String>,
    #[serde(default)]
    component_options: Vec<String>,
    #[serde(default)]
    component_search: String,
    #[serde(default)]
    component_menu_open: bool,
    #[serde(skip)]
    pending_create_root: bool,
    #[serde(skip)]
    scene_tree_title: String,
    #[serde(skip)]
    scene_tree_can_go_back: bool,
    #[serde(skip)]
    pending_scene_back: bool,
    #[serde(skip)]
    pending_selected_component: Option<String>,
    #[serde(skip)]
    pending_rename: Option<(usize, String)>,
    #[serde(skip)]
    rename_edit_identity: Option<usize>,
    #[serde(skip)]
    rename_edit_value: String,
    #[serde(skip)]
    rename_edit_dirty: bool,
    #[serde(skip)]
    rename_focus_requested: bool,
    #[serde(skip)]
    pending_remove_component: Option<String>,
    #[serde(skip)]
    pending_reparent: Option<(usize, Option<usize>)>,
    #[serde(skip)]
    pending_scene_drop: Option<(String, usize)>,
    #[serde(skip)]
    pending_make_local: Option<usize>,
    #[serde(skip)]
    pending_open_linked: Option<String>,
    #[serde(skip)]
    pending_save_object: Option<(usize, String)>,
    #[serde(skip)]
    pending_mesh_asset: Option<String>,
    #[serde(skip)]
    pending_prefab_asset: Option<String>,
    #[serde(skip)]
    pending_main_scene: Option<String>,
    #[serde(skip)]
    pending_open_scene: Option<String>,
    #[serde(skip)]
    asset_search: String,
    #[serde(skip)]
    asset_selection: Vec<PathBuf>,
    #[serde(skip)]
    asset_selection_anchor: Option<PathBuf>,
    #[serde(skip)]
    asset_browser_focused: bool,
    #[serde(skip)]
    asset_delete: Option<asset_deletion::DeleteRequest>,
    #[serde(skip)]
    asset_delete_status: String,
    #[serde(skip)]
    asset_filter: AssetFilter,
    #[serde(skip)]
    pending_asset_rename: Option<(PathBuf, String)>,
    #[serde(skip)]
    asset_rename_error: Option<String>,
    #[serde(skip)]
    pending_asset_refresh: bool,
    #[serde(skip)]
    console_collapsed: bool,
    #[serde(skip)]
    script_tools: script_tools::ScriptToolsHandle,
}

impl EguiWidget {
    pub fn panel(title: impl Into<String>) -> Self {
        Self::new(EguiWidgetKind::Panel {
            title: title.into(),
        })
    }

    pub fn vertical() -> Self {
        Self::new(EguiWidgetKind::Vertical)
    }

    pub fn horizontal() -> Self {
        Self::new(EguiWidgetKind::Horizontal)
    }

    pub fn scroll_area() -> Self {
        Self::new(EguiWidgetKind::ScrollArea)
    }

    pub fn grid(columns: usize) -> Self {
        Self::new(EguiWidgetKind::Grid { columns })
    }

    pub fn label(text: impl Into<String>) -> Self {
        Self::new(EguiWidgetKind::Label { text: text.into() })
    }

    pub fn button(text: impl Into<String>) -> Self {
        Self::new(EguiWidgetKind::Button { text: text.into() })
    }

    pub fn toggle_button(text: impl Into<String>, selected: bool) -> Self {
        Self::new(EguiWidgetKind::ToggleButton {
            text: text.into(),
            selected,
        })
    }

    pub fn menu_button(text: impl Into<String>) -> Self {
        Self::new(EguiWidgetKind::MenuButton { text: text.into() })
    }

    pub fn text_input(hint: impl Into<String>) -> Self {
        Self::new(EguiWidgetKind::TextInput {
            text: String::new(),
            hint: hint.into(),
        })
    }

    pub fn separator() -> Self {
        Self::new(EguiWidgetKind::Separator)
    }

    pub fn editor_root() -> Self {
        Self::new(EguiWidgetKind::EditorRoot)
    }

    pub fn dock_panel(position: DockPanelKind) -> Self {
        Self::new(EguiWidgetKind::DockPanel { position })
    }

    /// Displays the viewport on the same object, filling the available space by default.
    pub fn viewport() -> Self {
        Self::new(EguiWidgetKind::Viewport {
            width: 0.0,
            height: 0.0,
        })
    }

    pub fn toolbar() -> Self {
        Self::new(EguiWidgetKind::Toolbar)
    }

    pub fn scene_tree() -> Self {
        Self::scene_tree_excluding_roots(Vec::new())
    }

    pub fn scene_tree_excluding_roots(excluded_root_names: Vec<String>) -> Self {
        let mut widget = Self::new(EguiWidgetKind::SceneTree {
            create_child_for: None,
            delete_object: None,
        });
        widget.excluded_root_names = excluded_root_names;
        widget
    }

    pub fn file_explorer() -> Self {
        Self::new(EguiWidgetKind::FileExplorer {
            current_directory: String::new(),
        })
    }

    pub fn inspector() -> Self {
        Self::new(EguiWidgetKind::Inspector)
    }

    pub fn set_component_options(&mut self, options: Vec<String>) {
        self.component_options = options;
    }

    pub fn component_options(&self) -> &[String] {
        &self.component_options
    }

    pub fn excluded_root_names(&self) -> &[String] {
        &self.excluded_root_names
    }

    pub fn set_excluded_root_names(&mut self, names: Vec<String>) {
        self.excluded_root_names = names;
    }

    pub fn set_toggle_button_selected(&mut self, selected: bool) {
        if let EguiWidgetKind::ToggleButton {
            selected: current, ..
        } = &mut self.kind
        {
            *current = selected;
        }
    }

    pub fn set_console_fps(&mut self, fps: f32) {
        if let EguiWidgetKind::Console { fps: current, .. } = &mut self.kind
            && fps.is_finite()
        {
            *current = fps.max(0.0);
        }
    }

    pub fn set_console_performance(&mut self, performance: ConsolePerformance) {
        if let EguiWidgetKind::Console {
            fps,
            min_fps,
            max_fps,
            average_fps,
            frame_time_ms,
            min_frame_time_ms,
            max_frame_time_ms,
            average_frame_time_ms,
            ..
        } = &mut self.kind
        {
            *fps = valid_nonnegative(performance.fps);
            *min_fps = valid_nonnegative(performance.min_fps);
            *max_fps = valid_nonnegative(performance.max_fps);
            *average_fps = valid_nonnegative(performance.average_fps);
            *frame_time_ms = valid_nonnegative(performance.frame_time_ms);
            *min_frame_time_ms = valid_nonnegative(performance.min_frame_time_ms);
            *max_frame_time_ms = valid_nonnegative(performance.max_frame_time_ms);
            *average_frame_time_ms = valid_nonnegative(performance.average_frame_time_ms);
        }
    }

    pub fn console() -> Self {
        Self::new(EguiWidgetKind::Console {
            lines: Vec::new(),
            fps: 0.0,
            min_fps: 0.0,
            max_fps: 0.0,
            average_fps: 0.0,
            frame_time_ms: 0.0,
            min_frame_time_ms: 0.0,
            max_frame_time_ms: 0.0,
            average_frame_time_ms: 0.0,
        })
    }

    pub fn component_picker(options: Vec<String>) -> Self {
        Self::new(EguiWidgetKind::ComponentPicker {
            options,
            search: String::new(),
            selected_component: None,
        })
    }

    pub fn kind(&self) -> &EguiWidgetKind {
        &self.kind
    }

    pub fn kind_mut(&mut self) -> &mut EguiWidgetKind {
        &mut self.kind
    }

    pub fn position(&self) -> Option<EguiPosition> {
        self.position
    }

    pub fn set_position(&mut self, position: Option<EguiPosition>) {
        self.position = position;
    }

    pub fn size(&self) -> Option<[f32; 2]> {
        self.size
    }

    pub fn set_size(&mut self, size: Option<[f32; 2]>) {
        self.size =
            size.map(|[width, height]| [valid_nonnegative(width), valid_nonnegative(height)]);
    }

    pub fn text_value(&self) -> Option<&str> {
        match &self.kind {
            EguiWidgetKind::TextInput { text, .. } => Some(text),
            _ => None,
        }
    }

    pub fn set_label_text(&mut self, text: impl Into<String>) {
        if let EguiWidgetKind::Label { text: label } = &mut self.kind {
            *label = text.into();
        }
    }

    pub fn take_create_child_request(&mut self) -> Option<usize> {
        match &mut self.kind {
            EguiWidgetKind::SceneTree {
                create_child_for, ..
            } => create_child_for.take(),
            _ => None,
        }
    }

    pub fn take_create_root_request(&mut self) -> bool {
        std::mem::replace(&mut self.pending_create_root, false)
    }

    pub fn set_scene_tree_header(&mut self, title: impl Into<String>, can_go_back: bool) {
        self.scene_tree_title = title.into();
        self.scene_tree_can_go_back = can_go_back;
    }

    pub fn take_scene_back_request(&mut self) -> bool {
        std::mem::take(&mut self.pending_scene_back)
    }

    pub fn take_delete_object_request(&mut self) -> Option<usize> {
        match &mut self.kind {
            EguiWidgetKind::SceneTree { delete_object, .. } => delete_object.take(),
            _ => None,
        }
    }

    pub fn take_reparent_request(&mut self) -> Option<(usize, Option<usize>)> {
        self.pending_reparent.take()
    }

    pub fn take_scene_drop_request(&mut self) -> Option<(String, usize)> {
        self.pending_scene_drop.take()
    }

    pub fn take_make_local_request(&mut self) -> Option<usize> {
        self.pending_make_local.take()
    }

    pub fn take_open_linked_request(&mut self) -> Option<String> {
        self.pending_open_linked.take()
    }

    pub fn take_save_object_request(&mut self) -> Option<(usize, String)> {
        self.pending_save_object.take()
    }

    pub fn take_mesh_asset_request(&mut self) -> Option<String> {
        self.pending_mesh_asset.take()
    }

    pub fn take_prefab_asset_request(&mut self) -> Option<String> {
        self.pending_prefab_asset.take()
    }

    pub fn take_main_scene_request(&mut self) -> Option<String> {
        self.pending_main_scene.take()
    }

    pub fn take_open_scene_request(&mut self) -> Option<String> {
        self.pending_open_scene.take()
    }

    pub fn take_asset_refresh_request(&mut self) -> bool {
        std::mem::replace(&mut self.pending_asset_refresh, false)
    }

    pub fn take_selected_component(&mut self) -> Option<String> {
        match &mut self.kind {
            EguiWidgetKind::ComponentPicker {
                selected_component, ..
            } => selected_component.take(),
            _ => self.pending_selected_component.take(),
        }
    }

    pub fn take_rename_object_request(&mut self) -> Option<(usize, String)> {
        self.pending_rename.take()
    }

    pub fn request_rename_focus(&mut self) {
        self.rename_focus_requested = true;
    }

    pub fn commit_pending_rename(&mut self) {
        if self.rename_edit_dirty
            && let Some(identity) = self.rename_edit_identity
        {
            self.pending_rename = Some((identity, self.rename_edit_value.clone()));
            self.rename_edit_dirty = false;
        }
    }

    pub fn has_pending_rename(&self, scene: &Scene) -> bool {
        let pending = self
            .pending_rename
            .as_ref()
            .map(|(identity, name)| (*identity, name.as_str()))
            .or_else(|| {
                if self.rename_edit_dirty {
                    self.rename_edit_identity
                        .map(|identity| (identity, self.rename_edit_value.as_str()))
                } else {
                    None
                }
            });
        pending.is_some_and(|(identity, name)| {
            scene
                .find_object_by_identity(identity)
                .is_some_and(|object| object.name() != name)
        })
    }

    pub fn asset_browser_has_focus(&self) -> bool {
        self.asset_browser_focused
    }

    pub fn asset_filter(&self) -> AssetFilter {
        self.asset_filter
    }

    pub fn set_asset_filter(&mut self, filter: AssetFilter) {
        self.asset_filter = filter;
    }

    pub fn console_collapsed(&self) -> bool {
        self.console_collapsed
    }

    pub fn set_console_collapsed(&mut self, collapsed: bool) {
        self.console_collapsed = collapsed;
    }

    pub fn asset_delete_dialog_open(&self) -> bool {
        self.asset_delete.is_some()
    }

    pub fn request_asset_delete(&mut self, permanent: bool) {
        if !self.asset_selection.is_empty() && self.asset_delete.is_none() {
            self.asset_delete = Some(asset_deletion::DeleteRequest {
                paths: self.asset_selection.clone(),
                permanent,
            });
        }
    }

    pub fn take_remove_component_request(&mut self) -> Option<String> {
        self.pending_remove_component.take()
    }

    pub fn push_console_line(&mut self, line: impl Into<String>) {
        if let EguiWidgetKind::Console { lines, .. } = &mut self.kind {
            let line = line.into();
            lines.extend(line.lines().map(str::to_owned));
            if lines.len() > 500 {
                lines.drain(..lines.len() - 500);
            }
        }
    }

    fn new(kind: EguiWidgetKind) -> Self {
        Self {
            kind,
            position: None,
            size: None,
            excluded_root_names: Vec::new(),
            component_options: Vec::new(),
            component_search: String::new(),
            component_menu_open: false,
            pending_create_root: false,
            scene_tree_title: String::new(),
            scene_tree_can_go_back: false,
            pending_scene_back: false,
            pending_selected_component: None,
            pending_rename: None,
            rename_edit_identity: None,
            rename_edit_value: String::new(),
            rename_edit_dirty: false,
            rename_focus_requested: false,
            pending_remove_component: None,
            pending_reparent: None,
            pending_scene_drop: None,
            pending_make_local: None,
            pending_open_linked: None,
            pending_save_object: None,
            pending_mesh_asset: None,
            pending_prefab_asset: None,
            pending_main_scene: None,
            pending_open_scene: None,
            asset_search: String::new(),
            asset_selection: Vec::new(),
            asset_selection_anchor: None,
            asset_browser_focused: false,
            asset_delete: None,
            asset_delete_status: String::new(),
            asset_filter: AssetFilter::default(),
            pending_asset_refresh: false,
            pending_asset_rename: None,
            asset_rename_error: None,
            console_collapsed: false,
            script_tools: Rc::new(RefCell::new(script_tools::ScriptTools::default())),
        }
    }
}

#[typetag::serde(name = "engine.egui_widget")]
impl Component for EguiWidget {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn editor_fields(&mut self) -> Vec<ComponentField<'_>> {
        vec![ComponentField::custom("Widget", |ui| {
            component_properties::draw_egui_widget(ui, self, 0);
        })]
    }
}

const SCENE_UI_SCOPE: &str = "fractal_scene_ui_scope";

#[derive(Clone)]
struct SceneUiScope {
    bounds: egui::Rect,
    menus: Vec<egui::Id>,
}

pub(crate) fn scene_ui_scope(bounds: egui::Rect) -> egui::UiStackInfo {
    egui::UiStackInfo::default().with_tag_value(
        SCENE_UI_SCOPE,
        SceneUiScope {
            bounds,
            menus: Vec::new(),
        },
    )
}

fn current_scene_ui_scope(ui: &Ui) -> Option<SceneUiScope> {
    ui.stack().iter().find_map(|stack| {
        stack
            .tags()
            .get_downcast::<SceneUiScope>(SCENE_UI_SCOPE)
            .cloned()
    })
}

fn close_scene_menus(ui: &Ui) {
    if let Some(scope) = current_scene_ui_scope(ui) {
        ui.ctx().data_mut(|data| {
            for id in scope.menus {
                data.insert_temp(id, false);
            }
        });
    }
}

fn scene_menu(
    ui: &mut Ui,
    text: &str,
    size: egui::Vec2,
    mut scope: SceneUiScope,
    add_contents: impl FnOnce(&mut Ui),
) {
    let response = ui.add(egui::Button::new(text).min_size(size));
    let id = response.id.with("scene menu");
    let mut open = ui
        .ctx()
        .data(|data| data.get_temp::<bool>(id).unwrap_or(false));
    if response.clicked() {
        open = !open;
        ui.ctx().data_mut(|data| data.insert_temp(id, open));
    }
    if !open {
        return;
    }

    let descendants_id = id.with("descendant menu rects");
    ui.ctx()
        .data_mut(|data| data.insert_temp(descendants_id, Vec::<egui::Rect>::new()));
    let ancestors = scope.menus.clone();
    scope.menus.push(id);
    let bounds = scope.bounds;
    let area = egui::Area::new(id)
        .order(egui::Order::Foreground)
        .fixed_pos(response.rect.left_bottom())
        .constrain_to(bounds)
        .show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.scope_builder(
                    egui::UiBuilder::new().ui_stack_info(
                        egui::UiStackInfo::new(egui::UiKind::Menu)
                            .with_tag_value(SCENE_UI_SCOPE, scope),
                    ),
                    add_contents,
                );
            });
        });
    ui.ctx().data_mut(|data| {
        for ancestor in ancestors {
            data.get_temp_mut_or_default::<Vec<egui::Rect>>(ancestor.with("descendant menu rects"))
                .push(area.response.rect);
        }
    });
    let descendants = ui.ctx().data(|data| {
        data.get_temp::<Vec<egui::Rect>>(descendants_id)
            .unwrap_or_default()
    });
    let clicked_outside = ui.input(|input| {
        input.pointer.any_pressed()
            && input.pointer.interact_pos().is_some_and(|pos| {
                !response.rect.contains(pos)
                    && !area.response.rect.contains(pos)
                    && !descendants.iter().any(|rect| rect.contains(pos))
            })
    });
    if clicked_outside || ui.input(|input| input.key_pressed(egui::Key::Escape)) {
        ui.ctx().data_mut(|data| data.insert_temp(id, false));
    }
}

pub(crate) fn draw_object(
    ui: &mut Ui,
    object: &Object,
    scene: &Scene,
    selected: &mut Option<Object>,
    tree_root: Option<&Object>,
    viewport_rect: &mut Option<egui::Rect>,
) {
    let position = object
        .get_component::<EguiWidget>()
        .and_then(|widget| widget.position());
    if let Some((position, scope)) = position.zip(current_scene_ui_scope(ui)) {
        let size_id = ui.make_persistent_id(("positioned widget size", object.identity()));
        let size = ui
            .ctx()
            .data(|data| data.get_temp::<egui::Vec2>(size_id).unwrap_or_default());
        let anchor = position.anchor.alignment();
        let point =
            anchor.pos_in_rect(&scope.bounds) + egui::vec2(position.offset[0], position.offset[1]);
        let origin = anchor
            .anchor_rect(egui::Rect::from_min_size(point, size))
            .min;
        let mut positioned_ui = ui.new_child(
            egui::UiBuilder::new()
                .id_salt(("positioned widget", object.identity()))
                .max_rect(egui::Rect::from_min_size(origin, scope.bounds.size()))
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        positioned_ui.shrink_clip_rect(scope.bounds);
        draw_sized_object_contents(
            &mut positioned_ui,
            object,
            scene,
            selected,
            tree_root,
            viewport_rect,
        );
        let measured = positioned_ui.min_rect().size();
        if measured != size {
            ui.ctx()
                .data_mut(|data| data.insert_temp(size_id, measured));
            ui.ctx().request_repaint();
        }
    } else {
        draw_sized_object_contents(ui, object, scene, selected, tree_root, viewport_rect);
    }
}

fn draw_sized_object_contents(
    ui: &mut Ui,
    object: &Object,
    scene: &Scene,
    selected: &mut Option<Object>,
    tree_root: Option<&Object>,
    viewport_rect: &mut Option<egui::Rect>,
) {
    let size = object
        .get_component::<EguiWidget>()
        .and_then(|widget| widget.size());
    if let Some([width, height]) = size {
        let width = valid_nonnegative(width);
        let height = valid_nonnegative(height);
        let available = ui.available_size_before_wrap();
        let bounds = egui::Rect::from_min_size(
            ui.next_widget_position(),
            egui::vec2(
                if width > 0.0 { width } else { available.x },
                if height > 0.0 { height } else { available.y },
            ),
        );
        ui.scope_builder(egui::UiBuilder::new().max_rect(bounds), |ui| {
            if width > 0.0 {
                ui.set_min_width(width);
                ui.set_max_width(width);
            }
            if height > 0.0 {
                ui.set_min_height(height);
                ui.set_max_height(height);
            }
            ui.shrink_clip_rect(bounds);
            draw_object_contents(ui, object, scene, selected, tree_root, viewport_rect);
        });
    } else {
        draw_object_contents(ui, object, scene, selected, tree_root, viewport_rect);
    }
}

fn draw_object_contents(
    ui: &mut Ui,
    object: &Object,
    scene: &Scene,
    selected: &mut Option<Object>,
    tree_root: Option<&Object>,
    viewport_rect: &mut Option<egui::Rect>,
) {
    let active_targets_id = egui::Id::unique("engine.active_viewport_targets");
    if ui.ctx().data(|data| {
        data.get_temp::<std::collections::HashSet<usize>>(active_targets_id)
            .is_some_and(|targets| targets.contains(&object.identity()))
    }) {
        return;
    }
    let widget = object
        .get_component::<EguiWidget>()
        .map(|widget| widget.kind().clone());
    if object
        .component_status::<crate::core::components::viewport::Viewport>()
        .is_some()
        && !matches!(&widget, Some(EguiWidgetKind::Viewport { .. }))
    {
        let target = object
            .get_component::<crate::core::components::viewport::Viewport>()
            .and_then(|viewport| viewport.target().and_then(|target| target.resolve(object)));
        if let Some(target) = target
            && object
                .descendants()
                .any(|child| child.is_same_object(&target))
        {
            draw_object(ui, &target, scene, selected, tree_root, viewport_rect);
        }
        return;
    }
    let children = object.children().collect::<Vec<_>>();

    match widget {
        Some(EguiWidgetKind::Panel { title }) => {
            ui.group(|ui| {
                ui.heading(title);
                draw_children(ui, &children, scene, selected, tree_root, viewport_rect);
            });
        }
        Some(EguiWidgetKind::Vertical) => {
            ui.vertical(|ui| {
                draw_children(ui, &children, scene, selected, tree_root, viewport_rect)
            });
        }
        Some(EguiWidgetKind::Horizontal) => {
            ui.horizontal_wrapped(|ui| {
                draw_children(ui, &children, scene, selected, tree_root, viewport_rect)
            });
        }
        Some(EguiWidgetKind::ScrollArea) => {
            egui::ScrollArea::vertical()
                .id_salt(object.identity())
                .show(ui, |ui| {
                    draw_children(ui, &children, scene, selected, tree_root, viewport_rect)
                });
        }
        Some(EguiWidgetKind::Grid { columns }) => {
            let columns = columns.max(1);
            egui::Grid::new(ui.make_persistent_id(object.identity()))
                .num_columns(columns)
                .show(ui, |ui| {
                    for (index, child) in children.iter().enumerate() {
                        draw_object(ui, child, scene, selected, tree_root, viewport_rect);
                        if (index + 1) % columns == 0 && index + 1 < children.len() {
                            ui.end_row();
                        }
                    }
                });
        }
        Some(EguiWidgetKind::Label { text }) => {
            if let Some(size) = object
                .get_component::<EguiWidget>()
                .and_then(|widget| widget.size())
            {
                let natural = ui
                    .painter()
                    .layout_no_wrap(
                        text.clone(),
                        egui::TextStyle::Body.resolve(ui.style()),
                        ui.visuals().text_color(),
                    )
                    .size();
                ui.add_sized(
                    [
                        if size[0] > 0.0 { size[0] } else { natural.x },
                        if size[1] > 0.0 { size[1] } else { natural.y },
                    ],
                    egui::Label::new(text),
                );
            } else {
                ui.label(text);
            }
            draw_children(ui, &children, scene, selected, tree_root, viewport_rect);
        }
        Some(EguiWidgetKind::Button { text }) => {
            let size = object
                .get_component::<EguiWidget>()
                .and_then(|widget| widget.size())
                .unwrap_or_default();
            if ui
                .add(egui::Button::new(text).min_size(egui::vec2(
                    valid_nonnegative(size[0]),
                    valid_nonnegative(size[1]),
                )))
                .clicked()
            {
                object.activated().emit(&());
                close_scene_menus(ui);
            }
            draw_children(ui, &children, scene, selected, tree_root, viewport_rect);
        }
        Some(EguiWidgetKind::ToggleButton {
            text,
            selected: is_selected,
        }) => {
            let size = object
                .get_component::<EguiWidget>()
                .and_then(|widget| widget.size())
                .unwrap_or_default();
            if ui
                .add(
                    egui::Button::selectable(is_selected, text).min_size(egui::vec2(
                        valid_nonnegative(size[0]),
                        valid_nonnegative(size[1]),
                    )),
                )
                .clicked()
            {
                object.activated().emit(&());
                close_scene_menus(ui);
            }
            draw_children(ui, &children, scene, selected, tree_root, viewport_rect);
        }
        Some(EguiWidgetKind::MenuButton { text }) => {
            let size = object
                .get_component::<EguiWidget>()
                .and_then(|widget| widget.size())
                .unwrap_or_default();
            let size = egui::vec2(valid_nonnegative(size[0]), valid_nonnegative(size[1]));
            if let Some(scope) = current_scene_ui_scope(ui) {
                scene_menu(ui, &text, size, scope, |ui| {
                    draw_children(ui, &children, scene, selected, tree_root, viewport_rect)
                });
            } else {
                egui::containers::menu::MenuButton::from_button(
                    egui::Button::new(text).min_size(size),
                )
                .ui(ui, |ui| {
                    draw_children(ui, &children, scene, selected, tree_root, viewport_rect)
                });
            }
        }
        Some(EguiWidgetKind::TextInput { .. }) => {
            if let Some(mut widget) = object.get_component_mut::<EguiWidget>() {
                let size = widget.size.unwrap_or_default();
                let width = widget
                    .size
                    .map_or(140.0, |size| if size[0] > 0.0 { size[0] } else { 140.0 });
                if let EguiWidgetKind::TextInput { text, hint } = widget.kind_mut() {
                    ui.add(
                        egui::TextEdit::singleline(text)
                            .hint_text(hint.as_str())
                            .desired_width(width)
                            .min_size(egui::vec2(
                                valid_nonnegative(size[0]),
                                valid_nonnegative(size[1]),
                            )),
                    );
                }
            }
            draw_children(ui, &children, scene, selected, tree_root, viewport_rect);
        }
        Some(EguiWidgetKind::Separator) => {
            ui.separator();
            draw_children(ui, &children, scene, selected, tree_root, viewport_rect);
        }
        Some(EguiWidgetKind::EditorRoot) => {
            draw_children(ui, &children, scene, selected, tree_root, viewport_rect);
        }
        Some(EguiWidgetKind::Toolbar) => {
            draw_toolbar(ui, &children, scene, selected, tree_root, viewport_rect);
        }
        Some(EguiWidgetKind::DockPanel { position }) => {
            let id = egui::IdSalt::new(object.identity());
            let layout = editor_panel_layout(ui.ctx()).unwrap_or_default();
            match position {
                DockPanelKind::Top => {
                    let mut panel = egui::Panel::top(id).resizable(true);
                    if let Some(size) = layout.toolbar {
                        panel = panel.default_size(size);
                    }
                    let result = panel.show(ui, |ui| {
                        draw_children(ui, &children, scene, selected, tree_root, viewport_rect)
                    });
                    update_editor_panel_size(
                        ui.ctx(),
                        &object.name(),
                        result.response.rect.height(),
                    );
                }
                DockPanelKind::Left => {
                    let result = egui::Panel::left(id)
                        .default_size(layout.inspector.unwrap_or(250.0))
                        .resizable(true)
                        .show(ui, |ui| {
                            egui::ScrollArea::both()
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    draw_children(
                                        ui,
                                        &children,
                                        scene,
                                        selected,
                                        tree_root,
                                        viewport_rect,
                                    )
                                });
                        });
                    update_editor_panel_size(
                        ui.ctx(),
                        &object.name(),
                        result.response.rect.width(),
                    );
                }
                DockPanelKind::Right => {
                    let result = egui::Panel::right(id)
                        .default_size(layout.hierarchy.unwrap_or(260.0))
                        .resizable(true)
                        .show(ui, |ui| {
                            if let [tree, browser] = children.as_slice()
                                && tree.get_component::<EguiWidget>().is_some_and(|widget| {
                                    matches!(widget.kind(), EguiWidgetKind::SceneTree { .. })
                                })
                                && browser.get_component::<EguiWidget>().is_some_and(|widget| {
                                    matches!(widget.kind(), EguiWidgetKind::FileExplorer { .. })
                                })
                            {
                                let assets =
                                    egui::Panel::bottom(("asset_browser", object.identity()))
                                        .default_size(layout.assets.unwrap_or(280.0))
                                        .min_size(120.0)
                                        .resizable(true)
                                        .show(ui, |ui| {
                                            draw_object(
                                                ui,
                                                browser,
                                                scene,
                                                selected,
                                                tree_root,
                                                viewport_rect,
                                            )
                                        });
                                update_editor_panel_size(
                                    ui.ctx(),
                                    "Asset Browser",
                                    assets.response.rect.height(),
                                );
                                draw_object(ui, tree, scene, selected, tree_root, viewport_rect);
                            } else {
                                egui::ScrollArea::vertical()
                                    .auto_shrink([false, false])
                                    .show(ui, |ui| {
                                        draw_children(
                                            ui,
                                            &children,
                                            scene,
                                            selected,
                                            tree_root,
                                            viewport_rect,
                                        )
                                    });
                            }
                        });
                    update_editor_panel_size(
                        ui.ctx(),
                        &object.name(),
                        result.response.rect.width(),
                    );
                }
                DockPanelKind::Bottom => {
                    if let Some((console, remaining)) = children.split_first()
                        && let Some((collapsed, lines, performance)) =
                            console.get_component::<EguiWidget>().and_then(|widget| {
                                if let EguiWidgetKind::Console {
                                    lines,
                                    fps,
                                    min_fps,
                                    max_fps,
                                    average_fps,
                                    frame_time_ms,
                                    min_frame_time_ms,
                                    max_frame_time_ms,
                                    average_frame_time_ms,
                                } = widget.kind()
                                {
                                    Some((
                                        widget.console_collapsed,
                                        lines.clone(),
                                        ConsolePerformance {
                                            fps: *fps,
                                            min_fps: *min_fps,
                                            max_fps: *max_fps,
                                            average_fps: *average_fps,
                                            frame_time_ms: *frame_time_ms,
                                            min_frame_time_ms: *min_frame_time_ms,
                                            max_frame_time_ms: *max_frame_time_ms,
                                            average_frame_time_ms: *average_frame_time_ms,
                                        },
                                    ))
                                } else {
                                    None
                                }
                            })
                    {
                        let panel_id = egui::IdSalt::new((object.identity(), collapsed));
                        let mut panel = egui::Panel::bottom(panel_id)
                            .default_size(layout.console.unwrap_or(180.0))
                            .min_size(64.0)
                            .resizable(!collapsed);
                        if collapsed {
                            panel = panel.exact_size(ui.spacing().interact_size.y + 12.0);
                        }
                        let result = panel.show(ui, |ui| {
                            ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                                ui.horizontal(|ui| {
                                    if collapsed
                                        && ui
                                            .small_button("+")
                                            .on_hover_text("Expand console")
                                            .clicked()
                                        && let Some(mut widget) =
                                            console.get_component_mut::<EguiWidget>()
                                    {
                                        widget.console_collapsed = false;
                                    }
                                    let status_width = (ui.available_width() - 230.0).max(0.0);
                                    ui.allocate_ui_with_layout(
                                        egui::vec2(status_width, ui.spacing().interact_size.y),
                                        egui::Layout::left_to_right(egui::Align::Center),
                                        |ui| {
                                            ui.shrink_clip_rect(ui.max_rect());
                                            for child in remaining {
                                                draw_object(
                                                    ui,
                                                    child,
                                                    scene,
                                                    selected,
                                                    tree_root,
                                                    viewport_rect,
                                                );
                                            }
                                        },
                                    );
                                    let (info, warnings, errors) = console_counts(&lines);
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            ui.colored_label(
                                                egui::Color32::LIGHT_RED,
                                                format!("Errors: {errors}"),
                                            );
                                            ui.colored_label(
                                                egui::Color32::YELLOW,
                                                format!("Warnings: {warnings}"),
                                            );
                                            ui.colored_label(
                                                egui::Color32::LIGHT_BLUE,
                                                format!("Info: {info}"),
                                            );
                                            if collapsed {
                                                ui.separator();
                                                ui.strong(format!(
                                                    "{:.1} FPS ({:.2} ms)",
                                                    performance.fps, performance.frame_time_ms,
                                                ));
                                            }
                                        },
                                    );
                                });
                                if !collapsed {
                                    ui.with_layout(
                                        egui::Layout::top_down(egui::Align::Min),
                                        |ui| {
                                            draw_object(
                                                ui,
                                                console,
                                                scene,
                                                selected,
                                                tree_root,
                                                viewport_rect,
                                            )
                                        },
                                    );
                                }
                            });
                        });
                        if !collapsed {
                            update_editor_panel_size(
                                ui.ctx(),
                                &object.name(),
                                result.response.rect.height(),
                            );
                        }
                    } else {
                        egui::Panel::bottom(id)
                            .default_size(180.0)
                            .resizable(true)
                            .show(ui, |ui| {
                                draw_children(
                                    ui,
                                    &children,
                                    scene,
                                    selected,
                                    tree_root,
                                    viewport_rect,
                                );
                            });
                    }
                }
                DockPanelKind::Central => {
                    egui::CentralPanel::no_frame().show(ui, |ui| {
                        *viewport_rect = Some(ui.max_rect());
                        draw_children(ui, &children, scene, selected, tree_root, viewport_rect);
                    });
                }
            }
        }
        Some(EguiWidgetKind::Viewport { width, height }) => {
            let available = ui.available_size();
            let size = egui::vec2(
                if width.is_finite() && width > 0.0 {
                    width.min(available.x)
                } else {
                    available.x
                },
                if height.is_finite() && height > 0.0 {
                    height.min(available.y)
                } else {
                    available.y
                },
            )
            .max(egui::Vec2::ZERO);
            let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
            let frame = viewport_ui_frame(ui.ctx());
            let source_id = frame.sources.get(&object.identity()).copied().or_else(|| {
                scene.descendants().find_map(|source| {
                    if !source
                        .component_status::<crate::core::components::viewport::Viewport>()
                        .is_some_and(|status| status.is_active())
                    {
                        return None;
                    }
                    let target = source
                        .get_component::<crate::core::components::viewport::Viewport>()?
                        .target()?
                        .resolve(&source)?;
                    target.is_same_object(object).then_some(source.identity())
                })
            });
            if rect.intersects(ui.clip_rect())
                && let Some(source_id) = source_id
            {
                ui.ctx().data_mut(|data| {
                    data.get_temp_mut_or_default::<ViewportUiFrame>(viewport_frame_id())
                        .rects
                        .insert(object.identity(), rect);
                });
                if let Some(texture) = frame.textures.get(&object.identity()) {
                    let uv = if let Some([width, height]) = frame.taa_surface_size {
                        let scale = ui.ctx().pixels_per_point();
                        egui::Rect::from_min_max(
                            egui::Pos2::ZERO,
                            egui::pos2(
                                ((rect.max.x * scale).ceil() - (rect.min.x * scale).floor())
                                    .clamp(0.0, width as f32)
                                    / width as f32,
                                ((rect.max.y * scale).ceil() - (rect.min.y * scale).floor())
                                    .clamp(0.0, height as f32)
                                    / height as f32,
                            ),
                        )
                    } else {
                        egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0))
                    };
                    ui.painter().image(*texture, rect, uv, egui::Color32::WHITE);
                }
                let mut child_ui = ui.new_child(
                    egui::UiBuilder::new()
                        .id_salt(object.identity())
                        .max_rect(rect)
                        .ui_stack_info(scene_ui_scope(rect.intersect(ui.clip_rect())))
                        .layout(egui::Layout::top_down(egui::Align::Min)),
                );
                child_ui.shrink_clip_rect(rect);
                ui.ctx().data_mut(|data| {
                    data.get_temp_mut_or_default::<std::collections::HashSet<usize>>(
                        active_targets_id,
                    )
                    .insert(object.identity());
                });
                draw_children(
                    &mut child_ui,
                    &children,
                    scene,
                    selected,
                    tree_root,
                    viewport_rect,
                );
                if let Some(source) = scene.find_object_by_identity(source_id)
                    && !source.is_same_object(object)
                {
                    draw_children(
                        &mut child_ui,
                        &source.children().collect::<Vec<_>>(),
                        scene,
                        selected,
                        tree_root,
                        viewport_rect,
                    );
                }
                ui.ctx().data_mut(|data| {
                    data.get_temp_mut_or_default::<std::collections::HashSet<usize>>(
                        active_targets_id,
                    )
                    .remove(&object.identity());
                });
            }
        }
        Some(EguiWidgetKind::SceneTree { .. }) => {
            draw_scene_tree(ui, object, scene, selected, tree_root);
        }
        Some(EguiWidgetKind::FileExplorer { .. }) => {
            draw_file_explorer(ui, object);
            draw_children(ui, &children, scene, selected, tree_root, viewport_rect);
        }
        Some(EguiWidgetKind::Inspector) => {
            if let Some(mut widget) = object
                .get_component::<EguiWidget>()
                .map(|widget| (*widget).clone())
            {
                draw_inspector(ui, object, selected.as_ref(), &mut widget, scene);
                if let Some(mut stored_widget) = object.get_component_mut::<EguiWidget>() {
                    *stored_widget = widget;
                }
            }
            draw_children(ui, &children, scene, selected, tree_root, viewport_rect);
        }
        Some(EguiWidgetKind::Console {
            lines,
            fps,
            min_fps,
            max_fps,
            average_fps,
            frame_time_ms,
            min_frame_time_ms,
            max_frame_time_ms,
            average_frame_time_ms,
        }) => {
            draw_console(
                ui,
                object,
                &lines,
                ConsolePerformance {
                    fps,
                    min_fps,
                    max_fps,
                    average_fps,
                    frame_time_ms,
                    min_frame_time_ms,
                    max_frame_time_ms,
                    average_frame_time_ms,
                },
            );
            draw_children(ui, &children, scene, selected, tree_root, viewport_rect);
        }
        Some(EguiWidgetKind::ComponentPicker { .. }) => {
            draw_component_picker(ui, object);
            draw_children(ui, &children, scene, selected, tree_root, viewport_rect);
        }
        None => draw_children(ui, &children, scene, selected, tree_root, viewport_rect),
    }
}

fn draw_children(
    ui: &mut Ui,
    children: &[Object],
    scene: &Scene,
    selected: &mut Option<Object>,
    tree_root: Option<&Object>,
    viewport_rect: &mut Option<egui::Rect>,
) {
    for child in children {
        draw_object(ui, child, scene, selected, tree_root, viewport_rect);
    }
}

fn draw_toolbar(
    ui: &mut Ui,
    children: &[Object],
    scene: &Scene,
    selected: &mut Option<Object>,
    tree_root: Option<&Object>,
    viewport_rect: &mut Option<egui::Rect>,
) {
    if children.len() < 2 {
        draw_children(ui, children, scene, selected, tree_root, viewport_rect);
        return;
    }

    let bar = ui.max_rect();
    let row_height = bar.height().max(ui.spacing().interact_size.y);
    let id_base = ui.scope_id().with("toolbar_zones");

    let left_id = id_base.with("left_w");
    let mid_id = id_base.with("mid_w");
    let right_id = id_base.with("right_w");

    let (prev_left, prev_mid, prev_right) = ui.ctx().data(|d| {
        (
            d.get_temp::<f32>(left_id).unwrap_or(140.0),
            d.get_temp::<f32>(mid_id).unwrap_or(220.0),
            d.get_temp::<f32>(right_id).unwrap_or(340.0),
        )
    });

    let left_rect = egui::Rect::from_min_size(
        bar.min,
        egui::vec2((prev_left + 8.0).min(bar.width()), row_height),
    );
    let mut left_ui = ui.new_child(
        egui::UiBuilder::new()
            .id_salt(left_id)
            .max_rect(left_rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    draw_object(
        &mut left_ui,
        &children[0],
        scene,
        selected,
        tree_root,
        viewport_rect,
    );
    let measured_left = left_ui.min_rect().width().min(bar.width());

    let right_children = &children[2..];
    let mut measured_right = 0.0;
    if !right_children.is_empty() {
        let right_w = (prev_right + 8.0).min(bar.width());
        let right_rect = egui::Rect::from_min_size(
            egui::pos2((bar.right() - right_w).max(bar.left()), bar.top()),
            egui::vec2(right_w, row_height),
        );
        let mut right_ui = ui.new_child(
            egui::UiBuilder::new()
                .id_salt(right_id)
                .max_rect(right_rect)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        draw_children(
            &mut right_ui,
            right_children,
            scene,
            selected,
            tree_root,
            viewport_rect,
        );
        measured_right = right_ui.min_rect().width().min(bar.width());
    }

    let min_x = bar.left() + measured_left + ui.spacing().item_spacing.x;
    let max_x = bar.right() - measured_right - ui.spacing().item_spacing.x;
    let mid_w = (prev_mid + 8.0).min(bar.width());
    let ideal_x = bar.center().x - mid_w * 0.5;
    let mid_x = ideal_x.clamp(min_x, (max_x - mid_w).max(min_x));
    let mid_rect = egui::Rect::from_min_size(
        egui::pos2(mid_x, bar.top()),
        egui::vec2(mid_w.max(1.0), row_height),
    );
    let mut mid_ui = ui.new_child(
        egui::UiBuilder::new()
            .id_salt(mid_id)
            .max_rect(mid_rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    draw_object(
        &mut mid_ui,
        &children[1],
        scene,
        selected,
        tree_root,
        viewport_rect,
    );
    let measured_mid = mid_ui.min_rect().width().min(bar.width());

    ui.allocate_rect(
        egui::Rect::from_min_size(bar.min, egui::vec2(bar.width(), row_height)),
        egui::Sense::hover(),
    );

    let changed = (measured_left - prev_left).abs() > 0.5
        || (measured_mid - prev_mid).abs() > 0.5
        || (measured_right - prev_right).abs() > 0.5;
    if changed {
        ui.ctx().data_mut(|d| {
            d.insert_temp(left_id, measured_left);
            d.insert_temp(mid_id, measured_mid);
            d.insert_temp(right_id, measured_right);
        });
        ui.ctx().request_repaint();
    }
}

#[derive(Clone)]
struct SceneAssetDrag(String);

fn draw_scene_tree(
    ui: &mut Ui,
    tree_widget: &Object,
    scene: &Scene,
    selected: &mut Option<Object>,
    tree_root: Option<&Object>,
) {
    let mut create_child_for = None;
    let mut delete_object = None;
    let mut create_root_object = false;
    let mut go_back = false;
    let mut pending_reparent = None;
    let mut pending_scene_drop = None;
    let mut pending_make_local = None;
    let mut pending_open_linked = None;
    let (excluded_root_names, title, can_go_back) = tree_widget
        .get_component::<EguiWidget>()
        .map(|widget| {
            (
                widget.excluded_root_names.clone(),
                widget.scene_tree_title.clone(),
                widget.scene_tree_can_go_back,
            )
        })
        .unwrap_or_default();
    let tree_height = (ui.available_height() * 0.55).clamp(90.0, 420.0);
    egui::ScrollArea::vertical()
        .id_salt(tree_widget.identity())
        .max_height(tree_height)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                if can_go_back {
                    go_back = ui
                        .small_button("<")
                        .on_hover_text("Back to previous scene")
                        .clicked();
                }
                let heading = ui.heading(if title.is_empty() { "Scene" } else { &title });
                if heading.dnd_hover_payload::<usize>().is_some()
                    && let Some(source) = heading.dnd_release_payload::<usize>()
                {
                    pending_reparent = Some((*source, None));
                }
                if tree_root.is_none() {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        create_root_object = ui
                            .small_button("+")
                            .on_hover_text("Create empty root object")
                            .clicked();
                    });
                }
            });
            if let Some(root) = tree_root {
                draw_tree_object(
                    ui,
                    root,
                    0,
                    &[],
                    selected,
                    &mut create_child_for,
                    &mut delete_object,
                    &mut pending_reparent,
                    &mut pending_scene_drop,
                    &mut pending_make_local,
                    &mut pending_open_linked,
                );
            } else {
                let roots: Vec<_> = scene
                    .objects()
                    .filter(|root| {
                        !excluded_root_names
                            .iter()
                            .any(|excluded_name| root.name() == *excluded_name)
                    })
                    .collect();
                for (index, root) in roots.iter().enumerate() {
                    draw_tree_object(
                        ui,
                        root,
                        1,
                        &[index + 1 < roots.len()],
                        selected,
                        &mut create_child_for,
                        &mut delete_object,
                        &mut pending_reparent,
                        &mut pending_scene_drop,
                        &mut pending_make_local,
                        &mut pending_open_linked,
                    );
                }
            }
        });
    if let Some(mut widget) = tree_widget.get_component_mut::<EguiWidget>() {
        widget.pending_create_root = create_root_object;
        widget.pending_scene_back = go_back;
        widget.pending_reparent = pending_reparent;
        widget.pending_scene_drop = pending_scene_drop;
        widget.pending_make_local = pending_make_local;
        widget.pending_open_linked = pending_open_linked;
        if let EguiWidgetKind::SceneTree {
            create_child_for: widget_create_child_for,
            delete_object: widget_delete_object,
        } = widget.kind_mut()
        {
            *widget_create_child_for = create_child_for;
            *widget_delete_object = delete_object;
        }
    }
}

fn draw_tree_object(
    ui: &mut Ui,
    object: &Object,
    depth: usize,
    continuation: &[bool],
    selected: &mut Option<Object>,
    create_child_for: &mut Option<usize>,
    delete_object: &mut Option<usize>,
    pending_reparent: &mut Option<(usize, Option<usize>)>,
    pending_scene_drop: &mut Option<(String, usize)>,
    pending_make_local: &mut Option<usize>,
    pending_open_linked: &mut Option<String>,
) {
    let linked = object.prefab_path().is_some();
    let row = ui.horizontal(|ui| {
        ui.add_space(depth as f32 * 14.0);
        let selection = ui
            .add(
                egui::Button::selectable(
                    selected
                        .as_ref()
                        .is_some_and(|item| object.is_same_object(item)),
                    egui::RichText::new(object.name()).color(if linked {
                        LIGHTACCENT
                    } else if selected
                        .as_ref()
                        .is_some_and(|item| object.is_same_object(item))
                    {
                        egui::Color32::WHITE
                    } else {
                        ui.visuals().text_color()
                    }),
                )
                .sense(egui::Sense::click_and_drag()),
            )
            .on_hover_text("Drag to reparent");
        selection.dnd_set_drag_payload(object.identity());
        if selection.dragged()
            && let Some(position) = ui.ctx().pointer_interact_pos()
        {
            ui.ctx()
                .layer_painter(egui::LayerId::new(
                    egui::Order::Tooltip,
                    egui::Id::unique("scene_object_drag_preview"),
                ))
                .text(
                    position + egui::vec2(16.0, 16.0),
                    egui::Align2::LEFT_TOP,
                    object.name(),
                    egui::TextStyle::Button.resolve(ui.style()),
                    ui.visuals().text_color(),
                );
        }
        if !linked
            && selection.dnd_hover_payload::<usize>().is_some()
            && let Some(source) = selection.dnd_release_payload::<usize>()
        {
            *pending_reparent = Some((*source, Some(object.identity())));
        }
        if !linked
            && selection.dnd_hover_payload::<SceneAssetDrag>().is_some()
            && let Some(asset) = selection.dnd_release_payload::<SceneAssetDrag>()
        {
            *pending_scene_drop = Some((asset.0.clone(), object.identity()));
        }
        let add_child = ui
            .add_enabled(!linked, egui::Button::new("+").small())
            .on_hover_text("Create empty child");
        (selection, add_child.clicked())
    });
    let (selection, add_child) = row.inner;
    let stroke = egui::Stroke::new(1.0, ui.visuals().widgets.noninteractive.fg_stroke.color);
    for (level, has_next) in continuation.iter().enumerate() {
        let x = row.response.rect.left() + level as f32 * 14.0 + 7.0;
        if level + 1 == depth {
            ui.painter().line_segment(
                [
                    egui::pos2(
                        x,
                        row.response.rect.top()
                            - row.response.rect.height() * 0.5
                            - ui.spacing().item_spacing.y,
                    ),
                    egui::pos2(
                        x,
                        if *has_next {
                            row.response.rect.bottom() + ui.spacing().item_spacing.y * 0.5
                        } else {
                            row.response.rect.center().y
                        },
                    ),
                ],
                stroke,
            );
            ui.painter().line_segment(
                [
                    egui::pos2(x, row.response.rect.center().y),
                    egui::pos2(x + 7.0, row.response.rect.center().y),
                ],
                stroke,
            );
        } else if *has_next {
            ui.painter().line_segment(
                [
                    egui::pos2(
                        x,
                        row.response.rect.top() - ui.spacing().item_spacing.y * 0.5,
                    ),
                    egui::pos2(
                        x,
                        row.response.rect.bottom() + ui.spacing().item_spacing.y * 0.5,
                    ),
                ],
                stroke,
            );
        }
    }
    if selection.clicked() {
        *selected = Some(object.clone_handle());
    }
    if linked {
        if selection.double_clicked()
            && let Some(path) = object.resolved_prefab_path()
        {
            *pending_open_linked = Some(path.to_string_lossy().into_owned());
        }
    }
    selection.context_menu(|ui| {
        if linked {
            if ui.button("Make Local").clicked() {
                *pending_make_local = Some(object.identity());
                ui.close();
            }
        }
        if ui.button("Delete").clicked() {
            *delete_object = Some(object.identity());
            ui.close();
        }
    });
    if add_child {
        *create_child_for = Some(object.identity());
    }
    let children: Vec<_> = object.children().filter(|_| !linked).collect();
    for (index, child) in children.iter().enumerate() {
        let mut child_continuation = continuation.to_vec();
        child_continuation.push(index + 1 < children.len());
        draw_tree_object(
            ui,
            child,
            depth + 1,
            &child_continuation,
            selected,
            create_child_for,
            delete_object,
            pending_reparent,
            pending_scene_drop,
            pending_make_local,
            pending_open_linked,
        );
    }
}

fn draw_component_picker(ui: &mut Ui, object: &Object) {
    let Some(mut widget) = object.get_component_mut::<EguiWidget>() else {
        return;
    };
    let EguiWidgetKind::ComponentPicker {
        options,
        search,
        selected_component,
    } = widget.kind_mut()
    else {
        return;
    };

    *selected_component = None;
    ui.separator();
    ui.heading("Add Component");
    ui.add(
        egui::TextEdit::singleline(search)
            .hint_text("Search components")
            .desired_width(f32::INFINITY),
    );
    let query = search.to_lowercase();
    egui::ScrollArea::vertical()
        .max_height(180.0)
        .show(ui, |ui| {
            for option in options
                .iter()
                .filter(|option| option.to_lowercase().contains(&query))
            {
                if ui.button(option).clicked() {
                    *selected_component = Some(option.clone());
                }
            }
        });
}

fn draw_inspector(
    ui: &mut Ui,
    inspector_object: &Object,
    selected: Option<&Object>,
    widget: &mut EguiWidget,
    scene: &Scene,
) {
    let Some(object) = selected else {
        widget.rename_focus_requested = false;
        if widget.rename_edit_dirty
            && let Some(identity) = widget.rename_edit_identity
        {
            widget.pending_rename = Some((identity, widget.rename_edit_value.clone()));
            widget.rename_edit_dirty = false;
        }
        ui.weak("Select an object in the scene tree.");
        return;
    };

    if widget.rename_edit_identity != Some(object.identity()) {
        if widget.rename_edit_dirty
            && let Some(identity) = widget.rename_edit_identity
        {
            widget.pending_rename = Some((identity, widget.rename_edit_value.clone()));
        }
        widget.rename_edit_identity = Some(object.identity());
        widget.rename_edit_value = object.name();
        widget.rename_edit_dirty = false;
    }

    ui.heading(object.name());
    let response = ui
        .horizontal(|ui| {
            ui.label("Name");
            ui.add(
                egui::TextEdit::singleline(&mut widget.rename_edit_value)
                    .id_salt(object.identity())
                    .desired_width(f32::INFINITY),
            )
        })
        .inner;
    if std::mem::take(&mut widget.rename_focus_requested) {
        response.request_focus();
        if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), response.id) {
            state
                .cursor
                .set_char_range(Some(egui::text::CCursorRange::two(
                    egui::text::CCursor::new(0),
                    egui::text::CCursor::new(widget.rename_edit_value.chars().count()),
                )));
            state.store(ui.ctx(), response.id);
        }
    }
    if response.changed() {
        widget.rename_edit_dirty = true;
    }
    if widget.rename_edit_dirty
        && (response.lost_focus() || ui.input(|input| input.key_pressed(egui::Key::Enter)))
    {
        widget.pending_rename = Some((object.identity(), widget.rename_edit_value.clone()));
        widget.rename_edit_dirty = false;
    }
    if let Some(parent) = object.parent() {
        ui.label(format!("Parent: {}", parent.name()));
    } else {
        ui.label("Scene root");
    }
    ui.label(format!("Children: {}", object.children().count()));
    ui.separator();
    ui.horizontal(|ui| {
        ui.label("Components");
        if ui
            .small_button("+")
            .on_hover_text("Add component")
            .clicked()
        {
            widget.component_menu_open = !widget.component_menu_open;
        }
    });
    let component_statuses = object.component_statuses();
    for (component_type, status) in &component_statuses {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(
                    component_type
                        .name()
                        .rsplit("::")
                        .next()
                        .unwrap_or(component_type.name()),
                );
                if status.is_active() {
                    ui.small("Active");
                } else {
                    ui.colored_label(egui::Color32::YELLOW, status.to_string());
                }
            });
            if ui.small_button("Remove").clicked() {
                widget.pending_remove_component = Some(component_type.name().to_owned());
            }
        });
    }
    if component_statuses.is_empty() {
        ui.weak("No components.");
    }

    if component_properties::draw_components(
        ui,
        object,
        scene,
        object.is_same_object(inspector_object).then_some(widget),
    ) {
        widget.pending_asset_refresh = true;
    }

    if widget.component_menu_open {
        ui.add(
            egui::TextEdit::singleline(&mut widget.component_search)
                .hint_text("Search components")
                .desired_width(f32::INFINITY),
        );
        let query = widget.component_search.to_lowercase();
        let options = widget
            .component_options
            .iter()
            .filter(|option| option.to_lowercase().contains(&query))
            .cloned()
            .collect::<Vec<_>>();
        egui::ScrollArea::vertical()
            .max_height(170.0)
            .show(ui, |ui| {
                for option in options {
                    if ui.button(&option).clicked() {
                        widget.pending_selected_component = Some(option);
                        widget.component_menu_open = false;
                    }
                }
            });
    }
}

fn normalize_asset_directory(directory: &str) -> PathBuf {
    Path::new(directory)
        .components()
        .filter_map(|component| match component {
            PathComponent::Normal(name) => Some(name),
            _ => None,
        })
        .collect()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum AssetFilter {
    #[default]
    All,
    Scenes,
    Meshes,
    Scripts,
    Other,
}

impl AssetFilter {
    fn matches(self, path: &Path) -> bool {
        let extension = path
            .extension()
            .and_then(|value| value.to_str())
            .unwrap_or("");
        let kind = if extension.eq_ignore_ascii_case("fscn") {
            Self::Scenes
        } else if extension.eq_ignore_ascii_case("obj") {
            Self::Meshes
        } else if extension.eq_ignore_ascii_case("rs") {
            Self::Scripts
        } else {
            Self::Other
        };
        self == Self::All || self == kind
    }
}

fn select_asset(
    widget: &mut EguiWidget,
    path: &Path,
    visible: &[PathBuf],
    modifiers: egui::Modifiers,
) {
    if modifiers.shift {
        let start = widget
            .asset_selection_anchor
            .as_ref()
            .and_then(|anchor| visible.iter().position(|candidate| candidate == anchor));
        let end = visible.iter().position(|candidate| candidate == path);
        if let (Some(start), Some(end)) = (start, end) {
            if !modifiers.ctrl && !modifiers.command {
                widget.asset_selection.clear();
            }
            for item in &visible[start.min(end)..=start.max(end)] {
                if !widget.asset_selection.contains(item) {
                    widget.asset_selection.push(item.clone());
                }
            }
            return;
        }
    }
    if modifiers.ctrl || modifiers.command {
        if let Some(index) = widget
            .asset_selection
            .iter()
            .position(|selected| selected == path)
        {
            widget.asset_selection.remove(index);
        } else {
            widget.asset_selection.push(path.to_owned());
        }
    } else {
        widget.asset_selection = vec![path.to_owned()];
    }
    widget.asset_selection_anchor = Some(path.to_owned());
}

#[cfg(not(target_arch = "wasm32"))]
fn draw_asset_delete_dialog(ui: &mut Ui, widget: &mut EguiWidget) {
    let Some(request) = widget.asset_delete.clone() else {
        return;
    };
    let mut open = true;
    let mut confirm = false;
    let mut cancel = false;
    egui::Window::new(if request.permanent {
        "Permanently Delete Assets"
    } else {
        "Move Assets to Trash"
    })
    .open(&mut open)
    .collapsible(false)
    .show(ui.ctx(), |ui| {
        ui.label(if request.permanent {
            "Permanently delete the selected assets and folder contents? This cannot be undone."
        } else {
            "Move the selected assets and folder contents to the system trash?"
        });
        egui::ScrollArea::vertical()
            .max_height(180.0)
            .show(ui, |ui| {
                for path in &request.paths {
                    ui.label(path.display().to_string());
                }
            });
        ui.horizontal(|ui| {
            confirm = ui
                .button(if request.permanent {
                    "Permanently Delete"
                } else {
                    "Move to Trash"
                })
                .clicked();
            if ui.button("Cancel").clicked() {
                cancel = true;
            }
        });
    });
    if confirm {
        match asset_deletion::delete_assets(Path::new("res"), &request) {
            Ok(count) => {
                widget.asset_delete_status = format!(
                    "{count} asset(s) {}.",
                    if request.permanent {
                        "deleted"
                    } else {
                        "moved to trash"
                    }
                )
            }
            Err((count, error)) => {
                widget.asset_delete_status = format!(
                    "{error} ({count} completed; folder contents may be partially deleted.)"
                )
            }
        }
        widget
            .asset_selection
            .retain(|path| Path::new("res").join(path).exists());
        widget.asset_delete = None;
    } else if !open || cancel {
        widget.asset_delete = None;
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn draw_asset_rename_dialog(ui: &mut Ui, widget: &mut EguiWidget) {
    let Some((target_path, mut new_name)) = widget.pending_asset_rename.clone() else {
        return;
    };
    let mut open = true;
    let mut confirm = false;
    let mut cancel = false;

    egui::Window::new("Rename Asset")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .show(ui.ctx(), |ui| {
            ui.label(format!("Target: {}", target_path.display()));
            let response = ui.text_edit_singleline(&mut new_name);
            if response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                confirm = true;
            }
            if let Some(error) = &widget.asset_rename_error {
                ui.colored_label(egui::Color32::LIGHT_RED, error);
            }
            ui.horizontal(|ui| {
                if ui.button("Rename").clicked() {
                    confirm = true;
                }
                if ui.button("Cancel").clicked() {
                    cancel = true;
                }
            });
        });

    if confirm {
        let trimmed = new_name.trim();
        if trimmed.is_empty() || trimmed.contains('/') || trimmed.contains('\\') {
            widget.asset_rename_error = Some("Enter a valid name without path separators.".into());
            widget.pending_asset_rename = Some((target_path, new_name));
            return;
        }

        let Some(parent) = target_path.parent() else {
            widget.asset_rename_error = Some("Cannot determine parent directory.".into());
            widget.pending_asset_rename = Some((target_path, new_name));
            return;
        };

        let destination = parent.join(trimmed);
        if destination == target_path {
            widget.pending_asset_rename = None;
            widget.asset_rename_error = None;
            return;
        }
        if destination.exists() {
            widget.asset_rename_error = Some("An item with that name already exists.".into());
            widget.pending_asset_rename = Some((target_path, new_name));
            return;
        }

        match std::fs::rename(&target_path, &destination) {
            Ok(()) => {
                widget.asset_delete_status = format!("Renamed to '{trimmed}'.");
                widget
                    .asset_selection
                    .retain(|path| Path::new("res").join(path).exists());
                widget.pending_asset_refresh = true;
                widget.pending_asset_rename = None;
                widget.asset_rename_error = None;
            }
            Err(error) => {
                widget.asset_rename_error = Some(format!("Rename failed: {error}"));
                widget.pending_asset_rename = Some((target_path, new_name));
            }
        }
    } else if !open || cancel {
        widget.pending_asset_rename = None;
        widget.asset_rename_error = None;
    } else {
        widget.pending_asset_rename = Some((target_path, new_name));
    }
}

fn draw_file_explorer(ui: &mut Ui, object: &Object) {
    let Some(mut widget) = object.get_component_mut::<EguiWidget>() else {
        return;
    };
    let script_tools_handle = Rc::clone(&widget.script_tools);
    let EguiWidgetKind::FileExplorer { current_directory } = widget.kind() else {
        return;
    };
    let mut directory = normalize_asset_directory(current_directory);

    ui.heading("Assets");

    #[cfg(target_arch = "wasm32")]
    ui.weak("Filesystem browsing is unavailable in the browser.");

    #[cfg(not(target_arch = "wasm32"))]
    {
        let mut navigate_to = None;
        let mut pending_mesh_asset = None;
        let mut pending_prefab_asset = None;
        let mut pending_main_scene = None;
        let mut pending_open_scene = None;
        let mut pending_delete = None;
        let mut request_asset_rename: Option<(PathBuf, String)> = None;
        ui.horizontal(|ui| {
            if ui
                .add_enabled(!directory.as_os_str().is_empty(), egui::Button::new("Up"))
                .clicked()
            {
                directory.pop();
                navigate_to = Some(directory.clone());
            }
            if ui.small_button("res").clicked() {
                navigate_to = Some(PathBuf::new());
            }
            let mut path = PathBuf::new();
            for component in directory.components() {
                path.push(component.as_os_str());
                ui.label("/");
                if ui
                    .small_button(component.as_os_str().to_string_lossy())
                    .clicked()
                {
                    navigate_to = Some(path.clone());
                }
            }
        });
        script_tools::draw(ui, &script_tools_handle);
        if !widget.asset_delete_status.is_empty() {
            ui.label(&widget.asset_delete_status);
        }
        ui.add(egui::TextEdit::singleline(&mut widget.asset_search).hint_text("Search assets"));
        egui::ComboBox::from_id_salt(("asset_filter", object.identity()))
            .selected_text(format!("{:?}", widget.asset_filter))
            .show_ui(ui, |ui| {
                for (filter, name) in [
                    (AssetFilter::All, "All"),
                    (AssetFilter::Scenes, "Scenes"),
                    (AssetFilter::Meshes, "Meshes"),
                    (AssetFilter::Scripts, "Scripts"),
                    (AssetFilter::Other, "Other"),
                ] {
                    ui.selectable_value(&mut widget.asset_filter, filter, name);
                }
            });

        let filesystem_path = Path::new("res").join(&directory);
        match std::fs::read_dir(&filesystem_path) {
            Ok(entries) => {
                let mut assets = Vec::new();
                for entry in entries {
                    match entry.and_then(|entry| Ok((entry.file_type()?, entry))) {
                        Ok((kind, entry)) if kind.is_file() || kind.is_dir() => {
                            assets.push((!kind.is_dir(), entry.file_name(), entry.path()));
                        }
                        Ok(_) => {}
                        Err(error) => {
                            ui.colored_label(
                                egui::Color32::LIGHT_RED,
                                format!("Could not read asset: {error}"),
                            );
                        }
                    }
                }
                assets.sort_by(|left, right| left.0.cmp(&right.0).then(left.1.cmp(&right.1)));
                let query = widget.asset_search.to_lowercase();
                assets.retain(|(is_file, name, path)| {
                    name.to_string_lossy().to_lowercase().contains(&query)
                        && (!*is_file || widget.asset_filter.matches(path))
                });
                let visible = assets
                    .iter()
                    .map(|(_, name, _)| directory.join(name))
                    .collect::<Vec<_>>();
                let area = egui::ScrollArea::vertical()
                    .id_salt(("file_explorer", object.identity()))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for (is_file, name, path) in assets {
                            let relative = directory.join(&name);
                            let name = name.to_string_lossy();
                            if !is_file {
                                let response = ui.selectable_label(
                                    widget.asset_selection.contains(&relative),
                                    format!("{name}/"),
                                );
                                if response.clicked() {
                                    select_asset(
                                        &mut widget,
                                        &relative,
                                        &visible,
                                        ui.input(|input| input.modifiers),
                                    );
                                    widget.asset_browser_focused = true;
                                }
                                if response.secondary_clicked() {
                                    if !widget.asset_selection.contains(&relative) {
                                        select_asset(
                                            &mut widget,
                                            &relative,
                                            &visible,
                                            egui::Modifiers::NONE,
                                        );
                                    }
                                    widget.asset_browser_focused = true;
                                }
                                if response.double_clicked() {
                                    navigate_to = Some(relative.clone());
                                }
                                response.context_menu(|ui| {
                                    if ui.button("Rename").clicked() {
                                        request_asset_rename =
                                            Some((path.clone(), name.to_string()));
                                        ui.close();
                                    }
                                    script_tools::creation_menu(
                                        ui,
                                        &script_tools_handle,
                                        &relative,
                                    );
                                    ui.separator();
                                    if ui.button("Delete").clicked() {
                                        pending_delete = Some(false);
                                        ui.close();
                                    }
                                    if ui.button("Delete Permanently").clicked() {
                                        pending_delete = Some(true);
                                        ui.close();
                                    }
                                });
                                continue;
                            }
                            let scene = AssetFilter::Scenes.matches(&path);
                            let mesh = AssetFilter::Meshes.matches(&path);
                            let script = AssetFilter::Scripts.matches(&path);
                            let project_path = path.to_string_lossy().replace('\\', "/");
                            let response = ui.add(
                                egui::Button::selectable(
                                    widget.asset_selection.contains(&relative),
                                    name.as_ref(),
                                )
                                .sense(if scene {
                                    egui::Sense::click_and_drag()
                                } else {
                                    egui::Sense::click()
                                }),
                            );
                            if scene {
                                response.dnd_set_drag_payload(SceneAssetDrag(project_path.clone()));
                            }
                            if response.clicked() {
                                select_asset(
                                    &mut widget,
                                    &relative,
                                    &visible,
                                    ui.input(|input| input.modifiers),
                                );
                                widget.asset_browser_focused = true;
                            }
                            if response.secondary_clicked() {
                                if !widget.asset_selection.contains(&relative) {
                                    select_asset(
                                        &mut widget,
                                        &relative,
                                        &visible,
                                        egui::Modifiers::NONE,
                                    );
                                }
                                widget.asset_browser_focused = true;
                            }
                            if response.double_clicked() {
                                if scene {
                                    pending_open_scene = Some(project_path.clone());
                                } else if script {
                                    script_tools::open_script(&script_tools_handle, &path);
                                }
                            }
                            response.context_menu(|ui| {
                                if ui.button("Rename").clicked() {
                                    request_asset_rename = Some((path.clone(), name.to_string()));
                                    ui.close();
                                }
                                script_tools::creation_menu(ui, &script_tools_handle, &directory);
                                ui.separator();
                                if scene {
                                    if ui.button("Open Scene").clicked() {
                                        pending_open_scene = Some(project_path.clone());
                                        ui.close();
                                    }
                                    if ui.button("Set as Main Scene").clicked() {
                                        pending_main_scene = Some(project_path.clone());
                                        ui.close();
                                    }
                                    if ui.button("Instantiate").clicked() {
                                        pending_prefab_asset = Some(project_path.clone());
                                        ui.close();
                                    }
                                } else if mesh && ui.button("Load Mesh").clicked() {
                                    pending_mesh_asset =
                                        Some(relative.to_string_lossy().replace('\\', "/"));
                                    ui.close();
                                } else if script && ui.button("Open Script").clicked() {
                                    script_tools::open_script(&script_tools_handle, &path);
                                    ui.close();
                                }
                                ui.separator();
                                if ui.button("Delete").clicked() {
                                    pending_delete = Some(false);
                                    ui.close();
                                }
                                if ui.button("Delete Permanently").clicked() {
                                    pending_delete = Some(true);
                                    ui.close();
                                }
                            });
                        }
                        ui.allocate_response(ui.available_size(), egui::Sense::click())
                            .context_menu(|ui| {
                                script_tools::creation_menu(ui, &script_tools_handle, &directory);
                            });
                    });
                if ui.input(|input| {
                    input.pointer.any_pressed()
                        && input
                            .pointer
                            .interact_pos()
                            .is_some_and(|position| !area.inner_rect.contains(position))
                }) {
                    widget.asset_browser_focused = false;
                }
                let drop_target = ui.interact(
                    area.inner_rect,
                    ui.make_persistent_id(("asset_save_drop", object.identity())),
                    egui::Sense::hover(),
                );
                if drop_target.dnd_hover_payload::<usize>().is_some()
                    && let Some(source) = drop_target.dnd_release_payload::<usize>()
                {
                    widget.pending_save_object =
                        Some((*source, filesystem_path.to_string_lossy().into_owned()));
                }
            }
            Err(error) => {
                ui.colored_label(
                    egui::Color32::LIGHT_RED,
                    format!(
                        "Could not read asset directory '{}': {error}",
                        filesystem_path.display()
                    ),
                );
            }
        }

        if let Some(path) = navigate_to {
            if let EguiWidgetKind::FileExplorer { current_directory } = widget.kind_mut() {
                *current_directory = path.to_string_lossy().replace('\\', "/");
            }
            widget.asset_selection.clear();
            widget.asset_selection_anchor = None;
        }
        if let Some(permanent) = pending_delete {
            widget.request_asset_delete(permanent);
        }
        if let Some((target_path, current_name)) = request_asset_rename {
            widget.pending_asset_rename = Some((target_path, current_name));
            widget.asset_rename_error = None;
        }
        draw_asset_delete_dialog(ui, &mut widget);
        draw_asset_rename_dialog(ui, &mut widget);
        widget.pending_mesh_asset = pending_mesh_asset;
        widget.pending_prefab_asset = pending_prefab_asset;
        widget.pending_main_scene = pending_main_scene;
        widget.pending_open_scene = pending_open_scene;
    }
}

fn draw_console(
    ui: &mut Ui,
    object: &Object,
    lines: &[String],
    performance: ConsolePerformance,
) -> egui::Rect {
    ui.horizontal(|ui| {
        if ui.small_button("-").on_hover_text("Minimize console").clicked()
            && let Some(mut widget) = object.get_component_mut::<EguiWidget>()
        {
            widget.console_collapsed = true;
        }
        ui.heading("Console");
        if ui.small_button("Clear").clicked()
            && let Some(mut widget) = object.get_component_mut::<EguiWidget>()
            && let EguiWidgetKind::Console { lines, .. } = widget.kind_mut()
        {
            lines.clear();
        }
        let row_height = ui.spacing().interact_size.y;
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), row_height),
            egui::Layout::right_to_left(egui::Align::Center),
            |ui| {
                ui.strong(format!(
                    "{:.1} FPS (min {:.1}, max {:.1}, avg {:.1}) | {:.2} ms (min {:.2}, max {:.2}, avg {:.2})",
                    performance.fps,
                    performance.min_fps,
                    performance.max_fps,
                    performance.average_fps,
                    performance.frame_time_ms,
                    performance.min_frame_time_ms,
                    performance.max_frame_time_ms,
                    performance.average_frame_time_ms,
                ));
            },
        );
    });
    egui::ScrollArea::vertical()
        .id_salt(object.identity())
        .min_scrolled_height(0.0)
        .auto_shrink([false, false])
        .stick_to_bottom(true)
        .show(ui, |ui| {
            if lines.is_empty() {
                ui.weak("No output.");
            }
            for line in lines {
                let color = match console_level(line) {
                    ConsoleLevel::Info => egui::Color32::WHITE,
                    ConsoleLevel::Warning => egui::Color32::YELLOW,
                    ConsoleLevel::Error => egui::Color32::LIGHT_RED,
                    ConsoleLevel::Compile => egui::Color32::ORANGE,
                    ConsoleLevel::Running => egui::Color32::GREEN,
                    ConsoleLevel::Success => egui::Color32::PURPLE,
                    ConsoleLevel::EngineAction => egui::Color32::MAGENTA,
                    ConsoleLevel::Explanation => egui::Color32::LIGHT_BLUE,
                };
                ui.label(egui::RichText::new(line).monospace().color(color));
            }
        })
        .inner_rect
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ConsoleLevel {
    Info,
    Warning,
    Error,
    Running,
    Compile,
    Success,
    EngineAction,
    Explanation,
}

fn console_level(line: &str) -> ConsoleLevel {
    let line = line.trim().to_ascii_lowercase();
    let lower = line.to_lowercase();
    if lower.starts_with("error")
        || lower.contains("error:")
        || lower.contains("failed")
        || lower.contains("cannot ")
        || lower.contains("could not ")
    {
        ConsoleLevel::Error
    } else if lower.starts_with("warning") || lower.contains("warning:") {
        ConsoleLevel::Warning
    } else if lower.starts_with("compiling")
        || lower.starts_with("finished")
        || lower.starts_with("building")
        || lower.starts_with("validating")
    {
        ConsoleLevel::Compile
    } else if lower.starts_with("running") {
        ConsoleLevel::Running
    } else if lower.contains("build succeeded") {
        ConsoleLevel::Success
    } else if lower.contains("loaded scene") || lower == ("caching the compiled project scripts.") {
        ConsoleLevel::EngineAction
    } else if lower.starts_with("|")
        || lower.starts_with("-->")
        || lower.starts_with("=")
        || lower.starts_with("help:")
        || lower.starts_with(" |")
        || lower.contains(":::")
        || (lower
            .trim_start_matches(|c: char| c.is_ascii_digit())
            .trim_start()
            .starts_with('|')
            && lower.chars().next().is_some_and(|c| c.is_ascii_digit()))
        || (lower
            .trim_start_matches(|c: char| c.is_ascii_digit())
            .trim_start()
            .starts_with('+')
            && lower.chars().next().is_some_and(|c| c.is_ascii_digit()))
    {
        ConsoleLevel::Explanation
    } else {
        ConsoleLevel::Info
    }
}

fn console_counts(lines: &[String]) -> (usize, usize, usize) {
    let mut counts = (0, 0, 0);
    for line in lines.iter().flat_map(|line| line.lines()) {
        match console_level(line) {
            ConsoleLevel::Info => counts.0 += 1,
            ConsoleLevel::Warning => counts.1 += 1,
            ConsoleLevel::Error => counts.2 += 1,
            _ => {}
        }
    }
    counts
}

fn valid_nonnegative(value: f32) -> f32 {
    if value.is_finite() {
        value.max(0.0)
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::scene::Scene;

    #[test]
    fn file_explorer_directory_cannot_escape_the_asset_root() {
        assert_eq!(
            normalize_asset_directory("../../meshes/../character"),
            PathBuf::from("meshes/character")
        );
    }

    #[test]
    fn asset_filters_include_matching_extensions_case_insensitively() {
        assert!(AssetFilter::Scenes.matches(Path::new("world.FSCN")));
        assert!(AssetFilter::Scripts.matches(Path::new("script.rs")));
        assert!(AssetFilter::Other.matches(Path::new("texture.png")));
        assert!(!AssetFilter::Meshes.matches(Path::new("world.fscn")));
    }

    #[test]
    fn custom_button_size_is_serialized_and_clickable_across_the_requested_area() {
        let mut scene = Scene::new();
        let button = scene.create_object("Sized button");
        let mut widget = EguiWidget::button("Go");
        widget.set_size(Some([200.0, 50.0]));
        let serialized = ron::to_string(&widget).unwrap();
        let restored: EguiWidget = ron::from_str(&serialized).unwrap();
        assert_eq!(restored.size(), Some([200.0, 50.0]));
        button.add_component(restored);
        let clicked = Rc::new(std::cell::Cell::new(false));
        let clicked_signal = Rc::clone(&clicked);
        button
            .activated()
            .connect(move |_| clicked_signal.set(true));
        let context = egui::Context::default();
        let mut origin = egui::Pos2::ZERO;
        let frame = |events, origin: &mut egui::Pos2| {
            let mut input = egui::RawInput::default();
            input.screen_rect = Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 600.0),
            ));
            input.events = events;
            let mut output = context.run_ui(input, |ui| {
                *origin = ui.next_widget_position();
                draw_object(ui, &button, &scene, &mut None, None, &mut None);
            });
            output.textures_delta.clear();
        };
        frame(Vec::new(), &mut origin);
        let position = origin + egui::vec2(180.0, 25.0);
        frame(
            vec![
                egui::Event::PointerMoved(position),
                egui::Event::PointerButton {
                    pos: position,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            &mut origin,
        );
        frame(
            vec![egui::Event::PointerButton {
                pos: position,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
            &mut origin,
        );
        assert!(clicked.get());
    }

    #[test]
    fn console_classifies_and_counts_separate_output_lines() {
        let mut widget = EguiWidget::console();
        widget
            .push_console_line("Compiling project\nwarning: unused variable\nerror: build failed");
        let EguiWidgetKind::Console { lines, .. } = widget.kind() else {
            panic!("console")
        };
        assert_eq!(console_counts(lines), (1, 1, 1));
    }

    #[test]
    fn console_clear_removes_lines_and_resets_counts() {
        let mut scene = Scene::new();
        let object = scene.create_object("Console");
        let mut widget = EguiWidget::console();
        widget.push_console_line("Info\nwarning: example\nerror: example");
        object.add_component(widget);
        let context = egui::Context::default();
        let frame = |events| {
            let mut output = context.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| draw_object(ui, &object, &scene, &mut None, None, &mut None),
            );
            output.textures_delta.clear();
            output
        };
        let output = frame(Vec::new());
        let clear = output
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.text() == "Clear" => {
                    Some(text.pos + egui::vec2(4.0, 5.0))
                }
                _ => None,
            })
            .unwrap();
        for pressed in [true, false] {
            frame(vec![
                egui::Event::PointerMoved(clear),
                egui::Event::PointerButton {
                    pos: clear,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
        }
        let widget = object.get_component::<EguiWidget>().unwrap();
        let EguiWidgetKind::Console { lines, .. } = widget.kind() else {
            panic!("console")
        };
        assert!(lines.is_empty());
        assert_eq!(console_counts(lines), (0, 0, 0));
    }

    #[test]
    fn console_can_minimize_to_the_status_line_and_restore() {
        let context = egui::Context::default();
        let mut scene = Scene::new();
        let mut panel = scene.create_object("Status Panel");
        panel.add_component(EguiWidget::dock_panel(DockPanelKind::Bottom));
        let console = panel.create_object("Console");
        let mut widget = EguiWidget::console();
        widget.push_console_line("warning: test");
        console.add_component(widget);
        panel
            .create_object("Status")
            .add_component(EguiWidget::label("Ready"));
        let frame = |events| {
            let mut input = egui::RawInput::default();
            input.screen_rect = Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 600.0),
            ));
            input.events = events;
            let mut height = 0.0;
            let mut output = context.run_ui(input, |ui| {
                let before = ui.available_rect_before_wrap();
                draw_object(ui, &panel, &scene, &mut None, None, &mut None);
                height = before.max.y - ui.available_rect_before_wrap().max.y;
            });
            let labels = output
                .shapes
                .iter()
                .filter_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) if shape.clip_rect.contains(text.pos) => {
                        Some((text.galley.text().to_owned(), text.pos))
                    }
                    _ => None,
                })
                .collect::<Vec<_>>();
            output.textures_delta.clear();
            (height, labels)
        };
        let (expanded, labels) = frame(Vec::new());
        let minimize =
            labels.iter().find(|(text, _)| text == "-").unwrap().1 + egui::vec2(2.0, 2.0);
        let click = |position, pressed| egui::Event::PointerButton {
            pos: position,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(vec![
            egui::Event::PointerMoved(minimize),
            click(minimize, true),
        ]);
        frame(vec![click(minimize, false)]);
        let (collapsed, labels) = frame(Vec::new());
        assert!(collapsed < expanded / 2.0);
        assert!(labels.iter().any(|(text, _)| text == "Ready"));
        assert!(labels.iter().any(|(text, _)| text == "Warnings: 1"));
        assert!(!labels.iter().any(|(text, _)| text == "Console"));
        let restore = labels.iter().find(|(text, _)| text == "+").unwrap().1 + egui::vec2(2.0, 2.0);
        frame(vec![
            egui::Event::PointerMoved(restore),
            click(restore, true),
        ]);
        frame(vec![click(restore, false)]);
        let (restored, _) = frame(Vec::new());
        assert!((restored - expanded).abs() <= 1.0);
    }

    #[test]
    fn inspector_width_does_not_expand_for_long_component_messages() {
        let context = egui::Context::default();
        let mut scene = Scene::new();
        let mut panel = scene.create_object("Inspector Panel");
        panel.add_component(EguiWidget::dock_panel(DockPanelKind::Left));
        let label = panel.create_object("Message");
        label.add_component(EguiWidget::label("Short"));
        let frame = || {
            let mut input = egui::RawInput::default();
            input.screen_rect = Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 600.0),
            ));
            let mut width = 0.0;
            let mut output = context.run_ui(input, |ui| {
                let before = ui.available_rect_before_wrap();
                draw_object(ui, &panel, &scene, &mut None, None, &mut None);
                width = ui.available_rect_before_wrap().min.x - before.min.x;
            });
            output.textures_delta.clear();
            width
        };
        let original = frame();
        label
            .get_component_mut::<EguiWidget>()
            .unwrap()
            .set_label_text("Incompatible component ".repeat(100));
        assert!((frame() - original).abs() <= 1.0);
    }

    #[test]
    fn file_explorer_exposes_external_script_actions() {
        let mut scene = Scene::new();
        let explorer = scene.create_object("File Explorer");
        explorer.add_component(EguiWidget::file_explorer());

        let context = egui::Context::default();
        let mut output = context.run_ui(egui::RawInput::default(), |ui| {
            draw_file_explorer(ui, &explorer);
        });
        let text = output
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                egui::Shape::Text(text) => Some(text.galley.text().to_owned()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n");

        output.textures_delta.clear();
        assert!(!text.contains("New Rust Script"));
        assert!(!text.contains("Compile Scripts"));
        assert!(text.contains("engine.fscn"));
        assert!(text.contains("cube.obj"));
    }

    #[test]
    fn asset_context_menu_offers_script_and_folder_creation() {
        let mut scene = Scene::new();
        let explorer = scene.create_object("File Explorer");
        explorer.add_component(EguiWidget::file_explorer());
        let context = egui::Context::default();
        let frame = |events| {
            let mut output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800.0, 600.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| draw_file_explorer(ui, &explorer),
            );
            output.textures_delta.clear();
            output
        };
        let find = |output: &egui::FullOutput, label: &str| {
            output.shapes.iter().find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.text() == label => {
                    Some(text.pos + egui::vec2(4.0, 4.0))
                }
                _ => None,
            })
        };
        let output = frame(Vec::new());
        let folder = find(&output, "[DIR] fonts").unwrap();
        for pressed in [true, false] {
            let _ = frame(vec![
                egui::Event::PointerMoved(folder),
                egui::Event::PointerButton {
                    pos: folder,
                    button: egui::PointerButton::Secondary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
        }
        let output = frame(Vec::new());
        assert!(find(&output, "New Rust Script").is_some());
        let create_folder = find(&output, "New Folder").unwrap();
        for pressed in [true, false] {
            let _ = frame(vec![
                egui::Event::PointerMoved(create_folder),
                egui::Event::PointerButton {
                    pos: create_folder,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
        }
        let _ = frame(Vec::new());
        let output = frame(Vec::new());
        assert!(find(&output, "Create Folder").is_some());
        assert!(find(&output, "Create in 'res/fonts':").is_some());
    }

    #[test]
    fn console_retains_live_fps_and_ignores_invalid_samples() {
        let mut console = EguiWidget::console();
        console.set_console_fps(59.5);
        console.set_console_fps(f32::NAN);
        console.set_console_performance(ConsolePerformance {
            fps: 60.0,
            frame_time_ms: 16.7,
            min_frame_time_ms: 15.0,
            max_frame_time_ms: 20.0,
            average_frame_time_ms: 16.8,
            ..ConsolePerformance::default()
        });
        assert!(matches!(
            console.kind(),
            EguiWidgetKind::Console { fps, frame_time_ms, .. }
                if (*fps - 60.0).abs() < f32::EPSILON
                    && (*frame_time_ms - 16.7).abs() < f32::EPSILON
        ));
    }

    #[test]
    fn console_header_shows_fps_to_the_right_without_log_output() {
        let mut scene = Scene::new();
        let object = scene.create_object("Console");
        let context = egui::Context::default();
        let mut output = context.run_ui(egui::RawInput::default(), |ui| {
            draw_console(
                ui,
                &object,
                &[],
                ConsolePerformance {
                    fps: 59.5,
                    min_fps: 30.0,
                    max_fps: 75.0,
                    average_fps: 60.0,
                    frame_time_ms: 16.7,
                    min_frame_time_ms: 15.0,
                    max_frame_time_ms: 20.0,
                    average_frame_time_ms: 16.8,
                },
            );
        });
        let text_positions = output
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                egui::Shape::Text(text) => Some((text.galley.text().to_owned(), text.pos.x)),
                _ => None,
            })
            .collect::<Vec<_>>();

        let title_x = text_positions
            .iter()
            .find(|(text, _)| text == "Console")
            .map(|(_, x)| x)
            .expect("console title is visible");
        let fps_x = text_positions
            .iter()
            .find(|(text, _)| text.starts_with("59.5 FPS"))
            .map(|(_, x)| x)
            .expect("FPS label is visible without log lines");
        assert!(
            text_positions
                .iter()
                .any(|(text, _)| text.contains("16.70 ms (min 15.00, max 20.00, avg 16.80)"))
        );
        assert!(fps_x > title_x);
        output.textures_delta.clear();
    }

    #[test]
    fn console_log_area_stays_bounded_when_output_grows() {
        let mut scene = Scene::new();
        let object = scene.create_object("Console");
        let lines = (0..1000)
            .map(|index| format!("Log line {index}"))
            .collect::<Vec<_>>();
        let context = egui::Context::default();
        let mut empty_log_rect = egui::Rect::NOTHING;
        let mut output = context.run_ui(egui::RawInput::default(), |ui| {
            empty_log_rect = draw_console(ui, &object, &[], ConsolePerformance::default());
        });
        output.textures_delta.clear();

        let mut log_rect = egui::Rect::NOTHING;
        let mut output = context.run_ui(egui::RawInput::default(), |ui| {
            log_rect = draw_console(ui, &object, &lines, ConsolePerformance::default());
        });

        assert!((log_rect.height() - empty_log_rect.height()).abs() < 0.1);
        output.textures_delta.clear();
    }

    #[test]
    fn console_dock_panel_keeps_its_resized_height_and_clips_logs_above_status() {
        let context = egui::Context::default();
        let mut scene = Scene::new();
        let mut panel = scene.create_object("Status Panel");
        panel.add_component(EguiWidget::dock_panel(DockPanelKind::Bottom));
        let console = panel.create_object("Console");
        let mut widget = EguiWidget::console();
        for index in 0..500 {
            widget.push_console_line(format!("Log line {index}"));
        }
        console.add_component(widget);
        let status = panel.create_object("Editor Status");
        status.add_component(EguiWidget::label("Ready"));
        let screen_rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let panel_frame = |time, events| {
            let mut input = egui::RawInput::default();
            input.screen_rect = Some(screen_rect);
            input.time = Some(time);
            input.events = events;
            let mut panel_rect = egui::Rect::NOTHING;
            let mut output = context.run_ui(input, |ui| {
                let before = ui.available_rect_before_wrap();
                draw_object(ui, &panel, &scene, &mut None, None, &mut None);
                let after = ui.available_rect_before_wrap();
                panel_rect =
                    egui::Rect::from_min_max(egui::pos2(before.min.x, after.max.y), before.max);
            });
            let status_y = output
                .shapes
                .iter()
                .find_map(|clipped| match &clipped.shape {
                    egui::Shape::Text(text) if text.galley.text().starts_with("Ready") => {
                        Some(text.pos.y)
                    }
                    _ => None,
                })
                .expect("status is visible");
            let log_clip_bottom = output
                .shapes
                .iter()
                .find_map(|clipped| match &clipped.shape {
                    egui::Shape::Text(text) if text.galley.text().starts_with("Log line ") => {
                        Some(clipped.clip_rect.max.y)
                    }
                    _ => None,
                })
                .expect("log text is rendered");
            let first_visible_line = output
                .shapes
                .iter()
                .filter_map(|clipped| match &clipped.shape {
                    egui::Shape::Text(text)
                        if egui::Rect::from_min_size(text.pos, text.galley.size())
                            .intersects(clipped.clip_rect) =>
                    {
                        text.galley
                            .text()
                            .strip_prefix("Log line ")?
                            .parse::<usize>()
                            .ok()
                    }
                    _ => None,
                })
                .min()
                .expect("a log line is visible");
            output.textures_delta.clear();
            (panel_rect, status_y, log_clip_bottom, first_visible_line)
        };

        let (initial_rect, _, _, _) = panel_frame(0.0, Vec::new());
        let resize_start = egui::pos2(400.0, initial_rect.min.y + 1.0);
        let _ = panel_frame(
            0.1,
            vec![
                egui::Event::PointerMoved(resize_start),
                egui::Event::PointerButton {
                    pos: resize_start,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        let resize_end = egui::pos2(resize_start.x, resize_start.y + 80.0);
        let (resized_rect, _, _, _) = panel_frame(0.2, vec![egui::Event::PointerMoved(resize_end)]);
        let (released_rect, _, _, _) = panel_frame(
            0.3,
            vec![egui::Event::PointerButton {
                pos: resize_end,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(resized_rect.height() <= initial_rect.height() - 35.0);
        for frame in 0..30 {
            console
                .get_component_mut::<EguiWidget>()
                .unwrap()
                .push_console_line(format!("Log line {}", 500 + frame));
            let (persisted_rect, status_y, log_clip_bottom, _) =
                panel_frame(0.4 + frame as f64 / 60.0, Vec::new());
            assert!(
                (persisted_rect.height() - released_rect.height()).abs() <= 1.0,
                "panel height changed from {} to {}",
                released_rect.height(),
                persisted_rect.height()
            );
            assert!(log_clip_bottom <= status_y, "logs overlap the status text");
            assert!(
                status_y < persisted_rect.max.y,
                "status is outside the panel"
            );
        }

        let (small_rect, _, _, last_visible_line) = panel_frame(1.0, Vec::new());
        let scroll_position = egui::pos2(400.0, small_rect.min.y + 45.0);
        panel_frame(1.05, vec![egui::Event::PointerMoved(scroll_position)]);
        panel_frame(
            1.1,
            vec![egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, 100.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        let (_, status_y, log_clip_bottom, scrolled_line) = panel_frame(1.15, Vec::new());
        assert!(
            scrolled_line < last_visible_line,
            "mouse wheel scrolls the log"
        );
        assert!(log_clip_bottom <= status_y);

        let resize_start = egui::pos2(400.0, small_rect.min.y + 1.0);
        panel_frame(
            1.2,
            vec![
                egui::Event::PointerMoved(resize_start),
                egui::Event::PointerButton {
                    pos: resize_start,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        let resize_end = resize_start - egui::vec2(0.0, 100.0);
        let (large_rect, _, _, _) = panel_frame(1.3, vec![egui::Event::PointerMoved(resize_end)]);
        panel_frame(
            1.4,
            vec![egui::Event::PointerButton {
                pos: resize_end,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        let (persisted_rect, _, _, _) = panel_frame(1.5, Vec::new());
        assert!(large_rect.height() >= small_rect.height() + 90.0);
        assert!((persisted_rect.height() - large_rect.height()).abs() <= 1.0);

        status
            .get_component_mut::<EguiWidget>()
            .unwrap()
            .set_label_text("Ready\nBuild complete");
        let (_, status_y, log_clip_bottom, _) = panel_frame(1.6, Vec::new());
        assert!(log_clip_bottom <= status_y);
    }

    #[test]
    fn scene_tree_objects_are_draggable_without_a_move_button() {
        let mut scene = Scene::new();
        scene.create_object("Draggable Object");
        let tree = scene.create_object("Tree");
        tree.add_component(EguiWidget::scene_tree_excluding_roots(vec![
            "Tree".to_owned(),
        ]));

        let context = egui::Context::default();
        let mut selected = None;
        let mut output = context.run_ui(egui::RawInput::default(), |ui| {
            draw_scene_tree(ui, &tree, &scene, &mut selected, None);
        });
        let text = output
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                egui::Shape::Text(text) => Some(text.galley.text().to_owned()),
                _ => None,
            })
            .collect::<Vec<_>>();

        assert!(text.iter().any(|label| label == "Draggable Object"));
        assert!(!text.iter().any(|label| label == "Move"));
        assert!(!text.iter().any(|label| label == "-"));
        assert!(
            output
                .shapes
                .iter()
                .any(|shape| matches!(shape.shape, egui::Shape::LineSegment { .. }))
        );
        output.textures_delta.clear();
    }

    #[test]
    fn scene_tree_context_menu_deletes_its_object() {
        let mut scene = Scene::new();
        let object = scene.create_object("Target");
        let tree = scene.create_object("Tree");
        tree.add_component(EguiWidget::scene_tree_excluding_roots(vec!["Tree".into()]));
        let context = egui::Context::default();
        let mut selected = None;
        let mut frame = |events| {
            context.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| draw_scene_tree(ui, &tree, &scene, &mut selected, None),
            )
        };
        let mut output = frame(vec![]);
        let position = output
            .shapes
            .iter()
            .find_map(|clipped| match &clipped.shape {
                egui::Shape::Text(text) if text.galley.text() == "Target" => {
                    Some(text.pos + egui::vec2(4.0, 6.0))
                }
                _ => None,
            })
            .unwrap();
        output.textures_delta.clear();
        for pressed in [true, false] {
            let mut output = frame(vec![
                egui::Event::PointerMoved(position),
                egui::Event::PointerButton {
                    pos: position,
                    button: egui::PointerButton::Secondary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
            output.textures_delta.clear();
        }
        let mut output = frame(vec![]);
        let delete = output
            .shapes
            .iter()
            .find_map(|clipped| match &clipped.shape {
                egui::Shape::Text(text) if text.galley.text() == "Delete" => {
                    Some(text.pos + egui::vec2(4.0, 6.0))
                }
                _ => None,
            })
            .expect("Delete is available in the context menu");
        output.textures_delta.clear();
        for pressed in [true, false] {
            let mut output = frame(vec![
                egui::Event::PointerMoved(delete),
                egui::Event::PointerButton {
                    pos: delete,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
            output.textures_delta.clear();
        }
        assert_eq!(
            tree.get_component_mut::<EguiWidget>()
                .unwrap()
                .take_delete_object_request(),
            Some(object.identity())
        );
    }

    #[test]
    fn selected_tree_objects_are_white_but_linked_scenes_remain_blue() {
        let mut scene: Scene = ron::from_str(
            r#"(children:[(name:"Linked",children:[],components:[],prefab_path:Some("res/engine.fscn"))])"#,
        ).unwrap();
        let linked = scene.find_object("Linked").unwrap();
        let normal = scene.create_object("Normal");
        let tree = scene.create_object("Tree");
        tree.add_component(EguiWidget::scene_tree_excluding_roots(vec!["Tree".into()]));
        let context = egui::Context::default();
        for (object, expected) in [
            (normal, egui::Color32::WHITE),
            (linked, egui::Color32::LIGHT_BLUE),
        ] {
            let name = object.name();
            let mut selected = Some(object);
            let mut output = context.run_ui(egui::RawInput::default(), |ui| {
                draw_scene_tree(ui, &tree, &scene, &mut selected, None);
            });
            assert!(output.shapes.iter().any(|shape| matches!(&shape.shape,
                egui::Shape::Text(text) if text.galley.text() == name
                    && text.galley.job.sections.iter().any(|section| section.format.color == expected))));
            output.textures_delta.clear();
        }
    }

    #[test]
    fn asset_selection_supports_toggle_range_and_delete_modes() {
        let mut widget = EguiWidget::file_explorer();
        let visible = ["a", "b", "c"].map(PathBuf::from);
        select_asset(&mut widget, &visible[0], &visible, egui::Modifiers::NONE);
        select_asset(&mut widget, &visible[2], &visible, egui::Modifiers::SHIFT);
        assert_eq!(widget.asset_selection, visible);
        select_asset(&mut widget, &visible[1], &visible, egui::Modifiers::CTRL);
        assert_eq!(
            widget.asset_selection,
            vec![visible[0].clone(), visible[2].clone()]
        );
        widget.request_asset_delete(false);
        assert!(!widget.asset_delete.as_ref().unwrap().permanent);
        assert_eq!(
            widget.asset_delete.as_ref().unwrap().paths,
            widget.asset_selection
        );
        widget.asset_delete = None;
        widget.request_asset_delete(true);
        assert!(widget.asset_delete.as_ref().unwrap().permanent);
    }

    #[test]
    fn pending_rename_only_marks_actual_name_changes() {
        let mut scene = Scene::new();
        let object = scene.create_object("Original");
        let mut widget = EguiWidget::inspector();
        widget.rename_edit_identity = Some(object.identity());
        widget.rename_edit_dirty = true;
        widget.rename_edit_value = "Original".into();
        assert!(!widget.has_pending_rename(&scene));
        widget.rename_edit_value = "Changed".into();
        assert!(widget.has_pending_rename(&scene));
        widget.commit_pending_rename();
        assert!(widget.has_pending_rename(&scene));
        object.set_name("Changed");
        assert!(!widget.has_pending_rename(&scene));
    }

    #[test]
    fn asset_context_menu_offers_both_delete_options_before_confirmation() {
        let mut scene = Scene::new();
        let browser = scene.create_object("Browser");
        browser.add_component(EguiWidget::file_explorer());
        let context = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 800.0));
        let frame = |events| {
            let mut output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ui| draw_file_explorer(ui, &browser),
            );
            output.textures_delta.clear();
            output
        };
        let output = frame(vec![]);
        let find = |output: &egui::FullOutput, name: &str| {
            output.shapes.iter().find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.text() == name => {
                    Some(text.pos + egui::vec2(4.0, 6.0))
                }
                _ => None,
            })
        };
        let asset = find(&output, "engine.fscn").expect("scene asset is visible");
        for pressed in [true, false] {
            frame(vec![
                egui::Event::PointerMoved(asset),
                egui::Event::PointerButton {
                    pos: asset,
                    button: egui::PointerButton::Secondary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
        }
        let output = frame(vec![]);
        assert!(find(&output, "Delete").is_some());
        let permanent =
            find(&output, "Delete Permanently").expect("permanent deletion is available");
        for pressed in [true, false] {
            frame(vec![
                egui::Event::PointerMoved(permanent),
                egui::Event::PointerButton {
                    pos: permanent,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
        }
        let widget = browser.get_component::<EguiWidget>().unwrap();
        assert!(widget.asset_delete.as_ref().is_some_and(
            |request| request.permanent && request.paths == vec![PathBuf::from("engine.fscn")]
        ));
    }

    #[test]
    fn clicking_a_scene_tree_name_selects_its_object() {
        let mut scene = Scene::new();
        let target = scene.create_object("Selectable Object");
        let tree = scene.create_object("Tree");
        tree.add_component(EguiWidget::scene_tree_excluding_roots(vec![
            "Tree".to_owned(),
        ]));

        let context = egui::Context::default();
        let screen_rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(600.0, 500.0));
        let mut selected = None;
        let mut output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(screen_rect),
                ..Default::default()
            },
            |ui| draw_scene_tree(ui, &tree, &scene, &mut selected, None),
        );
        let text = output
            .shapes
            .iter()
            .find_map(|clipped| match &clipped.shape {
                egui::Shape::Text(text) if text.galley.text() == "Selectable Object" => {
                    Some(text.pos)
                }
                _ => None,
            })
            .expect("scene tree object name is rendered");
        output.textures_delta.clear();

        let click_position = text + egui::vec2(4.0, 6.0);
        for pressed in [true, false] {
            let mut output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen_rect),
                    events: vec![
                        egui::Event::PointerMoved(click_position),
                        egui::Event::PointerButton {
                            pos: click_position,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::default(),
                        },
                    ],
                    ..Default::default()
                },
                |ui| draw_scene_tree(ui, &tree, &scene, &mut selected, None),
            );
            output.textures_delta.clear();
        }

        assert!(
            selected
                .as_ref()
                .is_some_and(|selected| selected.is_same_object(&target))
        );
    }

    #[test]
    fn dragging_a_scene_tree_name_still_requests_reparenting() {
        let mut scene = Scene::new();
        let source = scene.create_object("Drag Source");
        let target = scene.create_object("Drop Target");
        let tree = scene.create_object("Tree");
        tree.add_component(EguiWidget::scene_tree_excluding_roots(vec![
            "Tree".to_owned(),
        ]));

        let context = egui::Context::default();
        let screen_rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(600.0, 500.0));
        let mut selected = None;
        let mut output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(screen_rect),
                ..Default::default()
            },
            |ui| draw_scene_tree(ui, &tree, &scene, &mut selected, None),
        );
        let positions = output
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                egui::Shape::Text(text)
                    if ["Drag Source", "Drop Target"].contains(&text.galley.text()) =>
                {
                    Some((text.galley.text().to_owned(), text.pos))
                }
                _ => None,
            })
            .collect::<std::collections::HashMap<_, _>>();
        output.textures_delta.clear();

        let source_position = positions["Drag Source"] + egui::vec2(4.0, 6.0);
        let target_position = positions["Drop Target"] + egui::vec2(4.0, 6.0);
        let mut draw = |events: Vec<egui::Event>| {
            let mut output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen_rect),
                    events,
                    ..Default::default()
                },
                |ui| draw_scene_tree(ui, &tree, &scene, &mut selected, None),
            );
            output.textures_delta.clear();
        };

        draw(vec![
            egui::Event::PointerMoved(source_position),
            egui::Event::PointerButton {
                pos: source_position,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::default(),
            },
        ]);
        draw(vec![egui::Event::PointerMoved(target_position)]);
        draw(vec![
            egui::Event::PointerMoved(target_position),
            egui::Event::PointerButton {
                pos: target_position,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::default(),
            },
        ]);

        assert_eq!(
            tree.get_component_mut::<EguiWidget>()
                .unwrap()
                .take_reparent_request(),
            Some((source.identity(), Some(target.identity())))
        );
    }

    #[test]
    fn dragging_between_scene_tree_and_assets_sends_drop_requests() {
        let mut scene = Scene::new();
        let source = scene.create_object("Drag Source");
        let target = scene.create_object("Drop Target");
        let tree = scene.create_object("Tree");
        tree.add_component(EguiWidget::scene_tree_excluding_roots(vec![
            "Tree".into(),
            "Browser".into(),
        ]));
        let browser = scene.create_object("Browser");
        browser.add_component(EguiWidget::file_explorer());
        let context = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0));
        let mut selected = None;
        let mut frame = |events| {
            let mut output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ui| {
                    ui.columns(2, |columns| {
                        draw_scene_tree(&mut columns[0], &tree, &scene, &mut selected, None);
                        draw_file_explorer(&mut columns[1], &browser);
                    })
                },
            );
            output.textures_delta.clear();
            output
        };
        let find = |output: &egui::FullOutput, label: &str| {
            output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) if text.galley.text() == label => {
                        Some(text.pos + egui::vec2(4.0, 6.0))
                    }
                    _ => None,
                })
                .unwrap()
        };
        let output = frame(Vec::new());
        let source_pos = find(&output, "Drag Source");
        let target_pos = find(&output, "Drop Target");
        let asset_pos = find(&output, "engine.fscn");
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::default(),
        };
        frame(vec![
            egui::Event::PointerMoved(source_pos),
            button(source_pos, true),
        ]);
        frame(vec![egui::Event::PointerMoved(asset_pos)]);
        frame(vec![button(asset_pos, false)]);
        assert_eq!(
            browser
                .get_component_mut::<EguiWidget>()
                .unwrap()
                .take_save_object_request(),
            Some((source.identity(), "res/".to_owned()))
        );

        frame(vec![
            egui::Event::PointerMoved(asset_pos),
            button(asset_pos, true),
        ]);
        frame(vec![egui::Event::PointerMoved(target_pos)]);
        frame(vec![button(target_pos, false)]);
        assert_eq!(
            tree.get_component_mut::<EguiWidget>()
                .unwrap()
                .take_scene_drop_request(),
            Some(("res/engine.fscn".to_owned(), target.identity()))
        );
    }

    #[test]
    fn linked_scene_tree_items_hide_children_and_offer_localization() {
        let mut scene: Scene = ron::from_str(
            r#"(children:[(name:"Linked",children:[],components:[],prefab_path:Some("res/engine.fscn"))])"#,
        ).unwrap();
        let mut linked = scene.find_object("Linked").unwrap();
        linked.create_object("Hidden Child");
        let tree = scene.create_object("Tree");
        tree.add_component(EguiWidget::scene_tree_excluding_roots(vec!["Tree".into()]));
        let context = egui::Context::default();
        let mut selected = None;
        let mut frame = |events| {
            let mut output = context.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| draw_scene_tree(ui, &tree, &scene, &mut selected, None),
            );
            output.textures_delta.clear();
            output
        };
        let find = |output: &egui::FullOutput, label: &str| {
            output.shapes.iter().find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.text() == label => {
                    Some(text.pos + egui::vec2(4.0, 5.0))
                }
                _ => None,
            })
        };
        let output = frame(Vec::new());
        assert!(find(&output, "Hidden Child").is_none());
        let position = find(&output, "Linked").unwrap();
        assert!(output.shapes.iter().any(|shape| matches!(
            &shape.shape,
            egui::Shape::Text(text)
                if text.galley.text() == "Linked"
                    && text.galley.job.sections.iter().any(|section| section.format.color == egui::Color32::LIGHT_BLUE)
        )));
        let mut opened = None;
        for _ in 0..2 {
            for pressed in [true, false] {
                frame(vec![
                    egui::Event::PointerMoved(position),
                    egui::Event::PointerButton {
                        pos: position,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ]);
                if let Some(path) = tree
                    .get_component_mut::<EguiWidget>()
                    .unwrap()
                    .take_open_linked_request()
                {
                    opened = Some(path);
                }
            }
        }
        assert_eq!(opened, Some("res/engine.fscn".to_owned()));
        for pressed in [true, false] {
            frame(vec![
                egui::Event::PointerMoved(position),
                egui::Event::PointerButton {
                    pos: position,
                    button: egui::PointerButton::Secondary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
        }
        let output = frame(Vec::new());
        let local = find(&output, "Make Local").unwrap();
        for pressed in [true, false] {
            frame(vec![
                egui::Event::PointerMoved(local),
                egui::Event::PointerButton {
                    pos: local,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
        }
        assert_eq!(
            tree.get_component_mut::<EguiWidget>()
                .unwrap()
                .take_make_local_request(),
            Some(linked.identity())
        );
    }

    #[test]
    fn scene_tree_header_shows_name_back_and_inline_add() {
        let mut scene = Scene::new();
        let tree = scene.create_object("Tree");
        let mut widget = EguiWidget::scene_tree_excluding_roots(vec!["Tree".into()]);
        widget.set_scene_tree_header("Level One", true);
        tree.add_component(widget);
        let context = egui::Context::default();
        let mut selected = None;
        let mut frame = |events| {
            let mut output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(600.0, 400.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| draw_scene_tree(ui, &tree, &scene, &mut selected, None),
            );
            output.textures_delta.clear();
            output
        };
        let output = frame(Vec::new());
        let position = |label: &str| {
            output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) if text.galley.text() == label => Some(text.pos),
                    _ => None,
                })
                .unwrap()
        };
        let back = position("<");
        let title = position("Level One");
        let add = position("+");
        assert!(back.x < title.x && title.x < add.x);
        assert!((title.y - add.y).abs() < 5.0);
        let back = back + egui::vec2(3.0, 5.0);
        for pressed in [true, false] {
            frame(vec![
                egui::Event::PointerMoved(back),
                egui::Event::PointerButton {
                    pos: back,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
        }
        assert!(
            tree.get_component_mut::<EguiWidget>()
                .unwrap()
                .take_scene_back_request()
        );
    }
}
