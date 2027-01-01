// SPDX-License-Identifier: MPL-2.0
use std::{
    collections::HashSet,
    io::{BufReader, Cursor},
    rc::Rc,
};

use crate::core::components::mesh3d::PrimitiveShape;
use cgmath::Vector3;
use wgpu::util::DeviceExt;

use super::{model, primitives, texture};

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn local_asset_path(file_name: &str) -> std::path::PathBuf {
    local_asset_path_from(file_name, std::path::Path::new(""))
}

#[cfg(not(target_arch = "wasm32"))]
fn local_asset_path_from(
    file_name: &str,
    working_directory: &std::path::Path,
) -> std::path::PathBuf {
    let source_path = working_directory.join("res").join(file_name);
    if source_path.is_file() {
        return source_path;
    }

    if working_directory
        .join(crate::ProjectSettings::FILE_NAME)
        .is_file()
    {
        return source_path;
    }

    let project_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("res")
        .join(file_name);
    if project_path.is_file() {
        return project_path;
    }

    std::path::Path::new(env!("OUT_DIR"))
        .join("res")
        .join(file_name)
}

#[cfg(target_arch = "wasm32")]
fn format_url(file_name: &str) -> reqwest::Url {
    let window = web_sys::window().unwrap();
    let location = window.location();
    let mut origin = location.origin().unwrap();
    if !origin.ends_with("learn-wgpu") {
        origin = format!("{}/learn-wgpu", origin);
    }
    let base = reqwest::Url::parse(&format!("{}/", origin,)).unwrap();
    base.join(file_name).unwrap()
}

pub async fn load_string(file_name: &str) -> anyhow::Result<String> {
    #[cfg(target_arch = "wasm32")]
    let txt = {
        let url = format_url(file_name);
        reqwest::get(url).await?.text().await?
    };
    #[cfg(not(target_arch = "wasm32"))]
    let txt = {
        if crate::core::resource_pack::mounted() {
            crate::core::resource_pack::read_project_text(
                &std::path::Path::new("res").join(file_name),
            )?
        } else {
            std::fs::read_to_string(local_asset_path(file_name))?
        }
    };

    Ok(txt)
}

pub async fn load_binary(file_name: &str) -> anyhow::Result<Vec<u8>> {
    #[cfg(target_arch = "wasm32")]
    let data = {
        let url = format_url(file_name);
        reqwest::get(url).await?.bytes().await?.to_vec()
    };
    #[cfg(not(target_arch = "wasm32"))]
    let data = {
        if crate::core::resource_pack::mounted() {
            crate::core::resource_pack::read_project_file(
                &std::path::Path::new("res").join(file_name),
            )?
        } else {
            std::fs::read(local_asset_path(file_name))?
        }
    };

    Ok(data)
}

pub async fn load_texture(
    file_name: &str,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    is_normal_map: bool,
) -> anyhow::Result<texture::Texture> {
    let data = load_binary(file_name).await?;
    texture::Texture::from_bytes(device, queue, &data, file_name, is_normal_map)
}

pub async fn load_material_texture(
    file_name: &str,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    is_data: bool,
) -> anyhow::Result<texture::Texture> {
    let data = load_binary(file_name).await?;
    texture::Texture::from_bytes_with_filter(
        device,
        queue,
        &data,
        file_name,
        is_data,
        wgpu::FilterMode::Linear,
    )
}

