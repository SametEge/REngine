mod pictures;

use std::{error::Error, sync::mpsc, time::Duration};

use super::*;

#[test]
fn shaders_validate_without_a_graphics_device() -> Result<(), Box<dyn Error>> {
    use wgpu::naga::{
        front::wgsl,
        valid::{Capabilities, ValidationFlags, Validator},
    };

    for source in [
        include_str!("scene.wgsl"),
        include_str!("outline.wgsl"),
        include_str!("upscale.wgsl"),
    ] {
        let module = wgsl::parse_str(source)?;
        Validator::new(ValidationFlags::all(), Capabilities::empty()).validate(&module)?;
    }
    Ok(())
}

fn cube() -> Instance {
    Instance {
        texture: None,
        shape: Shape::Cube,
        transform: Transform {
            translation: [0.0, 0.5, 0.0],
            rotation: [0.0, 0.0, 0.0, 1.0],
            scale: [1.0; 3],
        },
        color: [0.95, 0.35, 0.12],
        selected: true,
    }
}

#[test]
fn reject_invalid_inputs_before_upload() {
    assert!(matches!(
        Frame::new(Mat4::ZERO, &[], false, Lighting::default()),
        Err(RenderError::InvalidCamera)
    ));
    let mut invalid = cube();
    invalid.color[2] = f32::NAN;
    assert!(matches!(
        Frame::new(Mat4::IDENTITY, &[invalid], true, Lighting::default()),
        Err(RenderError::InvalidColor)
    ));
}

#[test]
fn shadow_bounds_follow_translated_objects() -> Result<(), RenderError> {
    let mut moved = cube();
    moved.transform.translation = [50.0, 17.0, -42.0];
    let frame = Frame::new(Mat4::IDENTITY, &[moved], true, Lighting::default())?;
    let point = Vec3::from(moved.transform.translation);
    let light = Vec3::from(frame.sun);
    let projection = Mat4::from_cols_array_2d(&frame.sun_projection);
    for world in [point, point - light * (point.y / light.y)] {
        let clip = projection.project_point3(world);
        assert!(clip.x.abs() < 1.0 && clip.y.abs() < 1.0 && (0.0..1.0).contains(&clip.z));
    }
    Ok(())
}

#[test]
fn sun_stays_finite_at_horizon_and_poles() -> Result<(), RenderError> {
    for elevation_degrees in [-90., -0.001, 0., 0.001, 90.] {
        let light = Lighting {
            azimuth_degrees: 90.,
            elevation_degrees,
            illuminance_lux: 25_000.,
            color: [1., 0., 0.],
        };
        let frame = Frame::new(Mat4::IDENTITY, &[cube()], true, light)?;
        let projection = Mat4::from_cols_array_2d(&frame.sun_projection);
        assert!(projection.is_finite() && projection.determinant() != 0.);
        assert!(Vec3::from(frame.sun).is_normalized());
        if elevation_degrees == 0. {
            assert!(Vec3::from(frame.sun).abs_diff_eq(Vec3::X, 1e-6));
        }
        assert_eq!(frame.radiance[..3], [0.5, 0., 0.]);
    }
    let invalid = Lighting {
        illuminance_lux: f32::NAN,
        ..Lighting::default()
    };
    assert!(matches!(
        Frame::new(Mat4::IDENTITY, &[], false, invalid),
        Err(RenderError::Transform(SceneError::InvalidLighting))
    ));
    Ok(())
}

