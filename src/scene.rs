//! Something risky that has just happened, step by step, for the screen
//! to play back (30_ANIMATIONS.md). The game puts a scene on
//! `GameState::scenes` as it resolves one; nothing here rolls anything,
//! and a moment of a scene depends only on the scene and the time.

use serde::{Deserialize, Serialize};

use crate::balance_config::{AnimationConfig, BodiesConfig};
use crate::flaw::FlawConsequence;
use crate::rocket::{Rocket, RocketDesign};
use crate::launch::{
    BoosterLanding, FlawActivation, FlightEvent, LandingOutcome, LandingRecord, LaunchOutcome, LaunchRecord, LaunchSimResult,
};
use crate::flight::Payload;
use crate::location::LocationId;
use crate::stage::{FlybackMode, Stage};

/// How many of each risky thing a design has done without a fault, up to
/// the number that makes it routine (§6.2).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CleanRuns {
    pub launches: u32,
    pub booster_returns: u32,
    /// On any surface.
    pub landings: u32,
    pub dockings: u32,
    /// In space.
    pub burns: u32,
    pub deploys: u32,
}

impl CleanRuns {
    /// A change that can bring new flaws: a modification, or an uprate
    /// on an engine the design uses. One more of each kind before it is
    /// routine again.
    pub fn risky_change(&mut self) {
        for runs in [
            &mut self.launches, &mut self.booster_returns, &mut self.landings,
            &mut self.dockings, &mut self.burns, &mut self.deploys,
        ] {
            *runs = runs.saturating_sub(1);
        }
    }

    /// Count one of a kind, and whether to show it in full: it is not
    /// routine yet, or something went wrong with it. One with a fault
    /// neither adds to `runs` nor takes from it.
    pub fn count(runs: &mut u32, clean: bool, cfg: &AnimationConfig) -> bool {
        let routine = *runs >= cfg.routine_after;
        if clean && !routine {
            *runs += 1;
        }
        !(clean && routine)
    }
}

/// One step of a scene and the faults that fired at it.
#[derive(Debug, Clone)]
pub struct SceneStep {
    pub event: FlightEvent,
    /// As the player reads it.
    pub name: String,
    pub faults: Vec<FlawActivation>,
}

/// How a scene ended, in the words of its record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SceneEnding {
    Good(String),
    /// It went on, the worse for it.
    Hurt(String),
    /// It never left the pad, and is still there.
    Held(String),
    Lost(String),
}

impl SceneEnding {
    fn landed(outcome: &LandingOutcome, good: &str) -> SceneEnding {
        match outcome {
            LandingOutcome::Landed => SceneEnding::Good(good.to_string()),
            LandingOutcome::HardLanding { reason } => SceneEnding::Hurt(reason.clone()),
            LandingOutcome::Crashed { reason } => SceneEnding::Lost(reason.clone()),
        }
    }

    pub fn words(&self) -> &str {
        match self {
            SceneEnding::Good(w) | SceneEnding::Hurt(w) | SceneEnding::Held(w) | SceneEnding::Lost(w) => w,
        }
    }

    pub fn is_good(&self) -> bool {
        matches!(self, SceneEnding::Good(_))
    }
}

/// The size of a stage, for drawing it.
#[derive(Debug, Clone, PartialEq)]
pub struct StageShape {
    pub diameter_m: f64,
    pub length_m: f64,
    pub engines: u32,
    /// Comes to a point: a side booster, or a capsule.
    pub pointed: bool,
    pub legs: bool,
    /// Grid fins: a booster that lands on its engines.
    pub fins: bool,
    /// Part of a vehicle only for where there is no air: bare tanks and
    /// struts in place of a smooth skin.
    pub vacuum: bool,
}

impl StageShape {
    /// A smooth stage with nothing on it.
    pub fn plain(diameter_m: f64, length_m: f64, engines: u32) -> StageShape {
        StageShape { diameter_m, length_m, engines, pointed: false, legs: false, fins: false, vacuum: false }
    }

