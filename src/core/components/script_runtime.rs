use std::{
    any::Any,
    ffi::{CString, c_char, c_void},
    time::Duration,
};

use crate::core::scene::{
    ComponentField, ComponentFieldKind, ComponentType, Object, ObjectReference,
};

#[cfg(not(target_arch = "wasm32"))]
use libloading::Library;
#[cfg(not(target_arch = "wasm32"))]
use serde::{Deserialize, Deserializer, Serialize, Serializer};
#[cfg(not(target_arch = "wasm32"))]
use std::{
    cell::RefCell,
    ffi::CStr,
    rc::Rc,
    str,
    sync::{Arc, atomic::Ordering},
};

#[cfg(not(target_arch = "wasm32"))]
use crate::core::events::ConnectionGroup;

pub const SCRIPT_RUNTIME_ABI_VERSION: u32 = 4;

#[doc(hidden)]
// A per-library inlined copy would not identify the shared engine instance.
#[inline(never)]
pub extern "C" fn engine_identity() -> usize {
    engine_identity as *const () as usize
}

#[doc(hidden)]
pub fn run_script_lifecycle(name: &str, callback: impl FnOnce()) {
    if let Err(payload) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(callback)) {
        let message = payload
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| payload.downcast_ref::<&str>().copied())
            .unwrap_or("non-string panic");
        log::error!("Script {name} panicked: {message}");
    }
}

#[doc(hidden)]
pub trait ScriptAnyMut {
    fn script_as_any_mut(&mut self) -> &mut dyn Any;
}

impl<T: Any> ScriptAnyMut for T {
    fn script_as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

pub trait ScriptComponent: Any + ScriptAnyMut {
    fn as_any(&self) -> &dyn Any;

    fn required_components(&self) -> Vec<ComponentType> {
        Vec::new()
    }

    fn incompatible_components(&self) -> Vec<ComponentType> {
        Vec::new()
    }

    fn editor_fields(&mut self) -> Vec<ComponentField<'_>> {
        Vec::new()
    }

    fn start(&mut self, _object: &Object) {}

    fn update(&mut self, _object: &Object, _delta: Duration) {}

    fn fixed_update(&mut self, _object: &Object, _delta: Duration) {}
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ScriptComponentHandle {
    instance: *mut c_void,
}

impl ScriptComponentHandle {
    pub const fn empty() -> Self {
        Self {
            instance: std::ptr::null_mut(),
        }
    }

    pub fn from_component(component: Box<dyn ScriptComponent>) -> Self {
        let allocation = Box::new(ScriptComponentAllocation { component });
        Self {
            instance: Box::into_raw(allocation).cast(),
        }
    }

    #[doc(hidden)]
    pub unsafe fn component_mut<'a>(self) -> Option<&'a mut dyn ScriptComponent> {
        let allocation = unsafe { self.instance.cast::<ScriptComponentAllocation>().as_mut()? };
        Some(allocation.component.as_mut())
    }

    unsafe fn component_ref<'a>(self) -> Option<&'a dyn ScriptComponent> {
        let allocation = unsafe { self.instance.cast::<ScriptComponentAllocation>().as_ref()? };
        Some(allocation.component.as_ref())
    }
}

struct ScriptComponentAllocation {
    component: Box<dyn ScriptComponent>,
}

#[doc(hidden)]
pub unsafe extern "C" fn destroy_script_component(handle: ScriptComponentHandle) {
    if !handle.instance.is_null() {
        drop(unsafe { Box::from_raw(handle.instance.cast::<ScriptComponentAllocation>()) });
    }
}

#[macro_export]
macro_rules! register_script_component {
    ($component:ty) => {
        pub fn script_type_name() -> &'static str {
            std::any::type_name::<$component>()
        }

        pub fn create_runtime_component()
        -> $crate::core::components::script_runtime::ScriptComponentHandle {
            $crate::core::components::script_runtime::ScriptComponentHandle::from_component(
                Box::new(<$component>::default()),
            )
        }

        pub fn serialize_runtime_component(
            handle: $crate::core::components::script_runtime::ScriptComponentHandle,
        ) -> Result<Vec<u8>, String> {
            let component = unsafe { handle.component_mut() }
                .ok_or_else(|| "Script component instance is empty.".to_owned())?;
            let component = component
                .as_any()
                .downcast_ref::<$component>()
                .ok_or_else(|| "Script component instance has the wrong type.".to_owned())?;
            ron::ser::to_string(component)
                .map(String::into_bytes)
                .map_err(|error| error.to_string())
        }

        pub fn deserialize_runtime_component(
            state: &[u8],
        ) -> Result<$crate::core::components::script_runtime::ScriptComponentHandle, String> {
            let component: $component =
                ron::de::from_bytes(state).map_err(|error| error.to_string())?;
            Ok(
                $crate::core::components::script_runtime::ScriptComponentHandle::from_component(
                    Box::new(component),
                ),
            )
        }
    };
}

