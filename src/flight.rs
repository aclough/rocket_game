use serde::{Serialize, Deserialize};

use crate::calendar::GameDate;
use crate::contract::ContractId;
use crate::launch::FlawActivation;
use crate::location::{LocationId, DELTA_V_MAP};
use crate::rocket::{DesignPerformance, Rocket, RocketDesign};
use crate::rocket_project::RocketProjectId;

/// Unique identifier for a flight.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FlightId(pub u64);

/// What a flight (or parked spacecraft) is carrying.
///
/// `Spacecraft` is a nested rocket — Apollo CSM carrying the LEM, Saturn V
/// lifting Skylab, Falcon 9 with a Dragon. On arrival at `deploy_at`, it's
/// dropped off as an independent `Spacecraft` in the player's fleet,
/// keeping any of its own `nested_payloads` with it.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[allow(clippy::large_enum_variant)] // a nested spacecraft is a whole vehicle with its flaws; a manifest is short
pub enum Payload {
    ContractDelivery {
        contract_id: ContractId,
        payload_kg: f64,
    },
    TestMass {
        mass_kg: f64,
    },
    /// Collected out there (28_2_DOCKING_AND_CARGO.md §3). `contract`
    /// is who it was loaded for, for good; `None` is the player's own.
    Cargo {
        kind: crate::cargo::CargoKind,
        mass_kg: f64,
        origin: LocationId,
        contract: Option<ContractId>,
    },
    Spacecraft {
        /// Where this payload is dropped off:
        /// - `Some(loc)` — auto-detach when the carrier arrives at `loc`.
        /// - `None` — stay aboard until the player manually undocks.
        ///   Set this way by the docking action.
        deploy_at: Option<String>,
        design: RocketDesign,
        rocket: Rocket,
        /// What this nested rocket itself carries (CSM-carries-LEM).
        #[serde(default)]
        nested_payloads: Vec<Payload>,
        /// Lineage for cost / launch-history reporting.
        rocket_project_id: RocketProjectId,
        /// Display name for the deployed spacecraft. Inherited from the
        /// inventory rocket at launch time; future work may let the player
        /// customise it per-launch.
        name: String,
        /// The flaws the nested vehicle was built with, carried along so
        /// they are its own once deployed.
        #[serde(default)]
        rocket_flaws: Vec<crate::flaw::Flaw>,
        #[serde(default)]
        stage_engine_flaws: Vec<crate::manufacturing::StageEngineFlaws>,
    },
}

impl Payload {
    /// Mass this payload contributes to its carrier. Recursive for
    /// `Spacecraft` payloads — sums the nested rocket's current attached-
    /// stage wet mass plus its own nested payloads.
    pub fn mass_kg(&self) -> f64 {
        match self {
            Payload::ContractDelivery { payload_kg, .. } => *payload_kg,
            Payload::TestMass { mass_kg } | Payload::Cargo { mass_kg, .. } => *mass_kg,
            Payload::Spacecraft { design, rocket, nested_payloads, .. } => {
                rocket.attached_mass_kg(design)
                    + nested_payloads.iter().map(|p| p.mass_kg()).sum::<f64>()
            }
        }
    }

    /// The contract this is the cargo of, itself and not something
    /// inside it.
    pub fn contract(&self) -> Option<ContractId> {
        match self {
            Payload::ContractDelivery { contract_id, .. } => Some(*contract_id),
            Payload::Cargo { contract, .. } => *contract,
            Payload::TestMass { .. } | Payload::Spacecraft { .. } => None,
        }
    }

    /// Whether it is cargo that can be moved from one vehicle to
    /// another.
    pub fn is_cargo(&self) -> bool {
        matches!(self, Payload::ContractDelivery { .. } | Payload::Cargo { .. })
    }

    /// What it is, in a few words.
    pub fn describe(&self) -> String {
        match self {
            Payload::ContractDelivery { payload_kg, .. } => format!("contract ({payload_kg:.0} kg)"),
            Payload::TestMass { mass_kg } => format!("test mass ({mass_kg:.0} kg)"),
            Payload::Cargo { kind, mass_kg, contract: Some(_), .. } => format!("{} for a contract ({mass_kg:.0} kg)", kind.name()),
            Payload::Cargo { kind, mass_kg, .. } => format!("{} ({mass_kg:.0} kg)", kind.name()),
            Payload::Spacecraft { name, deploy_at: Some(at), .. } =>
                format!("{name} → {}", crate::contract::destination_display_name(at)),
            Payload::Spacecraft { name, .. } => format!("{name} (docked)"),
        }
    }
}

/// Every contract whose cargo is in `payloads`, at any depth.
pub fn contracts_aboard(payloads: &[Payload]) -> Vec<ContractId> {
    let mut ids = Vec::new();
    for p in payloads {
        ids.extend(p.contract());
        if let Payload::Spacecraft { nested_payloads, .. } = p {
            ids.extend(contracts_aboard(nested_payloads));
        }
    }
    ids
}

/// Take `contract`'s cargo out of `payloads`, at any depth. Whether it
/// was there.
pub fn unload_contract(payloads: &mut Vec<Payload>, contract: ContractId) -> bool {
    if let Some(i) = payloads.iter().position(|p| p.contract() == Some(contract)) {
        payloads.remove(i);
        return true;
    }
    payloads.iter_mut().any(|p| match p {
        Payload::Spacecraft { nested_payloads, .. } => unload_contract(nested_payloads, contract),
        _ => false,
    })
}

/// Status of a flight in progress.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum FlightStatus {
    InTransit,
    Arrived,
    Failed { reason: String },
    Stranded,
}

/// A leg of a flight route through the location graph.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FlightLeg {
    pub from: LocationId,
    pub to: LocationId,
    /// What the burn must deliver: the transfer's Δv (drag included on
    /// an atmospheric ascent) plus, leaving a surface, the ascent's
    /// gravity loss (`ascent_gravity_cost`).
    pub delta_v_cost: f64,
    pub burn_days: u32,
    pub coast_days: u32,
    /// Flown by aerobraking behind the top stage's heat shield rather
    /// than by burning (25_2_EDL_CORE.md §2.3).
    #[serde(default)]
    pub aerobraked: bool,
    /// For an aerobraked leg: the entry speed the atmosphere pass starts
    /// at if this is the first such leg of the descent.
    #[serde(default)]
    pub entry_speed_m_s: Option<f64>,
}

impl FlightLeg {
    pub fn total_days(&self) -> u32 {
        self.burn_days + self.coast_days
    }