    fn of(stage: &Stage, side: bool, bodies: &BodiesConfig) -> StageShape {
        StageShape {
            pointed: side || stage.heat_shield.is_some(), legs: stage.legs.is_some(),
            ..StageShape::plain(stage.body_diameter_m(bodies), stage.body_length_m(bodies), stage.engine_count)
        }
    }

    /// Stage `si` of group `gi`, as part of the whole vehicle.
    fn on(design: &RocketDesign, gi: usize, si: usize, bodies: &BodiesConfig) -> StageShape {
        let stage = &design.stage_groups[gi][si];
        let shape = StageShape::of(stage, si > 0, bodies);
        if design.is_vacuum_only() {
            // The same volume, squat.
            let fineness = bodies.vacuum_drawn_fineness.max(0.1);
            let diameter_m = (shape.diameter_m.powi(2) * shape.length_m / fineness).cbrt();
            return StageShape { diameter_m, length_m: diameter_m * fineness, pointed: false, vacuum: true, ..shape };
        }
        StageShape { fins: gi == 0 && design.stage_groups.len() > 1 && stage.flyback().is_some(), ..shape }
    }

    /// How wide it stands, legs and all.
    pub fn span_m(&self) -> f64 {
        self.diameter_m * if self.vacuum && self.legs { SPLAY } else { 1.0 }
    }
}

/// How far apart a vacuum-only lander's feet are, in widths of its body.
pub const SPLAY: f64 = 1.6;

/// The rocket's shape as it stood on the pad: its groups from the bottom
/// up, each with its core first and then its side boosters.
#[derive(Debug, Clone, PartialEq)]
pub struct Stack {
    pub groups: Vec<Vec<StageShape>>,
    /// The diameter of the nose on top, 0 for as wide as what is under
    /// it; `None` without one, for a capsule or a stage by itself.
    pub nose_m: Option<f64>,
}

impl Stack {
    pub fn of(design: &RocketDesign, bodies: &BodiesConfig) -> Stack {
        let capsule = design.stage_groups.last().is_some_and(|g| g.iter().any(|s| s.heat_shield.is_some()));
        let fairing = design.stage_groups.iter().flatten().filter_map(|s| s.fairing.as_ref()).map(|f| f.diameter_m).fold(0.0, f64::max);
        Stack {
            groups: design.stage_groups.iter().enumerate()
                .map(|(gi, g)| (0..g.len()).map(|si| StageShape::on(design, gi, si, bodies)).collect())
                .collect(),
            nose_m: (!capsule).then_some(fairing),
        }
    }

    /// What of a flight is still in one piece: the groups with a stage
    /// attached, its fairing long gone. One that is not there is left
    /// empty, so that a flight event's group still finds its own.
    pub fn in_flight(design: &RocketDesign, rocket: &Rocket, bodies: &BodiesConfig) -> Stack {
        let mut stack = Stack { nose_m: None, ..Stack::of(design, bodies) };
        for (gi, group) in stack.groups.iter_mut().enumerate() {
            if rocket.attached_stages_in(design, gi).next().is_none() {
                group.clear();
            }
        }
        stack
    }

    /// Give a stage that broke down its size back, from the design it was
    /// built to: with its last engine it loses its tanks
    /// (`Stage::disable`), which is where its size comes from.
    pub fn sized_as(&mut self, built: &RocketDesign, bodies: &BodiesConfig) {
        for (gi, (shapes, stages)) in self.groups.iter_mut().zip(&built.stage_groups).enumerate() {
            for (si, (shape, stage)) in shapes.iter_mut().zip(stages).enumerate() {
                if shape.engines == 0 && stage.engine_count > 0 {
                    *shape = StageShape { engines: 0, ..StageShape::on(built, gi, si, bodies) };
                }
            }
        }
    }
}

/// What a satellite packs into, kg per cubic metre, to draw it by.
const PACKED_KG_M3: f64 = 150.0;