pub async fn load_model(
    file_name: &str,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    layout: &wgpu::BindGroupLayout,
) -> anyhow::Result<model::Model> {
    let obj_text = load_string(file_name).await?;
    let obj_cursor = Cursor::new(obj_text);
    let mut obj_reader = BufReader::new(obj_cursor);
    let model_directory = std::path::Path::new(file_name)
        .parent()
        .unwrap_or_else(|| std::path::Path::new(""))
        .to_path_buf();

    let (models, obj_materials) = tobj::load_obj_buf_async(
        &mut obj_reader,
        &tobj::LoadOptions {
            triangulate: true,
            single_index: true,
            ..Default::default()
        },
        |p| {
            let material_path = model_directory.join(p);
            async move {
                let material_path = material_path.to_string_lossy().into_owned();
                let mat_text = load_string(&material_path)
                    .await
                    .map_err(|_| tobj::LoadError::OpenFileFailed)?;
                tobj::load_mtl_buf(&mut BufReader::new(Cursor::new(mat_text)))
            }
        },
    )
    .await?;

    let white_data_image = image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
        1,
        1,
        image::Rgba([255, 255, 255, 255]),
    ));
    let default_metallic_roughness_texture = Rc::new(texture::Texture::from_image(
        device,
        queue,
        &white_data_image,
        Some("Default Metallic Roughness"),
        true,
    )?);
    let mut materials = Vec::new();
    for m in obj_materials? {
        let diffuse_texture_path = model_directory.join(&m.diffuse_texture);
        let normal_texture_path = model_directory.join(&m.normal_texture);
        let diffuse_texture_path = diffuse_texture_path.to_string_lossy().into_owned();
        let normal_texture_path = normal_texture_path.to_string_lossy().into_owned();
        let diffuse_texture =
            Rc::new(load_texture(&diffuse_texture_path, device, queue, false).await?);
        let normal_texture =
            Rc::new(load_texture(&normal_texture_path, device, queue, true).await?);

        materials.push(model::Material::new(
            device,
            &m.name,
            Rc::clone(&diffuse_texture),
            normal_texture,
            Rc::clone(&default_metallic_roughness_texture),
            [1.0; 4],
            [1.0, 0.56, 0.12, 1.0],
            0.0,
            0.5,
            1.06,
            &std::collections::BTreeMap::new(),
            layout,
        ));
    }

    let mut positions = Vec::new();
    let meshes = models
        .into_iter()
        .map(|m| {
            let coords = m
                .mesh
                .positions
                .chunks_exact(3)
                .zip(m.mesh.normals.chunks_exact(3))
                .zip(m.mesh.texcoords.chunks_exact(2));
            let mut vertices = coords
                .map(|((position, normals), texcoords)| model::ModelVertex {
                    position: [position[0], position[1], position[2]],
                    tex_coords: [texcoords[0], 1.0 - texcoords[1]],
                    normal: [normals[0], normals[1], normals[2]],
                    // We'll calculate these later
                    tangent: [0.0; 3],
                    bitangent: [0.0; 3],
                })
                .collect::<Vec<_>>();
            positions.extend(vertices.iter().map(|vertex| Vector3::from(vertex.position)));

            let indices = &m.mesh.indices;
            let mut triangles_included = vec![0; vertices.len()];

            // Calculate tangents and bitangets. We're going to
            // use the triangles, so we need to loop through the
            // indices in chunks of 3
            for c in indices.chunks_exact(3) {
                let verts = c.iter().map(|i| vertices[*i as usize]);

                let positions: Vec<cgmath::Vector3<_>> =
                    verts.clone().map(|v| v.position.into()).collect::<Vec<_>>();
                let uvs: Vec<cgmath::Vector2<_>> =
                    verts.clone().map(|v| v.tex_coords.into()).collect();

                // Calculate the edges of the triangle
                let delta_pos1 = positions[1] - positions[0];
                let delta_pos2 = positions[2] - positions[0];
                // This will give us a direction to calculate the
                // tangent and bitangent
                let delta_uv1 = uvs[1] - uvs[0];
                let delta_uv2 = uvs[2] - uvs[0];

                // Solving the following system of equations will
                // give us the tangent and bitangent.
                //     delta_pos1 = delta_uv1.x * T + delta_u.y * B
                //     delta_pos2 = delta_uv2.x * T + delta_uv2.y * B
                // Luckily, the place I found this equation provided
                // the solution!
                let uv_determinant = delta_uv1.x * delta_uv2.y - delta_uv1.y * delta_uv2.x;
                if uv_determinant.abs() <= f32::EPSILON {
                    continue;
                }
                let r = 1.0 / uv_determinant;
                let tangent = (delta_pos1 * delta_uv2.y - delta_pos2 * delta_uv1.y) * r;
                // We flip the bitangent to enable right-handed normal
                // maps with wgpu texture coordinate system
                let bitangent = (delta_pos2 * delta_uv1.x - delta_pos1 * delta_uv2.x) * -r;

                for i in 0..3 {
                    // We'll use the same tangent/bitangent for each vertex in the triangle
                    let vertex_index = c[i] as usize;
                    vertices[vertex_index].tangent =
                        (tangent + cgmath::Vector3::from(vertices[vertex_index].tangent)).into();
                    vertices[vertex_index].bitangent = (bitangent
                        + cgmath::Vector3::from(vertices[vertex_index].bitangent))
                    .into();

                    // Used to average the tangents/bitangents
                    triangles_included[vertex_index] += 1;
                }
            }

            // Average the tangents/bitangents
            for (i, n) in triangles_included.into_iter().enumerate() {
                if n == 0 {
                    continue;
                }
                let denom = 1.0 / n as f32;
                let v = &mut vertices[i];
                v.tangent = (cgmath::Vector3::from(v.tangent) * denom).into();
                v.bitangent = (cgmath::Vector3::from(v.bitangent) * denom).into();
            }

            let vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(&format!("{:?} Vertex Buffer", file_name)),
                contents: bytemuck::cast_slice(&vertices),
                usage: wgpu::BufferUsages::VERTEX,
            });
            let index_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(&format!("{:?} Index Buffer", file_name)),
                contents: bytemuck::cast_slice(&m.mesh.indices),
                usage: wgpu::BufferUsages::INDEX,
            });
            let wireframe_indices = edge_indices(&m.mesh.indices);
            let wireframe_index_buffer =
                device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some(&format!("{:?} Wireframe Index Buffer", file_name)),
                    contents: bytemuck::cast_slice(&wireframe_indices),
                    usage: wgpu::BufferUsages::INDEX,
                });

            model::Mesh {
                name: file_name.to_string(),
                vertex_buffer,
                index_buffer,
                num_elements: m.mesh.indices.len() as u32,
                wireframe_index_buffer,
                num_wireframe_elements: wireframe_indices.len() as u32,
                material: m.mesh.material_id.unwrap_or(0),
            }
        })
        .collect::<Vec<_>>();

    Ok(model::Model {
        meshes,
        materials,
        bounds: model::BoundingSphere::from_positions(positions),
    })
}

