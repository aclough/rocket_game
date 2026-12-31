//! Rocket designs flown end to end: flaw scoping, delta-v left in orbit,
//! and the chemical-then-ion asteroid mission.

use super::*;
use crate::rocket_project::RocketDesignStatus;

#[test]
fn test_flaw_scoping_by_stage_usage() {
    use rand::SeedableRng;
    use crate::engine::EngineId;
    use crate::rocket_project::{RocketProject, RocketProjectId};

    let (design, engine_projects) = make_three_stage_design();

    // Verify stages 1+2 can reach LEO with 0 payload
    let dv_12 = {
        let two_stage = RocketDesign {
            id: design.id,
            name: design.name.clone(),
            stage_groups: vec![
                design.stage_groups[0].clone(),
                design.stage_groups[1].clone(),
            ],
        };
        two_stage.vacuum_delta_v(0.0)
    };
    let total_dv = design.vacuum_delta_v(0.0);
    assert!(dv_12 > 9400.0,
        "Stages 1+2 should provide enough dv for LEO, got {:.0}", dv_12);
    assert!(total_dv > dv_12 + 2000.0,
        "Stage 3 should add significant dv, got total {:.0} vs 1+2={:.0}", total_dv, dv_12);

    // --- Part 1: Launch to LEO, only stages 1+2 flaws should fire ---
    let rp = RocketProject::new(RocketProjectId(1), design.clone(), &crate::balance_config::BalanceConfig::default());
    let mut rng = rand::rngs::StdRng::seed_from_u64(42);

    let sim = crate::launch::simulate_launch(&design, "leo", 0.0, &crate::launch::engine_snapshots_for(&design, &engine_projects, &[]), &rp.flaws, &mut rng,
        &crate::balance_config::BalanceConfig::default(),
    );

    assert!(matches!(sim.outcome, crate::launch::LaunchOutcome::Success),
        "Launch to LEO should succeed, got {:?}", sim.outcome);
    // The ascent to LEO fires stages 1 and 2 (both on the Lifter), so
    // the Lifter flaw rolls on the pad for each, in flight order —
    // stage 1's burn before stage 2's. Stage 3 (the Upper, group 2)
    // first fires in orbit and rolls then.
    assert_eq!(sim.flaws_activated.len(), 2,
        "Stage 1 and 2 flaws should fire at launch, got {:?}", sim.flaws_activated);
    assert_eq!(sim.flaws_activated[0].flaw_description, "Lifter turbopump vibration");
    assert_eq!(sim.flaws_activated[0].event, Some(crate::launch::FlightEvent::Burn { group: 0 }));
    assert_eq!(sim.flaws_activated[1].flaw_description, "Lifter turbopump vibration");
    assert_eq!(sim.flaws_activated[1].event, Some(crate::launch::FlightEvent::Burn { group: 1 }));
    assert_eq!(sim.flaw_rolled_groups, [0, 1].into_iter().collect());

    // --- Part 2: Create a spacecraft at LEO and fly to GTO ---
    let mut gs = GameState::new("Test".into(), 42);
    gs.player_company.engine_projects = engine_projects;
    // Reset flaw discovery for the fly phase
    for ep in &mut gs.player_company.engine_projects {
        for flaw in &mut ep.flaws {
            flaw.discovered = false;
        }
    }

    // Instantiate the rocket from the degraded design (as launch_rocket would)
    let rocket = sim.degraded_design.instantiate(
        crate::rocket::RocketId(1), 0.0,
    );

    // Simulate that stages 1+2 are jettisoned (as they would be after LEO insertion)
    let mut rocket = rocket;
    for si in 0..rocket.stage_states[0].len() {
        rocket.jettison_stage(0, si);
    }
    for si in 0..rocket.stage_states[1].len() {
        rocket.jettison_stage(1, si);
    }

    // Verify we're on stage 3 (group index 2)
    let current_group = (0..sim.degraded_design.stage_groups.len())
        .find(|&gi| rocket.stage_states.get(gi)
            .map(|ss| ss.iter().any(|s| s.attached))
            .unwrap_or(false));
    assert_eq!(current_group, Some(2), "Should be on stage 3 (group index 2)");

    // Add as spacecraft, carrying the engine flaws it was built with.
    let stage_engine_flaws = crate::launch::engine_snapshots_for(
        &sim.degraded_design, &gs.player_company.engine_projects, &[],
    );
    let sc = Spacecraft {
        id: SpacecraftId(1),
        name: "TestCraft".into(),
        rocket,
        design: sim.degraded_design,
        location: crate::location::LocationId::of("leo"),
        rocket_project_id: RocketProjectId(1),
        payloads: Vec::new(),
        rocket_flaws: Vec::new(),
        stage_engine_flaws,
    };
    gs.spacecraft.push(sc);

    // GEO (LEO→GTO→GEO, 3940 m/s) is more than stage 3 has left: a
    // spacecraft is planned on what it has, so that flight is refused
    // and the craft stays put.
    gs.fly_spacecraft(0, "geo");
    assert!(gs.active_flights.is_empty() && gs.spacecraft.len() == 1, "not sent where it cannot get to");
    // GTO is within stage 3: its burn rolls the stage's engine flaws.
    gs.fly_spacecraft(0, "gto");
    assert_eq!(gs.active_flights.len(), 1, "Should have one active flight");
    assert!(gs.spacecraft.is_empty(), "Spacecraft should be consumed");

    // Advance days until the flight completes (arrives or strands)
    for _ in 0..30 {
        gs.advance_day();
        if gs.active_flights.is_empty() {
            break;
        }
    }

    // Flight should have completed
    assert!(gs.active_flights.is_empty(),
        "Flight should have completed, still have {} active", gs.active_flights.len());

    // Check that the Upper engine flaw was discovered mid-flight
    let ep2 = gs.player_company.engine_projects.iter()
        .find(|ep| ep.design.id == EngineId(102))
        .expect("Should find engine project 102");
    assert!(ep2.flaws[0].discovered,
        "Upper engine flaw should be discovered after stage 3 jettison");
    // The flight that ended opened a review on the engine that fired in
    // it, covering the phases its stage reached.
    let review = ep2.flight_review.as_ref().expect("the Upper gets a flight review");
    assert_eq!(review.cycles_left, gs.balance.flaws.flight_review_cycles);
    assert!(review.exercised.contains(&(crate::flaw::FlawPhase::Burn, 2)), "{:?}", review.exercised);
    assert!(gs.event_log.iter().any(|(_, e)| matches!(e, GameEvent::FlightReviewOpened { .. })));

    // Check the event log for the mid-flight flaw activation
    let flaw_events: Vec<_> = gs.event_log.iter()
        .filter(|(_, e)| matches!(e, GameEvent::MidFlightFlawActivated { .. }))
        .collect();
    assert_eq!(flaw_events.len(), 1,
        "Should have exactly one mid-flight flaw event, got {}", flaw_events.len());
    // The log names the engine the flaw belongs to, not just the rocket:
    // upper-stage engine flaws roll here and used to read as the rocket's.
    let GameEvent::MidFlightFlawActivated { source, .. } = &flaw_events[0].1 else { unreachable!() };
    assert!(source.starts_with("Engine "), "mid-flight flaw source should name the engine, got {source:?}");
    let text = flaw_events[0].1.to_string();
    assert!(text.contains(source.as_str()), "event text should carry the source: {text}");
}