/// Something a vehicle lets go of.
#[derive(Debug, Clone, PartialEq)]
pub struct Parcel {
    pub stack: Stack,
    /// Has solar panels to unfold: a satellite, and not a vehicle.
    pub panels: bool,
}

impl Parcel {
    /// `None` for a payload that weighs nothing.
    pub fn of(payload: &Payload, bodies: &BodiesConfig) -> Option<Parcel> {
        if let Payload::Spacecraft { design, rocket, .. } = payload {
            return Some(Parcel { stack: Stack::in_flight(design, rocket, bodies), panels: false });
        }
        let side = (payload.mass_kg() / PACKED_KG_M3).cbrt();
        let body = StageShape::plain(side, side * 1.3, 0);
        (side > 0.0).then(|| Parcel { stack: Stack { groups: vec![vec![body]], nose_m: None }, panels: true })
    }
}

/// What a vehicle comes down onto.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ground {
    Rock,
    Sea,
    /// A flyback booster's pad, and its recovery ship.
    Pad,
    Ship,
}

/// How a vehicle comes down: what it has for it, and onto what.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WayDown {
    pub air: bool,
    pub shield: bool,
    pub canopy: bool,
    /// Lands on its engines.
    pub burn: bool,
    pub legs: bool,
    pub ground: Ground,
}

impl WayDown {
    /// `stage` coming down onto the surface `on`.
    pub fn of(stage: &Stage, on: &str, air: bool) -> WayDown {
        let (canopy, legs, burn) = (stage.recovery.is_some() && air, stage.legs.is_some(), stage.landing.is_some());
        let sea = crate::location::DELTA_V_MAP.surface_properties(on).is_some_and(|p| p.has_oceans) && !legs && !burn;
        WayDown {
            air, shield: stage.heat_shield.is_some(), canopy, burn, legs,
            ground: if sea { Ground::Sea } else { Ground::Rock },
        }
    }
}

/// Which risky thing a scene is.
#[derive(Debug, Clone, PartialEq)]
pub enum SceneKind {
    Launch,
    Landing(WayDown),
    BoosterReturn(WayDown),
    /// Onto a craft of this shape, waiting at a place.
    Docking { target: Stack, at: LocationId },
    /// Stages that first fire on a later leg, or one let go on the way.
    Burn { from: LocationId },
    Deploy { parcels: Vec<Parcel>, at: LocationId },
}

/// What a docking looks like. All of it is the one `Rendezvous` event,
/// whose faults strike as the two are about to meet.
const DOCKING_STEPS: [&str; 3] = ["approach", "final approach", "contact"];
const DOCKING_FAULTS_AT: usize = 1;

/// The record of it, for the popup that follows.
#[derive(Debug, Clone)]
pub enum SceneRecord {
    Launch(LaunchRecord),
    Landing(LandingRecord),
}

/// Something risky, as the screen plays it.
#[derive(Debug, Clone)]
pub struct Scene {
    pub kind: SceneKind,
    pub vehicle: String,
    /// Where it is bound, as the player reads it.
    pub destination: String,
    pub stack: Stack,
    /// The steps it took, up to the one that ended it.
    pub steps: Vec<SceneStep>,
    /// The steps it would have taken after those.
    pub unreached: Vec<FlightEvent>,
    pub ending: SceneEnding,
    /// Shown at full length, and not at the routine one.
    pub full: bool,
    /// The result to show when it is over, when there is one yet: a
    /// launch that gets away has its record on arrival. A booster that
    /// is back needs none.
    pub record: Option<SceneRecord>,
}

