use std::{error::Error, sync::mpsc, time::Duration};

use super::*;

#[test]
fn shaders_validate_without_a_graphics_device() -> Result<(), Box<dyn Error>> {
    use wgpu::naga::{
        front::wgsl,
        valid::{Capabilities, ValidationFlags, Validator},
    };

    for source in [include_str!("scene.wgsl"), include_str!("outline.wgsl")] {
        let module = wgsl::parse_str(source)?;
        Validator::new(ValidationFlags::all(), Capabilities::empty()).validate(&module)?;
    }
    Ok(())
}

fn cube() -> Instance {
    Instance {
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
        Frame::new(Mat4::ZERO, &[], false),
        Err(RenderError::InvalidCamera)
    ));
    let mut invalid = cube();
    invalid.color[2] = f32::NAN;
    assert!(matches!(
        Frame::new(Mat4::IDENTITY, &[invalid], true),
        Err(RenderError::InvalidColor)
    ));
}

#[test]
fn shadow_bounds_follow_translated_objects() -> Result<(), RenderError> {
    let mut moved = cube();
    moved.transform.translation = [50.0, 17.0, -42.0];
    let frame = Frame::new(Mat4::IDENTITY, &[moved], true)?;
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
    let mut encoder = device.create_command_encoder(&Default::default());
    renderer.render(&device, &queue, &mut encoder, camera, &[cube()], true)?;
    let output = renderer.view().texture();
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Viewport readback"),
        size: 128 * 128 * 4,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    encoder.copy_texture_to_buffer(
        output.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(128 * 4),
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
    let image = buffer.slice(..).get_mapped_range();
    let pixels = image.as_chunks::<4>().0.iter();
    assert!(pixels.clone().all(|pixel| pixel[3] == 255));
    assert!(
        pixels.clone().any(|pixel| pixel[0] > 180 && pixel[1] < 125),
        "expected a sunlit orange face"
    );
    assert!(
        pixels
            .clone()
            .any(|pixel| pixel[0] < 120 && pixel[1] > 225 && pixel[2] > 155),
        "expected a mint selection edge"
    );
    Ok(())
}
