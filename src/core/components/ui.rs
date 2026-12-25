use std::any::Any;

use cgmath::Vector2;
use serde::{Deserialize, Serialize};

use crate::core::{
    input::Input,
    render::Texture,
    scene::{Component, Object, Scene},
};
use winit::event::MouseButton;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
/// One Roblox-style UDim value: a parent-relative fraction plus a pixel offset.
pub struct UiDimension {
    scale: f32,
    offset: f32,
}

impl UiDimension {
    pub fn new(scale: f32, offset: f32) -> Self {
        Self {
            scale: finite_or(scale, 0.0),
            offset: finite_or(offset, 0.0),
        }
    }

    pub fn scale(&self) -> f32 {
        self.scale
    }

    pub fn offset(&self) -> f32 {
        self.offset
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
/// A pair of UDim values, used for both position and size.
pub struct UiSize {
    x: UiDimension,
    y: UiDimension,
}

impl UiSize {
    pub fn new(x: UiDimension, y: UiDimension) -> Self {
        Self { x, y }
    }

    pub fn from_offset(width: f32, height: f32) -> Self {
        Self::new(UiDimension::new(0.0, width), UiDimension::new(0.0, height))
    }

    pub fn from_scale(width: f32, height: f32) -> Self {
        Self::new(UiDimension::new(width, 0.0), UiDimension::new(height, 0.0))
    }

    pub fn from_scale_and_offset(scale_x: f32, scale_y: f32, offset_x: f32, offset_y: f32) -> Self {
        Self::new(
            UiDimension::new(scale_x, offset_x),
            UiDimension::new(scale_y, offset_y),
        )
    }

    pub fn x(&self) -> UiDimension {
        self.x
    }

    pub fn y(&self) -> UiDimension {
        self.y
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
/// Screen-space layout shared by UI widgets on the same object.
///
/// Scale is relative to the parent rectangle (the window for scene roots);
/// offsets are pixels. The normalized anchor point is placed at the position.
pub struct UiLayout {
    position: UiSize,
    size: UiSize,
    #[serde(default)]
    anchor_point: Option<Vector2<f32>>,
    z_index: i32,
    visible: bool,
}

impl UiLayout {
    pub fn new(position: UiSize, size: UiSize) -> Self {
        Self {
            position,
            size,
            anchor_point: None,
            z_index: 0,
            visible: true,
        }
    }

    pub fn position(&self) -> UiSize {
        self.position
    }

    pub fn set_position(&mut self, position: UiSize) {
        self.position = position;
    }

    pub fn size(&self) -> UiSize {
        self.size
    }

    pub fn set_size(&mut self, size: UiSize) {
        self.size = size;
    }

    pub fn anchor_point(&self) -> Vector2<f32> {
        let anchor_point = self.anchor_point.unwrap_or_else(|| Vector2::new(0.0, 0.0));
        Vector2::new(
            finite_or(anchor_point.x, 0.0).clamp(0.0, 1.0),
            finite_or(anchor_point.y, 0.0).clamp(0.0, 1.0),
        )
    }

    /// Sets the normalized point of this element that is placed at its position.
    pub fn set_anchor_point(&mut self, anchor_point: Vector2<f32>) {
        self.anchor_point = Some(Vector2::new(
            finite_or(anchor_point.x, 0.0).clamp(0.0, 1.0),
            finite_or(anchor_point.y, 0.0).clamp(0.0, 1.0),
        ));
    }

    pub fn clear_anchor_point(&mut self) {
        self.anchor_point = None;
    }

    pub fn z_index(&self) -> i32 {
        self.z_index
    }

    pub fn set_z_index(&mut self, z_index: i32) {
        self.z_index = z_index;
    }

    pub fn is_visible(&self) -> bool {
        self.visible
    }

    pub fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
    }
}

impl Default for UiLayout {
    fn default() -> Self {
        Self::new(UiSize::default(), UiSize::default())
    }
}

#[typetag::serde(name = "engine.ui_layout")]
impl Component for UiLayout {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct UiFrame {
    color: [f32; 4],
}

impl UiFrame {
    pub fn new(color: [f32; 4]) -> Self {
        Self {
            color: sanitize_color(color),
        }
    }

    pub fn color(&self) -> [f32; 4] {
        sanitize_color(self.color)
    }

    pub fn set_color(&mut self, color: [f32; 4]) {
        self.color = sanitize_color(color);
    }
}

#[typetag::serde(name = "engine.ui_frame")]
impl Component for UiFrame {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn required_components(&self) -> Vec<crate::core::scene::ComponentType> {
        vec![crate::core::scene::ComponentType::of::<UiLayout>()]
    }
}

#[derive(Serialize, Deserialize)]
pub struct UiImage {
    image_path: String,
    tint: [f32; 4],
    #[serde(skip)]
    texture: Option<std::rc::Rc<Texture>>,
}

impl UiImage {
    pub fn new(image_path: impl Into<String>) -> Self {
        Self {
            image_path: image_path.into(),
            tint: [1.0; 4],
            texture: None,
        }
    }

    pub fn image_path(&self) -> &str {
        &self.image_path
    }

    pub fn tint(&self) -> [f32; 4] {
        sanitize_color(self.tint)
    }

    pub fn set_tint(&mut self, tint: [f32; 4]) {
        self.tint = sanitize_color(tint);
    }

    pub fn texture(&self) -> Option<&std::rc::Rc<Texture>> {
        self.texture.as_ref()
    }

    pub fn set_texture(&mut self, texture: std::rc::Rc<Texture>) {
        self.texture = Some(texture);
    }
}

#[typetag::serde(name = "engine.ui_image")]
impl Component for UiImage {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn required_components(&self) -> Vec<crate::core::scene::ComponentType> {
        vec![crate::core::scene::ComponentType::of::<UiLayout>()]
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
/// Displays the `Viewport` on this object in its `UiLayout` rectangle.
pub struct UiViewport;

impl UiViewport {
    pub fn new() -> Self {
        Self
    }
}

#[typetag::serde(name = "engine.ui_viewport")]
impl Component for UiViewport {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn required_components(&self) -> Vec<crate::core::scene::ComponentType> {
        vec![
            crate::core::scene::ComponentType::of::<UiLayout>(),
            crate::core::scene::ComponentType::of::<crate::core::components::viewport::Viewport>(),
        ]
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
/// A screen-space label rendered with an antialiased TrueType font.
pub struct UiText {
    text: String,
    color: [f32; 4],
    text_size: f32,
    #[serde(default)]
    font_path: Option<String>,
}

impl UiText {
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            color: [1.0; 4],
            text_size: 16.0,
            font_path: None,
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn set_text(&mut self, text: impl Into<String>) {
        self.text = text.into();
    }

    pub fn color(&self) -> [f32; 4] {
        sanitize_color(self.color)
    }

    pub fn set_color(&mut self, color: [f32; 4]) {
        self.color = sanitize_color(color);
    }

    pub fn text_size(&self) -> f32 {
        finite_or(self.text_size, 16.0).max(1.0)
    }

    pub fn set_text_size(&mut self, text_size: f32) {
        self.text_size = finite_or(text_size, 16.0).max(1.0);
    }

    /// Returns the font asset path, or `None` for the built-in Inter font.
    pub fn font_path(&self) -> Option<&str> {
        self.font_path.as_deref()
    }

    /// Selects a TrueType font asset under `res/`.
    ///
    /// Fonts referenced by a loaded scene or created during game initialization
    /// are preloaded by the engine.
    pub fn set_font_path(&mut self, font_path: impl Into<String>) {
        self.font_path = Some(font_path.into());
    }

    pub fn clear_font_path(&mut self) {
        self.font_path = None;
    }
}

#[typetag::serde(name = "engine.ui_text")]
impl Component for UiText {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn required_components(&self) -> Vec<crate::core::scene::ComponentType> {
        vec![crate::core::scene::ComponentType::of::<UiLayout>()]
    }
}

fn sanitize_color(color: [f32; 4]) -> [f32; 4] {
    color.map(|value| finite_or(value, 1.0).clamp(0.0, 1.0))
}

fn finite_or(value: f32, fallback: f32) -> f32 {
    if value.is_finite() { value } else { fallback }
}

fn resolve_dimension(dimension: UiDimension, parent_size: f32) -> f32 {
    finite_or(dimension.scale(), 0.0) * parent_size + finite_or(dimension.offset(), 0.0)
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
/// A Roblox-style interactive text button.
pub struct UiButton {
    background_color: [f32; 4],
    hover_color: [f32; 4],
    pressed_color: [f32; 4],
    disabled_color: [f32; 4],

    enabled: bool,

    // Runtime interaction state; not serialized.
    #[serde(skip)]
    hovered: bool,

    #[serde(skip)]
    pressed: bool,
}

impl UiButton {
    pub fn new() -> Self {
        Self {
            background_color: [0.20, 0.45, 0.85, 1.0],
            hover_color: [0.28, 0.55, 0.95, 1.0],
            pressed_color: [0.12, 0.32, 0.68, 1.0],
            disabled_color: [0.35, 0.35, 0.35, 1.0],

            enabled: true,
            hovered: false,
            pressed: false,
        }
    }

    pub fn set_background_color(&mut self, color: [f32; 4]) {
        self.background_color = sanitize_color(color);
    }

    pub fn set_hover_color(&mut self, color: [f32; 4]) {
        self.hover_color = sanitize_color(color);
    }

    pub fn set_pressed_color(&mut self, color: [f32; 4]) {
        self.pressed_color = sanitize_color(color);
    }

    pub fn set_disabled_color(&mut self, color: [f32; 4]) {
        self.disabled_color = sanitize_color(color);
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;

        if !enabled {
            self.hovered = false;
            self.pressed = false;
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub fn set_hovered(&mut self, hovered: bool) {
        self.hovered = self.enabled && hovered;
    }

    pub fn is_hovered(&self) -> bool {
        self.hovered
    }

    pub fn set_pressed(&mut self, pressed: bool) {
        self.pressed = self.enabled && pressed;
    }

    pub fn is_pressed(&self) -> bool {
        self.pressed
    }

    pub fn update_input(&mut self, input: &crate::core::input::Input, rect: UiRect) -> bool {
        self.update_input_with_hit(input, rect.into(), true)
    }

    pub(crate) fn update_input_with_hit(
        &mut self,
        input: &Input,
        rect: UiRectF,
        is_topmost: bool,
    ) -> bool {
        if !self.enabled {
            self.hovered = false;
            self.pressed = false;
            return false;
        }

        let cursor = input.cursor_position();

        let inside = cursor
            .map(|position| is_topmost && rect.contains(position))
            .unwrap_or(false);

        // Hover state
        self.hovered = inside;

        // Mouse down inside button
        if input.was_mouse_button_just_pressed(MouseButton::Left) {
            self.pressed = inside;
        }

        // Mouse release
        let clicked =
            input.was_mouse_button_just_released(MouseButton::Left) && self.pressed && inside;

        if input.was_mouse_button_just_released(MouseButton::Left) {
            self.pressed = false;
        }

        // Cancel pressed state if mouse is no longer held.
        if !input.is_mouse_button_pressed(MouseButton::Left) {
            if !input.was_mouse_button_just_pressed(MouseButton::Left) {
                self.pressed = false;
            }
        }

        clicked
    }

    /// Returns the background color for the current button state.
    pub fn background_color(&self) -> [f32; 4] {
        if !self.enabled {
            sanitize_color(self.disabled_color)
        } else if self.pressed {
            sanitize_color(self.pressed_color)
        } else if self.hovered {
            sanitize_color(self.hover_color)
        } else {
            sanitize_color(self.background_color)
        }
    }
}

#[typetag::serde(name = "engine.ui_button")]
impl Component for UiButton {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn required_components(&self) -> Vec<crate::core::scene::ComponentType> {
        vec![crate::core::scene::ComponentType::of::<UiLayout>()]
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct UiRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl UiRect {
    pub fn contains(&self, point: Vector2<f64>) -> bool {
        point.x >= self.x
            && point.y >= self.y
            && point.x < self.x + self.width
            && point.y < self.y + self.height
    }

    pub fn intersection(self, other: Self) -> Self {
        let x = self.x.max(other.x);
        let y = self.y.max(other.y);
        let right = (self.x + self.width).min(other.x + other.width);
        let bottom = (self.y + self.height).min(other.y + other.height);
        Self {
            x,
            y,
            width: (right - x).max(0.0),
            height: (bottom - y).max(0.0),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct UiRectF {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl UiRectF {
    pub(crate) fn contains(&self, point: Vector2<f64>) -> bool {
        point.x >= self.x as f64
            && point.y >= self.y as f64
            && point.x < (self.x + self.width) as f64
            && point.y < (self.y + self.height) as f64
    }

    pub(crate) fn intersection(self, other: Self) -> Self {
        let x = self.x.max(other.x);
        let y = self.y.max(other.y);
        let right = (self.x + self.width).min(other.x + other.width);
        let bottom = (self.y + self.height).min(other.y + other.height);
        Self {
            x,
            y,
            width: (right - x).max(0.0),
            height: (bottom - y).max(0.0),
        }
    }

    fn translated(self, offset: Vector2<f32>) -> Self {
        Self {
            x: self.x + offset.x,
            y: self.y + offset.y,
            ..self
        }
    }

    fn inset(self, padding: UiPadding) -> Self {
        let left = finite_or(padding.left, 0.0).max(0.0);
        let top = finite_or(padding.top, 0.0).max(0.0);
        let right = finite_or(padding.right, 0.0).max(0.0);
        let bottom = finite_or(padding.bottom, 0.0).max(0.0);
        Self {
            x: self.x + left,
            y: self.y + top,
            width: (self.width - left - right).max(0.0),
            height: (self.height - top - bottom).max(0.0),
        }
    }
}

impl From<UiRect> for UiRectF {
    fn from(rect: UiRect) -> Self {
        Self {
            x: rect.x as f32,
            y: rect.y as f32,
            width: rect.width as f32,
            height: rect.height as f32,
        }
    }
}

impl UiLayout {
    pub fn screen_rect(&self, parent: UiRect) -> UiRect {
        resolve_layout_rect(self, parent)
    }
}

pub fn resolve_layout_rect(layout: &UiLayout, parent: UiRect) -> UiRect {
    let size = layout.size();
    let position = layout.position();
    let width = (finite_or(size.x().scale(), 0.0) as f64 * parent.width
        + finite_or(size.x().offset(), 0.0) as f64)
        .max(0.0);
    let height = (finite_or(size.y().scale(), 0.0) as f64 * parent.height
        + finite_or(size.y().offset(), 0.0) as f64)
        .max(0.0);
    let anchor = layout.anchor_point();
    UiRect {
        x: parent.x
            + finite_or(position.x().scale(), 0.0) as f64 * parent.width
            + finite_or(position.x().offset(), 0.0) as f64
            - width * anchor.x as f64,
        y: parent.y
            + finite_or(position.y().scale(), 0.0) as f64 * parent.height
            + finite_or(position.y().offset(), 0.0) as f64
            - height * anchor.y as f64,
        width,
        height,
    }
}

fn resolve_layout_rect_f32(layout: &UiLayout, parent: UiRectF) -> UiRectF {
    let size = layout.size();
    let position = layout.position();
    let width = resolve_dimension(size.x(), parent.width).max(0.0);
    let height = resolve_dimension(size.y(), parent.height).max(0.0);
    let anchor = layout.anchor_point();
    UiRectF {
        x: parent.x + resolve_dimension(position.x(), parent.width) - width * anchor.x,
        y: parent.y + resolve_dimension(position.y(), parent.height) - height * anchor.y,
        width,
        height,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
/// Pixel insets applied before a container lays out its children.
pub struct UiPadding {
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub left: f32,
}

impl UiPadding {
    pub fn new(top: f32, right: f32, bottom: f32, left: f32) -> Self {
        Self {
            top: finite_or(top, 0.0),
            right: finite_or(right, 0.0),
            bottom: finite_or(bottom, 0.0),
            left: finite_or(left, 0.0),
        }
    }
}

#[typetag::serde(name = "engine.ui_padding")]
impl Component for UiPadding {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
/// Direction used by a [`UiListLayout`].
pub enum UiListDirection {
    Horizontal,
    #[default]
    Vertical,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
/// Cross-axis alignment used by a [`UiListLayout`].
pub enum UiAlignment {
    #[default]
    Start,
    Center,
    End,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
/// Positions child layouts sequentially along one axis.
pub struct UiListLayout {
    direction: UiListDirection,
    spacing: UiDimension,
    alignment: UiAlignment,
}

impl UiListLayout {
    pub fn new(direction: UiListDirection) -> Self {
        Self {
            direction,
            spacing: UiDimension::default(),
            alignment: UiAlignment::Start,
        }
    }
    pub fn direction(&self) -> UiListDirection {
        self.direction
    }
    pub fn set_spacing(&mut self, spacing: UiDimension) {
        self.spacing = spacing;
    }
    pub fn spacing(&self) -> UiDimension {
        self.spacing
    }
    pub fn set_alignment(&mut self, alignment: UiAlignment) {
        self.alignment = alignment;
    }
    pub fn alignment(&self) -> UiAlignment {
        self.alignment
    }
}

#[typetag::serde(name = "engine.ui_list_layout")]
impl Component for UiListLayout {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
/// Places child layouts in row-major cells with a fixed cell size.
pub struct UiGridLayout {
    cell_size: UiSize,
    cell_padding: UiSize,
}

impl UiGridLayout {
    pub fn new(cell_size: UiSize) -> Self {
        Self {
            cell_size,
            cell_padding: UiSize::from_offset(0.0, 0.0),
        }
    }
    pub fn cell_size(&self) -> UiSize {
        self.cell_size
    }
    pub fn set_cell_padding(&mut self, padding: Vector2<f32>) {
        self.set_cell_padding_size(UiSize::from_offset(
            finite_or(padding.x, 0.0).max(0.0),
            finite_or(padding.y, 0.0).max(0.0),
        ));
    }
    pub fn set_cell_padding_scale(&mut self, padding: Vector2<f32>) {
        self.set_cell_padding_size(UiSize::from_scale(
            finite_or(padding.x, 0.0).max(0.0),
            finite_or(padding.y, 0.0).max(0.0),
        ));
    }
    pub fn set_cell_padding_size(&mut self, padding: UiSize) {
        self.cell_padding = padding;
    }
    pub fn cell_padding(&self) -> Vector2<f32> {
        Vector2::new(
            self.cell_padding.x().offset(),
            self.cell_padding.y().offset(),
        )
    }
    pub fn cell_padding_size(&self) -> UiSize {
        self.cell_padding
    }
}

#[typetag::serde(name = "engine.ui_grid_layout")]
impl Component for UiGridLayout {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
/// Clips its children and scrolls the content in response to mouse-wheel input.
pub struct UiScrollFrame {
    canvas_size: UiSize,
    #[serde(skip, default = "zero_scroll_offset")]
    scroll_offset: Vector2<f32>,
    scroll_speed: f32,
}

fn zero_scroll_offset() -> Vector2<f32> {
    Vector2::new(0.0, 0.0)
}

impl UiScrollFrame {
    pub fn new(canvas_size: UiSize) -> Self {
        Self {
            canvas_size,
            scroll_offset: Vector2::new(0.0, 0.0),
            scroll_speed: 32.0,
        }
    }
    pub fn canvas_size(&self) -> UiSize {
        self.canvas_size
    }
    pub fn set_canvas_size(&mut self, size: UiSize) {
        self.canvas_size = size;
    }
    pub fn scroll_offset(&self) -> Vector2<f32> {
        self.scroll_offset
    }
    pub fn set_scroll_offset(&mut self, offset: Vector2<f32>) {
        self.scroll_offset = Vector2::new(
            finite_or(offset.x, 0.0).max(0.0),
            finite_or(offset.y, 0.0).max(0.0),
        );
    }
    pub fn set_scroll_speed(&mut self, speed: f32) {
        self.scroll_speed = finite_or(speed, 32.0).max(0.0);
    }
    pub fn scroll_speed(&self) -> f32 {
        finite_or(self.scroll_speed, 32.0).max(0.0)
    }

    fn clamp_offset(&mut self, viewport: Vector2<f32>) {
        let max_x = (resolve_dimension(self.canvas_size.x(), viewport.x) - viewport.x).max(0.0);
        let max_y = (resolve_dimension(self.canvas_size.y(), viewport.y) - viewport.y).max(0.0);
        self.scroll_offset.x = finite_or(self.scroll_offset.x, 0.0).clamp(0.0, max_x);
        self.scroll_offset.y = finite_or(self.scroll_offset.y, 0.0).clamp(0.0, max_y);
    }

    pub(crate) fn apply_wheel(&mut self, input: &Input, viewport: UiRectF) {
        let delta = input.scroll_delta();
        self.scroll_offset.x -= delta.x * self.scroll_speed();
        self.scroll_offset.y -= delta.y * self.scroll_speed();
        self.clamp_offset(Vector2::new(viewport.width, viewport.height));
    }
}

#[typetag::serde(name = "engine.ui_scroll_frame")]
impl Component for UiScrollFrame {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

#[derive(Clone)]
pub(crate) struct UiNode {
    pub object: Object,
    pub rect: UiRectF,
    pub clip_rect: UiRectF,
    pub visible: bool,
    pub z_index: i32,
    pub order: usize,
}

pub(crate) fn collect_ui_nodes(scene: &Scene, surface: UiRectF) -> Vec<UiNode> {
    fn visit(
        object: &Object,
        parent_rect: UiRectF,
        parent_clip: UiRectF,
        parent_visible: bool,
        parent_z: i32,
        child_rect_override: Option<UiRectF>,
        order: &mut usize,
        output: &mut Vec<UiNode>,
    ) {
        let mut rect = child_rect_override.unwrap_or(parent_rect);
        let mut visible = parent_visible;
        let mut z_index = parent_z;
        if object
            .component_status::<UiLayout>()
            .is_some_and(|status| status.is_active())
            && let Some(layout) = object.get_component::<UiLayout>()
        {
            visible &= layout.is_visible();
            z_index = z_index.saturating_add(layout.z_index());
            if visible && child_rect_override.is_none() {
                rect = resolve_layout_rect_f32(&layout, parent_rect);
            }
        }
        let mut clip = parent_clip;
        if let Some(scroll) = object.get_component::<UiScrollFrame>() {
            clip = clip.intersection(rect);
            drop(scroll);
        }
        output.push(UiNode {
            object: object.clone_handle(),
            rect,
            clip_rect: clip,
            visible,
            z_index,
            order: *order,
        });
        *order += 1;

        let mut content = rect;
        if let Some(padding) = object.get_component::<UiPadding>() {
            content = content.inset(*padding);
        }
        let children: Vec<_> = object.children().collect();
        let scroll_offset = object
            .get_component::<UiScrollFrame>()
            .map(|scroll| scroll.scroll_offset())
            .unwrap_or(Vector2::new(0.0, 0.0));
        content = content.translated(-scroll_offset);
        let list = object.get_component::<UiListLayout>().map(|layout| *layout);
        let grid = object.get_component::<UiGridLayout>().map(|layout| *layout);
        let spacing = list
            .map(|layout| {
                let dimension = layout.spacing();
                match layout.direction() {
                    UiListDirection::Horizontal => resolve_dimension(dimension, content.width),
                    UiListDirection::Vertical => resolve_dimension(dimension, content.height),
                }
            })
            .unwrap_or(0.0);
        let mut cursor = 0.0;
        let cell = grid.map(|layout| {
            let size = layout.cell_size();
            Vector2::new(
                resolve_dimension(size.x(), content.width).max(0.0),
                resolve_dimension(size.y(), content.height).max(0.0),
            )
        });
        let mut grid_column = 0usize;
        let grid_padding = grid
            .map(|layout| {
                let padding = layout.cell_padding_size();
                Vector2::new(
                    resolve_dimension(padding.x(), content.width).max(0.0),
                    resolve_dimension(padding.y(), content.height).max(0.0),
                )
            })
            .unwrap_or(Vector2::new(0.0, 0.0));
        let columns = cell
            .map(|cell| {
                ((content.width + grid_padding.x) / (cell.x + grid_padding.x).max(1.0))
                    .floor()
                    .max(1.0) as usize
            })
            .unwrap_or(1);
        for child in children {
            let layout = child.get_component::<UiLayout>();
            let mut child_rect = layout
                .as_ref()
                .map(|layout| resolve_layout_rect_f32(layout, content));
            if let Some(cell) = cell {
                let row = grid_column / columns;
                let column = grid_column % columns;
                let cell_rect = UiRectF {
                    x: content.x + column as f32 * (cell.x + grid_padding.x),
                    y: content.y + row as f32 * (cell.y + grid_padding.y),
                    width: cell.x,
                    height: cell.y,
                };
                child_rect = Some(cell_rect);
                grid_column += 1;
            } else if let Some(list_layout) = list
                && let Some(mut item) = child_rect
            {
                match list_layout.direction() {
                    UiListDirection::Vertical => {
                        item.y = content.y + cursor;
                        item.x = match list_layout.alignment() {
                            UiAlignment::Start => content.x,
                            UiAlignment::Center => content.x + (content.width - item.width) * 0.5,
                            UiAlignment::End => content.x + content.width - item.width,
                        };
                        cursor += item.height + spacing;
                    }
                    UiListDirection::Horizontal => {
                        item.x = content.x + cursor;
                        item.y = match list_layout.alignment() {
                            UiAlignment::Start => content.y,
                            UiAlignment::Center => content.y + (content.height - item.height) * 0.5,
                            UiAlignment::End => content.y + content.height - item.height,
                        };
                        cursor += item.width + spacing;
                    }
                }
                child_rect = Some(item);
            }
            visit(
                &child, content, clip, visible, z_index, child_rect, order, output,
            );
        }
    }

    let mut output = Vec::new();
    let mut order = 0;
    for root in scene.objects() {
        visit(
            &root,
            surface,
            surface,
            true,
            0,
            None,
            &mut order,
            &mut output,
        );
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node_rect(scene: &Scene, name: &str) -> UiRectF {
        collect_ui_nodes(
            scene,
            UiRectF {
                x: 0.0,
                y: 0.0,
                width: 400.0,
                height: 300.0,
            },
        )
        .into_iter()
        .find(|node| node.object.name() == name)
        .expect("UI node should exist")
        .rect
    }

    #[test]
    fn list_layout_stacks_children_and_applies_padding_and_spacing() {
        let mut scene = Scene::new();
        let mut panel = scene.create_object("Panel");
        panel.add_component(UiLayout::new(
            UiSize::default(),
            UiSize::from_offset(100.0, 100.0),
        ));
        panel.add_component(UiPadding::new(4.0, 0.0, 0.0, 6.0));
        let mut list = UiListLayout::new(UiListDirection::Vertical);
        list.set_spacing(UiDimension::new(0.0, 5.0));
        panel.add_component(list);
        let first = panel.create_child("First");
        first.add_component(UiLayout::new(
            UiSize::default(),
            UiSize::from_offset(40.0, 20.0),
        ));
        let second = panel.create_child("Second");
        second.add_component(UiLayout::new(
            UiSize::default(),
            UiSize::from_offset(40.0, 20.0),
        ));

        assert_eq!(
            node_rect(&scene, "First"),
            UiRectF {
                x: 6.0,
                y: 4.0,
                width: 40.0,
                height: 20.0,
            }
        );
        assert_eq!(node_rect(&scene, "Second").y, 29.0);
    }

    #[test]
    fn grid_layout_places_items_in_cells() {
        let mut scene = Scene::new();
        let mut panel = scene.create_object("Grid");
        panel.add_component(UiLayout::new(
            UiSize::default(),
            UiSize::from_offset(270.0, 100.0),
        ));
        let mut grid = UiGridLayout::new(UiSize::from_offset(128.0, 24.0));
        grid.set_cell_padding(Vector2::new(8.0, 6.0));
        panel.add_component(grid);
        for name in ["A", "B", "C"] {
            let child = panel.create_child(name);
            child.add_component(UiLayout::new(
                UiSize::default(),
                UiSize::from_offset(128.0, 24.0),
            ));
        }

        assert_eq!(node_rect(&scene, "A").x, 0.0);
        assert_eq!(node_rect(&scene, "B").x, 136.0);
        assert_eq!(node_rect(&scene, "C").y, 30.0);
    }

    #[test]
    fn scroll_frames_shift_content_and_clip_children() {
        let mut scene = Scene::new();
        let mut viewport = scene.create_object("Scroll");
        viewport.add_component(UiLayout::new(
            UiSize::from_offset(20.0, 30.0),
            UiSize::from_offset(100.0, 50.0),
        ));
        let mut scroll = UiScrollFrame::new(UiSize::from_offset(100.0, 150.0));
        scroll.set_scroll_offset(Vector2::new(0.0, 25.0));
        viewport.add_component(scroll);
        let child = viewport.create_child("Content");
        child.add_component(UiLayout::new(
            UiSize::default(),
            UiSize::from_offset(100.0, 150.0),
        ));

        let nodes = collect_ui_nodes(
            &scene,
            UiRectF {
                x: 0.0,
                y: 0.0,
                width: 400.0,
                height: 300.0,
            },
        );
        let content = nodes
            .iter()
            .find(|node| node.object.name() == "Content")
            .unwrap();
        assert_eq!(content.rect.y, 5.0);
        assert_eq!(
            content.clip_rect,
            UiRectF {
                x: 20.0,
                y: 30.0,
                width: 100.0,
                height: 50.0,
            }
        );
    }
}
