//! GPU time of each render pass, read some frames later without waiting for the device.

use std::sync::mpsc;

/// Frames whose results can be on their way at once.
const SLOTS: usize = 4;
/// Passes of one frame that can be measured.
const PASSES: u32 = 6;
const SLOT_BYTES: u64 = PASSES as u64 * 2 * wgpu::QUERY_SIZE as u64;

/// Part of a frame that is measured separately.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stage {
    Shadows,
    Scene,
    Finish,
}

/// Milliseconds that the graphics card spent on the parts of one frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Timing {
    /// Sun shadow map. Zero when the previous one is still valid.
    pub shadows: f32,
    /// Lit objects, ground and sky.
    pub scene: f32,
    /// Upscaling, sharpening and the selection outline.
    pub finish: f32,
}

impl Timing {
    /// Time of all measured passes.
    pub fn total(&self) -> f32 {
        self.shadows + self.scene + self.finish
    }

    fn read(stages: &[Stage], ticks: &[u64], period: f32) -> Self {
        let mut timing = Self::default();
        for (stage, [start, end]) in stages.iter().zip(ticks.as_chunks::<2>().0) {
            // The counter can wrap around or restart after the device slept.
            let time = end.saturating_sub(*start) as f32 * period / 1e6;
            *match stage {
                Stage::Shadows => &mut timing.shadows,
                Stage::Scene => &mut timing.scene,
                Stage::Finish => &mut timing.finish,
            } += time;
        }
        timing
    }
}

enum State {
    Free,
    /// Copied by commands that the caller submits after recording.
    Recorded,
    Mapping(mpsc::Receiver<bool>),
}

struct Slot {
    buffer: wgpu::Buffer,
    stages: Vec<Stage>,
    state: State,
}

pub(super) struct Clock {
    queries: wgpu::QuerySet,
    resolved: wgpu::Buffer,
    slots: Vec<Slot>,
    /// Slot of the frame that is being recorded.
    current: Option<usize>,
    period: f32,
    latest: Option<Timing>,
}

impl Clock {
    /// None if the device cannot measure passes.
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Option<Self> {
        if !device.features().contains(wgpu::Features::TIMESTAMP_QUERY) {
            return None;
        }
        let buffer = |usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Pass times"),
                size: SLOT_BYTES,
                usage,
                mapped_at_creation: false,
            })
        };
        let slot = |_| Slot {
            buffer: buffer(wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ),
            stages: Vec::with_capacity(PASSES as usize),
            state: State::Free,
        };
        Some(Self {
            queries: device.create_query_set(&wgpu::QuerySetDescriptor {
                label: Some("Pass times"),
                ty: wgpu::QueryType::Timestamp,
                count: PASSES * 2,
            }),
            resolved: buffer(wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC),
            slots: (0..SLOTS).map(slot).collect(),
            current: None,
            period: queue.get_timestamp_period(),
            latest: None,
        })
    }

    pub fn latest(&self) -> Option<Timing> {
        self.latest
    }

    /// Collect finished measurements and choose a slot for the next frame.
    pub fn begin(&mut self) {
        for slot in &mut self.slots {
            match &slot.state {
                State::Free => {}
                State::Recorded => {
                    // The caller submitted these commands before it records another frame.
                    let (sender, receiver) = mpsc::channel();
                    slot.buffer
                        .slice(..)
                        .map_async(wgpu::MapMode::Read, move |result| {
                            let _ = sender.send(result.is_ok());
                        });
                    slot.state = State::Mapping(receiver);
                }
                State::Mapping(result) => match result.try_recv() {
                    Err(mpsc::TryRecvError::Empty) => {}
                    Ok(true) => {
                        let ticks: Vec<u64> =
                            bytemuck::pod_collect_to_vec(&slot.buffer.slice(..).get_mapped_range());
                        slot.buffer.unmap();
                        self.latest = Some(Timing::read(&slot.stages, &ticks, self.period));
                        slot.state = State::Free;
                    }
                    Ok(false) | Err(mpsc::TryRecvError::Disconnected) => slot.state = State::Free,
                },
            }
        }
        self.current = self
            .slots
            .iter()
            .position(|slot| matches!(slot.state, State::Free));
        if let Some(index) = self.current {
            self.slots[index].stages.clear();
        }
    }

    /// Queries around the next pass, or none if every slot is still in use.
    pub fn pass(&mut self, stage: Stage) -> Option<wgpu::RenderPassTimestampWrites<'_>> {
        let stages = &mut self.slots[self.current?].stages;
        let first = stages.len() as u32 * 2;
        if first >= PASSES * 2 {
            return None;
        }
        stages.push(stage);
        Some(wgpu::RenderPassTimestampWrites {
            query_set: &self.queries,
            beginning_of_pass_write_index: Some(first),
            end_of_pass_write_index: Some(first + 1),
        })
    }

    pub fn end(&mut self, encoder: &mut wgpu::CommandEncoder) {
        let Some(slot) = self.current.take().map(|index| &mut self.slots[index]) else {
            return;
        };
        let count = slot.stages.len() as u32 * 2;
        if count > 0 {
            encoder.resolve_query_set(&self.queries, 0..count, &self.resolved, 0);
            encoder.copy_buffer_to_buffer(&self.resolved, 0, &slot.buffer, 0, SLOT_BYTES);
            slot.state = State::Recorded;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passes_of_one_stage_are_added_and_a_restarted_counter_reads_as_zero() {
        let stages = [Stage::Scene, Stage::Finish, Stage::Finish, Stage::Shadows];
        let ticks = [
            1_000_000, 3_000_000, 3_000_000, 3_500_000, 4_000_000, 4_250_000, 9, 3, 0, 0,
        ];
        let timing = Timing::read(&stages, &ticks, 1.);
        assert_eq!(
            timing,
            Timing {
                shadows: 0.,
                scene: 2.,
                finish: 0.75,
            }
        );
        assert_eq!(timing.total(), 2.75);
    }
}
