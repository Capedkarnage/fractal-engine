use egui::Ui;
use serde::{Deserialize, Serialize};
use std::{
    any::Any,
    cell::RefCell,
    path::{Component as PathComponent, Path, PathBuf},
    rc::Rc,
};

use crate::core::scene::Scene;
use crate::core::scene::{Component, ComponentField, Object};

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

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EguiWidget {
    kind: EguiWidgetKind,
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
    pending_remove_component: Option<String>,
    #[serde(skip)]
    pending_reparent: Option<(usize, Option<usize>)>,
    #[serde(skip)]
    pending_mesh_asset: Option<String>,
    #[serde(skip)]
    pending_prefab_asset: Option<String>,
    #[serde(skip)]
    pending_asset_refresh: bool,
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

    pub fn take_delete_object_request(&mut self) -> Option<usize> {
        match &mut self.kind {
            EguiWidgetKind::SceneTree { delete_object, .. } => delete_object.take(),
            _ => None,
        }
    }

    pub fn take_reparent_request(&mut self) -> Option<(usize, Option<usize>)> {
        self.pending_reparent.take()
    }

    pub fn take_mesh_asset_request(&mut self) -> Option<String> {
        self.pending_mesh_asset.take()
    }

    pub fn take_prefab_asset_request(&mut self) -> Option<String> {
        self.pending_prefab_asset.take()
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

    pub fn take_remove_component_request(&mut self) -> Option<String> {
        self.pending_remove_component.take()
    }

    pub fn push_console_line(&mut self, line: impl Into<String>) {
        if let EguiWidgetKind::Console { lines, .. } = &mut self.kind {
            lines.push(line.into());
            if lines.len() > 500 {
                lines.drain(..lines.len() - 500);
            }
        }
    }

    fn new(kind: EguiWidgetKind) -> Self {
        Self {
            kind,
            excluded_root_names: Vec::new(),
            component_options: Vec::new(),
            component_search: String::new(),
            component_menu_open: false,
            pending_create_root: false,
            pending_selected_component: None,
            pending_rename: None,
            rename_edit_identity: None,
            rename_edit_value: String::new(),
            rename_edit_dirty: false,
            pending_remove_component: None,
            pending_reparent: None,
            pending_mesh_asset: None,
            pending_prefab_asset: None,
            pending_asset_refresh: false,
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

pub(crate) fn draw_object(
    ui: &mut Ui,
    object: &Object,
    scene: &Scene,
    selected: &mut Option<Object>,
    tree_root: Option<&Object>,
    viewport_rect: &mut Option<egui::Rect>,
) {
    let widget = object
        .get_component::<EguiWidget>()
        .map(|widget| widget.kind().clone());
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
            ui.label(text);
            draw_children(ui, &children, scene, selected, tree_root, viewport_rect);
        }
        Some(EguiWidgetKind::Button { text }) => {
            if ui.button(text).clicked() {
                object.activated().emit(&());
            }
            draw_children(ui, &children, scene, selected, tree_root, viewport_rect);
        }
        Some(EguiWidgetKind::ToggleButton {
            text,
            selected: is_selected,
        }) => {
            if ui.selectable_label(is_selected, text).clicked() {
                object.activated().emit(&());
            }
            draw_children(ui, &children, scene, selected, tree_root, viewport_rect);
        }
        Some(EguiWidgetKind::MenuButton { text }) => {
            ui.menu_button(text, |ui| {
                draw_children(ui, &children, scene, selected, tree_root, viewport_rect)
            });
        }
        Some(EguiWidgetKind::TextInput { .. }) => {
            if let Some(mut widget) = object.get_component_mut::<EguiWidget>()
                && let EguiWidgetKind::TextInput { text, hint } = widget.kind_mut()
            {
                ui.add(
                    egui::TextEdit::singleline(text)
                        .hint_text(hint.as_str())
                        .desired_width(140.0),
                );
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
            match position {
                DockPanelKind::Top => {
                    egui::Panel::top(id).resizable(true).show(ui, |ui| {
                        draw_children(ui, &children, scene, selected, tree_root, viewport_rect)
                    });
                }
                DockPanelKind::Left => {
                    egui::Panel::left(id)
                        .default_size(250.0)
                        .resizable(true)
                        .show(ui, |ui| {
                            draw_children(ui, &children, scene, selected, tree_root, viewport_rect)
                        });
                }
                DockPanelKind::Right => {
                    egui::Panel::right(id)
                        .default_size(260.0)
                        .resizable(true)
                        .show(ui, |ui| {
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
                        });
                }
                DockPanelKind::Bottom => {
                    egui::Panel::bottom(id)
                        .default_size(180.0)
                        .min_size(96.0)
                        .max_size(320.0)
                        .resizable(true)
                        .show(ui, |ui| {
                            draw_children(ui, &children, scene, selected, tree_root, viewport_rect)
                        });
                }
                DockPanelKind::Central => {
                    egui::CentralPanel::no_frame().show(ui, |ui| {
                        *viewport_rect = Some(ui.max_rect());
                        draw_children(ui, &children, scene, selected, tree_root, viewport_rect)
                    });
                }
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
                draw_inspector(ui, object, selected.as_ref(), &mut widget);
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

    let centered_group = &children[1];
    let centered_children = centered_group.children().collect::<Vec<_>>();
    let is_horizontal_group = centered_group
        .get_component::<EguiWidget>()
        .is_some_and(|widget| matches!(widget.kind(), EguiWidgetKind::Horizontal));
    let button_widths = centered_children
        .iter()
        .map(|child| {
            let Some(widget) = child.get_component::<EguiWidget>() else {
                return ui.spacing().interact_size.x;
            };
            let EguiWidgetKind::Button { text } = widget.kind() else {
                return ui.spacing().interact_size.x;
            };
            let font_id = ui.style().text_styles[&egui::TextStyle::Button].clone();
            let text_color = ui.visuals().text_color();
            let text_width = ui
                .painter()
                .layout_no_wrap(text.clone(), font_id, text_color)
                .size()
                .x;
            (text_width + ui.spacing().button_padding.x * 2.0).max(ui.spacing().interact_size.x)
        })
        .sum::<f32>()
        + ui.spacing().item_spacing.x * centered_children.len().saturating_sub(1) as f32;

    ui.columns(3, |columns| {
        draw_object(
            &mut columns[0],
            &children[0],
            scene,
            selected,
            tree_root,
            viewport_rect,
        );
        columns[1].with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
            if is_horizontal_group {
                ui.horizontal(|ui| {
                    ui.add_space(((ui.available_width() - button_widths) * 0.5).max(0.0));
                    draw_children(
                        ui,
                        &centered_children,
                        scene,
                        selected,
                        tree_root,
                        viewport_rect,
                    );
                });
            } else {
                draw_object(
                    ui,
                    centered_group,
                    scene,
                    selected,
                    tree_root,
                    viewport_rect,
                );
            }
        });
        draw_children(
            &mut columns[2],
            &children[2..],
            scene,
            selected,
            tree_root,
            viewport_rect,
        );
    });
}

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
    let mut pending_reparent = None;
    let excluded_root_names = tree_widget
        .get_component::<EguiWidget>()
        .map(|widget| widget.excluded_root_names.clone())
        .unwrap_or_default();
    let tree_height = (ui.available_height() * 0.55).clamp(90.0, 420.0);
    egui::ScrollArea::vertical()
        .id_salt(tree_widget.identity())
        .max_height(tree_height)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            let heading = ui.heading("Scene");
            if let Some(source) = heading.dnd_release_payload::<usize>() {
                pending_reparent = Some((*source, None));
            }
            if let Some(root) = tree_root {
                draw_tree_object(
                    ui,
                    root,
                    0,
                    selected,
                    &mut create_child_for,
                    &mut delete_object,
                    &mut pending_reparent,
                );
            } else {
                ui.horizontal(|ui| {
                    create_root_object = ui
                        .small_button("+")
                        .on_hover_text("Create empty root object")
                        .clicked();
                });
                ui.separator();
                for root in scene.objects().filter(|root| {
                    !excluded_root_names
                        .iter()
                        .any(|excluded_name| root.name() == *excluded_name)
                }) {
                    draw_tree_object(
                        ui,
                        &root,
                        1,
                        selected,
                        &mut create_child_for,
                        &mut delete_object,
                        &mut pending_reparent,
                    );
                }
            }
        });
    if let Some(mut widget) = tree_widget.get_component_mut::<EguiWidget>() {
        widget.pending_create_root = create_root_object;
        widget.pending_reparent = pending_reparent;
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
    selected: &mut Option<Object>,
    create_child_for: &mut Option<usize>,
    delete_object: &mut Option<usize>,
    pending_reparent: &mut Option<(usize, Option<usize>)>,
) {
    let (selection, add_child, delete) = ui
        .horizontal(|ui| {
            ui.add_space(depth as f32 * 14.0);
            let selection = ui
                .add(
                    egui::Button::selectable(
                        selected
                            .as_ref()
                            .is_some_and(|item| object.is_same_object(item)),
                        object.name(),
                    )
                    .sense(egui::Sense::click_and_drag()),
                )
                .on_hover_text("Drag to reparent");
            selection.dnd_set_drag_payload(object.identity());
            if let Some(source) = selection.dnd_release_payload::<usize>() {
                *pending_reparent = Some((*source, Some(object.identity())));
            }
            let add_child = ui.small_button("+").on_hover_text("Create empty child");
            let delete = ui
                .small_button("-")
                .on_hover_text("Delete object")
                .clicked();
            (selection, add_child.clicked(), delete)
        })
        .inner;
    if selection.clicked() {
        *selected = Some(object.clone_handle());
    }
    if add_child {
        *create_child_for = Some(object.identity());
    }
    if delete {
        *delete_object = Some(object.identity());
    }

    for child in object.children() {
        draw_tree_object(
            ui,
            &child,
            depth + 1,
            selected,
            create_child_for,
            delete_object,
            pending_reparent,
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
) {
    let Some(object) = selected else {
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

fn draw_file_explorer(ui: &mut Ui, object: &Object) {
    let Some(mut widget) = object.get_component_mut::<EguiWidget>() else {
        return;
    };
    let script_tools_handle = Rc::clone(&widget.script_tools);
    let EguiWidgetKind::FileExplorer { current_directory } = widget.kind_mut() else {
        return;
    };

    ui.separator();
    ui.heading("Assets");
    ui.weak("Select an object, then load an OBJ or instantiate an FSCN prefab.");

    #[cfg(target_arch = "wasm32")]
    ui.weak("Filesystem browsing is unavailable in the browser.");

    #[cfg(not(target_arch = "wasm32"))]
    {
        let mut directory = normalize_asset_directory(current_directory);
        let mut navigate_to = None;
        let mut pending_mesh_asset = None;
        let mut pending_prefab_asset = None;
        ui.horizontal(|ui| {
            if ui
                .add_enabled(!directory.as_os_str().is_empty(), egui::Button::new("Up"))
                .clicked()
            {
                directory.pop();
                navigate_to = Some(directory.clone());
            }
            ui.label(format!(
                "res/{}",
                directory.to_string_lossy().replace('\\', "/")
            ));
        });
        script_tools::draw(ui, &script_tools_handle, &directory);

        let filesystem_path = Path::new("res").join(&directory);
        match std::fs::read_dir(&filesystem_path) {
            Ok(entries) => {
                let mut folders = Vec::new();
                let mut meshes = Vec::new();
                let mut prefabs = Vec::new();
                let mut scripts = Vec::new();
                egui::ScrollArea::vertical()
                    .id_salt(("file_explorer", object.identity()))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for entry in entries {
                            let entry = match entry {
                                Ok(entry) => entry,
                                Err(error) => {
                                    ui.colored_label(
                                        egui::Color32::LIGHT_RED,
                                        format!("Could not read asset entry: {error}"),
                                    );
                                    continue;
                                }
                            };
                            let file_type = match entry.file_type() {
                                Ok(file_type) => file_type,
                                Err(error) => {
                                    ui.colored_label(
                                        egui::Color32::LIGHT_RED,
                                        format!("Could not inspect asset: {error}"),
                                    );
                                    continue;
                                }
                            };
                            let name = entry.file_name().to_string_lossy().into_owned();
                            let relative_path = directory.join(&name);
                            if file_type.is_dir() {
                                folders.push((name, relative_path));
                            } else if file_type.is_file()
                                && entry.path().extension().is_some_and(|extension| {
                                    extension.to_string_lossy().eq_ignore_ascii_case("obj")
                                })
                            {
                                meshes.push((name, relative_path));
                            } else if file_type.is_file()
                                && entry.path().extension().is_some_and(|extension| {
                                    extension.to_string_lossy().eq_ignore_ascii_case("fscn")
                                })
                            {
                                prefabs.push((name, relative_path));
                            } else if file_type.is_file()
                                && entry.path().extension().is_some_and(|extension| {
                                    extension.to_string_lossy().eq_ignore_ascii_case("rs")
                                })
                            {
                                scripts.push((name, relative_path));
                            }
                        }

                        folders.sort_by(|left, right| left.0.cmp(&right.0));
                        meshes.sort_by(|left, right| left.0.cmp(&right.0));
                        prefabs.sort_by(|left, right| left.0.cmp(&right.0));
                        scripts.sort_by(|left, right| left.0.cmp(&right.0));
                        for (name, relative_path) in folders {
                            if ui.button(format!("[DIR] {name}")).clicked() {
                                navigate_to = Some(relative_path);
                            }
                        }
                        for (name, relative_path) in meshes {
                            ui.horizontal(|ui| {
                                ui.label(name);
                                if ui.small_button("Load").clicked() {
                                    pending_mesh_asset =
                                        Some(relative_path.to_string_lossy().replace('\\', "/"));
                                }
                            });
                        }
                        for (name, relative_path) in prefabs {
                            ui.horizontal(|ui| {
                                ui.label(name);
                                if ui.small_button("Instantiate").clicked() {
                                    pending_prefab_asset = Some(
                                        Path::new("res")
                                            .join(relative_path)
                                            .to_string_lossy()
                                            .replace('\\', "/"),
                                    );
                                }
                            });
                        }
                        for (name, relative_path) in scripts {
                            ui.horizontal(|ui| {
                                ui.label(name);
                                if ui.small_button("Open").clicked() {
                                    script_tools::open_script(
                                        &script_tools_handle,
                                        &Path::new("res").join(relative_path),
                                    );
                                }
                            });
                        }
                    });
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
            *current_directory = path.to_string_lossy().replace('\\', "/");
        }
        widget.pending_mesh_asset = pending_mesh_asset;
        widget.pending_prefab_asset = pending_prefab_asset;
    }
}

fn draw_console(
    ui: &mut Ui,
    object: &Object,
    lines: &[String],
    performance: ConsolePerformance,
) -> egui::Rect {
    ui.horizontal(|ui| {
        ui.heading("Console");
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
    let status_height = ui.spacing().interact_size.y;
    let max_log_height = (ui.available_height() - status_height)
        .min(200.0)
        .max(ui.spacing().interact_size.y);
    let (log_rect, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), max_log_height),
        egui::Sense::hover(),
    );
    let mut log_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(log_rect)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    egui::ScrollArea::vertical()
        .id_salt(object.identity())
        .max_height(log_rect.height())
        .auto_shrink([false, false])
        .stick_to_bottom(true)
        .show(&mut log_ui, |ui| {
            if lines.is_empty() {
                ui.weak("No output.");
            }
            for line in lines {
                ui.monospace(line);
            }
        })
        .inner_rect;
    log_rect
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
    fn file_explorer_exposes_external_script_actions() {
        let mut scene = Scene::new();
        let explorer = scene.create_object("File Explorer");
        let mut widget = EguiWidget::file_explorer();
        if let EguiWidgetKind::FileExplorer { current_directory } = widget.kind_mut() {
            *current_directory = "scripts".to_owned();
        }
        explorer.add_component(widget);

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

        assert!(text.contains("New Rust Script"));
        assert!(text.contains("Compile Scripts"));
        assert!(text.contains("move_right.rs"));
        assert!(text.contains("Open"));
        output.textures_delta.clear();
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

        assert!(log_rect.height() <= 200.0);
        assert!((log_rect.height() - empty_log_rect.height()).abs() < 0.1);
        output.textures_delta.clear();
    }

    #[test]
    fn console_dock_panel_keeps_its_resized_height_when_logs_grow() {
        let context = egui::Context::default();
        let mut scene = Scene::new();
        let object = scene.create_object("Console");
        let lines = (0..1000)
            .map(|index| format!("Log line {index}"))
            .collect::<Vec<_>>();
        let screen_rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let panel_frame = |time, events, log_lines: &[String]| {
            let mut input = egui::RawInput::default();
            input.screen_rect = Some(screen_rect);
            input.time = Some(time);
            input.events = events;
            let mut panel_rect = egui::Rect::NOTHING;
            let mut output = context.run_ui(input, |ui| {
                let response = egui::Panel::bottom(egui::IdSalt::new("console-resize-test"))
                    .default_size(180.0)
                    .min_size(96.0)
                    .max_size(320.0)
                    .resizable(true)
                    .show(ui, |ui| {
                        draw_console(ui, &object, log_lines, ConsolePerformance::default());
                    });
                panel_rect = response.response.rect;
            });
            output.textures_delta.clear();
            panel_rect
        };

        let initial_rect = panel_frame(0.0, Vec::new(), &[]);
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
            &[],
        );
        let resize_end = egui::pos2(resize_start.x, resize_start.y - 60.0);
        let resized_rect = panel_frame(0.2, vec![egui::Event::PointerMoved(resize_end)], &[]);
        let persisted_rect = panel_frame(
            0.3,
            vec![egui::Event::PointerButton {
                pos: resize_end,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
            &lines,
        );

        assert!(resized_rect.height() >= initial_rect.height() + 40.0);
        assert!((persisted_rect.height() - resized_rect.height()).abs() < 0.1);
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
        output.textures_delta.clear();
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
}
