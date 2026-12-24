//! Graphics settings: which card draws, how the picture looks and what that costs.
//!
//! The controller fills [`View`] before a pass and obeys the [`Command`] after it. Every
//! change applies at once, so that the measured numbers answer each click.

use serde::{Deserialize, Serialize};

use crate::Notice;

mod meter;
mod page;
pub(crate) use meter::overlay;

/// Smallest and largest share of the viewport's width and height that the scene is drawn at.
pub const SCALE: std::ops::RangeInclusive<u8> = 50..=100;
/// Frame limits on offer, in frames per second.
pub const LIMITS: [u16; 5] = [30, 60, 120, 144, 240];
/// Samples per pixel on offer for smooth edges. Every card supports 1 and 4.
pub const SAMPLES: [u32; 4] = [1, 2, 4, 8];

/// Interface between the editor and the driver of a card.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Api {
    /// Windows and Linux.
    Vulkan,
    /// Windows.
    Dx12,
    /// macOS.
    Metal,
    /// Older computers. The system decides which card it uses.
    Gl,
}

impl Api {
    /// Name of the interface in every language.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Vulkan => "Vulkan",
            Self::Dx12 => "Direct3D 12",
            Self::Metal => "Metal",
            Self::Gl => "OpenGL",
        }
    }
}

/// Identity of a card across interfaces and restarts.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CardId {
    /// PCI vendor, or zero if the driver does not tell.
    pub vendor: u32,
    /// PCI device, or zero if the driver does not tell.
    pub device: u32,
    /// Name reported by the driver.
    pub name: String,
}

impl CardId {
    /// Compare PCI numbers and use the name only for drivers without them.
    pub fn matches(&self, other: &Self) -> bool {
        if self.device != 0 && other.device != 0 {
            (self.vendor, self.device) == (other.vendor, other.device)
        } else {
            self.name == other.name
        }
    }
}

/// What a card is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    /// A separate card with its own memory.
    Discrete,
    /// Part of the processor, sharing its memory.
    Integrated,
    /// Provided by a virtual machine or unknown.
    #[default]
    Other,
    /// Drawing on the processor. Correct, but slow.
    Software,
}

/// One interface that a card can be used with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Support {
    /// The interface.
    pub api: Api,
    /// Version text of the driver, possibly empty.
    pub driver: String,
    /// Values of [`Quality::samples`] that it supports, ascending.
    pub samples: Vec<u32>,
    /// The work of the card can be measured.
    pub timing: bool,
    /// The driver offers ray tracing. REngine does not use it.
    pub rays: bool,
}

/// A graphics card of this computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Card {
    /// Identity for the settings.
    pub id: CardId,
    /// What the card is.
    pub kind: Kind,
    /// Interfaces that its driver offers. Never empty.
    pub apis: Vec<Support>,
}

/// The device that draws at the moment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Active {
    /// Card in use.
    pub card: CardId,
    /// What the card is.
    pub kind: Kind,
    /// Interface in use.
    pub support: Support,
    /// Quality in use. It is lower than the wish where the card has a limit.
    pub quality: Quality,
}

/// Resolution of the sun's shadows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Shadows {
    /// No sun shadows.
    Off,
    /// 1024 texels per side.
    Low,
    /// 2048 texels per side.
    #[default]
    Medium,
    /// 4096 texels per side.
    High,
}

/// How a smaller scene picture is enlarged to the size of the viewport.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Upscaler {
    /// Plain bilinear filtering.
    Bilinear,
    /// AMD FidelityFX Super Resolution 1 with sharpening.
    #[default]
    Fsr1,
}

/// Settings that trade picture quality for speed and memory.
///
/// The default draws the picture of the versions without graphics settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Quality {
    /// Percentage of the viewport's width and height that the scene is drawn at.
    pub scale: u8,
    /// Filter for a scale below 100.
    pub upscaler: Upscaler,
    /// Strength of the sharpening after [`Upscaler::Fsr1`] as a percentage.
    pub sharpness: u8,
    /// Samples per pixel along edges, one of [`SAMPLES`].
    pub samples: u32,
    /// Sun shadows.
    pub shadows: Shadows,
}

impl Default for Quality {
    fn default() -> Self {
        Self {
            scale: 100,
            upscaler: Upscaler::default(),
            sharpness: 90,
            samples: 4,
            shadows: Shadows::default(),
        }
    }
}

