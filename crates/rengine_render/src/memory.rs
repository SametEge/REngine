//! Memory on a graphics card: what this program occupies and, where the driver tells it
//! freely, what all programs occupy.

#[cfg(any(test, target_os = "linux"))]
use std::path::{Path, PathBuf};

#[cfg(all(feature = "meter", any(windows, target_os = "linux")))]
use nvml_wrapper::{Nvml, error::NvmlError};

use crate::gpu::CardId;

/// Bytes of the textures and buffers of this device. wgpu does not count them for every
/// interface.
pub fn allocated(device: &wgpu::Device) -> Option<u64> {
    let counters = device.get_internal_counters().hal;
    let bytes = counters.buffer_memory.read() + counters.texture_memory.read();
    u64::try_from(bytes).ok().filter(|&bytes| bytes > 0)
}

/// Memory on a graphics card in bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Usage {
    /// Occupied by all programs and the driver.
    pub used: u64,
    /// Size of the card's own memory.
    pub total: u64,
}

/// Reads the memory of one card. Opening and reading can take a while, so do both on a worker.
pub struct Meter(Source);

enum Source {
    /// NVIDIA's management library, a part of the driver.
    #[cfg(all(feature = "meter", any(windows, target_os = "linux")))]
    Nvidia { library: Box<Nvml>, index: u32 },
    /// Folder with the values of the open AMD driver.
    #[cfg(any(test, target_os = "linux"))]
    Files(PathBuf),
}

impl Meter {
    /// None if the driver of this card does not tell its memory. An NVIDIA card needs the
    /// feature `meter`.
    pub fn open(card: &CardId) -> Option<Self> {
        #[cfg(all(feature = "meter", any(windows, target_os = "linux")))]
        if card.vendor == NVIDIA
            && let Ok(Some(source)) = nvidia(card)
        {
            return Some(Self(source));
        }
        #[cfg(target_os = "linux")]
        if let Some(folder) = driver_folder(Path::new("/sys/class/drm"), card) {
            return Some(Self(Source::Files(folder)));
        }
        let _ = card;
        None
    }

    /// Current values, or none if the driver was stopped or replaced in the meantime.
    pub fn read(&self) -> Option<Usage> {
        // Without a known driver `Source` has no variants. A match on the value accepts that.
        match self.0 {
            #[cfg(all(feature = "meter", any(windows, target_os = "linux")))]
            Source::Nvidia { ref library, index } => {
                let memory = library.device_by_index(index).ok()?.memory_info().ok()?;
                Some(Usage {
                    used: memory.total.saturating_sub(memory.free),
                    total: memory.total,
                })
            }
            #[cfg(any(test, target_os = "linux"))]
            Source::Files(ref folder) => Some(Usage {
                used: number(&folder.join("mem_info_vram_used"))?,
                total: number(&folder.join("mem_info_vram_total"))?,
            }),
        }
    }
}

#[cfg(all(feature = "meter", any(windows, target_os = "linux")))]
const NVIDIA: u32 = 0x10de;

#[cfg(all(feature = "meter", any(windows, target_os = "linux")))]
fn nvidia(card: &CardId) -> Result<Option<Source>, NvmlError> {
    // A bare name would also be looked up in the folder of the program.
    #[cfg(windows)]
    let library = {
        let system = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
        let path = std::path::Path::new(&system).join(r"System32\nvml.dll");
        Box::new(Nvml::builder().lib_path(path.as_os_str()).init()?)
    };
    #[cfg(not(windows))]
    let library = Box::new(Nvml::init()?);
    for index in 0..library.device_count()? {
        let id = library.device_by_index(index)?.pci_info()?.pci_device_id;
        if id == card.device << 16 | card.vendor {
            return Ok(Some(Source::Nvidia { library, index }));
        }
    }
    Ok(None)
}

/// Folder of the card's driver below `/sys/class/drm`, if it tells its memory.
#[cfg(any(test, target_os = "linux"))]
fn driver_folder(root: &Path, card: &CardId) -> Option<PathBuf> {
    let id = |path: PathBuf| {
        let text = std::fs::read_to_string(path).ok()?;
        u32::from_str_radix(text.trim().trim_start_matches("0x"), 16).ok()
    };
    std::fs::read_dir(root)
        .ok()?
        .flatten()
        .map(|entry| entry.path().join("device"))
        .find(|folder| {
            id(folder.join("vendor")) == Some(card.vendor)
                && id(folder.join("device")) == Some(card.device)
                && number(&folder.join("mem_info_vram_total")).is_some_and(|total| total > 0)
        })
}

#[cfg(any(test, target_os = "linux"))]
fn number(path: &Path) -> Option<u64> {
    std::fs::read_to_string(path).ok()?.trim().parse().ok()
}

#[cfg(test)]
mod tests {
    use std::{error::Error, fs};

    use super::*;

    #[test]
    fn files_of_the_open_driver_are_found_by_the_numbers_of_the_card() -> Result<(), Box<dyn Error>>
    {
        let root = std::env::temp_dir().join(format!("rengine-sysfs-{}", std::process::id()));
        let card = |vendor, device| CardId {
            vendor,
            device,
            name: "Radeon".into(),
        };
        for (name, device, total) in [("card0", "0x2f04", ""), ("card1", "0x164e", "536870912")] {
            let folder = root.join(name).join("device");
            fs::create_dir_all(&folder)?;
            let vendor = if name == "card0" { "0x10de" } else { "0x1002" };
            fs::write(folder.join("vendor"), format!("{vendor}\n"))?;
            fs::write(folder.join("device"), format!("{device}\n"))?;
            if !total.is_empty() {
                fs::write(folder.join("mem_info_vram_total"), format!("{total}\n"))?;
                fs::write(folder.join("mem_info_vram_used"), "104857600\n")?;
            }
        }
        // A connector of the card has no such folder.
        fs::create_dir_all(root.join("card1-HDMI-A-1"))?;
        let meter = driver_folder(&root, &card(0x1002, 0x164e)).map(|f| Meter(Source::Files(f)));
        let usage = meter.as_ref().and_then(Meter::read);
        let silent = driver_folder(&root, &card(0x10de, 0x2f04));
        let absent = driver_folder(&root, &card(0x1002, 0x7550));
        fs::remove_dir_all(&root)?;
        assert_eq!(
            usage,
            Some(Usage {
                used: 104_857_600,
                total: 536_870_912,
            })
        );
        assert_eq!((silent, absent), (None, None));
        // The driver was unloaded.
        assert_eq!(meter.as_ref().and_then(Meter::read), None);
        Ok(())
    }

    #[test]
    fn a_card_of_nobody_has_no_meter() {
        assert!(Meter::open(&CardId::default()).is_none());
    }

    #[test]
    #[ignore = "requires a graphics card whose driver tells its memory"]
    fn the_driver_tells_the_memory_of_a_card() -> Result<(), Box<dyn Error>> {
        let mut told = 0;
        for card in crate::gpu::cards(&[]) {
            let usage = Meter::open(&card.id).and_then(|meter| meter.read());
            eprintln!("{}: {usage:?}", card.id.name);
            if let Some(usage) = usage {
                assert!(usage.used > 0 && usage.used < usage.total && usage.total > 1 << 28);
                told += 1;
            }
        }
        assert!(told > 0, "no driver tells its memory");
        Ok(())
    }
}
