use anyhow::*;
use fs_extra::copy_items;
use fs_extra::dir::CopyOptions;
use std::{
    collections::HashSet,
    env, fs,
    path::{Path, PathBuf},
};

fn collect_resource_paths(directory: &Path, scripts: &mut Vec<PathBuf>) -> Result<()> {
    println!("cargo:rerun-if-changed={}", directory.display());
    let mut entries = fs::read_dir(directory)?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<std::io::Result<Vec<_>>>()?;
    entries.sort();

    for path in entries {
        println!("cargo:rerun-if-changed={}", path.display());
        if path.is_dir() {
            collect_resource_paths(&path, scripts)?;
        } else if path.is_file()
            && path
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("rs"))
        {
            scripts.push(path);
        }
    }
    Ok(())
}

fn main() -> Result<()> {
    let resource_dir = Path::new("res");
    let mut script_paths = Vec::new();
    collect_resource_paths(resource_dir, &mut script_paths)?;
    script_paths.sort();

    let mut generated = String::from("pub mod user_scripts {\n");
    let mut scripts = Vec::new();
    let mut unique_module_names = HashSet::new();
    for path in script_paths {
        let relative_path = path
            .strip_prefix(resource_dir)
            .context("Rust script path must be under res")?;
        let module_path = relative_path.with_extension("");
        let module_path = module_path
            .to_str()
            .context("Rust script path must be valid UTF-8")?;
        let module_name = format!(
            "script_{}",
            module_path
                .chars()
                .map(|character| {
                    if character.is_ascii_alphanumeric() || character == '_' {
                        character
                    } else {
                        '_'
                    }
                })
                .collect::<String>()
        );
        ensure!(
            unique_module_names.insert(module_name.clone()),
            "Rust script filenames map to duplicate module name '{module_name}'"
        );
        generated.push_str(&format!(
            "    #[path = {:?}]\n    pub mod {module_name};\n",
            PathBuf::from(env::var("CARGO_MANIFEST_DIR")?)
                .join(path)
                .display()
                .to_string()
        ));
        scripts.push((
            module_name,
            module_path.replace('/', ".").replace('\\', "."),
        ));
    }

    generated.push_str(
        r#"
    use crate::core::components::script_runtime::{
        ScriptComponentHandle, ScriptComponentResult, ScriptDescriptor,
        ScriptEditorFieldCallback, ScriptHostApi, ScriptRuntimeApi, ScriptComponentTypeCallback,
        SCRIPT_RUNTIME_ABI_VERSION,
    };
    use std::{ffi::c_void, slice, time::Duration};

    unsafe extern "C" fn runtime_script_descriptor(index: usize) -> ScriptDescriptor {
        match index {
"#,
    );
    for (index, (module_name, script_id)) in scripts.iter().enumerate() {
        generated.push_str(&format!(
            "            {index} => ScriptDescriptor {{ name: {module_name}::COMPONENT_NAME.as_ptr(), name_len: {module_name}::COMPONENT_NAME.len(), id: {script_id:?}.as_ptr(), id_len: {script_id:?}.len(), rust_type_name: {module_name}::script_type_name().as_ptr(), rust_type_name_len: {module_name}::script_type_name().len() }},\n"
        ));
    }
    generated.push_str(
        r#"            _ => ScriptDescriptor {
                name: std::ptr::null(),
                name_len: 0,
                id: std::ptr::null(),
                id_len: 0,
                rust_type_name: std::ptr::null(),
                rust_type_name_len: 0,
            },
        }
    }

    unsafe extern "C" fn runtime_create_component(index: usize) -> ScriptComponentResult {
        match index {
"#,
    );
    for (index, (module_name, _)) in scripts.iter().enumerate() {
        generated.push_str(&format!(
            "            {index} => crate::core::components::script_runtime::script_component_result(Ok({module_name}::create_runtime_component())),\n"
        ));
    }
    generated.push_str(
        r#"            _ => crate::core::components::script_runtime::script_component_result(
                Err("Script component index is out of range.".to_owned()),
            ),
        }
    }

    unsafe extern "C" fn runtime_destroy_component(_: usize, component: ScriptComponentHandle) {
        unsafe { crate::core::components::script_runtime::destroy_script_component(component) };
    }

    unsafe extern "C" fn runtime_serialize_component(
        index: usize,
        component: ScriptComponentHandle,
    ) -> crate::core::components::script_runtime::ScriptBufferResult {
        match index {
"#,
    );
    for (index, (module_name, _)) in scripts.iter().enumerate() {
        generated.push_str(&format!(
            "            {index} => crate::core::components::script_runtime::script_buffer_result({module_name}::serialize_runtime_component(component)),\n"
        ));
    }
    generated.push_str(
        r#"            _ => crate::core::components::script_runtime::script_buffer_result(
                Err("Script component index is out of range.".to_owned()),
            ),
        }
    }

    unsafe extern "C" fn runtime_deserialize_component(
        index: usize,
        bytes: *const u8,
        length: usize,
    ) -> ScriptComponentResult {
        if bytes.is_null() {
            return crate::core::components::script_runtime::script_component_result(
                Err("Serialized script data is null.".to_owned()),
            );
        }
        let bytes = unsafe { slice::from_raw_parts(bytes, length) };
        match index {
"#,
    );
    for (index, (module_name, _)) in scripts.iter().enumerate() {
        generated.push_str(&format!(
            "            {index} => crate::core::components::script_runtime::script_component_result({module_name}::deserialize_runtime_component(bytes)),\n"
        ));
    }
    generated.push_str(
        r#"            _ => crate::core::components::script_runtime::script_component_result(
                Err("Script component index is out of range.".to_owned()),
            ),
        }
    }

    unsafe extern "C" fn runtime_start(
        _: usize,
        handle: ScriptComponentHandle,
        api: *const ScriptHostApi,
        host_context: *mut c_void,
    ) {
        let (Some(component), Some(api)) = (
            unsafe { handle.component_mut() },
            unsafe { api.as_ref() },
        ) else {
            return;
        };
        let mut context = crate::core::components::script_runtime::script_context(api, host_context);
        component.start(&mut context);
    }

    unsafe extern "C" fn runtime_update(
        _: usize,
        handle: ScriptComponentHandle,
        api: *const ScriptHostApi,
        host_context: *mut c_void,
        delta_seconds: f64,
    ) {
        let (Some(component), Some(api)) = (
            unsafe { handle.component_mut() },
            unsafe { api.as_ref() },
        ) else {
            return;
        };
        let mut context = crate::core::components::script_runtime::script_context(api, host_context);
        component.update(
            &mut context,
            Duration::from_secs_f64(delta_seconds.max(0.0)),
        );
    }

    unsafe extern "C" fn runtime_fixed_update(
        _: usize,
        handle: ScriptComponentHandle,
        api: *const ScriptHostApi,
        host_context: *mut c_void,
        delta_seconds: f64,
    ) {
        let (Some(component), Some(api)) = (
            unsafe { handle.component_mut() },
            unsafe { api.as_ref() },
        ) else {
            return;
        };
        let mut context = crate::core::components::script_runtime::script_context(api, host_context);
        component.fixed_update(
            &mut context,
            Duration::from_secs_f64(delta_seconds.max(0.0)),
        );
    }

    unsafe extern "C" fn runtime_draw_fields(
        _: usize,
        handle: ScriptComponentHandle,
        context: *mut c_void,
        callback: ScriptEditorFieldCallback,
    ) -> usize {
        let Some(component) = (unsafe { handle.component_mut() }) else {
            return 0;
        };
        crate::core::components::script_runtime::visit_script_fields(
            component,
            context,
            callback,
        )
    }

    unsafe extern "C" fn runtime_required_components(
        _: usize,
        handle: ScriptComponentHandle,
        context: *mut c_void,
        callback: ScriptComponentTypeCallback,
    ) {
        let Some(component) = (unsafe { handle.component_mut() }) else {
            return;
        };
        crate::core::components::script_runtime::visit_script_component_types(
            component.required_components(),
            context,
            callback,
        );
    }

    unsafe extern "C" fn runtime_incompatible_components(
        _: usize,
        handle: ScriptComponentHandle,
        context: *mut c_void,
        callback: ScriptComponentTypeCallback,
    ) {
        let Some(component) = (unsafe { handle.component_mut() }) else {
            return;
        };
        crate::core::components::script_runtime::visit_script_component_types(
            component.incompatible_components(),
            context,
            callback,
        );
    }

    static SCRIPT_RUNTIME_API: ScriptRuntimeApi = ScriptRuntimeApi {
        abi_version: SCRIPT_RUNTIME_ABI_VERSION,
        component_count: "#,
    );
    generated.push_str(&scripts.len().to_string());
    generated.push_str(
        r#",
        descriptor: runtime_script_descriptor,
        create_component: runtime_create_component,
        destroy_component: runtime_destroy_component,
        serialize_component: runtime_serialize_component,
        deserialize_component: runtime_deserialize_component,
        start: runtime_start,
        update: runtime_update,
        fixed_update: runtime_fixed_update,
        draw_fields: runtime_draw_fields,
        required_components: runtime_required_components,
        incompatible_components: runtime_incompatible_components,
        free_error: crate::core::components::script_runtime::free_runtime_error,
        free_buffer: crate::core::components::script_runtime::free_runtime_buffer,
    };

    #[unsafe(no_mangle)]
    pub extern "C" fn fractal_engine_user_scripts_v1() -> *const ScriptRuntimeApi {
        &SCRIPT_RUNTIME_API
    }
}
"#,
    );

    let out_dir = env::var("OUT_DIR")?;
    fs::write(PathBuf::from(&out_dir).join("user_scripts.rs"), generated)?;
    let mut copy_options = CopyOptions::new();
    copy_options.overwrite = true;
    copy_items(&["res/"], out_dir, &copy_options)?;

    Ok(())
}
