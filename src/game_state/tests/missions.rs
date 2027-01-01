//! Mission scripts in flight (28_NONLINEAR_STAGING.md §7.3): a run
//! issues its script's steps as the game's own launches, flights,
//! undockings and dockings.

use super::*;
use crate::location::LocationId;
use crate::cargo::{CargoKind, Collect, LoadFor};
use crate::mission::tests::{csm, hopper, launcher, lem, returner};
use crate::mission::{
    dry_run, Bound, ContractSlot, ContractSlotId, MissionScript, Role, RoleId, RoleStart, RunState, SlotCargo, SlotStart, Step, StepProblem,
};

const SATURN: RocketProjectId = RocketProjectId(1);
const CSM: RocketProjectId = RocketProjectId(2);
const LEM: RocketProjectId = RocketProjectId(3);

fn loc(id: &str) -> LocationId {
    LocationId::of(id)
}

/// A flawless project for `design`, and `units` of it on the shelf.
fn shelve(gs: &mut GameState, project: RocketProjectId, design: RocketDesign, units: u64) {
    let mut rp = RocketProject::new(project, design, &gs.balance);
    rp.flaws.clear();
    let (design_id, name) = (rp.design.id, rp.design.name.clone());
    gs.player_company.rocket_projects.push(rp);
    for n in 0..units {
        gs.player_company.manufacturing.inventory.rockets.push(crate::manufacturing::InventoryRocket {
            stage_costs: Vec::new(), stage_flights: Vec::new(),
            item_id: crate::manufacturing::InventoryItemId(project.0 * 100 + n),
            rocket_project_id: project, design_id, rocket_name: name.clone(),
            build_cost: 0.0, revision: 0, rocket_flaws: Vec::new(), grounded_until: None, stage_engine_flaws: Vec::new(),
        });
    }
}

fn shelf(gs: &GameState, project: RocketProjectId) -> usize {
    gs.player_company.manufacturing.inventory.rockets.iter().filter(|r| r.rocket_project_id == project).count()
}

fn role(name: &str, project: RocketProjectId, start: RoleStart) -> Role {
    Role { name: name.into(), project, start }
}

/// The lunar landing of §7.1, and a company with the hardware for it.
pub(crate) fn apollo() -> (GameState, MissionScript) {
    let mut gs = GameState::new("Test".into(), 1);
    let (ship, lander) = (csm(), lem());
    shelve(&mut gs, SATURN, launcher(ship.total_mass_kg() + lander.total_mass_kg()), 1);
    shelve(&mut gs, CSM, ship, 1);
    shelve(&mut gs, LEM, lander, 1);
    let (saturn, ship, lander) = (RoleId(0), RoleId(1), RoleId(2));
    let script = MissionScript {
        name: "Lunar landing".into(),
        roles: vec![
            role("Saturn", SATURN, RoleStart::OnPad),
            role("CSM", CSM, RoleStart::CarriedBy(saturn)),
            role("LEM", LEM, RoleStart::CarriedBy(ship)),
        ],
        steps: vec![
            Step::Fly { who: saturn, to: loc("leo") },
            Step::Release { carrier: saturn, who: ship },
            Step::Abandon { who: saturn },
            Step::Fly { who: ship, to: loc("lunar_orbit") },
            Step::Release { carrier: ship, who: lander },
            Step::Fly { who: lander, to: loc("lunar_surface") },
            Step::Wait { days: 3 },
            Step::Fly { who: lander, to: loc("lunar_orbit") },
            Step::Dock { who: lander, onto: ship },
            Step::Release { carrier: ship, who: lander },
            Step::Abandon { who: lander },
            Step::Fly { who: ship, to: loc("earth_surface") },
        ],
        contracts: Vec::new(),
    };
    (gs, script)
}

/// Days until the run is no longer running, the game unpaused each day
/// as a player would.
fn run_out(gs: &mut GameState, limit: u32) -> u32 {
    for day in 0..limit {
        if !gs.mission_runs[0].is_running() {
            return day;
        }
        gs.advance_day();
    }
    panic!("still at step {} after {limit} days: {:?}", gs.mission_runs[0].cursor + 1, gs.mission_runs[0].state);
}

fn where_is<'a>(gs: &'a GameState, name: &str) -> Option<&'a str> {
    gs.spacecraft.iter().find(|s| s.name == name).map(|s| s.location.name())
}

/// The whole script, flown: one launch carries all three, the lander
/// goes down and comes back, and the mother ship comes home alone.
#[test]
fn the_apollo_script_flies_to_the_end() {
    let (mut gs, script) = apollo();
    // The ship's one stage has flown twice before.
    let ship = gs.player_company.manufacturing.inventory.rockets.iter_mut().find(|r| r.rocket_project_id == CSM).unwrap();
    (ship.stage_costs, ship.stage_flights) = (vec![7.0], vec![2]);
    let id = gs.start_mission(&script, &[], &[]).expect("it closes");
    // Every unit is taken at the start; the launch is already away
    // with the other two aboard, at any depth.
    assert_eq!((shelf(&gs, SATURN), shelf(&gs, CSM), shelf(&gs, LEM)), (0, 0, 0));
    assert_eq!(gs.active_flights.len(), 1);
    let run = &gs.mission_runs[0];
    assert_eq!((run.id, run.cursor, run.issued), (id, 0, true));
    assert!(run.roles.iter().all(|r| matches!(r.bound, Bound::Vehicle(_))));
    let Payload::Spacecraft { name, nested_payloads, deploy_at, .. } = &gs.active_flights[0].payloads[0] else { panic!() };
    assert_eq!((name.as_str(), deploy_at), ("CSM 1", &None));
    assert!(matches!(&nested_payloads[0], Payload::Spacecraft { name, .. } if name == "LEM 1"));

    // A run is part of the save: it goes on from where it was.
    let saved = serde_json::to_string(&gs).unwrap();
    let mut gs: GameState = serde_json::from_str(&saved).unwrap();

    let days = run_out(&mut gs, 60);
    let run = &gs.mission_runs[0];
    assert_eq!(run.state, RunState::Done, "{:?}", run.state);
    assert_eq!(run.cursor, script.steps.len());
    // Where everything ended up: the launcher and the lander left in
    // their orbits, in the fleet; the ship home, and with the mission
    // over on the shelf, as a stage that has flown once more.
    assert_eq!(where_is(&gs, "Saturn 1"), Some("leo"));
    assert_eq!(where_is(&gs, "LEM 1"), Some("lunar_orbit"));
    assert_eq!(where_is(&gs, "CSM 1"), None);
    let [stage] = &gs.player_company.manufacturing.inventory.stages[..] else { panic!("one stage") };
    assert_eq!((stage.rocket_project_id, stage.build_cost, stage.flights), (CSM, 7.0, 3));
    assert!(gs.spacecraft.iter().all(|s| s.payloads.is_empty()));
    assert!(gs.active_flights.is_empty());
    // The dry run's days, and at most one more for each flight the
    // script issues after the first (a step is issued the day after
    // the one before it lands).
    let dry = crate::mission::dry_run(&script, &gs.mission_vehicles(&script, &[]), &[], loc("earth_surface"), &gs.balance).total_days();
    assert!((dry..=dry + 4).contains(&days), "{days} days against the dry run's {dry}");

    let log: Vec<String> = gs.event_log.iter().map(|(_, e)| e.to_string()).collect();
    for line in [
        "Mission started: Lunar landing", "Undocked: CSM 1 from Saturn 1 at Low Earth Orbit",
        "Docked: LEM 1 onto CSM 1 at Lunar Orbit", "Mission complete: Lunar landing",
    ] {
        assert!(log.iter().any(|l| l == line), "{line} not in {log:#?}");
    }
}

/// A mission is not started on hardware that is not there, or that
/// the dry run says cannot fly it; and nothing is taken when it is
/// refused.
#[test]
fn a_mission_needs_its_hardware_and_a_script_that_closes() {
    let (mut gs, script) = apollo();
    let lander = gs.player_company.manufacturing.inventory.rockets.pop().unwrap();
    assert_eq!(gs.start_mission(&script, &[], &[]).unwrap_err(), "no LEM in inventory for LEM");
    assert_eq!((shelf(&gs, SATURN), shelf(&gs, CSM)), (1, 1), "nothing taken");
    gs.player_company.manufacturing.inventory.rockets.push(lander);

    // A lander that cannot get back up: refused at the ascent.
    gs.player_company.rocket_projects[2].design.stage_groups[0][0].propellant_mass_kg = 6_500.0;
    let err = gs.start_mission(&script, &[], &[]).unwrap_err();
    assert!(err.starts_with("step 8: LEM cannot reach Lunar Orbit"), "{err}");
    assert_eq!((shelf(&gs, SATURN), shelf(&gs, CSM), shelf(&gs, LEM)), (1, 1, 1));
    assert!(gs.mission_runs.is_empty() && gs.active_flights.is_empty());

    let mut ring = script.clone();
    ring.roles[0].start = RoleStart::CarriedBy(RoleId(2));
    assert!(gs.start_mission(&ring, &[], &[]).unwrap_err().contains("carried in a ring"));
}

