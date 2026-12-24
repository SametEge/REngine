//! A scripted player that tries a scene with the real rules before people do.
//!
//! It only sends the same clicks and keys as a person. A route that it finds therefore works
//! in the exported game, while a missing route is a hint and not a proof.

use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    time::Duration,
};

use glam::Vec3;
use rengine_core::{EntityUid, Gameplay, ProjectSnapshot, Transform};
use rengine_ecs::{FIXED_HZ, SimulationError};
use serde::{Deserialize, Serialize};

use crate::{Game, View};

const TICK: Duration = Duration::from_nanos(1_000_000_000_u64.div_ceil(FIXED_HZ as u64));
/// Free ground around the goals of a scene without a floor.
const MARGIN: f32 = 12.;
const MAX_CELLS: usize = 200_000;
/// Space that a route keeps to every side. A walking player moves twice as far in one tick,
/// so nobody can aim much better than this.
const ROOM: f32 = 0.03;
/// Longest attempt in game time, ten minutes.
const MAX_TICKS: u32 = 10 * 60 * FIXED_HZ;

/// How an attempt ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// Every point was collected and the round was won.
    Finished,
    /// Some points or the finish were out of reach.
    Unfinished,
    /// There is a player, but nothing to collect and no finish.
    Goalless,
    /// The imported character walks.
    Walks,
    /// The imported character cannot leave its place.
    Stuck,
    /// The scene has nobody to control.
    Nobody,
    /// The attempt was stopped before it had a result.
    Stopped,
}

/// Result of one attempt.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Trial {
    /// How it ended.
    pub outcome: Outcome,
    /// Collected points.
    pub score: u32,
    /// Points in the scene.
    pub goal: u32,
    /// Length of the attempt in game time.
    pub seconds: u32,
    /// Collectibles or the finish without a known route.
    pub missed: Vec<EntityUid>,
}

/// Play a scene from its start. `stop` ends a long search early.
pub fn run(
    game: Game,
    scene: &ProjectSnapshot,
    stop: impl Fn() -> bool,
) -> Result<Trial, SimulationError> {
    let mut walker = Walker {
        game,
        view: View {
            yaw: 0.,
            ..View::course()
        },
        ticks: 0,
        blocked: BTreeSet::new(),
        stop: &stop,
    };
    let (outcome, missed) = if walker.game.round().is_some() {
        walker.course(scene)?
    } else if walker.game.player().is_some() {
        (walker.character()?, vec![])
    } else {
        // The animated parts of a scene without a player still have to run.
        for _ in 0..FIXED_HZ {
            walker.tick(Vec3::ZERO)?;
        }
        (Outcome::Nobody, vec![])
    };
    let (score, goal) = walker
        .game
        .round()
        .map_or((0, 0), |round| (round.score, round.goal));
    Ok(Trial {
        outcome,
        score,
        goal,
        seconds: walker.ticks.div_ceil(FIXED_HZ),
        missed,
    })
}

/// Steps along both axes from the start of a search.
type Cell = (i32, i32);

/// Roles and places of the objects that are still to be reached.
type Goals = BTreeMap<EntityUid, (Gameplay, Transform)>;

enum Search {
    /// Places to walk to, one after the other.
    Route(Vec<Vec3>),
    Nothing,
    Stopped,
}

struct Walker<'a> {
    game: Game,
    view: View,
    ticks: u32,
    /// Steps that looked free but stopped the player, as rounded positions.
    blocked: BTreeSet<[i32; 4]>,
    stop: &'a dyn Fn() -> bool,
}

