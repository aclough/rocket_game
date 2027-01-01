use rand::Rng;
use rand::rngs::StdRng;
use serde::{Serialize, Deserialize};

use crate::calendar::GameDate;
use crate::company::Company;
use crate::contract::ContractId;
use crate::engine::EngineId;
use crate::engine_project::{EngineProject, EngineSource};
use crate::flaw::{Flaw, FlawConsequence, FlawId, FlawPhase, FlawTrigger};
use crate::reactor::ReactorId;
use crate::rocket::{DesignPerformance, Rocket, RocketDesign};
use crate::rocket_project::RocketProjectId;
use crate::stage::Stage;
use crate::third_party::ContractedEngine;
use crate::manufacturing::StageEngineFlaws;

// ── Flaw snapshots and rolls ─────────────────────────────────────────
//
// Flaws live on projects; vehicles are built from copies of those
// designs. When a vehicle fires a stage or sits through a day, the
// flaws that can bite it are looked up here — snapshotted so the roll
// can mutate the vehicle without holding a borrow on the company — and
// rolled by one function per kind of roll, whether the vehicle is on
// the pad, in transit, or parked.

/// The part a flaw lives on, and how to find it again to mark it
/// discovered.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FlawOwner {
    Engine { source: EngineSource, engine_id: EngineId },
    Rocket(RocketProjectId),
    Reactor(ReactorId),
}

/// A flaw snapshotted from its project.
#[derive(Debug, Clone)]
pub struct FlawRef {
    pub owner: FlawOwner,
    pub flaw_index: usize,
    pub id: FlawId,
    /// For a vehicle's engine snapshot: the (group, stage) the engines
    /// carrying this flaw are built into. Two stages on the same engine
    /// design each carry their own copy, and each copy rolls for its own
    /// stage only. `None` for live tables (endurance, reactors).
    pub stage: Option<(usize, usize)>,
    pub trigger: FlawTrigger,
    pub phase: FlawPhase,
    pub stage_group: Option<usize>,
    pub activation_chance: f64,
    pub daily_rate: f64,
    pub consequence: FlawConsequence,
    pub description: String,
    /// When it can roll (25_2_EDL_CORE.md §5.1).
    pub arms: crate::flaw::Arms,
}

impl FlawRef {
    fn from(owner: FlawOwner, flaw_index: usize, flaw: &crate::flaw::Flaw) -> Self {
        FlawRef {
            owner,
            flaw_index,
            id: flaw.id,
            stage: None,
            trigger: flaw.trigger,
            phase: flaw.phase,
            stage_group: flaw.stage_group,
            activation_chance: flaw.activation_chance,
            daily_rate: flaw.daily_rate(),
            consequence: flaw.consequence.clone(),
            description: flaw.description.clone(),
            arms: flaw.arms,
        }
    }
}

/// The landing burn actually being flown, for the flaws that arm on a
/// hoverslam (25_2_EDL_CORE.md §5.1): its excess acceleration over local
/// gravity and the ceiling it is judged against.
#[derive(Debug, Clone, Copy)]
pub struct LandingRoll {
    pub excess_m_s2: f64,
    pub ceiling_m_s2: f64,
}

/// A flaw's chance at this event, or `None` when it is not armed: an
/// always-on flaw at its own chance; a hoverslam flaw only on a landing
/// whose excess is over its threshold, then scaled up with the excess
/// past it towards the ceiling.
fn armed_chance(arms: crate::flaw::Arms, chance: f64, landing: Option<LandingRoll>) -> Option<f64> {
    match arms {
        crate::flaw::Arms::Always => Some(chance),
        crate::flaw::Arms::HoverslamOver { excess_m_s2: threshold } => {
            let l = landing?;
            if l.excess_m_s2 <= threshold {
                return None;
            }
            let span = (l.ceiling_m_s2 - threshold).max(1e-9);
            Some((chance * (1.0 + (l.excess_m_s2 - threshold) / span)).min(1.0))
        }
    }
}

/// Every live-project flaw the fleet can suffer by the day, by the kind
/// of part it lives on. Per-flight engine and rocket flaws are not here:
/// a vehicle rolls those from its own snapshots
/// (`engine_flaw_table_from`, `rocket_flaw_table`).
pub struct FlawTables {
    /// Rocket projects' endurance (`PerDay`) flaws only.
    pub rockets: Vec<FlawRef>,
    /// Reactor projects; every flaw, both triggers.
    pub reactors: Vec<FlawRef>,
}

impl FlawTables {
    pub fn snapshot(company: &Company) -> Self {
        FlawTables {
            rockets: company.rocket_projects.iter()
                .flat_map(|rp| rp.flaws.iter().enumerate()
                    .filter(|(_, f)| f.trigger == FlawTrigger::PerDay)
                    .map(move |(fi, f)| FlawRef::from(FlawOwner::Rocket(rp.project_id), fi, f)))
                .collect(),
            reactors: company.reactor_projects.iter()
                .flat_map(|rp| rp.flaws.iter().enumerate()
                    .map(move |(fi, f)| FlawRef::from(FlawOwner::Reactor(rp.design.id), fi, f)))
                .collect(),
        }
    }
}

/// The engine flaws built into a vehicle, as a table: one owner per
/// stage's engine, so a discovery finds its way back to the project.
pub fn engine_flaw_table_from(snapshots: &[StageEngineFlaws]) -> Vec<FlawRef> {
    let mut table = Vec::new();
    for snap in snapshots {
        let owner = FlawOwner::Engine { source: snap.source, engine_id: snap.engine_id };
        table.extend(snap.flaws.iter().enumerate().map(|(fi, f)| {
            let mut r = FlawRef::from(owner, fi, f);
            r.stage = Some((snap.group_index, snap.stage_index));
            r
        }));
    }
    table
}

/// Engine snapshots for a design taken from its projects as they are
/// now: what a vehicle built today would carry. Used to fill in
/// vehicles from before snapshots existed, and by tests.
pub fn engine_snapshots_for(
    design: &RocketDesign, engine_projects: &[EngineProject], contracted_engines: &[ContractedEngine],
) -> Vec<StageEngineFlaws> {
    let mut out = Vec::new();
    for (gi, group) in design.stage_groups.iter().enumerate() {
        for (si, stage) in group.iter().enumerate() {
            if let Some(ep) = engine_projects.iter().find(|ep| ep.design.id == stage.engine.id) {
                out.push(StageEngineFlaws {
                    group_index: gi, stage_index: si,
                    source: EngineSource::PlayerDesign(ep.project_id), engine_id: ep.design.id,
                    revision: ep.revision, flaws: ep.flaws.clone(),
                });
            } else if let Some(ce) = contracted_engines.iter().find(|ce| ce.design.id == stage.engine.id) {
                out.push(StageEngineFlaws {
                    group_index: gi, stage_index: si,
                    source: EngineSource::Contracted(ce.id), engine_id: ce.design.id,
                    revision: 0, flaws: ce.flaws.clone(),
                });
            }
        }
    }
    out
}

/// What one round of flaw rolls did to a vehicle.
#[derive(Debug, Default)]
pub struct FlawRoll {
    /// Every flaw that fired, in order.
    pub activations: Vec<FlawActivation>,
    /// The same flaws, as (owner, index, id) for marking them
    /// discovered. Live tables are addressed by index; a vehicle's
    /// snapshot may be older than its project, so rocket flaws are
    /// found again by id.
    pub discoveries: Vec<(FlawOwner, usize, FlawId)>,
    /// Set when a `StageLoss` fired: the vehicle is gone and the roll
    /// stopped there, since nothing after the loss can be observed.
    pub lost: Option<String>,
    /// Set when a `PadAbort` fired: the launch is called off, with the
    /// flaw's words and the stand-down in days.
    pub scrub: Option<(String, u32)>,
    /// Extra bus draw the roll put on the vehicle (`PowerDraw`), watts.
    pub extra_draw_w: f64,
    /// Delta-v the roll costs a docking (`ExtraDeltaV`), m/s.
    pub extra_dv_m_s: f64,
}

/// A moment in a flight at which flaws roll, in the order
/// `ascent_events` walks them (22_FLAWS.md §3.12) and, on a surface
/// arrival, `landing_events` (25_2_EDL_CORE.md §2.1). Groups index the
/// design's `stage_groups`; players read them one-based.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FlightEvent {
    Ignition { group: usize },
    MaxQ,
    Burn { group: usize },
    Separation { group: usize },
    PayloadDeploy,
    /// Atmospheric entry, arriving at a surface with air.
    Entry,
    /// Chutes or the braking burn.
    Descent,
    /// Touchdown.
    Landing,
    /// A flyback booster's way back after separation (25_3_REUSE.md
    /// §2.3): the flip and the entry burn, the descent, the touchdown —
    /// the first group's events, flown while the rest goes on.
    BoosterEntry,
    BoosterDescent,
    BoosterLanding,
    /// Docking with another craft (28_2_DOCKING_AND_CARGO.md §2). Not
    /// part of a flight: it rolls when the two meet.
    Rendezvous,
}

impl FlightEvent {
    /// The flaw phase that rolls at this event.
    pub fn phase(self) -> FlawPhase {
        match self {
            FlightEvent::Ignition { .. } => FlawPhase::Ignition,
            FlightEvent::MaxQ => FlawPhase::MaxQ,
            FlightEvent::Burn { .. } => FlawPhase::Burn,
            FlightEvent::Separation { .. } => FlawPhase::Separation,
            FlightEvent::PayloadDeploy => FlawPhase::PayloadDeploy,
            FlightEvent::Entry | FlightEvent::BoosterEntry => FlawPhase::Entry,
            FlightEvent::Descent | FlightEvent::BoosterDescent => FlawPhase::Descent,
            FlightEvent::Landing | FlightEvent::BoosterLanding => FlawPhase::Landing,
            FlightEvent::Rendezvous => FlawPhase::Rendezvous,
        }
    }

    /// The stage group whose hardware is on the line: max-Q is the
    /// first stage's moment, payload deploy and the landing the last's.
    pub fn group(self, design: &RocketDesign) -> usize {
        match self {
            FlightEvent::Ignition { group } | FlightEvent::Burn { group } | FlightEvent::Separation { group } => group,
            FlightEvent::MaxQ | FlightEvent::BoosterEntry | FlightEvent::BoosterDescent | FlightEvent::BoosterLanding => 0,
            FlightEvent::PayloadDeploy | FlightEvent::Entry | FlightEvent::Descent | FlightEvent::Landing | FlightEvent::Rendezvous =>
                design.stage_groups.len().saturating_sub(1),
        }
    }