/// A role lost in the middle: the run stops there, the game pauses,
/// and what survives is in the fleet for the player.
#[test]
fn a_lost_role_stops_the_mission_and_hands_the_rest_back() {
    let (mut gs, script) = apollo();
    gs.start_mission(&script, &[], &[]).unwrap();
    // Run until the lander is down and the ship is waiting for it.
    for _ in 0..30 {
        if gs.mission_runs[0].cursor == 6 {
            break;
        }
        gs.advance_day();
    }
    assert_eq!(gs.mission_runs[0].cursor, 6, "waiting on the surface");
    assert_eq!(where_is(&gs, "LEM 1"), Some("lunar_surface"));
    // The ship is lost in orbit.
    let ship = gs.spacecraft.iter().position(|s| s.name == "CSM 1").unwrap();
    gs.spacecraft.remove(ship);
    gs.speed = GameSpeed::Normal;
    gs.advance_day();
    let run = &gs.mission_runs[0];
    assert_eq!(run.state, RunState::Stopped { step: 6, reason: "CSM was lost".into() });
    assert_eq!(gs.speed, GameSpeed::Paused);
    assert_eq!(where_is(&gs, "LEM 1"), Some("lunar_surface"), "the lander is the player's to fly");
    let log: Vec<String> = gs.event_log.iter().map(|(_, e)| e.to_string()).collect();
    assert!(log.iter().any(|l| l == "Mission stopped: Lunar landing at step 7 — CSM was lost"), "{log:#?}");
    // A stopped run does nothing more.
    gs.advance_day();
    assert_eq!(gs.mission_runs[0].cursor, 6);
}

/// A ship sent up to a tug that is already out there.
fn tug_again_script() -> MissionScript {
    let (tug, lifter, ship) = (RoleId(0), RoleId(1), RoleId(2));
    MissionScript {
        name: "Tug again".into(),
        roles: vec![
            role("Tug", CSM, RoleStart::Parked),
            role("Lifter", RocketProjectId(5), RoleStart::OnPad),
            role("Ship", LEM, RoleStart::CarriedBy(lifter)),
        ],
        steps: vec![
            Step::Fly { who: lifter, to: loc("leo") },
            Step::Release { carrier: lifter, who: ship },
            Step::Abandon { who: lifter },
            Step::Dock { who: ship, onto: tug },
        ],
        contracts: Vec::new(),
    }
}

/// `tug_again_script` with its hardware and a tug parked in LEO.
pub(crate) fn tug_again() -> (GameState, MissionScript, SpacecraftId) {
    let mut gs = GameState::new("Test".into(), 1);
    let tug = csm();
    shelve(&mut gs, RocketProjectId(5), launcher(lem().total_mass_kg()), 1);
    shelve(&mut gs, LEM, lem(), 1);
    shelve(&mut gs, CSM, tug.clone(), 0);
    let id = SpacecraftId(700);
    gs.spacecraft.push(Spacecraft {
        id, name: "CSM 1".into(), rocket: tug.instantiate(crate::rocket::RocketId(700), 0.0), design: tug,
        location: loc("leo"), rocket_project_id: CSM, payloads: Vec::new(), rocket_flaws: Vec::new(), stage_engine_flaws: Vec::new(),
    });
    (gs, tug_again_script(), id)
}

/// Two launches in one script, and the tug played by a spacecraft
/// already parked: its lifter's unit is never taken.
#[test]
fn two_launches_and_a_parked_tug() {
    let mut gs = GameState::new("Test".into(), 1);
    let (tug_design, ship_design) = (csm(), lem());
    shelve(&mut gs, RocketProjectId(4), launcher(tug_design.total_mass_kg()), 1);
    shelve(&mut gs, RocketProjectId(5), launcher(ship_design.total_mass_kg()), 1);
    shelve(&mut gs, CSM, tug_design, 1);
    shelve(&mut gs, LEM, ship_design, 1);
    // The two lifters are the same shape at different sizes; tell them
    // apart in the fleet.
    for (project, name) in [(4, "Lifter A"), (5, "Lifter B")] {
        gs.player_company.manufacturing.inventory.rockets.iter_mut()
            .find(|r| r.rocket_project_id == RocketProjectId(project)).unwrap().rocket_name = name.into();
    }
    let (lift_a, tug, lift_b, ship) = (RoleId(0), RoleId(1), RoleId(2), RoleId(3));
    let script = MissionScript {
        name: "Tug and ship".into(),
        roles: vec![
            role("Lifter A", RocketProjectId(4), RoleStart::OnPad),
            role("Tug", CSM, RoleStart::CarriedBy(lift_a)),
            role("Lifter B", RocketProjectId(5), RoleStart::OnPad),
            role("Ship", LEM, RoleStart::CarriedBy(lift_b)),
        ],
        steps: vec![
            Step::Fly { who: lift_a, to: loc("leo") },
            Step::Release { carrier: lift_a, who: tug },
            Step::Abandon { who: lift_a },
            Step::Fly { who: lift_b, to: loc("leo") },
            Step::Release { carrier: lift_b, who: ship },
            Step::Abandon { who: lift_b },
            Step::Dock { who: ship, onto: tug },
            Step::Fly { who: tug, to: loc("lunar_orbit") },
            Step::Release { carrier: tug, who: ship },
            Step::Fly { who: ship, to: loc("lunar_surface") },
        ],
        contracts: Vec::new(),
    };
    gs.start_mission(&script, &[], &[]).unwrap();
    assert_eq!(shelf(&gs, RocketProjectId(5)), 0, "the second launch's unit is held from the start");
    assert!(matches!(gs.mission_runs[0].roles[2].bound, Bound::Held(_)));
    run_out(&mut gs, 60);
    assert_eq!(gs.mission_runs[0].state, RunState::Done);
    assert_eq!(where_is(&gs, "LEM 1"), Some("lunar_surface"));
    assert_eq!(where_is(&gs, "CSM 1"), Some("lunar_orbit"));
    assert_eq!((where_is(&gs, "Lifter A 1"), where_is(&gs, "Lifter B 1")), (Some("leo"), Some("leo")));

    // Again, with the tug that is already out there. It went to lunar
    // orbit; bring it back to LEO by hand first.
    let tug_at = gs.spacecraft.iter().position(|s| s.name == "CSM 1").unwrap();
    gs.fly_spacecraft(tug_at, "leo");
    while !gs.active_flights.is_empty() {
        gs.advance_day();
    }
    let parked = gs.spacecraft.iter().find(|s| s.name == "CSM 1").expect("the tug made it back");
    assert_eq!(parked.location, loc("leo"));
    let parked_id = parked.id;
    let tug = RoleId(0);
    let script = tug_again_script();
    shelve_more(&mut gs, RocketProjectId(5), "Lifter C");
    shelve_more(&mut gs, LEM, "LEM");
    assert_eq!(gs.start_mission(&script, &[], &[]).unwrap_err(), "no spacecraft chosen for Tug");
    assert_eq!(shelf(&gs, LEM), 1, "nothing taken");
    gs.mission_runs.clear();
    gs.start_mission(&script, &[(tug, parked_id)], &[]).unwrap();
    // The tug is spoken for while that run is going.
    shelve_more(&mut gs, RocketProjectId(5), "Lifter D");
    shelve_more(&mut gs, LEM, "LEM");
    assert_eq!(gs.start_mission(&script, &[(tug, parked_id)], &[]).unwrap_err(), "CSM 1 is already on a mission");
    assert_eq!(gs.mission_runs.len(), 1);
    run_out(&mut gs, 60);
    assert_eq!(gs.mission_runs[0].state, RunState::Done, "{:?}", gs.mission_runs[0].state);
    let tug_sc = gs.spacecraft.iter().find(|s| s.name == "CSM 1").unwrap();
    assert_eq!((tug_sc.id, tug_sc.location), (parked_id, loc("leo")), "the same spacecraft, where it was");
    assert!(matches!(&tug_sc.payloads[..], [Payload::Spacecraft { name, .. }] if name == "LEM 2"), "still carrying the ship");
    assert_eq!(gs.spacecraft.iter().filter(|s| s.name == "CSM 1").count(), 1);
}

fn shelve_more(gs: &mut GameState, project: RocketProjectId, name: &str) {
    let design_id = gs.player_company.rocket_projects.iter().find(|rp| rp.project_id == project).unwrap().design.id;
    let n = gs.player_company.manufacturing.inventory.rockets.len() as u64 + 900;
    gs.player_company.manufacturing.inventory.rockets.push(crate::manufacturing::InventoryRocket {
        stage_costs: Vec::new(), stage_flights: Vec::new(),
        item_id: crate::manufacturing::InventoryItemId(n),
        rocket_project_id: project, design_id, rocket_name: name.into(),
        build_cost: 0.0, revision: 0, rocket_flaws: Vec::new(), grounded_until: None, stage_engine_flaws: Vec::new(),
    });
}