impl Quality {
    /// The nearest settings within the offered ranges for a device with these sample counts.
    #[must_use]
    pub fn fit(self, samples: &[u32]) -> Self {
        Self {
            scale: self.scale.clamp(*SCALE.start(), *SCALE.end()),
            sharpness: self.sharpness.min(100),
            samples: SAMPLES
                .into_iter()
                .filter(|count| *count <= self.samples && samples.contains(count))
                .max()
                .unwrap_or(1),
            ..self
        }
    }
}

/// A named bundle of the options in [`Quality`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    /// For slow cards and for drawing on the processor.
    Low,
    /// A lighter picture for cards that share the processor's memory.
    Medium,
    /// Full resolution, the picture of the versions without graphics settings.
    #[default]
    High,
    /// Finest edges and shadows.
    Ultra,
}

impl Level {
    /// The cheapest one first.
    pub const ALL: [Self; 4] = [Self::Low, Self::Medium, Self::High, Self::Ultra];

    /// Options of this level. Pass them through [`Quality::fit`] for a device.
    pub fn quality(self) -> Quality {
        let (scale, samples, shadows) = match self {
            Self::Low => (59, 4, Shadows::Low),
            Self::Medium => (77, 4, Shadows::Medium),
            Self::High => (100, 4, Shadows::Medium),
            Self::Ultra => (100, 8, Shadows::High),
        };
        // FSR 1 costs more time than the missing pixels save. With it Medium was slower than
        // High on every card that was measured.
        let upscaler = if scale < *SCALE.end() {
            Upscaler::Bilinear
        } else {
            Upscaler::default()
        };
        Quality {
            scale,
            upscaler,
            samples,
            shadows,
            ..Quality::default()
        }
    }

    /// The level that draws the same picture on a device with these sample counts.
    pub fn of(quality: Quality, samples: &[u32]) -> Option<Self> {
        let drawn = |quality: Quality| {
            let mut quality = quality.fit(samples);
            // Nothing is enlarged at full resolution, and only one method sharpens.
            if quality.scale == *SCALE.end() {
                quality.upscaler = Upscaler::default();
            }
            if quality.scale == *SCALE.end() || quality.upscaler == Upscaler::Bilinear {
                quality.sharpness = Quality::default().sharpness;
            }
            quality
        };
        Self::ALL
            .into_iter()
            .find(|level| drawn(level.quality()) == drawn(quality))
    }
}

/// What this computer shall draw with. This is the part that is saved.
///
/// Unknown fields are ignored, because the file may come from a newer version.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Card, or none for the fastest one.
    pub card: Option<CardId>,
    /// Interface, or none for the preferred one of the platform.
    pub api: Option<Api>,
    /// Look of the scene.
    pub quality: Quality,
    /// Most frames per second, or none without a limit.
    pub limit: Option<u16>,
    /// Wait for the screen before showing the next picture.
    pub vsync: bool,
    /// Show the measured numbers in the viewport.
    pub overlay: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            card: None,
            api: None,
            quality: Quality::default(),
            limit: Some(60),
            vsync: true,
            overlay: false,
        }
    }
}

impl Settings {
    /// Bring values of a damaged or edited file back into the offered ranges.
    #[must_use]
    pub fn repaired(self) -> Self {
        Self {
            quality: self.quality.fit(&SAMPLES),
            limit: self.limit.map(|fps| fps.clamp(LIMITS[0], 1000)),
            ..self
        }
    }
}

/// Milliseconds that the graphics card worked on the scene of one frame. The panels around it
/// are not part of them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Work {
    /// Sun shadows. Zero while the last ones are still valid.
    pub shadows: f32,
    /// Objects, ground and sky.
    pub scene: f32,
    /// Enlarging, sharpening and the outline of the selection.
    pub finish: f32,
}

impl Work {
    /// All parts together.
    pub fn total(&self) -> f32 {
        self.shadows + self.scene + self.finish
    }
}

/// Memory on the graphics card in bytes. Leave out whatever nothing reliable tells.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Memory {
    /// Occupied by REngine alone.
    pub used: Option<u64>,
    /// Occupied by all programs together.
    pub all: Option<u64>,
    /// Size of the card's own memory.
    pub total: Option<u64>,
}

