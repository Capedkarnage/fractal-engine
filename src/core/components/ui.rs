// SPDX-License-Identifier: MPL-2.0
use egui::Ui;
use serde::{Deserialize, Serialize};
use std::{any::Any, collections::HashMap};
#[cfg(feature = "editor")]
use std::{
    cell::RefCell,
    path::{Component as PathComponent, Path, PathBuf},
    rc::Rc,
};

use crate::{
    core::scene::Scene,
    theme::{COMPILE, DARKACCENT, ERROR, EXPLANATION, INFO, LIGHTACCENT, RUNNING, WARNING},
};
use crate::{
    core::scene::{Component, ComponentField, Object},
    theme::TEXT_PRIMARY,
};

#[cfg(feature = "editor")]
mod asset_deletion;
#[cfg(feature = "editor")]
pub(crate) mod component_properties;
#[cfg(feature = "editor")]
mod editor;
#[cfg(feature = "editor")]
mod script_tools;
#[cfg(feature = "editor")]
pub use editor::{AssetFilter, EditorPanelLayout, editor_panel_layout, set_editor_panel_layout};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg(feature = "editor")]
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
    #[cfg(feature = "editor")]
    EditorRoot,
    #[cfg(feature = "editor")]
    DockPanel {
        position: DockPanelKind,
    },
    Viewport {
        width: f32,
        height: f32,
    },
    #[cfg(feature = "editor")]
    Toolbar,
    #[cfg(feature = "editor")]
    SceneTree {
        create_child_for: Option<usize>,
        delete_object: Option<usize>,
    },
    #[cfg(feature = "editor")]
    FileExplorer {
        current_directory: String,
    },
    #[cfg(feature = "editor")]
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
    #[cfg(feature = "editor")]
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
    #[cfg(feature = "editor")]
    #[serde(default)]
    excluded_root_names: Vec<String>,
    #[cfg(feature = "editor")]
    #[serde(default)]
    component_options: Vec<String>,
    #[cfg(feature = "editor")]
    #[serde(default)]
    component_search: String,
    #[cfg(feature = "editor")]
    #[serde(default)]
    component_menu_open: bool,
    #[cfg(feature = "editor")]
    #[serde(skip)]
    pending_create_root: bool,
    #[cfg(feature = "editor")]
    #[serde(skip)]
    scene_tree_title: String,
    #[cfg(feature = "editor")]
    #[serde(skip)]
    scene_tree_can_go_back: bool,
    #[cfg(feature = "editor")]
    #[serde(skip)]
    pending_scene_back: bool,
    #[cfg(feature = "editor")]
    #[serde(skip)]
    pending_selected_component: Option<String>,
    #[cfg(feature = "editor")]
    #[serde(skip)]
    pending_rename: Option<(usize, String)>,
    #[cfg(feature = "editor")]
    #[serde(skip)]
    rename_edit_identity: Option<usize>,
    #[cfg(feature = "editor")]
    #[serde(skip)]
    rename_edit_value: String,
    #[cfg(feature = "editor")]
    #[serde(skip)]
    rename_edit_dirty: bool,
    #[cfg(feature = "editor")]
    #[serde(skip)]
    rename_focus_requested: bool,
    #[cfg(feature = "editor")]
    #[serde(skip)]
    pending_remove_component: Option<String>,
    #[cfg(feature = "editor")]
    #[serde(skip)]
    pending_reparent: Option<(usize, Option<usize>)>,
    #[cfg(feature = "editor")]
    #[serde(skip)]
    pending_scene_drop: Option<(String, usize)>,
    #[cfg(feature = "editor")]
    #[serde(skip)]
    pending_make_local: Option<usize>,
    #[cfg(feature = "editor")]
    #[serde(skip)]
    pending_open_linked: Option<String>,
    #[cfg(feature = "editor")]
    #[serde(skip)]
    pending_save_object: Option<(usize, String)>,
    #[cfg(feature = "editor")]
    #[serde(skip)]
    pending_mesh_asset: Option<String>,
    #[cfg(feature = "editor")]
    #[serde(skip)]
    pending_prefab_asset: Option<String>,
    #[cfg(feature = "editor")]
    #[serde(skip)]
    pending_main_scene: Option<String>,
    #[cfg(feature = "editor")]
    #[serde(skip)]
    pending_open_scene: Option<String>,
    #[cfg(feature = "editor")]
    #[serde(skip)]
    asset_search: String,
    #[cfg(feature = "editor")]
    #[serde(skip)]
    asset_selection: Vec<PathBuf>,
    #[cfg(feature = "editor")]
    #[serde(skip)]
    asset_selection_anchor: Option<PathBuf>,
    #[cfg(feature = "editor")]
    #[serde(skip)]
    asset_browser_focused: bool,
    #[cfg(feature = "editor")]
    #[serde(skip)]
    asset_delete: Option<asset_deletion::DeleteRequest>,
    #[cfg(feature = "editor")]
    #[serde(skip)]
    asset_delete_status: String,
    #[cfg(feature = "editor")]
    #[serde(skip)]
    asset_filter: AssetFilter,
    #[cfg(feature = "editor")]
    #[serde(skip)]
    pending_asset_rename: Option<(PathBuf, String)>,
    #[cfg(feature = "editor")]
    #[serde(skip)]
    asset_rename_error: Option<String>,
    #[cfg(feature = "editor")]
    #[serde(skip)]
    pending_asset_refresh: bool,
    #[serde(skip)]
    console_collapsed: bool,
    #[cfg(feature = "editor")]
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

    /// Displays the viewport on the same object, filling the available space by default.
    pub fn viewport() -> Self {
        Self::new(EguiWidgetKind::Viewport {
            width: 0.0,
            height: 0.0,
        })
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

    pub fn console_collapsed(&self) -> bool {
        self.console_collapsed
    }

    pub fn set_console_collapsed(&mut self, collapsed: bool) {
        self.console_collapsed = collapsed;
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
            #[cfg(feature = "editor")]
            excluded_root_names: Vec::new(),
            #[cfg(feature = "editor")]
            component_options: Vec::new(),
            #[cfg(feature = "editor")]
            component_search: String::new(),
            #[cfg(feature = "editor")]
            component_menu_open: false,
            #[cfg(feature = "editor")]
            pending_create_root: false,
            #[cfg(feature = "editor")]
            scene_tree_title: String::new(),
            #[cfg(feature = "editor")]
            scene_tree_can_go_back: false,
            #[cfg(feature = "editor")]
            pending_scene_back: false,
            #[cfg(feature = "editor")]
            pending_selected_component: None,
            #[cfg(feature = "editor")]
            pending_rename: None,
            #[cfg(feature = "editor")]
            rename_edit_identity: None,
            #[cfg(feature = "editor")]
            rename_edit_value: String::new(),
            #[cfg(feature = "editor")]
            rename_edit_dirty: false,
            #[cfg(feature = "editor")]
            rename_focus_requested: false,
            #[cfg(feature = "editor")]
            pending_remove_component: None,
            #[cfg(feature = "editor")]
            pending_reparent: None,
            #[cfg(feature = "editor")]
            pending_scene_drop: None,
            #[cfg(feature = "editor")]
            pending_make_local: None,
            #[cfg(feature = "editor")]
            pending_open_linked: None,
            #[cfg(feature = "editor")]
            pending_save_object: None,
            #[cfg(feature = "editor")]
            pending_mesh_asset: None,
            #[cfg(feature = "editor")]
            pending_prefab_asset: None,
            #[cfg(feature = "editor")]
            pending_main_scene: None,
            #[cfg(feature = "editor")]
            pending_open_scene: None,
            #[cfg(feature = "editor")]
            asset_search: String::new(),
            #[cfg(feature = "editor")]
            asset_selection: Vec::new(),
            #[cfg(feature = "editor")]
            asset_selection_anchor: None,
            #[cfg(feature = "editor")]
            asset_browser_focused: false,
            #[cfg(feature = "editor")]
            asset_delete: None,
            #[cfg(feature = "editor")]
            asset_delete_status: String::new(),
            #[cfg(feature = "editor")]
            asset_filter: AssetFilter::default(),
            #[cfg(feature = "editor")]
            pending_asset_refresh: false,
            #[cfg(feature = "editor")]
            pending_asset_rename: None,
            #[cfg(feature = "editor")]
            asset_rename_error: None,
            console_collapsed: false,
            #[cfg(feature = "editor")]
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
        #[cfg(feature = "editor")]
        {
            editor::widget_editor_fields(self)
        }
        #[cfg(not(feature = "editor"))]
        {
            Vec::new()
        }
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
                    ui.painter().image(*texture, rect, uv, TEXT_PRIMARY);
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
        #[cfg(feature = "editor")]
        Some(kind) => editor::draw_editor_widget_contents(
            ui,
            object,
            scene,
            selected,
            tree_root,
            viewport_rect,
            kind,
            &children,
        ),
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
                    ConsoleLevel::Info => INFO,
                    ConsoleLevel::Warning => WARNING,
                    ConsoleLevel::Error => ERROR,
                    ConsoleLevel::Compile => COMPILE,
                    ConsoleLevel::Running => RUNNING,
                    ConsoleLevel::Success => DARKACCENT,
                    ConsoleLevel::EngineAction => LIGHTACCENT,
                    ConsoleLevel::Explanation => EXPLANATION,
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

#[cfg(feature = "editor")]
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