/// A pad abort is not a failure: the unit goes back to being held,
/// grounded, and the run launches it when the stand-down is over.
#[test]
fn a_pad_abort_is_waited_out() {
    use crate::flaw::{Flaw, FlawConsequence, FlawId, FlawPhase};
    let (mut gs, script) = apollo();
    let abort = Flaw {
        id: FlawId(1), description: "sticky valve".into(), consequence: FlawConsequence::PadAbort { delay_days: 4 },
        activation_chance: 1.0, discovery_roll: 0.0, discovered: false,
        trigger: crate::flaw::FlawTrigger::PerFlight, phase: FlawPhase::Ignition, stage_group: Some(0),
        exposure: crate::flaw::FlawExposure::Analysis, arms: Default::default(),
    };
    gs.player_company.manufacturing.inventory.rockets[0].rocket_flaws = vec![abort];
    let start = gs.date;
    gs.start_mission(&script, &[], &[]).unwrap();
    assert!(gs.active_flights.is_empty(), "scrubbed");
    let run = &gs.mission_runs[0];
    assert!(run.is_running() && run.cursor == 0 && !run.issued);
    assert!(run.roles.iter().all(|r| matches!(r.bound, Bound::Held(_))), "all three still held, none lost with the scrub");
    assert_eq!(shelf(&gs, SATURN), 0, "held by the run, not back on the shelf");
    // The flaw was found by the scrub; the vehicle still carries it, so
    // clear it as a retrofit would, and let the stand-down pass.
    let Bound::Held(unit) = &mut gs.mission_runs[0].roles[0].bound else { panic!() };
    assert_eq!(unit.grounded_until, Some(start.add_days(4)));
    unit.rocket_flaws.clear();
    for _ in 0..3 {
        gs.advance_day();
        assert!(gs.active_flights.is_empty(), "still standing down");
    }
    run_out(&mut gs, 60);
    assert_eq!(gs.mission_runs[0].state, RunState::Done);
}

// ── Contracts in scripts (28_1_MISSIONS_TAB.md §5) ───────────────────

const BOOSTER: RocketProjectId = RocketProjectId(6);
const PAY: f64 = 40_000_000.0;
const COMSAT_KG: f64 = 500.0;

pub(crate) fn comsat(id: u64, destination: &str) -> contract::Contract {
    contract::Contract {
        id: contract::ContractId(id), name: format!("Comsat {id}"), destination: destination.into(),
        payload_kg: COMSAT_KG, payment: PAY, deadline: GameDate::new(2099, 1, 1),
        status: contract::ContractStatus::Accepted, market_id: Default::default(), campaign_id: None,
        bid_deadline: None, budget_ceiling: 0.0, player_bid: None, itinerary: None, collect: None,
    }
}

const SLOT: ContractSlotId = ContractSlotId(0);
const COMSAT: contract::ContractId = contract::ContractId(1);

/// The tug and comsat of §5.1, a company with the hardware for it and
/// the contract on its books: a booster to LEO, a tug on to GEO with
/// the satellite, and back for the next one.
pub(crate) fn tug_and_comsat() -> (GameState, MissionScript) {
    let mut gs = GameState::new("Test".into(), 1);
    let tug_design = csm();
    shelve(&mut gs, BOOSTER, launcher(tug_design.total_mass_kg() + COMSAT_KG), 1);
    shelve(&mut gs, CSM, tug_design, 1);
    gs.player_company.active_contracts.push(comsat(1, "geo"));
    let (booster, tug) = (RoleId(0), RoleId(1));
    let script = MissionScript {
        name: "Comsat by tug".into(),
        roles: vec![role("Booster", BOOSTER, RoleStart::OnPad), role("Tug", CSM, RoleStart::CarriedBy(booster))],
        steps: vec![
            Step::Fly { who: booster, to: loc("leo") },
            Step::Release { carrier: booster, who: tug },
            Step::Abandon { who: booster },
            Step::Fly { who: tug, to: loc("geo") },
            Step::Deliver { slot: SLOT },
            Step::Fly { who: tug, to: loc("gto") },
        ],
        contracts: vec![ContractSlot { name: "Payload".into(), start: SlotStart::Aboard(tug), planning_kg: 1_000.0 }],
    };
    (gs, script)
}

/// What the customers have paid so far, in order.
fn paid(gs: &GameState) -> Vec<f64> {
    gs.event_log.iter().filter_map(|(_, e)| match e {
        GameEvent::PaymentReceived { amount, .. } => Some(*amount),
        _ => None,
    }).collect()
}

/// Days pass until the run is at `cursor` and its flight, if that is
/// what the step is, is away.
fn until_step(gs: &mut GameState, cursor: usize) {
    for _ in 0..60 {
        if gs.mission_runs[0].cursor >= cursor {
            break;
        }
        gs.advance_day();
    }
    assert_eq!(gs.mission_runs[0].cursor, cursor, "{:?}", gs.mission_runs[0].state);
}

/// End to end: the satellite goes up in the tug, is not paid for at
/// the stop in LEO, is at GEO, and the tug goes on without it.
#[test]
fn a_tug_delivers_a_comsat_and_is_paid_once() {
    let (mut gs, script) = tug_and_comsat();
    let id = gs.start_mission(&script, &[], &[(SLOT, COMSAT)]).unwrap();
    assert_eq!(gs.mission_runs[0].id, id);
    // The cargo is in the tug's hold, inside the booster.
    let Payload::Spacecraft { nested_payloads, .. } = &gs.active_flights[0].payloads[0] else { panic!() };
    assert!(matches!(&nested_payloads[..], [Payload::ContractDelivery { contract_id: COMSAT, payload_kg }] if *payload_kg == COMSAT_KG));

    until_step(&mut gs, 3);
    assert!(paid(&gs).is_empty(), "LEO is not where it is going");
    assert_eq!(gs.player_company.active_contracts.len(), 1);
    let saved = serde_json::to_string(&gs).unwrap();
    let mut gs: GameState = serde_json::from_str(&saved).unwrap();

    until_step(&mut gs, 5);
    assert_eq!(paid(&gs), vec![PAY]);
    assert!(gs.player_company.active_contracts.is_empty());
    assert!(gs.active_flights[0].payloads.is_empty(), "the tug flies on empty");
    let days = run_out(&mut gs, 60);
    assert_eq!(gs.mission_runs[0].state, RunState::Done, "after {days}: {:?}", gs.mission_runs[0].state);
    assert_eq!(paid(&gs), vec![PAY], "once");
    assert_eq!(where_is(&gs, "CSM 1"), Some("gto"));
}

/// The dry run carries the cargo until it is delivered: at the slot's
/// planning mass while writing, at the contract's when it is picked,
/// and not at all for a slot flown empty.
#[test]
fn the_dry_run_weighs_the_cargo() {
    let (gs, script) = tug_and_comsat();
    let vehicles = gs.mission_vehicles(&script, &[]);
    let fly = |cargo: &[Option<SlotCargo>]| {
        let run = dry_run(&script, &vehicles, cargo, loc("earth_surface"), &gs.balance);
        assert!(run.closes(), "{:?}", run.first_problem());
        (run.steps[3].load_kg.unwrap(), run.steps[5].load_kg.unwrap(), run.steps[3].dv_left.unwrap())
    };
    let (planned, after, planned_left) = fly(&script.planned_cargo());
    assert_eq!((planned, after), (1_000.0, 0.0));
    let (real, _, real_left) = fly(&[Some(SlotCargo { kg: COMSAT_KG, destination: Some(loc("geo")) })]);
    assert_eq!(real, COMSAT_KG);
    let (empty, _, empty_left) = fly(&[None]);
    assert_eq!(empty, 0.0);
    assert!(planned_left < real_left && real_left < empty_left);

    // Wanted somewhere else, or delivered twice.
    let run = dry_run(&script, &vehicles, &[Some(SlotCargo { kg: 1.0, destination: Some(loc("leo")) })], loc("earth_surface"), &gs.balance);
    let (step, problem) = run.first_problem().unwrap();
    assert_eq!((step, problem), (4, &StepProblem::WrongPlace { slot: SLOT, at: loc("geo"), wanted: loc("leo") }));
    let mut twice = script.clone();
    twice.steps.insert(5, Step::Deliver { slot: SLOT });
    let run = dry_run(&twice, &vehicles, &twice.planned_cargo(), loc("earth_surface"), &gs.balance);
    assert_eq!(run.first_problem(), Some((5, &StepProblem::Delivered { slot: SLOT })));
}

/// The flight that brings the cargo to its destination decides the pay
/// (Q9): a booster that fell short costs nothing once the tug has made
/// GEO; a tug that falls short costs half.
#[test]
fn the_last_flight_decides_the_pay() {
    for (short_step, share) in [(0, 1.0), (3, 0.5)] {
        let (mut gs, script) = tug_and_comsat();
        assert_eq!(gs.balance.flight.partial_payment_fraction, 0.5);
        gs.start_mission(&script, &[], &[(SLOT, COMSAT)]).unwrap();
        until_step(&mut gs, short_step);
        assert_eq!(gs.active_flights.len(), 1);
        gs.active_flights[0].launch_partial = Some("3% short".into());
        if short_step == 0 {
            until_step(&mut gs, 3);
            assert_eq!(gs.mission_runs[0].contracts[0].partial.as_deref(), Some("3% short"), "remembered while parked");
        }
        until_step(&mut gs, 5);
        assert_eq!(paid(&gs), vec![PAY * share], "short on step {}", short_step + 1);
    }
}