impl Scene {
    pub fn launch(vehicle: &str, destination: &str, stack: Stack, sim: &LaunchSimResult, full: bool) -> Scene {
        // A booster's way back is not part of the climb.
        let climb = sim.events_reached.iter().copied().filter(|e| !e.is_booster());
        let steps = steps_of(climb, &sim.flaws_activated);
        let destination = crate::contract::destination_display_name(destination).to_string();
        Scene {
            kind: SceneKind::Launch,
            vehicle: vehicle.to_string(),
            stack,
            unreached: sim.planned_events[steps.len().min(sim.planned_events.len())..].to_vec(),
            steps,
            ending: match &sim.outcome {
                LaunchOutcome::Success => SceneEnding::Good(format!("On its way to {destination}")),
                LaunchOutcome::PartialFailure { reason } => SceneEnding::Hurt(reason.clone()),
                LaunchOutcome::Failure { reason } => SceneEnding::Lost(reason.clone()),
                LaunchOutcome::Scrubbed { reason, delay_days } =>
                    SceneEnding::Held(format!("Scrubbed: {reason}. A {delay_days}-day stand-down")),
            },
            destination,
            full,
            record: None,
        }
    }

    /// A vehicle coming down onto a surface, having got to `reached`.
    pub fn landing(stack: Stack, way: WayDown, reached: &[FlightEvent], record: &LandingRecord) -> Scene {
        let destination = crate::contract::destination_display_name(&record.destination).to_string();
        Scene {
            stack,
            steps: steps_of(reached.iter().copied(), &record.flaws_activated),
            unreached: crate::launch::landing_events(way.air)[reached.len()..].to_vec(),
            kind: SceneKind::Landing(way),
            vehicle: record.rocket_name.clone(),
            ending: SceneEnding::landed(&record.outcome, &format!("Landed on {destination}")),
            destination,
            full: true,
            record: Some(SceneRecord::Landing(record.clone())),
        }
    }

    /// A flyback booster's way back, `stage` as it was built.
    pub fn booster_return(stage: &Stage, back: &BoosterLanding, record: &LandingRecord, full: bool, bodies: &BodiesConfig) -> Scene {
        let (ground, destination) = match back.mode {
            FlybackMode::Downrange => (Ground::Ship, "Recovery Ship"),
            FlybackMode::ReturnToSite => (Ground::Pad, "Landing Pad"),
        };
        let clean = record.outcome == LandingOutcome::Landed && record.flaws_activated.is_empty();
        Scene {
            kind: SceneKind::BoosterReturn(WayDown { ground, ..WayDown::of(stage, &record.destination, true) }),
            vehicle: record.rocket_name.clone(),
            destination: destination.to_string(),
            stack: Stack { groups: vec![vec![StageShape { fins: true, ..StageShape::of(stage, back.stage_index > 0, bodies) }]], nose_m: None },
            steps: steps_of(back.reached.iter().copied(), &back.flaws_activated),
            unreached: crate::launch::BOOSTER_EVENTS[back.reached.len()..].to_vec(),
            ending: SceneEnding::landed(&back.outcome, &format!("Back on the {}", destination.to_lowercase())),
            full,
            record: (!clean).then(|| SceneRecord::Landing(record.clone())),
        }
    }

    /// `vehicle` docking onto `target`, each as it is now; `fired` is
    /// what was wrong with either's port. However it goes, they dock.
    pub fn docking(
        (vehicle, stack): (&str, Stack), (onto, target): (&str, Stack), at: LocationId, fired: &[FlawActivation], full: bool,
    ) -> Scene {
        Scene {
            kind: SceneKind::Docking { target, at },
            vehicle: vehicle.to_string(),
            destination: onto.to_string(),
            stack,
            steps: DOCKING_STEPS.iter().enumerate().map(|(i, name)| SceneStep {
                event: FlightEvent::Rendezvous, name: name.to_string(),
                faults: if i == DOCKING_FAULTS_AT { fired.to_vec() } else { Vec::new() },
            }).collect(),
            unreached: Vec::new(),
            ending: SceneEnding::Good(format!("Docked with {onto}")),
            full,
            record: None,
        }
    }

