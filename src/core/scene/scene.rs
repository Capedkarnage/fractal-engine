// SPDX-License-Identifier: MPL-2.0
use std::{
    any::Any,
    cell::{Ref, RefCell, RefMut},
    collections::{HashMap, HashSet, VecDeque},
    fmt,
    path::{Component as PathComponent, Path, PathBuf},
    rc::{Rc, Weak},
    time::Duration,
};

use anyhow::Context;
use cgmath::{Vector2, Vector3};
use egui::Ui;
use serde::ser::SerializeStruct;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::core::{
    components::{
        mesh3d::Mesh3D,
        sprite2d::Sprite2D,
        ui::{EguiWidget, EguiWidgetKind},
        viewport::Viewport,
    },
    events::Signal,
    render::{Renderer, Texture},
};

#[path = "serialize.rs"]
pub mod serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ComponentType {
    id: ComponentTypeId,
    name: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum ComponentTypeId {
    Rust(&'static str),
    Script(&'static str),
}

impl ComponentType {
    pub fn of<C: Any + ?Sized>() -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(script) = crate::core::components::script_runtime::component_type_for_rust_name(
            std::any::type_name::<C>(),
        ) {
            return script;
        }
        Self {
            id: ComponentTypeId::Rust(std::any::type_name::<C>()),
            name: std::any::type_name::<C>(),
        }
    }

    pub fn named(name: &'static str) -> Self {
        Self {
            id: ComponentTypeId::Rust(name),
            name,
        }
    }

    pub fn script(path: &'static str) -> Self {
        Self {
            id: ComponentTypeId::Script(path),
            name: path,
        }
    }

    pub fn name(self) -> &'static str {
        self.name
    }
}

pub struct ComponentField<'a> {
    pub name: String,
    pub kind: ComponentFieldKind<'a>,
}

