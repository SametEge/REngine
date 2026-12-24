//! The "collect and finish" game: its rules, and a small course built from normal editable
//! scene entities.
use glam::{Mat3, Quat, Vec2, Vec3};
use rengine_core::{
    EntityUid, Gameplay, OpBatch, ProjectSnapshot, SceneEntity, SceneError, SceneOp, Shape,
    Transform,
};
use uuid::Uuid;

/// Speed of a walking player in meters per second.
pub(crate) const WALK: f32 = 3.6;
/// Speed with the run key.
const RUN: f32 = 6.;

fn piece(
    name: &str,
    shape: Shape,
    translation: [f32; 3],
    scale: [f32; 3],
    color: [f32; 3],
    gameplay: Option<Gameplay>,
) -> SceneEntity {
    SceneEntity {
        components: Default::default(),
        name: name.into(),
        shape,
        transform: Transform {
            translation,
            scale,
            rotation: [0., 0., 0., 1.],
        },
        color,
        gameplay,
    }
}
/// The n-th coin of a course. Coins share a grid of lanes on the island.
pub fn coin(n: usize, points: Option<u8>, turkish: bool) -> SceneEntity {
    let lane = match (n / 6) % 5 {
        0 => 0.,
        1 => -1.45,
        2 => 1.45,
        3 => -2.9,
        _ => 2.9,
    };
    let z = [2., 0., -2., -3.45, 1., -1.][n % 6];
    piece(
        &format!("{} {:02}", if turkish { "Altın" } else { "Coin" }, n + 1),
        Shape::Sphere,
        [lane, 0.48, z],
        [0.57; 3],
        [1., 0.76, 0.13],
        Some(Gameplay::Collectible { points }),
    )
}
/// A complete, finishable course with one to three coins.
pub fn build(count: u8, turkish: bool) -> Result<ProjectSnapshot, SceneError> {
    let name = |english: &'static str, local: &'static str| if turkish { local } else { english };
    let mut ops = vec![];
    let mut add = |data| {
        ops.push(SceneOp::SpawnEntity {
            entity: EntityUid::generate(),
            data,
        })
    };
    let mint = [0.27, 1., 0.63];
    add(piece(
        name("Player", "Oyuncu"),
        Shape::Sphere,
        [0., 0.5, 4.],
        [1.; 3],
        [0.18, 0.86, 1.],
        Some(Gameplay::Player),
    ));
    add(piece(
        name("Finish", "Bitiş"),
        Shape::Cube,
        [0., 0.055, -5.],
        [3., 0.11, 1.],
        mint,
        Some(Gameplay::Finish),
    ));
    for n in 0..count.clamp(1, 3) {
        add(coin(n.into(), Some(1), turkish))
    }
    add(piece(
        name("Course / Island", "Parkur / Ada"),
        Shape::Cube,
        [0., -0.29, 0.],
        [8., 0.56, 13.],
        [0.18, 0.39, 0.49],
        None,
    ));
    add(piece(
        name("Course / Path", "Parkur / Yol"),
        Shape::Cube,
        [0., -0.01, 0.],
        [4.1, 0.04, 12.9],
        [0.36, 0.44, 0.68],
        None,
    ));
    for side in [-1., 1.] {
        add(piece(
            name("Course / Finish post", "Parkur / Bitiş direği"),
            Shape::Cylinder,
            [1.48 * side, 1., -5.],
            [0.16, 2., 0.16],
            mint,
            None,
        ));
        add(piece(
            name("Course / Stripe", "Parkur / Şerit"),
            Shape::Cube,
            [2.05 * side, 0.025, 0.],
            [0.075, 0.05, 12.95],
            [0.74, 0.88, 1.],
            None,
        ));
        for n in 0..5 {
            let h = [1.7, 1., 1.3, 1.8, 1.1][n];
            let z = -5. + 2.45 * n as f32;
            add(piece(
                name("Scenery / Pine", "Çevre / Çam"),
                Shape::Cone,
                [3.61 * side, h * 0.5, z],
                [0.82, h, 0.82],
                [0.16, 0.72, 0.58],
                None,
            ));
        }
    }
    add(piece(
        name("Course / Finish arch", "Parkur / Bitiş kemeri"),
        Shape::Cube,
        [0., 2., -5.],
        [3.12, 0.18, 0.18],
        mint,
        None,
    ));
    let mut scene = ProjectSnapshot::default();
    scene.apply(&OpBatch {
        batch_id: Uuid::new_v4(),
        base_revision: 0,
        ops,
    })?;
    Ok(scene)
}

