//! Play for programs: start and stop it in the window, read how far it came, and let the
//! scripted player try a copy of the scene.

use std::{
    collections::BTreeSet,
    time::{Duration, Instant},
};

use rengine_core::{EntityUid, ProjectSnapshot};
use rengine_game::{Game, trial};
use rengine_mcp::{
    Agent,
    tools::{
        Answer, Refusal,
        answer::{Missed, Outcome, Play, Trial},
    },
};
use rengine_ui::Action;

use super::{Done, Next};
use crate::EditorSession;

/// Longest automatic test in real time. A hopeless search for a way can take minutes.
const TEST: Duration = Duration::from_secs(20);

/// The running game, or the end of the last one.
#[derive(Default)]
pub(super) struct Played {
    /// Program that started it. Nobody means the person.
    by: Option<Agent>,
    last: Play,
}

impl EditorSession {
    /// Remember how far the game came, because nothing of it is left after the end.
    pub(crate) fn follow_play(&mut self) {
        let played = &mut self.bridge.played;
        let Some(play) = &self.play else {
            played.by = None;
            played.last.running = false;
            return;
        };
        let round = play.game.round();
        let place = round.map(|round| round.position);
        let place = place.or_else(|| play.game.player().map(|player| player.position));
        played.last = Play {
            running: true,
            seconds: play.elapsed.as_secs_f32(),
            score: round.map_or(0, |round| round.score),
            goal: round.map_or(0, |round| round.goal),
            won: round.is_some_and(|round| round.finished),
            player: place.map(|p| p.to_array().map(|side| (side * 100.).round() / 100.)),
        };
    }

    pub(super) fn play_state(&self) -> Next {
        Next::Answer(Answer::Play(self.bridge.played.last.clone()))
    }

    /// Start Play as the button does. The person sees it and can end it at any time.
    pub(super) fn start_play_for(&mut self, agent: Agent) -> Result<Next, Refusal> {
        self.free_for(agent)?;
        if self.bridge.proposal.is_some() {
            return Err(Refusal::Busy(
                "your preview waits for the user. Play can start after the decision.".into(),
            ));
        }
        let started = self.action(Action::TogglePlay);
        if let Err(error) = started {
            return Err(Refusal::Failed(error.to_string()));
        }
        if self.play.is_none() {
            return Err(Refusal::Failed("Play did not start.".into()));
        }
        self.follow_play();
        self.bridge.played.by = Some(agent);
        self.call_person();
        Ok(self.play_state())
    }

    /// Stop Play. A game of the person is not interrupted.
    pub(super) fn stop_play_for(&mut self, agent: Agent) -> Result<Next, Refusal> {
        if self.play.is_none() {
            return Ok(self.play_state());
        }
        if self.bridge.played.by != Some(agent) {
            return Err(Refusal::Busy(
                "the user is playing. Only the user can end this game.".into(),
            ));
        }
        self.action(Action::TogglePlay)
            .map_err(|error| Refusal::Failed(error.to_string()))?;
        self.follow_play();
        Ok(self.play_state())
    }

    /// Try a copy of the scene without the window. The person can go on working.
    pub(super) fn test_play(&self) -> Next {
        let (scene, flames) = (self.project.clone(), self.flames.clone());
        let models = self.studio.models.iter();
        let playable: BTreeSet<_> = models
            .filter(|(_, model)| model.playable())
            .map(|(&id, _)| id)
            .collect();
        Next::Work(Box::new(move |closed| {
            Done::Answer(
                attempt(&scene, &flames, |id| playable.contains(&id), closed).map(Answer::Trial),
            )
        }))
    }
}

/// Let the scripted player play a scene from its start.
pub(super) fn attempt(
    scene: &ProjectSnapshot,
    flames: &[EntityUid],
    playable: impl Fn(EntityUid) -> bool,
    closed: &dyn Fn() -> bool,
) -> Result<Trial, Refusal> {
    let end = Instant::now() + TEST;
    let result = Game::new(scene, flames, None, playable)
        .and_then(|game| trial::run(game, scene, || closed() || Instant::now() >= end))
        .map_err(|error| Refusal::Failed(error.to_string()))?;
    let name = |id: &EntityUid| scene.entities().get(id).map(|data| data.name.clone());
    Ok(Trial {
        outcome: match result.outcome {
            trial::Outcome::Finished => Outcome::Finished,
            trial::Outcome::Unfinished => Outcome::Unfinished,
            trial::Outcome::Goalless => Outcome::Goalless,
            trial::Outcome::Walks => Outcome::Walks,
            trial::Outcome::Stuck => Outcome::Stuck,
            trial::Outcome::Nobody => Outcome::Nobody,
            trial::Outcome::Stopped => Outcome::Stopped,
        },
        score: result.score,
        goal: result.goal,
        seconds: result.seconds,
        missed: result
            .missed
            .into_iter()
            .map(|id| Missed {
                name: name(&id).unwrap_or_default(),
                id,
            })
            .collect(),
    })
}