pub enum ComponentFieldKind<'a> {
    Bool(&'a mut bool),
    Float {
        value: &'a mut f32,
        range: Option<(f32, f32)>,
    },
    Integer32(&'a mut i32),
    Integer64(&'a mut i64),
    Text(&'a mut String),
    OptionalText(&'a mut Option<String>),
    Vector2(&'a mut Vector2<f32>),
    Vector3(&'a mut Vector3<f32>),
    IntegerVector2(&'a mut Vector2<i64>),
    IntegerVector3(&'a mut Vector3<i64>),
    FloatArray {
        values: &'a mut [f32],
        range: Option<(f32, f32)>,
    },
    Object {
        value: &'a mut Option<ObjectReference>,
        viewport_widget_only: bool,
    },
    Choice {
        selected: usize,
        options: Vec<String>,
        on_change: Box<dyn FnMut(usize) + 'a>,
    },
    Custom(Box<dyn FnMut(&mut Ui) + 'a>),
    CustomWithChange(Box<dyn FnMut(&mut Ui) -> bool + 'a>),
}

impl<'a> ComponentField<'a> {
    pub fn boolean(name: impl Into<String>, value: &'a mut bool) -> Self {
        Self {
            name: name.into(),
            kind: ComponentFieldKind::Bool(value),
        }
    }

    pub fn float(name: impl Into<String>, value: &'a mut f32) -> Self {
        Self::float_range(name, value, None)
    }

    pub fn float_range(
        name: impl Into<String>,
        value: &'a mut f32,
        range: Option<(f32, f32)>,
    ) -> Self {
        Self {
            name: name.into(),
            kind: ComponentFieldKind::Float { value, range },
        }
    }

    pub fn integer(name: impl Into<String>, value: &'a mut i32) -> Self {
        Self {
            name: name.into(),
            kind: ComponentFieldKind::Integer32(value),
        }
    }

    pub fn integer64(name: impl Into<String>, value: &'a mut i64) -> Self {
        Self {
            name: name.into(),
            kind: ComponentFieldKind::Integer64(value),
        }
    }

    pub fn text(name: impl Into<String>, value: &'a mut String) -> Self {
        Self {
            name: name.into(),
            kind: ComponentFieldKind::Text(value),
        }
    }

    pub fn optional_text(name: impl Into<String>, value: &'a mut Option<String>) -> Self {
        Self {
            name: name.into(),
            kind: ComponentFieldKind::OptionalText(value),
        }
    }

    pub fn vector2(name: impl Into<String>, value: &'a mut Vector2<f32>) -> Self {
        Self {
            name: name.into(),
            kind: ComponentFieldKind::Vector2(value),
        }
    }

    pub fn vector3(name: impl Into<String>, value: &'a mut Vector3<f32>) -> Self {
        Self {
            name: name.into(),
            kind: ComponentFieldKind::Vector3(value),
        }
    }

    pub fn integer_vector2(name: impl Into<String>, value: &'a mut Vector2<i64>) -> Self {
        Self {
            name: name.into(),
            kind: ComponentFieldKind::IntegerVector2(value),
        }
    }

    pub fn integer_vector3(name: impl Into<String>, value: &'a mut Vector3<i64>) -> Self {
        Self {
            name: name.into(),
            kind: ComponentFieldKind::IntegerVector3(value),
        }
    }

    pub fn float_array(
        name: impl Into<String>,
        values: &'a mut [f32],
        range: Option<(f32, f32)>,
    ) -> Self {
        Self {
            name: name.into(),
            kind: ComponentFieldKind::FloatArray { values, range },
        }
    }

    pub fn object(name: impl Into<String>, value: &'a mut Option<ObjectReference>) -> Self {
        Self {
            name: name.into(),
            kind: ComponentFieldKind::Object {
                value,
                viewport_widget_only: false,
            },
        }
    }

    pub(crate) fn viewport_target(
        name: impl Into<String>,
        value: &'a mut Option<ObjectReference>,
    ) -> Self {
        Self {
            name: name.into(),
            kind: ComponentFieldKind::Object {
                value,
                viewport_widget_only: true,
            },
        }
    }

    pub fn choice(
        name: impl Into<String>,
        selected: usize,
        options: Vec<String>,
        on_change: impl FnMut(usize) + 'a,
    ) -> Self {
        Self {
            name: name.into(),
            kind: ComponentFieldKind::Choice {
                selected,
                options,
                on_change: Box::new(on_change),
            },
        }
    }

    pub fn custom(name: impl Into<String>, draw: impl FnMut(&mut Ui) + 'a) -> Self {
        Self {
            name: name.into(),
            kind: ComponentFieldKind::Custom(Box::new(draw)),
        }
    }

    pub fn custom_with_change(
        name: impl Into<String>,
        draw: impl FnMut(&mut Ui) -> bool + 'a,
    ) -> Self {
        Self {
            name: name.into(),
            kind: ComponentFieldKind::CustomWithChange(Box::new(draw)),
        }
    }
}

#[typetag::serde]
pub trait Component: Any {
    fn as_any(&self) -> &dyn Any;
    fn as_any_mut(&mut self) -> &mut dyn Any;

    fn component_type(&self) -> ComponentType {
        ComponentType::of::<Self>()
    }

    fn required_components(&self) -> Vec<ComponentType> {
        Vec::new()
    }

    fn incompatible_components(&self) -> Vec<ComponentType> {
        Vec::new()
    }

    /// Returns the fields this component opts into exposing in the scene inspector.
    ///
    /// Custom components can return primitive fields here for automatic editing,
    /// or use `ComponentField::custom` for derived values and specialized controls.
    fn editor_fields(&mut self) -> Vec<ComponentField<'_>> {
        Vec::new()
    }

    fn start(&mut self, _object: &Object) {}

    fn update(&mut self, _object: &Object, _delta: Duration) {}

    fn fixed_update(&mut self, _object: &Object, _delta: Duration) {}
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ComponentStatus {
    Active,
    Inactive {
        missing_requirements: Vec<ComponentType>,
        incompatible_components: Vec<ComponentType>,
    },
}

impl ComponentStatus {
    pub fn is_active(&self) -> bool {
        matches!(self, Self::Active)
    }

    pub fn missing_requirements(&self) -> &[ComponentType] {
        match self {
            Self::Active => &[],
            Self::Inactive {
                missing_requirements,
                ..
            } => missing_requirements,
        }
    }

    pub fn incompatible_components(&self) -> &[ComponentType] {
        match self {
            Self::Active => &[],
            Self::Inactive {
                incompatible_components,
                ..
            } => incompatible_components,
        }
    }
}

impl fmt::Display for ComponentStatus {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Active => formatter.write_str("Active"),
            Self::Inactive {
                missing_requirements,
                incompatible_components,
            } => {
                formatter.write_str("Inactive")?;
                if !missing_requirements.is_empty() {
                    formatter.write_str("; missing requirements: ")?;
                    for (index, required) in missing_requirements.iter().enumerate() {
                        if index > 0 {
                            formatter.write_str(", ")?;
                        }
                        write!(formatter, "{}", required.name())?;
                    }
                }
                if !incompatible_components.is_empty() {
                    formatter.write_str("; incompatible with: ")?;
                    for (index, incompatible) in incompatible_components.iter().enumerate() {
                        if index > 0 {
                            formatter.write_str(", ")?;
                        }
                        write!(formatter, "{}", incompatible.name())?;
                    }
                }
                Ok(())
            }
        }
    }
}

pub struct Scene {
    children: Vec<Object>,
    roots: Rc<RefCell<Vec<ObjectWeak>>>,
    source_path: Option<PathBuf>,
    source_is_local: bool,
}

pub struct Object {
    inner: Rc<RefCell<ObjectInner>>,
}

#[derive(Clone)]
pub struct ObjectWeak {
    inner: Weak<RefCell<ObjectInner>>,
}

/// A persistent reference to an object in the same scene.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObjectReference {
    id: String,
    #[serde(default)]
    prefab_scope: Vec<String>,
}

impl ObjectReference {
    pub fn from_object(object: &Object) -> Self {
        let id = object.inner.borrow().id.clone();
        let mut prefab_scope = object
            .inner
            .borrow()
            .local_scopes
            .iter()
            .rev()
            .cloned()
            .collect::<Vec<_>>();
        let mut ancestor = object.parent();
        while let Some(parent) = ancestor {
            let inner = parent.inner.borrow();
            if inner.prefab_path.is_some() {
                prefab_scope.push(inner.id.clone());
            }
            prefab_scope.extend(inner.local_scopes.iter().rev().cloned());
            ancestor = inner
                .parent
                .as_ref()
                .and_then(Weak::upgrade)
                .map(|inner| Object { inner });
        }
        prefab_scope.reverse();
        Self { id, prefab_scope }
    }

    /// Resolves the reference relative to an object in the same scene.
    pub fn resolve(&self, owner: &Object) -> Option<Object> {
        let roots = owner.inner.borrow().scene_roots.upgrade()?;
        let roots: Vec<Object> = roots
            .borrow()
            .iter()
            .filter_map(ObjectWeak::upgrade)
            .collect();
        let outer_scope = Self::from_object(owner).prefab_scope;
        let mut inner_scope = outer_scope.clone();
        if owner.inner.borrow().prefab_root_id.is_some() {
            inner_scope.push(owner.inner.borrow().id.clone());
        }
        let relative = [outer_scope, inner_scope].map(|mut scope| {
            scope.extend(self.prefab_scope.iter().cloned());
            scope
        });
        let mut global_match = None;
        for root in roots {
            for candidate in std::iter::once(root.clone()).chain(root.descendants()) {
                let reference = Self::from_object(&candidate);
                let mut scope = reference.prefab_scope;
                if reference.id != self.id {
                    // The instance also answers to the ID of the root it absorbed.
                    let inner = candidate.inner.borrow();
                    if inner.prefab_root_id.as_ref() != Some(&self.id) {
                        continue;
                    }
                    scope.push(inner.id.clone());
                }
                if relative.contains(&scope) {
                    return Some(candidate);
                }
                if scope == self.prefab_scope {
                    global_match = Some(candidate);
                }
            }
        }
        global_match
    }

    pub(crate) fn matches_in_context(&self, candidate: &Self, owner: &Self) -> bool {
        if self.id != candidate.id {
            return false;
        }
        let mut relative_scope = owner.prefab_scope.clone();
        relative_scope.extend(self.prefab_scope.iter().cloned());
        candidate.prefab_scope == relative_scope || candidate.prefab_scope == self.prefab_scope
    }
}

struct ObjectInner {
    id: String,
    local_scopes: Vec<String>,
    scene_roots: Weak<RefCell<Vec<ObjectWeak>>>,
    name: String,
    parent: Option<Weak<RefCell<ObjectInner>>>,
    children: Vec<Object>,
    components: Vec<Box<dyn Component>>,
    prefab_path: Option<String>,
    prefab_loaded: bool,
    scene_source_path: Option<PathBuf>,
    started_component_types: HashSet<ComponentType>,
    updating_component_types: HashSet<ComponentType>,
    pending_component_removals: HashSet<ComponentType>,
    touched: Signal<Object>,
    touch_ended: Signal<Object>,
    activated: Signal<()>,
    prefab_root_id: Option<String>,
    prefab_baseline: HashMap<ComponentType, String>,
    removed_components: HashSet<String>,
}

struct ComponentUpdateGuard {
    object: Object,
    index: usize,
    component_type: ComponentType,
    component: Option<Box<dyn Component>>,
}

impl Drop for ComponentUpdateGuard {
    fn drop(&mut self) {
        let mut inner = self.object.inner.borrow_mut();
        inner.updating_component_types.remove(&self.component_type);

        if !inner
            .pending_component_removals
            .contains(&self.component_type)
        {
            if let Some(component) = self.component.take() {
                inner.components.insert(self.index, component);
            }
        }

        for component_type in std::mem::take(&mut inner.pending_component_removals) {
            inner
                .components
                .retain(|component| component.component_type() != component_type);
            inner.started_component_types.remove(&component_type);
        }
    }
}

impl Clone for Object {
    fn clone(&self) -> Self {
        self.clone_handle()
    }
}

impl Object {
    fn new(name: String, parent: Option<&Object>) -> Object {
        let scene_source_path =
            parent.and_then(|parent| parent.inner.borrow().scene_source_path.clone());
        let inner = Rc::new(RefCell::new(ObjectInner {
            id: uuid::Uuid::new_v4().to_string(),
            local_scopes: Vec::new(),
            scene_roots: parent
                .map(|parent| parent.inner.borrow().scene_roots.clone())
                .unwrap_or_default(),
            name,
            parent: parent.map(|parent| Rc::downgrade(&parent.inner)),
            children: Vec::new(),
            components: Vec::new(),
            prefab_path: None,
            prefab_loaded: false,
            scene_source_path,
            started_component_types: HashSet::new(),
            updating_component_types: HashSet::new(),
            pending_component_removals: HashSet::new(),
            touched: Signal::default(),
            touch_ended: Signal::default(),
            activated: Signal::default(),
            prefab_root_id: None,
            prefab_baseline: HashMap::new(),
            removed_components: HashSet::new(),
        }));

        Object { inner }
    }

    pub fn clone_handle(&self) -> Object {
        Object {
            inner: Rc::clone(&self.inner),
        }
    }

    /// Returns a non-owning handle suitable for callbacks that refer to this object.
    pub fn downgrade(&self) -> ObjectWeak {
        ObjectWeak {
            inner: Rc::downgrade(&self.inner),
        }
    }

    pub fn is_same_object(&self, other: &Object) -> bool {
        Rc::ptr_eq(&self.inner, &other.inner)
    }

    pub fn parent(&self) -> Option<Object> {
        self.inner
            .borrow()
            .parent
            .as_ref()
            .and_then(Weak::upgrade)
            .map(|inner| Object { inner })
    }

    pub fn children(&self) -> impl Iterator<Item = Object> + '_ {
        let children = self.inner.borrow().children.clone();
        children.into_iter()
    }

    /// Returns every nested child in depth-first order, excluding this object.
    pub fn descendants(&self) -> impl Iterator<Item = Object> {
        let mut descendants = Vec::new();
        for child in self.children() {
            collect_objects(child, &mut descendants);
        }
        descendants.into_iter()
    }

    pub fn create_object(&mut self, name: impl Into<String>) -> Object {
        let child = Object::new(name.into(), Some(self));
        self.inner.borrow_mut().children.push(child.clone_handle());
        child
    }

    pub fn destroy(&self) -> bool {
        let Some(parent) = self.parent() else {
            return false;
        };
        let removed = {
            let mut parent_inner = parent.inner.borrow_mut();
            let child_count = parent_inner.children.len();
            parent_inner
                .children
                .retain(|child| !Rc::ptr_eq(&child.inner, &self.inner));
            parent_inner.children.len() != child_count
        };
        if removed {
            let mut inner = self.inner.borrow_mut();
            inner.parent = None;
            inner.children.clear();
        }
        removed
    }

    pub fn is_orphan(&self) -> bool {
        self.inner.borrow().parent.is_none()
    }

    pub fn name(&self) -> String {
        self.inner.borrow().name.clone()
    }

    pub fn set_name(&self, name: impl Into<String>) {
        self.inner.borrow_mut().name = name.into();
    }

    pub fn prefab_path(&self) -> Option<String> {
        self.inner.borrow().prefab_path.clone()
    }

    pub fn resolved_prefab_path(&self) -> Option<PathBuf> {
        let inner = self.inner.borrow();
        inner
            .prefab_path
            .as_ref()
            .map(|path| resolve_scene_path(inner.scene_source_path.as_deref(), path))
    }

    fn set_prefab_path(&self, path: String) {
        let mut inner = self.inner.borrow_mut();
        if inner.prefab_path.as_deref() != Some(path.as_str()) {
            let children = std::mem::take(&mut inner.children);
            inner.prefab_loaded = false;
            inner.prefab_path = Some(path);
            drop(inner);
            for child in children {
                child.inner.borrow_mut().parent = None;
            }
        } else {
            inner.prefab_path = Some(path);
        }
    }

    fn set_prefab_loaded(&self, loaded: bool) {
        self.inner.borrow_mut().prefab_loaded = loaded;
    }

    /// Signal fired when this object's collider begins touching another object.
    ///
    /// The callback receives the other object. Keep its connection to disconnect it later.
    pub fn touched(&self) -> Signal<Object> {
        self.inner.borrow().touched.clone()
    }

    /// Signal fired when this object's collider stops touching another object.
    ///
    /// The callback receives the other object.
    pub fn touch_ended(&self) -> Signal<Object> {
        self.inner.borrow().touch_ended.clone()
    }

    /// Signal fired when a scene-based egui button on this object is activated.
    pub fn activated(&self) -> Signal<()> {
        self.inner.borrow().activated.clone()
    }

    pub(crate) fn emit_touched(&self, other: &Object) {
        self.touched().emit(other);
    }

    pub(crate) fn emit_touch_ended(&self, other: &Object) {
        self.touch_ended().emit(other);
    }

    pub(crate) fn identity(&self) -> usize {
        Rc::as_ptr(&self.inner) as usize
    }

    fn find_recursive(&self, name: &str) -> Option<Object> {
        if self.inner.borrow().name == name {
            return Some(self.clone_handle());
        }

        self.children().find_map(|child| child.find_recursive(name))
    }

    pub fn add_component<C: Component>(&self, component: C) -> ComponentStatus {
        self.add_boxed_component(Box::new(component))
    }

    /// Adds an instance of a registered runtime script component.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn add_script_component<C: crate::core::components::script_runtime::ScriptComponent>(
        &self,
        component: C,
    ) -> Result<ComponentStatus, String> {
        let component = crate::core::components::script_runtime::wrap_script_component(component)?;
        Ok(self.add_boxed_component(component))
    }

    pub fn add_boxed_component(&self, component: Box<dyn Component>) -> ComponentStatus {
        let component_type = component.component_type();
        if let Some(status) = self.component_status_by_type(component_type) {
            return status;
        }

        let mut inner = self.inner.borrow_mut();
        if inner.updating_component_types.contains(&component_type) {
            return ComponentStatus::Active;
        }

        let missing: Vec<_> = component
            .required_components()
            .into_iter()
            .filter(|required| {
                *required != component_type
                    && !inner
                        .components
                        .iter()
                        .any(|existing| existing.component_type() == *required)
            })
            .collect();

        let incompatible: Vec<_> = inner
            .components
            .iter()
            .filter(|existing| {
                let existing_type = existing.component_type();
                existing_type != component.component_type()
                    && (component.incompatible_components().contains(&existing_type)
                        || existing
                            .incompatible_components()
                            .contains(&component.component_type()))
            })
            .map(|existing| existing.component_type())
            .collect();

        inner.components.push(component);
        if missing.is_empty() && incompatible.is_empty() {
            ComponentStatus::Active
        } else {
            ComponentStatus::Inactive {
                missing_requirements: missing,
                incompatible_components: incompatible,
            }
        }
    }

    pub fn remove_component<C: Any>(&self) -> bool {
        self.remove_component_type(ComponentType::of::<C>())
    }

    pub fn remove_component_type(&self, component_type: ComponentType) -> bool {
        let mut inner = self.inner.borrow_mut();

        if inner.updating_component_types.contains(&component_type) {
            inner.pending_component_removals.insert(component_type);
            return true;
        }

        let Some(index) = inner
            .components
            .iter()
            .position(|component| component.component_type() == component_type)
        else {
            return false;
        };

        if inner.updating_component_types.is_empty() {
            inner.components.remove(index);
            inner.started_component_types.remove(&component_type);
        } else {
            inner.pending_component_removals.insert(component_type);
        }

        true
    }

    pub fn component_statuses(&self) -> Vec<(ComponentType, ComponentStatus)> {
        let component_types = self
            .inner
            .borrow()
            .components
            .iter()
            .map(|component| component.component_type())
            .collect::<Vec<_>>();
        component_types
            .into_iter()
            .filter_map(|component_type| {
                self.component_status_by_type(component_type)
                    .map(|status| (component_type, status))
            })
            .collect()
    }

    pub fn component_status<C: Any>(&self) -> Option<ComponentStatus> {
        self.component_status_by_type(ComponentType::of::<C>())
    }

    pub fn is_component_compatible(&self, component: &dyn Component) -> bool {
        let component_type = component.component_type();
        let incompatible = component.incompatible_components();
        self.inner.borrow().components.iter().all(|existing| {
            let existing_type = existing.component_type();
            existing_type == component_type
                || (!incompatible.contains(&existing_type)
                    && !existing.incompatible_components().contains(&component_type))
        })
    }

    fn component_status_by_type(&self, component_type: ComponentType) -> Option<ComponentStatus> {
        let inner = self.inner.borrow();
        let component = inner
            .components
            .iter()
            .find(|component| component.component_type() == component_type)?;

        let missing = component
            .required_components()
            .into_iter()
            .filter(|required| {
                !inner
                    .components
                    .iter()
                    .any(|existing| existing.component_type() == *required)
                    && !inner.updating_component_types.contains(required)
            })
            .collect::<Vec<_>>();

        let incompatible = inner
            .components
            .iter()
            .filter(|existing| {
                let existing_type = existing.component_type();
                existing_type != component.component_type()
                    && (component.incompatible_components().contains(&existing_type)
                        || existing
                            .incompatible_components()
                            .contains(&component.component_type()))
            })
            .map(|existing| existing.component_type())
            .collect::<Vec<_>>();

        if missing.is_empty() && incompatible.is_empty() {
            Some(ComponentStatus::Active)
        } else {
            Some(ComponentStatus::Inactive {
                missing_requirements: missing,
                incompatible_components: incompatible,
            })
        }
    }

    pub fn get_component<C: Any>(&self) -> Option<Ref<'_, C>> {
        let inner = self.inner.borrow();
        Ref::filter_map(inner, |inner| {
            inner.components.iter().find_map(|component| {
                if let Some(value) = component.as_any().downcast_ref::<C>() {
                    return Some(value);
                }
                #[cfg(not(target_arch = "wasm32"))]
                if let Some(script) = component
                    .as_any()
                    .downcast_ref::<crate::core::components::script_runtime::RuntimeScriptComponent>()
                {
                    return script.script_ref()?.downcast_ref::<C>();
                }
                None
            })
        })
        .ok()
    }

    pub fn get_component_mut<C: Any>(&self) -> Option<RefMut<'_, C>> {
        let inner = self.inner.borrow_mut();
        RefMut::filter_map(inner, |inner| {
            inner.components.iter_mut().find_map(|component| {
                if component.as_any().is::<C>() {
                    return component.as_any_mut().downcast_mut::<C>();
                }
                #[cfg(not(target_arch = "wasm32"))]
                if let Some(script) = component
                    .as_any_mut()
                    .downcast_mut::<crate::core::components::script_runtime::RuntimeScriptComponent>()
                {
                    return script.script_mut()?.downcast_mut::<C>();
                }
                None
            })
        })
        .ok()
    }

    /// Visits each attached component in insertion order.
    ///
    /// The object is mutably borrowed for the duration of the callback, so avoid
    /// re-entering APIs that borrow this same object from within `apply`.
    pub fn for_each_component_mut(&self, mut apply: impl FnMut(&mut dyn Component)) {
        let mut inner = self.inner.borrow_mut();
        for component in &mut inner.components {
            apply(component.as_mut());
        }
    }

    fn update_components(&self, delta: Duration, fixed: bool) {
        let component_types: Vec<_> = self
            .inner
            .borrow()
            .components
            .iter()
            .map(|component| component.component_type())
            .collect();

        for component_type in component_types {
            let (index, component, should_start) = {
                let mut inner = self.inner.borrow_mut();
                let Some(index) = inner
                    .components
                    .iter()
                    .position(|component| component.component_type() == component_type)
                else {
                    continue;
                };

                let component_type = inner.components[index].component_type();
                let missing = inner.components[index]
                    .required_components()
                    .into_iter()
                    .any(|required| {
                        !inner
                            .components
                            .iter()
                            .any(|existing| existing.component_type() == required)
                    });
                let incompatible = inner.components.iter().any(|existing| {
                    let existing_type = existing.component_type();
                    existing_type != component_type
                        && (inner.components[index]
                            .incompatible_components()
                            .contains(&existing_type)
                            || existing
                                .incompatible_components()
                                .contains(&inner.components[index].component_type()))
                });
                if missing || incompatible {
                    continue;
                }

                let component = inner.components.remove(index);
                let component_type = component.component_type();
                inner.updating_component_types.insert(component_type);
                let should_start = inner.started_component_types.insert(component_type);
                (index, component, should_start)
            };

            let component_type = component.component_type();
            let mut guard = ComponentUpdateGuard {
                object: self.clone(),
                index,
                component_type,
                component: Some(component),
            };

            let component = guard
                .component
                .as_mut()
                .expect("component is present during its update");
            if should_start {
                component.start(self);
            }

            let component = guard
                .component
                .as_mut()
                .expect("component is present during its update");
            if fixed {
                component.fixed_update(self, delta);
            } else {
                component.update(self, delta);
            }
        }
    }

    fn update_recursive(&self, delta: Duration) {
        self.update_components(delta, false);

        let children: Vec<_> = self.children().collect();
        for child in children {
            child.update_recursive(delta);
        }
    }

    fn fixed_update_recursive(&self, delta: Duration) {
        self.update_components(delta, true);

        let children: Vec<_> = self.children().collect();
        for child in children {
            child.fixed_update_recursive(delta);
        }
    }
}

impl ObjectWeak {
    /// Returns the object if it still exists.
    pub fn upgrade(&self) -> Option<Object> {
        self.inner.upgrade().map(|inner| Object { inner })
    }
}

fn assign_scene_roots(object: &Object, roots: &Rc<RefCell<Vec<ObjectWeak>>>) {
    object.inner.borrow_mut().scene_roots = Rc::downgrade(roots);
    for child in object.children() {
        assign_scene_roots(&child, roots);
    }
}

impl Scene {
    pub fn new() -> Self {
        Self {
            children: Vec::new(),
            roots: Rc::new(RefCell::new(Vec::new())),
            source_path: None,
            source_is_local: false,
        }
    }

    pub fn objects(&self) -> impl Iterator<Item = Object> + '_ {
        self.children.iter().cloned()
    }

    pub fn source_path(&self) -> Option<&Path> {
        self.source_path.as_deref()
    }

    pub fn source_is_local(&self) -> bool {
        self.source_is_local
    }

    /// Returns all objects in this scene in depth-first order, including scene roots.
    pub fn descendants(&self) -> impl Iterator<Item = Object> {
        let mut descendants = Vec::new();
        for object in self.objects() {
            collect_objects(object, &mut descendants);
        }
        descendants.into_iter()
    }

    pub fn find_object(&self, name: &str) -> Option<Object> {
        self.children
            .iter()
            .find_map(|object| object.find_recursive(name))
    }

    pub fn find_object_by_identity(&self, identity: usize) -> Option<Object> {
        self.descendants()
            .find(|object| object.identity() == identity)
    }

    pub fn create_object(&mut self, name: impl Into<String>) -> Object {
        let object = Object::new(name.into(), None);
        {
            let mut inner = object.inner.borrow_mut();
            inner.scene_source_path = self.source_path.clone();
            inner.scene_roots = Rc::downgrade(&self.roots);
        }
        self.roots.borrow_mut().push(object.downgrade());
        self.children.push(object.clone_handle());
        object
    }

    pub fn add_root(&mut self, object: Object) -> bool {
        self.add_roots(vec![object])
    }

    /// Replaces a loaded, empty scene-instance wrapper with its local roots.
    pub fn make_prefab_local(&mut self, instance: &Object) -> Result<Vec<Object>, String> {
        if !self
            .descendants()
            .any(|object| object.is_same_object(instance))
        {
            return Err("Scene instance is not in this scene".to_owned());
        }

        let merged = {
            let inner = instance.inner.borrow();
            inner.prefab_loaded && inner.prefab_root_id.is_some()
        };
        if merged {
            let id = instance.inner.borrow().id.clone();
            for child in instance.children() {
                child.inner.borrow_mut().local_scopes.insert(0, id.clone());
            }
            let mut inner = instance.inner.borrow_mut();
            inner.prefab_path = None;
            inner.prefab_loaded = false;
            inner.prefab_baseline.clear();
            inner.removed_components.clear();
            drop(inner);
            return Ok(vec![instance.clone_handle()]);
        }

        let (children, scopes) = {
            let inner = instance.inner.borrow();
            if inner.prefab_path.is_none() || !inner.prefab_loaded {
                return Err("Scene instance is not loaded".to_owned());
            }
            if !inner.components.is_empty() {
                return Err(
                    "Remove components from the scene instance before making it local".to_owned(),
                );
            }
            let mut scopes = inner.local_scopes.clone();
            scopes.push(inner.id.clone());
            (inner.children.clone(), scopes)
        };
        let parent = instance.parent();
        let position = if let Some(parent) = &parent {
            parent
                .inner
                .borrow()
                .children
                .iter()
                .position(|child| child.is_same_object(instance))
        } else {
            self.children
                .iter()
                .position(|child| child.is_same_object(instance))
        }
        .ok_or("Scene instance is not attached")?;
        for child in &children {
            let mut inner = child.inner.borrow_mut();
            let mut inherited = scopes.clone();
            inherited.append(&mut inner.local_scopes);
            inner.local_scopes = inherited;
            inner.parent = parent.as_ref().map(|parent| Rc::downgrade(&parent.inner));
        }
        instance.inner.borrow_mut().children.clear();
        instance.inner.borrow_mut().parent = None;
        if let Some(parent) = parent {
            parent
                .inner
                .borrow_mut()
                .children
                .splice(position..=position, children.clone());
        } else {
            self.children.splice(position..=position, children.clone());
            let mut roots = self.roots.borrow_mut();
            roots.retain(|root| {
                root.upgrade()
                    .is_some_and(|root| !root.is_same_object(instance))
            });
            roots.extend(children.iter().map(Object::downgrade));
        }
        Ok(children)
    }

    pub(crate) fn add_roots(&mut self, objects: Vec<Object>) -> bool {
        let mut identities = self
            .children
            .iter()
            .map(Object::identity)
            .collect::<HashSet<_>>();
        if objects
            .iter()
            .any(|object| !object.is_orphan() || !identities.insert(object.identity()))
        {
            return false;
        }
        for object in objects {
            assign_scene_roots(&object, &self.roots);
            self.roots.borrow_mut().push(object.downgrade());
            self.children.push(object);
        }
        true
    }

    pub fn reparent_object(&mut self, object: &Object, new_parent: Option<&Object>) -> bool {
        let is_in_scene = self
            .descendants()
            .any(|candidate| candidate.is_same_object(object));
        if !is_in_scene {
            return false;
        }

        if let Some(parent) = new_parent {
            let parent_is_in_scene = self
                .descendants()
                .any(|candidate| candidate.is_same_object(parent));
            let creates_cycle = parent.is_same_object(object)
                || object
                    .descendants()
                    .any(|descendant| descendant.is_same_object(parent));
            if !parent_is_in_scene || creates_cycle {
                return false;
            }
            if object
                .parent()
                .is_some_and(|current| current.is_same_object(parent))
            {
                return true;
            }
        } else if object.parent().is_none() {
            return true;
        }

        let detached = if let Some(parent) = object.parent() {
            let mut parent_inner = parent.inner.borrow_mut();
            let child_count = parent_inner.children.len();
            parent_inner
                .children
                .retain(|child| !child.is_same_object(object));
            parent_inner.children.len() != child_count
        } else {
            let child_count = self.children.len();
            self.children.retain(|root| !root.is_same_object(object));
            self.children.len() != child_count
        };
        if !detached {
            return false;
        }

        if let Some(parent) = new_parent {
            self.roots.borrow_mut().retain(|root| {
                root.upgrade()
                    .is_some_and(|root| !root.is_same_object(object))
            });
            parent
                .inner
                .borrow_mut()
                .children
                .push(object.clone_handle());
            object.inner.borrow_mut().parent = Some(Rc::downgrade(&parent.inner));
        } else {
            object.inner.borrow_mut().parent = None;
            self.roots.borrow_mut().push(object.downgrade());
            self.children.push(object.clone_handle());
        }
        true
    }

    pub fn update(&self, delta: Duration) {
        let objects: Vec<_> = self.objects().collect();
        for object in objects {
            object.update_recursive(delta);
        }
    }

    /// Draws widgets attached to scene objects inside the supplied egui layout.
    pub fn egui_ui(&self, ui: &mut egui::Ui) {
        let mut selected = None;
        let rect = ui.available_rect_before_wrap();
        for root in self.objects() {
            let mut root_ui = ui.new_child(
                egui::UiBuilder::new()
                    .id_salt(root.identity())
                    .max_rect(rect)
                    .ui_stack_info(crate::core::components::ui::scene_ui_scope(
                        rect.intersect(ui.clip_rect()),
                    )),
            );
            root_ui.shrink_clip_rect(rect);
            crate::core::components::ui::draw_object(
                &mut root_ui,
                &root,
                self,
                &mut selected,
                None,
                &mut None,
            );
        }
    }

    /// Draws scene widgets, retaining selection and returning the central panel bounds.
    pub fn egui_ui_with_selection(
        &self,
        ui: &mut egui::Ui,
        selected: &mut Option<Object>,
    ) -> Option<egui::Rect> {
        self.egui_ui_with_editor_state(ui, selected, None)
    }

    pub fn egui_ui_with_editor_state(
        &self,
        ui: &mut egui::Ui,
        selected: &mut Option<Object>,
        tree_root: Option<&Object>,
    ) -> Option<egui::Rect> {
        let mut viewport_rect = None;
        for object in self.objects() {
            crate::core::components::ui::draw_object(
                ui,
                &object,
                self,
                selected,
                tree_root,
                &mut viewport_rect,
            );
        }
        viewport_rect
    }

    /// Draws editor controls separately from scene widgets, which are clipped to the viewport.
    pub fn egui_ui_in_editor(
        &self,
        ui: &mut egui::Ui,
        selected: &mut Option<Object>,
        tree_root: Option<&Object>,
        editor_ui: &Object,
        editor_viewport: Option<&Object>,
    ) -> Option<egui::Rect> {
        let mut viewport_rect = None;
        crate::core::components::ui::draw_object(
            ui,
            editor_ui,
            self,
            selected,
            tree_root,
            &mut viewport_rect,
        );
        if let Some(rect) = viewport_rect {
            if let Some(editor_viewport) = editor_viewport {
                let mut viewport_ui = ui.new_child(
                    egui::UiBuilder::new()
                        .id_salt("editor viewport")
                        .max_rect(rect),
                );
                viewport_ui.shrink_clip_rect(rect);
                crate::core::components::ui::draw_object(
                    &mut viewport_ui,
                    editor_viewport,
                    self,
                    selected,
                    tree_root,
                    &mut None,
                );
            }
            for root in self.objects() {
                if root.is_same_object(editor_ui)
                    || editor_viewport.is_some_and(|viewport| root.is_same_object(viewport))
                {
                    continue;
                }
                let mut scene_ui = ui.new_child(
                    egui::UiBuilder::new()
                        .id_salt(("scene viewport UI", root.identity()))
                        .max_rect(rect)
                        .ui_stack_info(crate::core::components::ui::scene_ui_scope(
                            rect.intersect(ui.clip_rect()),
                        )),
                );
                scene_ui.shrink_clip_rect(rect);
                crate::core::components::ui::draw_object(
                    &mut scene_ui,
                    &root,
                    self,
                    selected,
                    tree_root,
                    &mut None,
                );
            }
        }
        viewport_rect
    }

    pub fn fixed_update(&self, delta: Duration) {
        let objects: Vec<_> = self.objects().collect();
        for object in objects {
            object.fixed_update_recursive(delta);
        }
    }

    pub fn destroy_object(&mut self, object: &Object) {
        if let Some(parent) = object.parent() {
            parent
                .inner
                .borrow_mut()
                .children
                .retain(|child| !Rc::ptr_eq(&child.inner, &object.inner));
        } else {
            self.children
                .retain(|child| !Rc::ptr_eq(&child.inner, &object.inner));
            self.roots.borrow_mut().retain(|root| {
                root.upgrade()
                    .is_some_and(|root| !root.is_same_object(object))
            });
        }

        let mut inner = object.inner.borrow_mut();
        inner.parent = None;
        inner.children.clear();
    }

    pub fn save(&self, path: impl AsRef<Path>) -> Result<(), anyhow::Error> {
        let text = ron::ser::to_string_pretty(self, ron::ser::PrettyConfig::new())?;
        crate::core::file_io::write_atomic(path.as_ref(), text.as_bytes())?;
        Ok(())
    }

    pub fn save_object(
        &self,
        object: &Object,
        path: impl AsRef<Path>,
    ) -> Result<(), anyhow::Error> {
        if !self
            .descendants()
            .any(|candidate| candidate.is_same_object(object))
        {
            anyhow::bail!("Object does not belong to this scene");
        }
        let path = path.as_ref();
        let text = ron::ser::to_string(object)?;
        let mut data = serialize::SceneData {
            children: vec![ron::from_str(&text)?],
        };
        data.children[0].local_scopes = ObjectReference::from_object(object).prefab_scope;
        self.rebase_saved_prefab_paths(&[object], &mut data.children, path)?;
        let text = ron::ser::to_string_pretty(&data, ron::ser::PrettyConfig::new())?;
        crate::core::file_io::write_atomic(path, text.as_bytes())?;
        Ok(())
    }

    pub fn save_excluding_objects(
        &self,
        path: impl AsRef<Path>,
        excluded_objects: &[String],
    ) -> Result<(), anyhow::Error> {
        let text = self.serialize_excluding_objects(excluded_objects)?;
        crate::core::file_io::write_atomic(path.as_ref(), text.as_bytes())?;
        Ok(())
    }

    pub fn save_excluding_roots(
        &self,
        path: impl AsRef<Path>,
        excluded_roots: &[Object],
    ) -> Result<(), anyhow::Error> {
        let path = path.as_ref();
        let serialized = self.serialize_excluding_roots(excluded_roots)?;
        let mut data = serialize::SceneData::from_ron(&serialized)?;
        let excluded = excluded_roots
            .iter()
            .map(Object::identity)
            .collect::<HashSet<_>>();
        let roots = self
            .children
            .iter()
            .filter(|object| !excluded.contains(&object.identity()))
            .collect::<Vec<_>>();
        self.rebase_saved_prefab_paths(&roots, &mut data.children, path)?;
        let text = ron::ser::to_string_pretty(&data, ron::ser::PrettyConfig::new())?;
        crate::core::file_io::write_atomic(path.as_ref(), text.as_bytes())?;
        Ok(())
    }

    fn rebase_saved_prefab_paths(
        &self,
        objects: &[&Object],
        data: &mut [serialize::ObjectData],
        destination: &Path,
    ) -> Result<(), anyhow::Error> {
        if objects.len() != data.len() {
            anyhow::bail!("Scene changed while preparing prefab references for saving");
        }
        for (object, saved) in objects.iter().zip(data) {
            if let Some(prefab) = &mut saved.prefab_path {
                let path = Path::new(prefab);
                let project_asset = path.components().next().is_some_and(
                    |component| matches!(component, PathComponent::Normal(name) if name == "res"),
                );
                if path.is_relative() && !project_asset {
                    let inner = object.inner.borrow();
                    let source = inner
                        .scene_source_path
                        .as_deref()
                        .or(self.source_path.as_deref());
                    let mut resolved = resolve_scene_path(source, prefab);
                    #[cfg(not(target_arch = "wasm32"))]
                    if !self.source_is_local && !resolved.is_file() {
                        let resource_path =
                            resolved.to_str().context("Prefab path is not UTF-8")?;
                        resolved = crate::core::render::local_asset_path(resource_path);
                    }
                    let destination_dir = destination
                        .parent()
                        .filter(|path| !path.as_os_str().is_empty())
                        .unwrap_or_else(|| Path::new("."));
                    let mut relative = relative_file_path(destination_dir, &resolved)?;
                    if relative.components().next().is_some_and(
                        |component| matches!(component, PathComponent::Normal(name) if name == "res"),
                    ) {
                        relative = Path::new(".").join(relative);
                    }
                    *prefab = relative
                        .to_str()
                        .context("Saved prefab path is not UTF-8")?
                        .to_owned();
                }
            } else {
                let children = object.children().collect::<Vec<_>>();
                let children = children.iter().collect::<Vec<_>>();
                self.rebase_saved_prefab_paths(&children, &mut saved.children, destination)?;
            }
        }
        Ok(())
    }

    pub fn serialize_excluding_roots(
        &self,
        excluded_roots: &[Object],
    ) -> Result<String, anyhow::Error> {
        struct FilteredScene<'a>(&'a [Object], HashSet<usize>);
        impl Serialize for FilteredScene<'_> {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                let children = self
                    .0
                    .iter()
                    .filter(|object| !self.1.contains(&object.identity()))
                    .collect::<Vec<_>>();
                let mut state = serializer.serialize_struct("SceneData", 1)?;
                state.serialize_field("children", &children)?;
                state.end()
            }
        }
        let excluded_identities = excluded_roots
            .iter()
            .map(Object::identity)
            .collect::<HashSet<_>>();
        Ok(ron::ser::to_string_pretty(
            &FilteredScene(&self.children, excluded_identities),
            ron::ser::PrettyConfig::new(),
        )?)
    }

    pub fn serialize_excluding_objects(
        &self,
        excluded_objects: &[String],
    ) -> Result<String, anyhow::Error> {
        fn filter_objects(
            objects: &mut Vec<serialize::ObjectData>,
            excluded_objects: &HashSet<String>,
        ) {
            objects.retain_mut(|object| {
                if excluded_objects.contains(&object.name) {
                    return false;
                }
                filter_objects(&mut object.children, excluded_objects);
                true
            });
        }

        let text = ron::ser::to_string_pretty(self, ron::ser::PrettyConfig::new())?;
        let mut data = serialize::SceneData::from_ron(&text)?;
        let excluded_objects = excluded_objects.iter().cloned().collect();
        filter_objects(&mut data.children, &excluded_objects);
        Ok(ron::ser::to_string_pretty(
            &data,
            ron::ser::PrettyConfig::new(),
        )?)
    }

    pub async fn restore_from_ron(
        &mut self,
        text: &str,
        renderer: &Renderer,
        preserved_roots: Vec<Object>,
    ) -> Result<(), anyhow::Error> {
        self.restore_from_ron_at_source(
            text,
            renderer,
            preserved_roots,
            self.source_path.clone(),
            self.source_is_local,
        )
        .await
    }

    pub async fn restore_from_ron_at_source(
        &mut self,
        text: &str,
        renderer: &Renderer,
        preserved_roots: Vec<Object>,
        source_path: Option<PathBuf>,
        source_is_local: bool,
    ) -> Result<(), anyhow::Error> {
        let mut restored: Scene = ron::de::from_str(text)?;
        restored.source_path = source_path;
        restored.source_is_local = source_is_local;
        restored.assign_source_path_to_objects();
        let result = async {
            if !restored.add_roots(preserved_roots.clone()) {
                anyhow::bail!("Could not restore a preserved editor object");
            }
            restored.prepare_assets(renderer).await
        }
        .await;
        if let Err(error) = result {
            for root in &preserved_roots {
                assign_scene_roots(root, &self.roots);
            }
            return Err(error);
        }
        *self = restored;
        Ok(())
    }

    pub async fn load(
        &mut self,
        file_name: &str,
        renderer: &Renderer,
    ) -> Result<(), anyhow::Error> {
        let text = renderer.load_text_asset(file_name).await?;
        let mut loaded: Scene = ron::de::from_str(&text)?;
        loaded.source_path = Some(normalize_scene_path(Path::new(file_name)));
        loaded.source_is_local = false;
        loaded.assign_source_path_to_objects();
        loaded.prepare_assets(renderer).await?;
        *self = loaded;
        Ok(())
    }

    pub async fn load_from_path(
        &mut self,
        path: impl AsRef<Path>,
        renderer: &Renderer,
    ) -> Result<(), anyhow::Error> {
        let path = normalize_scene_path(path.as_ref());
        #[cfg(not(target_arch = "wasm32"))]
        let text = crate::core::resource_pack::read_project_text(&path)
            .with_context(|| format!("Cannot read scene '{}'", path.display()))?;
        #[cfg(target_arch = "wasm32")]
        let text = std::fs::read_to_string(&path)
            .with_context(|| format!("Cannot read scene '{}'", path.display()))?;
        let mut loaded: Scene = ron::de::from_str(&text)
            .with_context(|| format!("Cannot parse scene '{}'", path.display()))?;
        loaded.source_path = Some(path);
        loaded.source_is_local = true;
        loaded.assign_source_path_to_objects();
        loaded.prepare_assets(renderer).await?;
        *self = loaded;
        Ok(())
    }

    /// Instantiates a prefab asset as an object under a parent in this scene.
    ///
    /// Paths under `res/` resolve from the project root; other relative paths
    /// resolve from the containing scene or prefab file.
    pub async fn instantiate_prefab(
        &mut self,
        parent: &mut Object,
        prefab_path: impl Into<String>,
        renderer: &Renderer,
    ) -> Result<Object, anyhow::Error> {
        let mut objects = Vec::new();
        for root in self.objects() {
            collect_objects(root, &mut objects);
        }
        if !objects.iter().any(|object| object.is_same_object(parent)) {
            anyhow::bail!("scene instance parent does not belong to this scene");
        }

        let prefab_path = prefab_path.into();
        let name = Path::new(&prefab_path)
            .file_stem()
            .and_then(|name| name.to_str())
            .filter(|name| !name.is_empty())
            .unwrap_or("Prefab");
        let instance = parent.create_object(name);
        instance.set_prefab_path(prefab_path);

        if let Err(error) = self.prepare_assets(renderer).await {
            instance.destroy();
            return Err(error);
        }

        Ok(instance)
    }

    fn assign_source_path_to_objects(&self) {
        if let Some(source_path) = &self.source_path {
            for root in self.objects() {
                assign_source_path_to_tree(&root, source_path);
            }
        }
    }

    pub(crate) async fn prepare_assets(
        &mut self,
        renderer: &Renderer,
    ) -> Result<(), anyhow::Error> {
        let root_ancestors = self.source_path.iter().cloned().collect::<Vec<_>>();
        let mut pending = VecDeque::new();
        for root in self.objects() {
            collect_prefab_instances(
                root,
                self.source_path.clone(),
                root_ancestors.clone(),
                self.source_is_local,
                &mut pending,
            );
        }

        while let Some((mut instance, prefab_path, source_path, ancestors, is_local)) =
            pending.pop_front()
        {
            let resolved_path = resolve_scene_path(source_path.as_deref(), &prefab_path);
            if ancestors.iter().any(|ancestor| ancestor == &resolved_path) {
                anyhow::bail!("cyclic prefab reference: {}", resolved_path.display());
            }

            let prefab_is_local = is_local || resolved_path.is_file();
            let text = if prefab_is_local {
                #[cfg(not(target_arch = "wasm32"))]
                let text = crate::core::resource_pack::read_project_text(&resolved_path)
                    .with_context(|| format!("loading prefab {}", resolved_path.display()))?;
                #[cfg(target_arch = "wasm32")]
                let text = std::fs::read_to_string(&resolved_path)
                    .with_context(|| format!("loading prefab {}", resolved_path.display()))?;
                text
            } else {
                let resource_path = resolved_path.to_string_lossy();
                renderer
                    .load_text_asset(&resource_path)
                    .await
                    .with_context(|| format!("loading prefab {}", resolved_path.display()))?
            };
            let data = serialize::SceneData::from_ron(&text)
                .with_context(|| format!("parsing prefab {}", resolved_path.display()))?;
            let mut nested_ancestors = ancestors;
            nested_ancestors.push(resolved_path.clone());

            let mut imported_roots = Vec::new();
            let single_root = data.children.len() == 1;
            for (index, mut object_data) in data.children.into_iter().enumerate() {
                assign_legacy_prefab_ids(&mut object_data, &index.to_string());
                let root = append_object_data(&mut instance, object_data);
                assign_source_path_to_tree(&root, &resolved_path);
                if single_root && root.prefab_path().is_none() {
                    imported_roots.extend(absorb_prefab_root(&instance, root)?);
                } else {
                    imported_roots.push(root);
                }
            }
            instance.set_prefab_loaded(true);

            for root in imported_roots {
                collect_prefab_instances(
                    root,
                    Some(resolved_path.clone()),
                    nested_ancestors.clone(),
                    prefab_is_local,
                    &mut pending,
                );
            }
        }

        let mut objects = Vec::new();
        for root in self.objects() {
            collect_objects(root, &mut objects);
        }

        let mut models = HashMap::new();
        let mut textures: HashMap<String, Rc<Texture>> = HashMap::new();
        for object in objects {
            let model_path = object
                .get_component::<Mesh3D>()
                .filter(|mesh| mesh.model().is_none())
                .and_then(|mesh| mesh.model_path().map(str::to_owned));
            if let Some(model_path) = model_path {
                let model = if let Some(model) = models.get(&model_path) {
                    Rc::clone(model)
                } else {
                    let model = renderer.load_model(&model_path).await?;
                    models.insert(model_path, Rc::clone(&model));
                    model
                };

                if let Some(mut mesh) = object.get_component_mut::<Mesh3D>() {
                    mesh.set_model(model);
                }
            }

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
                renderer.load_material_asset(&material).await?;
            }

            if let Some(image_path) = object
                .get_component::<Sprite2D>()
                .and_then(|sprite| sprite.image_path().map(str::to_owned))
            {
                let texture = if let Some(texture) = textures.get(&image_path) {
                    Rc::clone(texture)
                } else {
                    let texture = renderer.load_texture_asset(&image_path).await?;
                    textures.insert(image_path, Rc::clone(&texture));
                    texture
                };
                if let Some(mut sprite) = object.get_component_mut::<Sprite2D>() {
                    sprite.set_texture(texture);
                }
            }
        }

        Ok(())
    }
}