/// Ground piece seen from above.
struct Floor {
    center: Vec2,
    /// Unit axes with the half extent along each of them.
    sides: [(Vec2, f32); 2],
    round: bool,
}
impl Floor {
    /// Level surfaces near the feet. Slopes, walls and high platforms do not count.
    fn new(data: &SceneEntity, feet: f32) -> Option<Self> {
        let c = &data.components;
        if data.gameplay.is_some() || c.hidden || c.marker() {
            return None;
        }
        let t = data.transform;
        let axes = Mat3::from_quat(Quat::from_array(t.rotation));
        let mut half = Vec3::from(t.scale) * 0.5;
        let block = match data.shape {
            Shape::Cube | Shape::Mesh(_) => true,
            Shape::Cylinder => false,
            Shape::Plane => {
                half.y = 0.;
                false
            }
            Shape::Sphere | Shape::Cone => return None,
        };
        let up = (0..3).find(|i| axes.col(*i).y.abs() > 0.95)?;
        let top = t.translation[1] + half[up];
        if !block && up != 1 || !(-1. ..=0.35).contains(&(top - feet)) {
            return None;
        }
        let side = |i: usize| {
            let axis = axes.col(i);
            (Vec2::new(axis.x, axis.z).normalize_or_zero(), half[i])
        };
        Some(Self {
            center: Vec2::new(t.translation[0], t.translation[2]),
            sides: [side((up + 1) % 3), side((up + 2) % 3)],
            round: data.shape == Shape::Cylinder,
        })
    }
    fn contains(&self, point: Vec2) -> bool {
        let offset = point - self.center;
        let [u, v] = self.sides.map(|(axis, half)| offset.dot(axis) / half);
        if self.round {
            u * u + v * v <= 1.0001
        } else {
            u.abs().max(v.abs()) <= 1.0001
        }
    }
    fn area(&self) -> f32 {
        4. * self.sides[0].1 * self.sides[1].1
    }
}