    /// A dwell: the vehicle stays where it is for `days`, burning
    /// nothing (25_2_EDL_CORE.md §2.4).
    pub fn hold(at: LocationId, days: u32) -> FlightLeg {
        FlightLeg {
            from: at, to: at, delta_v_cost: 0.0, burn_days: 0, coast_days: days,
            aerobraked: false, entry_speed_m_s: None,
        }
    }

    pub fn is_hold(&self) -> bool {
        self.from == self.to
    }
}

/// The legs of a mission and what the planner charged for them.
#[derive(Debug, Clone)]
pub struct MissionRoute {
    pub legs: Vec<FlightLeg>,
    /// The planner's cost of the path(s), what the launch is judged
    /// against.
    pub planner_dv: f64,
}

/// The route of `mission` for `design` carrying `payload_kg` from
/// `from`: the planner's path to the destination, or — for a return —
/// the path to the stop, a hold there, and the path home flown on
/// whatever the vehicle has left (25_2_EDL_CORE.md §2.4). `None` when
/// a segment cannot be flown.
pub fn plan_mission_route(
    design: &RocketDesign, payload_kg: f64, from: &str, mission: &crate::contract::Mission,
) -> Option<MissionRoute> {
    let probe = design.instantiate(crate::rocket::RocketId(0), payload_kg);
    let Some(it) = &mission.itinerary else {
        let (path, dv) = DELTA_V_MAP.shortest_path_for_rocket(from, &mission.destination, design, payload_kg)?;
        return Some(MissionRoute { legs: build_route_for_rocket(&path, design, &probe, payload_kg), planner_dv: dv });
    };
    let via = it.via.name();
    let (path_out, dv_out) = DELTA_V_MAP.shortest_path_for_rocket(from, via, design, payload_kg)?;
    let mut legs = build_route_for_rocket(&path_out, design, &probe, payload_kg);
    let mut sim = probe;
    for leg in &legs {
        sim.burn_sequential(design, leg.delta_v_cost, leg.from.name());
    }
    legs.push(FlightLeg::hold(it.via, it.dwell_days));
    let (path_home, dv_home) = DELTA_V_MAP.shortest_path_for_rocket_state(via, &mission.destination, design, &sim)?;
    legs.extend(build_route_for_rocket(&path_home, design, &sim, payload_kg));
    Some(MissionRoute { legs, planner_dv: dv_out + dv_home })
}

/// Which company owns and operates a flight. `Player` is the serde
/// default so every pre-existing save loads unchanged. Today only
/// player flights exist (competitor launches are abstract); this ref
/// is what lets the flight loop serve any owner once they don't.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum CompanyRef {
    #[default]
    Player,
    /// Index into `GameState::competitors`.
    Competitor(usize),
}

/// A rocket in flight through the location graph.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Flight {
    pub id: FlightId,
    /// Owning company; resolved to a `&mut Company` at the top of each
    /// flight tick.
    #[serde(default)]
    pub company: CompanyRef,
    pub rocket_name: String,
    pub rocket_project_id: RocketProjectId,
    pub design: RocketDesign,
    /// Runtime rocket instance with per-stage propellant tracking.
    pub rocket: Rocket,
    pub payloads: Vec<Payload>,
    pub current_location: LocationId,
    pub route: Vec<FlightLeg>,
    pub current_leg: usize,
    pub leg_days_remaining: u32,
    pub status: FlightStatus,
    pub flaws_activated: Vec<FlawActivation>,
    pub launch_date: GameDate,
    /// Whether to persist as a Spacecraft on arrival.
    #[serde(default)]
    pub persist: bool,
    /// Why the launch sim called this a partial failure (degraded dv near
    /// required), or `None` for a nominal ascent. This is the *only* record
    /// of the reason — arrival reports it verbatim rather than guessing a
    /// cause from `flaws_activated`, which by then also holds mid-flight
    /// activations that had nothing to do with the ascent.
    #[serde(default, deserialize_with = "de_launch_partial")]
    pub launch_partial: Option<String>,
    /// Stage groups that have already had flaws rolled (to avoid rolling per-leg).
    #[serde(default)]
    pub flaw_rolled_groups: std::collections::HashSet<usize>,
    /// The rocket design's flaws as built into this vehicle, for the
    /// events of groups that first fire after the ascent. Empty on
    /// flights from before vehicles carried them.
    #[serde(default)]
    pub rocket_flaws: Vec<crate::flaw::Flaw>,
    /// Every flight event reached so far, the ascent's first: what the
    /// flight review covers when the flight ends.
    #[serde(default)]
    pub events_reached: Vec<crate::launch::FlightEvent>,
    /// The engine flaws built into each stage, for the events of groups
    /// that first fire after the ascent.
    #[serde(default)]
    pub stage_engine_flaws: Vec<crate::manufacturing::StageEngineFlaws>,
    /// Whether this flight's reactors have had their one-shot `PerFlight`
    /// flaws rolled yet. Reactors run from flight start, so their
    /// per-flight flaws roll once on the first in-transit tick rather
    /// than when a stage's engine happens to fire.
    #[serde(default)]
    pub reactor_flaws_rolled: bool,
    /// Landings made on the way — a stop on a surface, or the arrival —
    /// not yet taken into the company's history (25_2_EDL_CORE.md §2.4).
    #[serde(default)]
    pub landings: Vec<crate::launch::LandingRecord>,
    /// The customer's cargo was wrecked at a touchdown on the way: the
    /// words of the flaw. Settled when the flight ends.
    #[serde(default)]
    pub payload_lost: Option<String>,
}

/// Accept both shapes of `Flight::launch_partial`: the pre-M5 `bool` and
/// the current `Option<String>`. A save written before the reason was
/// carried has no better answer than the text arrival used to synthesize,
/// so a legacy `true` maps to exactly that — an old flight already in
/// transit keeps its partial status and its half payment.
fn de_launch_partial<'de, D>(d: D) -> Result<Option<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Either {
        Legacy(bool),
        Reason(Option<String>),
    }
    Ok(match Either::deserialize(d)? {
        Either::Legacy(true) => Some(LEGACY_PARTIAL_REASON.to_string()),
        Either::Legacy(false) => None,
        Either::Reason(reason) => reason,
    })
}

/// The text arrival synthesized before the reason was carried on the flight.
pub const LEGACY_PARTIAL_REASON: &str = "degraded performance";