    /// The events `planned` of a burn from `from`, got as far as
    /// `reached`; `lost` is what destroyed the vehicle.
    pub fn burn(
        (vehicle, stack): (&str, Stack), (from, to): (LocationId, &str),
        planned: &[FlightEvent], reached: &[FlightEvent], fired: &[FlawActivation], lost: Option<&str>,
    ) -> Scene {
        let fires = planned.iter().any(|e| matches!(e, FlightEvent::Burn { .. }));
        Scene {
            kind: SceneKind::Burn { from },
            vehicle: vehicle.to_string(),
            destination: crate::contract::destination_display_name(to).to_string(),
            stack,
            steps: steps_of(reached.iter().copied(), fired),
            unreached: planned[reached.len()..].to_vec(),
            ending: match lost {
                Some(why) => SceneEnding::Lost(why.to_string()),
                None => SceneEnding::Good(if fires { "Burn complete" } else { "Stage let go" }.to_string()),
            },
            full: true,
            record: None,
        }
    }

    /// `parcels` let go at a place.
    pub fn deploy((vehicle, stack): (&str, Stack), parcels: Vec<Parcel>, at: LocationId, fired: &[FlawActivation]) -> Scene {
        let lost = fired.iter().find(|a| matches!(a.consequence, FlawConsequence::PayloadLoss));
        Scene {
            kind: SceneKind::Deploy { parcels, at },
            vehicle: vehicle.to_string(),
            destination: crate::contract::destination_display_name(at.name()).to_string(),
            stack,
            steps: vec![SceneStep {
                event: FlightEvent::PayloadDeploy, name: FlightEvent::PayloadDeploy.word(), faults: fired.to_vec(),
            }],
            unreached: Vec::new(),
            ending: match lost {
                Some(a) => SceneEnding::Lost(a.flaw_description.clone()),
                None => SceneEnding::Good(if at.surface().is_some() { "Payload set down" } else { "Payload released" }.to_string()),
            },
            full: true,
            record: None,
        }
    }

    /// Whether anything went wrong.
    pub fn trouble(&self) -> bool {
        !self.ending.is_good() || self.steps.iter().any(|s| !s.faults.is_empty())
    }
}

/// The steps `events` made, each with those of `fired` that struck then.
fn steps_of(events: impl Iterator<Item = FlightEvent>, fired: &[FlawActivation]) -> Vec<SceneStep> {
    events.map(|event| SceneStep {
        event, name: event.word(), faults: fired.iter().filter(|a| a.event == Some(event)).cloned().collect(),
    }).collect()
}

/// How large a share of the time a step gets.
fn share(event: FlightEvent) -> f64 {
    match event {
        FlightEvent::Burn { group: 0 } => 2.0,
        FlightEvent::Burn { .. } => 2.5,
        FlightEvent::Ignition { group: 0 } => 1.3,
        FlightEvent::Descent | FlightEvent::BoosterDescent => 1.3,
        FlightEvent::Landing | FlightEvent::BoosterLanding => 1.6,
        _ => 1.0,
    }
}

/// The countdown's share.
const COUNTDOWN_SHARE: f64 = 1.8;

/// How far into its step a fault strikes.
const FAULT_AT: f64 = 0.35;

/// When each part of a scene begins, in seconds from its start.
#[derive(Debug, Clone)]
pub struct Timeline {
    /// Each step's beginning; a launch's countdown is before the first.
    pub step_starts: Vec<f64>,
    pub ending_start: f64,
    pub end: f64,
    /// When the faults strike, for the steps that have any.
    pub fault_times: Vec<Option<f64>>,
    /// How long each is held, to be read.
    pub fault_s: f64,
}