pub use crate::register_script_component;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ScriptDescriptor {
    pub name: *const u8,
    pub name_len: usize,
    pub id: *const u8,
    pub id_len: usize,
    pub rust_type_name: *const u8,
    pub rust_type_name_len: usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ScriptComponentResult {
    pub component: ScriptComponentHandle,
    pub error: *mut c_char,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ScriptBufferResult {
    pub data: *mut u8,
    pub length: usize,
    pub capacity: usize,
    pub error: *mut c_char,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ScriptEditorField {
    pub name: *const u8,
    pub name_len: usize,
    pub kind: u32,
    pub value: *mut c_void,
    pub value2: *mut c_void,
    pub value3: *mut c_void,
    pub value_count: usize,
    pub range_min: f64,
    pub range_max: f64,
    pub has_range: bool,
}

pub type ScriptEditorFieldCallback = unsafe extern "C" fn(*mut c_void, ScriptEditorField) -> bool;
pub type ScriptComponentTypeCallback = unsafe extern "C" fn(*mut c_void, *const u8, usize);

#[doc(hidden)]
pub fn visit_script_fields(
    component: &mut dyn ScriptComponent,
    context: *mut c_void,
    callback: ScriptEditorFieldCallback,
) -> usize {
    for field in component.editor_fields() {
        let mut descriptor = ScriptEditorField {
            name: field.name.as_ptr(),
            name_len: field.name.len(),
            kind: 0,
            value: std::ptr::null_mut(),
            value2: std::ptr::null_mut(),
            value3: std::ptr::null_mut(),
            value_count: 0,
            range_min: 0.0,
            range_max: 0.0,
            has_range: false,
        };
        match field.kind {
            ComponentFieldKind::Bool(value) => {
                descriptor.kind = 0;
                descriptor.value = (value as *mut bool).cast();
            }
            ComponentFieldKind::Float { value, range } => {
                descriptor.kind = 1;
                descriptor.value = (value as *mut f32).cast();
                if let Some((min, max)) = range {
                    descriptor.has_range = true;
                    descriptor.range_min = f64::from(min);
                    descriptor.range_max = f64::from(max);
                }
            }
            ComponentFieldKind::Integer32(value) => {
                descriptor.kind = 2;
                descriptor.value = (value as *mut i32).cast();
            }
            ComponentFieldKind::Integer64(value) => {
                descriptor.kind = 3;
                descriptor.value = (value as *mut i64).cast();
            }
            ComponentFieldKind::Vector2(value) => {
                descriptor.kind = 4;
                descriptor.value = (&mut value.x as *mut f32).cast();
                descriptor.value2 = (&mut value.y as *mut f32).cast();
            }
            ComponentFieldKind::Vector3(value) => {
                descriptor.kind = 5;
                descriptor.value = (&mut value.x as *mut f32).cast();
                descriptor.value2 = (&mut value.y as *mut f32).cast();
                descriptor.value3 = (&mut value.z as *mut f32).cast();
            }
            ComponentFieldKind::IntegerVector2(value) => {
                descriptor.kind = 6;
                descriptor.value = (&mut value.x as *mut i64).cast();
                descriptor.value2 = (&mut value.y as *mut i64).cast();
            }
            ComponentFieldKind::IntegerVector3(value) => {
                descriptor.kind = 7;
                descriptor.value = (&mut value.x as *mut i64).cast();
                descriptor.value2 = (&mut value.y as *mut i64).cast();
                descriptor.value3 = (&mut value.z as *mut i64).cast();
            }
            ComponentFieldKind::FloatArray { values, range } => {
                descriptor.kind = 8;
                descriptor.value = values.as_mut_ptr().cast();
                descriptor.value_count = values.len();
                if let Some((min, max)) = range {
                    descriptor.has_range = true;
                    descriptor.range_min = f64::from(min);
                    descriptor.range_max = f64::from(max);
                }
            }
            ComponentFieldKind::Object {
                value,
                viewport_widget_only,
            } => {
                descriptor.kind = 9;
                descriptor.value = (value as *mut Option<ObjectReference>).cast();
                descriptor.value_count = usize::from(viewport_widget_only);
            }
            kind @ (ComponentFieldKind::Text(_)
            | ComponentFieldKind::OptionalText(_)
            | ComponentFieldKind::Choice { .. }
            | ComponentFieldKind::Custom(_)
            | ComponentFieldKind::CustomWithChange(_)) => {
                let mut field = Some(ComponentField {
                    name: field.name,
                    kind,
                });
                descriptor.kind = 10;
                descriptor.value = (&mut field as *mut Option<ComponentField<'_>>).cast();
                unsafe { callback(context, descriptor) };
                continue;
            }
        }
        if unsafe { callback(context, descriptor) } {
            continue;
        }
    }
    0
}

#[doc(hidden)]
pub fn visit_script_component_types(
    component_types: Vec<ComponentType>,
    context: *mut c_void,
    callback: ScriptComponentTypeCallback,
) {
    for component_type in component_types {
        let name = component_type.name();
        unsafe { callback(context, name.as_ptr(), name.len()) };
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ScriptRuntimeApi {
    pub abi_version: u32,
    pub engine_identity: extern "C" fn() -> usize,
    pub component_count: usize,
    pub descriptor: unsafe extern "C" fn(usize) -> ScriptDescriptor,
    pub create_component: unsafe extern "C" fn(usize) -> ScriptComponentResult,
    pub destroy_component: unsafe extern "C" fn(usize, ScriptComponentHandle),
    pub serialize_component:
        unsafe extern "C" fn(usize, ScriptComponentHandle) -> ScriptBufferResult,
    pub deserialize_component:
        unsafe extern "C" fn(usize, *const u8, usize) -> ScriptComponentResult,
    pub start: unsafe extern "C" fn(usize, ScriptComponentHandle, *const Object),
    pub update: unsafe extern "C" fn(usize, ScriptComponentHandle, *const Object, f64),
    pub fixed_update: unsafe extern "C" fn(usize, ScriptComponentHandle, *const Object, f64),
    pub draw_fields: unsafe extern "C" fn(
        usize,
        ScriptComponentHandle,
        *mut c_void,
        ScriptEditorFieldCallback,
    ) -> usize,
    pub required_components: unsafe extern "C" fn(
        usize,
        ScriptComponentHandle,
        *mut c_void,
        ScriptComponentTypeCallback,
    ),
    pub incompatible_components: unsafe extern "C" fn(
        usize,
        ScriptComponentHandle,
        *mut c_void,
        ScriptComponentTypeCallback,
    ),
    pub free_error: unsafe extern "C" fn(*mut c_char),
    pub free_buffer: unsafe extern "C" fn(*mut u8, usize, usize),
}

#[doc(hidden)]
pub fn script_component_result(
    result: Result<ScriptComponentHandle, String>,
) -> ScriptComponentResult {
    match result {
        Ok(component) => ScriptComponentResult {
            component,
            error: std::ptr::null_mut(),
        },
        Err(error) => ScriptComponentResult {
            component: ScriptComponentHandle::empty(),
            error: error_string(error),
        },
    }
}

#[doc(hidden)]
pub fn script_buffer_result(result: Result<Vec<u8>, String>) -> ScriptBufferResult {
    match result {
        Ok(mut bytes) => {
            let buffer = ScriptBufferResult {
                data: bytes.as_mut_ptr(),
                length: bytes.len(),
                capacity: bytes.capacity(),
                error: std::ptr::null_mut(),
            };
            std::mem::forget(bytes);
            buffer
        }
        Err(error) => ScriptBufferResult {
            data: std::ptr::null_mut(),
            length: 0,
            capacity: 0,
            error: error_string(error),
        },
    }
}

fn error_string(message: impl AsRef<str>) -> *mut c_char {
    CString::new(message.as_ref().replace('\0', "\\0"))
        .expect("nul bytes are escaped")
        .into_raw()
}

#[doc(hidden)]
pub unsafe extern "C" fn free_runtime_error(error: *mut c_char) {
    if !error.is_null() {
        drop(unsafe { CString::from_raw(error) });
    }
}

#[doc(hidden)]
pub unsafe extern "C" fn free_runtime_buffer(data: *mut u8, length: usize, capacity: usize) {
    if !data.is_null() {
        drop(unsafe { Vec::from_raw_parts(data, length, capacity) });
    }
}

#[cfg(not(target_arch = "wasm32"))]
struct RuntimeScript {
    name: String,
    id: &'static str,
    rust_type_name: &'static str,
}

#[cfg(not(target_arch = "wasm32"))]
struct LoadedScripts {
    api: ScriptRuntimeApi,
    scripts: Vec<RuntimeScript>,
    _library: LoadedLibrary,
    generation: u64,
}

#[cfg(not(target_arch = "wasm32"))]
struct LoadedLibrary {
    library: Option<Library>,
    path: std::path::PathBuf,
    remove_on_drop: bool,
}

#[cfg(not(target_arch = "wasm32"))]
impl Drop for LoadedLibrary {
    fn drop(&mut self) {
        drop(self.library.take());
        if self.remove_on_drop
            && let Err(error) = std::fs::remove_file(&self.path)
        {
            if error.kind() != std::io::ErrorKind::NotFound {
                log::warn!(
                    "Could not remove staged script library '{}': {error}",
                    self.path.display()
                );
            }
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
thread_local! {
    static ACTIVE_SCRIPTS: RefCell<Option<Arc<LoadedScripts>>> = const { RefCell::new(None) };
    static SCRIPT_CONNECTIONS: RefCell<Option<Rc<RefCell<ConnectionGroup>>>> = const { RefCell::new(None) };
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn current_script_connections() -> Option<Rc<RefCell<ConnectionGroup>>> {
    SCRIPT_CONNECTIONS.with(|current| current.borrow().clone())
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn with_script_connections<T>(
    connections: &Rc<RefCell<ConnectionGroup>>,
    callback: impl FnOnce() -> T,
) -> T {
    struct RestoreConnections(Option<Rc<RefCell<ConnectionGroup>>>);

    impl Drop for RestoreConnections {
        fn drop(&mut self) {
            SCRIPT_CONNECTIONS.with(|current| *current.borrow_mut() = self.0.take());
        }
    }

    let previous = SCRIPT_CONNECTIONS.with(|current| current.replace(Some(Rc::clone(connections))));
    let _restore = RestoreConnections(previous);
    callback()
}

#[cfg(not(target_arch = "wasm32"))]
static NEXT_LIBRARY_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

#[cfg(not(target_arch = "wasm32"))]
pub(crate) struct RuntimeScriptComponent {
    handle: ScriptComponentHandle,
    registry: Arc<LoadedScripts>,
    script_index: usize,
    script_id: &'static str,
    display_name: String,
    last_reload_error: Option<(u64, String)>,
    connections: Rc<RefCell<ConnectionGroup>>,
    started: bool,
}

#[cfg(not(target_arch = "wasm32"))]
impl Drop for RuntimeScriptComponent {
    fn drop(&mut self) {
        self.connections.borrow_mut().disconnect_all();
        unsafe { (self.registry.api.destroy_component)(self.script_index, self.handle) };
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[typetag::serde(name = "runtime_script_component")]
impl crate::core::scene::Component for RuntimeScriptComponent {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn component_type(&self) -> ComponentType {
        ComponentType::script(self.script_id)
    }

    fn required_components(&self) -> Vec<ComponentType> {
        self.component_type_list(true)
    }

    fn incompatible_components(&self) -> Vec<ComponentType> {
        self.component_type_list(false)
    }

    fn start(&mut self, object: &crate::core::scene::Object) {
        self.refresh_to_latest(object);
        self.invoke_start(object);
    }

    fn update(&mut self, object: &crate::core::scene::Object, delta: Duration) {
        self.refresh_to_latest(object);
        with_script_connections(&self.connections, || unsafe {
            (self.registry.api.update)(self.script_index, self.handle, object, delta.as_secs_f64())
        });
    }

    fn fixed_update(&mut self, object: &crate::core::scene::Object, delta: Duration) {
        self.refresh_to_latest(object);
        with_script_connections(&self.connections, || unsafe {
            (self.registry.api.fixed_update)(
                self.script_index,
                self.handle,
                object,
                delta.as_secs_f64(),
            )
        });
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl RuntimeScriptComponent {
    pub(crate) fn script_ref(&self) -> Option<&dyn Any> {
        unsafe { self.handle.component_ref() }.map(ScriptComponent::as_any)
    }

    pub(crate) fn script_mut(&mut self) -> Option<&mut dyn Any> {
        unsafe { self.handle.component_mut() }.map(ScriptAnyMut::script_as_any_mut)
    }

    fn invoke_start(&mut self, object: &Object) {
        self.started = true;
        with_script_connections(&self.connections, || unsafe {
            (self.registry.api.start)(self.script_index, self.handle, object)
        });
    }

    fn component_type_list(&self, required: bool) -> Vec<ComponentType> {
        let mut type_names = TypeNameList {
            names: Vec::new(),
            error: None,
        };
        let callback = collect_component_type_name as ScriptComponentTypeCallback;
        unsafe {
            let visit = if required {
                self.registry.api.required_components
            } else {
                self.registry.api.incompatible_components
            };
            visit(
                self.script_index,
                self.handle,
                (&mut type_names as *mut TypeNameList).cast(),
                callback,
            );
        }
        if let Some(error) = type_names.error {
            log::error!("Could not read script component requirements: {error}");
        }
        type_names
            .names
            .into_iter()
            .map(|name| {
                self.registry
                    .scripts
                    .iter()
                    .find(|script| script.rust_type_name == name || script.id == name)
                    .map_or_else(
                        || ComponentType::named(Box::leak(name.into_boxed_str())),
                        |script| ComponentType::script(script.id),
                    )
            })
            .collect()
    }

    fn refresh_to_latest(&mut self, object: &Object) {
        let Some(latest) = active_scripts() else {
            return;
        };
        if Arc::ptr_eq(&self.registry, &latest) {
            return;
        }
        let Some(script_index) = latest
            .scripts
            .iter()
            .enumerate()
            .find(|(_, script)| script.id == self.script_id)
            .map(|(index, _)| index)
        else {
            return;
        };
        let script_name = latest.scripts[script_index].name.clone();

        let state = match self.serialize_state() {
            Ok(state) => state,
            Err(error) => {
                self.log_reload_error(latest.generation, error);
                return;
            }
        };
        match latest.deserialize_component(script_index, state.as_bytes()) {
            Ok(handle) => {
                self.connections.borrow_mut().disconnect_all();
                self.connections = Rc::new(RefCell::new(ConnectionGroup::new()));
                unsafe { (self.registry.api.destroy_component)(self.script_index, self.handle) };
                self.handle = handle;
                self.registry = latest;
                self.script_index = script_index;
                self.display_name = script_name;
                self.last_reload_error = None;
                if self.started {
                    self.invoke_start(object);
                }
            }
            Err(error) => self.log_reload_error(latest.generation, error),
        }
    }

    fn log_reload_error(&mut self, generation: u64, error: String) {
        if self
            .last_reload_error
            .as_ref()
            .is_some_and(|(logged_generation, _)| *logged_generation == generation)
        {
            return;
        }
        log::error!(
            "Could not reload script component '{}'; keeping its previous version: {}",
            self.script_id,
            error
        );
        self.last_reload_error = Some((generation, error));
    }

    fn serialize_state(&self) -> Result<String, String> {
        self.registry
            .serialize_component(self.script_index, self.handle)
            .and_then(|state| {
                String::from_utf8(state)
                    .map_err(|error| format!("Script state is not valid UTF-8: {error}"))
            })
    }

    pub(crate) fn display_name(&self) -> &str {
        &self.display_name
    }

    pub(crate) fn draw_fields(
        &mut self,
        ui: &mut egui::Ui,
        owner: &ObjectReference,
        options: &[crate::core::components::ui::component_properties::ObjectPickerOption],
    ) -> usize {
        let mut field_context = ScriptFieldUiContext {
            ui: ui as *mut egui::Ui,
            owner,
            options,
            unsupported: 0,
        };
        let unsupported = unsafe {
            (self.registry.api.draw_fields)(
                self.script_index,
                self.handle,
                (&mut field_context as *mut ScriptFieldUiContext).cast(),
                draw_script_field,
            )
        };
        unsupported.max(field_context.unsupported)
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Serialize for RuntimeScriptComponent {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        #[derive(Serialize)]
        struct SavedComponent<'a> {
            script_id: &'a str,
            state: String,
        }

        let state = self.serialize_state().map_err(serde::ser::Error::custom)?;
        SavedComponent {
            script_id: self.script_id,
            state,
        }
        .serialize(serializer)
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl<'de> Deserialize<'de> for RuntimeScriptComponent {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        #[derive(Deserialize)]
        struct SavedComponent {
            script_id: String,
            state: String,
        }

        let saved = SavedComponent::deserialize(deserializer)?;
        restore_component(&saved.script_id, &saved.state).map_err(serde::de::Error::custom)
    }
}

#[cfg(not(target_arch = "wasm32"))]
struct TypeNameList {
    names: Vec<String>,
    error: Option<String>,
}

#[cfg(not(target_arch = "wasm32"))]
unsafe extern "C" fn collect_component_type_name(
    context: *mut c_void,
    name: *const u8,
    length: usize,
) {
    let Some(context) = (unsafe { context.cast::<TypeNameList>().as_mut() }) else {
        return;
    };
    match copy_descriptor_text(name, length, "component type name") {
        Ok(name) => context.names.push(name),
        Err(error) => context.error = Some(error),
    }
}

#[cfg(not(target_arch = "wasm32"))]
struct ScriptFieldUiContext<'a> {
    ui: *mut egui::Ui,
    owner: &'a ObjectReference,
    options: &'a [crate::core::components::ui::component_properties::ObjectPickerOption],
    unsupported: usize,
}

#[cfg(not(target_arch = "wasm32"))]
unsafe extern "C" fn draw_script_field(context: *mut c_void, field: ScriptEditorField) -> bool {
    let Some(context) = (unsafe { context.cast::<ScriptFieldUiContext>().as_mut() }) else {
        return false;
    };
    let Some(ui) = (unsafe { context.ui.as_mut() }) else {
        return false;
    };
    let name = match copy_descriptor_text(field.name, field.name_len, "inspector field name") {
        Ok(name) => name,
        Err(error) => {
            log::error!("{error}");
            context.unsupported += 1;
            return false;
        }
    };
    let changed = match field.kind {
        0 => {
            let Some(value) = (unsafe { field.value.cast::<bool>().as_mut() }) else {
                return false;
            };
            ui.checkbox(value, name).changed()
        }
        1 => {
            let Some(value) = (unsafe { field.value.cast::<f32>().as_mut() }) else {
                return false;
            };
            ui.horizontal(|ui| {
                ui.label(name);
                let drag = egui::DragValue::new(value);
                if field.has_range {
                    ui.add(drag.range(field.range_min as f32..=field.range_max as f32))
                        .changed()
                } else {
                    ui.add(drag).changed()
                }
            })
            .inner
        }
        2 => {
            let Some(value) = (unsafe { field.value.cast::<i32>().as_mut() }) else {
                return false;
            };
            ui.horizontal(|ui| {
                ui.label(name);
                ui.add(egui::DragValue::new(value)).changed()
            })
            .inner
        }
        3 => {
            let Some(value) = (unsafe { field.value.cast::<i64>().as_mut() }) else {
                return false;
            };
            ui.horizontal(|ui| {
                ui.label(name);
                ui.add(egui::DragValue::new(value)).changed()
            })
            .inner
        }
        4..=7 => draw_script_vector_field(ui, &name, field),
        8 => draw_script_float_array(ui, &name, field),
        9 => {
            let Some(value) = (unsafe { field.value.cast::<Option<ObjectReference>>().as_mut() })
            else {
                return false;
            };
            crate::core::components::ui::component_properties::draw_object_picker(
                ui,
                &name,
                value,
                field.value_count != 0,
                context.owner,
                context.options,
            )
        }
        10 => {
            let Some(field) =
                (unsafe { field.value.cast::<Option<ComponentField<'_>>>().as_mut() })
                    .and_then(Option::take)
            else {
                context.unsupported += 1;
                return false;
            };
            crate::core::components::ui::component_properties::draw_component_field(
                ui,
                field,
                context.owner,
                context.options,
            )
        }
        _ => {
            context.unsupported += 1;
            false
        }
    };
    changed
}

#[cfg(not(target_arch = "wasm32"))]
fn draw_script_vector_field(ui: &mut egui::Ui, name: &str, field: ScriptEditorField) -> bool {
    let integer = field.kind == 6 || field.kind == 7;
    let count = if field.kind == 4 || field.kind == 6 {
        2
    } else {
        3
    };
    let pointers = [field.value, field.value2, field.value3];
    ui.horizontal(|ui| {
        ui.label(name);
        let mut changed = false;
        for pointer in pointers.into_iter().take(count) {
            if integer {
                let Some(value) = (unsafe { pointer.cast::<i64>().as_mut() }) else {
                    continue;
                };
                changed |= ui.add(egui::DragValue::new(value)).changed();
            } else {
                let Some(value) = (unsafe { pointer.cast::<f32>().as_mut() }) else {
                    continue;
                };
                changed |= ui.add(egui::DragValue::new(value)).changed();
            }
        }
        changed
    })
    .inner
}

#[cfg(not(target_arch = "wasm32"))]
fn draw_script_float_array(ui: &mut egui::Ui, name: &str, field: ScriptEditorField) -> bool {
    if field.value_count == 0 {
        return false;
    }
    if field.value.is_null() {
        return false;
    }
    let values =
        unsafe { std::slice::from_raw_parts_mut(field.value.cast::<f32>(), field.value_count) };
    ui.horizontal(|ui| {
        ui.label(name);
        let mut changed = false;
        for (index, value) in values.iter_mut().enumerate() {
            let drag = egui::DragValue::new(value).prefix(format!("{index}: "));
            if field.has_range {
                changed |= ui
                    .add(drag.range(field.range_min as f32..=field.range_max as f32))
                    .changed();
            } else {
                changed |= ui.add(drag).changed();
            }
        }
        changed
    })
    .inner
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn runtime_component_mut(
    component: &mut dyn crate::core::scene::Component,
) -> Option<&mut RuntimeScriptComponent> {
    component
        .as_any_mut()
        .downcast_mut::<RuntimeScriptComponent>()
}

#[cfg(not(target_arch = "wasm32"))]
pub fn component_names() -> Vec<String> {
    active_scripts()
        .map(|scripts| {
            scripts
                .scripts
                .iter()
                .map(|script| script.name.clone())
                .collect()
        })
        .unwrap_or_default()
}

/// Checks that existing scene scripts can be restored by the currently loaded library.
#[cfg(not(target_arch = "wasm32"))]
pub fn validate_scene_scripts(scene: &crate::core::scene::Scene) -> Result<(), String> {
    let registry =
        active_scripts().ok_or_else(|| "No compiled script library is loaded.".to_owned())?;
    for object in scene.descendants() {
        let object_name = object.name();
        let mut failure = None;
        object.for_each_component_mut(|component| {
            if failure.is_some() {
                return;
            }
            let Some(script) = component.as_any().downcast_ref::<RuntimeScriptComponent>() else {
                return;
            };
            if Arc::ptr_eq(&script.registry, &registry) {
                return;
            }
            let result = (|| {
                let index = registry
                    .scripts
                    .iter()
                    .position(|candidate| candidate.id == script.script_id)
                    .ok_or_else(|| {
                        format!("Script '{}' is no longer available.", script.script_id)
                    })?;
                let state = script.serialize_state()?;
                let handle = registry.deserialize_component(index, state.as_bytes())?;
                unsafe { (registry.api.destroy_component)(index, handle) };
                Ok::<(), String>(())
            })();
            if let Err(error) = result {
                failure = Some(format!("Cannot reload script on '{object_name}': {error}"));
            }
        });
        if let Some(error) = failure {
            return Err(error);
        }
    }
    Ok(())
}

#[cfg(target_arch = "wasm32")]
pub fn validate_scene_scripts(_scene: &crate::core::scene::Scene) -> Result<(), String> {
    Err("Runtime Rust script loading is unavailable in the browser.".to_owned())
}

#[cfg(target_arch = "wasm32")]
pub fn component_names() -> Vec<String> {
    Vec::new()
}

#[cfg(not(target_arch = "wasm32"))]
pub fn create_component(
    name: &str,
) -> Result<Option<Box<dyn crate::core::scene::Component>>, String> {
    let Some(registry) = active_scripts() else {
        return Ok(None);
    };
    let Some((index, script)) = registry
        .scripts
        .iter()
        .enumerate()
        .find(|(_, script)| script.name == name)
    else {
        return Ok(None);
    };
    let handle = registry.create_component(index)?;
    Ok(Some(Box::new(RuntimeScriptComponent {
        handle,
        registry: Arc::clone(&registry),
        script_index: index,
        script_id: script.id,
        display_name: script.name.clone(),
        last_reload_error: None,
        connections: Rc::new(RefCell::new(ConnectionGroup::new())),
        started: false,
    })))
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn wrap_script_component<C: ScriptComponent>(
    component: C,
) -> Result<Box<dyn crate::core::scene::Component>, String> {
    let registry = active_scripts().ok_or("No script library is loaded")?;
    let (index, script) = registry
        .scripts
        .iter()
        .enumerate()
        .find(|(_, script)| script.rust_type_name == std::any::type_name::<C>())
        .ok_or_else(|| {
            format!(
                "Script component '{}' is not registered",
                std::any::type_name::<C>()
            )
        })?;
    let probe = registry.create_component(index)?;
    let matches =
        unsafe { probe.component_ref() }.is_some_and(|instance| instance.as_any().is::<C>());
    unsafe { (registry.api.destroy_component)(index, probe) };
    if !matches {
        return Err(format!(
            "Script component '{}' belongs to a different library version",
            script.name
        ));
    }
    Ok(Box::new(RuntimeScriptComponent {
        handle: ScriptComponentHandle::from_component(Box::new(component)),
        registry: Arc::clone(&registry),
        script_index: index,
        script_id: script.id,
        display_name: script.name.clone(),
        last_reload_error: None,
        connections: Rc::new(RefCell::new(ConnectionGroup::new())),
        started: false,
    }))
}

#[cfg(target_arch = "wasm32")]
pub fn create_component(
    _name: &str,
) -> Result<Option<Box<dyn crate::core::scene::Component>>, String> {
    Ok(None)
}

#[cfg(not(target_arch = "wasm32"))]
pub fn load_latest(project_root: &std::path::Path) -> Result<usize, String> {
    let library_path = built_library_path(project_root);
    load_library(project_root, &library_path)
}

#[cfg(not(target_arch = "wasm32"))]
#[doc(hidden)]
pub fn load_library(
    project_root: &std::path::Path,
    library_path: &std::path::Path,
) -> Result<usize, String> {
    if !library_path.is_file() {
        return Err(format!(
            "The compiled script library was not found at '{}'.",
            library_path.display()
        ));
    }

    let load_directory = project_root.join("target").join("runtime_scripts");
    std::fs::create_dir_all(&load_directory)
        .map_err(|error| format!("Could not prepare the script loader directory: {error}"))?;
    let library_id = NEXT_LIBRARY_ID.fetch_add(1, Ordering::Relaxed);
    let loaded_path = load_directory.join(format!(
        "engine-scripts-{}-{library_id}{}",
        std::process::id(),
        library_extension()
    ));
    std::fs::copy(&library_path, &loaded_path).map_err(|error| {
        format!(
            "Could not stage the compiled script library '{}': {error}",
            library_path.display()
        )
    })?;

    load_library_file(loaded_path, library_id, true)
}

/// Loads a packaged script library without modifying or deleting the bundled file.
#[cfg(not(target_arch = "wasm32"))]
pub fn load_bundled_library(library_path: &std::path::Path) -> Result<usize, String> {
    let library_id = NEXT_LIBRARY_ID.fetch_add(1, Ordering::Relaxed);
    load_library_file(library_path.to_path_buf(), library_id, false)
}

#[cfg(not(target_arch = "wasm32"))]
fn load_library_file(
    library_path: std::path::PathBuf,
    library_id: u64,
    remove_on_drop: bool,
) -> Result<usize, String> {
    let mut loaded_library = LoadedLibrary {
        library: None,
        path: library_path,
        remove_on_drop,
    };
    loaded_library.library = Some(
        unsafe { Library::new(&loaded_library.path) }
            .map_err(|error| format!("Could not load compiled scripts: {error}"))?,
    );
    #[cfg(unix)]
    if remove_on_drop {
        std::fs::remove_file(&loaded_library.path)
            .map_err(|error| format!("Could not remove staged script library: {error}"))?;
    }
    let api = unsafe {
        let symbol: libloading::Symbol<unsafe extern "C" fn() -> *const ScriptRuntimeApi> =
            loaded_library
                .library
                .as_ref()
                .expect("the script library was just loaded")
                .get(b"fractal_engine_user_scripts_v2\0")
                .map_err(|error| {
                    format!("Compiled scripts do not expose the runtime API: {error}")
                })?;
        let api_pointer = symbol();
        api_pointer
            .as_ref()
            .copied()
            .ok_or_else(|| "Compiled script runtime returned an empty API.".to_owned())?
    };
    if api.abi_version != SCRIPT_RUNTIME_ABI_VERSION {
        return Err(format!(
            "Script runtime ABI mismatch (expected {}, got {}).",
            SCRIPT_RUNTIME_ABI_VERSION, api.abi_version
        ));
    }
    if (api.engine_identity)() != engine_identity() {
        return Err("Compiled scripts do not share the editor's engine library; rebuild the editor and scripts with the project's Rust flags, then restart the editor.".to_owned());
    }

    let mut scripts = Vec::with_capacity(api.component_count);
    for index in 0..api.component_count {
        let descriptor = unsafe { (api.descriptor)(index) };
        let name = copy_descriptor_text(descriptor.name, descriptor.name_len, "component name")?;
        let id = copy_descriptor_text(descriptor.id, descriptor.id_len, "script path")?;
        let id = Box::leak(id.into_boxed_str());
        let rust_type_name = copy_descriptor_text(
            descriptor.rust_type_name,
            descriptor.rust_type_name_len,
            "Rust type name",
        )?;
        let rust_type_name = Box::leak(rust_type_name.into_boxed_str());
        scripts.push(RuntimeScript {
            name,
            id,
            rust_type_name,
        });
    }

    let registry = Arc::new(LoadedScripts {
        api,
        scripts,
        _library: loaded_library,
        generation: library_id + 1,
    });
    // Script callbacks and components may outlive their originating script instance.
    std::mem::forget(Arc::clone(&registry));
    let count = registry.scripts.len();
    ACTIVE_SCRIPTS.with(|active| *active.borrow_mut() = Some(registry));
    Ok(count)
}

#[cfg(target_arch = "wasm32")]
pub fn load_latest(_project_root: &std::path::Path) -> Result<usize, String> {
    Err("Runtime Rust script loading is unavailable in the browser.".to_owned())
}

#[cfg(not(target_arch = "wasm32"))]
fn restore_component(script_id: &str, state: &str) -> Result<RuntimeScriptComponent, String> {
    let registry =
        active_scripts().ok_or_else(|| "No compiled script library is loaded.".to_owned())?;
    let (script_index, script_id) = registry
        .scripts
        .iter()
        .enumerate()
        .find(|(_, script)| script.id == script_id)
        .map(|(index, script)| (index, script.id))
        .ok_or_else(|| format!("Script component '{script_id}' is not loaded."))?;
    let handle = registry.deserialize_component(script_index, state.as_bytes())?;
    let display_name = registry.scripts[script_index].name.clone();
    Ok(RuntimeScriptComponent {
        handle,
        registry,
        script_index,
        script_id,
        display_name,
        last_reload_error: None,
        connections: Rc::new(RefCell::new(ConnectionGroup::new())),
        started: false,
    })
}

#[cfg(not(target_arch = "wasm32"))]
impl LoadedScripts {
    fn create_component(&self, index: usize) -> Result<ScriptComponentHandle, String> {
        let result = unsafe { (self.api.create_component)(index) };
        self.take_component_result(result)
    }

    fn deserialize_component(
        &self,
        index: usize,
        state: &[u8],
    ) -> Result<ScriptComponentHandle, String> {
        self.take_component_result(unsafe {
            (self.api.deserialize_component)(index, state.as_ptr(), state.len())
        })
    }

    fn take_component_result(
        &self,
        result: ScriptComponentResult,
    ) -> Result<ScriptComponentHandle, String> {
        if !result.error.is_null() {
            let error = unsafe { CStr::from_ptr(result.error) }
                .to_string_lossy()
                .into_owned();
            unsafe { (self.api.free_error)(result.error) };
            return Err(error);
        }
        if result.component.instance.is_null() {
            return Err("Compiled script returned an empty component.".to_owned());
        }
        Ok(result.component)
    }

    fn serialize_component(
        &self,
        index: usize,
        handle: ScriptComponentHandle,
    ) -> Result<Vec<u8>, String> {
        let buffer = unsafe { (self.api.serialize_component)(index, handle) };
        if !buffer.error.is_null() {
            let error = unsafe { CStr::from_ptr(buffer.error) }
                .to_string_lossy()
                .into_owned();
            unsafe { (self.api.free_error)(buffer.error) };
            return Err(error);
        }
        if buffer.data.is_null() && buffer.length != 0 {
            return Err("Compiled script returned invalid serialized data.".to_owned());
        }
        let bytes = if buffer.length == 0 {
            Vec::new()
        } else {
            unsafe { std::slice::from_raw_parts(buffer.data, buffer.length) }.to_vec()
        };
        unsafe { (self.api.free_buffer)(buffer.data, buffer.length, buffer.capacity) };
        Ok(bytes)
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn active_scripts() -> Option<Arc<LoadedScripts>> {
    ACTIVE_SCRIPTS.with(|active| active.borrow().as_ref().map(Arc::clone))
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn component_type_for_rust_name(name: &str) -> Option<ComponentType> {
    let registry = active_scripts()?;
    registry
        .scripts
        .iter()
        .find(|script| script.rust_type_name == name)
        .map(|script| ComponentType::script(script.id))
}

#[cfg(not(target_arch = "wasm32"))]
fn copy_descriptor_text(pointer: *const u8, length: usize, field: &str) -> Result<String, String> {
    if pointer.is_null() {
        return if length == 0 {
            Ok(String::new())
        } else {
            Err(format!("Compiled script {field} is null."))
        };
    }
    let bytes = unsafe { std::slice::from_raw_parts(pointer, length) };
    std::str::from_utf8(bytes)
        .map(str::to_owned)
        .map_err(|error| format!("Compiled script {field} is not valid UTF-8: {error}"))
}

pub fn built_library_path(project_root: &std::path::Path) -> std::path::PathBuf {
    project_root
        .join("target")
        .join(if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        })
        .join(format!("{}{}", library_stem(), library_extension()))
}

fn library_stem() -> &'static str {
    if cfg!(target_os = "windows") {
        "fractal_user_scripts"
    } else {
        "libfractal_user_scripts"
    }
}

fn library_extension() -> &'static str {
    if cfg!(target_os = "windows") {
        ".dll"
    } else if cfg!(target_os = "macos") {
        ".dylib"
    } else {
        ".so"
    }
}

pub fn compile_profile_args() -> &'static [&'static str] {
    if cfg!(debug_assertions) {
        &[]
    } else {
        &["--release"]
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn compile_scripts(project_root: &std::path::Path) -> Result<String, String> {
    let output = std::process::Command::new("cargo")
        .args([
            "build",
            "--package",
            "fractal-user-scripts",
            "--lib",
            "--color",
            "never",
        ])
        .args(compile_profile_args())
        .current_dir(project_root)
        .output()
        .map_err(|error| format!("Could not run cargo build: {error}"))?;

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let combined = [stdout.trim(), stderr.trim()]
        .into_iter()
        .filter(|text| !text.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    if output.status.success() {
        Ok(combined)
    } else if combined.is_empty() {
        Err(format!("cargo build exited with {}.", output.status))
    } else {
        Err(combined)
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compiling_scripts_reports_an_invalid_project_directory() {
        let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
        let error = compile_scripts(&file).expect_err("a file is not a project directory");
        assert!(error.contains("Could not run cargo build"));
    }

    #[test]
    fn runtime_component_type_names_are_stable_per_script() {
        let first = ComponentType::script("gameplay.movement");
        let same = ComponentType::script("gameplay.movement");
        let different = ComponentType::script("gameplay.camera");

        assert_eq!(first, same);
        assert_ne!(first, different);
        assert_eq!(first.name(), "gameplay.movement");
    }
}