#[test]
fn test_spacecraft_has_remaining_dv_after_leo_launch() {
    use crate::rocket_project::{RocketProject, RocketProjectId};

    let (design, engine_projects) = make_three_stage_design();

    let mut gs = GameState::new("Test".into(), 42);
    gs.player_company.engine_projects = engine_projects;

    // Simulate launch to get degraded design
    let rp = RocketProject::new(RocketProjectId(1), design.clone(), &crate::balance_config::BalanceConfig::default());
    use rand::SeedableRng;
    let mut rng = rand::rngs::StdRng::seed_from_u64(99);
    let sim = crate::launch::simulate_launch(&design, "leo", 0.0, &crate::launch::engine_snapshots_for(&design, &gs.player_company.engine_projects, &[]), &rp.flaws, &mut rng,
        &crate::balance_config::BalanceConfig::default(),
    );

    // Build route and instantiate rocket
    let rocket_mass = sim.degraded_design.total_mass_kg();
    let thrust = sim.degraded_design.group_thrust_n(0);
    let path = crate::location::DELTA_V_MAP
        .shortest_path("earth_surface", "leo", rocket_mass);
    let route = match path {
        Some((p, _)) => crate::flight::build_route(&p, rocket_mass, thrust, false),
        None => vec![],
    };
    let rocket = sim.degraded_design.instantiate(
        crate::rocket::RocketId(1), 0.0,
    );
    let leg_days = route.first().map(|l| l.total_days()).unwrap_or(0);

    let flight = crate::flight::Flight {
        id: crate::flight::FlightId(1),
        company: crate::flight::CompanyRef::Player,
        rocket_name: "TestRocket".into(),
        rocket_project_id: RocketProjectId(1),
        design: sim.degraded_design,
        rocket,
        payloads: vec![],
        current_location: crate::location::LocationId::of("earth_surface"),
        route,
        current_leg: 0,
        leg_days_remaining: leg_days,
        status: crate::flight::FlightStatus::InTransit,
        flaws_activated: sim.flaws_activated,
        launch_date: gs.date,
        persist: true,
        launch_partial: None,
        flaw_rolled_groups: sim.flaw_rolled_groups,
        rocket_flaws: Vec::new(),
        events_reached: Vec::new(),
        stage_engine_flaws: Vec::new(),
        reactor_flaws_rolled: false, landings: Vec::new(), payload_lost: None,
    };

    gs.active_flights.push(flight);

    // Advance days until flight arrives
    for _ in 0..10 {
        gs.advance_day();
        if gs.active_flights.is_empty() { break; }
    }

    assert!(gs.active_flights.is_empty(), "Flight should have arrived");
    assert_eq!(gs.spacecraft.len(), 1, "Should have a spacecraft");

    let sc = &gs.spacecraft[0];
    let remaining = sc.remaining_delta_v();
    assert!(remaining > 1000.0,
        "Spacecraft should have significant remaining dv, got {:.0}", remaining);
}

