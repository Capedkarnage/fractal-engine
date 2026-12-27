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
    components::{mesh3d::Mesh3D, sprite2d::Sprite2D},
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
    pub fn of<C: Component + ?Sized>() -> Self {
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
    source_path: Option<PathBuf>,
    source_is_local: bool,
}

pub struct Object {
    inner: Rc<RefCell<ObjectInner>>,
}

#[derive(Clone)]
pub(crate) struct ObjectWeak {
    inner: Weak<RefCell<ObjectInner>>,
}

struct ObjectInner {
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
        }));

        Object { inner }
    }

    pub fn clone_handle(&self) -> Object {
        Object {
            inner: Rc::clone(&self.inner),
        }
    }

    pub(crate) fn downgrade(&self) -> ObjectWeak {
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

    pub fn remove_component<C: Component>(&self) -> bool {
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

    pub fn component_status<C: Component>(&self) -> Option<ComponentStatus> {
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

    pub fn get_component<C: Component>(&self) -> Option<Ref<'_, C>> {
        let inner = self.inner.borrow();
        Ref::filter_map(inner, |inner| {
            inner
                .components
                .iter()
                .find_map(|component| component.as_any().downcast_ref::<C>())
        })
        .ok()
    }

    pub fn get_component_mut<C: Component>(&self) -> Option<RefMut<'_, C>> {
        let inner = self.inner.borrow_mut();
        RefMut::filter_map(inner, |inner| {
            inner
                .components
                .iter_mut()
                .find_map(|component| component.as_any_mut().downcast_mut::<C>())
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
    pub(crate) fn upgrade(&self) -> Option<Object> {
        self.inner.upgrade().map(|inner| Object { inner })
    }
}

impl Scene {
    pub fn new() -> Self {
        Self {
            children: Vec::new(),
            source_path: None,
            source_is_local: false,
        }
    }

    pub fn objects(&self) -> impl Iterator<Item = Object> + '_ {
        self.children.iter().cloned()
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
        object.inner.borrow_mut().scene_source_path = self.source_path.clone();
        self.children.push(object.clone_handle());
        object
    }

    pub fn add_root(&mut self, object: Object) -> bool {
        if !object.is_orphan()
            || self
                .children
                .iter()
                .any(|child| Rc::ptr_eq(&child.inner, &object.inner))
        {
            return false;
        }
        self.children.push(object);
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
            parent
                .inner
                .borrow_mut()
                .children
                .push(object.clone_handle());
            object.inner.borrow_mut().parent = Some(Rc::downgrade(&parent.inner));
        } else {
            object.inner.borrow_mut().parent = None;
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
        self.egui_ui_with_selection(ui, &mut selected);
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
        }

        let mut inner = object.inner.borrow_mut();
        inner.parent = None;
        inner.children.clear();
    }

    pub fn save(&self, path: impl AsRef<Path>) -> Result<(), anyhow::Error> {
        let text = ron::ser::to_string_pretty(self, ron::ser::PrettyConfig::new())?;
        std::fs::write(path, text)?;
        Ok(())
    }

    pub fn save_excluding_objects(
        &self,
        path: impl AsRef<Path>,
        excluded_objects: &[String],
    ) -> Result<(), anyhow::Error> {
        std::fs::write(path, self.serialize_excluding_objects(excluded_objects)?)?;
        Ok(())
    }

    pub fn save_excluding_roots(
        &self,
        path: impl AsRef<Path>,
        excluded_roots: &[Object],
    ) -> Result<(), anyhow::Error> {
        std::fs::write(path, self.serialize_excluding_roots(excluded_roots)?)?;
        Ok(())
    }

    pub fn serialize_excluding_roots(
        &self,
        excluded_roots: &[Object],
    ) -> Result<String, anyhow::Error> {
        let excluded_identities = excluded_roots
            .iter()
            .map(Object::identity)
            .collect::<HashSet<_>>();
        let text = ron::ser::to_string_pretty(self, ron::ser::PrettyConfig::new())?;
        let mut data = serialize::SceneData::from_ron(&text)?;
        data.children = self
            .children
            .iter()
            .zip(data.children)
            .filter_map(|(object, data)| {
                (!excluded_identities.contains(&object.identity())).then_some(data)
            })
            .collect();
        Ok(ron::ser::to_string_pretty(
            &data,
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
        let mut restored: Scene = ron::de::from_str(text)?;
        restored.source_path = self.source_path.clone();
        restored.source_is_local = self.source_is_local;
        restored.assign_source_path_to_objects();
        for root in preserved_roots {
            if !restored.add_root(root) {
                anyhow::bail!("Could not restore a preserved editor object");
            }
        }
        restored.prepare_assets(renderer).await?;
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
        let text = std::fs::read_to_string(&path)?;
        let mut loaded: Scene = ron::de::from_str(&text)?;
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
                std::fs::read_to_string(&resolved_path)
                    .with_context(|| format!("loading prefab {}", resolved_path.display()))?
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
            for object_data in data.children {
                let root = append_object_data(&mut instance, object_data);
                assign_source_path_to_tree(&root, &resolved_path);
                imported_roots.push(root);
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
        let mut state = serializer.serialize_struct("ObjectData", 4)?;
        state.serialize_field("name", &inner.name)?;
        let children = if inner.prefab_path.is_some() {
            &[][..]
        } else {
            inner.children.as_slice()
        };
        state.serialize_field("children", children)?;
        state.serialize_field("components", &inner.components)?;
        state.serialize_field("prefab_path", &inner.prefab_path)?;
        state.end()
    }
}

#[derive(Serialize, Deserialize)]
struct LegacySceneInstance {
    scene_path: String,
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
            name,
            children,
            components,
            prefab_path,
        } = object_data;
        let mut object = scene.create_object(name);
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
        } else {
            object.inner.borrow_mut().components.push(component);
        }
    }
    if let Some(prefab_path) = prefab_path {
        object.set_prefab_path(prefab_path);
    }

    for object_data in children {
        append_object_data(object, object_data);
    }
}

fn append_object_data(object: &mut Object, object_data: serialize::ObjectData) -> Object {
    let serialize::ObjectData {
        name,
        children,
        components,
        prefab_path,
    } = object_data;
    let mut child = object.create_object(name);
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
