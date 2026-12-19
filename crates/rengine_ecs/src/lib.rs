//! Standalone ECS simulation driven by the application's monotonic frame clock.

use std::{
    sync::{Arc, OnceLock},
    time::Duration,
};

pub use bevy_ecs::world::World;
use bevy_ecs::{
    error::BevyError,
    schedule::{IntoScheduleConfigs, IntoSystemSet, Schedule, ScheduleBuildError, ScheduleLabel},
    system::{Adapt, AdapterSystem, IntoSystem, RunSystemError, System},
};
use thiserror::Error;

/// Number of simulation steps per second.
pub const FIXED_HZ: u32 = 60;

/// Maximum elapsed time accepted from one frame, limiting catch-up to 15 steps.
pub const MAX_FRAME_DELTA: Duration = Duration::from_millis(250);

/// Schedule for fixed-step systems. Independent systems can run in parallel.
#[derive(ScheduleLabel, Debug, Clone, PartialEq, Eq, Hash)]
pub struct FixedUpdate;

/// Failures during schedule construction or execution.
#[derive(Debug, Error)]
pub enum SimulationError {
    /// The fixed schedule could not be built, for example due to a cycle.
    #[error("invalid fixed update schedule: {0}")]
    Schedule(#[from] ScheduleBuildError),
    /// A system failed and this simulation must be discarded.
    #[error("fixed update failed: {0}")]
    System(Arc<BevyError>),
}

// A worker can fail on any thread. Capture the first failure before Bevy
// dispatches it to the default panic handler, without a process-global flag.
#[derive(Clone, Default)]
struct StepGuard(Arc<OnceLock<Arc<BevyError>>>);

impl<S: System<In = (), Out = ()>> Adapt<S> for StepGuard {
    type In = ();
    type Out = ();

    fn adapt(
        &mut self,
        (): (),
        run: impl FnOnce(()) -> Result<(), RunSystemError>,
    ) -> Result<(), RunSystemError> {
        if self.0.get().is_none()
            && let Err(RunSystemError::Failed(error)) = run(())
        {
            let _ = self.0.set(Arc::new(error));
        }
        Ok(())
    }
}

/// Registers fixed systems with a shared, per-simulation error boundary.
pub struct FixedSystems {
    schedule: Schedule,
    guard: StepGuard,
}

impl FixedSystems {
    fn guarded<M, S: IntoSystem<(), (), M>>(
        &self,
        system: S,
    ) -> AdapterSystem<StepGuard, S::System> {
        let system = S::into_system(system);
        let name = system.name();
        AdapterSystem::new(self.guard.clone(), system, name)
    }

    /// Register a system that can run in parallel with independent systems.
    pub fn add_system<M>(&mut self, system: impl IntoSystem<(), (), M>) {
        self.schedule.add_systems(self.guarded(system));
    }

    /// Register a system that depends on an earlier system or set.
    pub fn add_system_after<M, P>(
        &mut self,
        system: impl IntoSystem<(), (), M>,
        predecessor: impl IntoSystemSet<P>,
    ) {
        self.schedule
            .add_systems(self.guarded(system).after(predecessor));
    }
}

/// Owns a world, its validated schedule, and the fractional progress of one step.
pub struct Simulation {
    world: World,
    systems: FixedSystems,
    scaled_time: Duration,
}

impl Simulation {
    /// Register systems and validate their ordering before entering the frame loop.
    pub fn new(
        mut world: World,
        configure: impl FnOnce(&mut FixedSystems),
    ) -> Result<Self, SimulationError> {
        // The multi_threaded feature enables Bevy's parallel executor on desktop.
        let mut systems = FixedSystems {
            schedule: Schedule::new(FixedUpdate),
            guard: StepGuard::default(),
        };
        configure(&mut systems);
        systems.schedule.initialize(&mut world)?;
        Ok(Self {
            world,
            systems,
            scaled_time: Duration::ZERO,
        })
    }

    /// Read the current simulation state.
    pub fn world(&self) -> &World {
        &self.world
    }

    /// Update entities and resources between steps.
    pub fn world_mut(&mut self) -> &mut World {
        &mut self.world
    }

    /// Run all due steps and return their count, retaining sub-step time.
    ///
    /// On failure, concurrent work may have changed the world. Discard this
    /// simulation and rebuild it from the last known good project snapshot.
    pub fn advance(&mut self, elapsed: Duration) -> Result<u32, SimulationError> {
        self.check_health()?;
        // Scale the input instead of rounding 1/60 s to an integer nanosecond.
        self.scaled_time += elapsed.min(MAX_FRAME_DELTA) * FIXED_HZ;
        let mut steps = 0;
        while self.scaled_time >= Duration::from_secs(1) {
            self.systems.schedule.run(&mut self.world);
            self.check_health()?;
            self.scaled_time -= Duration::from_secs(1);
            steps += 1;
        }
        Ok(steps)
    }

    fn check_health(&self) -> Result<(), SimulationError> {
        if let Some(error) = self.systems.guard.0.get() {
            return Err(SimulationError::System(Arc::clone(error)));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_ecs::prelude::{ResMut, Resource};

    #[derive(Resource)]
    struct Ticks(u32);

    fn count_step(mut ticks: ResMut<Ticks>) {
        ticks.0 += 1;
    }

    #[test]
    fn fixed_update_runs_sixty_times_across_one_second() -> Result<(), SimulationError> {
        let mut world = World::new();
        world.insert_resource(Ticks(0));
        let mut simulation = Simulation::new(world, |schedule| {
            schedule.add_system(count_step);
        })?;
        for _ in 0..100 {
            simulation.advance(Duration::from_millis(10))?;
        }
        let ticks = simulation.world().get_resource::<Ticks>();
        assert_eq!(ticks.map(|ticks| ticks.0), Some(60));
        Ok(())
    }

    #[test]
    fn stalled_frame_keeps_only_the_fractional_remainder() -> Result<(), SimulationError> {
        let mut simulation = Simulation::new(World::new(), |_| {})?;
        assert_eq!(simulation.advance(Duration::from_nanos(16_666_666))?, 0);
        assert_eq!(simulation.advance(Duration::MAX)?, 15);
        assert_eq!(simulation.advance(Duration::ZERO)?, 0);
        assert_eq!(simulation.advance(Duration::from_nanos(1))?, 1);
        Ok(())
    }

    #[test]
    fn cyclic_ordering_fails_during_construction() {
        fn first() {}
        fn second() {}
        let result = Simulation::new(World::new(), |schedule| {
            schedule.add_system_after(first, second);
            schedule.add_system_after(second, first);
        });
        assert!(result.is_err());
    }

    #[test]
    fn system_failure_stops_dependents_and_all_future_ticks() -> Result<(), SimulationError> {
        fn fail(mut ticks: ResMut<Ticks>) -> bevy_ecs::error::Result {
            ticks.0 += 1;
            Err("simulation failure".into())
        }
        let mut world = World::new();
        world.insert_resource(Ticks(0));
        let mut simulation = Simulation::new(world, |systems| {
            systems.add_system(fail);
            systems.add_system_after(count_step, fail);
        })?;
        for elapsed in [Duration::MAX, Duration::ZERO, MAX_FRAME_DELTA] {
            assert!(matches!(
                simulation.advance(elapsed),
                Err(SimulationError::System(_))
            ));
        }
        let ticks = simulation.world().get_resource::<Ticks>();
        assert_eq!(ticks.map(|ticks| ticks.0), Some(1));
        Ok(())
    }
}