type PendingPrefab = (Object, String, Option<PathBuf>, Vec<PathBuf>, bool);

fn collect_prefab_instances(
    object: Object,
    source_path: Option<PathBuf>,
    ancestors: Vec<PathBuf>,
    is_local: bool,
    pending: &mut VecDeque<PendingPrefab>,
) {
    let source_path = object
        .inner
        .borrow()
        .scene_source_path
        .clone()
        .or(source_path);
    let mut ancestors = ancestors;
    if let Some(source_path) = &source_path
        && !ancestors.iter().any(|ancestor| ancestor == source_path)
    {
        ancestors.push(source_path.clone());
    }
    let (prefab_path, prefab_loaded) = {
        let inner = object.inner.borrow();
        (inner.prefab_path.clone(), inner.prefab_loaded)
    };
    if let Some(prefab_path) = prefab_path
        && !prefab_loaded
    {
        pending.push_back((
            object.clone_handle(),
            prefab_path,
            source_path.clone(),
            ancestors.clone(),
            is_local,
        ));
    }

    for child in object.children() {
        collect_prefab_instances(
            child,
            source_path.clone(),
            ancestors.clone(),
            is_local,
            pending,
        );
    }
}

fn assign_source_path_to_tree(object: &Object, source_path: &Path) {
    object.inner.borrow_mut().scene_source_path = Some(source_path.to_path_buf());
    for child in object.children() {
        assign_source_path_to_tree(&child, source_path);
    }
}