impl Timeline {
    pub fn new(scene: &Scene, cfg: &AnimationConfig) -> Timeline {
        let (full, routine, lead) = match scene.kind {
            SceneKind::Launch => (cfg.launch_full_s, cfg.launch_routine_s, COUNTDOWN_SHARE),
            SceneKind::Landing(_) | SceneKind::BoosterReturn(_) => (cfg.landing_full_s, cfg.landing_routine_s, 0.0),
            SceneKind::Docking { .. } => (cfg.docking_full_s, cfg.docking_routine_s, 0.0),
            SceneKind::Burn { .. } | SceneKind::Deploy { .. } => (cfg.in_space_s, cfg.in_space_s, 0.0),
        };
        let (total, ending) = if scene.full { (full, cfg.ending_s) } else { (routine, cfg.ending_s * routine / full) };
        // Shared among all it would have taken, so that one cut short
        // does not play slower and give itself away.
        let shares: f64 = lead
            + scene.steps.iter().map(|s| s.event).chain(scene.unreached.iter().copied()).map(share).sum::<f64>();
        let unit = (total - ending).max(0.0) / shares;
        let mut at = lead * unit;
        let (mut step_starts, mut fault_times) = (Vec::new(), Vec::new());
        for step in &scene.steps {
            step_starts.push(at);
            let length = share(step.event) * unit;
            fault_times.push((!step.faults.is_empty()).then_some(at + length * FAULT_AT));
            at += length + cfg.fault_s * step.faults.len() as f64;
        }
        Timeline {
            step_starts,
            ending_start: at,
            end: at + ending + if scene.ending.is_good() { 0.0 } else { cfg.fault_s },
            fault_times,
            fault_s: cfg.fault_s,
        }
    }

    /// The step playing at `at`; `None` in the countdown.
    pub fn step_at(&self, at: f64) -> Option<usize> {
        self.step_starts.iter().rposition(|&start| start <= at)
    }

    /// How far through step `i` it is at `at`, 0 to 1.
    pub fn progress(&self, i: usize, at: f64) -> f64 {
        let end = self.step_starts.get(i + 1).copied().unwrap_or(self.ending_start);
        let start = self.step_starts[i];
        if end <= start { 1.0 } else { ((at - start) / (end - start)).clamp(0.0, 1.0) }
    }