    /// As the player reads it: "S1 ignition", "max-Q", "S2 separation",
    /// "entry".
    pub fn word(self) -> String {
        match self {
            FlightEvent::MaxQ => "max-Q".to_string(),
            FlightEvent::PayloadDeploy | FlightEvent::Entry | FlightEvent::Descent | FlightEvent::Landing | FlightEvent::Rendezvous =>
                self.phase().word().to_string(),
            FlightEvent::BoosterEntry | FlightEvent::BoosterDescent | FlightEvent::BoosterLanding =>
                format!("booster {}", self.phase().word()),
            other => format!("S{} {}", other.group_index() + 1, other.phase().word()),
        }
    }

    /// Which group a launch's event is about.
    pub(crate) fn group_index(self) -> usize {
        match self {
            FlightEvent::Ignition { group } | FlightEvent::Burn { group } | FlightEvent::Separation { group } => group,
            FlightEvent::MaxQ | FlightEvent::PayloadDeploy
            | FlightEvent::Entry | FlightEvent::Descent | FlightEvent::Landing
            | FlightEvent::BoosterEntry | FlightEvent::BoosterDescent | FlightEvent::BoosterLanding
            | FlightEvent::Rendezvous => 0,
        }
    }

    /// Whether this is a flyback booster's event.
    pub fn is_booster(self) -> bool {
        matches!(self, FlightEvent::BoosterEntry | FlightEvent::BoosterDescent | FlightEvent::BoosterLanding)
    }

    /// Whether this is an entry, descent or landing event.
    pub fn is_landing(self) -> bool {
        matches!(self, FlightEvent::Entry | FlightEvent::Descent | FlightEvent::Landing)
            || self.is_booster()
    }
}

/// A flyback booster's events after separation (25_3_REUSE.md §2.3).
pub const BOOSTER_EVENTS: [FlightEvent; 3] = [FlightEvent::BoosterEntry, FlightEvent::BoosterDescent, FlightEvent::BoosterLanding];

/// The events of coming down onto a surface, before the payload is
/// released: entry only where there is air to enter, then the descent
/// and the touchdown (25_2_EDL_CORE.md §2.1).
pub fn landing_events(atmosphere: bool) -> Vec<FlightEvent> {
    let mut events = Vec::with_capacity(3);
    if atmosphere {
        events.push(FlightEvent::Entry);
    }
    events.push(FlightEvent::Descent);
    events.push(FlightEvent::Landing);
    events
}

/// The events of a burn that fires `groups` in order: each group
/// ignites and burns; before an upper group ignites, the group below
/// it separates; the first group of an atmospheric ascent passes
/// max-Q after ignition. `groups` is what the first leg's burn fires
/// (`ascent_groups`), or the new groups of a later leg.
pub fn ascent_events(groups: &[usize], atmosphere: bool) -> Vec<FlightEvent> {
    let mut events = Vec::new();
    for (k, &group) in groups.iter().enumerate() {
        if group > 0 {
            events.push(FlightEvent::Separation { group: group - 1 });
        }
        events.push(FlightEvent::Ignition { group });
        if k == 0 && group == 0 && atmosphere {
            events.push(FlightEvent::MaxQ);
        }
        events.push(FlightEvent::Burn { group });
    }
    events
}

/// The stage groups a launch to `destination` fires before it is in
/// orbit: the first leg of the planned route, flown on a fresh copy of
/// the design. Everything here rolls on the pad as one timeline; a
/// group that first fires on a later leg rolls then.
pub fn ascent_groups(design: &RocketDesign, destination: &str, payload_kg: f64, from: &str) -> Vec<usize> {
    let route = crate::flight::plan_mission_route(design, payload_kg, from, &crate::contract::Mission::to(destination));
    ascent_groups_for_route(design, route.as_ref().map_or(&[], |r| r.legs.as_slice()), payload_kg, from)
}

/// `ascent_groups` for a route already planned: the groups the first
/// leg's burn fires.
pub fn ascent_groups_for_route(design: &RocketDesign, legs: &[crate::flight::FlightLeg], payload_kg: f64, from: &str) -> Vec<usize> {
    let fallback = || if design.stage_groups.is_empty() { Vec::new() } else { vec![0] };
    let Some(first) = legs.first() else { return fallback() };
    let mut probe = design.instantiate(crate::rocket::RocketId(0), payload_kg);
    let burn = probe.burn_sequential(design, first.delta_v_cost, from);
    let mut groups = burn.groups_burned;
    groups.sort_unstable();
    groups.dedup();
    if groups.is_empty() { fallback() } else { groups }
}

/// The flaws of one rocket design as a table, for the vehicle's own
/// snapshot (inventory item or flight) rather than the live project.
pub fn rocket_flaw_table(project_id: RocketProjectId, flaws: &[Flaw]) -> Vec<FlawRef> {
    flaws.iter().enumerate()
        .map(|(fi, f)| FlawRef::from(FlawOwner::Rocket(project_id), fi, f))
        .collect()
}

/// Roll everything that can bite at `event`: the engine flaws of that
/// phase on every stage of the event's group (each scaled by the
/// stage's engine count, `1 - (1-p)^n`), then the rocket flaws of that
/// phase whose stage group it is. A hit is applied to the stage; a
/// `StageLoss` ends the roll, since nothing after the loss can be
/// observed.
pub fn roll_event_flaws(
    rng: &mut StdRng,
    design: &mut RocketDesign,
    event: FlightEvent,
    engines: &[FlawRef],
    rockets: &[FlawRef],
    on_pad: bool,
) -> FlawRoll {
    roll_event_flaws_in(rng, design, event, engines, rockets, on_pad, None, None)
}

/// `roll_event_flaws` on a landing: `landing` is the burn being flown,
/// which arms the hoverslam flaws and scales them (25_2_EDL_CORE.md
/// §5.1); `None` leaves them unarmed. `alone` is a stage of the event's
/// group flying by itself, a booster on its way back: only its engines
/// roll, and whatever fires lands on it.
#[allow(clippy::too_many_arguments)] // the plain roll plus the landing
pub fn roll_event_flaws_in(
    rng: &mut StdRng,
    design: &mut RocketDesign,
    event: FlightEvent,
    engines: &[FlawRef],
    rockets: &[FlawRef],
    on_pad: bool,
    landing: Option<LandingRoll>,
    alone: Option<usize>,
) -> FlawRoll {
    let mut roll = FlawRoll::default();
    let phase = event.phase();
    let gi = event.group(design);
    // A pad abort can only happen on the pad, at the first ignition.
    let pad_aborts_roll = on_pad && event == (FlightEvent::Ignition { group: 0 });
    let Some(group) = design.stage_groups.get(gi) else { return roll };
    let stage_count = group.len();
    if stage_count == 0 {
        return roll;
    }
    let last_group = design.stage_groups.len() - 1;

    for si in (0..stage_count).filter(|si| alone.is_none_or(|a| a == *si)) {
        let (engine_id, engine_count, engine_name) = {
            let stage = &design.stage_groups[gi][si];
            (stage.engine.id, stage.engine_count, stage.engine.name.clone())
        };
        for flaw in engines.iter().filter(|f| f.phase == phase && match f.stage {
            Some(stage) => stage == (gi, si),
            None => matches!(f.owner, FlawOwner::Engine { engine_id: id, .. } if id == engine_id),
        }) {
            if matches!(flaw.consequence, FlawConsequence::PadAbort { .. }) && !pad_aborts_roll {
                continue;
            }
            let Some(chance) = armed_chance(flaw.arms, flaw.activation_chance, landing) else { continue };
            let effective_p = 1.0 - (1.0 - chance).powi(engine_count as i32);
            if rng.gen::<f64>() < effective_p {
                roll.activations.push(FlawActivation {
                    flaw_description: flaw.description.clone(),
                    consequence: flaw.consequence.clone(),
                    source: engine_source(&engine_name),
                    event: Some(event),
                });
                roll.discoveries.push((flaw.owner, flaw.flaw_index, flaw.id));
                if roll.apply(design, &flaw.consequence, gi, si, &flaw.description) {
                    return roll;
                }
            }
        }
    }

    for flaw in rockets.iter().filter(|f| f.trigger == FlawTrigger::PerFlight && f.phase == phase
        && f.stage_group.map_or(gi == 0, |g| g.min(last_group) == gi))
    {
        if matches!(flaw.consequence, FlawConsequence::PadAbort { .. }) && !pad_aborts_roll {
            continue;
        }
        let Some(chance) = armed_chance(flaw.arms, flaw.activation_chance, landing) else { continue };
        if rng.gen::<f64>() >= chance {
            continue;
        }
        let si = match alone {
            Some(si) => si,
            None if stage_count > 1 => rng.gen_range(0..stage_count),
            None => 0,
        };
        let source = rocket_source(&design.stage_groups[gi][si].name);
        roll.activations.push(FlawActivation {
            flaw_description: flaw.description.clone(),
            consequence: flaw.consequence.clone(),
            source,
            event: Some(event),
        });
        roll.discoveries.push((flaw.owner, flaw.flaw_index, flaw.id));
        if roll.apply(design, &flaw.consequence, gi, si, &flaw.description) {
            return roll;
        }
    }
    roll
}

impl FlawRoll {
    /// Put a fired consequence onto the vehicle. Returns true when the
    /// roll must stop: the vehicle is lost, or the launch is scrubbed.
    fn apply(&mut self, design: &mut RocketDesign, consequence: &FlawConsequence, gi: usize, si: usize, words: &str) -> bool {
        match consequence {
            FlawConsequence::StageLoss => {
                apply_consequence_to_stage(design, consequence, gi, si);
                self.lost = Some(words.to_string());
                true
            }
            FlawConsequence::PadAbort { delay_days } => {
                self.scrub = Some((words.to_string(), *delay_days));
                true
            }
            FlawConsequence::PowerDraw(w) => {
                self.extra_draw_w += w;
                false
            }
            FlawConsequence::ExtraDeltaV(dv) => {
                self.extra_dv_m_s += dv;
                false
            }
            other => {
                apply_consequence_to_stage(design, other, gi, si);
                false
            }
        }
    }
}