/// A one-rocket script pays what the same manual launch pays, partial
/// or not, so neither way of flying is the better deal.
#[test]
fn a_one_rocket_script_pays_like_a_manual_launch() {
    for partial in [None, Some("3% short".to_string())] {
        let hardware = || {
            let mut gs = GameState::new("Test".into(), 1);
            shelve(&mut gs, BOOSTER, launcher(5_000.0), 1);
            gs.player_company.active_contracts.push(comsat(1, "leo"));
            gs
        };
        let mut manual = hardware();
        let item = manual.player_company.manufacturing.inventory.rockets[0].item_id;
        let (mission, payloads) = manual.build_launch_payloads(&[0], &[]).unwrap();
        manual.launch_mission(item, &mission, payloads, true).unwrap();
        let mut scripted = hardware();
        let script = MissionScript {
            name: "Plain launch".into(), roles: vec![role("Booster", BOOSTER, RoleStart::OnPad)],
            steps: vec![Step::Fly { who: RoleId(0), to: loc("leo") }, Step::Deliver { slot: SLOT }],
            contracts: vec![ContractSlot { name: "Payload".into(), start: SlotStart::Aboard(RoleId(0)), planning_kg: 0.0 }],
        };
        scripted.start_mission(&script, &[], &[(SLOT, COMSAT)]).unwrap();
        for gs in [&mut manual, &mut scripted] {
            gs.active_flights[0].launch_partial = partial.clone();
            for _ in 0..3 {
                gs.advance_day();
            }
        }
        assert_eq!(paid(&manual), vec![if partial.is_some() { PAY / 2.0 } else { PAY }]);
        assert_eq!(paid(&scripted), paid(&manual));
        assert_eq!(scripted.player_company.reputation.total(), manual.player_company.reputation.total());
    }
}

/// While a mission has a contract it is nobody else's to fly, and
/// needs no rocket kept back for it.
#[test]
fn a_contract_on_a_mission_is_spoken_for() {
    let (mut gs, script) = tug_and_comsat();
    assert_eq!(gs.player_accepted_unflown(), 1);
    gs.start_mission(&script, &[], &[(SLOT, COMSAT)]).unwrap();
    for cursor in [0, 3] {
        until_step(&mut gs, cursor);
        assert_eq!(gs.player_accepted_unflown(), 0);
        assert_eq!(gs.build_launch_payloads(&[0], &[]).unwrap_err(), ManifestError::ContractSpokenFor { contract: "Comsat 1".into() });
    }
    shelve_more(&mut gs, BOOSTER, "Booster 2");
    shelve_more(&mut gs, CSM, "Tug 2");
    assert_eq!(gs.start_mission(&script, &[], &[(SLOT, COMSAT)]).unwrap_err(), "Comsat 1 is already on its way or on a mission");
    // The script flies as well with nothing in the slot.
    gs.start_mission(&script, &[], &[]).unwrap();
    for _ in 0..40 {
        gs.advance_day();
    }
    assert!(gs.mission_runs.iter().all(|r| r.state == RunState::Done), "{:?}", gs.mission_runs.iter().map(|r| &r.state).collect::<Vec<_>>());
    assert_eq!(paid(&gs), vec![PAY]);
}

/// A mission is not launched on a contract it cannot keep.
#[test]
fn contracts_a_mission_cannot_keep_are_refused() {
    let (mut gs, script) = tug_and_comsat();
    let mut refused = |script: &MissionScript, change: &dyn Fn(&mut contract::Contract)| {
        let mut c = comsat(1, "geo");
        change(&mut c);
        gs.player_company.active_contracts = vec![c];
        let err = gs.start_mission(script, &[], &[(SLOT, COMSAT)]).unwrap_err();
        assert!(gs.mission_runs.is_empty() && shelf(&gs, BOOSTER) == 1 && shelf(&gs, CSM) == 1, "nothing taken");
        err
    };
    assert_eq!(refused(&script, &|c| c.destination = "leo".into()),
        format!("step 5: Payload is at {}, and is wanted at {}", loc("geo").location().display_name, loc("leo").location().display_name));
    assert_eq!(refused(&script, &|c| c.id = contract::ContractId(9)), "the contract for Payload is not on the books");
    assert!(refused(&script, &|c| c.itinerary = Some(contract::Itinerary { via: loc("lunar_orbit"), dwell_days: 1 }))
        .contains("there-and-back"));
    let mut kept = script.clone();
    kept.steps.remove(4);
    assert_eq!(refused(&kept, &|_| {}), "no step delivers Payload");

    // A deadline it makes to the day is taken; a day less is not.
    let (mut on_time, _) = tug_and_comsat();
    on_time.start_mission(&script, &[], &[(SLOT, COMSAT)]).unwrap();
    let start = on_time.date;
    until_step(&mut on_time, 5);
    let days = start.days_until(&on_time.date);
    let err = refused(&script, &|c| c.deadline = start.add_days(days - 1));
    assert!(err.starts_with("step 5: Comsat 1 is due"), "{err}");
    let (mut gs, _) = tug_and_comsat();
    gs.player_company.active_contracts[0].deadline = start.add_days(days);
    gs.start_mission(&script, &[], &[(SLOT, COMSAT)]).unwrap();
    until_step(&mut gs, 5);
    assert_eq!(paid(&gs), vec![PAY]);
}

#[test]
fn a_malformed_slot_is_named() {
    let (_, script) = tug_and_comsat();
    assert!(script.validate().is_empty());
    let mut parked = script.clone();
    parked.roles[1].start = RoleStart::Parked;
    assert_eq!(parked.validate(), vec!["Payload is aboard Tug, which does not start on the ground".to_string()]);
    let mut bad = script.clone();
    bad.contracts.push(ContractSlot { name: "Payload".into(), start: SlotStart::Aboard(RoleId(8)), planning_kg: f64::NAN });
    bad.steps.push(Step::Deliver { slot: ContractSlotId(5) });
    assert_eq!(bad.validate(), vec![
        "two contract slots are named Payload".to_string(),
        "Payload has no sensible planning mass".to_string(),
        "Payload is aboard a role that does not exist".to_string(),
        "step 7 names a contract slot that does not exist".to_string(),
    ]);
    // A script from before there were slots still loads.
    let mut old = serde_json::to_value(&script).unwrap();
    old.as_object_mut().unwrap().remove("contracts");
    assert!(serde_json::from_value::<MissionScript>(old).unwrap().contracts.is_empty());
}

fn certain_flaw(phase: crate::flaw::FlawPhase, consequence: crate::flaw::FlawConsequence) -> crate::flaw::Flaw {
    crate::flaw::Flaw {
        id: crate::flaw::FlawId(1), description: "sticky latch".into(), consequence,
        activation_chance: 1.0, discovery_roll: 0.0, discovered: false,
        trigger: crate::flaw::FlawTrigger::PerFlight, phase, stage_group: Some(0),
        exposure: crate::flaw::FlawExposure::Analysis, arms: Default::default(),
    }
}

/// The tug's deploy flaw bites where the satellite is let go, once:
/// the contract is forfeit, and the tug, unhurt, finishes its script.
#[test]
fn a_deploy_flaw_bites_at_the_delivery() {
    use crate::flaw::{FlawConsequence, FlawPhase};
    let (mut gs, script) = tug_and_comsat();
    gs.player_company.manufacturing.inventory.rockets.iter_mut().find(|r| r.rocket_project_id == CSM).unwrap()
        .rocket_flaws = vec![certain_flaw(FlawPhase::PayloadDeploy, FlawConsequence::PayloadLoss)];
    gs.start_mission(&script, &[], &[(SLOT, COMSAT)]).unwrap();
    let lost = |gs: &GameState| gs.event_log.iter().filter(|(_, e)| matches!(e, GameEvent::PayloadLost { .. })).count();
    until_step(&mut gs, 3);
    assert_eq!(lost(&gs), 0);
    let before = gs.player_company.reputation.total();
    until_step(&mut gs, 5);
    assert_eq!(lost(&gs), 1);
    assert!(paid(&gs).is_empty() && gs.player_company.active_contracts.is_empty());
    let shown = gs.scenes.iter().filter(|s| matches!(s.kind, crate::scene::SceneKind::Deploy { .. }) && s.trouble()).count();
    assert_eq!(shown, 1, "the delivery is shown");
    assert!(gs.player_company.reputation.total() < before);
    assert!(gs.mission_runs[0].is_running());
}