/// Sub-phase of the current leg, used for status display.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlightPhase {
    /// Engines firing (first portion of leg, length = leg.burn_days).
    Burning,
    /// Coasting on a ballistic transfer (after the burn portion).
    Coasting,
    /// Final-approach burn into the very last leg of a multi-leg route.
    Arriving,
    /// Dwelling at a stop on the way (25_2_EDL_CORE.md §2.4).
    Holding,
    /// Past the stop, on the way back.
    Returning,
}

impl FlightPhase {
    pub fn word(self) -> &'static str {
        match self {
            FlightPhase::Burning => "Burning",
            FlightPhase::Coasting => "Coasting",
            FlightPhase::Arriving => "Arriving",
            FlightPhase::Holding => "Holding",
            FlightPhase::Returning => "Returning",
        }
    }
}

impl Flight {
    /// Total payload mass across all payloads.
    pub fn total_payload_kg(&self) -> f64 {
        self.payloads.iter().map(|p| p.mass_kg()).sum()
    }

    /// Final destination of this flight.
    pub fn destination(&self) -> &'static str {
        self.route.last()
            .map_or(self.current_location, |leg| leg.to)
            .name()
    }

    /// Total days remaining across all unfinished legs.
    pub fn eta_days(&self) -> u32 {
        let mut total = self.leg_days_remaining;
        for leg in self.route.iter().skip(self.current_leg + 1) {
            total += leg.total_days();
        }
        total
    }

    /// What sub-phase the flight is currently in.
    /// Returns None if the flight has completed all legs.
    pub fn current_phase(&self) -> Option<FlightPhase> {
        let leg = self.route.get(self.current_leg)?;
        if leg.is_hold() {
            return Some(FlightPhase::Holding);
        }
        if self.route[..self.current_leg].iter().any(|l| l.is_hold()) {
            return Some(FlightPhase::Returning);
        }
        let elapsed = leg.total_days().saturating_sub(self.leg_days_remaining);
        let in_burn = elapsed < leg.burn_days;
        let is_final_leg = self.current_leg + 1 == self.route.len();
        let is_first_leg = self.current_leg == 0;

        Some(if in_burn {
            // "Arriving" only on the final approach burn after at least one prior leg —
            // a single-leg ascent reads more naturally as "Burning".
            if is_final_leg && !is_first_leg { FlightPhase::Arriving } else { FlightPhase::Burning }
        } else {
            FlightPhase::Coasting
        })
    }

    /// For each remaining leg (starting at `current_leg`), simulate the burn and
    /// return the per-stage-group delta-v contribution.
    ///
    /// Each entry is `Vec<(group_index, dv_provided_m_s)>` for the corresponding leg.
    /// Groups that contributed less than 1 m/s are filtered out.
    pub fn dv_plan(&self) -> Vec<Vec<(usize, f64)>> {
        let mut result = Vec::new();
        let mut sim_rocket = self.rocket.clone();
        let sim_design = self.design.clone();
        let n_groups = sim_design.stage_groups.len();

        for leg in self.route.iter().skip(self.current_leg) {

            let before: Vec<f64> = (0..n_groups)
                .map(|gi| sim_rocket.group_remaining_delta_v(&sim_design, gi))
                .collect();

            sim_rocket.burn_sequential(&sim_design, leg.delta_v_cost, leg.from.name());

            let after: Vec<f64> = (0..n_groups)
                .map(|gi| sim_rocket.group_remaining_delta_v(&sim_design, gi))
                .collect();

            let mut contributions: Vec<(usize, f64)> = Vec::new();
            for gi in 0..n_groups {
                // Skip groups with infinite dv (solar sail) — diff is undefined.
                if before[gi].is_infinite() {
                    continue;
                }
                let diff = before[gi] - after[gi];
                if diff > 1.0 {
                    contributions.push((gi, diff));
                }
            }
            result.push(contributions);
        }
        result
    }
}

/// What leaving `from` costs on top of the transfer: the ascent's gravity
/// loss for every group that burns during it
/// (`AscentLosses::gravity_by_group`), and nothing from anywhere but a
/// surface. The planner takes this off each group's budget; the flight
/// pays it here, on the departing leg, so what reaches orbit is what the
/// planner budgeted and the stranding thresholds mean what they say.
/// Judged on the design as built, like the planner's own charge.
fn ascent_gravity_cost(design: &RocketDesign, payload_mass_kg: f64, from: &str) -> f64 {
    if DELTA_V_MAP.surface_properties(from).is_none() {
        return 0.0;
    }
    DesignPerformance::compute(design, payload_mass_kg, from)
        .ascent.gravity_by_group.iter().sum()
}

