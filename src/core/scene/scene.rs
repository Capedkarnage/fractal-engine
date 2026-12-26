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
use serde::ser::SerializeStruct;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::core::{
    components::{
        mesh3d::Mesh3D,
        scene_instance::SceneInstance,
        sprite2d::Sprite2D,
        ui::{UiButton, UiImage, UiRectF, UiScrollFrame, UiText, collect_ui_nodes},
    },
    events::Signal,
    input::Input,
    render::{Renderer, Texture},
};

#[path = "serialize.rs"]
pub mod serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ComponentType {
    id: std::any::TypeId,
    name: &'static str,
}

impl ComponentType {
    pub fn of<C: Component>() -> Self {
        Self {
            id: std::any::TypeId::of::<C>(),
            name: std::any::type_name::<C>(),
        }
    }

    pub fn name(self) -> &'static str {
        self.name
    }
}

#[typetag::serde]
pub trait Component: Any {
    fn as_any(&self) -> &dyn Any;
    fn as_any_mut(&mut self) -> &mut dyn Any;

    fn required_components(&self) -> Vec<ComponentType> {
        Vec::new()
    }

    fn incompatible_components(&self) -> Vec<ComponentType> {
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

struct ObjectInner {
    name: String,
    parent: Option<Weak<RefCell<ObjectInner>>>,
    children: Vec<Object>,
    components: Vec<Box<dyn Component>>,
    scene_source_path: Option<PathBuf>,
    started_component_types: HashSet<std::any::TypeId>,
    updating_component_types: HashSet<std::any::TypeId>,
    pending_component_removals: HashSet<std::any::TypeId>,
    touched: Signal<Object>,
    touch_ended: Signal<Object>,
    clicked: Signal<()>,
}

struct ComponentUpdateGuard {
    object: Object,
    index: usize,
    component_type: std::any::TypeId,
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
                .retain(|component| component.as_any().type_id() != component_type);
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
            scene_source_path,
            started_component_types: HashSet::new(),
            updating_component_types: HashSet::new(),
            pending_component_removals: HashSet::new(),
            touched: Signal::default(),
            touch_ended: Signal::default(),
            clicked: Signal::default(),
        }));

        Object { inner }
    }

    pub fn clone_handle(&self) -> Object {
        Object {
            inner: Rc::clone(&self.inner),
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

    /// Signal fired when an enabled UI button on this object is clicked.
    pub fn clicked(&self) -> Signal<()> {
        self.inner.borrow().clicked.clone()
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
        let component_type = component.as_any().type_id();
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
                required.id != component_type
                    && !inner
                        .components
                        .iter()
                        .any(|existing| existing.as_any().type_id() == required.id)
            })
            .collect();

        let incompatible: Vec<_> = component
            .incompatible_components()
            .into_iter()
            .filter(|incompatible| {
                inner
                    .components
                    .iter()
                    .any(|existing| existing.as_any().type_id() == incompatible.id)
            })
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
        let component_type = std::any::TypeId::of::<C>();
        let mut inner = self.inner.borrow_mut();

        if inner.updating_component_types.contains(&component_type) {
            inner.pending_component_removals.insert(component_type);
            return true;
        }

        let Some(index) = inner
            .components
            .iter()
            .position(|component| component.as_any().type_id() == component_type)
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

    pub fn component_status<C: Component>(&self) -> Option<ComponentStatus> {
        self.component_status_by_type(std::any::TypeId::of::<C>())
    }

    fn component_status_by_type(
        &self,
        component_type: std::any::TypeId,
    ) -> Option<ComponentStatus> {
        let inner = self.inner.borrow();
        let component = inner
            .components
            .iter()
            .find(|component| component.as_any().type_id() == component_type)?;

        let missing = component
            .required_components()
            .into_iter()
            .filter(|required| {
                !inner
                    .components
                    .iter()
                    .any(|existing| existing.as_any().type_id() == required.id)
                    && !inner.updating_component_types.contains(&required.id)
            })
            .collect::<Vec<_>>();

        let incompatible = component
            .incompatible_components()
            .into_iter()
            .filter(|incompatible| {
                incompatible.id != component_type
                    && inner
                        .components
                        .iter()
                        .any(|existing| existing.as_any().type_id() == incompatible.id)
            })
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

    fn update_components(&self, delta: Duration, fixed: bool) {
        let component_types: Vec<_> = self
            .inner
            .borrow()
            .components
            .iter()
            .map(|component| component.as_any().type_id())
            .collect();

        for component_type in component_types {
            let (index, component, should_start) = {
                let mut inner = self.inner.borrow_mut();
                let Some(index) = inner
                    .components
                    .iter()
                    .position(|component| component.as_any().type_id() == component_type)
                else {
                    continue;
                };

                let component_type = inner.components[index].as_any().type_id();
                let missing = inner.components[index]
                    .required_components()
                    .into_iter()
                    .any(|required| {
                        !inner
                            .components
                            .iter()
                            .any(|existing| existing.as_any().type_id() == required.id)
                    });
                let incompatible = inner.components[index]
                    .incompatible_components()
                    .into_iter()
                    .any(|incompatible| {
                        incompatible.id != component_type
                            && inner
                                .components
                                .iter()
                                .any(|existing| existing.as_any().type_id() == incompatible.id)
                    });
                if missing || incompatible {
                    continue;
                }

                let component = inner.components.remove(index);
                let component_type = component.as_any().type_id();
                inner.updating_component_types.insert(component_type);
                let should_start = inner.started_component_types.insert(component_type);
                (index, component, should_start)
            };

            let component_type = component.as_any().type_id();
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

    pub fn update(&self, delta: Duration) {
        let objects: Vec<_> = self.objects().collect();
        for object in objects {
            object.update_recursive(delta);
        }
    }

    pub fn update_ui(&self, input: &Input, width: u32, height: u32) {
        let surface = UiRectF {
            x: 0.0,
            y: 0.0,
            width: width as f32,
            height: height as f32,
        };
        let mut nodes = collect_ui_nodes(self, surface);

        if input.scroll_delta().x != 0.0 || input.scroll_delta().y != 0.0 {
            if let Some(cursor) = input.cursor_position() {
                let scroll_target = nodes
                    .iter()
                    .filter(|node| {
                        node.visible
                            && node.clip_rect.contains(cursor)
                            && node.rect.contains(cursor)
                            && node
                                .object
                                .component_status::<UiScrollFrame>()
                                .is_some_and(|status| status.is_active())
                    })
                    .max_by_key(|node| (node.z_index, node.order))
                    .map(|node| (node.object.clone_handle(), node.rect));
                if let Some((scroll_target, scroll_rect)) = scroll_target
                    && let Some(mut scroll) = scroll_target.get_component_mut::<UiScrollFrame>()
                {
                    scroll.apply_wheel(input, scroll_rect);
                }
            }
            nodes = collect_ui_nodes(self, surface);
        }

        let cursor = input.cursor_position();
        let topmost_button = nodes
            .iter()
            .filter(|node| {
                node.visible
                    && cursor.is_some_and(|cursor| {
                        node.clip_rect.contains(cursor) && node.rect.contains(cursor)
                    })
                    && node
                        .object
                        .component_status::<UiButton>()
                        .is_some_and(|status| status.is_active())
                    && node
                        .object
                        .get_component::<UiButton>()
                        .is_some_and(|button| button.is_enabled())
            })
            .max_by_key(|node| (node.z_index, node.order))
            .map(|node| node.object.identity());

        let mut clicked_objects = Vec::new();
        for node in nodes {
            if node
                .object
                .component_status::<UiButton>()
                .is_some_and(|status| status.is_active())
            {
                if let Some(mut button) = node.object.get_component_mut::<UiButton>() {
                    let clicked = button.update_input_with_hit(
                        input,
                        node.rect,
                        topmost_button == Some(node.object.identity()),
                    );
                    if clicked {
                        clicked_objects.push(node.object.clone_handle());
                    }
                }
            }
        }
        for object in clicked_objects {
            object.clicked().emit(&());
        }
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
        data.save_ron(path)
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

    /// Adds a linked scene as a child of an object already in this scene.
    ///
    /// Relative resource paths resolve from the containing scene file.
    pub async fn instantiate_scene(
        &mut self,
        parent: &mut Object,
        scene_path: impl Into<String>,
        renderer: &Renderer,
    ) -> Result<Object, anyhow::Error> {
        let mut objects = Vec::new();
        for root in self.objects() {
            collect_objects(root, &mut objects);
        }
        if !objects.iter().any(|object| object.is_same_object(parent)) {
            anyhow::bail!("scene instance parent does not belong to this scene");
        }

        let scene_path = scene_path.into();
        let name = Path::new(&scene_path)
            .file_stem()
            .and_then(|name| name.to_str())
            .filter(|name| !name.is_empty())
            .unwrap_or("Scene Instance");
        let instance = parent.create_object(name);
        instance.add_component(SceneInstance::new(scene_path));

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
            collect_scene_instances(
                root,
                self.source_path.clone(),
                root_ancestors.clone(),
                self.source_is_local,
                &mut pending,
            );
        }

        while let Some((mut instance, scene_path, source_path, ancestors, is_local)) =
            pending.pop_front()
        {
            let resolved_path = resolve_scene_path(source_path.as_deref(), &scene_path);
            if ancestors.iter().any(|ancestor| ancestor == &resolved_path) {
                anyhow::bail!(
                    "cyclic scene instance reference: {}",
                    resolved_path.display()
                );
            }

            let text = if is_local {
                std::fs::read_to_string(&resolved_path)
                    .with_context(|| format!("loading nested scene {}", resolved_path.display()))?
            } else {
                let resource_path = resolved_path.to_string_lossy();
                renderer
                    .load_text_asset(&resource_path)
                    .await
                    .with_context(|| format!("loading nested scene {}", resolved_path.display()))?
            };
            let data = serialize::SceneData::from_ron(&text)
                .with_context(|| format!("parsing nested scene {}", resolved_path.display()))?;
            let mut nested_ancestors = ancestors;
            nested_ancestors.push(resolved_path.clone());

            let mut imported_roots = Vec::new();
            for object_data in data.children {
                let root = append_object_data(&mut instance, object_data);
                assign_source_path_to_tree(&root, &resolved_path);
                imported_roots.push(root);
            }
            if let Some(mut scene_instance) = instance.get_component_mut::<SceneInstance>() {
                scene_instance.set_loaded(true);
            }

            for root in imported_roots {
                collect_scene_instances(
                    root,
                    Some(resolved_path.clone()),
                    nested_ancestors.clone(),
                    is_local,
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
        let mut font_paths = HashSet::new();
        for object in objects {
            if let Some(font_path) = object
                .get_component::<UiText>()
                .and_then(|text| text.font_path().map(str::to_owned))
            {
                font_paths.insert(font_path);
            }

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

            let image_paths = object
                .get_component::<Sprite2D>()
                .and_then(|sprite| sprite.image_path().map(|path| (path.to_owned(), true)))
                .into_iter()
                .chain(
                    object
                        .get_component::<UiImage>()
                        .map(|image| (image.image_path().to_owned(), false)),
                );
            for (image_path, is_sprite) in image_paths {
                let texture = if let Some(texture) = textures.get(&image_path) {
                    Rc::clone(texture)
                } else {
                    let texture = renderer.load_texture_asset(&image_path).await?;
                    textures.insert(image_path, Rc::clone(&texture));
                    texture
                };
                if is_sprite {
                    if let Some(mut sprite) = object.get_component_mut::<Sprite2D>() {
                        sprite.set_texture(texture);
                    }
                } else if let Some(mut image) = object.get_component_mut::<UiImage>() {
                    image.set_texture(texture);
                }
            }
        }

        for font_path in font_paths {
            renderer.load_font_asset(&font_path).await?;
        }

        Ok(())
    }
}

type PendingSceneInstance = (Object, String, Option<PathBuf>, Vec<PathBuf>, bool);

fn collect_scene_instances(
    object: Object,
    source_path: Option<PathBuf>,
    ancestors: Vec<PathBuf>,
    is_local: bool,
    pending: &mut VecDeque<PendingSceneInstance>,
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
    if let Some(instance) = object.get_component::<SceneInstance>() {
        if !instance.is_loaded() {
            pending.push_back((
                object.clone_handle(),
                instance.scene_path().to_owned(),
                source_path.clone(),
                ancestors.clone(),
                is_local,
            ));
        }
    }

    for child in object.children() {
        collect_scene_instances(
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
    let resolved = if scene_path.is_absolute() {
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
        let mut state = serializer.serialize_struct("ObjectData", 3)?;
        state.serialize_field("name", &inner.name)?;
        let children = if inner
            .components
            .iter()
            .any(|component| component.as_any().is::<SceneInstance>())
        {
            &[][..]
        } else {
            inner.children.as_slice()
        };
        state.serialize_field("children", children)?;
        state.serialize_field("components", &inner.components)?;
        state.end()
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
        let mut object = scene.create_object(object_data.name);
        object_from_data(&mut object, object_data.children, object_data.components);
    }
    scene
}

fn object_from_data(
    object: &mut Object,
    children: Vec<serialize::ObjectData>,
    components: Vec<Box<dyn Component>>,
) {
    for component in components {
        object.inner.borrow_mut().components.push(component);
    }

    for object_data in children {
        append_object_data(object, object_data);
    }
}

fn append_object_data(object: &mut Object, object_data: serialize::ObjectData) -> Object {
    let mut child = object.create_object(object_data.name);
    object_from_data(&mut child, object_data.children, object_data.components);
    child
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::{
        components::{
            material::Material,
            mesh3d::Mesh3D,
            sprite2d::Sprite2D,
            ui::{
                UiButton, UiDimension, UiFrame, UiGridLayout, UiImage, UiLayout, UiListDirection,
                UiListLayout, UiPadding, UiScrollFrame, UiSize, UiText,
            },
        },
        physics::{Collider3D, RigidBody3D, StaticBody3D},
        transform::{Transform2D, Transform3D},
    };
    use serde::{Deserialize, Serialize};
    use winit::{
        dpi::PhysicalPosition,
        event::{ElementState, MouseButton, MouseScrollDelta, TouchPhase, WindowEvent},
    };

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
    fn linked_scene_instances_save_the_reference_without_generated_children() {
        let mut scene = Scene::new();
        let mut root = scene.create_object("World");
        let mut instance = root.create_object("Room");
        instance.add_component(SceneInstance::new("rooms/room.fscn"));
        instance.create_object("Imported Root");

        let text = ron::ser::to_string(&scene).unwrap();
        let restored: Scene = ron::de::from_str(&text).unwrap();
        let restored_instance = restored.find_object("Room").unwrap();

        assert_eq!(
            restored_instance
                .get_component::<SceneInstance>()
                .unwrap()
                .scene_path(),
            "rooms/room.fscn"
        );
        assert!(restored.find_object("Imported Root").is_none());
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
        nested_instance.add_component(SceneInstance::new("../props/tree.fscn"));
        let mut pending = VecDeque::new();
        collect_scene_instances(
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
    fn ui_button_clicks_only_the_topmost_button_under_the_pointer() {
        let mut scene = Scene::new();
        let lower = scene.create_object("Lower Button");
        lower.add_component(UiLayout::new(
            UiSize::default(),
            UiSize::from_offset(60.0, 40.0),
        ));
        lower.add_component(UiButton::new());
        let upper = scene.create_object("Upper Button");
        upper.add_component(UiLayout::new(
            UiSize::default(),
            UiSize::from_offset(60.0, 40.0),
        ));
        upper.add_component(UiButton::new());

        let lower_clicks = Rc::new(std::cell::Cell::new(0));
        let upper_clicks = Rc::new(std::cell::Cell::new(0));
        let lower_counter = Rc::clone(&lower_clicks);
        let _lower_connection = lower
            .clicked()
            .connect(move |_| lower_counter.set(lower_counter.get() + 1));
        let upper_counter = Rc::clone(&upper_clicks);
        let _upper_connection = upper
            .clicked()
            .connect(move |_| upper_counter.set(upper_counter.get() + 1));

        let mut input = Input::default();
        let device_id = winit::event::DeviceId::dummy();
        input.process_window_event(&WindowEvent::CursorMoved {
            device_id,
            position: PhysicalPosition::new(20.0, 20.0),
        });
        input.process_window_event(&WindowEvent::MouseInput {
            device_id,
            state: ElementState::Pressed,
            button: MouseButton::Left,
        });
        scene.update_ui(&input, 100, 100);
        input.clear_frame_state();
        input.process_window_event(&WindowEvent::MouseInput {
            device_id,
            state: ElementState::Released,
            button: MouseButton::Left,
        });
        scene.update_ui(&input, 100, 100);

        assert_eq!(lower_clicks.get(), 0);
        assert_eq!(upper_clicks.get(), 1);
    }

    #[test]
    fn losing_focus_cancels_a_pressed_ui_button_without_clicking() {
        let mut scene = Scene::new();
        let button = scene.create_object("Button");
        button.add_component(UiLayout::new(
            UiSize::default(),
            UiSize::from_offset(60.0, 40.0),
        ));
        button.add_component(UiButton::new());
        let clicks = Rc::new(std::cell::Cell::new(0));
        let clicks_in_handler = Rc::clone(&clicks);
        let _connection = button
            .clicked()
            .connect(move |_| clicks_in_handler.set(clicks_in_handler.get() + 1));

        let mut input = Input::default();
        let device_id = winit::event::DeviceId::dummy();
        input.process_window_event(&WindowEvent::CursorMoved {
            device_id,
            position: PhysicalPosition::new(20.0, 20.0),
        });
        input.process_window_event(&WindowEvent::MouseInput {
            device_id,
            state: ElementState::Pressed,
            button: MouseButton::Left,
        });
        scene.update_ui(&input, 100, 100);

        input.process_window_event(&WindowEvent::Focused(false));
        scene.update_ui(&input, 100, 100);
        assert_eq!(clicks.get(), 0);
    }

    #[test]
    fn scroll_frame_responds_to_wheel_input_and_clamps_to_canvas() {
        let mut scene = Scene::new();
        let viewport = scene.create_object("Scroll Viewport");
        viewport.add_component(UiLayout::new(
            UiSize::default(),
            UiSize::from_offset(60.0, 40.0),
        ));
        let mut scroll = UiScrollFrame::new(UiSize::from_offset(60.0, 120.0));
        scroll.set_scroll_speed(32.0);
        viewport.add_component(scroll);

        let mut input = Input::default();
        let device_id = winit::event::DeviceId::dummy();
        input.process_window_event(&WindowEvent::CursorMoved {
            device_id,
            position: PhysicalPosition::new(20.0, 20.0),
        });
        input.process_window_event(&WindowEvent::MouseWheel {
            device_id,
            delta: MouseScrollDelta::LineDelta(0.0, -2.0),
            phase: TouchPhase::Moved,
        });
        scene.update_ui(&input, 100, 100);
        assert_eq!(
            viewport
                .get_component::<UiScrollFrame>()
                .unwrap()
                .scroll_offset()
                .y,
            64.0
        );

        input.clear_frame_state();
        input.process_window_event(&WindowEvent::MouseWheel {
            device_id,
            delta: MouseScrollDelta::LineDelta(0.0, -2.0),
            phase: TouchPhase::Moved,
        });
        scene.update_ui(&input, 100, 100);
        assert_eq!(
            viewport
                .get_component::<UiScrollFrame>()
                .unwrap()
                .scroll_offset()
                .y,
            80.0
        );
    }

    #[test]
    fn added_ui_layout_components_round_trip_and_reset_scroll_state() {
        let mut scene = Scene::new();
        let object = scene.create_object("UI Layouts");
        object.add_component(UiPadding::new(1.0, 2.0, 3.0, 4.0));
        object.add_component(UiListLayout::new(UiListDirection::Horizontal));
        object.add_component(UiGridLayout::new(UiSize::from_offset(32.0, 24.0)));
        let mut scroll = UiScrollFrame::new(UiSize::from_offset(320.0, 240.0));
        scroll.set_scroll_offset(cgmath::Vector2::new(12.0, 18.0));
        object.add_component(scroll);

        let serialized = ron::to_string(&scene).unwrap();
        let restored: Scene = ron::from_str(&serialized).unwrap();
        let restored_object = restored.find_object("UI Layouts").unwrap();

        assert!(restored_object.get_component::<UiPadding>().is_some());
        assert!(restored_object.get_component::<UiListLayout>().is_some());
        assert!(restored_object.get_component::<UiGridLayout>().is_some());
        assert_eq!(
            restored_object
                .get_component::<UiScrollFrame>()
                .unwrap()
                .scroll_offset(),
            cgmath::Vector2::new(0.0, 0.0)
        );
    }

    #[test]
    fn component_trait_objects_round_trip_through_ron() {
        use crate::core::scene::serialize::ObjectData;

        let data = ObjectData {
            name: "test".to_string(),
            children: Vec::new(),
            components: vec![Box::new(Marker(42))],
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
        let text = std::fs::read_to_string("res/demo.fscn").expect("read demo scene");
        let scene: Scene = ron::de::from_str(&text).expect("deserialize demo scene");

        assert_eq!(scene.objects().count(), 1);
        let viewport = scene.find_object("Main Viewport").expect("viewport");
        assert!(
            viewport
                .component_status::<crate::core::components::viewport::Viewport>()
                .is_some_and(|status| status.is_active())
        );
        assert!(
            viewport
                .component_status::<crate::core::components::ui::UiViewport>()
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
    fn two_dimensional_components_round_trip_and_activate_with_requirements() {
        let mut scene = Scene::new();
        let panel = scene.create_object("Panel");
        panel.add_component(UiFrame::new([0.1, 0.2, 0.3, 0.8]));
        assert!(!panel.component_status::<UiFrame>().unwrap().is_active());
        panel.add_component(UiLayout::new(
            UiSize::new(UiDimension::new(0.5, 12.0), UiDimension::new(0.25, 8.0)),
            UiSize::from_offset(200.0, 80.0),
        ));
        panel.add_component(UiImage::new("panel.png"));
        let mut text = UiText::new("Hello");
        text.set_text_size(20.0);
        text.set_font_path("fonts/Example.ttf");
        panel.add_component(text);

        let sprite = scene.create_object("Sprite");
        sprite.add_component(Transform2D::new());
        sprite.add_component(Sprite2D::new(cgmath::Vector2::new(32.0, 24.0)));

        let serialized = ron::ser::to_string(&scene).expect("serialize 2D scene");
        let restored: Scene = ron::de::from_str(&serialized).expect("deserialize 2D scene");
        let restored_panel = restored.find_object("Panel").expect("panel");
        assert!(
            restored_panel
                .component_status::<UiFrame>()
                .is_some_and(|status| status.is_active())
        );
        assert_eq!(
            restored_panel
                .get_component::<UiLayout>()
                .unwrap()
                .size()
                .x()
                .offset(),
            200.0
        );
        assert_eq!(
            restored_panel
                .get_component::<UiText>()
                .unwrap()
                .font_path(),
            Some("fonts/Example.ttf")
        );
        assert_eq!(
            restored_panel
                .get_component::<UiImage>()
                .unwrap()
                .image_path(),
            "panel.png"
        );
        assert_eq!(
            restored_panel.get_component::<UiText>().unwrap().text(),
            "Hello"
        );
        assert!(
            restored
                .find_object("Sprite")
                .unwrap()
                .component_status::<Sprite2D>()
                .is_some_and(|status| status.is_active())
        );
    }
}