impl Walker<'_> {
    fn tick(&mut self, direction: Vec3) -> Result<(), SimulationError> {
        self.ticks += 1;
        self.game.advance(TICK, direction, &self.view)
    }

    fn position(&self) -> Vec3 {
        self.game.round().map_or(Vec3::ZERO, |r| r.position)
    }

    fn character(&mut self) -> Result<Outcome, SimulationError> {
        let place = |game: &Game| game.player().map_or(Vec3::ZERO, |p| p.position);
        let start = place(&self.game);
        for direction in [Vec3::Z, Vec3::X, Vec3::NEG_Z, Vec3::NEG_X] {
            for _ in 0..FIXED_HZ {
                self.tick(direction)?;
                let offset = (place(&self.game) - start) * Vec3::new(1., 0., 1.);
                if offset.length() > 0.5 {
                    return Ok(Outcome::Walks);
                }
            }
        }
        Ok(Outcome::Stuck)
    }

    fn course(
        &mut self,
        scene: &ProjectSnapshot,
    ) -> Result<(Outcome, Vec<EntityUid>), SimulationError> {
        let mut coins = Goals::new();
        let mut finish = Goals::new();
        for (&id, data) in scene.entities() {
            let Some(role) = data.gameplay.filter(|_| !data.components.hidden) else {
                continue;
            };
            match role {
                Gameplay::Collectible { points: Some(_) } => {
                    coins.insert(id, (role, data.transform));
                }
                Gameplay::Finish => {
                    finish.insert(id, (role, data.transform));
                }
                _ => {}
            }
        }
        if coins.is_empty() && finish.is_empty() {
            return Ok((Outcome::Goalless, vec![]));
        }
        let limits = self.limits(scene, coins.values().chain(finish.values()));
        for targets in [&mut coins, &mut finish] {
            loop {
                let left: BTreeSet<_> = self.game.objects().map(|(id, _)| id).collect();
                targets.retain(|id, _| left.contains(id));
                if targets.is_empty() || self.done() {
                    break;
                }
                if self.ticks > MAX_TICKS || (self.stop)() {
                    return Ok((Outcome::Stopped, vec![]));
                }
                match self.find(targets, limits) {
                    Search::Route(places) => self.walk(&places)?,
                    Search::Nothing => {
                        return Ok((Outcome::Unfinished, targets.keys().copied().collect()));
                    }
                    Search::Stopped => return Ok((Outcome::Stopped, vec![])),
                }
            }
        }
        let outcome = if self.game.round().is_some_and(|r| r.finished) {
            Outcome::Finished
        } else {
            Outcome::Unfinished
        };
        Ok((outcome, vec![]))
    }

    fn done(&self) -> bool {
        self.game.round().is_none_or(|r| r.finished)
    }

    /// Box that a search may use, so that an endless plain does not count as a route.
    fn limits<'b>(
        &self,
        scene: &ProjectSnapshot,
        goals: impl Iterator<Item = &'b (Gameplay, Transform)>,
    ) -> [Vec3; 2] {
        let start = self.position();
        let mut low = start;
        let mut high = start;
        for t in goals
            .map(|(_, t)| t)
            .chain(scene.entities().values().filter_map(|d| {
                (!d.components.hidden && !d.components.marker()).then_some(&d.transform)
            }))
        {
            let center = Vec3::from(t.translation);
            let half = crate::half_size(t);
            low = low.min(center - half);
            high = high.max(center + half);
        }
        [low - Vec3::splat(MARGIN), high + Vec3::splat(MARGIN)]
    }

    fn edge(from: Vec3, to: Vec3) -> [i32; 4] {
        [from.x, from.z, to.x, to.z].map(|v| (v * 1000.).round() as i32)
    }

    /// Way to the nearest goal. A narrow passage can lie between the places of a coarse grid,
    /// so the grid gets finer before the goals count as out of reach.
    fn find(&self, targets: &Goals, limits: [Vec3; 2]) -> Search {
        let coarse = self
            .game
            .round()
            .map_or(0.5, |round| round.radius.clamp(0.1, 0.5));
        let mut found = self.search(targets, limits, coarse);
        for part in [0.5, 0.25, 0.125] {
            if !matches!(found, Search::Nothing) {
                break;
            }
            found = match self.search(targets, limits, coarse * part) {
                // The first answer still holds when a closer look takes too long.
                Search::Stopped => return Search::Nothing,
                found => found,
            };
        }
        found
    }

    /// Shortest route on a grid that starts exactly where the player stands.
    fn search(&self, targets: &Goals, [low, high]: [Vec3; 2], size: f32) -> Search {
        let origin = self.position();
        let Some(round) = self.game.round() else {
            return Search::Nothing;
        };
        let place = |(x, z): Cell| origin + Vec3::new(x as f32, 0., z as f32) * size;
        let mut from: BTreeMap<Cell, Cell> = BTreeMap::from([((0, 0), (0, 0))]);
        let mut queue = VecDeque::from([(0, 0)]);
        let mut seen = 0_usize;
        while let Some(cell) = queue.pop_front() {
            seen += 1;
            if seen > MAX_CELLS || seen.is_multiple_of(256) && (self.stop)() {
                return Search::Stopped;
            }
            let here = place(cell);
            // A single exact point of contact is no goal for a person.
            let reached = |(role, t): &(Gameplay, Transform)| {
                [Vec3::X, Vec3::NEG_X, Vec3::Z, Vec3::NEG_Z]
                    .into_iter()
                    .all(|side| round.touches(here + side * ROOM, *role, t))
            };
            if targets.values().any(reached) {
                let mut route = vec![];
                let mut step = cell;
                while step != (0, 0) {
                    route.push(place(step));
                    step = from[&step];
                }
                route.reverse();
                return Search::Route(route);
            }
            for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let next = (cell.0 + dx, cell.1 + dz);
                let there = place(next);
                if from.contains_key(&next)
                    || there.x < low.x
                    || there.z < low.z
                    || there.x > high.x
                    || there.z > high.z
                    || self.blocked.contains(&Self::edge(here, there))
                    || !self.game.passes(here, there, ROOM)
                {
                    continue;
                }
                from.insert(next, cell);
                queue.push_back(next);
            }
        }
        Search::Nothing
    }

    /// Click from place to place. A step that ends elsewhere is remembered as blocked.
    fn walk(&mut self, places: &[Vec3]) -> Result<(), SimulationError> {
        let mut from = self.position();
        for &to in places {
            self.game.navigate_to(to);
            // Crossing one cell takes a few ticks, even at the smallest step.
            for _ in 0..FIXED_HZ {
                self.tick(Vec3::ZERO)?;
                if self.done() || self.game.round().is_none_or(|r| r.target.is_none()) {
                    break;
                }
            }
            if self.done() {
                return Ok(());
            }
            if (self.position() - to).length() > 0.005 {
                self.blocked.insert(Self::edge(from, to));
                return Ok(());
            }
            from = to;
        }
        if places.is_empty() {
            // Standing on the goal. The next tick makes the contact.
            self.tick(Vec3::ZERO)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::course;
    use rengine_core::{SceneEntity, SceneError, SceneOp, Shape};

    type Check = Result<(), Box<dyn std::error::Error>>;

    fn play(scene: &ProjectSnapshot) -> Result<Trial, SimulationError> {
        run(Game::new(scene, &[], None, |_| false)?, scene, || false)
    }

    fn piece(at: [f32; 3], scale: [f32; 3]) -> SceneEntity {
        let mut data = course::coin(0, None, false);
        data.gameplay = None;
        data.name = "Piece".into();
        data.shape = Shape::Cube;
        data.transform.translation = at;
        data.transform.scale = scale;
        data
    }

    fn find(scene: &ProjectSnapshot, at: [f32; 3]) -> Result<EntityUid, SceneError> {
        let mut objects = scene.entities().iter();
        let found = objects.find(|(_, d)| d.transform.translation == at);
        found.map(|(id, _)| *id).ok_or(SceneError::MissingEntity)
    }

    fn wall(at: [f32; 3], scale: [f32; 3]) -> SceneOp {
        let mut data = piece(at, scale);
        data.components.collider = true;
        SceneOp::SpawnEntity {
            entity: EntityUid::generate(),
            data,
        }
    }

    #[test]
    fn a_finishable_course_is_finished_even_around_a_wall() -> Check {
        let mut scene = course::build(3, false)?;
        let trial = play(&scene)?;
        assert_eq!((trial.score, trial.goal), (3, 3));
        assert_eq!(trial.outcome, Outcome::Finished);
        assert!((2..12).contains(&trial.seconds), "{trial:?}");
        // The wall leaves a gap of two meters on the right side of the island.
        scene.edit(&[wall([-1., 0.5, 2.8], [6., 1., 0.2])])?;
        let around = play(&scene)?;
        assert_eq!(around.outcome, Outcome::Finished, "{around:?}");
        assert!(around.seconds > trial.seconds);
        Ok(())
    }

    /// Two islands of eight meters with a finish on the far one, and the pieces between them.
    fn islands(between: Vec<SceneEntity>) -> Result<ProjectSnapshot, SceneError> {
        let mut scene = ProjectSnapshot::default();
        let mut player = piece([0., 0.5, 4.], [1.; 3]);
        player.gameplay = Some(Gameplay::Player);
        let mut finish = piece([0., 0.055, -12.], [3., 0.11, 1.]);
        finish.gameplay = Some(Gameplay::Finish);
        let mut objects = vec![
            player,
            finish,
            piece([0., -0.25, 4.], [8., 0.5, 8.]),
            piece([0., -0.25, -10.], [8., 0.5, 8.]),
        ];
        objects.extend(between);
        let spawn = |data| SceneOp::SpawnEntity {
            entity: EntityUid::generate(),
            data,
        };
        scene.edit(&objects.into_iter().map(spawn).collect::<Vec<_>>())?;
        Ok(scene)
    }

    #[test]
    fn narrow_ways_beside_the_grid_are_found_but_exact_fits_are_not() -> Check {
        let bridge = |width, x| islands(vec![piece([x, -0.25, -3.], [width, 0.5, 6.])]);
        for (width, x) in [(1.5, 2.25), (1.4, 2.25), (1.2, 2.25), (1.2, -1.87)] {
            let trial = play(&bridge(width, x)?)?;
            assert_eq!(
                trial.outcome,
                Outcome::Finished,
                "{width} m at {x}: {trial:?}"
            );
        }
        // The player is one meter wide. Nobody hits a bridge of the same width by hand.
        let trial = play(&bridge(1., 2.)?)?;
        assert_eq!(trial.outcome, Outcome::Unfinished);
        assert_eq!(trial.missed.len(), 1);
        // A gap that a coarse grid would step over.
        let mut gap = bridge(3., 0.)?;
        gap.edit(&[SceneOp::DeleteEntity {
            entity: find(&gap, [0., -0.25, -3.])?,
        }])?;
        let halves = [-1.4, -4.6].map(|z| SceneOp::SpawnEntity {
            entity: EntityUid::generate(),
            data: piece([0., -0.25, z], [3., 0.5, 2.8]),
        });
        gap.edit(&halves)?;
        assert_eq!(play(&gap)?.outcome, Outcome::Unfinished);
        // The same for a doorway in a wall that is only a little wider than the player.
        let door = |x: f32, width: f32| {
            let wall = |from: f32, to: f32| {
                let mut wall = piece([(from + to) / 2., 0.5, 2.], [to - from, 1., 0.2]);
                wall.components.collider = true;
                wall
            };
            islands(vec![
                piece([0., -0.25, -3.], [3., 0.5, 6.]),
                wall(-4., x - width / 2.),
                wall(x + width / 2., 4.),
            ])
        };
        assert_eq!(play(&door(1.28, 1.2)?)?.outcome, Outcome::Finished);
        assert_eq!(play(&door(1.28, 0.95)?)?.outcome, Outcome::Unfinished);
        Ok(())
    }

    #[test]
    fn a_tight_start_is_left_like_in_the_game() -> Check {
        let bridge = piece([0., -0.25, -3.], [3., 0.5, 6.]);
        let start = |at: [f32; 3], more: Vec<SceneEntity>| -> Result<_, SceneError> {
            let mut scene = islands([vec![bridge.clone()], more].concat())?;
            let entity = find(&scene, [0., 0.5, 4.])?;
            let mut data = scene.entities()[&entity].clone();
            data.transform.translation = at;
            scene.edit(&[SceneOp::Replace { entity, data }])?;
            Ok(scene)
        };
        // Half over the edge in the corner of the island.
        let corner = start([3.8, 0.5, 7.8], vec![])?;
        assert_eq!(play(&corner)?.outcome, Outcome::Finished);
        // On a beam that is narrower than the player.
        let beam = piece([0., -0.25, 14.], [0.8, 0.5, 12.]);
        let beam = start([0., 0.5, 18.], vec![beam])?;
        assert_eq!(play(&beam)?.outcome, Outcome::Finished);
        // A little inside a solid crate.
        let mut block = piece([1.4, 0.5, 5.], [1.; 3]);
        block.components.collider = true;
        let inside = start([0.5, 0.5, 5.], vec![block])?;
        assert_eq!(play(&inside)?.outcome, Outcome::Finished);
        Ok(())
    }

    #[test]
    fn a_goal_that_only_an_exact_touch_reaches_is_out_of_reach() -> Check {
        let mut scene = course::build(1, false)?;
        let entity = scene
            .entities()
            .iter()
            .find(|(_, d)| d.gameplay == Some(Gameplay::Finish))
            .map(|(id, _)| *id)
            .ok_or("no finish")?;
        let mut finish = scene.entities()[&entity].clone();
        finish.transform.translation[1] = 0.5;
        finish.transform.scale = [1.; 3];
        finish.components.collider = true;
        scene.edit(&[SceneOp::Replace {
            entity,
            data: finish.clone(),
        }])?;
        let trial = play(&scene)?;
        assert_eq!(trial.outcome, Outcome::Unfinished, "{trial:?}");
        assert_eq!((trial.score, trial.missed), (1, vec![entity]));
        // The keys agree: the player stops in front of the block.
        let mut game = Game::new(&scene, &[], None, |_| false)?;
        for _ in 0..600 {
            game.advance(TICK, Vec3::NEG_Z, &View::course())?;
        }
        assert!(game.round().is_some_and(|r| r.score == 1 && !r.finished));
        finish.components.collider = false;
        scene.edit(&[SceneOp::Replace {
            entity,
            data: finish,
        }])?;
        assert_eq!(play(&scene)?.outcome, Outcome::Finished);
        // A high coin is only touched near the point below it, beside the first grid.
        let mut high = course::coin(0, Some(1), false);
        high.transform.translation = [1.3, 1.24, 1.2];
        scene.edit(&[SceneOp::SpawnEntity {
            entity: EntityUid::generate(),
            data: high,
        }])?;
        assert_eq!(play(&scene)?.outcome, Outcome::Finished);
        Ok(())
    }

    #[test]
    fn unreachable_goals_are_named() -> Check {
        let mut scene = course::build(2, false)?;
        let mut high = course::coin(2, Some(5), false);
        high.name = "Too high".into();
        high.transform.translation[1] = 4.;
        let entity = EntityUid::generate();
        scene.edit(&[SceneOp::SpawnEntity { entity, data: high }])?;
        let trial = play(&scene)?;
        assert_eq!(trial.outcome, Outcome::Unfinished);
        assert_eq!((trial.score, trial.goal), (2, 7));
        assert_eq!(trial.missed, [entity]);
        // A closed wall hides the finish as well.
        let mut closed = course::build(1, false)?;
        closed.edit(&[wall([0., 0.5, -2.], [8., 1., 0.2])])?;
        let trial = play(&closed)?;
        assert_eq!((trial.outcome, trial.score), (Outcome::Unfinished, 1));
        assert_eq!(trial.missed.len(), 1);
        Ok(())
    }

    #[test]
    fn scenes_without_a_goal_or_player_end_quickly() -> Check {
        assert_eq!(play(&ProjectSnapshot::default())?.outcome, Outcome::Nobody);
        let mut scene = ProjectSnapshot::default();
        let mut player = course::coin(0, None, false);
        player.gameplay = Some(Gameplay::Player);
        scene.edit(&[SceneOp::SpawnEntity {
            entity: EntityUid::generate(),
            data: player,
        }])?;
        assert_eq!(play(&scene)?.outcome, Outcome::Goalless);
        // Without a floor the coins are still found, and a stop ends the search.
        scene.edit(&[SceneOp::SpawnEntity {
            entity: EntityUid::generate(),
            data: {
                let mut coin = course::coin(0, Some(3), false);
                coin.transform.translation = [9., 0.48, -7.];
                coin
            },
        }])?;
        assert_eq!(play(&scene)?.outcome, Outcome::Finished);
        let game = Game::new(&scene, &[], None, |_| false)?;
        assert_eq!(run(game, &scene, || true)?.outcome, Outcome::Stopped);
        Ok(())
    }
}
