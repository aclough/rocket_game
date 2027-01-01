//! Playing scenes (30_ANIMATIONS.md): one after another, each followed
//! by its result, and then whatever the UI would have done at once had
//! there been nothing to watch.

use std::collections::VecDeque;
use std::time::Duration;

use super::{App, GameSpeed, InputMode};
use crate::event::GameEvent;
use crate::scene::{Scene, SceneRecord, Timeline};

/// A scene on the screen.
#[derive(Debug, Clone)]
pub struct Playing {
    pub scene: Scene,
    pub timeline: Timeline,
    /// Seconds into it.
    pub at: f64,
    /// Seconds it has been on the screen, for the keys to wait on.
    shown: f64,
}

impl Playing {
    pub fn new(scene: Scene, cfg: &crate::balance_config::AnimationConfig) -> Self {
        Playing { timeline: Timeline::new(&scene, cfg), scene, at: 0.0, shown: 0.0 }
    }
}

/// The scenes still to play, and what the UI goes back to after them.
pub(super) struct Show {
    queue: VecDeque<Scene>,
    /// The day's events, whose own effects on the UI wait until then.
    events: Vec<GameEvent>,
    back: InputMode,
    resume: GameSpeed,
}

impl App {
    /// Play what has just happened, from a key or a day of the game; the
    /// UI's answer to `events` comes at once if there is nothing to play.
    pub(super) fn show_scenes(&mut self, events: Vec<GameEvent>) {
        let queue: VecDeque<Scene> = std::mem::take(&mut self.game.scenes).into();
        if queue.is_empty() {
            self.after_day(&events);
            return;
        }
        self.show = Some(Show {
            queue, events, resume: self.game.speed,
            back: std::mem::replace(&mut self.input_mode, InputMode::Normal),
        });
        self.game.speed = GameSpeed::Paused;
        self.next_in_show();
    }

    /// The next scene, or what comes after the last.
    fn next_in_show(&mut self) {
        let Some(show) = &mut self.show else { return };
        if let Some(scene) = show.queue.pop_front() {
            self.input_mode = InputMode::Scene(Box::new(Playing::new(scene, &self.game.balance.animation)));
        } else if let Some(show) = self.show.take() {
            self.input_mode = show.back;
            self.game.speed = show.resume;
            self.after_day(&show.events);
        }
    }

    /// Move the scene on by the time since the last frame.
    pub fn advance_scene(&mut self, by: Duration) {
        let InputMode::Scene(playing) = &mut self.input_mode else { return };
        playing.at += by.as_secs_f64();
        playing.shown += by.as_secs_f64();
        if playing.at >= playing.timeline.end {
            self.finish_scene();
            // Time ended it and not a key, so the guide has not looked.
            self.guide_after_input();
        }
    }

    /// Any key skips on: to the next thing that went wrong, or out.
    pub(super) fn handle_scene_key(&mut self) {
        let InputMode::Scene(playing) = &mut self.input_mode else { return };
        if playing.shown < self.game.balance.animation.key_guard_s {
            return;
        }
        match playing.timeline.skip_from(playing.at, &playing.scene) {
            Some(at) => playing.at = at,
            None => self.finish_scene(),
        }
    }

    /// The scene is over: its result, if it has one, then the next.
    fn finish_scene(&mut self) {
        let InputMode::Scene(playing) = std::mem::replace(&mut self.input_mode, InputMode::Normal) else { return };
        match playing.scene.record {
            Some(SceneRecord::Launch(record)) => self.input_mode = InputMode::LaunchResult { record },
            Some(SceneRecord::Landing(record)) => {
                // The game waits after a landing, as after a launch.
                if let Some(show) = &mut self.show {
                    show.resume = GameSpeed::Paused;
                }
                self.input_mode = InputMode::LandingResult { record };
            }
            None => {
                // What was launched may already have been told, by name.
                if self.status_message.is_none() {
                    self.status_message = Some(format!("{} — {}", playing.scene.vehicle, playing.scene.ending.words()));
                }
                self.next_in_show();
            }
        }
    }

    /// Tests: sit through whatever is playing.
    #[cfg(test)]
    pub(super) fn sit_through(&mut self) {
        while self.show.is_some() {
            self.advance_scene(Duration::from_secs(60));
            if matches!(self.input_mode, InputMode::LaunchResult { .. } | InputMode::LandingResult { .. }) {
                self.result_dismissed();
            }
        }
    }