/// A random stage still attached to a flying vehicle, as (group, stage).
fn random_attached_stage(rng: &mut StdRng, design: &RocketDesign, rocket: &Rocket) -> Option<(usize, usize)> {
    let attached: Vec<(usize, usize)> = rocket.attached_stages(design)
        .map(|(gi, si, _, _)| (gi, si))
        .collect();
    if attached.is_empty() {
        return None;
    }
    Some(attached[rng.gen_range(0..attached.len())])
}

/// One day of a vehicle's endurance flaws: each `PerDay` flaw of its
/// rocket design fires at its daily rate, on a random attached stage.
/// Stops at a `StageLoss`. Shared by flights in transit and parked
/// spacecraft, so a vehicle ages the same way wherever it is.
pub fn roll_endurance_flaws(
    rng: &mut StdRng,
    design: &mut RocketDesign,
    rocket: &Rocket,
    project_id: RocketProjectId,
    table: &[FlawRef],
) -> FlawRoll {
    let mut roll = FlawRoll::default();
    for flaw in table.iter().filter(|f| f.owner == FlawOwner::Rocket(project_id)) {
        if rng.gen::<f64>() >= flaw.daily_rate {
            continue;
        }
        let Some((gi, si)) = random_attached_stage(rng, design, rocket) else { continue };
        let source = rocket_source(&design.stage_groups[gi][si].name);
        apply_consequence_to_stage(design, &flaw.consequence, gi, si);
        roll.activations.push(FlawActivation {
            flaw_description: flaw.description.clone(),
            consequence: flaw.consequence.clone(),
            source,
            event: None,
        });
        roll.discoveries.push((flaw.owner, flaw.flaw_index, flaw.id));
        if matches!(flaw.consequence, FlawConsequence::StageLoss) {
            roll.lost = Some(flaw.description.clone());
            break;
        }
    }
    roll
}

/// Engines destroyed by flow separation when a stage fires into
/// `ambient` pressure with a nozzle built for less.
#[derive(Debug, Clone, Copy)]
pub struct OverexpansionLoss {
    pub engines_lost: u32,
    pub engines_before: u32,
    pub exit_pressure_pa: f64,
}

/// Roll each of the stage's engines independently at its overexpansion
/// destruction risk and take the losses off the stage — all of them
/// gone disables it. `None` when the nozzle is safely matched.
pub fn roll_overexpansion(
    rng: &mut StdRng, stage: &mut Stage, ambient_pa: f64, nozzle_cfg: &crate::balance_config::NozzleConfig,
) -> Option<OverexpansionLoss> {
    let risk = stage.engine.overexpansion_destruction_risk(ambient_pa, nozzle_cfg);
    if risk <= 0.0 {
        return None;
    }
    let engines_before = stage.engine_count;
    let engines_lost = (0..engines_before).filter(|_| rng.gen::<f64>() < risk).count() as u32;
    if engines_lost == 0 {
        return None;
    }
    let exit_pressure_pa = stage.engine.exit_pressure_pa();
    if engines_lost >= engines_before {
        stage.disable();
    } else {
        stage.engine_count -= engines_lost;
    }
    Some(OverexpansionLoss { engines_lost, engines_before, exit_pressure_pa })
}

/// Record of a flaw that activated during a launch.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FlawActivation {
    pub flaw_description: String,
    pub consequence: FlawConsequence,
    /// Whose flaw it was, as the player reads it: "Engine Merlin",
    /// "Rocket Upgoer 5 S1", "Reactor Kilopower". (Saved as
    /// `engine_name` before rocket and reactor flaws stopped borrowing
    /// the first stage's engine name.)
    #[serde(alias = "engine_name")]
    pub source: String,
    /// The flight event it fired at, when it fired at one: the launch
    /// popup lists the ascent in this order. `None` for endurance and
    /// reactor rolls, and for records from before events existed.
    #[serde(default)]
    pub event: Option<FlightEvent>,
}

/// `FlawActivation::source` for an engine flaw.
pub fn engine_source(engine_name: &str) -> String {
    format!("Engine {engine_name}")
}

/// `FlawActivation::source` for a rocket flaw on a stage.
pub fn rocket_source(stage_name: &str) -> String {
    format!("Rocket {stage_name}")
}

/// Record of a launch attempt.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LaunchRecord {
    pub launch_date: GameDate,
    pub rocket_name: String,
    pub contract_id: Option<ContractId>,
    pub destination: String,
    pub payload_kg: f64,
    pub outcome: LaunchOutcome,
    pub flaws_activated: Vec<FlawActivation>,
    /// How each flyback booster's way back ended (25_3_REUSE.md §2.3);
    /// their own `LandingRecord`s are in the landing history.
    #[serde(default)]
    pub boosters: Vec<BoosterRecord>,
}

/// One flyback booster's line in a [`LaunchRecord`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoosterRecord {
    /// "booster", or "booster 2" where several fly back.
    pub label: String,
    pub outcome: LandingOutcome,
    /// What it held back for its way home, kg (25_4_FLIGHT_RESERVE.md
    /// §2.3); `None` on a launch from before that was recorded.
    pub reserve_kg: Option<f64>,
}

/// Record of a landing on a surface: how the entry, descent and
/// touchdown went (25_2_EDL_CORE.md §2.1). The launch that put the
/// vehicle up has its own `LaunchRecord`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LandingRecord {
    pub date: GameDate,
    pub rocket_name: String,
    pub contract_id: Option<ContractId>,
    pub destination: String,
    pub payload_kg: f64,
    pub outcome: LandingOutcome,
    /// The flaws that fired on the way down, in order.
    pub flaws_activated: Vec<FlawActivation>,
    /// A flyback booster's reserve for this way home, kg; `None` for
    /// a landing that is not a booster's (25_4_FLIGHT_RESERVE.md §2.3).
    #[serde(default)]
    pub reserve_kg: Option<f64>,
}

/// How a landing ended.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum LandingOutcome {
    Landed,
    /// Down in one piece but hard or off target: the contract pays its
    /// partial fraction, the vehicle is damaged.
    HardLanding { reason: String },
    /// Vehicle and cargo lost on the way down.
    Crashed { reason: String },
}

impl LandingOutcome {
    /// One line for the log and the record list.
    pub fn summary(&self) -> String {
        match self {
            LandingOutcome::Landed => "landed".to_string(),
            LandingOutcome::HardLanding { reason } => format!("hard landing: {reason}"),
            LandingOutcome::Crashed { reason } => format!("crashed: {reason}"),
        }
    }
}

/// Outcome of a launch.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum LaunchOutcome {
    Success,
    PartialFailure { reason: String },
    Failure { reason: String },
    /// Called off at first ignition by a pad-abort flaw; the vehicle is
    /// back on the shelf, grounded for the stand-down.
    Scrubbed { reason: String, delay_days: u32 },
}

/// Result of simulating a launch, before applying to game state.
pub struct LaunchSimResult {
    pub outcome: LaunchOutcome,
    pub flaws_activated: Vec<FlawActivation>,
    /// The design after flaw degradation (what's actually flying).
    pub degraded_design: RocketDesign,
    /// Engine flaws that fired, by owner and id, to mark discovered on
    /// their projects (the vehicle's snapshot may be older than them).
    pub engine_discoveries: Vec<(EngineSource, FlawId)>,
    /// Rocket flaws that fired, by id, to mark discovered on the project.
    pub rocket_flaw_discoveries: Vec<FlawId>,
    /// The stage groups the ascent fired — every group the first leg
    /// burns — so the flight loop does not roll them again.
    pub flaw_rolled_groups: std::collections::HashSet<usize>,
    /// Every event the ascent walked, in order, up to and including the
    /// one that lost the vehicle: what a flight review covers.
    pub events_reached: Vec<FlightEvent>,
    /// Every event of the ascent had nothing ended it, in order.
    pub planned_events: Vec<FlightEvent>,
    /// Extra bus draw the ascent's flaws put on the vehicle, watts.
    pub extra_draw_w: f64,
    /// The legs the launch was judged against: the planner's route for
    /// the design as it left the shelf (reserve fitted to this manifest).
    /// What the flight flies when the vehicle as degraded cannot be
    /// routed at all — a flight with no legs would "arrive" where it
    /// stood and be paid for it.
    pub nominal_legs: Vec<crate::flight::FlightLeg>,
    /// Set when the launch was scrubbed: the flaw's words and the
    /// stand-down.
    pub scrub: Option<(String, u32)>,
    /// Each flyback booster's way back, when the first group had any
    /// and separated (25_3_REUSE.md §2.3).
    pub booster_landings: Vec<BoosterLanding>,
}

/// How a flyback booster's way back went, resolved in the launch sim
/// right after it separated: the booster's flight is minutes long.
#[derive(Debug, Clone)]
pub struct BoosterLanding {
    /// Which stage of the first group flew back.
    pub stage_index: usize,
    /// What it is called (`RocketDesign::booster_label`).
    pub label: String,
    pub mode: crate::stage::FlybackMode,
    /// The propellant held back for this manifest's way home, kg.
    pub reserve_kg: f64,
    pub outcome: LandingOutcome,
    /// The events it got to, the last one the end of it.
    pub reached: Vec<FlightEvent>,
    /// The flaws that fired on the way back, in order.
    pub flaws_activated: Vec<FlawActivation>,
}