fn resolve_scene_path(source_path: Option<&Path>, scene_path: &str) -> PathBuf {
    let scene_path = Path::new(scene_path);
    let is_project_asset = scene_path
        .components()
        .next()
        .is_some_and(|component| matches!(component, PathComponent::Normal(name) if name == "res"));
    let resolved = if scene_path.is_absolute() {
        scene_path.to_path_buf()
    } else if is_project_asset {
        scene_path.to_path_buf()
    } else if let Some(source_path) = source_path {
        source_path
            .parent()
            .unwrap_or_else(|| Path::new(""))
            .join(scene_path)
    } else {
        scene_path.to_path_buf()
    };
    normalize_scene_path(&resolved)
}

fn normalize_scene_path(path: &Path) -> PathBuf {
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            PathComponent::CurDir => {}
            PathComponent::ParentDir if normalized.file_name().is_some() => {
                normalized.pop();
            }
            _ => normalized.push(component.as_os_str()),
        }
    }
    normalized
}

fn relative_file_path(base: &Path, path: &Path) -> Result<PathBuf, anyhow::Error> {
    let base = normalize_scene_path(&std::path::absolute(base)?);
    let path = normalize_scene_path(&std::path::absolute(path)?);
    let base_components = base.components().collect::<Vec<_>>();
    let path_components = path.components().collect::<Vec<_>>();
    let shared = base_components
        .iter()
        .zip(&path_components)
        .take_while(|(left, right)| left == right)
        .count();
    if shared == 0 {
        return Ok(path);
    }
    let mut result = PathBuf::new();
    for _ in shared..base_components.len() {
        result.push("..");
    }
    for component in &path_components[shared..] {
        result.push(component.as_os_str());
    }
    Ok(result)
}

