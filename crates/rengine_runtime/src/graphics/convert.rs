//! The interface and the renderer do not know each other, so each has its own graphics types.

use rengine_render::{self as render, gpu};
use rengine_ui::graphics as ui;

pub(crate) fn api(api: gpu::Api) -> ui::Api {
    match api {
        gpu::Api::Vulkan => ui::Api::Vulkan,
        gpu::Api::Dx12 => ui::Api::Dx12,
        gpu::Api::Metal => ui::Api::Metal,
        gpu::Api::Gl => ui::Api::Gl,
    }
}

pub(crate) fn native_api(api: ui::Api) -> gpu::Api {
    match api {
        ui::Api::Vulkan => gpu::Api::Vulkan,
        ui::Api::Dx12 => gpu::Api::Dx12,
        ui::Api::Metal => gpu::Api::Metal,
        ui::Api::Gl => gpu::Api::Gl,
    }
}

pub(crate) fn card_id(card: &gpu::CardId) -> ui::CardId {
    ui::CardId {
        vendor: card.vendor,
        device: card.device,
        name: card.name.clone(),
    }
}

pub(crate) fn native_card_id(card: &ui::CardId) -> gpu::CardId {
    gpu::CardId {
        vendor: card.vendor,
        device: card.device,
        name: card.name.clone(),
    }
}

fn kind(kind: gpu::Kind) -> ui::Kind {
    match kind {
        gpu::Kind::Discrete => ui::Kind::Discrete,
        gpu::Kind::Integrated => ui::Kind::Integrated,
        gpu::Kind::Other => ui::Kind::Other,
        gpu::Kind::Software => ui::Kind::Software,
    }
}

fn support(used: gpu::Api, driver: &str, abilities: &gpu::Abilities) -> ui::Support {
    ui::Support {
        api: api(used),
        driver: driver.to_owned(),
        samples: abilities.samples.clone(),
        timing: abilities.timing,
        rays: abilities.rays,
    }
}

pub(crate) fn card(card: &gpu::Card) -> ui::Card {
    ui::Card {
        id: card_id(&card.id),
        kind: kind(card.kind),
        apis: (card.apis.iter())
            .map(|s| support(s.api, &s.driver, &s.abilities))
            .collect(),
    }
}

/// Describe an open device.
pub(crate) fn active(gpu: &gpu::Gpu) -> ui::Active {
    ui::Active {
        card: card_id(&gpu.card),
        kind: kind(gpu.kind),
        support: support(gpu.api, &gpu.driver, &gpu.abilities),
        quality: quality(gpu.renderer.quality()),
    }
}

pub(crate) fn quality(quality: render::Quality) -> ui::Quality {
    ui::Quality {
        scale: quality.scale,
        upscaler: match quality.upscaler {
            render::Upscaler::Bilinear => ui::Upscaler::Bilinear,
            render::Upscaler::Fsr1 => ui::Upscaler::Fsr1,
        },
        sharpness: quality.sharpness,
        samples: quality.samples,
        shadows: match quality.shadows {
            render::Shadows::Off => ui::Shadows::Off,
            render::Shadows::Low => ui::Shadows::Low,
            render::Shadows::Medium => ui::Shadows::Medium,
            render::Shadows::High => ui::Shadows::High,
        },
    }
}

pub(crate) fn native_quality(quality: ui::Quality) -> render::Quality {
    render::Quality {
        scale: quality.scale,
        upscaler: match quality.upscaler {
            ui::Upscaler::Bilinear => render::Upscaler::Bilinear,
            ui::Upscaler::Fsr1 => render::Upscaler::Fsr1,
        },
        sharpness: quality.sharpness,
        samples: quality.samples,
        shadows: match quality.shadows {
            ui::Shadows::Off => render::Shadows::Off,
            ui::Shadows::Low => render::Shadows::Low,
            ui::Shadows::Medium => render::Shadows::Medium,
            ui::Shadows::High => render::Shadows::High,
        },
    }
}

pub(crate) fn work(timing: render::Timing) -> ui::Work {
    ui::Work {
        shadows: timing.shadows,
        scene: timing.scene,
        finish: timing.finish,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_sides_agree_on_every_level_and_on_the_defaults() {
        for level in ui::Level::ALL {
            let there = native_quality(level.quality());
            assert_eq!(quality(there), level.quality());
        }
        // Without settings the editor draws the picture that it always drew.
        assert_eq!(
            native_quality(ui::Quality::default()),
            render::Quality::default()
        );
        assert_eq!(ui::SCALE, render::SCALE);
        for shadows in [ui::Shadows::Off, ui::Shadows::Low, ui::Shadows::High] {
            let wanted = ui::Quality {
                shadows,
                upscaler: ui::Upscaler::Bilinear,
                sharpness: 7,
                samples: 2,
                scale: 63,
            };
            assert_eq!(quality(native_quality(wanted)), wanted);
        }
    }

    #[test]
    fn interfaces_and_cards_survive_the_way_there_and_back() {
        for (there, label) in [
            (gpu::Api::Vulkan, "Vulkan"),
            (gpu::Api::Dx12, "Direct3D 12"),
            (gpu::Api::Metal, "Metal"),
            (gpu::Api::Gl, "OpenGL"),
        ] {
            assert_eq!(native_api(api(there)), there);
            assert_eq!((api(there).label(), there.label()), (label, label));
        }
        let id = ui::CardId {
            vendor: 0x10de,
            device: 0x2f04,
            name: "GeForce".into(),
        };
        assert_eq!(card_id(&native_card_id(&id)), id);
        let listed = card(&gpu::Card {
            id: native_card_id(&id),
            kind: gpu::Kind::Integrated,
            apis: vec![gpu::Support {
                api: gpu::Api::Dx12,
                driver: "1.2".into(),
                abilities: gpu::Abilities {
                    samples: vec![1, 4],
                    timing: true,
                    rays: false,
                },
            }],
        });
        assert_eq!((listed.id, listed.kind), (id, ui::Kind::Integrated));
        let expected = ui::Support {
            api: ui::Api::Dx12,
            driver: "1.2".into(),
            samples: vec![1, 4],
            timing: true,
            rays: false,
        };
        assert_eq!(listed.apis, [expected]);
    }
}