/// Test a three-stage hybrid rocket: chemical stages 1-2 for LEO, ion stage for
/// transit to NEA, then hypergolic thruster for asteroid surface landing.
/// Verifies that low-thrust pathfinding routes through low-thrust edges for the
/// ion stage, and the planner switches to chemical pathfinding after staging.
#[test]
fn test_hybrid_ion_chemical_to_asteroid_surface() {
    use crate::engine::{EngineDesign, Propulsion, EngineId, EngineCycle, PropellantFraction};
    use crate::propellant::Propellant;
    use crate::stage::{Stage, StageId};
    use crate::rocket::{RocketDesign, RocketId};
    use crate::location::DELTA_V_MAP;

    // Stage 1: big kerolox booster for LEO
    let booster_engine = EngineDesign {
        id: EngineId(201),
        name: "Booster".into(),
        cycle: EngineCycle::GasGenerator,
        thrust_n: 2_000_000.0,
        isp_s: 300.0,
        mass_kg: 1500.0,
        propellant_mix: vec![
            PropellantFraction { propellant: Propellant::LOX, mass_fraction: 0.73 },
            PropellantFraction { propellant: Propellant::RP1, mass_fraction: 0.27 },
        ],
        propulsion: Propulsion::nozzle(9_000_000.0, 12.99, 1.2, false),
    };
    let stage1 = Stage {
        id: StageId(1), name: "S1".into(),
        engine: booster_engine.clone(), engine_count: 3,
        propellant_mass_kg: 200_000.0, structural_mass_kg: 5000.0,
        fairing: None,
        material: crate::structure::StructuralMaterial::Aluminium,
        power_sources: Vec::new(),
        landing: None, heat_shield: None, legs: None, recovery: None,
        docking_port: None, refinements: Default::default(), landings: 0, avionics_w: 0.0,
    };
    let stage2 = Stage {
        id: StageId(2), name: "S2".into(),
        engine: booster_engine.clone(), engine_count: 1,
        propellant_mass_kg: 30_000.0, structural_mass_kg: 1000.0,
        fairing: None,
        material: crate::structure::StructuralMaterial::Aluminium,
        power_sources: Vec::new(),
        landing: None, heat_shield: None, legs: None, recovery: None,
        docking_port: None, refinements: Default::default(), landings: 0, avionics_w: 0.0,
    };

    // Stage 3: ion engine for transit (very high Isp, very low thrust)
    let ion_engine = EngineDesign {
        id: EngineId(202),
        name: "Ion Drive".into(),
        cycle: EngineCycle::ElectricPropulsion,
        thrust_n: 1.0,
        isp_s: 3000.0,
        mass_kg: 50.0,
        propellant_mix: vec![
            PropellantFraction { propellant: Propellant::Xenon, mass_fraction: 1.0 },
        ],
        propulsion: Propulsion::Electric { power_draw_w: 0.0 },
    };
    let ion_stage = Stage {
        id: StageId(3), name: "Ion".into(),
        engine: ion_engine.clone(), engine_count: 1,
        propellant_mass_kg: 500.0, structural_mass_kg: 50.0,
        fairing: None,
        material: crate::structure::StructuralMaterial::Aluminium,
        power_sources: Vec::new(),
        landing: None, heat_shield: None, legs: None, recovery: None,
        docking_port: None, refinements: Default::default(), landings: 0, avionics_w: 0.0,
    };

    // Stage 4: small hypergolic thruster for asteroid landing
    let hyp_engine = EngineDesign {
        id: EngineId(203),
        name: "Lander".into(),
        cycle: EngineCycle::PressureFed,
        thrust_n: 5_000.0,
        isp_s: 280.0,
        mass_kg: 20.0,
        propellant_mix: vec![
            PropellantFraction { propellant: Propellant::NTO, mass_fraction: 0.57 },
            PropellantFraction { propellant: Propellant::UDMH, mass_fraction: 0.43 },
        ],
        propulsion: Propulsion::nozzle(9_000_000.0, 87.45, 1.2, false),
    };
    let lander_stage = Stage {
        id: StageId(4), name: "Lander".into(),
        engine: hyp_engine.clone(), engine_count: 1,
        propellant_mass_kg: 100.0, structural_mass_kg: 20.0,
        fairing: None,
        material: crate::structure::StructuralMaterial::Aluminium,
        power_sources: Vec::new(),
        landing: None, heat_shield: None, legs: None, recovery: None,
        docking_port: None, refinements: Default::default(), landings: 0, avionics_w: 0.0,
    };

    let design = RocketDesign {
        id: RocketDesignId(10),
        name: "Asteroid Explorer".into(),
        stage_groups: vec![
            vec![stage1],   // group 0: booster
            vec![stage2],   // group 1: upper chemical
            vec![ion_stage],    // group 2: ion transit
            vec![lander_stage], // group 3: hypergolic lander
        ],
    };

    // Instantiate at LEO (as if we've already launched)
    let mut rocket = design.instantiate(RocketId(1), 0.0);

    // Jettison groups 0 and 1 (already used for launch)
    for si in 0..rocket.stage_states[0].len() {
        rocket.jettison_stage(0, si);
    }
    for si in 0..rocket.stage_states[1].len() {
        rocket.jettison_stage(1, si);
    }

    // Now the active stage is group 2 (ion)
    assert!(rocket.is_current_stage_low_thrust(&design),
        "Ion stage should be classified as low-thrust");

    // Ion stage should be able to reach Eros orbit (low-thrust path).
    let remaining_dv = rocket.remaining_delta_v(&design);
    assert!(remaining_dv > 7000.0,
        "Ion stage should have enough dv for Eros transit, got {}", remaining_dv);

    let eros_path = DELTA_V_MAP.shortest_path_constrained(
        "leo", "eros_orbit", 1000.0, true,
    );
    assert!(eros_path.is_some(), "Low-thrust path LEO→Eros orbit should exist");

    // Ion stage should NOT be able to reach Eros surface (Eros gravity
    // is just above the ion-drive landing threshold).
    let surface_path = DELTA_V_MAP.shortest_path_constrained(
        "leo", "eros_surface", 1000.0, true,
    );
    assert!(surface_path.is_none(),
        "Low-thrust should not reach Eros surface");

    // Simulate burning the ion stage along the Eros transit.
    let (_, eros_dv) = eros_path.unwrap();
    let burn_result = rocket.burn_sequential(&design, eros_dv, "leo");
    assert!(burn_result.dv_achieved > 6000.0,
        "Should burn significant dv for Eros transit, got {}", burn_result.dv_achieved);

    // The chemical lander handles eros_orbit → eros_surface (high-thrust only).
    let chemical_path = DELTA_V_MAP.shortest_path_constrained(
        "eros_orbit", "eros_surface", 200.0, false,
    );
    assert!(chemical_path.is_some(), "Chemical path Eros orbit → surface should exist");
    let (path, _dv) = chemical_path.unwrap();
    assert_eq!(path, vec!["eros_orbit", "eros_surface"]);

    // After ion stage, lander should not be low-thrust.
    assert!(!design.stage_groups[3][0].engine.is_low_thrust(),
        "Lander engine should be high-thrust (chemical)");
}