    /// A result popup dismissed: on with the show it was part of, or
    /// back to the game.
    pub(super) fn result_dismissed(&mut self) {
        if self.show.is_some() {
            self.next_in_show();
        } else {
            self.exit_modal();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flaw::FlawPhase;
    use crate::launch::LaunchOutcome;
    use crate::ui::render_smoke::rich_app;
    use crate::ui::Tab;
    use crossterm::event::KeyCode;

    /// The app, the manifest open on a rocket carrying one certain flaw
    /// of `consequence`, or none, and the game running at normal speed.
    fn ready(consequence: Option<crate::flaw::FlawConsequence>) -> App {
        let mut app = rich_app();
        app.game.speed = GameSpeed::Normal;
        let unit = app.game.player_company.manufacturing.inventory.rockets.iter_mut()
            .find(|r| r.item_id.0 == 9_000).expect("the fixture's rocket");
        unit.rocket_flaws = consequence.into_iter().map(|consequence| crate::flaw::Flaw {
            id: crate::flaw::FlawId(77_000), description: "Certain trouble".into(), consequence,
            activation_chance: 1.0, discovery_roll: 0.0, discovered: false,
            trigger: crate::flaw::FlawTrigger::PerFlight, phase: FlawPhase::Burn, stage_group: Some(0),
            exposure: crate::flaw::FlawExposure::Analysis, arms: Default::default(),
        }).collect();
        app.enter_modal(InputMode::LaunchManifest {
            rocket_item_id: unit_id(), persist: false, contract_picks: Vec::new(),
            spacecraft_picks: Vec::new(), spacecraft_item_ids: Vec::new(), cursor: 0,
        });
        app
    }

    fn unit_id() -> crate::manufacturing::InventoryItemId {
        crate::manufacturing::InventoryItemId(9_000)
    }

    fn playing(app: &App) -> &Playing {
        match &app.input_mode {
            InputMode::Scene(p) => p,
            other => panic!("a scene should be playing, got {other:?}"),
        }
    }

    /// A clean launch plays, with the clock stopped and the launching
    /// key's repeats ignored, and gives the game back as it was.
    #[test]
    fn a_launch_plays_and_goes_back_to_the_game() {
        let mut app = ready(None);
        app.handle_key(KeyCode::Enter);
        app.handle_key(KeyCode::Enter);
        let end = playing(&app).timeline.end;
        assert_eq!(app.game.speed, GameSpeed::Paused);
        app.advance_scene(Duration::from_secs_f64(end / 2.0));
        assert!(playing(&app).at > 0.0);
        app.advance_scene(Duration::from_secs_f64(end));
        assert!(matches!(app.input_mode, InputMode::Normal), "{:?}", app.input_mode);
        assert_eq!(app.game.speed, GameSpeed::Normal);
        assert!(app.status_message.as_deref().is_some_and(|m| m.contains("On its way to")), "{:?}", app.status_message);
    }

    /// A lost one stops a skipping key at what went wrong, then shows
    /// its result, and only then goes back.
    #[test]
    fn a_lost_launch_plays_and_then_shows_its_result() {
        let mut app = ready(Some(crate::flaw::FlawConsequence::StageLoss));
        app.handle_key(KeyCode::Enter);
        assert!(playing(&app).scene.full);
        app.advance_scene(Duration::from_millis(600));
        app.handle_key(KeyCode::Char(' '));
        let p = playing(&app);
        assert!(p.timeline.fault_times.contains(&Some(p.at)), "stopped at the fault");
        app.handle_key(KeyCode::Char(' '));
        assert_eq!(playing(&app).at, playing(&app).timeline.ending_start);
        app.handle_key(KeyCode::Char(' '));
        match &app.input_mode {
            InputMode::LaunchResult { record } => assert!(matches!(record.outcome, LaunchOutcome::Failure { .. })),
            other => panic!("the result comes next, got {other:?}"),
        }
        app.handle_key(KeyCode::Enter);
        assert!(matches!(app.input_mode, InputMode::Normal));
        assert_eq!(app.game.speed, GameSpeed::Normal);
    }

    /// Two scenes on one day play in turn, and the day's own news, which
    /// would give them away, waits for both.
    #[test]
    fn the_days_news_waits_for_its_scenes() {
        let mut app = rich_app();
        app.active_tab = Tab::Overview;
        app.game.speed = GameSpeed::Fast;
        let ending = crate::scene::SceneEnding::Lost("Gone".into());
        app.game.scenes = vec![crate::scene::tests::scene(3, &[2], ending, true); 2];
        app.show_scenes(vec![GameEvent::MissionStopped { mission: "Tug".into(), step: 1, reason: "Gone".into() }]);
        for _ in 0..2 {
            assert_eq!((app.active_tab, app.game.speed), (Tab::Overview, GameSpeed::Paused));
            let end = playing(&app).timeline.end;
            app.advance_scene(Duration::from_secs_f64(end + 0.01));
        }
        assert_eq!((app.active_tab, app.game.speed), (Tab::Events, GameSpeed::Fast));
        assert!(app.show.is_none());
    }

    /// Two landings on one day each get their own result, and the game
    /// waits for the player after them; a booster home safe has none and
    /// does not stop it.
    #[test]
    fn every_landing_has_its_own_result() {
        use crate::launch::{LandingOutcome, LandingRecord};
        use crate::scene::{tests::{descent, ways}, SceneEnding};
        let mut ways = ways();
        let ((moon, stack), (back, booster)) = (ways.remove(4), ways.remove(0));
        let landing = |name: &str| {
            let mut scene = descent(moon.clone(), stack.clone(), 2, false, SceneEnding::Good("Landed".into()));
            scene.record = Some(SceneRecord::Landing(LandingRecord {
                date: crate::calendar::GameDate::default_start(), rocket_name: name.into(), contract_id: None,
                destination: "lunar_surface".into(), payload_kg: 0.0, outcome: LandingOutcome::Landed,
                flaws_activated: Vec::new(), reserve_kg: None,
            }));
            scene
        };
        let mut app = rich_app();
        app.game.speed = GameSpeed::Fast;
        app.game.scenes = vec![landing("One"), landing("Two")];
        app.show_scenes(Vec::new());
        for name in ["One", "Two"] {
            let end = playing(&app).timeline.end;
            app.advance_scene(Duration::from_secs_f64(end + 0.01));
            assert!(matches!(&app.input_mode, InputMode::LandingResult { record } if record.rocket_name == name), "{:?}", app.input_mode);
            app.handle_key(KeyCode::Enter);
        }
        assert!(matches!(app.input_mode, InputMode::Normal) && app.show.is_none());
        assert_eq!(app.game.speed, GameSpeed::Paused);

        app.game.speed = GameSpeed::Fast;
        app.game.scenes = vec![descent(back, booster, 3, false, SceneEnding::Good("Back".into()))];
        app.show_scenes(Vec::new());
        app.sit_through();
        assert!(matches!(app.input_mode, InputMode::Normal));
        assert_eq!(app.game.speed, GameSpeed::Fast);
    }
}
