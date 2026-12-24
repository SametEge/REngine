//! What the end of the program means for the user, and what to do about it.

use std::{any::Any, fmt};

use rengine_render::RenderError;
use rengine_runtime::EditorError;

/// Reasons that need different advice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Cause {
    /// No usable graphics card, or its driver failed.
    Graphics,
    /// The computer or the graphics card has no more memory.
    Resources,
    /// Windows did not open a window.
    Window,
    /// A mistake in the editor.
    Internal,
    /// The editor is open but does not react to this start.
    #[cfg_attr(not(windows), allow(dead_code))]
    Silent,
}

impl From<&EditorError> for Cause {
    fn from(error: &EditorError) -> Self {
        match error {
            EditorError::Worker(_) | EditorError::Render(RenderError::Capacity) => Self::Resources,
            EditorError::EventLoop(_) | EditorError::Window(_) => Self::Window,
            EditorError::Scene(_)
            | EditorError::Assets(_)
            | EditorError::Simulation(_)
            | EditorError::Render(_) => Self::Internal,
            EditorError::Graphics(_) => Self::Graphics,
        }
    }
}

impl Cause {
    fn turkish(self) -> &'static str {
        match self {
            Self::Graphics => {
                "REngine durdu, çünkü ekran kartını kullanamadı. Kaydedilmiş projeleriniz güvende. \
                 Ekran kartı sürücünüzü güncelleyin, bilgisayarı yeniden başlatın ve tekrar deneyin. \
                 DirectX 12 veya Vulkan destekleyen bir ekran kartı gerekir."
            }
            Self::Resources => {
                "REngine durdu, çünkü bilgisayarda yeterli boş bellek kalmadı. Kaydedilmiş \
                 projeleriniz güvende. Başka programları kapatıp yeniden deneyin."
            }
            Self::Window => {
                "REngine penceresini açamadı. Kaydedilmiş projeleriniz güvende. Bilgisayarı \
                 yeniden başlatıp tekrar deneyin."
            }
            Self::Internal => {
                "REngine beklenmeyen bir hata yüzünden durdu. Kaydedilmiş projeleriniz güvende. \
                 Yeniden başlatın. Hata yine olursa en alttaki satırı bildirin."
            }
            Self::Silent => {
                "REngine zaten açık ama yanıt vermiyor. Biraz bekleyin veya açık pencereyi kapatıp \
                 yeniden başlatın."
            }
        }
    }

    fn english(self) -> &'static str {
        match self {
            Self::Graphics => {
                "REngine has stopped because it could not use the graphics card. Your saved \
                 projects are safe. Update your graphics driver, restart the computer and try \
                 again. The card has to support DirectX 12 or Vulkan."
            }
            Self::Resources => {
                "REngine has stopped because the computer has too little free memory. Your saved \
                 projects are safe. Close other programs and try again."
            }
            Self::Window => {
                "REngine could not open its window. Your saved projects are safe. Restart the \
                 computer and try again."
            }
            Self::Internal => {
                "REngine has stopped because of an unexpected error. Your saved projects are \
                 safe. Start it again. If this comes back, report the last line below."
            }
            Self::Silent => {
                "REngine is already open but does not answer. Wait a moment or close the open \
                 window, then start it again."
            }
        }
    }

    /// Both languages, because the preference may be the very file that could not be read.
    pub fn explain(self, reason: &dyn fmt::Display) -> String {
        format!("{}\n\n{}\n\n{reason}", self.turkish(), self.english())
    }
}

/// Text of a panic, if it carries one.
pub(crate) fn panic_text(payload: &(dyn Any + Send)) -> &str {
    payload
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| payload.downcast_ref::<&str>().copied())
        .unwrap_or("unexpected error")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io;

    const ALL: [Cause; 5] = [
        Cause::Graphics,
        Cause::Resources,
        Cause::Window,
        Cause::Internal,
        Cause::Silent,
    ];

    #[test]
    fn a_failure_is_explained_in_both_languages_with_its_reason() {
        for cause in ALL {
            let text = cause.explain(&"graphics adapter unavailable");
            let parts: Vec<_> = text.split("\n\n").collect();
            assert_eq!(parts.len(), 3, "{text}");
            assert_ne!(parts[0], parts[1]);
            assert_eq!(parts[2], "graphics adapter unavailable");
            assert!(!text.contains("  "), "{text}");
            // Nobody has lost work by a start that came second.
            let safe = cause != Cause::Silent;
            assert_eq!(parts[0].contains("projeleriniz güvende"), safe, "{text}");
            assert_eq!(parts[1].contains("projects are safe"), safe, "{text}");
        }
    }

    #[test]
    fn the_advice_fits_the_error() {
        let failed = io::Error::from(io::ErrorKind::OutOfMemory);
        for (error, cause) in [
            (EditorError::Worker(failed), Cause::Resources),
            (RenderError::Capacity.into(), Cause::Resources),
            (RenderError::InvalidCamera.into(), Cause::Internal),
            (EditorError::Graphics("no card".into()), Cause::Graphics),
        ] {
            assert_eq!(Cause::from(&error), cause, "{error}");
        }
        let advice = |cause: Cause| cause.explain(&"").contains("sürücünüzü güncelleyin");
        for cause in ALL {
            assert_eq!(advice(cause), cause == Cause::Graphics, "{cause:?}");
        }
    }

    #[test]
    fn a_panic_keeps_its_text() {
        assert_eq!(panic_text(&"fixed"), "fixed");
        assert_eq!(panic_text(&String::from("made")), "made");
        assert_eq!(panic_text(&7), "unexpected error");
    }
}