// A self-contained triangle with a one-pixel green PNG. Vertex and instance
// colors are white, so a green result can only come from the texture binding.
fn textured_triangle() -> Result<Model, rengine_assets::ModelError> {
    let mut json = br#"{
      "asset":{"version":"2.0"},"scenes":[{"nodes":[0]}],"nodes":[{"mesh":0}],
      "meshes":[{"primitives":[{"attributes":{"POSITION":0,"TEXCOORD_0":1},"material":0}]}],
      "accessors":[
        {"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[-1,-1,0],"max":[1,1,0]},
        {"bufferView":1,"componentType":5126,"count":3,"type":"VEC2"}
      ],
      "buffers":[{"byteLength":132}],
      "bufferViews":[{"buffer":0,"byteLength":36},{"buffer":0,"byteOffset":36,"byteLength":24},
                     {"buffer":0,"byteOffset":60,"byteLength":72}],
      "images":[{"bufferView":2,"mimeType":"image/png"}],"textures":[{"source":0}],
      "materials":[{"pbrMetallicRoughness":{"baseColorTexture":{"index":0}}}]
    }"#
    .to_vec();
    json.resize(json.len().next_multiple_of(4), b' ');
    let mut data = b"glTF".to_vec();
    data.extend(2u32.to_le_bytes());
    data.extend((28 + json.len() as u32 + 132).to_le_bytes());
    data.extend((json.len() as u32).to_le_bytes());
    data.extend(b"JSON");
    data.extend(json);
    data.extend(132u32.to_le_bytes());
    data.extend(b"BIN\0");
    let vertices_uv = [
        -1f32, -1., 0., 1., -1., 0., 0., 1., 0., 0., 0., 1., 0., 0.5, 1.,
    ];
    data.extend(vertices_uv.into_iter().flat_map(f32::to_le_bytes));
    data.extend([
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 2,
        0, 0, 0, 144, 119, 83, 222, 0, 0, 0, 15, 73, 68, 65, 84, 120, 1, 1, 4, 0, 251, 255, 0, 0,
        255, 0, 2, 2, 1, 0, 65, 21, 221, 66, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    ]);
    Model::from_glb(&data)
}

#[test]
fn material_ranges_reference_embedded_texture() -> Result<(), Box<dyn Error>> {
    let triangle = textured_triangle()?;
    assert_eq!(triangle.indices(), &[0, 1, 2]);
    let part = triangle
        .parts()
        .first()
        .ok_or("expected a material range")?;
    assert_eq!(part.indices, 0..3);
    assert_eq!(part.texture, Some(0));
    let image = triangle.textures().first().ok_or("expected a texture")?;
    assert_eq!(image.as_raw(), &[0, 255, 0, 255]);
    Ok(())
}

#[test]
#[ignore = "requires a native graphics adapter"]
fn native_gpu_viewport() -> Result<(), Box<dyn Error>> {
    let gpu = wgpu::Instance::default();
    let adapter = pollster::block_on(gpu.request_adapter(&Default::default()))?;
    eprintln!("Testing viewport on {}", adapter.get_info().name);
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))?;
    device.push_error_scope(wgpu::ErrorFilter::Validation);
    let mut renderer = SceneRenderer::new(&device, 8, 8)?;
    renderer.resize(&device, 128, 128);
    let camera = glam::camera::rh::proj::directx::perspective(0.85, 1.0, 0.1, 80.0)
        * glam::camera::rh::view::look_at_mat4(Vec3::new(1.7, 2.0, 3.0), Vec3::Y * 0.5, Vec3::Y);
    let image = readback(&mut renderer, &device, &queue, camera, &[cube()])?;
    let pixels = image.as_chunks::<4>().0.iter();
    assert!(pixels.clone().all(|pixel| pixel[3] == 255));
    assert!(
        pixels.clone().any(|pixel| pixel[0] > 180 && pixel[1] < 125),
        "expected a sunlit orange face"
    );
    assert!(
        pixels
            .clone()
            .any(|pixel| pixel[0] < 120 && pixel[1] > 220 && pixel[2] > 245),
        "expected a cyan selection edge"
    );

    let id = EntityUid::generate();
    let models = BTreeMap::from([(id, Arc::new(textured_triangle()?))]);
    let mut instance = cube();
    instance.shape = Shape::Mesh(id);
    instance.selected = false;
    instance.color = [1.; 3];
    device.push_error_scope(wgpu::ErrorFilter::Validation);
    renderer.sync_models(&device, &queue, &models)?;
    let handle = renderer
        .batches
        .get(&instance.shape)
        .ok_or("missing batch")?
        .mesh;
    renderer.sync_models(&device, &queue, &models)?;
    assert_eq!(renderer.meshes.get(handle)?.index_count, 3);
    let sun = Lighting {
        azimuth_degrees: 180.,
        elevation_degrees: 15.,
        ..Lighting::default()
    };
    renderer.set_lighting(sun);
    let image = readback(&mut renderer, &device, &queue, camera, &[instance])?;
    let center = 64 * 128 + 64;
    let lit = image.as_chunks::<4>().0[center];
    assert!(
        lit[0] < 10 && lit[1] > 235 && lit[2] < 10,
        "expected green GLB texture, got {lit:?}"
    );
    device.push_error_scope(wgpu::ErrorFilter::Validation);
    let override_id = EntityUid::generate();
    renderer.sync_images(
        &device,
        &queue,
        &BTreeMap::from([(override_id, (1, 1, vec![255, 0, 0, 255]))]),
    );
    instance.texture = Some(override_id);
    let custom = readback(&mut renderer, &device, &queue, camera, &[instance])?;
    let red = custom.as_chunks::<4>().0[center];
    assert!(
        red[0] > 235 && red[1] < 10 && red[2] < 10,
        "expected red material override, got {red:?}"
    );
    instance.texture = None;
    device.push_error_scope(wgpu::ErrorFilter::Validation);
    renderer.set_lighting(Lighting {
        illuminance_lux: 0.,
        ..sun
    });
    let image = readback(&mut renderer, &device, &queue, camera, &[instance])?;
    let ambient = image.as_chunks::<4>().0[center];
    assert!(
        ambient[1] < 195 && ambient[1] > 115,
        "expected ambient lighting, got {ambient:?}"
    );
    renderer.sync_models(&device, &queue, &BTreeMap::new())?;
    assert!(renderer.meshes.get(handle).is_err());
    assert!(matches!(
        renderer.prepare(&device, &queue, &[instance]),
        Err(RenderError::MissingModel)
    ));
    Ok(())
}