/// Build a flight route from a shortest-path result.
/// Returns the list of flight legs with delta-v costs, burn times, and coast times.
/// Knows no design, so a surface departure here carries no ascent
/// gravity charge; `build_route_for_rocket` is the one flights use.
pub fn build_route(
    path: &[&'static str],
    rocket_mass_kg: f64,
    total_thrust_n: f64,
    low_thrust: bool,
) -> Vec<FlightLeg> {
    let mut legs = Vec::new();
    for window in path.windows(2) {
        let from = window[0];
        let to = window[1];
        if let Some(transfer) = DELTA_V_MAP.transfer(from, to) {
            let dv_cost = transfer.delta_v_for(low_thrust, rocket_mass_kg)
                .unwrap_or_else(|| transfer.cost_for_mass(rocket_mass_kg));
            let coast_days = transfer.transit_days;

            // Burn time: dv / acceleration, where acceleration = thrust / mass.
            // Whole days only: a burn that starts and finishes inside a single
            // day costs no calendar days, so `burn_days` counts the days the
            // engines are still firing when the clock rolls over. Rounding up
            // instead would charge a ~9-minute ascent a full day and stop a
            // launch to LEO from ever arriving on its launch day.
            let burn_days = if total_thrust_n > 0.0 {
                let accel = total_thrust_n / rocket_mass_kg;
                let burn_time_s = dv_cost / accel;
                (burn_time_s / 86400.0).floor() as u32
            } else {
                0
            };

            legs.push(FlightLeg {
                from: LocationId::of(from),
                to: LocationId::of(to),
                delta_v_cost: dv_cost,
                burn_days,
                coast_days,
            aerobraked: false,
            entry_speed_m_s: None,
            });
        }
    }
    legs
}

/// Power-aware route builder. For each leg, computes the effective
/// thrust at the leg's start location based on the rocket's current
/// attached stages, propellant load, and the local sun-distance —
/// then derives burn_days from that thrust. A dry-run of
/// `burn_sequential` updates the simulated rocket state between legs
/// so jettisoned stages no longer contribute power or housekeeping
/// demand on later legs.
///
/// Use this whenever you have a concrete `Rocket` instance; it's
/// strictly more accurate than `build_route` for missions whose burn
/// times depend on solar distance (ion / Hall stages).
pub fn build_route_for_rocket(
    path: &[&'static str],
    design: &RocketDesign,
    rocket: &Rocket,
    payload_mass_kg: f64,
) -> Vec<FlightLeg> {
    let mut sim = rocket.clone();
    let mut legs = Vec::new();

    for window in path.windows(2) {
        let from = window[0];
        let to = window[1];
        let transfer = match DELTA_V_MAP.transfer(from, to) {
            Some(t) => t,
            None => continue,
        };

        // Current attached wet mass (dry + remaining prop) + payload.
        let current_mass = sim.attached_mass_kg(design) + payload_mass_kg;

        // Pick the active group's thrust class so we use the right
        // dv (impulsive vs spiral) for this transfer.
        let low_thrust = sim.is_current_stage_low_thrust(design);
        let base_dv = transfer.delta_v_for(low_thrust, current_mass)
            .unwrap_or_else(|| transfer.cost_for_mass(current_mass));
        // Landing on an airless body: the braking burn's gravity loss,
        // at the acceleration the active group starts it with (the
        // planner's `accel_m_s2`, judged on the same mass).
        let braking_accel = sim.active_group()
            .and_then(|gi| design.stage_groups.get(gi))
            .map_or(0.0, |g| g.iter().map(|s| s.total_thrust_n()).sum::<f64>() / current_mass.max(1.0));
        let mut dv_cost = base_dv
            + ascent_gravity_cost(design, payload_mass_kg, from)
            + crate::edl::landing_gravity_loss(to, base_dv, braking_accel);
        // The shielded top stage aerobrakes inward edges, as the planner
        // costed them.
        let entry_speed = sim.active_group().and_then(|gi| crate::edl::aerobrake_leg(design, gi, from, to));
        if entry_speed.is_some() {
            dv_cost = dv_cost.min(crate::edl::AEROBRAKE_DELTA_V_M_S);
        }
        let coast_days = transfer.transit_days;

        // Effective thrust at this leg's start: derate electric engines
        // by available power at the local sun-distance.
        let sun_au = DELTA_V_MAP.location(from)
            .map_or(1.0, |l| l.sun_distance_au());
        let supply_w = sim.total_power_supply_w(design, sun_au);
        let housekeeping_w = sim.total_housekeeping_w(design);
        let avail_for_engines = (supply_w - housekeeping_w).max(0.0);
        let thrust = sim.active_group()
            .map(|gi| design.group_effective_thrust_n(gi, avail_for_engines, &crate::engine::ThrustEnvironment::at_sun(sun_au)))
            .unwrap_or(0.0);

        // Whole days only — see the note in `build_route`.
        let burn_days = if thrust > 0.0 {
            let accel = thrust / current_mass;
            let burn_time_s = dv_cost / accel;
            (burn_time_s / 86400.0).floor() as u32
        } else {
            0
        };

        legs.push(FlightLeg {
            from: LocationId::of(from),
            to: LocationId::of(to),
            delta_v_cost: dv_cost,
            burn_days,
            coast_days,
            aerobraked: entry_speed.is_some(),
            entry_speed_m_s: entry_speed,
        });

        // Advance the simulated rocket through this burn so the next
        // leg sees the updated stage states (and any jettisons).
        sim.burn_sequential(design, dv_cost, from);
    }
    legs
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build a tiny single-stage RocketDesign + matching Rocket so we can
    /// assemble Payload::Spacecraft test instances without dragging in the
    /// full engine/stage helpers.
    fn tiny_spacecraft(id: u64, prop: f64, dry: f64) -> (RocketDesign, Rocket) {
        use crate::engine::{EngineCycle, EngineDesign, Propulsion, EngineId, PropellantFraction};
        use crate::propellant::Propellant;
        use crate::rocket::{RocketDesign, RocketDesignId, RocketId};
        use crate::stage::{Stage, StageId};
        let engine = EngineDesign {
            id: EngineId(id), name: "TestEng".into(),
            cycle: EngineCycle::GasGenerator,
            thrust_n: 100_000.0, mass_kg: 100.0, isp_s: 300.0,

            propellant_mix: vec![
                PropellantFraction { propellant: Propellant::LOX, mass_fraction: 0.7 },
                PropellantFraction { propellant: Propellant::RP1, mass_fraction: 0.3 },
            ],
            propulsion: Propulsion::nozzle(9_000_000.0, 14.38, 1.2, false),
        };
        let stage = Stage {
            id: StageId(id), name: format!("S{}", id),
            engine, engine_count: 1,
            propellant_mass_kg: prop, structural_mass_kg: dry,
            fairing: None,
            material: crate::structure::StructuralMaterial::Aluminium,
            power_sources: Vec::new(),
            landing: None, heat_shield: None, legs: None, recovery: None,
            docking_port: None, refinements: Default::default(), landings: 0, avionics_w: 0.0,
        };
        let design = RocketDesign {
            id: RocketDesignId(id), name: format!("Tiny{}", id),
            stage_groups: vec![vec![stage]],
        };
        // Payload mass on the inner rocket = 0 here; tests using nested
        // payloads sum manually.
        let rocket = design.instantiate(RocketId(id), 0.0);
        (design, rocket)
    }

    #[test]
    fn test_payload_mass_recursive() {
        // Outer Spacecraft (LEM-class): wet mass ~700kg, no nested payloads.
        let (lem_design, lem_rocket) = tiny_spacecraft(1, 500.0, 100.0);
        // engine = 100 kg, dry = 100 + 100 = 200; wet = 700.
        let lem_payload = Payload::Spacecraft {
            deploy_at: Some("lunar_surface".into()),
            design: lem_design.clone(),
            rocket: lem_rocket,
            nested_payloads: vec![],
            rocket_project_id: RocketProjectId(1),
            name: "LEM".into(), rocket_flaws: Vec::new(), stage_engine_flaws: Vec::new(),
        };
        // 700 plus the default battery: a stage that fits no power sources
        // still carries the kit that keeps its own lights on.
        let lem_battery = crate::power::PowerSource::default_battery_for_stage(
            &lem_design.stage_groups[0][0],
        ).mass_kg;
        assert!((lem_payload.mass_kg() - (700.0 + lem_battery)).abs() < 0.01);

        // Outer Spacecraft (CSM-class) carrying the LEM as a nested payload.
        let (csm_design, csm_rocket) = tiny_spacecraft(2, 1000.0, 200.0);
        // engine = 100, dry = 100 + 200 = 300; wet = 1300.
        let csm_payload = Payload::Spacecraft {
            deploy_at: Some("lunar_orbit".into()),
            design: csm_design.clone(),
            rocket: csm_rocket,
            nested_payloads: vec![lem_payload],
            rocket_project_id: RocketProjectId(2),
            name: "CSM".into(), rocket_flaws: Vec::new(), stage_engine_flaws: Vec::new(),
        };
        // CSM (1300) + LEM (700) = 2000, plus a default battery on each —
        // the nested one rides along inside the LEM's own mass.
        let csm_battery = crate::power::PowerSource::default_battery_for_stage(
            &csm_design.stage_groups[0][0],
        ).mass_kg;
        let expected = 2000.0 + csm_battery + lem_battery;
        assert!(
            (csm_payload.mass_kg() - expected).abs() < 0.01,
            "expected {expected}, got {}", csm_payload.mass_kg(),
        );
    }

    /// A return mission is three parts: the way out, a hold at the stop,
    /// the way home on what is left — flown as an aerobrake behind the
    /// capsule's shield; a delivery is the plain path and its cost
    /// (25_2_EDL_CORE.md §2.4). The phases read Holding at the stop and
    /// Returning after it.
    #[test]
    fn a_return_mission_goes_out_holds_and_comes_home() {
        use crate::contract::{Itinerary, Mission};
        use crate::stage::{EntryRating, HeatShield, Stage, StageId};
        let e1 = crate::test_util::kerolox_engine(1, 1_000_000.0, 500.0, 280.0);
        let e2 = crate::test_util::kerolox_engine(2, 200_000.0, 100.0, 340.0);
        let mut design = RocketDesign {
            id: crate::rocket::RocketDesignId(1), name: "Capsule".into(),
            stage_groups: vec![
                vec![Stage {
                    id: StageId(1), name: "S1".into(), engine: e1, engine_count: 1,
                    propellant_mass_kg: 50_000.0, structural_mass_kg: 3_000.0, fairing: None,
                    material: crate::structure::StructuralMaterial::Aluminium, power_sources: Vec::new(),
                    landing: None, heat_shield: None, legs: None, recovery: None,
                    docking_port: None, refinements: Default::default(), landings: 0, avionics_w: 0.0,
                }],
                vec![Stage {
                    id: StageId(2), name: "S2".into(), engine: e2, engine_count: 1,
                    propellant_mass_kg: 10_000.0, structural_mass_kg: 500.0, fairing: None,
                    material: crate::structure::StructuralMaterial::Aluminium, power_sources: Vec::new(),
                    landing: None, heat_shield: None, legs: None, recovery: None,
                    docking_port: None, refinements: Default::default(), landings: 0, avionics_w: 0.0,
                }],
            ],
        };
        let delivery = plan_mission_route(&design, 100.0, "earth_surface", &Mission::to("leo")).expect("a path to LEO");
        assert_eq!(delivery.legs.len(), 1);
        let (_, dv) = DELTA_V_MAP.shortest_path_for_rocket("earth_surface", "leo", &design, 100.0).unwrap();
        assert_eq!(delivery.planner_dv, dv, "a delivery is the planner's own figure");

        let foundry = Mission { destination: "earth_surface".into(), itinerary: Some(Itinerary { via: LocationId::of("leo"), dwell_days: 30 }), collect: None };
        assert!(plan_mission_route(&design, 100.0, "earth_surface", &foundry).is_none(), "no shield: the way home is 7 800 m/s it cannot pay");
        design.stage_groups[1][0].heat_shield = Some(HeatShield {
            rating: EntryRating::LeoReturn, areal_density_kg_m2: 30.0, mass_kg: 150.0, rated_heat_j_m2: 1.0e8,
        });
        let route = plan_mission_route(&design, 100.0, "earth_surface", &foundry).expect("shielded, it can come home");
        let (_, dv) = DELTA_V_MAP.shortest_path_for_rocket("earth_surface", "leo", &design, 100.0).unwrap();
        assert_eq!(route.legs.len(), 3, "{:?}", route.legs);
        assert_eq!((route.legs[0].from.name(), route.legs[0].to.name()), ("earth_surface", "leo"));
        assert!(route.legs[1].is_hold());
        assert_eq!(route.legs[1].coast_days, 30);
        assert_eq!((route.legs[2].from.name(), route.legs[2].to.name()), ("leo", "earth_surface"));
        assert!(route.legs[2].aerobraked);
        assert_eq!(route.legs[2].entry_speed_m_s, Some(7_800.0));
        assert!((route.planner_dv - (dv + crate::edl::AEROBRAKE_DELTA_V_M_S)).abs() < 1e-6);

        let mut flight = make_two_leg_flight();
        flight.route = route.legs.clone();
        flight.current_leg = 1;
        flight.leg_days_remaining = 10;
        assert_eq!(flight.current_phase(), Some(FlightPhase::Holding));
        flight.current_leg = 2;
        flight.leg_days_remaining = 0;
        assert_eq!(flight.current_phase(), Some(FlightPhase::Returning));
        flight.current_leg = 0;
        flight.leg_days_remaining = 0;
        assert_ne!(flight.current_phase(), Some(FlightPhase::Returning), "not before the stop");
    }

    #[test]
    fn test_build_route_leo() {
        // Earth surface -> LEO is a single leg
        let path = vec!["earth_surface", "leo"];
        let legs = build_route(&path, 500_000.0, 7_000_000.0, false);
        assert_eq!(legs.len(), 1);
        assert_eq!(legs[0].from.name(), "earth_surface");
        assert_eq!(legs[0].to.name(), "leo");
        assert!(legs[0].delta_v_cost > 0.0);
        // A chemical ascent burns for a few minutes, so it occupies no whole
        // calendar days — and LEO has no coast either. That makes the leg
        // same-day, which is what lets a launch on the 1st reach orbit,
        // deliver, and have its battery checked before the clock hits the 2nd.
        assert_eq!(legs[0].burn_days, 0);
        assert_eq!(legs[0].coast_days, 0);
        assert_eq!(legs[0].total_days(), 0);
    }

    #[test]
    fn test_build_route_multi_hop() {
        // Earth surface -> lunar surface goes through multiple nodes
        let path_opt = DELTA_V_MAP.shortest_path("earth_surface", "lunar_surface", 500_000.0);
        assert!(path_opt.is_some());
        let (path, _) = path_opt.unwrap();
        let legs = build_route(&path, 500_000.0, 7_000_000.0, false);
        assert!(legs.len() > 1);
        // Total coast days should be > 0 for a lunar mission
        let total_coast: u32 = legs.iter().map(|l| l.coast_days).sum();
        assert!(total_coast > 0);
    }

    #[test]
    fn test_flight_eta() {
        let design = crate::rocket::RocketDesign {
            id: crate::rocket::RocketDesignId(1),
            name: "Test".into(),
            stage_groups: vec![],
        };
        let rocket = design.instantiate(
            crate::rocket::RocketId(1), 100.0,
        );
        let flight = Flight {
            id: FlightId(1),
            company: CompanyRef::Player,
            rocket_name: "Test".into(),
            rocket_project_id: RocketProjectId(1),
            design,
            rocket,
            payloads: vec![Payload::TestMass { mass_kg: 100.0 }],
            current_location: crate::location::LocationId::of("earth_surface"),
            route: vec![
                FlightLeg {
                    from: crate::location::LocationId::of("earth_surface"), to: crate::location::LocationId::of("leo"),
                    delta_v_cost: 9400.0, burn_days: 1, coast_days: 0, aerobraked: false, entry_speed_m_s: None,
                },
                FlightLeg {
                    from: crate::location::LocationId::of("leo"), to: crate::location::LocationId::of("gto"),
                    delta_v_cost: 2440.0, burn_days: 0, coast_days: 1, aerobraked: false, entry_speed_m_s: None,
                },
            ],
            current_leg: 0,
            leg_days_remaining: 1,
            status: FlightStatus::InTransit,
            flaws_activated: vec![],
            launch_date: crate::calendar::GameDate::new(2001, 1, 1),
            persist: false,
            launch_partial: None,
            flaw_rolled_groups: std::collections::HashSet::new(),
            rocket_flaws: Vec::new(),
            events_reached: Vec::new(),
            stage_engine_flaws: Vec::new(),
            reactor_flaws_rolled: false, landings: Vec::new(), payload_lost: None,
        };
        // On leg 0 with 1 day remaining + leg 1 has 0+1=1 day
        assert_eq!(flight.eta_days(), 2);
        assert_eq!(flight.destination(), "gto");
        assert_eq!(flight.total_payload_kg(), 100.0);
    }

    /// A flight serialized before `company` existed (the field absent
    /// from its JSON) must deserialize as player-owned; an explicit
    /// competitor ref must round-trip intact.
    #[test]
    fn company_ref_defaults_to_player_on_old_saves() {
        let flight = make_two_leg_flight();
        let mut v = serde_json::to_value(&flight).unwrap();
        v.as_object_mut().unwrap().remove("company")
            .expect("company serializes");
        let back: Flight = serde_json::from_value(v).unwrap();
        assert_eq!(back.company, CompanyRef::Player);

        let mut flight = make_two_leg_flight();
        flight.company = CompanyRef::Competitor(0);
        let v = serde_json::to_value(&flight).unwrap();
        let back: Flight = serde_json::from_value(v).unwrap();
        assert_eq!(back.company, CompanyRef::Competitor(0));
    }

    /// `launch_partial` changed from `bool` to `Option<String>` when the
    /// launch sim's reason started being carried through to arrival. Saves
    /// written with either shape must still load, and a legacy `true` must
    /// stay partial — otherwise an in-transit flight quietly upgrades itself
    /// to a full success and pays the player twice what it should.
    #[test]
    fn launch_partial_reads_both_the_old_bool_and_the_new_reason() {
        let flight = make_two_leg_flight();
        let mut v = serde_json::to_value(&flight).unwrap();

        for (legacy, expected) in [
            (serde_json::json!(true), Some(LEGACY_PARTIAL_REASON.to_string())),
            (serde_json::json!(false), None),
        ] {
            v.as_object_mut().unwrap().insert("launch_partial".into(), legacy);
            let back: Flight = serde_json::from_value(v.clone()).unwrap();
            assert_eq!(back.launch_partial, expected);
        }

        // A save with the field missing entirely predates it and is nominal.
        v.as_object_mut().unwrap().remove("launch_partial");
        let back: Flight = serde_json::from_value(v).unwrap();
        assert_eq!(back.launch_partial, None);

        // And the current shape round-trips its reason verbatim.
        let mut flight = make_two_leg_flight();
        flight.launch_partial = Some("Turbopump seal failure — 3% delta-v shortfall".into());
        let v = serde_json::to_value(&flight).unwrap();
        let back: Flight = serde_json::from_value(v).unwrap();
        assert_eq!(back.launch_partial, flight.launch_partial);
    }

    /// Build a 2-leg flight (Earth Surface -> LEO -> GTO) using a real
    /// 2-stage rocket design so the dv-plan dry-run has something to bite into.
    fn make_two_leg_flight() -> Flight {
        use crate::engine::{EngineCycle, EngineDesign, Propulsion, EngineId, PropellantFraction};
        use crate::propellant::Propellant;
        use crate::rocket::{RocketDesign, RocketDesignId, RocketId};
        use crate::stage::{Stage, StageId};

        let booster_engine = EngineDesign {
            id: EngineId(1), name: "Booster".into(),
            cycle: EngineCycle::GasGenerator,
            thrust_n: 7_000_000.0, mass_kg: 1_500.0, isp_s: 280.0,

            propellant_mix: vec![
                PropellantFraction { propellant: Propellant::LOX, mass_fraction: 0.725 },
                PropellantFraction { propellant: Propellant::RP1, mass_fraction: 0.275 },
            ],
            propulsion: Propulsion::nozzle(9_000_000.0, 14.38, 1.2, false),
        };
        let upper_engine = EngineDesign {
            id: EngineId(2), name: "Upper".into(),
            cycle: EngineCycle::GasGenerator,
            thrust_n: 1_000_000.0, mass_kg: 800.0, isp_s: 340.0,

            propellant_mix: vec![
                PropellantFraction { propellant: Propellant::LOX, mass_fraction: 0.725 },
                PropellantFraction { propellant: Propellant::RP1, mass_fraction: 0.275 },
            ],
            propulsion: Propulsion::nozzle(9_000_000.0, 65.85, 1.2, false),
        };
        let s1 = Stage {
            id: StageId(1), name: "S1".into(),
            engine: booster_engine, engine_count: 1,
            propellant_mass_kg: 350_000.0, structural_mass_kg: 25_000.0,
            fairing: None,
            material: crate::structure::StructuralMaterial::Aluminium,
            power_sources: Vec::new(),
            landing: None, heat_shield: None, legs: None, recovery: None,
            docking_port: None, refinements: Default::default(), landings: 0, avionics_w: 0.0,
        };
        let s2 = Stage {
            id: StageId(2), name: "S2".into(),
            engine: upper_engine, engine_count: 1,
            propellant_mass_kg: 90_000.0, structural_mass_kg: 5_000.0,
            fairing: None,
            material: crate::structure::StructuralMaterial::Aluminium,
            power_sources: Vec::new(),
            landing: None, heat_shield: None, legs: None, recovery: None,
            docking_port: None, refinements: Default::default(), landings: 0, avionics_w: 0.0,
        };
        let design = RocketDesign {
            id: RocketDesignId(1),
            name: "TwoStage".into(),
            stage_groups: vec![vec![s1], vec![s2]],
        };
        let rocket = design.instantiate(RocketId(1), 5_000.0);

        Flight {
            id: FlightId(1),
            company: CompanyRef::Player,
            rocket_name: "TwoStage".into(),
            rocket_project_id: RocketProjectId(1),
            design,
            rocket,
            payloads: vec![Payload::TestMass { mass_kg: 5_000.0 }],
            current_location: crate::location::LocationId::of("earth_surface"),
            route: vec![
                FlightLeg {
                    from: crate::location::LocationId::of("earth_surface"), to: crate::location::LocationId::of("leo"),
                    delta_v_cost: 9_400.0, burn_days: 1, coast_days: 0, aerobraked: false, entry_speed_m_s: None,
                },
                FlightLeg {
                    from: crate::location::LocationId::of("leo"), to: crate::location::LocationId::of("gto"),
                    delta_v_cost: 2_440.0, burn_days: 1, coast_days: 2, aerobraked: false, entry_speed_m_s: None,
                },
            ],
            current_leg: 0,
            leg_days_remaining: 1,
            status: FlightStatus::InTransit,
            flaws_activated: vec![],
            launch_date: crate::calendar::GameDate::new(2001, 1, 1),
            persist: false,
            launch_partial: None,
            flaw_rolled_groups: std::collections::HashSet::new(),
            rocket_flaws: Vec::new(),
            events_reached: Vec::new(),
            stage_engine_flaws: Vec::new(),
            reactor_flaws_rolled: false, landings: Vec::new(), payload_lost: None,
        }
    }

    #[test]
    fn test_phase_burning_during_burn_portion() {
        let mut flight = make_two_leg_flight();
        // Leg 0: 1 burn day, 0 coast. leg_days_remaining=1 (full), elapsed=0 → burn phase.
        // It's also leg 0 (first leg), so single-leg-style "Burning" wins over "Arriving".
        flight.current_leg = 0;
        flight.leg_days_remaining = 1;
        assert_eq!(flight.current_phase(), Some(FlightPhase::Burning));
    }

    #[test]
    fn test_phase_coasting_after_burn() {
        let mut flight = make_two_leg_flight();
        // Leg 1: 1 burn day, 2 coast days. leg_days_remaining=2 → elapsed=1 → in coast.
        flight.current_leg = 1;
        flight.leg_days_remaining = 2;
        assert_eq!(flight.current_phase(), Some(FlightPhase::Coasting));
    }

    #[test]
    fn test_phase_arriving_on_final_leg_burn() {
        let mut flight = make_two_leg_flight();
        // Final leg, burn portion (elapsed=0 < burn_days=1), and not the first leg.
        flight.current_leg = 1;
        flight.leg_days_remaining = 3; // total=3, elapsed=0 → burn phase
        assert_eq!(flight.current_phase(), Some(FlightPhase::Arriving));
    }

    #[test]
    fn test_phase_single_leg_flight_burns_not_arrives() {
        // A flight with only one leg should read as "Burning" during its burn,
        // not "Arriving" — single-leg ascents are launches, not arrivals.
        let mut flight = make_two_leg_flight();
        flight.route.truncate(1);
        flight.current_leg = 0;
        flight.leg_days_remaining = 1;
        assert_eq!(flight.current_phase(), Some(FlightPhase::Burning));
    }

    #[test]
    fn test_dv_plan_two_leg_burns_each_stage() {
        let flight = make_two_leg_flight();
        let plan = flight.dv_plan();
        assert_eq!(plan.len(), 2, "one entry per remaining leg");

        // Leg 0 (Earth Surface -> LEO, 9.4 km/s) should drain stage 0 (booster).
        // It might also dip into stage 1 if booster can't provide all of it.
        let leg0_groups: Vec<usize> = plan[0].iter().map(|(gi, _)| *gi).collect();
        assert!(leg0_groups.contains(&0), "booster should contribute on leg 0");

        // Leg 1 (LEO -> GTO, 2.44 km/s) should be served by stage 1 (upper).
        // Stage 0 should NOT contribute (it's been jettisoned by then).
        let leg1_groups: Vec<usize> = plan[1].iter().map(|(gi, _)| *gi).collect();
        assert!(leg1_groups.contains(&1), "upper stage should contribute on leg 1");
        assert!(!leg1_groups.contains(&0), "booster should already be gone by leg 1");
    }

    #[test]
    fn test_dv_plan_starts_at_current_leg() {
        // After leg 0 has been completed, dv_plan should only return entries for
        // leg 1 onward — it walks remaining legs only.
        let mut flight = make_two_leg_flight();
        flight.current_leg = 1;
        flight.leg_days_remaining = 3;
        let plan = flight.dv_plan();
        assert_eq!(plan.len(), 1);
    }

    /// Build an ion-only spacecraft with `panel_w` watts of solar at
    /// 1 AU. Big propellant so a long burn is possible.
    fn ion_spacecraft_design(panel_w: f64) -> RocketDesign {
        use crate::engine::{EngineCycle, EngineDesign, Propulsion, EngineId, PropellantFraction};
        use crate::power::PowerSource;
        use crate::propellant::Propellant;
        use crate::rocket::{RocketDesign, RocketDesignId};
        use crate::stage::{Stage, StageId};
        let ion = EngineDesign {
            id: EngineId(1), name: "Ion".into(),
            cycle: EngineCycle::ElectricPropulsion,
            thrust_n: 5.0, mass_kg: 35.0, isp_s: 3000.0,


            propellant_mix: vec![PropellantFraction {
                propellant: Propellant::Xenon, mass_fraction: 1.0,
            }],
            propulsion: Propulsion::Electric { power_draw_w: 150_000.0 },
        };
        let stage = Stage {
            id: StageId(1), name: "S1".into(),
            engine: ion, engine_count: 1,
            propellant_mass_kg: 1_000.0, structural_mass_kg: 200.0,
            fairing: None,
            material: crate::structure::StructuralMaterial::Aluminium,
            power_sources: vec![PowerSource::new_solar_panel(panel_w)],
            landing: None, heat_shield: None, legs: None, recovery: None,
            docking_port: None, refinements: Default::default(), landings: 0, avionics_w: 0.0,
        };
        RocketDesign {
            id: RocketDesignId(1), name: "Ion".into(),
            stage_groups: vec![vec![stage]],
        }
    }

    #[test]
    fn build_route_for_rocket_stretches_burns_far_from_sun() {
        // An ion craft burning at Mars (1.52 AU) gets less panel power
        // than the same burn at Earth (1 AU). With the same engine the
        // burn_days should be larger on the Mars-side leg.
        use crate::rocket::RocketId;
        let design = ion_spacecraft_design(300_000.0);
        let rocket = design.instantiate(RocketId(1), 100.0);

        // Path crossing the heliocentric backbone from Earth toward Mars.
        let path = vec!["earth_escape", "mars_transfer", "mars_capture"];
        let legs = build_route_for_rocket(&path, &design, &rocket, 100.0);
        assert_eq!(legs.len(), 2);
        // Leg 0 starts at earth_escape (1.0 AU), leg 1 at mars_transfer
        // (1.52 AU). Same engine, same panel — leg 1 should be slower.
        assert!(legs[1].burn_days >= legs[0].burn_days,
            "expected Mars-side burn to be at least as long: \
             leg0={} leg1={}", legs[0].burn_days, legs[1].burn_days);
    }

    /// Leaving a surface, the leg costs the transfer plus the ascent's
    /// gravity loss — the figure the planner took off the design's budget
    /// — and a leg from orbit costs the transfer alone.
    #[test]
    fn surface_leg_pays_the_ascent_gravity() {
        let (design, rocket) = tiny_spacecraft(1, 3_000.0, 200.0);
        let transfer = DELTA_V_MAP.transfer("earth_surface", "leo").unwrap();
        let mass = design.total_mass_kg();
        let edge = transfer.delta_v_for(false, mass).unwrap_or_else(|| transfer.cost_for_mass(mass));
        let gravity: f64 = DesignPerformance::compute(&design, 0.0, "earth_surface")
            .ascent.gravity_by_group.iter().sum();
        assert!(gravity > 100.0, "fixture premise: the climb costs something ({gravity:.0} m/s)");

        let legs = build_route_for_rocket(&["earth_surface", "leo"], &design, &rocket, 0.0);
        assert!((legs[0].delta_v_cost - (edge + gravity)).abs() < 1e-6,
            "surface leg {:.0} should be edge {edge:.0} + gravity {gravity:.0}", legs[0].delta_v_cost);

        let in_orbit = design.instantiate(crate::rocket::RocketId(2), 0.0);
        let legs = build_route_for_rocket(&["leo", "gto"], &design, &in_orbit, 0.0);
        let transfer = DELTA_V_MAP.transfer("leo", "gto").unwrap();
        let edge = transfer.delta_v_for(false, mass).unwrap_or_else(|| transfer.cost_for_mass(mass));
        assert!((legs[0].delta_v_cost - edge).abs() < 1e-6,
            "a leg from orbit owes no ascent: {:.0} vs edge {edge:.0}", legs[0].delta_v_cost);
        assert_eq!(ascent_gravity_cost(&design, 0.0, "leo"), 0.0);
    }

    /// The plan's promise in one number: after flying the first leg the
    /// way the route bills it, the propellant left is exactly what the
    /// planner said would be left — planner budget less route Δv. The
    /// first stage pays its Isp penalty multiplicatively in flight and
    /// subtractively in the planner; they agree because the stage burns
    /// out on the ascent.
    #[test]
    fn arrival_matches_the_planner_budget() {
        use crate::rocket::{RocketDesign, RocketDesignId, RocketId};
        let (lower, _) = tiny_spacecraft(1, 60_000.0, 4_000.0);
        let (upper, _) = tiny_spacecraft(2, 8_000.0, 800.0);
        let mut s1 = lower.stage_groups[0][0].clone();
        s1.engine.thrust_n = 1_200_000.0;
        s1.engine.set_nozzle_for_exit_pressure(9_000_000.0, 60_000.0, 1.2); // penalised at the pad
        let mut s2 = upper.stage_groups[0][0].clone();
        s2.engine.thrust_n = 150_000.0;
        s2.engine.isp_s = 340.0;
        let design = RocketDesign {
            id: RocketDesignId(9), name: "Budget".into(),
            stage_groups: vec![vec![s1], vec![s2]],
        };
        let payload = 500.0;
        let perf = DesignPerformance::compute(&design, payload, "earth_surface");
        assert!(perf.ascent.overexpansion > 10.0 && perf.ascent.gravity_by_group[0] > 100.0,
            "fixture premise: the ascent charges both losses");
        let (path, route_dv) = DELTA_V_MAP
            .shortest_path_for_rocket("earth_surface", "leo", &design, payload)
            .expect("fixture reaches LEO");
        let budget_left = perf.total_planner_dv() - route_dv;
        assert!(budget_left > 0.0);

        let mut rocket = design.instantiate(RocketId(9), payload);
        let legs = build_route_for_rocket(&path, &design, &rocket, payload);
        assert_eq!(legs.len(), 1);
        let result = rocket.burn_sequential(&design, legs[0].delta_v_cost, "earth_surface");
        assert!((result.dv_achieved - legs[0].delta_v_cost).abs() < 1e-6, "the leg is flown in full");
        assert!(result.groups_jettisoned.contains(&0), "the first stage burns out on the ascent");
        let left = rocket.remaining_delta_v(&design);
        assert!((left - budget_left).abs() < 1.0,
            "in orbit with {left:.1} m/s, planner budgeted {budget_left:.1}");
    }

    #[test]
    fn build_route_for_rocket_zero_thrust_zero_burn_days() {
        // Panel too small to power the engine at all → effective thrust
        // is zero → burn_days = 0 (caller is expected to refuse the
        // flight, but the function itself should produce a coherent vec).
        use crate::rocket::RocketId;
        let design = ion_spacecraft_design(1.0); // 1 W panel for a 150 kW engine
        let rocket = design.instantiate(RocketId(1), 0.0);
        let path = vec!["leo", "meo"];
        let legs = build_route_for_rocket(&path, &design, &rocket, 0.0);
        assert_eq!(legs.len(), 1);
        assert_eq!(legs[0].burn_days, 0,
            "with zero effective thrust, burn_days should be 0");
    }
}