/// Fly a flyback booster's way back (25_3_REUSE.md §2.3), on a copy of
/// the vehicle as it separated: the budget at the payload actually
/// flown against the reserve it holds (a lighter manifest stages
/// faster than designed: only a manifest the fit could not solve is
/// short), then entry, descent
/// and landing rolling the first group's flaws, the hoverslam words
/// armed by the booster's own touchdown. Discoveries go onto
/// `engine_discoveries` / `rocket_discoveries`; the events reached are
/// appended for the flight review, once however many boosters reach them.
#[allow(clippy::too_many_arguments)]
fn fly_booster_back(
    rng: &mut StdRng, design: &RocketDesign, stage_index: usize, payload_kg: f64, from: &str,
    engines: &[FlawRef], rockets: &[FlawRef],
    engine_discoveries: &mut Vec<(EngineSource, FlawId)>, rocket_discoveries: &mut Vec<FlawId>,
    events_reached: &mut Vec<FlightEvent>, bal: &crate::balance_config::BalanceConfig,
) -> Option<BoosterLanding> {
    let stage = design.stage_groups.first()?.get(stage_index)?;
    let flyback = stage.flyback()?.clone();
    let surface = crate::location::DELTA_V_MAP.surface_properties(from)?;
    let label = design.booster_label(stage_index);
    let mut activations: Vec<FlawActivation> = Vec::new();
    let mut outcome = LandingOutcome::Landed;

    // What the way back needs from where this launch actually staged,
    // against what the booster holds.
    let state = crate::rocket::first_group_separation(design, stage_index, payload_kg, from);
    let budget = crate::edl::flyback_budget_at(
        stage, flyback.mode, &state, from, surface, flyback.reserve_kg, &bal.edl, &bal.flyback, &bal.bodies,
    );
    let ve = stage.engine.exhaust_velocity();
    let dry = stage.dry_mass_kg();
    let has_m_s = if dry > 0.0 && ve > 0.0 { ve * ((dry + flyback.reserve_kg) / dry).ln() } else { 0.0 };
    if budget.total_m_s > has_m_s {
        // The reserve is solved for this manifest before the flight
        // (`flown_for`), so this is the one case it could not
        // solve: not even the whole tank brings the booster home
        // from where this manifest stages it. Expended.
        if !events_reached.contains(&FlightEvent::BoosterEntry) {
            events_reached.push(FlightEvent::BoosterEntry);
        }
        return Some(BoosterLanding {
            stage_index, label, mode: flyback.mode, reserve_kg: flyback.reserve_kg,
            outcome: LandingOutcome::Crashed { reason: format!(
                "no way back from this manifest: the way back from {:.1} km/s needs {:.0} m/s, the whole tank holds {:.0}",
                budget.staging_speed_m_s / 1000.0, budget.total_m_s, has_m_s,
            ) },
            reached: vec![FlightEvent::BoosterEntry],
            flaws_activated: activations,
        });
    }

    // The touchdown it is designed for, at the mass it lands at.
    let excess = crate::edl::touchdown_excess_m_s2(stage, stage.dry_mass_kg(), surface.gravity_m_s2);
    let verdict = crate::edl::verdict_for_excess_on_legs(excess, stage.legs.is_some(), &bal.edl);
    let landing_roll = verdict.hoverslam_excess_m_s2().map(|excess_m_s2| LandingRoll {
        excess_m_s2, ceiling_m_s2: bal.edl.landing_max_excess_m_s2,
    });

    let mut booster = design.clone();
    let mut reached = Vec::new();
    for event in BOOSTER_EVENTS {
        reached.push(event);
        if !events_reached.contains(&event) {
            events_reached.push(event);
        }
        if event == FlightEvent::BoosterDescent && !verdict.can_land() {
            outcome = LandingOutcome::Crashed { reason: verdict.summary() };
            break;
        }
        let roll = roll_event_flaws_in(rng, &mut booster, event, engines, rockets, false, landing_roll, Some(stage_index));
        for (owner, _, id) in roll.discoveries {
            match owner {
                FlawOwner::Engine { source, .. } => engine_discoveries.push((source, id)),
                FlawOwner::Rocket(_) => rocket_discoveries.push(id),
                FlawOwner::Reactor(_) => {}
            }
        }
        activations.extend(roll.activations.iter().cloned());
        if let Some(words) = roll.lost {
            outcome = LandingOutcome::Crashed { reason: words };
            break;
        }
        for a in &roll.activations {
            if matches!(a.consequence, FlawConsequence::PerformanceDegradation(_)) && outcome == LandingOutcome::Landed {
                outcome = LandingOutcome::HardLanding { reason: a.flaw_description.clone() };
            }
        }
        // The engines are the only brake at the end: none left is a crash.
        let engines_left = booster.stage_groups.first().and_then(|g| g.get(stage_index)).map_or(0, |s| s.engine_count);
        if engines_left == 0 {
            if let Some(a) = roll.activations.iter().find(|a| matches!(a.consequence, FlawConsequence::EngineLoss)) {
                outcome = LandingOutcome::Crashed { reason: format!("{} — no engine left for the landing burn", a.flaw_description) };
                break;
            }
        }
    }
    Some(BoosterLanding { stage_index, label, mode: flyback.mode, reserve_kg: flyback.reserve_kg, outcome, reached, flaws_activated: activations })
}

/// Simulate a launch. This does not modify any state — it returns a result
/// that the caller applies.
///
/// The ascent is one timeline: the stage groups the first leg of the
/// route fires (`ascent_groups`), walked event by event
/// (`ascent_events`), each rolling its engine and rocket flaws. The
/// first ignition also faces flow separation at pad pressure. A stage
/// loss ends the walk. The degraded design is then judged against the
/// route's delta-v. Groups that first fire on a later leg roll in the
/// flight loop when they do.
#[allow(clippy::too_many_arguments)] // the two flaw snapshots plus the balance cut; a bundle struct would just rename them
pub fn simulate_launch(
    design: &RocketDesign,
    destination: &str,
    payload_kg: f64,
    stage_engine_flaws: &[StageEngineFlaws],
    rocket_flaws: &[crate::flaw::Flaw],
    rng: &mut StdRng,
    bal: &crate::balance_config::BalanceConfig,
) -> LaunchSimResult {
    simulate_launch_mission(
        design, &crate::contract::Mission::to(destination), payload_kg, stage_engine_flaws, rocket_flaws, rng,
        bal,
    )
}

/// `simulate_launch` for a whole mission: a return is judged against
/// the trip out, the hold and the trip home (25_2_EDL_CORE.md §2.4).
#[allow(clippy::too_many_arguments)] // ditto
pub fn simulate_launch_mission(
    design: &RocketDesign,
    mission: &crate::contract::Mission,
    payload_kg: f64,
    stage_engine_flaws: &[StageEngineFlaws],
    rocket_flaws: &[crate::flaw::Flaw],
    rng: &mut StdRng,
    bal: &crate::balance_config::BalanceConfig,
) -> LaunchSimResult {
    let (flight_cfg, nozzle_cfg) = (&bal.flight, &bal.nozzle);
    let from = "earth_surface";
    // A flyback booster holds back what *this* manifest's way home
    // costs (25_4_FLIGHT_RESERVE.md §2.1): the flight is flown, judged
    // and brought back on that copy of the design.
    let flown = crate::edl::flown_for(design, payload_kg, from, bal);
    let design = flown.as_ref().unwrap_or(design);
    let route = crate::flight::plan_mission_route(design, payload_kg, from, mission);
    let required_dv = route.as_ref().map_or(f64::INFINITY, |r| r.planner_dv);

    let groups = ascent_groups_for_route(design, route.as_ref().map_or(&[], |r| r.legs.as_slice()), payload_kg, from);
    let ambient = crate::location::DELTA_V_MAP.surface_properties(from)
        .filter(|p| p.has_atmosphere)
        .map_or(0.0, |p| p.ambient_pressure_pa);

    let engines = engine_flaw_table_from(stage_engine_flaws);
    // The snapshot's owner id is a placeholder: discoveries leave here
    // by flaw id and the caller knows whose rocket it is.
    let rockets = rocket_flaw_table(RocketProjectId(0), rocket_flaws);

    let mut degraded = design.clone();
    let mut activations: Vec<FlawActivation> = Vec::new();
    let mut engine_discoveries: Vec<(EngineSource, FlawId)> = Vec::new();
    let mut rocket_flaw_discoveries: Vec<FlawId> = Vec::new();
    let mut events_reached: Vec<FlightEvent> = Vec::new();
    let mut scrub: Option<(String, u32)> = None;
    // The words of whatever destroyed a stage, and the vehicle with it.
    let mut lost: Option<String> = None;
    let mut extra_draw_w = 0.0;

    let mut booster_landings: Vec<BoosterLanding> = Vec::new();
    let planned_events = ascent_events(&groups, ambient > 0.0);
    for &event in &planned_events {
        events_reached.push(event);
        let roll = roll_event_flaws(rng, &mut degraded, event, &engines, &rockets, true);
        activations.extend(roll.activations);
        extra_draw_w += roll.extra_draw_w;
        for (owner, _, id) in roll.discoveries {
            match owner {
                FlawOwner::Engine { source, .. } => engine_discoveries.push((source, id)),
                FlawOwner::Rocket(_) => rocket_flaw_discoveries.push(id),
                FlawOwner::Reactor(_) => {}
            }
        }
        if roll.lost.is_some() {
            lost = roll.lost;
            break;
        }
        if roll.scrub.is_some() {
            scrub = roll.scrub;
            break;
        }
        // The first stage has done its part: each flyback booster flies
        // its own way back now, while the rest goes on (25_3 §2.3).
        if event == (FlightEvent::Separation { group: 0 }) {
            for si in design.flyback_boosters() {
                booster_landings.extend(fly_booster_back(
                    rng, &degraded, si, payload_kg, from, &engines, &rockets,
                    &mut engine_discoveries, &mut rocket_flaw_discoveries, &mut events_reached, bal,
                ));
            }
        }
        // Flow separation: the first group fires into pad pressure.
        if event == (FlightEvent::Ignition { group: 0 }) && ambient > 0.0 {
            for stage in degraded.stage_groups[0].iter_mut() {
                let source = engine_source(&stage.engine.name);
                let Some(loss) = roll_overexpansion(rng, stage, ambient, nozzle_cfg) else { continue };
                let total = loss.engines_lost >= loss.engines_before;
                let flaw_description = if total {
                    format!(
                        "All {} engine(s) destroyed by flow separation (exit {:.0} kPa at {:.0} kPa ambient)",
                        loss.engines_before, loss.exit_pressure_pa / 1000.0, ambient / 1000.0,
                    )
                } else {
                    format!(
                        "{} of {} engine(s) destroyed by flow separation (exit {:.0} kPa at {:.0} kPa ambient)",
                        loss.engines_lost, loss.engines_before,
                        loss.exit_pressure_pa / 1000.0, ambient / 1000.0,
                    )
                };
                if total {
                    lost.get_or_insert_with(|| flaw_description.clone());
                }
                activations.push(FlawActivation {
                    flaw_description,
                    consequence: if total { FlawConsequence::StageLoss } else { FlawConsequence::EngineLoss },
                    source,
                    event: Some(event),
                });
            }
            if lost.is_some() {
                break;
            }
        }
    }

    // Judge the vehicle as it now is the way the planner judged the
    // design: usable delta-v is the vacuum figure less the ascent's
    // gravity loss (see `DesignPerformance`). The sea-level Isp penalty
    // is *not* pre-applied to the design here — the flight's first burn
    // charges it, once, in `Rocket::burn_group`; scaling the design as
    // well used to charge it twice.
    let degraded_dv = DesignPerformance::compute(&degraded, payload_kg, "earth_surface")
        .total_planner_dv();

    // Determine outcome. Anything short of nominal names what went wrong:
    // a shortfall with no attribution tells the player nothing they can act
    // on, and the reason built here is the one carried all the way to the
    // arrival event and the launch record.
    let outcome = if let Some((reason, delay_days)) = scrub.clone() {
        LaunchOutcome::Scrubbed { reason, delay_days }
    } else if let Some(reason) = lost {
        // A stage destroyed takes the stack with it, whatever the rest
        // of it could have done alone; as on any later leg.
        LaunchOutcome::Failure { reason }
    } else if degraded_dv >= required_dv {
        LaunchOutcome::Success
    } else {
        let shortfall = ((1.0 - degraded_dv / required_dv) * 100.0).round();
        let reason = describe_shortfall(&activations, shortfall);
        if degraded_dv >= required_dv * flight_cfg.partial_failure_cut {
            LaunchOutcome::PartialFailure { reason }
        } else {
            LaunchOutcome::Failure { reason }
        }
    };

    LaunchSimResult {
        outcome,
        flaws_activated: activations,
        degraded_design: degraded,
        engine_discoveries,
        rocket_flaw_discoveries,
        flaw_rolled_groups: groups.into_iter().collect(),
        events_reached,
        planned_events,
        extra_draw_w,
        nominal_legs: route.map_or_else(Vec::new, |r| r.legs),
        scrub,
        booster_landings,
    }
}