/// Lost inside the tug inside the booster is lost all the same: a
/// launch failure forfeits the contract, as it does by hand.
#[test]
fn a_launch_failure_forfeits_cargo_at_any_depth() {
    use crate::flaw::{FlawConsequence, FlawPhase};
    let (mut gs, script) = tug_and_comsat();
    gs.player_company.manufacturing.inventory.rockets.iter_mut().find(|r| r.rocket_project_id == BOOSTER).unwrap()
        .rocket_flaws = vec![certain_flaw(FlawPhase::Ignition, FlawConsequence::StageLoss)];
    gs.start_mission(&script, &[], &[(SLOT, COMSAT)]).unwrap();
    assert!(matches!(&gs.mission_runs[0].state, RunState::Stopped { step: 0, .. }), "{:?}", gs.mission_runs[0].state);
    assert!(gs.player_company.active_contracts.is_empty() && paid(&gs).is_empty());
    assert!(gs.player_company.reputation.lost_payload_factor < 0.0, "known for losing a customer's payload");
}

/// A tug that goes dark in its parking orbit takes the satellite with
/// it: a lost payload, as on a flight that is lost, with the contract
/// still open to be flown again.
#[test]
fn cargo_on_a_parked_tug_that_dies_is_a_lost_payload() {
    let (mut gs, mut script) = tug_and_comsat();
    script.steps.insert(3, Step::Wait { days: 20 });
    gs.start_mission(&script, &[], &[(SLOT, COMSAT)]).unwrap();
    until_step(&mut gs, 3);
    let tug = gs.spacecraft.iter_mut().find(|s| s.name == "CSM 1").unwrap();
    tug.rocket.extra_draw_w = 1.0e9;
    for _ in 0..3 {
        gs.advance_day();
    }
    assert_eq!(gs.mission_runs[0].state, RunState::Stopped { step: 3, reason: "Tug was lost".into() });
    assert!(gs.player_company.reputation.lost_payload_factor < 0.0);
    assert!(paid(&gs).is_empty());
    assert_eq!(gs.player_accepted_unflown(), 1, "the contract is there to fly again");
}

/// A stopped mission hands the cargo back with the vehicle: flown on
/// by hand it is kept aboard at a stop on the way and paid for where
/// it is wanted. Already there when the mission stops, it is settled.
#[test]
fn cargo_of_a_stopped_mission_is_the_players_to_deliver() {
    let (mut gs, script) = tug_and_comsat();
    gs.start_mission(&script, &[], &[(SLOT, COMSAT)]).unwrap();
    until_step(&mut gs, 3);
    // The tug is on its way; the player's script is over.
    gs.mission_runs[0].state = RunState::Stopped { step: 3, reason: "test".into() };
    let flight = &mut gs.active_flights[0];
    let gto = flight.route.iter().position(|l| l.to == loc("gto")).expect("by way of GTO");
    flight.route.truncate(gto + 1);
    let settle = |gs: &mut GameState| for _ in 0..30 {
        if gs.active_flights.is_empty() {
            break;
        }
        gs.advance_day();
    };
    settle(&mut gs);
    assert_eq!(where_is(&gs, "CSM 1"), Some("gto"));
    assert!(paid(&gs).is_empty(), "GTO is not where it is wanted");
    let tug = gs.spacecraft.iter().position(|s| s.name == "CSM 1").unwrap();
    assert_eq!(crate::flight::contracts_aboard(&gs.spacecraft[tug].payloads), vec![COMSAT]);
    gs.fly_spacecraft(tug, "geo");
    settle(&mut gs);
    assert_eq!(paid(&gs), vec![PAY]);

    let (mut gs, mut script) = tug_and_comsat();
    script.steps.remove(2); // the booster stays in the mission, to be lost
    script.steps.insert(3, Step::Wait { days: 30 });
    gs.start_mission(&script, &[], &[(SLOT, COMSAT)]).unwrap();
    until_step(&mut gs, 3);
    assert_eq!(where_is(&gs, "CSM 1"), Some("geo"));
    assert!(paid(&gs).is_empty(), "not delivered yet");
    gs.spacecraft.retain(|s| s.name != "Saturn 1");
    gs.advance_day();
    assert!(matches!(&gs.mission_runs[0].state, RunState::Stopped { .. }));
    assert_eq!(paid(&gs), vec![PAY], "it was where it was wanted");
}

/// A ship and the tug it docks with, parked together in LEO, `flaws` on
/// each and a flawless project behind them that shares the flaw.
fn ship_and_tug(ship_dv: Option<f64>, tug_dv: Option<f64>) -> GameState {
    use crate::flaw::{FlawConsequence, FlawPhase};
    let mut gs = GameState::new("Test".into(), 1);
    for (n, project, design, dv) in [(700, LEM, lem(), ship_dv), (701, CSM, csm(), tug_dv)] {
        shelve(&mut gs, project, design.clone(), 0);
        let flaws: Vec<_> = dv.map(|dv| certain_flaw(FlawPhase::Rendezvous, FlawConsequence::ExtraDeltaV(dv))).into_iter().collect();
        gs.player_company.rocket_projects.last_mut().unwrap().flaws = flaws.clone();
        gs.spacecraft.push(Spacecraft {
            id: SpacecraftId(n), name: design.name.clone(), rocket: design.instantiate(crate::rocket::RocketId(n), 0.0), design,
            location: loc("leo"), rocket_project_id: project, payloads: Vec::new(), rocket_flaws: flaws, stage_engine_flaws: Vec::new(),
        });
    }
    gs
}

/// What the docked ship has left, m/s, and whether it is still whole.
fn docked_ship(gs: &GameState) -> (f64, bool) {
    let Payload::Spacecraft { design, rocket, .. } = &gs.spacecraft[0].payloads[0] else { panic!() };
    (rocket.remaining_delta_v(design), rocket.stage_states[0][0].attached)
}

/// A rendezvous flaw on either side costs the craft doing the docking
/// that much delta-v, is found, and never stops the dock
/// (28_2_DOCKING_AND_CARGO.md §2).
#[test]
fn a_rendezvous_flaw_costs_the_docking_craft_delta_v() {
    let left = |ship, tug| {
        let mut gs = ship_and_tug(ship, tug);
        let tug_fuel = gs.spacecraft[1].rocket.stage_states[0][0].propellant_remaining_kg;
        gs.dock_spacecraft(0, 1).unwrap();
        assert_eq!(gs.spacecraft[0].rocket.stage_states[0][0].propellant_remaining_kg, tug_fuel, "the one waiting burns nothing");
        for (project, flawed) in [(LEM, ship.is_some()), (CSM, tug.is_some())] {
            let rp = gs.player_company.rocket_projects.iter().find(|rp| rp.project_id == project).unwrap();
            assert_eq!(rp.flaws.iter().filter(|f| f.discovered).count(), usize::from(flawed));
            assert!(rp.flight_review.as_ref().unwrap().exercised.contains(&(crate::flaw::FlawPhase::Rendezvous, 0)));
        }
        let log: Vec<String> = gs.event_log.iter().map(|(_, e)| e.to_string()).collect();
        assert_eq!(log.iter().any(|l| l.contains("m/s more to dock")), ship.is_some() || tug.is_some(), "{log:#?}");
        docked_ship(&gs).0
    };
    let clean = left(None, None);
    assert!((clean - left(Some(80.0), None) - 80.0).abs() < 1e-3);
    assert!((clean - left(None, Some(60.0)) - 60.0).abs() < 1e-3);
    assert!((clean - left(Some(80.0), Some(60.0)) - 140.0).abs() < 1e-3);
}

/// A docking is shown, and counts towards both designs' being routine;
/// a flaw on either side makes it a full-length one that counts for
/// neither (30_ANIMATIONS.md §6.2).
#[test]
fn a_docking_is_shown_and_counted_for_both() {
    let dock = |flaw: Option<f64>, runs: [u32; 2]| {
        let mut gs = ship_and_tug(None, flaw);
        for (project, runs) in [LEM, CSM].into_iter().zip(runs) {
            gs.player_company.rocket_projects.iter_mut().find(|rp| rp.project_id == project).unwrap().clean_runs.dockings = runs;
        }
        gs.dock_spacecraft(0, 1).unwrap();
        let [scene] = &gs.scenes[..] else { panic!("one scene, got {}", gs.scenes.len()) };
        assert_eq!((scene.vehicle.as_str(), scene.destination.as_str()), (lem().name.as_str(), csm().name.as_str()));
        assert_eq!(scene.trouble(), flaw.is_some());
        assert!(scene.steps.iter().flat_map(|s| &s.faults).all(|f| f.source.starts_with(&csm().name)), "it says whose it was");
        let now = [LEM, CSM].map(|p| gs.player_company.rocket_projects.iter().find(|rp| rp.project_id == p).unwrap().clean_runs.dockings);
        (scene.full, now)
    };
    assert_eq!(dock(None, [0, 0]), (true, [1, 1]));
    assert_eq!(dock(None, [3, 2]), (true, [3, 3]), "routine for one side only");
    assert_eq!(dock(None, [3, 3]), (false, [3, 3]));
    assert_eq!(dock(Some(40.0), [3, 1]), (true, [3, 1]));
}