#[test]
#[ignore = "requires a native graphics adapter"]
fn native_gpu_character() -> Result<(), Box<dyn Error>> {
    let gpu = wgpu::Instance::default();
    let adapter = pollster::block_on(gpu.request_adapter(&Default::default()))?;
    eprintln!("Testing animated player on {}", adapter.get_info().name);
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))?;
    device.push_error_scope(wgpu::ErrorFilter::Validation);
    let mut renderer = SceneRenderer::new(&device, 128, 128)?;
    let camera = glam::camera::rh::proj::directx::perspective(0.75, 1., 0.1, 80.)
        * glam::camera::rh::view::look_at_mat4(Vec3::new(1.6, 1.2, 2.7), Vec3::Y * 0.875, Vec3::Y);
    let model = Model::character_from_glb(include_bytes!(
        "../../rengine_assets/tests/fixtures/trail-bot.glb"
    ))?;
    let mut instance = cube();
    let id = EntityUid::generate();
    instance.shape = Shape::Mesh(id);
    instance.transform.translation = [0., 0.875, 0.];
    instance.transform.scale = model.size();
    instance.selected = false;
    instance.color = [1.; 3];
    renderer.sync_models(&device, &queue, &BTreeMap::from([(id, Arc::new(model))]))?;
    let mut state = rengine_assets::Locomotion::default();
    renderer.animate(&queue, id, state)?;
    let mut previous = readback(&mut renderer, &device, &queue, camera, &[instance])?;
    for speed in [1.6, 4.2, 0.] {
        device.push_error_scope(wgpu::ErrorFilter::Validation);
        for _ in 0..14 {
            state.advance(1. / 60., speed, false);
        }
        renderer.animate(&queue, id, state)?;
        let current = readback(&mut renderer, &device, &queue, camera, &[instance])?;
        let changed = previous
            .as_chunks::<4>()
            .0
            .iter()
            .zip(current.as_chunks::<4>().0.iter())
            .filter(|(a, b)| a != b)
            .count();
        assert!(changed > 100, "only {changed} pixels changed");
        previous = current;
    }
    Ok(())
}

fn readback(
    renderer: &mut SceneRenderer,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    camera: Mat4,
    instances: &[Instance],
) -> Result<Vec<u8>, Box<dyn Error>> {
    let mut encoder = device.create_command_encoder(&Default::default());
    renderer.render(device, queue, &mut encoder, camera, instances, true)?;
    let output = renderer.view().texture();
    let row = output.width() * 4;
    let padded = row.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Viewport readback"),
        size: u64::from(padded) * u64::from(output.height()),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    encoder.copy_texture_to_buffer(
        output.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded),
                rows_per_image: None,
            },
        },
        output.size(),
    );
    queue.submit([encoder.finish()]);
    if let Some(error) = pollster::block_on(device.pop_error_scope()) {
        return Err(error.into());
    }
    let (tx, rx) = mpsc::channel();
    buffer
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |result| {
            let _ = tx.send(result);
        });
    device.poll(wgpu::PollType::Wait {
        submission_index: None,
        timeout: Some(Duration::from_secs(10)),
    })?;
    rx.recv_timeout(Duration::from_secs(1))??;
    let rows = buffer.slice(..).get_mapped_range();
    let rows = rows.chunks_exact(padded as usize);
    Ok(rows.flat_map(|r| &r[..row as usize]).copied().collect())
}