/// 22_FLAWS.md §3.8: a modification rolls once per change — a stage
/// added, removed, re-engined or recounted is a change, a resize half
/// of one — rather than a flat chance per modification.
/// A modification's rework keeps the flaws the design had — found or
/// not — and adds only what the modification itself rolled; it used to
/// draw the whole list afresh and forget everything found so far.
#[test]
fn a_modification_keeps_the_flaws_it_had() {
    let mut gs = GameState::new("Test".into(), 3);
    let (design, engine_projects) = super::make_three_stage_design();
    gs.player_company.engine_projects = engine_projects;
    let mut rp = RocketProject::new(RocketProjectId(1), design, &gs.balance);
    rp.status = RocketDesignStatus::Testing { work_completed: 0.0 };
    rp.flaws_drawn = true;
    rp.teams_assigned = 3;
    // The found flaw must stay found: no revision fixing it meanwhile.
    rp.auto_revise = false;
    let mut rng: rand::rngs::StdRng = rand::SeedableRng::seed_from_u64(1);
    let mut ids = crate::id::IdAllocator::<crate::flaw::FlawId>::starting_at(100);
    rp.flaws = crate::flaw::generate_flaws(
        crate::flaw::FlawDomain::Rocket, 6, 0, 3, &crate::flaw::rocket_features(&rp.design), &mut rng, &mut ids, &gs.balance.flaws,
    );
    assert!(rp.flaws.len() >= 3, "fixture premise: a few flaws, {}", rp.flaws.len());
    rp.flaws[0].discovered = true;
    let before: Vec<crate::flaw::FlawId> = rp.flaws.iter().map(|f| f.id).collect();
    gs.player_company.rocket_projects.push(rp);
    gs.player_company.next_flaw_id = crate::id::IdAllocator::starting_at(200);

    let mut groups = gs.player_company.rocket_projects[0].design.stage_groups.clone();
    groups[0][0].propellant_mass_kg *= 1.05;
    gs.apply_rocket_modification(RocketProjectId(1), groups).expect("modified");
    for _ in 0..400 {
        gs.advance_day();
        if matches!(gs.player_company.rocket_projects[0].status, RocketDesignStatus::Testing { .. }) {
            break;
        }
    }
    let rp = &gs.player_company.rocket_projects[0];
    assert!(matches!(rp.status, RocketDesignStatus::Testing { .. }), "the rework finished: {:?}", rp.status);
    let after: Vec<crate::flaw::FlawId> = rp.flaws.iter().map(|f| f.id).collect();
    assert!(before.iter().all(|id| after.contains(id)), "kept every flaw it had: {before:?} vs {after:?}");
    assert!(after.len() <= before.len() + 1, "a half-weight resize rolls at most one new flaw: {after:?}");
    assert!(rp.flaws[0].discovered, "and remembers what it found");
}