fn collect_objects(object: Object, objects: &mut Vec<Object>) {
    objects.push(object.clone_handle());
    for child in object.children() {
        collect_objects(child, objects);
    }
}

impl Serialize for Scene {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut state = serializer.serialize_struct("SceneData", 1)?;
        state.serialize_field("children", &self.children)?;
        state.end()
    }
}

impl Serialize for Object {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let inner = self.inner.borrow();
        let mut state = serializer.serialize_struct("ObjectData", 6)?;
        state.serialize_field("id", &Some(&inner.id))?;
        if !inner.local_scopes.is_empty() {
            state.serialize_field("local_scopes", &inner.local_scopes)?;
        }
        state.serialize_field("name", &inner.name)?;
        let children = if inner.prefab_path.is_some() {
            &[][..]
        } else {
            inner.children.as_slice()
        };
        state.serialize_field("children", children)?;
        let removed = if inner.prefab_loaded {
            inner
                .prefab_baseline
                .keys()
                .filter(|kind| {
                    !inner
                        .components
                        .iter()
                        .any(|c| c.component_type() == **kind)
                })
                .map(|kind| kind.name().to_owned())
                .collect()
        } else {
            inner.removed_components.iter().cloned().collect::<Vec<_>>()
        };
        let overrides = PrefabOverrides {
            removed,
            // Only an instance made local needs its old root ID saved.
            root_id: inner
                .prefab_path
                .is_none()
                .then(|| inner.prefab_root_id.clone())
                .flatten(),
        };
        let mut components: Vec<&dyn Component> = inner
            .components
            .iter()
            .filter(|c| {
                inner
                    .prefab_baseline
                    .get(&c.component_type())
                    .is_none_or(|original| ron::ser::to_string(c).ok().as_ref() != Some(original))
            })
            .map(|c| c.as_ref())
            .collect();
        if !overrides.removed.is_empty() || overrides.root_id.is_some() {
            components.push(&overrides);
        }
        state.serialize_field("components", &components)?;
        state.serialize_field("prefab_path", &inner.prefab_path)?;
        state.end()
    }
}

#[derive(Serialize, Deserialize)]
struct LegacySceneInstance {
    scene_path: String,
}

#[derive(Serialize, Deserialize)]
struct PrefabOverrides {
    removed: Vec<String>,
    root_id: Option<String>,
}