/// Numbers of the last second. Leave out whatever cannot be measured.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Numbers {
    /// Pictures that were measured. Without one the other numbers are not shown.
    pub frames: u32,
    /// Pictures per second.
    pub fps: f32,
    /// Average milliseconds from one picture to the next.
    pub frame: f32,
    /// Milliseconds that 99 of 100 frames stay below.
    pub slow: f32,
    /// Milliseconds that the processor worked on a frame, without waiting for the screen.
    pub processor: Option<f32>,
    /// Work of the graphics card on the scene.
    pub work: Option<Work>,
    /// Pixels that the scene is drawn at right now, not one second ago.
    pub inner: [u32; 2],
    /// Pixels of the viewport right now.
    pub outer: [u32; 2],
    /// Milliseconds of up to 120 frames, the oldest first.
    pub recent: Vec<f32>,
}

/// State of the graphics for one UI pass.
#[derive(Clone, Debug, Default)]
pub struct View {
    /// Wanted settings, saved or about to be saved.
    pub settings: Settings,
    /// Level that suits this computer. [`Command::Reset`] returns to it.
    pub suggested: Level,
    /// Cards of this computer, or none while a worker still looks for them.
    pub cards: Option<Vec<Card>>,
    /// The device in use, or none before the first one. It can differ from the settings,
    /// which is how a person learns that the wanted card or interface did not start.
    pub active: Option<Active>,
    /// Another device is starting.
    pub busy: bool,
    /// The panels are there, but no device draws the scene yet.
    pub waiting: Option<Waiting>,
    /// Why the wanted card or interface is not in use, in the words of its driver.
    pub reason: Option<String>,
    /// Interfaces that REngine avoids because a start with them did not finish. Choosing one
    /// tries it again.
    pub skipped: Vec<Api>,
    /// Seconds until the previous card and interface return on their own. Only after a change
    /// that worked, because the person may not be able to see the result.
    pub trial: Option<u8>,
    /// Pictures per second of the screen that shows the window.
    pub screen: Option<u32>,
    /// Latest numbers, or none before the first second.
    pub numbers: Option<Numbers>,
    /// Memory on the graphics card, or none if it cannot be read.
    pub memory: Option<Memory>,
    /// Feedback, for example that the settings could not be saved.
    pub notice: Option<Notice>,
}

/// Why the scene cannot be seen yet, although the panels can.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Waiting {
    /// The graphics card starts.
    Opening,
    /// The card works for another program first.
    Busy,
    /// No card could draw. The next attempt follows.
    Failed,
}

impl Waiting {
    /// Tell a person what to expect in place of the scene.
    pub fn text(self) -> &'static str {
        use crate::locale::tr;
        match self {
            Self::Opening => tr(
                "The 3D view opens as soon as the graphics card is ready.",
                "3B görünüm, ekran kartı hazır olunca açılır.",
            ),
            Self::Busy => tr(
                "The graphics card is busy, probably with another program. The 3D view opens as soon as the card has time. You can already use everything else.",
                "Ekran kartı büyük olasılıkla başka bir programla meşgul. 3B görünüm, kart boşalınca açılır. Diğer her şeyi şimdiden kullanabilirsiniz.",
            ),
            Self::Failed => tr(
                "No graphics card can draw the 3D view right now. REngine keeps trying. You can save your project.",
                "Şu anda hiçbir ekran kartı 3B görünümü çizemiyor. REngine denemeyi sürdürüyor. Projenizi kaydedebilirsiniz.",
            ),
        }
    }
}

/// What a person wants to change.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    /// Use these settings now and remember them. Another card or interface starts a new
    /// device, everything else applies to the running one.
    Apply(Settings),
    /// The picture of the new card or interface is fine.
    Keep,
    /// Return to the card and interface before the trial.
    Back,
    /// Return to the suggested level and to the defaults of everything else.
    Reset,
    /// Look for graphics cards. The page sends it by itself while [`View::cards`] is unknown.
    Search,
}

/// Input that the controller did not take yet.
#[derive(Default)]
pub(crate) struct State {
    pub(crate) command: Option<Command>,
    /// Values under the pointer while a slider is dragged.
    scale: Option<u8>,
    sharpness: Option<u8>,
}