/// Rank an activation by how much of the shortfall it plausibly explains,
/// so the launch report leads with the thing worth looking at rather than
/// whichever flaw happened to roll first.
fn severity(activation: &FlawActivation) -> f64 {
    match activation.consequence {
        FlawConsequence::StageLoss => f64::INFINITY,
        FlawConsequence::EngineLoss => 1.0e6,
        FlawConsequence::PerformanceDegradation(frac) => frac,
        FlawConsequence::PadAbort { .. } | FlawConsequence::PayloadLoss | FlawConsequence::PowerDraw(_)
        | FlawConsequence::ExtraDeltaV(_) => 0.0,
    }
}

/// Build the reason text for a launch that came up short, naming its most
/// severe cause. With nothing activated the vehicle simply never had the
/// delta-v, which is a design problem and worth saying so plainly.
fn describe_shortfall(activations: &[FlawActivation], shortfall: f64) -> String {
    let primary = activations.iter().max_by(|a, b| {
        severity(a).partial_cmp(&severity(b)).unwrap_or(std::cmp::Ordering::Equal)
    });
    match primary {
        Some(cause) if activations.len() > 1 => format!(
            "{} (+{} more) — {}% delta-v shortfall",
            cause.flaw_description,
            activations.len() - 1,
            shortfall,
        ),
        Some(cause) => format!(
            "{} — {}% delta-v shortfall",
            cause.flaw_description, shortfall,
        ),
        None => format!(
            "Design {}% short of the required delta-v (no flaws activated)",
            shortfall,
        ),
    }
}

/// Apply a flaw consequence to a specific stage in a cloned design.
/// PerformanceDegradation and EngineLoss are scoped to the specific stage.
/// StageLoss removes the entire stage from its group.
pub fn apply_consequence_to_stage(
    design: &mut RocketDesign,
    consequence: &FlawConsequence,
    group_index: usize,
    stage_index: usize,
) {
    if group_index >= design.stage_groups.len() {
        return;
    }
    let group = &mut design.stage_groups[group_index];
    if stage_index >= group.len() {
        return;
    }
    match consequence {
        FlawConsequence::PerformanceDegradation(frac) => {
            // Reduce thrust and Isp only on this specific stage
            group[stage_index].engine.thrust_n *= 1.0 - frac;
            group[stage_index].engine.isp_s *= 1.0 - frac;
        }
        FlawConsequence::EngineLoss => {
            // Remove one engine from this specific stage. A stage with no
            // engine left is dead weight: without this the planner's
            // mass-ratio delta-v still counted it, the pad judged the
            // launch sound, and the flight loop stranded it on a burn
            // that produced no thrust.
            if group[stage_index].engine_count > 0 {
                group[stage_index].engine_count -= 1;
            }
            if group[stage_index].engine_count == 0 {
                group[stage_index].disable();
            }
        }
        FlawConsequence::StageLoss => group[stage_index].disable(),
        // Not the stage's problem: a scrub keeps the vehicle whole, a
        // lost payload is the payload's, and extra draw and delta-v go on
        // the flying vehicle (`FlawRoll::extra_draw_w`, `extra_dv_m_s`).
        FlawConsequence::PadAbort { .. } | FlawConsequence::PayloadLoss | FlawConsequence::PowerDraw(_)
        | FlawConsequence::ExtraDeltaV(_) => {}
    }
}