    /// Where a key takes it from `at`: to the next fault, else to an
    /// ending that is not a good one, else out of the scene (`None`).
    pub fn skip_from(&self, at: f64, scene: &Scene) -> Option<f64> {
        let fault = self.fault_times.iter().flatten().copied().find(|&t| t > at);
        fault.or((!scene.ending.is_good() && at < self.ending_start).then_some(self.ending_start))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn events() -> Vec<FlightEvent> {
        crate::launch::ascent_events(&[0, 1], true)
    }

    fn shape(diameter_m: f64, engines: u32) -> StageShape {
        StageShape::plain(diameter_m, diameter_m * 10.0, engines)
    }

    /// A vacuum-only lander.
    pub(crate) fn lem() -> StageShape {
        StageShape { legs: true, vacuum: true, ..StageShape::plain(2.2, 2.0, 1) }
    }

    fn side() -> StageShape {
        StageShape { pointed: true, ..shape(1.6, 1) }
    }

    /// A two-stage launch that reached `reached` steps, a fault at each
    /// of `faulty`.
    pub(crate) fn scene(reached: usize, faulty: &[usize], ending: SceneEnding, full: bool) -> Scene {
        let fault = |event| FlawActivation {
            flaw_description: "Bearing seizes".into(), consequence: FlawConsequence::EngineLoss,
            source: "Engine E".into(), event: Some(event),
        };
        let all = events();
        Scene {
            kind: SceneKind::Launch,
            vehicle: "Test 1".into(), destination: "Low Earth Orbit".into(),
            stack: Stack {
                groups: vec![
                    vec![shape(3.9, 7), side(), side()],
                    vec![shape(2.4, 1)],
                ],
                nose_m: Some(3.0),
            },
            steps: all[..reached].iter().enumerate().map(|(i, &event)| SceneStep {
                event, name: event.word(), faults: if faulty.contains(&i) { vec![fault(event)] } else { Vec::new() },
            }).collect(),
            unreached: all[reached..].to_vec(),
            ending, full, record: None,
        }
    }

    /// A few ways down, each with what comes down that way: a booster to
    /// its ship and one to its pad, a capsule under a canopy, a Mars
    /// lander that has everything, a Moon lander, and nothing at all.
    pub(crate) fn ways() -> Vec<(SceneKind, Stack)> {
        let way = |air, shield, canopy, burn, legs, ground| WayDown { air, shield, canopy, burn, legs, ground };
        let one = |s: StageShape| Stack { groups: vec![vec![s]], nose_m: None };
        let capsule = |d: f64, l: f64| one(StageShape { pointed: true, ..StageShape::plain(d, l, 1) });
        vec![
            (SceneKind::BoosterReturn(way(true, false, false, true, true, Ground::Ship)), one(StageShape { legs: true, fins: true, ..shape(3.9, 7) })),
            (SceneKind::BoosterReturn(way(true, false, false, true, true, Ground::Pad)), one(side())),
            (SceneKind::Landing(way(true, true, true, false, false, Ground::Sea)), capsule(3.0, 3.0)),
            (SceneKind::Landing(way(true, true, true, true, true, Ground::Rock)), capsule(4.0, 1.6)),
            (SceneKind::Landing(way(false, false, false, true, true, Ground::Rock)), Stack {
                groups: vec![vec![shape(1.2, 1)], vec![shape(0.8, 1)]], nose_m: None,
            }),
            (SceneKind::Landing(way(false, false, false, true, true, Ground::Rock)), one(lem())),
            (SceneKind::Landing(way(true, false, false, false, false, Ground::Rock)), one(shape(0.0, 0))),
        ]
    }

    /// One of them that got through `reached` steps, with a fault at the
    /// last if `faulty`.
    pub(crate) fn descent(kind: SceneKind, stack: Stack, reached: usize, faulty: bool, ending: SceneEnding) -> Scene {
        let all = match &kind {
            SceneKind::Landing(way) => crate::launch::landing_events(way.air),
            _ => crate::launch::BOOSTER_EVENTS.to_vec(),
        };
        let reached = reached.min(all.len());
        let last = scene(1, &[0], SceneEnding::Good(String::new()), true).steps.remove(0).faults;
        Scene {
            kind, stack, ending, vehicle: "Test 1".into(), destination: "Down There".into(), full: true, record: None,
            steps: all[..reached].iter().enumerate().map(|(i, &event)| SceneStep {
                event, name: event.word(), faults: if faulty && i + 1 == reached { last.clone() } else { Vec::new() },
            }).collect(),
            unreached: all[reached..].to_vec(),
        }
    }

    /// A lander docking onto a longer ship at `at`, with so many faults.
    pub(crate) fn docking(at: &str, faults: usize, full: bool) -> Scene {
        let fired = vec![FlawActivation {
            flaw_description: "Capture ring rebounds".into(), consequence: FlawConsequence::ExtraDeltaV(40.0),
            source: "Rocket LEM S1".into(), event: Some(FlightEvent::Rendezvous),
        }; faults];
        let lem = Stack { groups: vec![vec![lem()]], nose_m: None };
        let ship = Stack {
            groups: vec![vec![shape(1.2, 1)], vec![StageShape { pointed: true, ..StageShape::plain(1.4, 2.5, 0) }]],
            nose_m: None,
        };
        Scene::docking(("LEM 1", lem), ("CSM 1", ship), LocationId::of(at), &fired, full)
    }

    /// A burn from `from` of a craft whose first stage may be spent and
    /// still on it, that got through `reached` events.
    pub(crate) fn burn(from: &str, spent: bool, reached: usize, faulty: bool, lost: Option<&str>) -> Scene {
        let planned = crate::launch::ascent_events(&[usize::from(spent)], false);
        let reached = &planned[..reached.min(planned.len())];
        let mut fired = scene(1, &[0], SceneEnding::Good(String::new()), true).steps.remove(0).faults;
        fired[0].event = reached.last().copied();
        let stack = Stack { groups: vec![vec![shape(2.4, 1)], if spent { vec![shape(1.6, 1)] } else { Vec::new() }], nose_m: None };
        Scene::burn(("Tug 1", stack), (LocationId::of(from), "lunar_orbit"), &planned, reached, if faulty { &fired } else { &[] }, lost)
    }

    /// A satellite, a second if `two`, and a lander let go at `at`.
    pub(crate) fn deploy(at: &str, two: bool, loses: bool) -> Scene {
        let bodies = BodiesConfig::default();
        let sat = |kg| Parcel::of(&Payload::TestMass { mass_kg: kg }, &bodies).unwrap();
        let mut parcels = vec![sat(900.0)];
        if two {
            parcels.insert(0, Parcel { stack: Stack { groups: vec![vec![lem()]], nose_m: None }, panels: false });
            parcels.push(sat(300.0));
        }
        let fired = [FlawActivation {
            flaw_description: "Clamp band hangs up".into(), consequence: FlawConsequence::PayloadLoss,
            source: "Rocket Tug S1".into(), event: Some(FlightEvent::PayloadDeploy),
        }];
        Scene::deploy(("Tug 1", Stack { groups: vec![vec![shape(1.8, 1)]], nose_m: None }), parcels, LocationId::of(at), if loses { &fired } else { &[] })
    }

    /// Three clean runs make it routine; one with a fault counts for
    /// nothing either way and is always shown in full; a risky change
    /// costs one.
    #[test]
    fn three_clean_runs_make_it_routine() {
        let cfg = AnimationConfig::default();
        let mut clean = CleanRuns::default();
        let fly = |clean: &mut CleanRuns, ok| CleanRuns::count(&mut clean.launches, ok, &cfg);
        assert_eq!([true, false, true, true].map(|ok| fly(&mut clean, ok)), [true; 4]);
        assert!(!fly(&mut clean, true), "the fourth clean one is routine");
        assert!(fly(&mut clean, false), "a fault is shown in full");
        assert!(!fly(&mut clean, true), "and it stays routine");
        clean.risky_change();
        assert_eq!([true, true].map(|ok| fly(&mut clean, ok)), [true, false]);
        let mut fresh = CleanRuns::default();
        fresh.risky_change();
        assert_eq!(fresh, CleanRuns::default());
    }

    #[test]
    fn a_scene_takes_the_time_it_is_given() {
        let cfg = AnimationConfig::default();
        let good = || SceneEnding::Good("Away".into());
        let end = |s: &Scene| Timeline::new(s, &cfg).end;
        assert!((end(&scene(6, &[], good(), true)) - cfg.launch_full_s).abs() < 1e-9);
        assert!((end(&scene(6, &[], good(), false)) - cfg.launch_routine_s).abs() < 1e-9);
        assert!((end(&scene(6, &[1, 4], good(), true)) - cfg.launch_full_s - 2.0 * cfg.fault_s).abs() < 1e-9);
        // Cut short, it runs at the pace of a whole one until then.
        let (whole, lost) = (scene(6, &[], good(), true), scene(3, &[2], SceneEnding::Lost("Gone".into()), true));
        let (whole, lost) = (Timeline::new(&whole, &cfg), Timeline::new(&lost, &cfg));
        assert_eq!(whole.step_starts[..3], lost.step_starts[..]);
        assert_eq!((whole.step_at(0.0), whole.step_at(whole.step_starts[2])), (None, Some(2)));
    }

    /// A key goes from fault to fault, and then to the end.
    #[test]
    fn skipping_stops_at_every_fault() {
        let cfg = AnimationConfig::default();
        let s = scene(6, &[1, 4], SceneEnding::Good("Away".into()), true);
        let t = Timeline::new(&s, &cfg);
        let first = t.skip_from(0.6, &s).unwrap();
        assert_eq!(t.step_at(first), Some(1));
        let second = t.skip_from(first, &s).unwrap();
        assert_eq!(t.step_at(second), Some(4));
        assert_eq!(t.skip_from(second, &s), None);
        // One that falls short with nothing broken still says so.
        let s = scene(6, &[], SceneEnding::Lost("Short".into()), true);
        let t = Timeline::new(&s, &cfg);
        assert_eq!(t.skip_from(0.6, &s), Some(t.ending_start));
        assert_eq!(t.skip_from(t.ending_start, &s), None);
    }
}