/// With less than that in its tanks it docks on what it has.
#[test]
fn a_rendezvous_flaw_never_loses_the_craft() {
    for fuel in [0.0, 10.0] {
        let mut gs = ship_and_tug(Some(5_000.0), None);
        gs.spacecraft[0].rocket.stage_states[0][0].propellant_remaining_kg = fuel;
        gs.dock_spacecraft(0, 1).unwrap();
        let (dv, whole) = docked_ship(&gs);
        assert!(whole && dv < 1.5, "{fuel} kg: {dv}");
    }
}

/// In a mission the same dock costs the lander the same, and the
/// mission goes on.
#[test]
fn a_mission_docks_through_a_rendezvous_flaw() {
    use crate::flaw::{FlawConsequence, FlawPhase};
    let (mut gs, script) = apollo();
    gs.player_company.manufacturing.inventory.rockets.iter_mut().find(|r| r.rocket_project_id == LEM).unwrap()
        .rocket_flaws = vec![certain_flaw(FlawPhase::Rendezvous, FlawConsequence::ExtraDeltaV(40.0))];
    gs.start_mission(&script, &[], &[]).unwrap();
    run_out(&mut gs, 60);
    assert_eq!(gs.mission_runs[0].state, RunState::Done);
    let log: Vec<String> = gs.event_log.iter().map(|(_, e)| e.to_string()).collect();
    assert_eq!(log.iter().filter(|l| l.contains("40 m/s more to dock")).count(), 1, "{log:#?}");
}

// ── Cargo collected out there (28_2_DOCKING_AND_CARGO.md §3) ─────────

const SAMPLE: contract::ContractId = contract::ContractId(77);
const SAMPLE_KG: f64 = 60.0;
const PROSPECTOR: RocketProjectId = RocketProjectId(20);
const RETURNER: RocketProjectId = RocketProjectId(21);
const HOPPER: RocketProjectId = RocketProjectId(22);

fn regolith() -> Collect {
    Collect { kind: CargoKind::AsteroidRegolith, from: loc("bennu_surface") }
}

fn sample_contract() -> contract::Contract {
    contract::Contract { name: "Bennu sample".into(), payload_kg: SAMPLE_KG, collect: Some(regolith()), ..comsat(SAMPLE.0, "earth_surface") }
}

/// The sample return the plan opens with, and the hardware and contract
/// for it. The contract wants less than the script was planned with.
pub(crate) fn sample_return() -> (GameState, MissionScript) {
    let mut gs = GameState::new("Test".into(), 1);
    let (tug_design, hopper) = (returner(), hopper());
    shelve(&mut gs, PROSPECTOR, launcher(tug_design.total_mass_kg() + hopper.total_mass_kg()), 1);
    shelve(&mut gs, RETURNER, tug_design, 1);
    shelve(&mut gs, HOPPER, hopper, 1);
    for rp in &mut gs.player_company.rocket_projects {
        rp.status = crate::rocket_project::RocketDesignStatus::Testing { work_completed: 0.0 };
    }
    gs.player_company.active_contracts.push(sample_contract());
    let (booster, tug, lander) = (RoleId(0), RoleId(1), RoleId(2));
    let script = MissionScript {
        name: "Bennu sample return".into(),
        roles: vec![
            role("Booster", PROSPECTOR, RoleStart::OnPad),
            role("Tug", RETURNER, RoleStart::CarriedBy(booster)),
            role("Lander", HOPPER, RoleStart::CarriedBy(tug)),
        ],
        steps: vec![
            Step::Fly { who: booster, to: loc("leo") },
            Step::Release { carrier: booster, who: tug },
            Step::Abandon { who: booster },
            Step::Fly { who: tug, to: loc("bennu_orbit") },
            Step::Release { carrier: tug, who: lander },
            Step::Fly { who: lander, to: loc("bennu_surface") },
            Step::Load { slot: SLOT, who: lander },
            Step::Fly { who: lander, to: loc("bennu_orbit") },
            Step::Dock { who: lander, onto: tug },
            Step::Transfer { slot: SLOT, to: tug },
            Step::Release { carrier: tug, who: lander },
            Step::Abandon { who: lander },
            Step::Fly { who: tug, to: loc("earth_surface") },
            Step::Deliver { slot: SLOT },
        ],
        contracts: vec![ContractSlot { name: "Sample".into(), start: SlotStart::Collected(regolith()), planning_kg: 100.0 }],
    };
    (gs, script)
}

fn problems(gs: &GameState, script: &MissionScript) -> Option<(usize, StepProblem)> {
    let vehicles = gs.mission_vehicles(script, &[]);
    dry_run(script, &vehicles, &script.planned_cargo(), loc("earth_surface"), &gs.balance).first_problem().map(|(i, p)| (i, p.clone()))
}

/// End to end: fourteen steps, one launch, and the sample is paid for
/// on the ground, once.
#[test]
fn a_bennu_sample_comes_home() {
    let (mut gs, script) = sample_return();
    assert_eq!(problems(&gs, &script), None);
    gs.start_mission(&script, &[], &[(SLOT, SAMPLE)]).unwrap();
    assert!(gs.start_mission(&script, &[], &[(SLOT, SAMPLE)]).is_err(), "promised already");
    let mut seen_aboard = Vec::new();
    for _ in 0..2_000 {
        if !gs.mission_runs[0].is_running() { break }
        gs.advance_day();
        // A save in the middle carries on.
        gs = serde_json::from_str(&serde_json::to_string(&gs).unwrap()).unwrap();
        let on = gs.mission_runs[0].contracts[0].aboard;
        if seen_aboard.last() != Some(&on) { seen_aboard.push(on); }
    }
    assert_eq!(gs.mission_runs[0].state, RunState::Done);
    assert_eq!(seen_aboard.last(), Some(&Some(RoleId(1))), "it ended on the tug");
    assert_eq!(paid(&gs), vec![PAY], "once");
    assert!(gs.player_company.active_contracts.is_empty());
    assert_eq!((where_is(&gs, "Hopper 1"), where_is(&gs, "Returner 1")), (Some("bennu_orbit"), None), "home, and on the shelf");
    assert_eq!(gs.player_company.manufacturing.inventory.stages.len(), 1);
    assert!(gs.spacecraft.iter().all(|s| s.payloads.is_empty()));
    let says = |want: &str| gs.event_log.iter().any(|(_, e)| e.to_string() == want);
    assert!(says("Loaded at Bennu Surface: asteroid regolith for a contract (60 kg) aboard Hopper 1"));
    assert!(says("Transferred: asteroid regolith for a contract (60 kg), Hopper 1 to Returner 1"));
}

/// Flown for nobody it is collected all the same, at the planning mass,
/// and is nothing on Earth.
#[test]
fn a_sample_for_nobody_is_collected_and_gone() {
    let (mut gs, mut script) = sample_return();
    script.steps.truncate(10);
    gs.start_mission(&script, &[], &[]).unwrap();
    run_out(&mut gs, 2_000);
    assert_eq!(gs.mission_runs[0].state, RunState::Done);
    let tug = gs.spacecraft.iter().position(|s| s.name == "Returner 1").unwrap();
    let own = |p: &Payload| matches!(p, Payload::Cargo { mass_kg, contract: None, .. } if *mass_kg == 100.0);
    assert!(gs.spacecraft[tug].payloads.iter().any(own));
    assert!(gs.undock_payload(tug, 0));
    let tug = gs.spacecraft.iter().position(|s| s.name == "Returner 1").unwrap();
    gs.fly_spacecraft(tug, "earth_surface");
    for _ in 0..1_000 {
        gs.advance_day();
    }
    assert!(gs.active_flights.is_empty());
    assert!(paid(&gs).is_empty(), "an open contract is not met by cargo that was not loaded for it");
    assert!(gs.spacecraft.iter().all(|s| s.payloads.is_empty()));

    // The whole script the same way.
    let (mut gs, script) = sample_return();
    gs.start_mission(&script, &[], &[]).unwrap();
    run_out(&mut gs, 2_000);
    assert_eq!(gs.mission_runs[0].state, RunState::Done);
    assert!(paid(&gs).is_empty());
}

/// What the script gets wrong about cargo is said at the step.
#[test]
fn cargo_steps_say_what_is_wrong() {
    let (gs, script) = sample_return();
    let change = |f: &dyn Fn(&mut MissionScript)| {
        let mut s = script.clone();
        f(&mut s);
        problems(&gs, &s)
    };
    let lander = RoleId(2);
    assert_eq!(change(&|s| s.steps[6] = Step::Load { slot: SLOT, who: RoleId(1) }),
        Some((6, StepProblem::NotFoundHere { slot: SLOT, at: loc("bennu_orbit"), from: loc("bennu_surface") })));
    assert_eq!(change(&|s| s.steps[9] = Step::Transfer { slot: SLOT, to: lander }), Some((9, StepProblem::AlreadyOn { slot: SLOT, role: lander })));
    assert_eq!(change(&|s| s.steps.swap(8, 9)), Some((8, StepProblem::NotDocked { role: lander, other: RoleId(1) })));
    assert_eq!(change(&|s| { s.steps.remove(6); }), Some((8, StepProblem::NotLoaded { slot: SLOT })));

    let mut twice = script.clone();
    twice.steps.insert(7, Step::Load { slot: SLOT, who: lander });
    assert_eq!(twice.validate(), vec!["Sample is loaded twice".to_string()]);
    let mut nowhere = script.clone();
    nowhere.contracts[0].start = SlotStart::Collected(Collect { from: loc("leo"), ..regolith() });
    assert_eq!(nowhere.validate(), vec!["there is no asteroid regolith on Low Earth Orbit".to_string()]);
    assert_eq!(script.clone().remove_slot(SLOT), Err("Sample is loaded by step 7".into()));

    // Each contract in the sort of slot it is for.
    let (mut gs, script) = sample_return();
    gs.player_company.active_contracts.push(comsat(1, "earth_surface"));
    assert_eq!(gs.contracts_free_for_slot(&script.contracts[0]), vec![SAMPLE]);
    assert!(gs.start_mission(&script, &[], &[(SLOT, COMSAT)]).unwrap_err().contains("not collected"));
    let (mut gs, script) = tug_and_comsat();
    gs.player_company.active_contracts.push(sample_contract());
    assert_eq!(gs.contracts_free_for_slot(&script.contracts[0]), vec![COMSAT]);
    assert!(gs.start_mission(&script, &[], &[(SLOT, SAMPLE)]).unwrap_err().contains("asteroid regolith"));
}