/// EDL hardware is its own opportunity for flaws: each piece on the
/// landing stage is its own EDL complexity — drawn as flaws on the way
/// down, on top of the ascent's — and fitting one by modification is a
/// full change, as a new engine is, worded from the way down
/// (25_2_EDL_CORE.md §2.2, §5.1).
#[test]
fn edl_hardware_is_its_own_opportunity_for_flaws() {
    use crate::flaw::Words;
    use crate::project::Designable;
    use crate::stage::{EntryRating, HeatShield, LandingBurn, Legs, Recovery, RecoveryKind};
    let gs = GameState::new("Test".into(), 3);
    let (design, _) = super::make_three_stage_design();
    assert_eq!(design.flaw_complexity(&crate::project::NoSpec {}, 5, &gs.balance), 5);
    assert_eq!(design.edl_flaw_complexity(&gs.balance), 0);
    let mut lander = design.clone();
    let top = &mut lander.stage_groups[2][0];
    top.landing = Some(LandingBurn { engines: 1, on: crate::location::LocationId::of("lunar_surface"), flyback: None });
    top.legs = Some(Legs { mass_kg: 20.0 });
    assert_eq!(lander.flaw_complexity(&crate::project::NoSpec {}, 5, &gs.balance), 5, "the ascent's complexity is untouched");
    let w = gs.balance.edl.edl_complexity;
    assert_eq!(lander.edl_flaw_complexity(&gs.balance), w.landing_burn + w.legs, "a burn and legs");
    let top = &mut lander.stage_groups[2][0];
    top.heat_shield = Some(HeatShield { rating: EntryRating::LeoReturn, areal_density_kg_m2: 0.0, mass_kg: 0.0, rated_heat_j_m2: 0.0 });
    top.recovery = Some(Recovery { kind: RecoveryKind::Parachutes, rated_mass_kg: 0.0, mass_kg: 0.0, drag_area_m2: 0.0 });
    assert_eq!(lander.edl_flaw_complexity(&gs.balance), w.landing_burn + w.legs + w.heat_shield + w.canopy, "and a shield and a canopy");
    let changes = super::super::modification_changes(&design.stage_groups, &lander.stage_groups);
    assert_eq!(changes, vec![(2, 1.0, Words::Edl); 4], "four full changes on the way down, on the top group, not a resize: {changes:?}");

    // The EDL complexity draws flaws on the way down, on top of the
    // ascent's, which are what they were.
    let features = crate::flaw::rocket_features(&lander);
    let draw = |edl: u32| {
        let mut rng: rand::rngs::StdRng = rand::SeedableRng::seed_from_u64(9);
        let mut ids = crate::id::IdAllocator::<crate::flaw::FlawId>::starting_at(1);
        crate::flaw::generate_flaws(crate::flaw::FlawDomain::Rocket, 6, edl, 3, &features, &mut rng, &mut ids, &gs.balance.flaws)
    };
    let plain = draw(0);
    let with_edl = draw(4);
    let words = |fs: &[crate::flaw::Flaw]| fs.iter().map(|f| (f.description.clone(), f.phase)).collect::<Vec<_>>();
    assert_eq!(words(&with_edl[..plain.len()]), words(&plain), "the ascent's flaws first, unchanged");
    assert!(with_edl.len() > plain.len(), "and then the way down's");
    for f in &with_edl[plain.len()..] {
        assert!(f.phase.is_edl(), "{:?}: {}", f.phase, f.description);
        assert_eq!(f.trigger, crate::flaw::FlawTrigger::PerFlight);
        assert_eq!(f.stage_group, Some(2));
    }
}

