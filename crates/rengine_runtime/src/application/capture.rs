//! Keep the OS cursor grab scoped to the focused editor window.
use std::{collections::HashMap, hash::Hash, sync::Arc};
use winit::{
    dpi::PhysicalPosition,
    event::WindowEvent,
    window::{CursorGrabMode, Window},
};

pub(super) trait Cursor {
    fn grab(&self, mode: CursorGrabMode) -> bool;
    fn visible(&self, on: bool);
}
impl Cursor for Window {
    fn grab(&self, mode: CursorGrabMode) -> bool {
        self.set_cursor_grab(mode).is_ok()
    }
    fn visible(&self, on: bool) {
        self.set_cursor_visible(on);
    }
}

pub(super) struct Capture<W: Cursor>(Option<Arc<W>>);
impl<W: Cursor> Default for Capture<W> {
    fn default() -> Self {
        Self(None)
    }
}
impl<W: Cursor> Capture<W> {
    pub fn active(&self) -> bool {
        self.0.is_some()
    }
    pub fn acquire(&mut self, window: &Arc<W>) -> bool {
        if self
            .0
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, window))
        {
            return true;
        }
        self.release();
        if !window.grab(CursorGrabMode::Locked) && !window.grab(CursorGrabMode::Confined) {
            window.visible(true);
            return false;
        }
        self.0 = Some(Arc::clone(window));
        window.visible(false);
        true
    }
    pub fn release(&mut self) {
        if let Some(window) = self.0.take() {
            window.grab(CursorGrabMode::None);
            window.visible(true);
        }
    }
}
impl<W: Cursor> Drop for Capture<W> {
    fn drop(&mut self) {
        self.release();
    }
}

/// Movement for the free camera, tracked per device while the cursor is captured.
///
/// Drawing tablets, virtual machines and remote desktops send the pointer position on
/// a fixed grid instead of a movement. The window library forwards both kinds unchanged.
pub(super) struct Motion<D>(HashMap<D, (f64, f64)>);
impl<D> Default for Motion<D> {
    fn default() -> Self {
        Self(HashMap::new())
    }
}
impl<D: Eq + Hash> Motion<D> {
    const GRID: f64 = 65535.;
    /// No physical mouse travels this far within one report.
    const POSITION: f64 = 4096.;

    pub fn clear(&mut self) {
        self.0.clear();
    }
    /// Movement of one raw sample. The first position of a device only sets its origin.
    pub fn relative(
        &mut self,
        device: D,
        (x, y): (f64, f64),
        screen: impl FnOnce() -> (f64, f64),
    ) -> Option<(f64, f64)> {
        let on_grid = [x, y].iter().all(|v| (0.0..=Self::GRID).contains(v));
        if !on_grid || (x.max(y) < Self::POSITION && !self.0.contains_key(&device)) {
            self.0.remove(&device);
            return (x.is_finite() && y.is_finite()).then_some((x, y));
        }
        let (from_x, from_y) = self.0.insert(device, (x, y))?;
        let (width, height) = screen();
        Some((
            (x - from_x) * width / Self::GRID,
            (y - from_y) * height / Self::GRID,
        ))
    }
}