impl crate::Panels {
    /// Consume the wish of the person once after layout.
    pub fn take_graphics_command(&mut self) -> Option<Command> {
        self.graphics.command.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn older_and_newer_files_open_with_defaults_for_the_rest() -> serde_json::Result<()> {
        assert_eq!(serde_json::from_str::<Settings>("{}")?, Settings::default());
        let older: Settings = serde_json::from_str(
            r#"{ "api": "dx12", "quality": { "scale": 77, "shadows": "low" }, "limit": null }"#,
        )?;
        assert_eq!(older.api, Some(Api::Dx12));
        assert_eq!(older.limit, None);
        assert!(older.vsync && !older.overlay);
        let expected = Quality {
            scale: 77,
            shadows: Shadows::Low,
            ..Quality::default()
        };
        assert_eq!(older.quality, expected);
        let newer = r#"{ "card": { "name": "Card", "slot": 2 }, "rays": true, "limit": 120 }"#;
        let newer: Settings = serde_json::from_str(newer)?;
        assert_eq!(newer.card.map(|card| card.name).as_deref(), Some("Card"));
        assert_eq!(newer.limit, Some(120));
        Ok(())
    }

    #[test]
    fn a_level_with_fewer_pixels_enlarges_them_the_cheap_way() {
        for level in Level::ALL {
            let quality = level.quality();
            let cheap = quality.upscaler == Upscaler::Bilinear;
            assert_eq!(cheap, quality.scale < *SCALE.end(), "{level:?}");
        }
        // The sharper way draws another picture, so the page does not call it Medium.
        let sharp = Quality {
            upscaler: Upscaler::Fsr1,
            ..Level::Medium.quality()
        };
        assert_eq!(Level::of(sharp, &SAMPLES), None);
    }

    #[test]
    fn saved_settings_return_unchanged() -> serde_json::Result<()> {
        let settings = Settings {
            card: Some(CardId {
                vendor: 0x10de,
                device: 0x2f04,
                name: "NVIDIA GeForce RTX 5070".into(),
            }),
            api: Some(Api::Vulkan),
            quality: Level::Low.quality(),
            limit: None,
            vsync: false,
            overlay: true,
        };
        let text = serde_json::to_string(&settings)?;
        assert_eq!(serde_json::from_str::<Settings>(&text)?, settings);
        assert_eq!(settings.clone().repaired(), settings);
        Ok(())
    }

    #[test]
    fn values_outside_the_offer_are_brought_back() -> serde_json::Result<()> {
        let damaged: Settings = serde_json::from_str(
            r#"{ "quality": { "scale": 3, "sharpness": 255, "samples": 7 }, "limit": 0 }"#,
        )?;
        let repaired = damaged.repaired();
        assert_eq!(repaired.quality.scale, 50);
        assert_eq!(repaired.quality.sharpness, 100);
        assert_eq!(repaired.quality.samples, 4);
        assert_eq!(repaired.limit, Some(30));
        let none: Settings = serde_json::from_str(r#"{ "quality": { "samples": 0 } }"#)?;
        assert_eq!(none.repaired().quality.samples, 1);
        Ok(())
    }

    #[test]
    fn levels_are_recognized_by_the_picture_they_draw() {
        for level in Level::ALL {
            assert_eq!(Level::of(level.quality(), &SAMPLES), Some(level));
        }
        assert_eq!(Level::High.quality(), Quality::default());
        // Eight samples are the only difference that a card can take away from a level.
        let modest = [1, 4];
        assert_eq!(
            Level::of(Level::Ultra.quality(), &modest),
            Some(Level::Ultra)
        );
        assert_eq!(Level::Ultra.quality().fit(&modest).samples, 4);
        let unused = Quality {
            upscaler: Upscaler::Bilinear,
            sharpness: 10,
            ..Level::High.quality()
        };
        assert_eq!(Level::of(unused, &SAMPLES), Some(Level::High));
        // The simple way of enlarging does not sharpen.
        let softer = Quality {
            sharpness: 10,
            ..Level::Medium.quality()
        };
        assert_eq!(Level::of(softer, &SAMPLES), Some(Level::Medium));
        let own = Quality {
            shadows: Shadows::Off,
            ..Level::High.quality()
        };
        assert_eq!(Level::of(own, &SAMPLES), None);
    }

    #[test]
    fn cards_are_told_apart_by_number_before_name() {
        let card = |device, name: &str| CardId {
            vendor: 0x10de,
            device,
            name: name.into(),
        };
        assert!(card(1, "Card/PCIe/SSE2").matches(&card(1, "Card")));
        assert!(!card(1, "Card").matches(&card(2, "Card")));
        assert!(card(0, "Card").matches(&card(2, "Card")));
        assert!(!card(0, "Card").matches(&card(2, "Other")));
    }
}