/// An outbound payload moves to a parked tug, and the ship that brought
/// it is let go.
#[test]
fn a_comsat_moves_between_vehicles() {
    let (mut gs, _) = tug_and_comsat();
    for (n, project, design) in [(700, LEM, lem()), (701, CSM, csm())] {
        gs.spacecraft.push(Spacecraft {
            id: SpacecraftId(n), name: design.name.clone(), rocket: design.instantiate(crate::rocket::RocketId(n), 0.0), design,
            location: loc("leo"), rocket_project_id: project, payloads: Vec::new(), rocket_flaws: Vec::new(), stage_engine_flaws: Vec::new(),
        });
    }
    gs.spacecraft[0].payloads.push(Payload::ContractDelivery { contract_id: COMSAT, payload_kg: COMSAT_KG });
    gs.dock_spacecraft(0, 1).unwrap();
    let total = gs.spacecraft[0].payloads[0].mass_kg();
    gs.transfer_cargo(0, 0, false, 0).unwrap();
    let mass = |gs: &GameState| gs.spacecraft[0].payloads.iter().map(|p| p.mass_kg()).sum::<f64>();
    assert!((mass(&gs) - total).abs() < 1e-6, "nothing gained or lost");
    assert_eq!(gs.spacecraft[0].rocket.payload_mass_kg, mass(&gs));
    assert_eq!(gs.spacecraft[0].payloads[1].contract(), Some(COMSAT));
    assert!(gs.put_off_cargo(0, None, 1).is_err(), "a customer's satellite is not thrown away");
    // And back down, past the vehicle it goes into.
    gs.spacecraft[0].payloads.swap(0, 1);
    gs.transfer_cargo(0, 1, true, 0).unwrap();
    assert_eq!(gs.spacecraft[0].payloads.len(), 1);
    assert_eq!(crate::flight::contracts_aboard(&gs.spacecraft[0].payloads), vec![COMSAT]);
    assert!(gs.transfer_cargo(0, 0, true, 0).is_err(), "a vehicle is not cargo");
}

/// A ship on Bennu with what it would have left after getting there: on
/// full tanks it is too heavy for its canopy at home.
fn parked_on_bennu(gs: &mut GameState, flaws: Vec<crate::flaw::Flaw>) {
    let ship = returner();
    let mut rocket = ship.instantiate(crate::rocket::RocketId(700), 0.0);
    rocket.burn_at_most(&ship, 5_500.0, "bennu_surface");
    gs.spacecraft.push(Spacecraft {
        id: SpacecraftId(700), name: "Ship".into(), rocket, design: ship, location: loc("bennu_surface"),
        rocket_project_id: RETURNER, payloads: Vec::new(), rocket_flaws: flaws, stage_engine_flaws: Vec::new(),
    });
}

/// By hand, with no mission: loaded for the contract, once, put off,
/// loaded again, and paid for on landing.
#[test]
fn a_sample_return_flown_by_hand() {
    let (mut gs, _) = sample_return();
    parked_on_bennu(&mut gs, Vec::new());
    let kind = regolith().kind;
    assert_eq!(gs.contracts_collecting(kind, loc("bennu_surface")), vec![SAMPLE]);
    assert!(gs.contracts_collecting(kind, loc("eros_surface")).is_empty(), "from there and nowhere else");
    assert!(gs.load_cargo(0, CargoKind::MarsSoil, LoadFor::Own { kg: 1.0 }).is_err());
    for kg in [0.0, -5.0, f64::NAN] {
        assert!(gs.load_cargo(0, kind, LoadFor::Own { kg }).is_err());
    }
    let empty_dv = gs.spacecraft[0].remaining_delta_v();
    gs.load_cargo(0, kind, LoadFor::Contract(SAMPLE)).unwrap();
    assert!(gs.spacecraft[0].remaining_delta_v() < empty_dv, "it weighs something");
    assert!(gs.contracts_collecting(kind, loc("bennu_surface")).is_empty());
    assert!(gs.load_cargo(0, kind, LoadFor::Contract(SAMPLE)).unwrap_err().contains("already on its way"));
    gs.put_off_cargo(0, None, 0).unwrap();
    assert_eq!(gs.spacecraft[0].remaining_delta_v(), empty_dv);
    gs.load_cargo(0, kind, LoadFor::Contract(SAMPLE)).unwrap();
    gs.fly_spacecraft(0, "earth_surface");
    assert_eq!(gs.active_flights.len(), 1);
    for _ in 0..1_000 {
        gs.advance_day();
    }
    assert_eq!(paid(&gs), vec![PAY]);
}

/// A sample broken open at the touchdown is lost and its contract is
/// not: there is time to fetch another.
#[test]
fn a_wrecked_sample_leaves_its_contract_open() {
    use crate::flaw::{FlawConsequence, FlawPhase};
    let (mut gs, _) = sample_return();
    parked_on_bennu(&mut gs, vec![certain_flaw(FlawPhase::Landing, FlawConsequence::PayloadLoss)]);
    gs.load_cargo(0, regolith().kind, LoadFor::Contract(SAMPLE)).unwrap();
    gs.fly_spacecraft(0, "earth_surface");
    for _ in 0..1_000 {
        gs.advance_day();
    }
    assert!(gs.active_flights.is_empty());
    assert!(paid(&gs).is_empty());
    assert!(gs.event_log.iter().any(|(_, e)| matches!(e, GameEvent::PayloadLost { .. })));
    assert_eq!(gs.contracts_collecting(regolith().kind, regolith().from), vec![SAMPLE]);
}

// ── Contracts for samples (28_2_DOCKING_AND_CARGO.md §3.3) ───────────

/// The first program Asteroid Prospecting announces for which `want`
/// holds, as if drawn today.
pub(crate) fn prospecting_program(gs: &mut GameState, want: impl Fn(&contract::Campaign) -> bool) -> contract::Campaign {
    use rand::SeedableRng;
    let arch = contract::default_archetypes().into_iter().find(|a| a.key == "market_prospector").unwrap();
    let spec = contract::CampaignSpec { spawn_chance_per_month: 1.0, ..arch.campaign.clone().unwrap() };
    let mut rng = rand::rngs::StdRng::seed_from_u64(3);
    (0..400).find_map(|_| {
        contract::spawn_campaign(&arch.template, &spec, &mut rng, &mut gs.next_campaign_id, gs.date, 1.0, &[]).filter(|c| want(c))
    }).expect("drawn sooner or later")
}

pub(crate) fn from_bennu(c: &contract::Campaign) -> bool {
    c.collect == Some(regolith())
}

/// Landings go on being ordered, and samples beside them: light, dear,
/// under names of their own, and with time for the trip.
#[test]
fn prospecting_orders_landings_and_samples() {
    let (mut gs, script) = sample_return();
    let landing = prospecting_program(&mut gs, |c| c.collect.is_none());
    assert!(landing.destination.ends_with("_surface") && landing.destination != "earth_surface");
    assert!(landing.payload_kg >= 300.0 && (365..=540).contains(&landing.interval_days));
    let names = ["Regolith Return", "Core Sample Series", "Ore Grade Survey"];
    assert!(!names.contains(&landing.name.as_str()));

    for body in ["bennu", "eros"] {
        let from = loc(&format!("{body}_surface"));
        let c = prospecting_program(&mut gs, |c| c.collect.is_some_and(|k| k.from == from));
        assert!(names.contains(&c.name.as_str()), "{}", c.name);
        assert_eq!(c.destination, "earth_surface");
        assert!((20.0..=100.0).contains(&c.payload_kg) && c.payload_kg % 5.0 == 0.0, "{} kg", c.payload_kg);
        // The floor, less a block discount of up to a tenth.
        assert!(c.payment_per_mission >= 180_000_000.0, "{}", c.payment_per_mission);
        let mut there = script.clone();
        let orbit = loc(&format!("{body}_orbit"));
        for step in &mut there.steps {
            if let Step::Fly { to, .. } = step {
                *to = if *to == loc("bennu_orbit") { orbit } else if *to == loc("bennu_surface") { from } else { *to };
            }
        }
        there.contracts[0].start = SlotStart::Collected(Collect { from, ..regolith() });
        let days = gs.planning_dry_run(&there).unwrap().total_days();
        assert!(days + 120 < c.interval_days, "{body}: {days} days there and back, {} to do it", c.interval_days);
    }
}