#[typetag::serde(name = "engine.prefab_overrides")]
impl Component for PrefabOverrides {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

fn absorb_prefab_root(instance: &Object, root: Object) -> Result<Vec<Object>, anyhow::Error> {
    let (root_id, components, children) = {
        let mut inner = root.inner.borrow_mut();
        (
            inner.id.clone(),
            std::mem::take(&mut inner.components),
            std::mem::take(&mut inner.children),
        )
    };
    root.destroy();
    for child in &children {
        child.inner.borrow_mut().parent = Some(Rc::downgrade(&instance.inner));
    }

    let mut inner = instance.inner.borrow_mut();
    inner.prefab_root_id = Some(root_id);
    for component in components {
        let kind = component.component_type();
        inner
            .prefab_baseline
            .insert(kind, ron::ser::to_string(&component)?);
        let overridden = inner.components.iter().any(|c| c.component_type() == kind);
        if !overridden && !inner.removed_components.contains(kind.name()) {
            inner.components.push(component);
        }
    }
    inner.children.extend(children.iter().cloned());
    Ok(children)
}

#[typetag::serde(name = "engine.scene_instance")]
impl Component for LegacySceneInstance {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

impl<'de> Deserialize<'de> for Scene {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let data = serialize::SceneData::deserialize(deserializer)?;
        Ok(scene_from_data(data))
    }
}

fn scene_from_data(data: serialize::SceneData) -> Scene {
    let mut scene = Scene::new();
    for object_data in data.children {
        let serialize::ObjectData {
            id,
            local_scopes,
            name,
            children,
            components,
            prefab_path,
        } = object_data;
        let mut object = scene.create_object(name);
        if let Some(id) = id {
            object.inner.borrow_mut().id = id;
        }
        object.inner.borrow_mut().local_scopes = local_scopes;
        object_from_data(&mut object, children, components, prefab_path);
    }
    scene
}

fn object_from_data(
    object: &mut Object,
    children: Vec<serialize::ObjectData>,
    components: Vec<Box<dyn Component>>,
    prefab_path: Option<String>,
) {
    let mut prefab_path = prefab_path;
    for component in components {
        if let Some(legacy) = component.as_any().downcast_ref::<LegacySceneInstance>() {
            prefab_path.get_or_insert_with(|| legacy.scene_path.clone());
        } else if let Some(overrides) = component.as_any().downcast_ref::<PrefabOverrides>() {
            let mut inner = object.inner.borrow_mut();
            inner.removed_components = overrides.removed.iter().cloned().collect();
            inner.prefab_root_id = overrides.root_id.clone();
        } else {
            object.inner.borrow_mut().components.push(component);
        }
    }
    let legacy_target = object
        .get_component::<EguiWidget>()
        .is_some_and(|widget| matches!(widget.kind(), EguiWidgetKind::Viewport { .. }))
        .then(|| ObjectReference::from_object(object));
    if let Some(mut viewport) = object.get_component_mut::<Viewport>() {
        viewport.migrate_legacy_target(legacy_target);
    }
    if let Some(prefab_path) = prefab_path {
        object.set_prefab_path(prefab_path);
    }

    for object_data in children {
        append_object_data(object, object_data);
    }
}

fn assign_legacy_prefab_ids(data: &mut serialize::ObjectData, path: &str) {
    if data.id.is_none() {
        data.id = Some(format!("legacy-prefab:{path}"));
    }
    for (index, child) in data.children.iter_mut().enumerate() {
        assign_legacy_prefab_ids(child, &format!("{path}/{index}"));
    }
}

fn append_object_data(object: &mut Object, object_data: serialize::ObjectData) -> Object {
    let serialize::ObjectData {
        id,
        local_scopes,
        name,
        children,
        components,
        prefab_path,
    } = object_data;
    let mut child = object.create_object(name);
    if let Some(id) = id {
        child.inner.borrow_mut().id = id;
    }
    child.inner.borrow_mut().local_scopes = local_scopes;
    object_from_data(&mut child, children, components, prefab_path);
    child
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::{
        components::{material::Material, mesh3d::Mesh3D, sprite2d::Sprite2D},
        physics::{Collider3D, RigidBody3D, StaticBody3D},
        transform::{Transform2D, Transform3D},
    };

    #[test]
    fn object_references_survive_rename_reparent_and_scene_round_trip() {
        let mut scene = Scene::new();
        let mut parent = scene.create_object("Parent");
        let target = parent.create_object("Target");
        let owner = scene.create_object("Owner");
        let reference = ObjectReference::from_object(&target);
        assert!(reference.resolve(&owner).unwrap().is_same_object(&target));

        assert!(scene.reparent_object(&target, None));
        target.set_name("Renamed");
        assert!(reference.resolve(&owner).unwrap().is_same_object(&target));
        let text = ron::ser::to_string(&scene).unwrap();
        let mut restored: Scene = ron::de::from_str(&text).unwrap();
        let restored_owner = restored.find_object("Owner").unwrap();
        let restored_target = reference.resolve(&restored_owner).unwrap();
        assert_eq!(restored_target.name(), "Renamed");
        restored.destroy_object(&restored_target);
        assert!(reference.resolve(&restored_owner).is_none());
    }

    #[test]
    fn legacy_viewports_migrate_only_when_they_have_a_viewport_widget() {
        let mut scene = Scene::new();
        let with_widget = scene.create_object("With widget");
        with_widget.add_component(Viewport::new());
        with_widget.add_component(EguiWidget::viewport());
        let without_widget = scene.create_object("Without widget");
        without_widget.add_component(Viewport::new());
        let text = ron::ser::to_string(&scene).unwrap();
        assert!(text.contains("version:1"));
        let legacy = text.replace("version:1", "version:0");
        let restored: Scene = ron::de::from_str(&legacy).unwrap();
        let with_widget = restored.find_object("With widget").unwrap();
        assert!(
            with_widget
                .get_component::<Viewport>()
                .unwrap()
                .target()
                .unwrap()
                .resolve(&with_widget)
                .unwrap()
                .is_same_object(&with_widget)
        );
        assert!(
            restored
                .find_object("Without widget")
                .unwrap()
                .get_component::<Viewport>()
                .unwrap()
                .target()
                .is_none()
        );
    }

    #[test]
    fn object_references_distinguish_prefab_instances() {
        let mut prefab = Scene::new();
        let mut prefab_root = prefab.create_object("Prefab");
        prefab_root.create_object("Owner");
        let target = prefab_root.create_object("Target");
        let local_reference = ObjectReference::from_object(&target);
        let serialized = ron::ser::to_string(&prefab).unwrap();
        let mut scene = Scene::new();
        let mut first = scene.create_object("First instance");
        first.set_prefab_path("prefab.fscn".to_owned());
        let mut second = scene.create_object("Second instance");
        second.set_prefab_path("prefab.fscn".to_owned());
        for instance in [&mut first, &mut second] {
            let data = serialize::SceneData::from_ron(&serialized).unwrap();
            for root in data.children {
                append_object_data(instance, root);
            }
        }

        let first_owner = first.find_recursive("Owner").unwrap();
        let second_owner = second.find_recursive("Owner").unwrap();
        let first_target = first.find_recursive("Target").unwrap();
        let second_target = second.find_recursive("Target").unwrap();
        assert!(
            local_reference
                .resolve(&first_owner)
                .unwrap()
                .is_same_object(&first_target)
        );
        assert!(
            local_reference
                .resolve(&second_owner)
                .unwrap()
                .is_same_object(&second_target)
        );
        let explicit = ObjectReference::from_object(&second_target);
        assert!(
            explicit
                .resolve(&first_owner)
                .unwrap()
                .is_same_object(&second_target)
        );
    }
    #[test]
    fn making_a_prefab_local_preserves_child_references_and_root_order() {
        let mut scene = Scene::new();
        let mut parent = scene.create_object("Parent");
        parent.create_object("Before");
        let mut instance = parent.create_object("Instance");
        instance.set_prefab_path("prefab.fscn".to_owned());
        let first = instance.create_object("First");
        let second = instance.create_object("Second");
        instance.set_prefab_loaded(true);
        parent.create_object("After");
        let first_ref = ObjectReference::from_object(&first);
        let second_ref = ObjectReference::from_object(&second);
        assert_eq!(scene.make_prefab_local(&instance).unwrap().len(), 2);
        assert_eq!(
            parent
                .children()
                .map(|child| child.name())
                .collect::<Vec<_>>(),
            ["Before", "First", "Second", "After"]
        );
        assert!(first_ref.resolve(&parent).unwrap().is_same_object(&first));
        assert!(second_ref.resolve(&first).unwrap().is_same_object(&second));
        let text = ron::ser::to_string(&scene).unwrap();
        let restored: Scene = ron::from_str(&text).unwrap();
        let first = restored.find_object("First").unwrap();
        assert_eq!(first_ref.resolve(&first).unwrap().name(), "First");
        assert_eq!(second_ref.resolve(&first).unwrap().name(), "Second");
    }

    #[test]
    fn saving_object_scene_preserves_subtree_without_mutating_scene() {
        let mut scene = Scene::new();
        let original = std::env::temp_dir()
            .join("fractal-source")
            .join("original.fscn");
        scene.source_path = Some(original.clone());
        scene.source_is_local = true;
        let mut parent = scene.create_object("Parent");
        let mut object = parent.create_object("Exported");
        object.create_object("Child");
        object.add_component(Marker(42));
        let linked = object.create_object("Linked");
        linked.set_prefab_path("prefabs/room.fscn".to_owned());
        let path =
            std::env::temp_dir().join(format!("fractal-object-{}.fscn", uuid::Uuid::new_v4()));
        scene.save_object(&object, &path).unwrap();
        let saved: Scene = ron::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let saved_link = saved.find_object("Linked").unwrap().prefab_path().unwrap();
        assert_eq!(
            resolve_scene_path(Some(&path), &saved_link),
            resolve_scene_path(Some(&original), "prefabs/room.fscn")
        );
        std::fs::remove_file(path).unwrap();
        assert_eq!(
            saved
                .objects()
                .map(|object| object.name())
                .collect::<Vec<_>>(),
            ["Exported"]
        );
        assert!(saved.find_object("Child").is_some());
        assert_eq!(
            saved
                .find_object("Exported")
                .unwrap()
                .get_component::<Marker>()
                .unwrap()
                .0,
            42
        );
        assert!(scene.find_object("Parent").is_some());
        assert!(object.parent().unwrap().is_same_object(&parent));
    }

    #[test]
    fn localizing_root_instances_keeps_scoped_references_distinct() {
        let mut template = Scene::new();
        let mut root = template.create_object("Root");
        root.create_object("Target");
        let data = ron::ser::to_string(&template).unwrap();
        let mut scene = Scene::new();
        let mut first = scene.create_object("First instance");
        let mut second = scene.create_object("Second instance");
        for instance in [&mut first, &mut second] {
            instance.set_prefab_path("template.fscn".to_owned());
            for root in serialize::SceneData::from_ron(&data).unwrap().children {
                append_object_data(instance, root);
            }
            instance.set_prefab_loaded(true);
        }
        let first_target = first.find_recursive("Target").unwrap();
        let second_target = second.find_recursive("Target").unwrap();
        let first_ref = ObjectReference::from_object(&first_target);
        let second_ref = ObjectReference::from_object(&second_target);
        let first_root = scene.make_prefab_local(&first).unwrap().remove(0);
        let second_root = scene.make_prefab_local(&second).unwrap().remove(0);
        assert!(
            first_ref
                .resolve(&second_root)
                .unwrap()
                .is_same_object(&first_target)
        );
        assert!(
            second_ref
                .resolve(&first_root)
                .unwrap()
                .is_same_object(&second_target)
        );
        let restored: Scene = ron::from_str(&ron::ser::to_string(&scene).unwrap()).unwrap();
        let roots = restored.objects().collect::<Vec<_>>();
        assert_eq!(roots.len(), 2);
        assert!(
            first_ref
                .resolve(&roots[1])
                .unwrap()
                .is_same_object(&roots[0].find_recursive("Target").unwrap())
        );
        assert!(
            second_ref
                .resolve(&roots[0])
                .unwrap()
                .is_same_object(&roots[1].find_recursive("Target").unwrap())
        );
    }

    #[test]
    fn localizing_an_instance_with_components_does_not_discard_them() {
        let mut scene = Scene::new();
        let instance = scene.create_object("Instance");
        instance.set_prefab_path("template.fscn".to_owned());
        instance.set_prefab_loaded(true);
        instance.add_component(Marker(42));
        assert!(scene.make_prefab_local(&instance).is_err());
        assert_eq!(instance.get_component::<Marker>().unwrap().0, 42);
        assert!(scene.find_object("Instance").is_some());
    }

    #[test]
    fn localizing_nested_instances_preserves_references_after_round_trip() {
        let mut scene = Scene::new();
        let mut outer = scene.create_object("Outer");
        outer.set_prefab_path("outer.fscn".to_owned());
        outer.set_prefab_loaded(true);
        let mut inner = outer.create_object("Inner");
        inner.set_prefab_path("inner.fscn".to_owned());
        inner.set_prefab_loaded(true);
        let target = inner.create_object("Nested target");
        let reference = ObjectReference::from_object(&target);
        scene.make_prefab_local(&outer).unwrap();
        scene.make_prefab_local(&inner).unwrap();
        assert!(reference.resolve(&target).unwrap().is_same_object(&target));
        let restored: Scene = ron::from_str(&ron::ser::to_string(&scene).unwrap()).unwrap();
        let target = restored.find_object("Nested target").unwrap();
        assert!(reference.resolve(&target).unwrap().is_same_object(&target));
    }

    use serde::{Deserialize, Serialize};

    #[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
    struct Marker(u32);

    #[typetag::serde(name = "engine.test_marker")]
    impl Component for Marker {
        fn as_any(&self) -> &dyn Any {
            self
        }

        fn as_any_mut(&mut self) -> &mut dyn Any {
            self
        }
    }

    #[test]
    fn adding_an_attached_component_is_a_no_op() {
        let mut scene = Scene::new();
        let object = scene.create_object("test");

        assert_eq!(object.add_component(Marker(1)), ComponentStatus::Active);
        assert_eq!(object.add_component(Marker(2)), ComponentStatus::Active);
        assert_eq!(*object.get_component::<Marker>().unwrap(), Marker(1));
    }

    #[test]
    fn boxed_component_addition_reports_requirement_status() {
        let mut scene = Scene::new();
        let object = scene.create_object("test");

        let status = object.add_boxed_component(Box::new(RigidBody3D::new()));
        assert!(!status.is_active());
        assert_eq!(
            status.missing_requirements(),
            &[ComponentType::of::<Transform3D>()]
        );

        assert_eq!(
            object.add_boxed_component(Box::new(Transform3D::new())),
            ComponentStatus::Active
        );
        assert!(
            object
                .component_status::<RigidBody3D>()
                .is_some_and(|status| status.is_active())
        );
    }

    #[test]
    fn component_statuses_list_inactive_components_and_removal_works_by_type() {
        let mut scene = Scene::new();
        let object = scene.create_object("test");
        object.add_component(RigidBody3D::new());

        let statuses = object.component_statuses();
        assert_eq!(statuses.len(), 1);
        assert_eq!(statuses[0].0, ComponentType::of::<RigidBody3D>());
        assert_eq!(statuses[0].0.name(), std::any::type_name::<RigidBody3D>());
        assert!(!statuses[0].1.is_active());

        assert!(object.remove_component_type(statuses[0].0));
        assert!(object.component_statuses().is_empty());
    }

    #[test]
    fn objects_can_be_renamed() {
        let mut scene = Scene::new();
        let object = scene.create_object("before");

        object.set_name("after");

        assert_eq!(object.name(), "after");
        assert!(
            scene
                .find_object("after")
                .is_some_and(|found| found.is_same_object(&object))
        );
    }

    #[test]
    fn scene_objects_can_be_reparented_without_losing_descendants() {
        let mut scene = Scene::new();
        let mut first = scene.create_object("first");
        let mut child = first.create_object("child");
        let leaf = child.create_object("leaf");
        let second = scene.create_object("second");

        assert!(scene.reparent_object(&child, Some(&second)));
        assert!(
            child
                .parent()
                .is_some_and(|parent| parent.is_same_object(&second))
        );
        assert!(second.children().any(|item| item.is_same_object(&child)));
        assert!(child.children().any(|item| item.is_same_object(&leaf)));

        assert!(scene.reparent_object(&child, None));
        assert!(child.parent().is_none());
        assert!(scene.objects().any(|root| root.is_same_object(&child)));
    }

    #[test]
    fn scene_reparenting_rejects_cycles_and_objects_outside_the_scene() {
        let mut scene = Scene::new();
        let mut root = scene.create_object("root");
        let child = root.create_object("child");
        let outside = Object::new("outside".to_owned(), None);

        assert!(!scene.reparent_object(&root, Some(&child)));
        assert!(!scene.reparent_object(&outside, Some(&root)));
        assert!(root.parent().is_none());
        assert!(
            child
                .parent()
                .is_some_and(|parent| parent.is_same_object(&root))
        );
    }

    #[test]
    fn component_compatibility_checks_both_sides_of_the_constraint() {
        let mut scene = Scene::new();
        let object = scene.create_object("2D object");
        object.add_component(Transform2D::new());
        let mesh = Mesh3D::cube(Vector3::new(1.0, 1.0, 1.0));

        assert!(!object.is_component_compatible(&mesh));
        let status = object.add_component(mesh);
        assert!(!status.is_active());
        assert!(
            object
                .component_status::<Transform2D>()
                .is_some_and(|status| !status.is_active())
        );
    }

    #[test]
    fn find_object_searches_nested_children() {
        let mut scene = Scene::new();
        let mut parent = scene.create_object("parent");
        let child = parent.create_object("target");
        child.add_component(Marker(9));

        assert_eq!(
            scene
                .find_object("target")
                .and_then(|object| object.get_component::<Marker>().map(|marker| marker.0)),
            Some(9)
        );
        assert!(scene.find_object("missing").is_none());
    }

    #[test]
    fn find_object_by_identity_finds_nested_objects() {
        let mut scene = Scene::new();
        let mut parent = scene.create_object("parent");
        let child = parent.create_object("child");

        assert!(
            scene
                .find_object_by_identity(child.identity())
                .is_some_and(|found| found.is_same_object(&child))
        );
        assert!(scene.find_object_by_identity(usize::MAX).is_none());
    }

    #[test]
    fn descendants_include_nested_objects_in_depth_first_order() {
        let mut scene = Scene::new();
        let mut first = scene.create_object("first");
        let mut nested = first.create_object("nested");
        nested.create_object("deep");
        scene.create_object("second");

        let scene_descendants = scene.descendants().collect::<Vec<_>>();
        assert_eq!(
            scene_descendants
                .iter()
                .map(Object::name)
                .collect::<Vec<_>>(),
            ["first", "nested", "deep", "second"]
        );
        assert_eq!(
            first
                .descendants()
                .map(|object| object.name())
                .collect::<Vec<_>>(),
            ["nested", "deep"]
        );
    }

    #[test]
    fn prefab_instances_save_the_reference_without_generated_children() {
        let mut scene = Scene::new();
        let mut root = scene.create_object("World");
        let mut instance = root.create_object("Room");
        let generated_child = instance.create_object("Imported Root");
        instance.set_prefab_path("rooms/room.fscn".to_owned());

        let text = ron::ser::to_string(&scene).unwrap();
        let restored: Scene = ron::de::from_str(&text).unwrap();
        let restored_instance = restored.find_object("Room").unwrap();

        assert_eq!(
            restored_instance.prefab_path().as_deref(),
            Some("rooms/room.fscn")
        );
        assert!(restored_instance.component_statuses().is_empty());
        assert!(restored.find_object("Imported Root").is_none());
        assert!(generated_child.is_orphan());
    }

    #[test]
    fn legacy_scene_instance_component_migrates_to_prefab_metadata() {
        let mut scene = Scene::new();
        let instance = scene.create_object("Room");
        instance.add_component(LegacySceneInstance {
            scene_path: "rooms/room.fscn".to_owned(),
        });

        let text = ron::ser::to_string(&scene).expect("serialize legacy scene instance");
        let restored: Scene = ron::de::from_str(&text).expect("load legacy scene instance");
        let restored_instance = restored.find_object("Room").unwrap();

        assert_eq!(
            restored_instance.prefab_path().as_deref(),
            Some("rooms/room.fscn")
        );
        assert!(restored_instance.component_statuses().is_empty());
    }

    #[test]
    fn nested_scene_paths_resolve_relative_to_the_referencing_scene() {
        assert_eq!(
            resolve_scene_path(Some(Path::new("levels/main.fscn")), "rooms/room.fscn"),
            PathBuf::from("levels/rooms/room.fscn")
        );
        assert_eq!(
            resolve_scene_path(
                Some(Path::new("levels/rooms/room.fscn")),
                "../props/tree.fscn"
            ),
            PathBuf::from("levels/props/tree.fscn")
        );

        let mut scene = Scene::new();
        scene.source_path = Some(PathBuf::from("levels/main.fscn"));
        let mut root = scene.create_object("Root");
        let mut nested_root = root.create_object("Nested Root");
        assign_source_path_to_tree(&nested_root, Path::new("levels/rooms/room.fscn"));
        let nested_instance = nested_root.create_object("Tree Instance");
        nested_instance.set_prefab_path("../props/tree.fscn".to_owned());
        let mut pending = VecDeque::new();
        collect_prefab_instances(
            root,
            scene.source_path.clone(),
            scene.source_path.iter().cloned().collect(),
            false,
            &mut pending,
        );
        assert_eq!(
            pending.front().unwrap().2,
            Some(PathBuf::from("levels/rooms/room.fscn"))
        );
    }

    #[test]
    fn linked_scene_data_is_attached_as_instance_children() {
        let mut source = Scene::new();
        let mut source_root = source.create_object("Linked Root");
        source_root.add_component(Transform3D::new());
        let source_child = source_root.create_object("Linked Child");
        source_child.add_component(Marker(12));

        let source_text = ron::ser::to_string(&source).unwrap();
        let data = serialize::SceneData::from_ron(&source_text).unwrap();
        let mut destination = Scene::new();
        let mut instance = destination.create_object("Instance");
        for object_data in data.children {
            append_object_data(&mut instance, object_data);
        }

        let linked_child = destination.find_object("Linked Child").unwrap();
        assert_eq!(
            linked_child
                .get_component::<Marker>()
                .map(|marker| marker.0),
            Some(12)
        );
        assert_eq!(linked_child.parent().unwrap().name(), "Linked Root");
    }

    #[test]
    fn destroying_a_child_detaches_only_that_object() {
        let mut scene = Scene::new();
        let mut parent = scene.create_object("parent");
        let child = parent.create_object("child");
        let sibling = parent.create_object("sibling");

        assert!(child.destroy());
        assert!(child.parent().is_none());
        assert!(!child.destroy());
        let children = parent.children().collect::<Vec<_>>();
        assert_eq!(children.len(), 1);
        assert!(children[0].is_same_object(&sibling));
    }

    #[test]
    fn add_root_rejects_parented_and_duplicate_objects() {
        let mut scene = Scene::new();
        let mut source_scene = Scene::new();
        let mut root = source_scene.create_object("preserved root");
        let child = root.create_object("child");

        assert!(scene.add_root(root.clone_handle()));
        assert!(!scene.add_root(root));
        assert!(!scene.add_root(child));
        assert_eq!(scene.objects().count(), 1);
    }

    #[test]
    fn saving_can_exclude_editor_objects_without_mutating_the_live_scene() {
        let mut scene = Scene::new();
        let mut world = scene.create_object("World");
        let child = world.create_object("Child");
        child.add_component(Marker(5));
        let mut gizmo = world.create_object("__EditorGizmo");
        gizmo.create_object("X Gizmo Axis");
        scene.create_object("__EditorToolbar");

        let path = std::env::temp_dir().join(format!(
            "fractal_engine_filtered_scene_{}.fscn",
            std::process::id()
        ));
        scene
            .save_excluding_objects(
                &path,
                &["__EditorToolbar".to_string(), "__EditorGizmo".to_string()],
            )
            .expect("save editor scene");
        let text = std::fs::read_to_string(&path).expect("read scene");
        let restored: Scene = ron::de::from_str(&text).expect("deserialize scene");

        assert!(restored.find_object("__EditorToolbar").is_none());
        assert!(restored.find_object("__EditorGizmo").is_none());
        assert!(restored.find_object("X Gizmo Axis").is_none());
        assert_eq!(
            restored
                .find_object("Child")
                .and_then(|object| object.get_component::<Marker>().map(|marker| marker.0)),
            Some(5)
        );
        assert!(scene.find_object("__EditorToolbar").is_some());
        assert!(scene.find_object("X Gizmo Axis").is_some());
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn saving_scene_to_another_directory_preserves_prefab_references() {
        let directory = std::env::temp_dir().join(format!(
            "fractal-scene-save-as-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&directory).unwrap();
        let destination_dir = directory.join("moved");
        std::fs::create_dir(&destination_dir).unwrap();
        let original = directory.join("original.fscn");
        let destination = destination_dir.join("copy.fscn");
        let mut scene = Scene::new();
        scene.source_path = Some(original.clone());
        scene.source_is_local = true;
        let instance = scene.create_object("Prefab");
        instance.set_prefab_path("prefabs/room.fscn".to_owned());
        let project_instance = scene.create_object("Project Prefab");
        project_instance.set_prefab_path("res/prefab.fscn".to_owned());
        let nested_res_instance = scene.create_object("Nested Res Prefab");
        nested_res_instance.set_prefab_path("moved/res/nested.fscn".to_owned());
        scene.save_excluding_roots(&destination, &[]).unwrap();
        let text = std::fs::read_to_string(&destination).unwrap();
        let restored: Scene = ron::de::from_str(&text).unwrap();
        let saved_prefab = restored
            .find_object("Prefab")
            .unwrap()
            .prefab_path()
            .unwrap();
        assert_eq!(
            resolve_scene_path(Some(&destination), &saved_prefab),
            resolve_scene_path(Some(&original), "prefabs/room.fscn")
        );
        assert_eq!(
            restored
                .find_object("Project Prefab")
                .unwrap()
                .prefab_path()
                .as_deref(),
            Some("res/prefab.fscn")
        );
        let nested_prefab = restored
            .find_object("Nested Res Prefab")
            .unwrap()
            .prefab_path()
            .unwrap();
        assert_eq!(
            resolve_scene_path(Some(&destination), &nested_prefab),
            resolve_scene_path(Some(&original), "moved/res/nested.fscn")
        );
        assert_eq!(instance.prefab_path().as_deref(), Some("prefabs/room.fscn"));
        std::fs::remove_file(destination).unwrap();
        std::fs::remove_dir(destination_dir).unwrap();
        std::fs::remove_dir(directory).unwrap();
    }

    #[test]
    fn serialization_excludes_only_the_selected_editor_roots() {
        let mut scene = Scene::new();
        let editor_root = scene.create_object("Editor UI");
        let mut world = scene.create_object("World");
        world.create_object("Editor UI");

        let text = scene
            .serialize_excluding_roots(&[editor_root])
            .expect("serialize game roots");
        let restored: Scene = ron::de::from_str(&text).expect("deserialize game roots");

        assert_eq!(
            restored
                .objects()
                .map(|root| root.name())
                .collect::<Vec<_>>(),
            ["World"]
        );
        assert!(restored.find_object("Editor UI").is_some());
        assert!(scene.find_object("Editor UI").is_some());
    }

    #[test]
    fn component_trait_objects_round_trip_through_ron() {
        use crate::core::scene::serialize::ObjectData;

        let data = ObjectData {
            id: None,
            local_scopes: Vec::new(),
            name: "test".to_string(),
            children: Vec::new(),
            components: vec![Box::new(Marker(42))],
            prefab_path: None,
        };

        let ron = ron::ser::to_string(&data).expect("serialize object data");
        let restored: ObjectData = ron::de::from_str(&ron).expect("deserialize object data");

        assert_eq!(restored.name, "test");
        assert_eq!(
            restored.components[0]
                .as_any()
                .downcast_ref::<Marker>()
                .copied(),
            Some(Marker(42))
        );
    }

    #[test]
    fn scene_save_load_round_trips_hierarchy_and_components() {
        let mut scene = Scene::new();
        let mut object = scene.create_object("parent");
        object.add_component(Marker(7));
        let child = object.create_object("child");
        child.add_component(Marker(11));

        let path =
            std::env::temp_dir().join(format!("fractal_engine_scene_{}.fscn", std::process::id()));

        scene.save(&path).expect("save scene");
        let text = std::fs::read_to_string(&path).expect("read saved scene");
        let restored: Scene = ron::de::from_str(&text).expect("load scene");

        let parent = restored.objects().next().expect("parent object");
        assert_eq!(parent.name(), "parent");
        assert_eq!(
            parent.get_component::<Marker>().map(|marker| marker.0),
            Some(7)
        );

        let child = parent.children().next().expect("child object");
        assert_eq!(child.name(), "child");
        assert_eq!(
            child.get_component::<Marker>().map(|marker| marker.0),
            Some(11)
        );

        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn demo_resource_scene_deserializes() {
        let text = std::fs::read_to_string("res/engine.fscn").expect("read demo scene");
        let scene: Scene = ron::de::from_str(&text).expect("deserialize demo scene");

        assert_eq!(scene.objects().count(), 1);
        let viewport = scene.find_object("Main Viewport").expect("viewport");
        assert!(
            viewport
                .component_status::<crate::core::components::viewport::Viewport>()
                .is_some_and(|status| status.is_active())
        );
        let plane = scene.find_object("Plane").expect("plane object");
        let cube = scene
            .find_object("Falling Cube")
            .expect("falling cube object");
        assert!(scene.find_object("Cube").is_none());
        assert!(scene.find_object("Point Light").is_none());
        assert!(
            plane
                .component_status::<StaticBody3D>()
                .is_some_and(|status| status.is_active())
        );
        assert!(
            plane
                .component_status::<Collider3D>()
                .is_some_and(|status| status.is_active())
        );
        assert!(
            cube.component_status::<RigidBody3D>()
                .is_some_and(|status| status.is_active())
        );
        assert!(
            cube.component_status::<Collider3D>()
                .is_some_and(|status| status.is_active())
        );
        assert!(
            plane
                .component_status::<Mesh3D>()
                .is_some_and(|status| status.is_active())
        );
        let plane_mesh = plane.get_component::<Mesh3D>().unwrap();
        let ground_material = plane_mesh.material(0).expect("ground material");
        assert_eq!(ground_material.base_color(), [0.22, 0.24, 0.28, 1.0]);
        assert_eq!(ground_material.roughness(), 0.9);
        assert!(
            cube.component_status::<Mesh3D>()
                .is_some_and(|status| status.is_active())
        );
        assert!(
            cube.get_component::<Mesh3D>()
                .unwrap()
                .material_slots()
                .is_empty()
        );
    }

    #[test]
    fn mesh_materials_round_trip_with_their_slot_data() {
        let mut scene = Scene::new();
        let object = scene.create_object("Metal Mesh");
        object.add_component(Transform3D::new());
        let mut mesh = Mesh3D::cube(cgmath::Vector3::new(1.0, 1.0, 1.0));
        let mut material = Material::new("Steel");
        material.set_base_color([0.4, 0.5, 0.6, 1.0]);
        material.set_metallic(0.85);
        material.set_roughness(0.2);
        material.set_metallic_roughness_texture("textures/steel_mr.png");
        mesh.set_material(0, material);
        object.add_component(mesh);

        let serialized = ron::ser::to_string(&scene).unwrap();
        let loaded: Scene = ron::de::from_str(&serialized).unwrap();
        let loaded_material = loaded
            .find_object("Metal Mesh")
            .unwrap()
            .get_component::<Mesh3D>()
            .unwrap()
            .material(0)
            .unwrap()
            .clone();

        assert_eq!(loaded_material.name(), "Steel");
        assert_eq!(loaded_material.base_color(), [0.4, 0.5, 0.6, 1.0]);
        assert_eq!(loaded_material.metallic(), 0.85);
        assert_eq!(loaded_material.roughness(), 0.2);
        assert_eq!(
            loaded_material.metallic_roughness_texture(),
            Some("textures/steel_mr.png")
        );
    }

    #[test]
    fn sprite_components_round_trip_and_activate_with_requirements() {
        let mut scene = Scene::new();
        let sprite = scene.create_object("Sprite");
        sprite.add_component(Transform2D::new());
        sprite.add_component(Sprite2D::new(cgmath::Vector2::new(32.0, 24.0)));

        let serialized = ron::ser::to_string(&scene).expect("serialize 2D scene");
        let restored: Scene = ron::de::from_str(&serialized).expect("deserialize 2D scene");
        assert!(
            restored
                .find_object("Sprite")
                .unwrap()
                .component_status::<Sprite2D>()
                .is_some_and(|status| status.is_active())
        );
    }

    #[test]
    fn scene_egui_widgets_render_and_round_trip() {
        let mut scene = Scene::new();
        let mut panel = scene.create_object("HUD");
        panel.add_component(crate::core::components::ui::EguiWidget::panel("HUD"));
        let label = panel.create_object("Status");
        label.add_component(crate::core::components::ui::EguiWidget::label("Ready"));

        let serialized = ron::ser::to_string(&scene).expect("serialize egui scene widgets");
        let restored: Scene =
            ron::de::from_str(&serialized).expect("deserialize egui scene widgets");
        let context = egui::Context::default();
        let mut output = context.run_ui(egui::RawInput::default(), |ui| restored.egui_ui(ui));

        output.textures_delta.clear();
        assert!(!output.shapes.is_empty());
        assert!(
            restored
                .find_object("HUD")
                .unwrap()
                .get_component::<crate::core::components::ui::EguiWidget>()
                .is_some()
        );
    }

    #[test]
    fn scene_ui_uses_its_viewport_or_the_screen() {
        use crate::core::components::{
            ui::{EguiWidget, EguiWidgetKind, viewport_ui_frame},
            viewport::Viewport,
        };

        let mut scene = Scene::new();
        let mut viewport = scene.create_object("Game Viewport");
        viewport.add_component(Viewport::for_target(&viewport));
        let mut widget = EguiWidget::viewport();
        *widget.kind_mut() = EguiWidgetKind::Viewport {
            width: 120.0,
            height: 80.0,
        };
        viewport.add_component(widget);
        let mut camera = viewport.create_object("Camera");
        camera
            .create_object("Viewport Label")
            .add_component(EguiWidget::label("Viewport UI"));
        scene
            .create_object("Screen Label")
            .add_component(EguiWidget::label("Screen UI"));

        let context = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let mut output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ui| scene.egui_ui(ui),
        );
        let viewport_rect = viewport_ui_frame(&context).rects[&viewport.identity()];
        let text_clip = |name| {
            output
                .shapes
                .iter()
                .find_map(|clipped| match &clipped.shape {
                    egui::Shape::Text(text) if text.galley.text() == name => {
                        Some(clipped.clip_rect)
                    }
                    _ => None,
                })
                .expect("scene label is visible")
        };
        assert_eq!(text_clip("Viewport UI"), viewport_rect);
        assert_eq!(text_clip("Screen UI"), screen);
        output.textures_delta.clear();
    }

    #[test]
    fn scene_ui_anchors_to_its_viewport_or_screen_and_round_trips() {
        use crate::core::components::{
            ui::{EguiAnchor, EguiPosition, EguiWidget, EguiWidgetKind, viewport_ui_frame},
            viewport::Viewport,
        };

        let mut scene = Scene::new();
        let mut viewport = scene.create_object("Viewport");
        viewport.add_component(Viewport::for_target(&viewport));
        let mut viewport_widget = EguiWidget::viewport();
        *viewport_widget.kind_mut() = EguiWidgetKind::Viewport {
            width: 200.0,
            height: 100.0,
        };
        viewport_widget.set_position(Some(EguiPosition {
            anchor: EguiAnchor::Center,
            offset: [-20.0, 10.0],
        }));
        viewport.add_component(viewport_widget);
        let position = |offset| EguiPosition {
            anchor: EguiAnchor::BottomRight,
            offset,
        };
        let mut viewport_label = EguiWidget::label("Viewport anchor");
        viewport_label.set_position(Some(position([-5.0, -7.0])));
        viewport
            .create_object("Viewport Label")
            .add_component(viewport_label);
        let mut screen_label = EguiWidget::label("Screen anchor");
        screen_label.set_position(Some(position([-10.0, -12.0])));
        scene
            .create_object("Screen Label")
            .add_component(screen_label);

        let serialized = ron::ser::to_string(&scene).unwrap();
        let restored: Scene = ron::de::from_str(&serialized).unwrap();
        assert_eq!(
            restored
                .find_object("Screen Label")
                .unwrap()
                .get_component::<EguiWidget>()
                .unwrap()
                .position(),
            Some(position([-10.0, -12.0]))
        );

        let context = egui::Context::default();
        for size in [egui::vec2(800.0, 600.0), egui::vec2(640.0, 480.0)] {
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, size);
            let frame = || {
                context.run_ui(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        ..Default::default()
                    },
                    |ui| scene.egui_ui(ui),
                )
            };
            let mut first = frame();
            first.textures_delta.clear();
            let mut output = frame();
            let viewport_rect = viewport_ui_frame(&context).rects[&viewport.identity()];
            assert!(
                (viewport_rect.center() - (screen.center() + egui::vec2(-20.0, 10.0))).length()
                    < 1.0,
                "viewport {viewport_rect:?} in {screen:?}"
            );
            for (name, bounds, offset) in [
                ("Viewport anchor", viewport_rect, [-5.0, -7.0]),
                ("Screen anchor", screen, [-10.0, -12.0]),
            ] {
                let rect = output
                    .shapes
                    .iter()
                    .find_map(|clipped| match &clipped.shape {
                        egui::Shape::Text(text) if text.galley.text() == name => {
                            Some(egui::Rect::from_min_size(text.pos, text.galley.size()))
                        }
                        _ => None,
                    })
                    .expect("anchored label is drawn");
                assert!(
                    (rect.right() - (bounds.right() + offset[0])).abs() < 1.0
                        && (rect.bottom() - (bounds.bottom() + offset[1])).abs() < 1.0,
                    "{name}: {rect:?} in {bounds:?}"
                );
            }
            output.textures_delta.clear();
        }
    }

    #[test]
    fn manually_positioned_scene_button_remains_interactive() {
        use crate::core::components::ui::{EguiAnchor, EguiPosition, EguiWidget};

        let mut scene = Scene::new();
        let button = scene.create_object("Button");
        let mut widget = EguiWidget::button("Positioned button");
        widget.set_position(Some(EguiPosition {
            anchor: EguiAnchor::BottomRight,
            offset: [-10.0, -10.0],
        }));
        button.add_component(widget);
        let clicks = Rc::new(std::cell::Cell::new(0));
        let count = Rc::clone(&clicks);
        button
            .activated()
            .connect(move |_| count.set(count.get() + 1));
        let context = egui::Context::default();
        let frame = |events| {
            context.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(400.0, 300.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| scene.egui_ui(ui),
            )
        };
        let mut output = frame(Vec::new());
        output.textures_delta.clear();
        let mut output = frame(Vec::new());
        let position = output
            .shapes
            .iter()
            .find_map(|clipped| match &clipped.shape {
                egui::Shape::Text(text) if text.galley.text() == "Positioned button" => {
                    Some(text.pos + egui::vec2(4.0, 6.0))
                }
                _ => None,
            })
            .expect("positioned button is visible");
        output.textures_delta.clear();
        for pressed in [true, false] {
            let mut output = frame(vec![
                egui::Event::PointerMoved(position),
                egui::Event::PointerButton {
                    pos: position,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
            output.textures_delta.clear();
        }
        assert_eq!(clicks.get(), 1);
    }

    #[test]
    fn viewport_menu_does_not_escape_its_viewport() {
        use crate::core::components::{
            ui::{EguiWidget, EguiWidgetKind, viewport_ui_frame},
            viewport::Viewport,
        };
        let mut scene = Scene::new();
        let mut viewport = scene.create_object("Viewport");
        viewport.add_component(Viewport::for_target(&viewport));
        let mut widget = EguiWidget::viewport();
        *widget.kind_mut() = EguiWidgetKind::Viewport {
            width: 120.0,
            height: 40.0,
        };
        viewport.add_component(widget);
        let mut menu = viewport.create_object("Menu");
        menu.add_component(EguiWidget::menu_button("Open menu"));
        menu.create_object("Item")
            .add_component(EguiWidget::label("Menu content"));
        let menu_action = menu.create_object("Menu action");
        menu_action.add_component(EguiWidget::button(
            "A menu action that extends beyond the viewport",
        ));
        let menu_clicks = Rc::new(std::cell::Cell::new(0));
        let clicks = Rc::clone(&menu_clicks);
        menu_action
            .activated()
            .connect(move |_| clicks.set(clicks.get() + 1));

        let context = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let editor_clicks = std::cell::Cell::new(0);
        let editor_button =
            egui::Rect::from_min_size(egui::pos2(150.0, 10.0), egui::vec2(100.0, 30.0));
        let frame = |events| {
            context.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ui| {
                    scene.egui_ui(ui);
                    if ui.put(editor_button, egui::Button::new("Editor")).clicked() {
                        editor_clicks.set(editor_clicks.get() + 1);
                    }
                },
            )
        };
        let mut output = frame(Vec::new());
        let menu_position = output
            .shapes
            .iter()
            .find_map(|clipped| match &clipped.shape {
                egui::Shape::Text(text) if text.galley.text() == "Open menu" => {
                    Some(text.pos + egui::vec2(4.0, 6.0))
                }
                _ => None,
            })
            .expect("menu button is visible");
        output.textures_delta.clear();
        for pressed in [true, false] {
            let mut output = frame(vec![
                egui::Event::PointerMoved(menu_position),
                egui::Event::PointerButton {
                    pos: menu_position,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
            output.textures_delta.clear();
        }
        let mut output = frame(Vec::new());
        let clip = output
            .shapes
            .iter()
            .find_map(|clipped| match &clipped.shape {
                egui::Shape::Text(text) if text.galley.text() == "Menu content" => {
                    Some(clipped.clip_rect)
                }
                _ => None,
            })
            .expect("menu content is drawn");
        let viewport_rect = viewport_ui_frame(&context).rects[&viewport.identity()];
        assert!(
            viewport_rect.contains_rect(clip),
            "menu clip {clip:?} exceeds {viewport_rect:?}"
        );
        output.textures_delta.clear();
        let outside = editor_button.center();
        for pressed in [true, false] {
            let mut output = frame(vec![
                egui::Event::PointerMoved(outside),
                egui::Event::PointerButton {
                    pos: outside,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
            output.textures_delta.clear();
        }
        assert_eq!(editor_clicks.get(), 1);
        assert_eq!(menu_clicks.get(), 0);
    }

    #[test]
    fn viewport_nested_menu_activates_and_closes() {
        use crate::core::components::{
            ui::{EguiWidget, EguiWidgetKind},
            viewport::Viewport,
        };
        let mut scene = Scene::new();
        let mut viewport = scene.create_object("Viewport");
        viewport.add_component(Viewport::for_target(&viewport));
        let mut widget = EguiWidget::viewport();
        *widget.kind_mut() = EguiWidgetKind::Viewport {
            width: 400.0,
            height: 300.0,
        };
        viewport.add_component(widget);
        let mut menu = viewport.create_object("Menu");
        menu.add_component(EguiWidget::menu_button("Parent menu"));
        let mut submenu = menu.create_object("Submenu");
        submenu.add_component(EguiWidget::menu_button("Child menu"));
        let action = submenu.create_object("Action");
        action.add_component(EguiWidget::button("Nested action"));
        let activations = Rc::new(std::cell::Cell::new(0));
        let count = Rc::clone(&activations);
        action
            .activated()
            .connect(move |_| count.set(count.get() + 1));

        let context = egui::Context::default();
        let frame = |events| {
            context.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800.0, 600.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| scene.egui_ui(ui),
            )
        };
        for label in ["Parent menu", "Child menu", "Nested action"] {
            let mut output = frame(Vec::new());
            let position = output
                .shapes
                .iter()
                .find_map(|clipped| match &clipped.shape {
                    egui::Shape::Text(text) if text.galley.text() == label => {
                        Some(text.pos + egui::vec2(4.0, 6.0))
                    }
                    _ => None,
                })
                .expect("menu item is visible");
            output.textures_delta.clear();
            for pressed in [true, false] {
                let mut output = frame(vec![
                    egui::Event::PointerMoved(position),
                    egui::Event::PointerButton {
                        pos: position,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ]);
                output.textures_delta.clear();
            }
        }
        assert_eq!(activations.get(), 1);
        let mut output = frame(Vec::new());
        assert!(!output.shapes.iter().any(|clipped| {
            matches!(&clipped.shape, egui::Shape::Text(text) if text.galley.text() == "Child menu")
        }));
        output.textures_delta.clear();
    }

    #[test]
    fn editor_confines_scene_panels_and_screen_ui_to_the_preview() {
        use crate::core::components::ui::{DockPanelKind, EguiWidget};

        let mut scene = Scene::new();
        let mut editor = scene.create_object("Editor UI");
        editor.add_component(EguiWidget::editor_root());
        let mut left = editor.create_object("Editor Hierarchy");
        left.add_component(EguiWidget::dock_panel(DockPanelKind::Left));
        let editor_button = left.create_object("Editor Button");
        editor_button.add_component(EguiWidget::button("Editor Action"));
        let editor_clicks = Rc::new(std::cell::Cell::new(0));
        let clicks = Rc::clone(&editor_clicks);
        editor_button
            .activated()
            .connect(move |_| clicks.set(clicks.get() + 1));
        let central = editor.create_object("Editor Viewport");
        central.add_component(EguiWidget::dock_panel(DockPanelKind::Central));
        let mut game_panel = scene.create_object("Game Panel");
        game_panel.add_component(EguiWidget::dock_panel(DockPanelKind::Left));
        game_panel
            .create_object("Panel Heading")
            .add_component(EguiWidget::label("Game"));
        let game_button = game_panel.create_object("Game Button");
        game_button.add_component(EguiWidget::button("Game Panel UI"));
        let game_clicks = Rc::new(std::cell::Cell::new(0));
        let clicks = Rc::clone(&game_clicks);
        game_button
            .activated()
            .connect(move |_| clicks.set(clicks.get() + 1));
        scene
            .create_object("Screen Label")
            .add_component(EguiWidget::label("Game Screen UI"));

        let context = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let mut viewport_rect = None;
        let mut output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ui| viewport_rect = scene.egui_ui_in_editor(ui, &mut None, None, &editor, None),
        );
        let viewport_rect = viewport_rect.expect("editor preview is visible");
        assert!(viewport_rect.left() > screen.left());
        for label in ["Game Panel UI", "Game Screen UI"] {
            let clipped = output.shapes.iter().find(|clipped| {
                matches!(&clipped.shape, egui::Shape::Text(text) if text.galley.text() == label)
            }).expect("game UI label is visible");
            assert!(viewport_rect.contains_rect(clipped.clip_rect));
        }
        let button_positions = ["Editor Action", "Game Panel UI"].map(|label| {
            output
                .shapes
                .iter()
                .find_map(|clipped| match &clipped.shape {
                    egui::Shape::Text(text) if text.galley.text() == label => {
                        Some(text.pos + egui::vec2(4.0, 6.0))
                    }
                    _ => None,
                })
                .expect("button is visible")
        });
        output.textures_delta.clear();
        for position in button_positions {
            for pressed in [true, false] {
                let mut output = context.run_ui(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        events: vec![
                            egui::Event::PointerMoved(position),
                            egui::Event::PointerButton {
                                pos: position,
                                button: egui::PointerButton::Primary,
                                pressed,
                                modifiers: egui::Modifiers::NONE,
                            },
                        ],
                        ..Default::default()
                    },
                    |ui| {
                        scene.egui_ui_in_editor(ui, &mut None, None, &editor, None);
                    },
                );
                output.textures_delta.clear();
            }
        }
        assert_eq!(editor_clicks.get(), 1);
        assert_eq!(game_clicks.get(), 1);
    }

    #[test]
    fn scene_egui_editor_panels_track_tree_selection_and_viewport() {
        use crate::core::components::ui::{DockPanelKind, EguiWidget};

        let mut scene = Scene::new();
        let target = scene.create_object("Target");
        let mut editor = scene.create_object("Editor UI");
        editor.add_component(EguiWidget::editor_root());

        let mut hierarchy = editor.create_object("Hierarchy");
        hierarchy.add_component(EguiWidget::dock_panel(DockPanelKind::Left));
        let tree = hierarchy.create_object("Scene Tree");
        tree.add_component(EguiWidget::scene_tree());

        let mut viewport = editor.create_object("Viewport Panel");
        viewport.add_component(EguiWidget::dock_panel(DockPanelKind::Central));
        let viewport_label = viewport.create_object("Viewport Label");
        viewport_label.add_component(EguiWidget::label("Viewport"));

        let context = egui::Context::default();
        let mut selected = Some(target.clone_handle());
        let mut viewport_rect = None;
        let mut output = context.run_ui(egui::RawInput::default(), |ui| {
            viewport_rect = scene.egui_ui_with_selection(ui, &mut selected);
        });

        output.textures_delta.clear();
        assert!(!output.shapes.is_empty());
        assert!(viewport_rect.is_some());
        assert!(
            selected
                .as_ref()
                .is_some_and(|object| object.is_same_object(&target))
        );
    }
}