#[test]
fn modification_flaw_rolls_scale_with_the_changes_made() {
    use crate::flaw::Words;
    let (design, engine_projects) = make_three_stage_design();
    let old = design.stage_groups.clone();
    // Unchanged: nothing to roll.
    assert!(super::super::modification_changes(&old, &old).is_empty());
    // A resized tank is half a change.
    let mut resized = old.clone();
    resized[0][0].propellant_mass_kg *= 1.1;
    assert_eq!(super::super::modification_changes(&old, &resized), vec![(0, 0.5, Words::Any)]);
    // A new engine on an old stage (Falcon 1 flight 3) is one change,
    // and another engine on the stage is another.
    let mut re_engined = old.clone();
    re_engined[1][0].engine = engine_projects[1].design.clone();
    re_engined[0][0].engine_count += 1;
    assert_eq!(super::super::modification_changes(&old, &re_engined), vec![(0, 1.0, Words::Any), (1, 1.0, Words::Any)]);
    // Dropping the third stage is a change too.
    let mut dropped = old.clone();
    dropped.pop();
    assert_eq!(super::super::modification_changes(&old, &dropped), vec![(2, 1.0, Words::Any)]);
}


/// A port fitted to a finished design is new hardware: it draws its own
/// flaws in full, once, and takes them away with it. One that was there
/// already keeps what it has, in a modification and in a variant.
#[test]
fn a_port_fitted_later_draws_its_own_flaws() {
    use crate::flaw::{Flaw, FlawPhase};
    let mut gs = GameState::with_money("T".into(), 1.0e9, 3);
    gs.balance.docking.port_flaw_complexity = 20;
    gs.balance.flaws.modification_flaw_prob_per_change = 0.0;
    let (design, _) = make_three_stage_design();
    let id = RocketProjectId(77);
    let mut rp = RocketProject::new(id, design.clone(), &gs.balance);
    rp.flaws_drawn = true;
    rp.status = crate::rocket_project::RocketDesignStatus::Testing { work_completed: 0.0 };
    gs.player_company.rocket_projects.push(rp);
    let port_flaws = |rp: &RocketProject| -> Vec<crate::flaw::FlawId> {
        rp.flaws.iter().filter(|f: &&Flaw| f.phase == FlawPhase::Rendezvous).map(|f| f.id).collect()
    };

    let mut ported = design.stage_groups.clone();
    ported[2][0].docking_port = Some(crate::stage::DockingPort { mass_kg: 50.0 });
    gs.apply_rocket_modification(id, ported.clone()).unwrap();
    let first = port_flaws(&gs.player_company.rocket_projects[0]);
    assert!(first.len() > 10, "{}", first.len());

    let mut resized = ported.clone();
    resized[0][0].propellant_mass_kg *= 1.1;
    gs.apply_rocket_modification(id, resized.clone()).unwrap();
    assert_eq!(port_flaws(&gs.player_company.rocket_projects[0]), first, "the same port");

    gs.start_rocket_variant(id, "Twin".into(), resized).unwrap();
    assert_eq!(port_flaws(gs.player_company.rocket_projects.last().unwrap()), first, "and on a variant");

    gs.apply_rocket_modification(id, design.stage_groups.clone()).unwrap();
    assert!(port_flaws(&gs.player_company.rocket_projects[0]).is_empty(), "gone with the port");
    gs.start_rocket_variant(id, "Docker".into(), ported).unwrap();
    assert!(port_flaws(gs.player_company.rocket_projects.last().unwrap()).len() > 10, "a variant that adds one draws them");
}

