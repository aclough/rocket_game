//! Mission scripts in flight (28_NONLINEAR_STAGING.md §7.3): a run
//! issues its script's steps as the game's own launches, flights,
//! undockings and dockings.

use super::*;
use crate::location::LocationId;
use crate::mission::tests::{csm, launcher, lem};
use crate::mission::{Bound, MissionScript, Role, RoleId, RoleStart, RunState, Step};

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
fn apollo() -> (GameState, MissionScript) {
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
    let id = gs.start_mission(&script, &[]).expect("it closes");
    // Every unit is taken at the start; the launch is already away
    // with the other two aboard, at any depth.
    assert_eq!((shelf(&gs, SATURN), shelf(&gs, CSM), shelf(&gs, LEM)), (0, 0, 0));
    assert_eq!(gs.active_flights.len(), 1);
    let run = &gs.mission_runs[0];
    assert_eq!((run.id, run.cursor, run.issued), (id, 0, true));
    assert!(run.roles.iter().all(|r| matches!(r.bound, Bound::Vehicle(_))));
    let Payload::Spacecraft { name, nested_payloads, deploy_at, .. } = &gs.active_flights[0].payloads[0] else { panic!() };
    assert_eq!((name.as_str(), deploy_at), ("CSM", &None));
    assert!(matches!(&nested_payloads[0], Payload::Spacecraft { name, .. } if name == "LEM"));

    // A run is part of the save: it goes on from where it was.
    let saved = serde_json::to_string(&gs).unwrap();
    let mut gs: GameState = serde_json::from_str(&saved).unwrap();

    let days = run_out(&mut gs, 60);
    let run = &gs.mission_runs[0];
    assert_eq!(run.state, RunState::Done, "{:?}", run.state);
    assert_eq!(run.cursor, script.steps.len());
    // Where everything ended up: the launcher and the lander left in
    // their orbits, in the fleet; the ship home.
    assert_eq!(where_is(&gs, "Saturn"), Some("leo"));
    assert_eq!(where_is(&gs, "LEM"), Some("lunar_orbit"));
    assert_eq!(where_is(&gs, "CSM"), Some("earth_surface"));
    assert!(gs.spacecraft.iter().all(|s| s.payloads.is_empty()));
    assert!(gs.active_flights.is_empty());
    // The dry run's days, and at most one more for each flight the
    // script issues after the first (a step is issued the day after
    // the one before it lands).
    let dry = crate::mission::dry_run(&script, &gs.mission_vehicles(&script, &[]), loc("earth_surface"), &gs.balance).total_days();
    assert!((dry..=dry + 4).contains(&days), "{days} days against the dry run's {dry}");

    let log: Vec<String> = gs.event_log.iter().map(|(_, e)| e.to_string()).collect();
    for line in [
        "Mission started: Lunar landing", "Undocked: CSM from Saturn at Low Earth Orbit",
        "Docked: LEM onto CSM at Lunar Orbit", "Mission complete: Lunar landing",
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
    assert_eq!(gs.start_mission(&script, &[]).unwrap_err(), "no LEM in inventory for LEM");
    assert_eq!((shelf(&gs, SATURN), shelf(&gs, CSM)), (1, 1), "nothing taken");
    gs.player_company.manufacturing.inventory.rockets.push(lander);

    // A lander that cannot get back up: refused at the ascent.
    gs.player_company.rocket_projects[2].design.stage_groups[0][0].propellant_mass_kg = 6_500.0;
    let err = gs.start_mission(&script, &[]).unwrap_err();
    assert!(err.starts_with("step 8: LEM cannot reach Lunar Orbit"), "{err}");
    assert_eq!((shelf(&gs, SATURN), shelf(&gs, CSM), shelf(&gs, LEM)), (1, 1, 1));
    assert!(gs.mission_runs.is_empty() && gs.active_flights.is_empty());

    let mut ring = script.clone();
    ring.roles[0].start = RoleStart::CarriedBy(RoleId(2));
    assert!(gs.start_mission(&ring, &[]).unwrap_err().contains("carried in a ring"));
}

/// A role lost in the middle: the run stops there, the game pauses,
/// and what survives is in the fleet for the player.
#[test]
fn a_lost_role_stops_the_mission_and_hands_the_rest_back() {
    let (mut gs, script) = apollo();
    gs.start_mission(&script, &[]).unwrap();
    // Run until the lander is down and the ship is waiting for it.
    for _ in 0..30 {
        if gs.mission_runs[0].cursor == 6 {
            break;
        }
        gs.advance_day();
    }
    assert_eq!(gs.mission_runs[0].cursor, 6, "waiting on the surface");
    assert_eq!(where_is(&gs, "LEM"), Some("lunar_surface"));
    // The ship is lost in orbit.
    let ship = gs.spacecraft.iter().position(|s| s.name == "CSM").unwrap();
    gs.spacecraft.remove(ship);
    gs.speed = GameSpeed::Normal;
    gs.advance_day();
    let run = &gs.mission_runs[0];
    assert_eq!(run.state, RunState::Stopped { step: 6, reason: "CSM was lost".into() });
    assert_eq!(gs.speed, GameSpeed::Paused);
    assert_eq!(where_is(&gs, "LEM"), Some("lunar_surface"), "the lander is the player's to fly");
    let log: Vec<String> = gs.event_log.iter().map(|(_, e)| e.to_string()).collect();
    assert!(log.iter().any(|l| l == "Mission stopped: Lunar landing at step 7 — CSM was lost"), "{log:#?}");
    // A stopped run does nothing more.
    gs.advance_day();
    assert_eq!(gs.mission_runs[0].cursor, 6);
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
    };
    gs.start_mission(&script, &[]).unwrap();
    assert_eq!(shelf(&gs, RocketProjectId(5)), 0, "the second launch's unit is held from the start");
    assert!(matches!(gs.mission_runs[0].roles[2].bound, Bound::Held(_)));
    run_out(&mut gs, 60);
    assert_eq!(gs.mission_runs[0].state, RunState::Done);
    assert_eq!(where_is(&gs, "LEM"), Some("lunar_surface"));
    assert_eq!(where_is(&gs, "CSM"), Some("lunar_orbit"));
    assert_eq!((where_is(&gs, "Lifter A"), where_is(&gs, "Lifter B")), (Some("leo"), Some("leo")));

    // Again, with the tug that is already out there. It went to lunar
    // orbit; bring it back to LEO by hand first.
    let tug_at = gs.spacecraft.iter().position(|s| s.name == "CSM").unwrap();
    gs.fly_spacecraft(tug_at, "leo");
    while !gs.active_flights.is_empty() {
        gs.advance_day();
    }
    let parked = gs.spacecraft.iter().find(|s| s.name == "CSM").expect("the tug made it back");
    assert_eq!(parked.location, loc("leo"));
    let parked_id = parked.id;
    let (tug, lifter, ship) = (RoleId(0), RoleId(1), RoleId(2));
    let script = MissionScript {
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
    };
    shelve_more(&mut gs, RocketProjectId(5), "Lifter C");
    shelve_more(&mut gs, LEM, "LEM 2");
    assert_eq!(gs.start_mission(&script, &[]).unwrap_err(), "no spacecraft chosen for Tug");
    assert_eq!(shelf(&gs, LEM), 1, "nothing taken");
    gs.mission_runs.clear();
    gs.start_mission(&script, &[(tug, parked_id)]).unwrap();
    // The tug is spoken for while that run is going.
    shelve_more(&mut gs, RocketProjectId(5), "Lifter D");
    shelve_more(&mut gs, LEM, "LEM 3");
    assert_eq!(gs.start_mission(&script, &[(tug, parked_id)]).unwrap_err(), "CSM is already on a mission");
    assert_eq!(gs.mission_runs.len(), 1);
    run_out(&mut gs, 60);
    assert_eq!(gs.mission_runs[0].state, RunState::Done, "{:?}", gs.mission_runs[0].state);
    let tug_sc = gs.spacecraft.iter().find(|s| s.name == "CSM").unwrap();
    assert_eq!((tug_sc.id, tug_sc.location), (parked_id, loc("leo")), "the same spacecraft, where it was");
    assert!(matches!(&tug_sc.payloads[..], [Payload::Spacecraft { name, .. }] if name == "LEM 2"), "still carrying the ship");
    assert_eq!(gs.spacecraft.iter().filter(|s| s.name == "CSM").count(), 1);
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
    gs.start_mission(&script, &[]).unwrap();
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