/// One attempt at a course, from the first step to the finish.
pub struct Round {
    /// The player object.
    pub id: EntityUid,
    /// Center of the player.
    pub position: Vec3,
    /// Half the width of the player.
    pub radius: f32,
    /// Lower end of the player.
    pub feet: f32,
    /// Points collected so far.
    pub score: u32,
    /// Points of all visible collectibles.
    pub goal: u32,
    /// The scene has a visible finish.
    pub finish: bool,
    /// The round is won.
    pub finished: bool,
    /// Clicked destination on the ground.
    pub target: Option<Vec3>,
    /// Empty when the player does not start on a larger ground.
    floors: Vec<Floor>,
}
impl Round {
    /// Start at the first visible player. Scenes without one have no round.
    pub fn from_scene(scene: &ProjectSnapshot) -> Option<Self> {
        let visible = || {
            scene
                .entities()
                .iter()
                .filter(|(_, d)| !d.components.hidden)
        };
        let (&id, p) = visible().find(|(_, d)| d.gameplay == Some(Gameplay::Player))?;
        let goal = visible()
            .filter_map(|(_, d)| match d.gameplay {
                Some(Gameplay::Collectible { points: Some(n) }) => Some(u32::from(n)),
                _ => None,
            })
            .sum();
        let position = Vec3::from(p.transform.translation);
        let feet = position.y - 0.5 * p.transform.scale[1];
        let mut floors: Vec<_> = visible().filter_map(|(_, d)| Floor::new(d, feet)).collect();
        let start = Vec2::new(position.x, position.z);
        if !floors.iter().any(|f| f.area() >= 9. && f.contains(start)) {
            floors.clear();
        }
        Some(Self {
            id,
            position,
            radius: 0.5 * p.transform.scale[0],
            feet,
            score: 0,
            goal,
            finish: visible().any(|(_, d)| d.gameplay == Some(Gameplay::Finish)),
            finished: false,
            target: None,
            floors,
        })
    }
    /// The whole player stands on the ground, possibly across several pieces.
    fn supported(&self, p: Vec3) -> bool {
        self.carries(p, self.radius)
    }
    /// The ground reaches this far to every side of a place.
    pub(crate) fn carries(&self, p: Vec3, radius: f32) -> bool {
        self.floors.is_empty()
            || [Vec2::X, Vec2::NEG_X, Vec2::Y, Vec2::NEG_Y]
                .into_iter()
                .all(|side| {
                    let point = Vec2::new(p.x, p.z) + side * radius;
                    self.floors.iter().any(|f| f.contains(point))
                })
    }
    /// Walk for one tick in a direction, or towards the clicked destination.
    pub fn step(&mut self, direction: Vec3, dt: f32, run: bool) {
        if self.finished {
            return;
        }
        let step = dt * if run { RUN } else { WALK };
        let delta = if direction != Vec3::ZERO {
            self.target = None;
            direction * step
        } else if let Some(target) = self.target {
            let remaining = (target - self.position) * Vec3::new(1., 0., 1.);
            if remaining.length() <= step {
                self.target = None;
            }
            remaining.clamp_length_max(step)
        } else {
            Vec3::ZERO
        };
        // One axis at a time, so the player slides along an edge instead of sticking to it.
        for axis in [0, 2] {
            let from = self.position;
            let along = |amount: f32| {
                let mut p = from;
                p[axis] = (p[axis] + delta[axis] * amount).clamp(-100_000., 100_000.);
                p
            };
            let mut reach = 1.;
            if self.supported(from) && !self.supported(along(1.)) {
                let mut beyond = 1.;
                reach = 0.;
                for _ in 0..10 {
                    let middle = 0.5 * (reach + beyond);
                    if self.supported(along(middle)) {
                        reach = middle;
                    } else {
                        beyond = middle;
                    }
                }
            }
            self.position = along(reach);
        }
    }
    /// Give up a clicked destination that an edge or obstacle keeps out of reach.
    pub fn settle(&mut self, from: Vec3) {
        if self.position.distance_squared(from) < 1e-8 {
            self.target = None;
        }
    }
    /// Whether a player at `position` reaches an object with a role.
    pub(crate) fn touches(&self, position: Vec3, role: Gameplay, t: &Transform) -> bool {
        let offset = position - Vec3::from(t.translation);
        let half = Vec3::from(t.scale) * 0.5;
        match role {
            Gameplay::Collectible { .. } => offset.length() <= self.radius + half.max_element(),
            Gameplay::Finish => {
                // Seen from the finish itself, so that a turned one is reached where it lies.
                let offset = Quat::from_array(t.rotation).inverse() * offset;
                (offset.abs() - half).max(Vec3::ZERO).length() <= self.radius
            }
            Gameplay::Player => false,
        }
    }
    /// Apply the rule of a touched object. True if this tick collected it.
    pub fn contact(&mut self, role: Gameplay, t: &Transform) -> bool {
        if !self.touches(self.position, role, t) {
            return false;
        }
        match role {
            Gameplay::Collectible { points: Some(n) } => {
                self.score += u32::from(n);
                self.finished = !self.finish && self.score == self.goal;
                true
            }
            Gameplay::Finish if self.score == self.goal => {
                self.finished = true;
                false
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round(objects: Vec<SceneEntity>) -> Result<Round, SceneError> {
        let mut scene = ProjectSnapshot::default();
        let ops = objects.into_iter().map(|data| SceneOp::SpawnEntity {
            entity: EntityUid::generate(),
            data,
        });
        scene.edit(&ops.collect::<Vec<_>>())?;
        Round::from_scene(&scene).ok_or(SceneError::MissingEntity)
    }
    fn player(at: [f32; 3]) -> SceneEntity {
        let role = Some(Gameplay::Player);
        piece("Player", Shape::Sphere, at, [1.; 3], [1.; 3], role)
    }
    fn ground(shape: Shape, at: [f32; 3], scale: [f32; 3]) -> SceneEntity {
        piece("Ground", shape, at, scale, [1.; 3], None)
    }
    fn walk(game: &mut Round, direction: Vec3) -> Vec3 {
        for _ in 0..600 {
            game.step(direction, 1. / 60., false);
        }
        game.position
    }

    #[test]
    fn course_edges_stop_the_player_and_still_let_it_slide() -> Result<(), SceneError> {
        let scene = build(2, false)?;
        let mut game = Round::from_scene(&scene).ok_or(SceneError::MissingEntity)?;
        let corner = walk(&mut game, Vec3::new(1., 0., 1.).normalize());
        assert!(
            (corner - Vec3::new(3.5, 0.5, 6.)).length() < 0.01,
            "{corner}"
        );
        let other = walk(&mut game, Vec3::new(-1., 0., 0.2).normalize());
        assert!(
            (other - Vec3::new(-3.5, 0.5, 6.)).length() < 0.01,
            "{other}"
        );
        // A click outside the island ends at its edge instead of pushing forever.
        game.target = Some(Vec3::new(9., 0., 3.));
        for _ in 0..600 {
            let from = game.position;
            game.step(Vec3::ZERO, 1. / 60., false);
            game.settle(from);
        }
        assert!(game.target.is_none());
        assert!((game.position - Vec3::new(3.5, 0.5, 3.)).length() < 0.05);
        Ok(())
    }

    #[test]
    fn larger_scenes_and_joined_pieces_do_not_keep_the_old_course_limits() -> Result<(), SceneError>
    {
        let mut game = round(vec![
            player([20., 0.5, 0.]),
            ground(Shape::Plane, [20., 0., 0.], [30., 1., 30.]),
            ground(Shape::Cube, [45., -0.5, 0.], [20., 1., 4.]),
        ])?;
        assert!((walk(&mut game, Vec3::X).x - 54.5).abs() < 0.02);
        let side = walk(&mut game, Vec3::Z);
        assert!((side.z - 1.5).abs() < 0.02, "{side}");
        // Without ground nothing limits the test.
        let mut free = round(vec![player([0., 0.5, 0.])])?;
        assert!(walk(&mut free, Vec3::NEG_X).x < -30.);
        // A small box below the player is a prop, not the world.
        let mut prop = round(vec![
            player([0., 1.5, 0.]),
            ground(Shape::Cube, [0., 0.5, 0.], [1.; 3]),
        ])?;
        assert!(walk(&mut prop, Vec3::NEG_X).x < -30.);
        Ok(())
    }

    #[test]
    fn turned_and_round_ground_follow_their_outline() -> Result<(), SceneError> {
        let mut plate = ground(Shape::Cube, [0., -0.5, 0.], [4., 1., 20.]);
        plate.transform.rotation = Quat::from_rotation_y(std::f32::consts::FRAC_PI_2).to_array();
        let mut game = round(vec![player([0., 0.5, 0.]), plate])?;
        assert!((walk(&mut game, Vec3::X).x - 9.5).abs() < 0.02);
        let mut disc = round(vec![
            player([0., 0.5, 0.]),
            ground(Shape::Cylinder, [0., -0.5, 0.], [10., 1., 10.]),
        ])?;
        assert!((walk(&mut disc, Vec3::X).x - 4.5).abs() < 0.02);
        Ok(())
    }

    #[test]
    fn a_turned_finish_is_reached_where_it_lies() -> Result<(), SceneError> {
        let mut game = round(vec![player([0., 0.5, 0.])])?;
        let mut finish = build(1, false)?
            .entities()
            .values()
            .find(|d| d.gameplay == Some(Gameplay::Finish))
            .map(|d| d.transform)
            .ok_or(SceneError::MissingEntity)?;
        finish.translation = [0., 0.055, 0.];
        // The strip is three meters long and one meter deep.
        for (turn, long, short) in [(0., Vec3::X, Vec3::Z), (90., Vec3::Z, Vec3::X)] {
            finish.rotation = Quat::from_rotation_y(f32::to_radians(turn)).to_array();
            for (side, reached) in [(long, true), (short, false)] {
                game.finished = false;
                game.position = Vec3::Y * 0.5 + side * 1.4;
                game.contact(Gameplay::Finish, &finish);
                assert_eq!(game.finished, reached, "{turn} degrees, {side}");
            }
        }
        Ok(())
    }

    #[test]
    fn a_scene_without_a_finish_ends_with_its_last_coin() -> Result<(), SceneError> {
        let coin = |x: f32| {
            let mut coin = coin(0, Some(2), false);
            coin.transform.translation = [x, 0.5, 0.];
            coin
        };
        let mut objects = vec![player([0., 0.5, 0.]), coin(2.), coin(4.)];
        for finish in [false, true] {
            if finish {
                let role = Some(Gameplay::Finish);
                let end = [9., 0., 0.];
                objects.push(piece("End", Shape::Cube, end, [1.; 3], [1.; 3], role));
            }
            let mut game = round(objects.clone())?;
            assert_eq!((game.goal, game.finish), (4, finish));
            for x in [2., 4.] {
                assert!(!game.finished);
                game.position.x = x;
                let t = coin(x).transform;
                assert!(game.contact(Gameplay::Collectible { points: Some(2) }, &t));
            }
            assert_eq!(game.finished, !finish);
        }
        Ok(())
    }
}