/// Apply a flaw consequence to a specific reactor on a stage.
///
/// `PerformanceDegradation(f)` scales the reactor's steady output by
/// `1-f`; `EngineLoss` ("reactor shutdown") zeroes it; `StageLoss`
/// disables the whole stage. Reduced power output cascades through the
/// flight power model on its own — `run_daily_power_tick` strands the
/// flight on brownout, and `group_effective_thrust_n` derates any
/// electric engine drawing that power.
pub fn apply_reactor_consequence_to_stage(
    design: &mut RocketDesign,
    consequence: &FlawConsequence,
    group_index: usize,
    stage_index: usize,
    reactor_id: ReactorId,
) {
    let group = match design.stage_groups.get_mut(group_index) {
        Some(g) => g,
        None => return,
    };
    let stage = match group.get_mut(stage_index) {
        Some(s) => s,
        None => return,
    };
    match consequence {
        FlawConsequence::PerformanceDegradation(frac) => {
            for src in stage.power_sources.iter_mut() {
                if let crate::power::PowerSourceKind::Reactor { design: rd } = &mut src.kind {
                    if rd.id == reactor_id {
                        rd.steady_w *= 1.0 - frac;
                    }
                }
            }
        }
        FlawConsequence::EngineLoss => {
            // Reactor shutdown — zero its output. The power cascade does
            // the rest (brownout stranding / electric-thrust derating).
            for src in stage.power_sources.iter_mut() {
                if let crate::power::PowerSourceKind::Reactor { design: rd } = &mut src.kind {
                    if rd.id == reactor_id {
                        rd.steady_w = 0.0;
                    }
                }
            }
        }
        FlawConsequence::StageLoss => stage.disable(),
        FlawConsequence::PadAbort { .. } | FlawConsequence::PayloadLoss | FlawConsequence::PowerDraw(_)
        | FlawConsequence::ExtraDeltaV(_) => {}
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use rand::SeedableRng;
    use crate::engine::{EngineDesign, Propulsion, EngineCycle, PropellantFraction};
    use crate::propellant::Propellant;
    use crate::rocket::{RocketDesign, RocketDesignId};
    use crate::stage::{Stage, StageId};
    use crate::engine_project::{EngineProject, EngineProjectId, PropellantPreset};
    use crate::rocket_project::{RocketProject, RocketProjectId};
    use crate::flaw::{Flaw, FlawId, FlawTrigger};

    fn make_engine(id: u64) -> EngineDesign {
        EngineDesign {
            id: EngineId(id),
            name: format!("TestEngine{}", id),
            cycle: EngineCycle::GasGenerator,
            // 2.5 MN on a 53 t stage: liftoff TWR 2.4. At the original
            // 1 MN the fixture could not leave the pad (TWR 0.96) and only
            // "reached LEO" through the old ascent model's level-at-11-km
            // handover (17_3_PHYSICS.md D7).
            thrust_n: 2_500_000.0,
            isp_s: 300.0,
            mass_kg: 1000.0,
            propellant_mix: vec![
                PropellantFraction { propellant: Propellant::LOX, mass_fraction: 0.6 },
                PropellantFraction { propellant: Propellant::RP1, mass_fraction: 0.4 },
            ],
            propulsion: Propulsion::nozzle(9_000_000.0, 10.96, 1.2, false),
        }
    }

    fn make_stage(engine_id: u64) -> Stage {
        Stage {
            id: StageId(engine_id),
            name: format!("S{}", engine_id),
            engine: make_engine(engine_id),
            engine_count: 1,
            propellant_mass_kg: 50_000.0,
            structural_mass_kg: 2_000.0,
            fairing: None,
            material: crate::structure::StructuralMaterial::Aluminium,
            power_sources: Vec::new(),
            landing: None, heat_shield: None, legs: None, recovery: None,
            docking_port: None, refinements: Default::default(), landings: 0, avionics_w: 0.0,
        }
    }

    fn make_design() -> RocketDesign {
        RocketDesign {
            id: RocketDesignId(1),
            name: "TestRocket".into(),
            stage_groups: vec![
                vec![make_stage(1)],
                vec![make_stage(2)],
            ],
        }
    }

    fn make_engine_project(id: u64, flaws: Vec<Flaw>) -> EngineProject {
        let mut ep = EngineProject::new(
            EngineProjectId(id),
            EngineId(id),
            format!("TestEngine{}", id),
            EngineCycle::GasGenerator,
            PropellantPreset::Kerolox,
            1.0,
            &crate::balance_config::BalanceConfig::default(),
        ).unwrap();
        ep.flaws = flaws;
        ep
    }

    fn make_rocket_project(design: RocketDesign, flaws: Vec<Flaw>) -> RocketProject {
        let mut rp = RocketProject::new(RocketProjectId(1), design, &crate::balance_config::BalanceConfig::default());
        rp.flaws = flaws;
        rp
    }

    /// The sea-level nozzle penalty is paid once, by the first burn.
    /// The pad simulation used to scale the design's Isp and thrust by
    /// the penalty *and* hand that design to a flight whose first burn
    /// applied it again, so a sea-level stage flew at the penalty
    /// squared.
    #[test]
    fn overexpansion_is_charged_once_across_launch_and_first_leg() {
        use crate::engine::{EngineCycle, EngineDesign, Propulsion, EngineId, PropellantFraction, G0};
        use crate::propellant::Propellant;
        use crate::rocket::{RocketDesignId, RocketId};
        use crate::stage::{Stage, StageId};

        let ambient = 101_325.0;
        let engine = |id: u64, thrust: f64, isp: f64, exit_pa: f64| EngineDesign {
            id: EngineId(id), name: format!("E{id}"), cycle: EngineCycle::GasGenerator,
            thrust_n: thrust, mass_kg: 500.0, isp_s: isp,
            propellant_mix: vec![
                PropellantFraction { propellant: Propellant::LOX, mass_fraction: 0.725 },
                PropellantFraction { propellant: Propellant::RP1, mass_fraction: 0.275 },
            ],
            propulsion: Propulsion::nozzle(9_000_000.0, crate::nozzle::expansion_ratio_for_exit_pressure(9_000_000.0, exit_pa, 1.2), 1.2, false),
        };
        let stage = |id: u64, e: EngineDesign, prop: f64, dry: f64| Stage {
            id: StageId(id), name: format!("S{id}"), engine: e, engine_count: 1,
            propellant_mass_kg: prop, structural_mass_kg: dry, fairing: None,
            material: crate::structure::StructuralMaterial::Aluminium,
            power_sources: Vec::new(),
            landing: None, heat_shield: None, legs: None, recovery: None,
            docking_port: None, refinements: Default::default(), landings: 0, avionics_w: 0.0,
        };
        // A first stage whose nozzle is built for altitude: 40 kPa exit at
        // a 101 kPa pad is well into the penalty.
        let e1 = engine(1, 1_000_000.0, 280.0, 40_000.0);
        let frac = e1.isp_fraction_at(ambient);
        assert!(frac < 0.95, "fixture premise: the nozzle is penalised at sea level");
        let design = RocketDesign {
            id: RocketDesignId(1), name: "Probe".into(),
            stage_groups: vec![
                vec![stage(1, e1.clone(), 50_000.0, 3_000.0)],
                vec![stage(2, engine(2, 200_000.0, 340.0, 70_000.0), 10_000.0, 500.0)],
            ],
        };
        let mut rng = StdRng::seed_from_u64(1);
        let sim = simulate_launch(&design, "leo", 0.0, &engine_snapshots_for(&design, &[], &[]), &[], &mut rng, &crate::balance_config::BalanceConfig::default());

        // The vehicle handed to the flight is the design as built.
        assert_eq!(sim.degraded_design.stage_groups[0][0].engine.isp_s, e1.isp_s,
            "no flaws fired, so the flight's design carries the nominal Isp");

        // The first burn pays the penalty exactly once, at the fraction the
        // ascent averaged over the climb: less than the pad figure, since
        // the air thins as the propellant goes, and less than 1.
        let averaged = DesignPerformance::compute(&sim.degraded_design, 0.0, "earth_surface")
            .ascent.isp_fraction_by_group[0];
        assert!(frac < averaged && averaged < 1.0,
            "the climb averages the penalty: pad {frac:.4} < flown {averaged:.4} < 1");
        let mut rocket = sim.degraded_design.instantiate(RocketId(1), 0.0);
        let m0: f64 = sim.degraded_design.stage_groups.iter().flatten().map(|s| s.wet_mass_kg()).sum();
        let result = rocket.burn_sequential(&sim.degraded_design, 1_000.0, "earth_surface");
        let prop_used = 50_000.0 - rocket.stage_states[0][0].propellant_remaining_kg;
        let implied_ve = result.dv_achieved / (m0 / (m0 - prop_used)).ln();
        let ratio = implied_ve / (e1.isp_s * G0);
        assert!((ratio - averaged).abs() < 1e-6,
            "exhaust velocity should be nominal × {averaged:.4} (the ascent-averaged fraction), \
             got × {ratio:.4}; the pad fraction is {frac:.4} and frac² would be {:.4}", frac * frac);
    }

    #[test]
    fn test_launch_no_flaws_success() {
        let design = make_design();
        let ep1 = make_engine_project(1, vec![]);
        let ep2 = make_engine_project(2, vec![]);
        let rp = make_rocket_project(design.clone(), vec![]);
        let mut rng = StdRng::seed_from_u64(42);

        let result = simulate_launch(&design, "leo", 0.0, &engine_snapshots_for(&design, &[ep1, ep2], &[]), &rp.flaws, &mut rng,
            &crate::balance_config::BalanceConfig::default(),
        );

        assert!(matches!(result.outcome, LaunchOutcome::Success));
        assert!(result.flaws_activated.is_empty());
    }

    #[test]
    fn test_launch_with_guaranteed_flaw() {
        let design = make_design();
        let flaw = Flaw {
            id: FlawId(1),
            description: "Turbopump seal failure".into(),
            consequence: FlawConsequence::PerformanceDegradation(0.5),
            activation_chance: 1.0, // guaranteed activation
            discovery_roll: 0.5,
            discovered: false, trigger: FlawTrigger::PerFlight,
            phase: crate::flaw::FlawPhase::Burn, stage_group: None, exposure: crate::flaw::FlawExposure::Bench, arms: Default::default(),
        };
        let ep1 = make_engine_project(1, vec![flaw]);
        let ep2 = make_engine_project(2, vec![]);
        let rp = make_rocket_project(design.clone(), vec![]);
        let mut rng = StdRng::seed_from_u64(42);

        let result = simulate_launch(&design, "leo", 0.0, &engine_snapshots_for(&design, &[ep1, ep2], &[]), &rp.flaws, &mut rng,
            &crate::balance_config::BalanceConfig::default(),
        );

        assert_eq!(result.flaws_activated.len(), 1);
        assert_eq!(result.flaws_activated[0].flaw_description, "Turbopump seal failure");
        // Should have discovered the flaw
        assert_eq!(result.engine_discoveries.len(), 1);
    }

    /// A launch that comes up short has to say *what* came up short. The
    /// old text was a bare percentage, or "degraded performance" when the
    /// list happened to be empty — neither tells the player what to fix.
    #[test]
    fn shortfall_reasons_name_their_cause() {
        let degradation = |desc: &str, frac: f64| FlawActivation {
            flaw_description: desc.into(),
            consequence: FlawConsequence::PerformanceDegradation(frac),
            source: "Engine Lifter".into(),
            event: None,
        };

        // Nothing activated: the vehicle simply never had the delta-v.
        let reason = describe_shortfall(&[], 4.0);
        assert!(reason.contains("Design 4% short"), "got {reason:?}");
        assert!(!reason.contains("degraded performance"), "got {reason:?}");

        // One cause: named, with the shortfall alongside it.
        let reason = describe_shortfall(&[degradation("Turbopump vibration", 0.05)], 3.0);
        assert_eq!(reason, "Turbopump vibration — 3% delta-v shortfall");

        // Several: lead with the worst, and admit there were others.
        let reason = describe_shortfall(&[
            degradation("Minor chatter", 0.01),
            degradation("Turbopump vibration", 0.20),
        ], 3.0);
        assert!(reason.starts_with("Turbopump vibration"), "got {reason:?}");
        assert!(reason.contains("+1 more"), "got {reason:?}");

        // Losing hardware outranks any performance hit, however large.
        let reason = describe_shortfall(&[
            degradation("Minor chatter", 0.9),
            FlawActivation {
                flaw_description: "Engine shutdown".into(),
                consequence: FlawConsequence::EngineLoss,
                source: "Engine Lifter".into(),
                event: None,
            },
        ], 3.0);
        assert!(reason.starts_with("Engine shutdown"), "got {reason:?}");
    }

    /// The reason the sim computes is the one the player must eventually
    /// read, so it has to name the flaw rather than restate the arithmetic.
    #[test]
    fn a_guaranteed_flaw_is_named_in_the_outcome_reason() {
        let design = make_design();
        let flaw = Flaw {
            id: FlawId(1),
            description: "Turbopump seal failure".into(),
            consequence: FlawConsequence::PerformanceDegradation(0.5),
            activation_chance: 1.0,
            discovery_roll: 0.5,
            discovered: false, trigger: FlawTrigger::PerFlight,
            phase: crate::flaw::FlawPhase::Burn, stage_group: None, exposure: crate::flaw::FlawExposure::Bench, arms: Default::default(),
        };
        let rp = make_rocket_project(design.clone(), vec![]);
        let mut rng = StdRng::seed_from_u64(42);

        const PAYLOAD_KG: f64 = 5_000.0;
        // Heavy enough that the first stage losing half its performance
        // actually costs the vehicle orbit rather than eating into margin.
        let result = simulate_launch(
            &design, "leo", PAYLOAD_KG,
            &engine_snapshots_for(&design, &[make_engine_project(1, vec![flaw]), make_engine_project(2, vec![])], &[]),
            &rp.flaws, &mut rng,
            &crate::balance_config::BalanceConfig::default(),
        );

        let reason = match &result.outcome {
            LaunchOutcome::PartialFailure { reason } | LaunchOutcome::Failure { reason } => reason,
            LaunchOutcome::Success | LaunchOutcome::Scrubbed { .. } => panic!("a 50% performance loss should not fly nominally"),
        };
        assert!(reason.contains("Turbopump seal failure"), "got {reason:?}");
    }

    #[test]
    fn test_launch_stage_loss_causes_failure() {
        let design = make_design();
        let flaw = Flaw {
            id: FlawId(1),
            description: "Structural failure".into(),
            consequence: FlawConsequence::StageLoss,
            activation_chance: 1.0,
            discovery_roll: 0.5,
            discovered: false, trigger: FlawTrigger::PerFlight,
            phase: crate::flaw::FlawPhase::Burn, stage_group: None, exposure: crate::flaw::FlawExposure::Bench, arms: Default::default(),
        };
        let ep1 = make_engine_project(1, vec![flaw]);
        let ep2 = make_engine_project(2, vec![]);
        let rp = make_rocket_project(design.clone(), vec![]);
        let mut rng = StdRng::seed_from_u64(42);

        // With a heavy payload, losing a stage should cause failure
        let result = simulate_launch(&design, "gto", 5000.0, &engine_snapshots_for(&design, &[ep1, ep2], &[]), &rp.flaws, &mut rng,
            &crate::balance_config::BalanceConfig::default(),
        );

        // Should be failure or partial failure (not success)
        assert!(!matches!(result.outcome, LaunchOutcome::Success));
    }

    #[test]
    fn test_launch_rocket_flaw_activates() {
        let design = make_design();
        let ep1 = make_engine_project(1, vec![]);
        let ep2 = make_engine_project(2, vec![]);
        let flaw = Flaw {
            id: FlawId(1),
            description: "Separation failure".into(),
            consequence: FlawConsequence::StageLoss,
            activation_chance: 1.0,
            discovery_roll: 0.5,
            discovered: false, trigger: FlawTrigger::PerFlight,
            phase: crate::flaw::FlawPhase::Burn, stage_group: None, exposure: crate::flaw::FlawExposure::Bench, arms: Default::default(),
        };
        let rp = make_rocket_project(design.clone(), vec![flaw]);
        let mut rng = StdRng::seed_from_u64(42);

        let result = simulate_launch(&design, "leo", 0.0, &engine_snapshots_for(&design, &[ep1, ep2], &[]), &rp.flaws, &mut rng,
            &crate::balance_config::BalanceConfig::default(),
        );

        assert_eq!(result.flaws_activated.len(), 1);
        assert_eq!(result.rocket_flaw_discoveries.len(), 1);
        // A rocket flaw names the stage it struck, not its engine.
        let stage = &design.stage_groups[0][0].name;
        assert_eq!(result.flaws_activated[0].source, format!("Rocket {stage}"));
    }

    /// An endurance flaw's chance is over a year of service; it rolls
    /// daily in flight, never as a one-shot on the pad. Even a certain
    /// one stays quiet at launch.
    #[test]
    fn endurance_rocket_flaws_do_not_roll_on_the_pad() {
        let design = make_design();
        let ep1 = make_engine_project(1, vec![]);
        let ep2 = make_engine_project(2, vec![]);
        let flaw = Flaw {
            id: FlawId(1),
            description: "Ullage motor propellant slowly vents".into(),
            consequence: FlawConsequence::EngineLoss,
            activation_chance: 1.0,
            discovery_roll: 0.5,
            discovered: false, trigger: FlawTrigger::PerDay,
            phase: crate::flaw::FlawPhase::Burn, stage_group: None, exposure: crate::flaw::FlawExposure::Bench, arms: Default::default(),
        };
        let rp = make_rocket_project(design.clone(), vec![flaw]);
        for seed in 0..20 {
            let mut rng = StdRng::seed_from_u64(seed);
            let result = simulate_launch(&design, "leo", 0.0, &engine_snapshots_for(&design, &[ep1.clone(), ep2.clone()], &[]), &rp.flaws, &mut rng,
                &crate::balance_config::BalanceConfig::default(),
            );
            assert!(result.flaws_activated.is_empty(), "seed {seed}: {:?}", result.flaws_activated);
            assert!(result.rocket_flaw_discoveries.is_empty());
        }
    }

    /// Launch records saved before `source` read `engine_name`.
    #[test]
    fn an_old_activation_record_still_loads() {
        let old = r#"{"flaw_description":"Turbopump seal failure","consequence":"EngineLoss","engine_name":"Flamey"}"#;
        let a: FlawActivation = serde_json::from_str(old).unwrap();
        assert_eq!(a.source, "Flamey");
    }

    fn reactor_stage(engine_id: u64, reactor_id: u64) -> Stage {
        use crate::power::PowerSource;
        use crate::reactor::{EnrichmentLevel, ReactorDesign, ReactorId};
        let design = ReactorDesign::new(ReactorId(reactor_id), "R".into(), 1.0, EnrichmentLevel::Leu, &crate::balance_config::CostsConfig::default());
        let mut stage = make_stage(engine_id);
        stage.power_sources = vec![PowerSource::from_reactor_design(design)];
        stage
    }

    #[test]
    fn test_apply_reactor_consequence() {
        use crate::power::PowerSourceKind;
        use crate::reactor::ReactorId;
        let mut design = RocketDesign {
            id: RocketDesignId(1),
            name: "R".into(),
            stage_groups: vec![vec![reactor_stage(1, 50)]],
        };
        let steady_before = match &design.stage_groups[0][0].power_sources[0].kind {
            PowerSourceKind::Reactor { design } => design.steady_w,
            _ => panic!("expected reactor"),
        };
        assert!(steady_before > 0.0);

        // PerformanceDegradation scales the output.
        apply_reactor_consequence_to_stage(
            &mut design, &FlawConsequence::PerformanceDegradation(0.25), 0, 0, ReactorId(50),
        );
        let steady_after = match &design.stage_groups[0][0].power_sources[0].kind {
            PowerSourceKind::Reactor { design } => design.steady_w,
            _ => unreachable!(),
        };
        assert!((steady_after - steady_before * 0.75).abs() < 1.0);

        // EngineLoss (shutdown) zeroes the output.
        apply_reactor_consequence_to_stage(
            &mut design, &FlawConsequence::EngineLoss, 0, 0, ReactorId(50),
        );
        let steady_dead = match &design.stage_groups[0][0].power_sources[0].kind {
            PowerSourceKind::Reactor { design } => design.steady_w,
            _ => unreachable!(),
        };
        assert_eq!(steady_dead, 0.0);

        // StageLoss zeroes the whole stage.
        apply_reactor_consequence_to_stage(
            &mut design, &FlawConsequence::StageLoss, 0, 0, ReactorId(50),
        );
        assert_eq!(design.stage_groups[0][0].engine_count, 0);
        assert_eq!(design.stage_groups[0][0].propellant_mass_kg, 0.0);
    }

    #[test]
    fn test_zero_activation_chance_never_fires() {
        let design = make_design();
        let flaw = Flaw {
            id: FlawId(1),
            description: "Hidden flaw".into(),
            consequence: FlawConsequence::StageLoss,
            activation_chance: 0.0,
            discovery_roll: 0.5,
            discovered: false, trigger: FlawTrigger::PerFlight,
            phase: crate::flaw::FlawPhase::Burn, stage_group: None, exposure: crate::flaw::FlawExposure::Bench, arms: Default::default(),
        };
        let ep1 = make_engine_project(1, vec![flaw]);
        let ep2 = make_engine_project(2, vec![]);
        let rp = make_rocket_project(design.clone(), vec![]);
        let mut rng = StdRng::seed_from_u64(42);

        let result = simulate_launch(&design, "leo", 0.0, &engine_snapshots_for(&design, &[ep1, ep2], &[]), &rp.flaws, &mut rng,
            &crate::balance_config::BalanceConfig::default(),
        );

        assert!(result.flaws_activated.is_empty());
        assert!(matches!(result.outcome, LaunchOutcome::Success));
    }

    /// A surface arrival walks entry (only where there is air), descent
    /// and landing, all on the top stage, before the payload deploys.
    #[test]
    fn landing_events_enter_only_through_air() {
        assert_eq!(landing_events(true), vec![FlightEvent::Entry, FlightEvent::Descent, FlightEvent::Landing]);
        assert_eq!(landing_events(false), vec![FlightEvent::Descent, FlightEvent::Landing]);
        let design = make_design();
        for e in landing_events(true) {
            assert_eq!(e.group(&design), design.stage_groups.len() - 1, "{e:?}");
            assert!(e.is_landing());
            assert_eq!(e.word(), e.phase().word());
        }
        assert!(!FlightEvent::PayloadDeploy.is_landing());
    }

    /// A hoverslam flaw arms only on a landing burn whose excess is past
    /// its threshold — never on a hover, never off a landing — and then
    /// bites harder the further past it; a hover word rolls at its own
    /// chance whatever the burn (25_2_EDL_CORE.md §5.1).
    #[test]
    fn hoverslam_flaws_arm_by_excess() {
        use crate::flaw::Arms;
        let design = make_design();
        let top = design.stage_groups.len() - 1;
        let mut slam = rocket_flaw(1, crate::flaw::FlawPhase::Landing, top);
        slam.arms = Arms::HoverslamOver { excess_m_s2: 5.0 };
        slam.activation_chance = 0.5;
        let mut hover = rocket_flaw(2, crate::flaw::FlawPhase::Landing, top);
        hover.activation_chance = 0.5;
        let rockets = rocket_flaw_table(RocketProjectId(1), &[slam, hover]);
        let fired = |landing: Option<LandingRoll>| -> (usize, usize) {
            let (mut s, mut h) = (0, 0);
            for seed in 0..200u64 {
                let mut rng = StdRng::seed_from_u64(seed);
                let mut d = design.clone();
                let roll = roll_event_flaws_in(&mut rng, &mut d, FlightEvent::Landing, &[], &rockets, false, landing, None);
                s += roll.activations.iter().filter(|a| a.flaw_description == "rocket flaw 1").count();
                h += roll.activations.iter().filter(|a| a.flaw_description == "rocket flaw 2").count();
            }
            (s, h)
        };
        let at = |excess| Some(LandingRoll { excess_m_s2: excess, ceiling_m_s2: 20.0 });
        assert_eq!(fired(None).0, 0, "no landing, no hoverslam flaw");
        assert_eq!(fired(at(-1.0)).0, 0, "a hover never arms it");
        assert_eq!(fired(at(3.0)).0, 0, "under its threshold");
        let (gentle, hover_gentle) = fired(at(6.0));
        let (hard, hover_hard) = fired(at(20.0));
        assert!(gentle > 60 && gentle < 140, "{gentle}: about its own chance just past the threshold");
        assert_eq!(hard, 200, "certain at the ceiling");
        assert!((60..140).contains(&hover_gentle) && (60..140).contains(&hover_hard), "the hover word is unmoved: {hover_gentle} {hover_hard}");
    }

    #[test]
    fn ascent_events_walk_the_stack_in_order() {
        use FlightEvent::*;
        assert_eq!(
            ascent_events(&[0, 1], true),
            vec![Ignition { group: 0 }, MaxQ, Burn { group: 0 }, Separation { group: 0 }, Ignition { group: 1 }, Burn { group: 1 }],
        );
        // Leaving an airless body there is no max-Q.
        assert_eq!(
            ascent_events(&[0], false),
            vec![Ignition { group: 0 }, Burn { group: 0 }],
        );
        // A group that first fires on a later leg: the one below it lets go first.
        assert_eq!(
            ascent_events(&[2], false),
            vec![Separation { group: 1 }, Ignition { group: 2 }, Burn { group: 2 }],
        );
        assert_eq!(Separation { group: 1 }.word(), "S2 separation");
        assert_eq!(MaxQ.word(), "max-Q");
    }

    fn rocket_flaw(id: u64, phase: crate::flaw::FlawPhase, group: usize) -> Flaw {
        Flaw {
            id: FlawId(id),
            description: format!("rocket flaw {id}"),
            consequence: FlawConsequence::PerformanceDegradation(0.01),
            activation_chance: 1.0, discovery_roll: 0.5, discovered: false,
            trigger: FlawTrigger::PerFlight,
            phase, stage_group: Some(group), exposure: crate::flaw::FlawExposure::Bench, arms: Default::default(),
        }
    }

    /// Each rocket flaw rolls at its own event on its own stage, and
    /// only when the ascent reaches that event: a separation flaw on
    /// the top stage never fires on the way up, and max-Q flaws need
    /// an atmosphere. Engine flaws likewise roll at their phase.
    #[test]
    fn flaws_roll_only_at_their_event_and_stage() {
        use crate::flaw::FlawPhase;
        let design = make_design();
        let rockets = rocket_flaw_table(RocketProjectId(1), &[
            rocket_flaw(1, FlawPhase::Separation, 0),
            rocket_flaw(2, FlawPhase::Separation, 1),
            rocket_flaw(3, FlawPhase::MaxQ, 0),
            rocket_flaw(4, FlawPhase::Ignition, 1),
        ]);
        let mut igniter = rocket_flaw(5, FlawPhase::Ignition, 0);
        igniter.description = "igniter".into();
        igniter.stage_group = None;
        let engines = engine_flaw_table_from(&engine_snapshots_for(&design, &[make_engine_project(1, vec![igniter])], &[]));

        let fired = |atmosphere: bool| -> Vec<(String, FlightEvent)> {
            let mut rng = StdRng::seed_from_u64(1);
            let mut degraded = design.clone();
            let mut out = Vec::new();
            for event in ascent_events(&[0, 1], atmosphere) {
                let roll = roll_event_flaws(&mut rng, &mut degraded, event, &engines, &rockets, true);
                out.extend(roll.activations.into_iter().map(|a| (a.flaw_description, a.event.unwrap())));
            }
            out
        };
        assert_eq!(fired(true), vec![
            ("igniter".to_string(), FlightEvent::Ignition { group: 0 }),
            ("rocket flaw 3".to_string(), FlightEvent::MaxQ),
            ("rocket flaw 1".to_string(), FlightEvent::Separation { group: 0 }),
            ("rocket flaw 4".to_string(), FlightEvent::Ignition { group: 1 }),
        ]);
        assert!(!fired(false).iter().any(|(d, _)| d == "rocket flaw 3"), "no max-Q without an atmosphere");
    }

    /// A stage group beyond the design (the design was modified after
    /// the flaw was pinned) rolls on the last group rather than never.
    #[test]
    fn a_stage_group_past_the_design_clamps_to_the_last() {
        use crate::flaw::FlawPhase;
        let design = make_design();
        let rockets = rocket_flaw_table(RocketProjectId(1), &[rocket_flaw(1, FlawPhase::Burn, 5)]);
        let mut rng = StdRng::seed_from_u64(1);
        let mut degraded = design.clone();
        let roll = roll_event_flaws(&mut rng, &mut degraded, FlightEvent::Burn { group: 1 }, &[], &rockets, false);
        assert_eq!(roll.activations.len(), 1);
        assert_eq!(roll.discoveries[0].2, FlawId(1));
    }

    /// A flaw on the way down hides from the ground by the EDL
    /// discovery penalty — and not from a landing's flight review.
    #[test]
    fn edl_flaws_hide_from_the_ground_by_the_penalty() {
        use crate::flaw::{FlawExposure, FlawPhase};
        use crate::project::{DesignProject, DesignStatus};
        let mut cfg = crate::balance_config::BalanceConfig::default();
        assert_eq!(cfg.flaws.edl_discovery_penalty, 0.0, "the default treats EDL flaws like any other");
        cfg.flaws.edl_discovery_penalty = 4.0;
        let mut flaw = rocket_flaw(1, FlawPhase::Landing, 0);
        flaw.stage_group = None;
        flaw.exposure = FlawExposure::Integrated;
        flaw.discovery_roll = 0.0;
        let mut ep = make_engine_project(1, vec![flaw.clone()]);
        ep.status = DesignStatus::Testing { work_completed: 0.0 };
        let exponent = |ep: &EngineProject, f: &crate::flaw::Flaw| DesignProject::<EngineDesign>::discovery_exponent_for(f, ep.flight_review.as_ref(), 0, ep.test_difficulty, &cfg.flaws);
        assert_eq!(exponent(&ep, &flaw), cfg.flaws.discovery_exponent_integrated + 4.0);
        let mut ascent = flaw.clone();
        ascent.phase = FlawPhase::Burn;
        assert_eq!(exponent(&ep, &ascent), cfg.flaws.discovery_exponent_integrated);
        ep.open_flight_review(vec![(FlawPhase::Landing, 0)], false, &cfg.flaws);
        assert_eq!(exponent(&ep, &flaw), cfg.flaws.discovery_exponent_flight_review);
    }

    /// An open review rolls the flaws it covers at the review exponent
    /// for exactly the configured number of testing cycles, then lapses.
    #[test]
    fn a_flight_review_lowers_the_exponent_for_three_cycles() {
        use crate::flaw::{FlawExposure, FlawPhase};
        use crate::project::{DesignProject, DesignStatus};
        let cfg = crate::balance_config::BalanceConfig::default();
        let mut flaw = rocket_flaw(1, FlawPhase::Burn, 0);
        flaw.stage_group = None;
        flaw.exposure = FlawExposure::Analysis;
        flaw.discovery_roll = 0.0; // never found, so the state stays simple
        let mut ep = make_engine_project(1, vec![flaw.clone()]);
        ep.status = DesignStatus::Testing { work_completed: 0.0 };
        ep.teams_assigned = 1;

        let exponent = |ep: &EngineProject| DesignProject::<EngineDesign>::discovery_exponent_for(&flaw, ep.flight_review.as_ref(), 0, ep.test_difficulty, &cfg.flaws);
        assert_eq!(exponent(&ep), cfg.flaws.discovery_exponent_analysis);
        ep.open_flight_review(vec![(FlawPhase::Burn, 0)], false, &cfg.flaws);
        assert_eq!(exponent(&ep), cfg.flaws.discovery_exponent_flight_review);
        // A flaw the flight did not exercise keeps its class exponent.
        let mut other = flaw.clone();
        other.phase = FlawPhase::Separation;
        assert_eq!(DesignProject::<EngineDesign>::discovery_exponent_for(&other, ep.flight_review.as_ref(), 0, ep.test_difficulty, &cfg.flaws),
            cfg.flaws.discovery_exponent_analysis);

        let mut rng = StdRng::seed_from_u64(1);
        let mut ids = crate::id::IdAllocator::<FlawId>::starting_at(100);
        let days_per_cycle = (cfg.work.testing_cycle_work / crate::team::effective_work_rate(1)).ceil() as u32;
        for cycle in 1..=cfg.flaws.flight_review_cycles {
            for _ in 0..days_per_cycle {
                ep.apply_daily_work(&mut rng, &mut ids, &cfg, 0);
            }
            let left = ep.flight_review.as_ref().map_or(0, |r| r.cycles_left);
            assert_eq!(left, cfg.flaws.flight_review_cycles - cycle, "after cycle {cycle}");
        }
        assert!(ep.flight_review.is_none(), "the review lapses after its cycles");
        assert_eq!(exponent(&ep), cfg.flaws.discovery_exponent_analysis);
    }

    /// A pad abort rolls only on the pad at first ignition and ends the
    /// walk as a scrub; power draw accumulates on the roll instead of
    /// touching the stage.
    #[test]
    fn pad_aborts_only_on_the_pad_and_power_draw_accumulates() {
        use crate::flaw::FlawPhase;
        let design = make_design();
        let mut abort = rocket_flaw(1, FlawPhase::Ignition, 0);
        abort.consequence = FlawConsequence::PadAbort { delay_days: 5 };
        let mut draw = rocket_flaw(2, FlawPhase::Burn, 0);
        draw.consequence = FlawConsequence::PowerDraw(250.0);
        draw.stage_group = None;
        let engines = engine_flaw_table_from(&engine_snapshots_for(&design, &[make_engine_project(1, vec![draw])], &[]));
        let rockets = rocket_flaw_table(RocketProjectId(1), &[abort]);

        let mut rng = StdRng::seed_from_u64(1);
        let mut degraded = design.clone();
        let on_pad = roll_event_flaws(&mut rng, &mut degraded, FlightEvent::Ignition { group: 0 }, &engines, &rockets, true);
        assert_eq!(on_pad.scrub, Some(("rocket flaw 1".to_string(), 5)));
        assert_eq!(on_pad.activations.len(), 1);
        assert_eq!(degraded.stage_groups[0][0].engine_count, design.stage_groups[0][0].engine_count, "a scrub leaves the vehicle whole");

        let later = roll_event_flaws(&mut rng, &mut degraded, FlightEvent::Ignition { group: 0 }, &engines, &rockets, false);
        assert!(later.scrub.is_none() && later.activations.is_empty(), "off the pad a pad abort never rolls");

        let burn = roll_event_flaws(&mut rng, &mut degraded, FlightEvent::Burn { group: 0 }, &engines, &rockets, false);
        assert_eq!(burn.extra_draw_w, 250.0);
        assert!((degraded.stage_groups[0][0].engine.thrust_n - design.stage_groups[0][0].engine.thrust_n).abs() < 1e-9);
    }

    /// Two stages on the same engine design each carry their own copy of
    /// its flaws, and each copy rolls for its own stage only.
    #[test]
    fn engine_snapshots_roll_for_their_own_stage() {
        use crate::flaw::FlawPhase;
        let mut design = make_design();
        design.stage_groups[1][0].engine = make_engine(1); // both stages on engine 1
        let mut flaw = rocket_flaw(1, FlawPhase::Burn, 0);
        flaw.stage_group = None;
        let snapshots = engine_snapshots_for(&design, &[make_engine_project(1, vec![flaw])], &[]);
        assert_eq!(snapshots.len(), 2);
        let engines = engine_flaw_table_from(&snapshots);
        let mut rng = StdRng::seed_from_u64(1);
        let mut degraded = design.clone();
        let roll = roll_event_flaws(&mut rng, &mut degraded, FlightEvent::Burn { group: 0 }, &engines, &[], true);
        assert_eq!(roll.activations.len(), 1, "one copy per stage: {:?}", roll.activations);
        assert_eq!(roll.discoveries[0].2, FlawId(1));
    }
}