pub fn create_primitive_model(
    shape: PrimitiveShape,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    layout: &wgpu::BindGroupLayout,
) -> anyhow::Result<model::Model> {
    let geometry = primitives::generate(shape);
    let label = format!("{:?} {:?}", shape.kind(), shape.dimensions());
    let bounds = model::BoundingSphere::from_positions(
        geometry
            .vertices
            .iter()
            .map(|vertex| Vector3::from(vertex.position)),
    );
    let vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some(&format!("{label} Vertex Buffer")),
        contents: bytemuck::cast_slice(&geometry.vertices),
        usage: wgpu::BufferUsages::VERTEX,
    });
    let index_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some(&format!("{label} Index Buffer")),
        contents: bytemuck::cast_slice(&geometry.indices),
        usage: wgpu::BufferUsages::INDEX,
    });
    let wireframe_indices = edge_indices(&geometry.indices);
    let wireframe_index_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some(&format!("{label} Wireframe Index Buffer")),
        contents: bytemuck::cast_slice(&wireframe_indices),
        usage: wgpu::BufferUsages::INDEX,
    });

    let diffuse_image = image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
        1,
        1,
        image::Rgba([255, 255, 255, 255]),
    ));
    let normal_image = image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
        1,
        1,
        image::Rgba([128, 128, 255, 255]),
    ));
    let diffuse_texture = Rc::new(texture::Texture::from_image(
        device,
        queue,
        &diffuse_image,
        Some("Primitive Diffuse"),
        false,
    )?);
    let normal_texture = Rc::new(texture::Texture::from_image(
        device,
        queue,
        &normal_image,
        Some("Primitive Normal"),
        true,
    )?);
    let material = model::Material::new(
        device,
        &label,
        Rc::clone(&diffuse_texture),
        normal_texture,
        diffuse_texture,
        [1.0; 4],
        [1.0, 0.56, 0.12, 1.0],
        0.0,
        0.5,
        1.06,
        &std::collections::BTreeMap::new(),
        layout,
    );

    Ok(model::Model {
        meshes: vec![model::Mesh {
            name: label,
            vertex_buffer,
            index_buffer,
            num_elements: geometry.indices.len() as u32,
            wireframe_index_buffer,
            num_wireframe_elements: wireframe_indices.len() as u32,
            material: 0,
        }],
        materials: vec![material],
        bounds,
    })
}

fn edge_indices(triangle_indices: &[u32]) -> Vec<u32> {
    let mut unique_edges = HashSet::new();
    let mut line_indices = Vec::new();

    for triangle in triangle_indices.chunks_exact(3) {
        for (start, end) in [
            (triangle[0], triangle[1]),
            (triangle[1], triangle[2]),
            (triangle[2], triangle[0]),
        ] {
            let edge = (start.min(end), start.max(end));
            if unique_edges.insert(edge) {
                line_indices.extend([edge.0, edge.1]);
            }
        }
    }

    line_indices
}

#[cfg(test)]
mod tests {
    use super::edge_indices;

    #[test]
    fn wireframe_edges_are_unique_and_cover_each_triangle() {
        let indices = edge_indices(&[0, 1, 2, 2, 1, 3]);

        assert_eq!(indices, [0, 1, 1, 2, 0, 2, 1, 3, 2, 3]);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn project_mesh_assets_are_resolved_before_bundled_assets() {
        let project_asset = std::path::PathBuf::from("res/cube.obj");
        if project_asset.is_file() {
            assert_eq!(super::local_asset_path("cube.obj"), project_asset);
        }
        assert!(
            std::fs::read_to_string(super::local_asset_path("cube.obj"))
                .unwrap()
                .contains("mtllib cube.mtl")
        );
        assert_eq!(
            super::local_asset_path_from(
                "cube.obj",
                &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml"),
            ),
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("res/cube.obj")
        );
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn missing_external_project_assets_do_not_fall_back_to_engine_resources() {
        let project = std::env::temp_dir().join(format!(
            "fractal-assets-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&project).unwrap();
        std::fs::write(project.join(crate::ProjectSettings::FILE_NAME), "").unwrap();
        assert_eq!(
            super::local_asset_path_from("cube.obj", &project),
            project.join("res/cube.obj")
        );
        std::fs::remove_file(project.join(crate::ProjectSettings::FILE_NAME)).unwrap();
        std::fs::remove_dir(project).unwrap();
    }
}