/// Whether a sample can be flown is whether a saved script closes with
/// it, on finished designs, to where it is wanted.
#[test]
fn a_sample_takes_a_saved_mission() {
    let (mut gs, script) = sample_return();
    let mission = sample_contract().mission();
    assert_eq!(mission.describe(), "asteroid regolith from Bennu Surface to Earth Surface");
    assert!(!gs.can_fly_mission(&mission, 60.0), "nothing saved");
    assert!(gs.capable_projects_for_mission(&mission, 60.0).is_empty(), "and no one design does it");

    let save = |gs: &mut GameState, f: &dyn Fn(&mut MissionScript)| {
        let mut s = script.clone();
        f(&mut s);
        gs.player_company.mission_scripts = vec![s];
        gs.can_fly_mission(&mission, 60.0)
    };
    assert!(save(&mut gs, &|_| {}));
    assert!(!save(&mut gs, &|s| s.steps.truncate(13)), "not handed over");
    assert!(!save(&mut gs, &|s| { s.steps.remove(6); }), "not loaded");
    assert!(!save(&mut gs, &|s| s.steps[12] = Step::Fly { who: RoleId(1), to: loc("leo") }), "to the wrong place");
    assert!(save(&mut gs, &|_| {}));
    assert!(!gs.can_fly_mission(&mission, 50_000.0), "too heavy");
    let elsewhere = contract::Mission { collect: Some(Collect { from: loc("eros_surface"), ..regolith() }), ..mission.clone() };
    assert!(!gs.can_fly_mission(&elsewhere, 60.0));

    // Costed as one of each unit: built ones by their record.
    let projects = gs.player_company.rocket_projects.iter().map(|rp| rp.design.id).collect::<Vec<_>>();
    let (_, estimate, basis) = gs.script_for_mission(&mission, 60.0).unwrap();
    assert_eq!(basis, CostBasis::MaterialEstimate);
    assert!(estimate > 0.0);
    for (id, cost) in projects.iter().zip([30e6, 5e6, 2e6]) {
        gs.player_company.rocket_cost_history.insert(*id, vec![cost]);
    }
    let (_, cost, basis) = gs.script_for_mission(&mission, 60.0).unwrap();
    assert_eq!((cost, basis), (37e6, CostBasis::BuildHistory));
    // The cheaper of two.
    let mut dear = script.clone();
    dear.name = "Two boosters".into();
    dear.roles.push(role("Spare", PROSPECTOR, RoleStart::OnPad));
    gs.player_company.mission_scripts.insert(0, dear);
    assert_eq!(gs.script_for_mission(&mission, 60.0).unwrap().0.name, script.name);

    assert!(gs.script_in_stock(&script));
    gs.player_company.manufacturing.inventory.rockets.pop();
    assert!(!gs.script_in_stock(&script));
    gs.player_company.rocket_projects[1].retired = true;
    assert!(!gs.can_fly_mission(&mission, 60.0), "a retired design takes no new work");
}

/// A sample program from its announcement to its pay: nobody else bids,
/// the first contract falls due, and a mission fetches it in time.
#[test]
fn a_sample_program_is_won_and_flown() {
    let (mut gs, script) = sample_return();
    gs.player_company.active_contracts.clear();
    gs.player_company.money = 5e9;
    gs.player_company.mission_scripts.push(script.clone());
    let program = prospecting_program(&mut gs, from_bennu);
    let (id, due) = (program.id, program.next_issue_date);
    for rival in &gs.competitors {
        assert_eq!(rival.compute_block_bid(&program, &gs.balance, &gs.seed), None);
    }
    gs.active_campaigns.push(program);
    let basis = gs.campaign_bid_basis(id);
    assert_eq!(basis.rocket.as_deref(), Some("Bennu sample return"));
    assert!(basis.cost.unwrap().0 > 0.0);
    gs.place_campaign_bid(id, 200e6).unwrap();
    while gs.player_company.active_contracts.iter().all(|c| c.collect.is_none()) {
        assert!(gs.date <= due.add_days(1), "no contract");
        gs.advance_day();
    }
    let at = gs.player_company.active_contracts.iter().position(|c| c.collect.is_some()).unwrap();
    let c = gs.player_company.active_contracts[at].clone();
    assert!(c.name.contains("Flight 1 to Earth from Bennu"), "{}", c.name);
    assert!(matches!(gs.build_launch_payloads(&[at], &[]), Err(ManifestError::NothingToLaunch { .. })));
    // On the shelf since the start of the test, and not aged by it.
    gs.start_mission(&script, &[], &[(SLOT, c.id)]).unwrap();
    while gs.mission_runs[0].is_running() {
        gs.advance_day();
    }
    assert_eq!(gs.mission_runs[0].state, RunState::Done);
    assert!(gs.date < c.deadline, "{} against {}", gs.date, c.deadline);
    assert!(gs.event_log.iter().any(|(_, e)| matches!(e, GameEvent::PaymentReceived { amount, contract_name } if *amount == 200e6 && *contract_name == c.name)));
}

/// Standing bid rules and rivals' single bids leave samples alone.
#[test]
fn nobody_bids_on_a_sample_by_rule() {
    let (mut gs, script) = sample_return();
    gs.player_company.mission_scripts.push(script);
    let mut c = gs.player_company.active_contracts.remove(0);
    c.bid_deadline = Some(gs.date.add_days(20));
    c.budget_ceiling = 1e9;
    c.market_id = gs.markets[0].id;
    assert!(gs.competitors.iter().all(|k| k.compute_bid(&c, &gs.balance, &gs.seed).is_none()));
    gs.player_company.bid_rules.insert(c.market_id, BidRule { enabled: true, margin: 0.5 });
    for id in gs.player_company.rocket_projects.iter().map(|rp| rp.design.id).collect::<Vec<_>>() {
        gs.player_company.rocket_cost_history.insert(id, vec![1e6]);
    }
    let id = c.id;
    gs.available_contracts.push(c);
    let index = gs.available_contracts.len() - 1;
    assert_eq!(gs.bid_basis(index).cost, Some((3e6, CostBasis::BuildHistory)), "by hand it has a price");
    for _ in 0..5 {
        gs.advance_day();
    }
    assert_eq!(gs.available_contracts.iter().find(|c| c.id == id).unwrap().player_bid, None);
}

/// A vehicle on Earth stays whole while its mission runs, and then goes
/// to the shelf with what is docked to it: the stages both still have
/// (29_SPACECRAFT_UI.md §4b).
#[test]
fn a_landed_vehicle_is_shelved_with_what_it_carries_once_its_mission_is_over() {
    let (mut gs, script) = apollo();
    gs.start_mission(&script, &[], &[]).unwrap();
    let on_mission = |gs: &GameState| gs.spacecraft.iter().position(|s| gs.vehicle_on_mission(s.rocket.id).is_some());
    for _ in 0..30 {
        if on_mission(&gs).is_some() { break; }
        gs.advance_day();
    }
    let i = on_mission(&gs).expect("one parks along the way");
    let mut events = Vec::new();
    let sc = &mut gs.spacecraft[i];
    sc.location = loc("earth_surface");
    let name = sc.name.clone();
    let project = sc.rocket_project_id;
    let lander = lem();
    let mut rocket = lander.instantiate(crate::rocket::RocketId(9_001), 0.0);
    rocket.stage_states[0][0].damaged = true;
    sc.payloads = vec![Payload::Spacecraft {
        deploy_at: None, design: lander, rocket, nested_payloads: Vec::new(), rocket_project_id: LEM, name: "LEM 9".into(),
        rocket_flaws: Vec::new(), stage_engine_flaws: Vec::new(),
    }];
    let attached = sc.rocket.stage_states.iter().flatten().filter(|s| s.attached).count();
    gs.shelve_landed(&mut events);
    assert!(events.is_empty() && where_is(&gs, &name) == Some("earth_surface"), "the mission has it");

    gs.mission_runs[0].state = RunState::Done;
    gs.shelve_landed(&mut events);
    assert_eq!(where_is(&gs, &name), None);
    let stages = &gs.player_company.manufacturing.inventory.stages;
    assert_eq!(stages.iter().filter(|s| s.rocket_project_id == project).count(), attached);
    let of_lander: Vec<_> = stages.iter().filter(|s| s.rocket_project_id == LEM).map(|s| s.condition).collect();
    assert_eq!(of_lander, [crate::manufacturing::StageCondition::Damaged]);
    let said: Vec<String> = events.iter().map(|e| e.to_string()).collect();
    assert_eq!(said.len(), 2);
    assert_eq!(said[1], "Recovered: LEM 9 — 1 stage on the shelf to refurbish, damaged");
}