/// So is a flyback: fitted to a rocket that never came back, by
/// modification or as a variant, it draws a booster's flaws in full.
/// A 10 % chance of one let the first booster land on its first try.
#[test]
fn a_flyback_fitted_later_draws_its_own_flaws() {
    use crate::stage::{Flyback, FlybackMode, LandingBurn, Legs};
    let mut gs = GameState::with_money("T".into(), 1.0e9, 3);
    gs.balance.flaws.modification_flaw_prob_per_change = 0.0;
    let (design, _) = make_three_stage_design();
    let id = RocketProjectId(77);
    let mut rp = RocketProject::new(id, design.clone(), &gs.balance);
    rp.flaws_drawn = true;
    rp.status = crate::rocket_project::RocketDesignStatus::Testing { work_completed: 0.0 };
    gs.player_company.rocket_projects.push(rp);
    let back = |rp: &RocketProject| -> Vec<crate::flaw::FlawId> {
        rp.flaws.iter().filter(|f| f.is_booster_return(3)).map(|f| f.id).collect()
    };
    let full = gs.balance.edl.edl_complexity.boost_back as usize / 2;

    let mut returning = design.stage_groups.clone();
    returning[0][0].legs = Some(Legs { mass_kg: 300.0 });
    returning[0][0].landing = Some(LandingBurn {
        engines: 1, on: crate::location::LocationId::of("earth_surface"),
        flyback: Some(Flyback { mode: FlybackMode::Downrange, reserve_kg: 0.0, budget: None }),
    });
    gs.start_rocket_variant(id, "Reusable".into(), returning.clone()).unwrap();
    assert!(back(gs.player_company.rocket_projects.last().unwrap()).len() > full, "a variant that adds one draws them");
    assert!(back(&gs.player_company.rocket_projects[0]).is_empty(), "the parent is as it was");

    gs.apply_rocket_modification(id, returning.clone()).unwrap();
    let first = back(&gs.player_company.rocket_projects[0]);
    assert!(first.len() > full, "{}", first.len());

    let mut resized = returning.clone();
    resized[0][0].propellant_mass_kg *= 1.1;
    gs.apply_rocket_modification(id, resized.clone()).unwrap();
    assert_eq!(back(&gs.player_company.rocket_projects[0]), first, "the same way back");
    gs.start_rocket_variant(id, "Twin".into(), resized).unwrap();
    assert_eq!(back(gs.player_company.rocket_projects.last().unwrap()), first, "and on a variant");

    gs.apply_rocket_modification(id, design.stage_groups).unwrap();
    assert!(back(&gs.player_company.rocket_projects[0]).is_empty(), "gone with the flyback");
}