/// Last place of the pointer inside the window.
///
/// The window library reports no move when the pointer comes back to the very same pixel,
/// for example after Alt+Tab. Without a position the interface would ignore the next click.
#[derive(Default)]
pub(super) struct Pointer(Option<PhysicalPosition<f64>>);
impl Pointer {
    /// The move to handle before `event`.
    pub fn missing_move(&mut self, event: &WindowEvent) -> Option<WindowEvent> {
        match *event {
            WindowEvent::CursorMoved { position, .. } => {
                self.0 = Some(position);
                None
            }
            WindowEvent::CursorEntered { device_id } => {
                let position = self.0?;
                Some(WindowEvent::CursorMoved {
                    device_id,
                    position,
                })
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use CursorGrabMode::{Confined, Locked, None as Released};
    use std::sync::Mutex;
    #[derive(Debug, PartialEq)]
    enum Call {
        Grab(CursorGrabMode),
        Show(bool),
    }
    use Call::*;
    struct Backend {
        supported: CursorGrabMode,
        calls: Mutex<Vec<Call>>,
    }
    impl Backend {
        fn window(supported: CursorGrabMode) -> Arc<Self> {
            Arc::new(Self {
                supported,
                calls: Mutex::default(),
            })
        }
        fn calls(&self) -> std::sync::MutexGuard<'_, Vec<Call>> {
            self.calls.lock().unwrap_or_else(|e| e.into_inner())
        }
    }
    impl Cursor for Backend {
        fn grab(&self, mode: CursorGrabMode) -> bool {
            self.calls().push(Grab(mode));
            mode == Released || self.supported == mode
        }
        fn visible(&self, on: bool) {
            self.calls().push(Show(on));
        }
    }
    #[test]
    fn lock_hide_release_and_restore_once_per_transition() {
        let w = Backend::window(Locked);
        let mut capture = Capture::default();
        assert!(capture.acquire(&w) && capture.acquire(&w));
        assert!(capture.active());
        capture.release();
        capture.release();
        assert!(!capture.active());
        assert_eq!(
            *w.calls(),
            [Grab(Locked), Show(false), Grab(Released), Show(true)]
        );
    }
    #[test]
    fn confined_fallback_restores_on_drop_and_failed_capture_stays_visible() {
        let w = Backend::window(Confined);
        {
            let mut c = Capture::default();
            assert!(c.acquire(&w));
        }
        assert_eq!(
            *w.calls(),
            [
                Grab(Locked),
                Grab(Confined),
                Show(false),
                Grab(Released),
                Show(true)
            ]
        );
        let failed = Backend::window(Released);
        let mut c = Capture::default();
        assert!(!c.acquire(&failed) && !c.active());
        assert_eq!(*failed.calls(), [Grab(Locked), Grab(Confined), Show(true)]);
    }

    #[test]
    fn a_pointer_that_returns_to_the_same_pixel_has_a_position_again() {
        let device_id = winit::event::DeviceId::dummy();
        let at = |x, y| WindowEvent::CursorMoved {
            device_id,
            position: PhysicalPosition::new(x, y),
        };
        let enter = WindowEvent::CursorEntered { device_id };
        let left = WindowEvent::CursorLeft { device_id };
        let mut pointer = Pointer::default();
        assert_eq!(pointer.missing_move(&enter), None);
        for event in [at(4., 9.), at(475., 113.), left] {
            assert_eq!(pointer.missing_move(&event), None);
        }
        assert_eq!(pointer.missing_move(&enter), Some(at(475., 113.)));
    }

    #[test]
    fn relative_counts_pass_through_and_positions_become_movement() {
        let (mouse, tablet) = (1, 2);
        let screen = || (1920., 1080.);
        let mut motion = Motion::default();
        for sample in [(3., -2.), (0., 0.), (-900., 1200.), (45., 7.)] {
            assert_eq!(motion.relative(mouse, sample, screen), Some(sample));
        }
        // The old behavior added a full screen position to the camera angle.
        assert_eq!(motion.relative(tablet, (32768., 30000.), screen), None);
        let step = 65535. / 1920.;
        let moved = motion.relative(tablet, (32768. + 10. * step, 30000.), screen);
        assert!(moved.is_some_and(|(x, y)| (x - 10.).abs() < 1e-6 && y == 0.));
        // Resting still or reaching the corner keeps the device on the grid.
        assert_eq!(
            motion.relative(tablet, (32768. + 10. * step, 30000.), screen),
            Some((0., 0.))
        );
        let corner = motion.relative(tablet, (0., 0.), screen);
        assert!(corner.is_some_and(|(x, y)| (-971.0..-969.0).contains(&x) && y < -494.));
        // A second device is unaffected.
        assert_eq!(motion.relative(mouse, (5., 6.), screen), Some((5., 6.)));
        motion.clear();
        assert_eq!(motion.relative(tablet, (40000., 9.), screen), None);
        assert_eq!(motion.relative(mouse, (f64::NAN, 1.), screen), None);
    }
}
