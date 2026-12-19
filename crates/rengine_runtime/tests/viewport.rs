//! Verify that the renderer and the UI agree on concrete GPU types without opening a window.

use rengine_render::wgpu;
use rengine_ui::EditorUi;

#[test]
fn viewport_registration_accepts_the_renderers_device_and_texture_view() {
    fn check_signature<T>(_: fn(&mut EditorUi, &wgpu::Device, &wgpu::TextureView) -> T) {}
    check_signature(EditorUi::register_viewport);
    assert_eq!(
        rengine_render::VIEWPORT_FORMAT,
        wgpu::TextureFormat::Rgba8Unorm
    );
}