/// And so is hardware for the way down, piece by piece: legs fitted to
/// a stage that already lands draw the legs' flaws and leave the
/// burn's as they were, found or not.
#[test]
fn edl_hardware_fitted_later_draws_its_own_flaws() {
    use crate::flaw::Feature;
    use crate::stage::{EntryRating, HeatShield, LandingBurn, Legs, Recovery, RecoveryKind};
    let mut gs = GameState::with_money("T".into(), 1.0e9, 3);
    gs.balance.flaws.modification_flaw_prob_per_change = 0.0;
    let w = &mut gs.balance.edl.edl_complexity;
    (w.landing_burn, w.legs, w.heat_shield, w.canopy) = (20, 20, 20, 20);
    let (design, _) = make_three_stage_design();
    let id = RocketProjectId(77);
    let mut rp = RocketProject::new(id, design.clone(), &gs.balance);
    rp.flaws_drawn = true;
    rp.status = crate::rocket_project::RocketDesignStatus::Testing { work_completed: 0.0 };
    gs.player_company.rocket_projects.push(rp);
    let on = |rp: &RocketProject, item: Feature| -> Vec<crate::flaw::FlawId> {
        rp.flaws.iter().filter(|f| f.edl_item() == Some(item)).map(|f| f.id).collect()
    };
    let last = |gs: &GameState| gs.player_company.rocket_projects.last().unwrap().clone();
    let first = |gs: &GameState| gs.player_company.rocket_projects[0].clone();

    let mut lands = design.stage_groups.clone();
    lands[2][0].landing = Some(LandingBurn { engines: 1, on: crate::location::LocationId::of("lunar_surface"), flyback: None });
    gs.start_rocket_variant(id, "Lander".into(), lands.clone()).unwrap();
    assert!(on(&last(&gs), Feature::LandingBurn).len() > 10, "a variant that adds a burn draws its flaws");
    assert!(last(&gs).flaws.iter().all(|f| f.stage_group == Some(2)), "on the stage that lands, and nothing on the rest");
    gs.apply_rocket_modification(id, lands.clone()).unwrap();
    let burn = on(&first(&gs), Feature::LandingBurn);
    assert!(burn.len() > 10 && on(&first(&gs), Feature::Legs).is_empty(), "so does a modification, and only the burn's");

    let mut legs = lands.clone();
    legs[2][0].legs = Some(Legs { mass_kg: 20.0 });
    gs.player_company.rocket_projects[0].flaws.iter_mut().find(|f| f.id == burn[0]).unwrap().discovered = true;
    gs.start_rocket_variant(id, "Legged".into(), legs.clone()).unwrap();
    gs.apply_rocket_modification(id, legs.clone()).unwrap();
    for rp in [last(&gs), first(&gs)] {
        assert!(on(&rp, Feature::Legs).len() > 10, "{}: the legs' own", rp.design.name);
        assert_eq!(on(&rp, Feature::LandingBurn), burn, "{}: the burn is the same hardware", rp.design.name);
        assert!(rp.flaws.iter().any(|f| f.id == burn[0] && f.discovered), "{}: and what was found stays found", rp.design.name);
    }

    // A new top stage has its hardware's flaws once, from its own draw.
    let mut re_engined = legs.clone();
    re_engined[2][0].engine_count += 1;
    gs.start_rocket_variant(id, "Re-engined".into(), re_engined).unwrap();
    let rp = last(&gs);
    let both = on(&rp, Feature::LandingBurn).len() + on(&rp, Feature::Legs).len();
    assert!((30..60).contains(&both), "forty and the ascent's few: {both}");
    assert!(on(&rp, Feature::LandingBurn).iter().all(|f| !burn.contains(f)), "none of them the parent's");

    // Off with the burn and the legs, on with a capsule's.
    let mut capsule = design.stage_groups.clone();
    capsule[2][0].heat_shield = Some(HeatShield { rating: EntryRating::LeoReturn, areal_density_kg_m2: 0.0, mass_kg: 0.0, rated_heat_j_m2: 0.0 });
    capsule[2][0].recovery = Some(Recovery { kind: RecoveryKind::Parachutes, rated_mass_kg: 0.0, mass_kg: 0.0, drag_area_m2: 0.0 });
    gs.start_rocket_variant(id, "Capsule".into(), capsule.clone()).unwrap();
    gs.apply_rocket_modification(id, capsule).unwrap();
    for rp in [last(&gs), first(&gs)] {
        assert!(on(&rp, Feature::LandingBurn).is_empty() && on(&rp, Feature::Legs).is_empty(), "{}: gone with the hardware", rp.design.name);
        assert!(!on(&rp, Feature::HeatShield).is_empty() && !on(&rp, Feature::Parachute).is_empty(), "{}", rp.design.name);
    }
}
