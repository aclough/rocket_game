//! Building a launch's payload list from the picked contracts (the
//! action methods lifted from the UI in M1 Task 3a).

use super::*;

fn push_contract(gs: &mut GameState, id: u64, destination: &str) -> usize {
    gs.player_company.active_contracts.push(Contract {
        id: crate::contract::ContractId(id),
        name: format!("C{}", id),
        destination: destination.into(),
        payload_kg: 1_000.0,
        payment: 10_000_000.0,
        deadline: GameDate::new(2002, 1, 1),
        status: crate::contract::ContractStatus::Accepted,
        market_id: crate::contract::MarketId::default(),
        campaign_id: None,
        bid_deadline: None,
        budget_ceiling: 0.0,
        player_bid: None, itinerary: None, collect: None,
    });
    gs.player_company.active_contracts.len() - 1
}

#[test]
fn test_build_launch_payloads_empty_is_leo_test_mass() {
    let mut gs = GameState::new("Test".into(), 1);
    let (dest, payloads) = gs.build_launch_payloads(&[], &[]).unwrap();
    assert_eq!(dest.destination, "leo");
    assert_eq!(payloads.len(), 1);
    assert!(matches!(payloads[0], Payload::TestMass { .. }));
}

#[test]
fn test_build_launch_payloads_shared_destination() {
    let mut gs = GameState::new("Test".into(), 1);
    let a = push_contract(&mut gs, 1, "gto");
    let b = push_contract(&mut gs, 2, "gto");
    let (dest, payloads) = gs.build_launch_payloads(&[a, b], &[]).unwrap();
    assert_eq!(dest.destination, "gto");
    assert_eq!(payloads.len(), 2);
    assert!(payloads.iter().all(|p| matches!(p, Payload::ContractDelivery { .. })));
}

#[test]
fn test_build_launch_payloads_conflicting_destinations() {
    let mut gs = GameState::new("Test".into(), 1);
    let a = push_contract(&mut gs, 1, "leo");
    let b = push_contract(&mut gs, 2, "gto");
    let err = gs.build_launch_payloads(&[a, b], &[]).unwrap_err();
    assert!(matches!(err, ManifestError::ConflictingDestinations { .. }));
}

#[test]
fn test_build_launch_payloads_validates_before_consuming() {
    // One real spacecraft in inventory plus one bogus id: the call
    // must fail AND leave the real spacecraft in inventory (validate
    // everything before taking anything).
    let mut gs = GameState::new("Test".into(), 1);
    let (design, engine_projects) = make_three_stage_design();
    gs.player_company.engine_projects = engine_projects;
    let rp = RocketProject::new(
        RocketProjectId(1), design, &gs.balance,
    );
    let design_id = rp.design.id;
    gs.player_company.rocket_projects.push(rp);
    gs.player_company.manufacturing.inventory.rockets.push(
        crate::manufacturing::InventoryRocket {
            stage_costs: Vec::new(), stage_flights: Vec::new(),
            item_id: crate::manufacturing::InventoryItemId(10),
            rocket_project_id: RocketProjectId(1),
            design_id,
            rocket_name: "Real".into(),
            build_cost: 0.0,
            revision: 0,
            rocket_flaws: Vec::new(),
            grounded_until: None,
            stage_engine_flaws: Vec::new(),
        });

    let real = crate::manufacturing::InventoryItemId(10);
    let bogus = crate::manufacturing::InventoryItemId(999);
    let err = gs.build_launch_payloads(&[], &[real, bogus]).unwrap_err();
    assert_eq!(err, ManifestError::SpacecraftMissing);
    assert_eq!(gs.player_company.manufacturing.inventory.rockets.len(), 1,
        "failed manifest must not consume inventory");

    // With only the real pick it succeeds and consumes it.
    let (dest, payloads) = gs.build_launch_payloads(&[], &[real]).unwrap();
    assert_eq!(dest.destination, "leo");
    assert_eq!(payloads.len(), 1);
    assert!(matches!(payloads[0], Payload::Spacecraft { .. }));
    assert!(gs.player_company.manufacturing.inventory.rockets.is_empty());
}

/// A rocket flaw with a given consequence, certain to fire at its event.
pub(super) fn certain_flaw(id: u64, phase: crate::flaw::FlawPhase, group: usize, consequence: crate::flaw::FlawConsequence) -> crate::flaw::Flaw {
    crate::flaw::Flaw {
        id: crate::flaw::FlawId(id), description: format!("certain flaw {id}"), consequence,
        activation_chance: 1.0, discovery_roll: 0.0, discovered: false,
        trigger: crate::flaw::FlawTrigger::PerFlight, phase, stage_group: Some(group),
        exposure: crate::flaw::FlawExposure::Analysis, arms: Default::default(),
    }
}

/// The three-stage fixture on the shelf, carrying `flaws` as its snapshot
/// and on its project.
fn shelve_rocket(gs: &mut GameState, flaws: Vec<crate::flaw::Flaw>) -> crate::manufacturing::InventoryItemId {
    let (design, engine_projects) = make_three_stage_design();
    gs.player_company.engine_projects = engine_projects;
    // The fixture's engine flaws are certain 1% degradations; keep the
    // vehicle nominal so the test reads the rocket flaw alone.
    for ep in &mut gs.player_company.engine_projects {
        ep.flaws.clear();
    }
    let mut rp = RocketProject::new(RocketProjectId(1), design, &gs.balance);
    rp.flaws = flaws.clone();
    let design_id = rp.design.id;
    gs.player_company.rocket_projects.push(rp);
    let item_id = crate::manufacturing::InventoryItemId(10);
    gs.player_company.manufacturing.inventory.rockets.push(crate::manufacturing::InventoryRocket {
        stage_costs: Vec::new(), stage_flights: Vec::new(),
        item_id, rocket_project_id: RocketProjectId(1), design_id, rocket_name: "Shelf".into(),
        build_cost: 0.0, revision: 0, rocket_flaws: flaws, grounded_until: None, stage_engine_flaws: Vec::new(),
    });
    item_id
}

/// A pad abort scrubs the launch: the vehicle goes back on the shelf
/// grounded for the stand-down, the flaw is found, nothing flew, and the
/// launch waits out the stand-down.
#[test]
fn a_pad_abort_scrubs_and_grounds_the_vehicle() {
    use crate::flaw::{FlawConsequence, FlawPhase};
    let mut gs = GameState::new("Test".into(), 1);
    let item = shelve_rocket(&mut gs, vec![certain_flaw(1, FlawPhase::Ignition, 0, FlawConsequence::PadAbort { delay_days: 4 })]);
    let start = gs.date;

    let (events, record) = gs.launch_rocket(item, "leo", vec![Payload::TestMass { mass_kg: 10.0 }], false)
        .expect("the launch is attempted");
    let record = record.expect("a scrub makes a record");
    assert!(matches!(record.outcome, crate::launch::LaunchOutcome::Scrubbed { delay_days: 4, .. }), "{:?}", record.outcome);
    assert!(events.iter().any(|e| matches!(e, GameEvent::LaunchScrubbed { delay_days: 4, .. })));
    assert!(gs.active_flights.is_empty(), "nothing flew");
    assert_eq!(gs.player_company.manufacturing.inventory.rockets.len(), 1, "back on the shelf");
    assert_eq!(gs.rocket_grounded_until(item), Some(start.add_days(4)));
    assert!(gs.player_company.rocket_projects[0].flaws[0].discovered, "the pad found it");
    assert_eq!(gs.player_company.engine_projects[0].flights, 0, "a scrub is no flight heritage");

    assert!(gs.launch_rocket(item, "leo", vec![Payload::TestMass { mass_kg: 10.0 }], false).is_none(),
        "grounded vehicles do not launch");
    for _ in 0..4 {
        gs.advance_day();
    }
    assert_eq!(gs.rocket_grounded_until(item), None);
    // The flaw is known now but not revised; the snapshot still carries
    // it, so it scrubs again — which is the point of revising first.
    let (_, record) = gs.launch_rocket(item, "leo", vec![Payload::TestMass { mass_kg: 10.0 }], false).unwrap();
    assert!(matches!(record.unwrap().outcome, crate::launch::LaunchOutcome::Scrubbed { .. }));
}

/// A spacecraft packed on a launch that does not leave the pad goes
/// back on the shelf as it was: on a scrub, and on a launch refused
/// while the carrier stands down. One that leaves takes it along.
#[test]
fn a_packed_spacecraft_survives_a_launch_that_stays_on_the_pad() {
    use crate::flaw::{FlawConsequence, FlawPhase};
    let mut gs = GameState::new("Test".into(), 1);
    let item = shelve_rocket(&mut gs, vec![certain_flaw(1, FlawPhase::Ignition, 0, FlawConsequence::PadAbort { delay_days: 4 })]);
    let mut craft = gs.player_company.manufacturing.inventory.rockets[0].clone();
    craft.item_id = crate::manufacturing::InventoryItemId(11);
    craft.rocket_name = "Passenger".into();
    craft.build_cost = 7.0;
    let was = serde_json::to_value(&craft).unwrap();
    gs.player_company.manufacturing.inventory.rockets.push(craft);
    let on_shelf = |gs: &GameState| gs.player_company.manufacturing.inventory.rockets.iter()
        .filter(|r| r.rocket_name == "Passenger").map(|r| serde_json::to_value(r).unwrap()).collect::<Vec<_>>();
    let passenger = [crate::manufacturing::InventoryItemId(11)];

    let (_, record) = gs.launch_manifest(item, &[], &passenger, false).unwrap().expect("attempted");
    assert!(matches!(record.unwrap().outcome, crate::launch::LaunchOutcome::Scrubbed { .. }));
    assert_eq!(on_shelf(&gs), std::slice::from_ref(&was), "back after the scrub");

    assert!(gs.launch_manifest(item, &[], &passenger, false).unwrap().is_none(), "still standing down");
    assert_eq!(on_shelf(&gs), std::slice::from_ref(&was), "back after the refusal");

    for r in &mut gs.player_company.manufacturing.inventory.rockets {
        r.rocket_flaws.clear();
        r.grounded_until = None;
    }
    gs.launch_manifest(item, &[], &passenger, false).unwrap().expect("launched");
    assert!(on_shelf(&gs).is_empty(), "gone with the launch");
}

/// A vehicle gets its design's next number as it leaves the pad; a
/// scrub uses none up, for it or its passenger (29_SPACECRAFT_UI.md §2).
#[test]
fn vehicles_are_numbered_as_they_launch() {
    use crate::flaw::{FlawConsequence, FlawPhase};
    use crate::manufacturing::InventoryItemId;
    let mut gs = GameState::new("Test".into(), 1);
    let first = shelve_rocket(&mut gs, vec![certain_flaw(1, FlawPhase::Ignition, 0, FlawConsequence::PadAbort { delay_days: 4 })]);
    let unit = gs.player_company.manufacturing.inventory.rockets[0].clone();
    gs.player_company.manufacturing.inventory.rockets.push(crate::manufacturing::InventoryRocket {
        item_id: InventoryItemId(11), ..unit
    });
    let (_, record) = gs.launch_manifest(first, &[], &[InventoryItemId(11)], true).unwrap().expect("attempted");
    assert_eq!(record.unwrap().rocket_name, "Shelf", "it stayed on the pad");
    assert!(gs.player_company.manufacturing.inventory.rockets.iter().all(|r| r.rocket_name == "Shelf"));

    for r in &mut gs.player_company.manufacturing.inventory.rockets {
        r.rocket_flaws.clear();
        r.grounded_until = None;
    }
    let mut events = gs.launch_manifest(first, &[], &[], true).unwrap().expect("launched").0;
    events.extend(gs.launch_manifest(InventoryItemId(11), &[], &[], true).unwrap().expect("launched").0);
    let departed: Vec<&str> = events.iter().filter_map(|e| match e {
        GameEvent::FlightDeparted { rocket_name, .. } => Some(rocket_name.as_str()),
        _ => None,
    }).collect();
    assert_eq!(departed, ["Shelf 1", "Shelf 2"]);
}

/// A payload-loss flaw fires at deploy: the vehicle arrives, the contract
/// is forfeit and unpaid, and the record reads as a partial failure.
#[test]
fn a_payload_loss_at_deploy_forfeits_the_contract() {
    use crate::flaw::{FlawConsequence, FlawPhase};
    let mut gs = GameState::new("Test".into(), 1);
    let item = shelve_rocket(&mut gs, vec![certain_flaw(1, FlawPhase::PayloadDeploy, 2, FlawConsequence::PayloadLoss)]);
    gs.player_company.active_contracts.push(Contract {
        id: crate::contract::ContractId(7), name: "Smallsat".into(), destination: "leo".into(),
        payload_kg: 10.0, payment: 10_000_000.0, deadline: GameDate::new(2005, 1, 1),
        status: crate::contract::ContractStatus::Accepted, market_id: crate::contract::MarketId::default(),
        campaign_id: None, bid_deadline: None, budget_ceiling: 0.0, player_bid: None, itinerary: None, collect: None,
    });
    let money = gs.player_company.money;
    let (dest, payloads) = gs.build_launch_payloads(&[0], &[]).unwrap();
    let (_, record) = gs.launch_mission(item, &dest, payloads, false).expect("launched");
    assert!(record.is_none(), "the ascent itself is clean: {record:?}");

    let mut all_events = Vec::new();
    for _ in 0..60 {
        all_events.extend(gs.advance_day());
        if gs.active_flights.is_empty() {
            break;
        }
    }
    assert!(gs.active_flights.is_empty(), "the flight should have arrived");
    let scene = gs.scenes.last().expect("it is shown");
    assert!(matches!(&scene.kind, crate::scene::SceneKind::Deploy { parcels, .. } if parcels.len() == 1 && parcels[0].panels), "{:?}", scene.kind);
    assert!(scene.full && matches!(scene.ending, crate::scene::SceneEnding::Lost(_)) && scene.steps[0].faults.len() == 1);
    assert_eq!(gs.player_company.rocket_projects[0].clean_runs.deploys, 0);
    assert!(all_events.iter().any(|e| matches!(e, GameEvent::PayloadLost { .. })), "{all_events:?}");
    assert!(!all_events.iter().any(|e| matches!(e, GameEvent::PaymentReceived { .. })), "nothing is paid");
    assert!(gs.player_company.active_contracts.is_empty(), "the contract is forfeit");
    assert!(gs.player_company.money <= money, "no payment arrived");
    let last = gs.player_company.launch_history.last().expect("a record");
    assert!(matches!(&last.outcome, crate::launch::LaunchOutcome::PartialFailure { reason } if reason.contains("Payload lost")), "{:?}", last.outcome);
    assert!(gs.player_company.rocket_projects[0].flaws[0].discovered);
}

/// Coming down on a surface rolls the landing events on the top stage
/// before the payload deploys: a certain `Landing` stage loss crashes
/// the vehicle — a landing record, no launch record, no payment, the
/// flaw found — and a certain `Descent` degradation is a hard landing
/// that still delivers (25_2_EDL_CORE.md §2.1). An airless body never
/// rolls `Entry`. The landing burn is judged first (§2.3): no burn, or
/// one too strong to time, is a crash at the descent before any flaw
/// rolls.
#[test]
fn landing_flaws_roll_on_the_way_down() {
    use crate::flaw::{FlawConsequence, FlawPhase};
    use crate::launch::LandingOutcome;
    use crate::stage::LandingBurn;
    let contract = |id: u64| Contract {
        id: crate::contract::ContractId(id), name: "Lander".into(), destination: "lunar_surface".into(),
        payload_kg: 10.0, payment: 10_000_000.0, deadline: GameDate::new(2005, 1, 1),
        status: crate::contract::ContractStatus::Accepted, market_id: crate::contract::MarketId::default(),
        campaign_id: None, bid_deadline: None, budget_ceiling: 0.0, player_bid: None, itinerary: None, collect: None,
    };
    // `landing`: the top stage's landing burn, its engine's thrust and
    // cycle. The fixture's 100 kN gas-generator upper engine cannot be
    // timed at its 60 % floor on a 600 kg stage; a 5 kN pressure-fed
    // engine brakes the 1.5 t stage at 3 m/s² and throttles to 500 N,
    // under the stage's lunar weight: a hover. (A gas generator of any
    // size cannot do both on this mass ratio — which is what landers
    // are pressure-fed for.)
    let fly = |flaws: Vec<crate::flaw::Flaw>, landing: Option<(u32, f64, crate::engine::EngineCycle)>| -> (GameState, Vec<GameEvent>) {
        let mut gs = GameState::new("Test".into(), 1);
        let item = shelve_rocket(&mut gs, flaws);
        // The fixture has no power: a week to the Moon needs panels.
        for stage in gs.player_company.rocket_projects[0].design.stage_groups.iter_mut().flatten() {
            let panel = crate::power::solar_panel_for_stage_demand(stage);
            stage.power_sources.push(panel);
        }
        if let Some((engines, thrust_n, cycle)) = landing {
            let top = &mut gs.player_company.rocket_projects[0].design.stage_groups[2][0];
            top.engine.thrust_n = thrust_n;
            top.engine.cycle = cycle;
            top.landing = Some(LandingBurn { engines, on: crate::location::LocationId::of("lunar_surface"), flyback: None });
            top.legs = Some(crate::stage::Legs { mass_kg: 20.0 });
        }
        gs.player_company.active_contracts.push(contract(7));
        let (dest, payloads) = gs.build_launch_payloads(&[0], &[]).unwrap();
        assert_eq!(dest.destination, "lunar_surface");
        let (_, record) = gs.launch_mission(item, &dest, payloads, false).expect("launched");
        assert!(record.is_none(), "the ascent itself is clean: {record:?}");
        let mut all_events = Vec::new();
        for _ in 0..120 {
            all_events.extend(gs.advance_day());
            if gs.active_flights.is_empty() {
                break;
            }
        }
        assert!(gs.active_flights.is_empty(), "the flight should have ended");
        (gs, all_events)
    };

    // No landing burn: nothing to brake with, a crash before any flaw rolls.
    let (gs, events) = fly(vec![certain_flaw(1, FlawPhase::Landing, 2, FlawConsequence::StageLoss)], None);
    let last = gs.player_company.landing_history.last().expect("a landing record");
    assert!(matches!(&last.outcome, LandingOutcome::Crashed { reason } if reason == "no landing burn"), "{:?}", last.outcome);
    assert!(events.iter().any(|e| matches!(e, GameEvent::LandingFailed { .. })));
    assert!(!gs.player_company.rocket_projects[0].flaws[0].discovered, "the landing never happened");
    assert!(last.flaws_activated.is_empty());
    // Its scene is what is left of it, going no further than the descent.
    let scene = gs.scenes.last().expect("a scene");
    assert!(matches!(&scene.kind, crate::scene::SceneKind::Landing(way) if !way.burn && !way.air), "{:?}", scene.kind);
    assert_eq!(scene.steps.iter().map(|s| s.event).collect::<Vec<_>>(), [crate::launch::FlightEvent::Descent]);
    assert_eq!(scene.unreached, [crate::launch::FlightEvent::Landing]);
    assert!(scene.full && scene.stack.groups.iter().filter(|g| !g.is_empty()).count() == 1, "{:?}", scene.stack);
    assert!(matches!(&scene.record, Some(crate::scene::SceneRecord::Landing(_))));
    assert_eq!(gs.player_company.rocket_projects[0].clean_runs.landings, 0);

    // Too much thrust at minimum throttle: the burn cannot be timed.
    let (gs, _) = fly(Vec::new(), Some((1, 100_000.0, crate::engine::EngineCycle::GasGenerator)));
    let last = gs.player_company.landing_history.last().expect("a landing record");
    assert!(matches!(&last.outcome, LandingOutcome::Crashed { reason } if reason.starts_with("cannot land: too much thrust")), "{:?}", last.outcome);

    // A burn that hovers but nothing to stand on: over on its side.
    let (mut gs, _) = {
        let mut gs = GameState::new("Test".into(), 1);
        let item = shelve_rocket(&mut gs, Vec::new());
        for stage in gs.player_company.rocket_projects[0].design.stage_groups.iter_mut().flatten() {
            let panel = crate::power::solar_panel_for_stage_demand(stage);
            stage.power_sources.push(panel);
        }
        let top = &mut gs.player_company.rocket_projects[0].design.stage_groups[2][0];
        top.engine.thrust_n = 5_000.0;
        top.engine.cycle = crate::engine::EngineCycle::PressureFed;
        top.landing = Some(LandingBurn { engines: 1, on: crate::location::LocationId::of("lunar_surface"), flyback: None });
        gs.player_company.active_contracts.push(contract(7));
        let (dest, payloads) = gs.build_launch_payloads(&[0], &[]).unwrap();
        gs.launch_mission(item, &dest, payloads, false).expect("launched");
        (gs, ())
    };
    for _ in 0..120 {
        gs.advance_day();
        if gs.active_flights.is_empty() { break; }
    }
    let last = gs.player_company.landing_history.last().expect("a landing record");
    assert!(matches!(&last.outcome, LandingOutcome::Crashed { reason } if reason == "no landing legs"), "{:?}", last.outcome);

    // The crash from a flaw, on a stage that hovers.
    let (gs, events) = fly(vec![
        certain_flaw(1, FlawPhase::Entry, 2, FlawConsequence::StageLoss),
        certain_flaw(2, FlawPhase::Landing, 2, FlawConsequence::StageLoss),
    ], Some((1, 5_000.0, crate::engine::EngineCycle::PressureFed)));
    assert!(events.iter().any(|e| matches!(e, GameEvent::LandingFailed { .. })), "{events:?}");
    assert!(!events.iter().any(|e| matches!(e, GameEvent::PaymentReceived { .. } | GameEvent::SpacecraftLost { .. })));
    assert!(gs.player_company.launch_history.is_empty(), "the launch was fine; the landing was not");
    let last = gs.player_company.landing_history.last().expect("a landing record");
    assert!(matches!(&last.outcome, LandingOutcome::Crashed { reason } if reason == "certain flaw 2"), "{:?}", last.outcome);
    assert_eq!(last.destination, "lunar_surface");
    assert_eq!(last.flaws_activated.len(), 1, "only the landing's own activations: {:?}", last.flaws_activated);
    let flaws = &gs.player_company.rocket_projects[0].flaws;
    assert!(!flaws[0].discovered, "the Moon has no air: Entry never rolled");
    assert!(flaws[1].discovered);
    let review = gs.player_company.rocket_projects[0].flight_review.as_ref().expect("a review opened");
    assert!(review.exercised.contains(&(FlawPhase::Landing, 2)));
    assert!(review.exercised.contains(&(FlawPhase::Descent, 2)));
    assert!(!review.exercised.contains(&(FlawPhase::Entry, 2)));

    // The hard landing.
    let (gs, events) = fly(vec![certain_flaw(1, FlawPhase::Descent, 2, FlawConsequence::PerformanceDegradation(0.2))], Some((1, 5_000.0, crate::engine::EngineCycle::PressureFed)));
    assert!(events.iter().any(|e| matches!(e, GameEvent::Landed { outcome, .. } if outcome.starts_with("hard landing"))), "{events:?}");
    assert!(events.iter().any(|e| matches!(e, GameEvent::PaymentReceived { amount, .. } if *amount < 10_000_000.0)), "pays the partial fraction: {events:?}");
    let last = gs.player_company.landing_history.last().expect("a landing record");
    assert!(matches!(&last.outcome, LandingOutcome::HardLanding { .. }), "{:?}", last.outcome);
    assert_eq!(gs.player_company.launch_history.len(), 1, "the launch record is the arrival's as before");
}

/// Coming home through air needs a heat shield rated for the entry: a
/// capsule parked in LEO with an LEO-rated shield, a landing burn and
/// legs lands; without a shield it is lost at entry; rated for a Mars
/// orbit it burns through from LEO. The shielded descent is flown as an
/// aerobrake, for the targeting burn alone (25_2_EDL_CORE.md §2.2–2.3).
#[test]
fn an_earth_return_needs_a_shield_rated_for_it() {
    use crate::launch::LandingOutcome;
    use crate::stage::{EntryRating, HeatShield, LandingBurn, Legs};
    let run = |rating: Option<EntryRating>| -> (GameState, Vec<GameEvent>) {
        let mut gs = GameState::new("Test".into(), 1);
        let (design, engine_projects) = make_three_stage_design();
        gs.player_company.engine_projects = engine_projects;
        for ep in &mut gs.player_company.engine_projects {
            ep.flaws.clear();
        }
        // The capsule: the fixture's third stage alone, pressure-fed and
        // gentle enough to hover on Earth, on legs, behind a shield.
        let mut capsule = design.stage_groups[2][0].clone();
        capsule.engine.cycle = crate::engine::EngineCycle::PressureFed;
        capsule.engine.thrust_n = 60_000.0;
        // Behind a shield the way down is a 150 m/s targeting burn; a
        // bare capsule is charged the whole 7 800 m/s and needs the
        // tanks to match, to reach the entry it will not survive.
        capsule.propellant_mass_kg = if rating.is_some() { 400.0 } else { 20_000.0 };
        capsule.landing = Some(LandingBurn { engines: 1, on: crate::location::LocationId::of("earth_surface"), flyback: None });
        capsule.legs = Some(Legs { mass_kg: 0.0 });
        capsule.heat_shield = rating.map(|rating| HeatShield { rating, areal_density_kg_m2: 0.0, mass_kg: 0.0, rated_heat_j_m2: 0.0 });
        capsule.fit_edl(0.0, &gs.balance.edl, &gs.balance.bodies);
        let design = crate::rocket::RocketDesign {
            id: crate::rocket::RocketDesignId(1), name: "Capsule".into(), stage_groups: vec![vec![capsule]],
        };
        let rp = RocketProject::new(RocketProjectId(1), design.clone(), &gs.balance);
        gs.player_company.rocket_projects.push(rp);
        let rocket = design.instantiate(crate::rocket::RocketId(1), 0.0);
        gs.spacecraft.push(crate::game_state::Spacecraft {
            id: crate::game_state::SpacecraftId(1), name: "Capsule".into(), rocket, design,
            location: crate::location::LocationId::of("leo"), rocket_project_id: RocketProjectId(1),
            payloads: Vec::new(), rocket_flaws: Vec::new(), stage_engine_flaws: Vec::new(),
        });
        gs.fly_spacecraft(0, "earth_surface");
        assert_eq!(gs.active_flights.len(), 1, "the capsule can afford the way down");
        let mut all_events = Vec::new();
        for _ in 0..30 {
            all_events.extend(gs.advance_day());
            if gs.active_flights.is_empty() {
                break;
            }
        }
        assert!(gs.active_flights.is_empty());
        (gs, all_events)
    };

    let (gs, _) = run(Some(EntryRating::LeoReturn));
    let leg = gs.player_company.landing_history.last().expect("a landing record");
    assert_eq!(leg.outcome, LandingOutcome::Landed, "{:?}", leg.outcome);
    let (gs2, _) = run(None);
    let last = gs2.player_company.landing_history.last().expect("a landing record");
    assert!(matches!(&last.outcome, LandingOutcome::Crashed { reason } if reason == "no heat shield"), "{:?}", last.outcome);
    assert!(gs2.spacecraft.is_empty(), "lost, not parked");
    let (gs3, _) = run(Some(EntryRating::MarsOrbit));
    let last = gs3.player_company.landing_history.last().expect("a landing record");
    assert!(matches!(&last.outcome, LandingOutcome::Crashed { reason } if reason.starts_with("burned through")), "{:?}", last.outcome);
}

/// `shelve_rocket`'s rocket with panels for the trip, and on top a
/// capsule that comes home from orbit under a canopy.
fn shelve_capsule(gs: &mut GameState) -> crate::manufacturing::InventoryItemId {
    use crate::stage::{EntryRating, HeatShield, Recovery, RecoveryKind};
    let item = shelve_rocket(gs, Vec::new());
    let design = &mut gs.player_company.rocket_projects[0].design;
    for stage in design.stage_groups.iter_mut().flatten() {
        let panel = crate::power::solar_panel_for_stage_demand(stage);
        stage.power_sources.push(panel);
    }
    let capsule = &mut design.stage_groups[2][0];
    capsule.heat_shield = Some(HeatShield { rating: EntryRating::LeoReturn, areal_density_kg_m2: 0.0, mass_kg: 0.0, rated_heat_j_m2: 0.0 });
    capsule.recovery = Some(Recovery { kind: RecoveryKind::Parachutes, rated_mass_kg: 0.0, mass_kg: 0.0, drag_area_m2: 0.0 });
    capsule.fit_edl(10.0, &gs.balance.edl, &gs.balance.bodies);
    item
}

/// A return contract flies out, holds, comes home and is paid on
/// landing (25_2_EDL_CORE.md §2.4): the manifest carries the itinerary,
/// the flight reads Holding then Returning, the capsule splashes down
/// and the payment arrives then, not at the stop. Two contracts with
/// different itineraries cannot share a manifest.
#[test]
fn a_return_contract_pays_on_landing() {
    use crate::contract::Itinerary;
    use crate::launch::LandingOutcome;
    let mut gs = GameState::new("Test".into(), 1);
    let item = shelve_capsule(&mut gs);
    let foundry = |id: u64, dwell: u32| Contract {
        id: crate::contract::ContractId(id), name: "Foundry".into(), destination: "earth_surface".into(),
        payload_kg: 10.0, payment: 12_000_000.0, deadline: GameDate::new(2005, 1, 1),
        status: crate::contract::ContractStatus::Accepted, market_id: crate::contract::MarketId::default(),
        campaign_id: None, bid_deadline: None, budget_ceiling: 0.0, player_bid: None,
        itinerary: Some(Itinerary { via: crate::location::LocationId::of("leo"), dwell_days: dwell }),
        collect: None,
    };
    gs.player_company.active_contracts.push(foundry(7, 5));
    gs.player_company.active_contracts.push(foundry(8, 9));
    assert!(matches!(
        gs.build_launch_payloads(&[0, 1], &[]),
        Err(crate::game_state::ManifestError::ConflictingDestinations { .. })
    ), "different dwells are different missions");
    gs.player_company.active_contracts.pop();

    let (mission, payloads) = gs.build_launch_payloads(&[0], &[]).unwrap();
    assert_eq!(mission.destination, "earth_surface");
    assert_eq!(mission.itinerary.as_ref().map(|i| i.dwell_days), Some(5));
    let (_, record) = gs.launch_mission(item, &mission, payloads, false).expect("launched");
    assert!(record.is_none(), "the ascent itself is clean: {record:?}");
    let flight = &gs.active_flights[0];
    assert_eq!(flight.route.len(), 3, "{:?}", flight.route);
    assert!(flight.route[1].is_hold());

    let money = gs.player_company.money;
    let mut phases = Vec::new();
    let mut paid_on = None;
    for _ in 0..60 {
        let events = gs.advance_day();
        if events.iter().any(|e| matches!(e, GameEvent::PaymentReceived { .. })) {
            paid_on = Some(gs.date);
        }
        if let Some(f) = gs.active_flights.first() {
            phases.push(f.current_phase());
        }
        if gs.active_flights.is_empty() {
            break;
        }
    }
    assert!(gs.active_flights.is_empty(), "the flight should have ended");
    assert!(phases.contains(&Some(crate::flight::FlightPhase::Holding)), "{phases:?}");
    let last = gs.player_company.landing_history.last().expect("a landing record");
    assert_eq!(last.outcome, LandingOutcome::Landed, "{:?}", last.outcome);
    assert_eq!(last.destination, "earth_surface");
    assert!(paid_on.is_some(), "paid on landing");
    assert!(gs.player_company.money > money + 11_000_000.0, "the full payment arrived");
    assert!(gs.player_company.active_contracts.is_empty());
}

/// A capsule comes home under parachutes: behind an LEO-rated shield,
/// with neither a landing burn nor legs, it splashes down and is paid;
/// the same capsule at Mars finds the air too thin for its canopy; a
/// supersonic canopy with a landing burn and legs sets down there
/// (25_2_EDL_CORE.md §2.2–2.3).
#[test]
fn canopies_bring_a_capsule_down() {
    use crate::launch::LandingOutcome;
    use crate::stage::{EntryRating, HeatShield, LandingBurn, Legs, Recovery, RecoveryKind};
    let run = |from: &str, to: &str, kind: RecoveryKind, burn_and_legs: bool, flaws: Vec<crate::flaw::Flaw>| -> GameState {
        let mut gs = GameState::new("Test".into(), 1);
        let (design, engine_projects) = make_three_stage_design();
        gs.player_company.engine_projects = engine_projects;
        for ep in &mut gs.player_company.engine_projects {
            ep.flaws.clear();
        }
        let mut capsule = design.stage_groups[2][0].clone();
        capsule.engine.cycle = crate::engine::EngineCycle::PressureFed;
        capsule.engine.thrust_n = 60_000.0;
        capsule.propellant_mass_kg = 400.0;
        let rating = if to == "mars_surface" { EntryRating::MarsOrbit } else { EntryRating::LeoReturn };
        capsule.heat_shield = Some(HeatShield { rating, areal_density_kg_m2: 0.0, mass_kg: 0.0, rated_heat_j_m2: 0.0 });
        capsule.recovery = Some(Recovery { kind, rated_mass_kg: 0.0, mass_kg: 0.0, drag_area_m2: 0.0 });
        if burn_and_legs {
            capsule.landing = Some(LandingBurn { engines: 1, on: crate::location::LocationId::of(to), flyback: None });
            capsule.legs = Some(Legs { mass_kg: 0.0 });
        }
        capsule.fit_edl(0.0, &gs.balance.edl, &gs.balance.bodies);
        let design = crate::rocket::RocketDesign {
            id: crate::rocket::RocketDesignId(1), name: "Capsule".into(), stage_groups: vec![vec![capsule]],
        };
        gs.player_company.rocket_projects.push(RocketProject::new(RocketProjectId(1), design.clone(), &gs.balance));
        let rocket = design.instantiate(crate::rocket::RocketId(1), 0.0);
        gs.spacecraft.push(crate::game_state::Spacecraft {
            id: crate::game_state::SpacecraftId(1), name: "Capsule".into(), rocket, design,
            location: crate::location::LocationId::of(from), rocket_project_id: RocketProjectId(1),
            payloads: Vec::new(), rocket_flaws: flaws, stage_engine_flaws: Vec::new(),
        });
        gs.fly_spacecraft(0, to);
        assert_eq!(gs.active_flights.len(), 1, "the way down is a targeting burn");
        for _ in 0..30 {
            gs.advance_day();
            if gs.active_flights.is_empty() {
                break;
            }
        }
        assert!(gs.active_flights.is_empty());
        gs
    };

    let gs = run("leo", "earth_surface", RecoveryKind::Parachutes, false, vec![]);
    let last = gs.player_company.landing_history.last().expect("a landing record");
    assert_eq!(last.outcome, LandingOutcome::Landed, "{:?}", last.outcome);
    // Home in one piece: off the fleet and onto the shelf
    // (29_SPACECRAFT_UI.md §4b). It launched before costs were kept.
    let shelved = |gs: &GameState| {
        assert!(gs.spacecraft.is_empty());
        let [stage] = &gs.player_company.manufacturing.inventory.stages[..] else { panic!("one stage") };
        assert!(stage.build_cost > 0.0, "the whole of what the design costs");
        (stage.stage_name.clone(), stage.flights, stage.condition)
    };
    assert_eq!(shelved(&gs), ("Capsule S1".into(), 1, crate::manufacturing::StageCondition::Flown));
    assert_eq!(gs.player_company.rocket_projects[0].design.stage_groups[0][0].landings, 1);
    let rough = certain_flaw(1, crate::flaw::FlawPhase::Descent, 0, crate::flaw::FlawConsequence::PerformanceDegradation(0.2));
    let gs = run("leo", "earth_surface", RecoveryKind::Parachutes, false, vec![rough]);
    assert_eq!(shelved(&gs).2, crate::manufacturing::StageCondition::Damaged);

    let gs = run("mars_orbit_200km", "mars_surface", RecoveryKind::Parachutes, false, vec![]);
    let last = gs.player_company.landing_history.last().expect("a landing record");
    assert!(matches!(&last.outcome, LandingOutcome::Crashed { reason } if reason.starts_with("canopy cannot open")), "{:?}", last.outcome);

    let gs = run("mars_orbit_200km", "mars_surface", RecoveryKind::SupersonicChute, true, vec![]);
    let last = gs.player_company.landing_history.last().expect("a landing record");
    assert_eq!(last.outcome, LandingOutcome::Landed, "{:?}", last.outcome);
}

/// A parked spacecraft flown on is its project's vehicle: a flaw that
/// fires on the way is found on the project (and its flight review
/// opens there), not credited to nobody.
#[test]
fn a_flown_spacecraft_finds_its_flaws_on_its_project() {
    use crate::flaw::{FlawConsequence, FlawPhase};
    let mut gs = GameState::new("Test".into(), 1);
    let (design, engine_projects) = make_three_stage_design();
    gs.player_company.engine_projects = engine_projects;
    for ep in &mut gs.player_company.engine_projects {
        ep.flaws.clear();
    }
    let flaws = vec![certain_flaw(1, FlawPhase::Burn, 0, FlawConsequence::PerformanceDegradation(0.05))];
    let mut rp = RocketProject::new(RocketProjectId(1), design.clone(), &gs.balance);
    rp.flaws = flaws.clone();
    gs.player_company.rocket_projects.push(rp);
    let rocket = design.instantiate(crate::rocket::RocketId(1), 0.0);
    gs.spacecraft.push(crate::game_state::Spacecraft {
        id: crate::game_state::SpacecraftId(1), name: "Lander".into(), rocket, design,
        location: crate::location::LocationId::of("leo"), rocket_project_id: RocketProjectId(1),
        payloads: Vec::new(), rocket_flaws: flaws, stage_engine_flaws: Vec::new(),
    });
    gs.fly_spacecraft(0, "gto");
    assert_eq!(gs.active_flights.len(), 1, "it left");
    assert_eq!(gs.active_flights[0].rocket_project_id, RocketProjectId(1));
    let mut all_events = Vec::new();
    for _ in 0..30 {
        all_events.extend(gs.advance_day());
        if gs.active_flights.is_empty() {
            break;
        }
    }
    assert!(gs.active_flights.is_empty(), "the flight should have ended: {all_events:?}");
    assert!(gs.player_company.rocket_projects[0].flaws[0].discovered, "the flaw that fired is found on the project");
    assert!(gs.player_company.rocket_projects[0].flight_review.is_some(), "and the review opens there");
}

/// A built vehicle flies with the engine flaws it was built with: a fix
/// on the engine project does not reach the shelf, and a flaw the
/// project still has is found there by id when the vehicle fires it.
#[test]
fn a_shelved_rocket_flies_its_engine_snapshot_not_the_project() {
    use crate::flaw::{FlawConsequence, FlawPhase};
    let mut gs = GameState::new("Test".into(), 1);
    let item = shelve_rocket(&mut gs, Vec::new());
    // The Lifter (stage 1) project carries one certain engine-loss flaw;
    // the vehicle was built with it.
    let mut certain = certain_flaw(77, FlawPhase::Burn, 0, FlawConsequence::EngineLoss);
    certain.stage_group = None;
    gs.player_company.engine_projects[0].flaws = vec![certain.clone()];
    let design = gs.player_company.rocket_projects[0].design.clone();
    let snapshots = crate::launch::engine_snapshots_for(&design, &gs.player_company.engine_projects, &[]);
    gs.player_company.manufacturing.inventory.rockets[0].stage_engine_flaws = snapshots;

    // Then the project fixes it (a revision would) — the shelf keeps it.
    gs.player_company.engine_projects[0].flaws.clear();
    gs.player_company.engine_projects[0].revision += 1;

    let (_, record) = gs.launch_rocket(item, "leo", vec![Payload::TestMass { mass_kg: 10.0 }], false).expect("launched");
    let fired: Vec<String> = match record {
        Some(r) => r.flaws_activated.iter().map(|a| a.flaw_description.clone()).collect(),
        None => gs.active_flights[0].flaws_activated.iter().map(|a| a.flaw_description.clone()).collect(),
    };
    assert!(fired.iter().any(|d| d == "certain flaw 77"), "the built-in flaw fires: {fired:?}");
    assert!(gs.player_company.engine_projects[0].flaws.is_empty(), "nothing to mark on a project that fixed it");

    // With the flaw still on the project, the vehicle's copy finds it there.
    let mut gs = GameState::new("Test".into(), 1);
    let item = shelve_rocket(&mut gs, Vec::new());
    gs.player_company.engine_projects[0].flaws = vec![certain];
    let design = gs.player_company.rocket_projects[0].design.clone();
    gs.player_company.manufacturing.inventory.rockets[0].stage_engine_flaws =
        crate::launch::engine_snapshots_for(&design, &gs.player_company.engine_projects, &[]);
    gs.launch_rocket(item, "leo", vec![Payload::TestMass { mass_kg: 10.0 }], false).expect("launched");
    assert!(gs.player_company.engine_projects[0].flaws[0].discovered, "found on the project by id");
}

/// A retrofit takes a stale rocket off the shelf, and brings it back with
/// its designs' current flaws, sized by the flaws it changes.
#[test]
fn a_retrofit_brings_a_shelved_rocket_up_to_date() {
    use crate::flaw::{FlawConsequence, FlawPhase};
    let mut gs = GameState::new("Test".into(), 1);
    let old = certain_flaw(1, FlawPhase::Burn, 0, FlawConsequence::EngineLoss);
    let item = shelve_rocket(&mut gs, vec![old.clone()]);
    // The engines were built carrying one flaw each; the vehicle holds them.
    let mut eng = certain_flaw(50, FlawPhase::Burn, 0, FlawConsequence::EngineLoss);
    eng.stage_group = None;
    gs.player_company.engine_projects[0].flaws = vec![eng.clone()];
    let design = gs.player_company.rocket_projects[0].design.clone();
    gs.player_company.manufacturing.inventory.rockets[0].stage_engine_flaws =
        crate::launch::engine_snapshots_for(&design, &gs.player_company.engine_projects, &[]);
    assert!(gs.player_company.rocket_retrofit_changes(&gs.player_company.manufacturing.inventory.rockets[0]).is_none(),
        "a unit built at the current revision is not stale");

    // The rocket project revises its flaw away; the Lifter fixes its too.
    gs.player_company.rocket_projects[0].flaws.clear();
    gs.player_company.rocket_projects[0].revision += 1;
    gs.player_company.engine_projects[0].flaws.clear();
    gs.player_company.engine_projects[0].revision += 1;
    let r = &gs.player_company.manufacturing.inventory.rockets[0];
    // One rocket flaw plus one engine flaw per stage on the Lifter (stages 1 and 2).
    assert_eq!(gs.player_company.rocket_retrofit_changes(r), Some(3));

    let balance = gs.balance.clone();
    let evt = gs.player_company.order_retrofit_rocket(item, &balance).expect("stale, so ordered");
    assert!(matches!(evt, GameEvent::RetrofitOrdered { flaws: 3, .. }));
    assert!(gs.player_company.manufacturing.inventory.rockets.is_empty(), "off the shelf while in work");
    let order = gs.player_company.manufacturing.orders.last().unwrap();
    // The rocket flaw at the flat figure, the Lifter's on each engine that carries it.
    let engines = design.stage_groups[0][0].engine_count + design.stage_groups[1][0].engine_count;
    let lifter_kg = gs.player_company.engine_projects[0].design.mass_kg;
    assert_eq!(order.work_required,
        balance.work.retrofit_work_per_flaw + balance.work.engine_retrofit_work(lifter_kg, engines, 1));
    assert_eq!(gs.player_company.manufacturing.rockets_in_retrofit(RocketProjectId(1)), 1);

    // Work it off with one manufacturing team.
    gs.player_company.hire_manufacturing_team("Line 1".into(), &balance);
    let mut done = false;
    for _ in 0..200 {
        let events = gs.advance_day();
        if events.iter().any(|e| matches!(e, GameEvent::RetrofitComplete { .. })) {
            done = true;
            break;
        }
    }
    assert!(done, "the retrofit completes");
    let r = &gs.player_company.manufacturing.inventory.rockets[0];
    assert_eq!(r.item_id, item, "the same unit comes back");
    assert!(r.rocket_flaws.is_empty() && r.stage_engine_flaws.iter().all(|s| s.flaws.is_empty()), "with the fixes");
    assert_eq!(r.revision, gs.player_company.rocket_projects[0].revision);
    assert!(gs.player_company.rocket_retrofit_changes(r).is_none());
}

/// Retrofit work on an engine goes with its size, as building one does,
/// and nine in a rocket are the work of nine on the shelf.
#[test]
fn engine_retrofit_work_scales_with_engine_size_and_count() {
    use crate::flaw::{FlawConsequence, FlawPhase};
    let retrofit_work = |mass_kg: f64, in_rocket: Option<u32>| {
        let mut gs = GameState::new("Test".into(), 1);
        let item = shelve_rocket(&mut gs, Vec::new());
        let balance = gs.balance.clone();
        let c = &mut gs.player_company;
        c.engine_projects[0].design.mass_kg = mass_kg;
        c.engine_projects[0].revision = 1;
        let mut eng = certain_flaw(50, FlawPhase::Burn, 0, FlawConsequence::EngineLoss);
        eng.stage_group = None;
        let (source, engine_id) = (crate::engine_project::EngineSource::PlayerDesign(c.engine_projects[0].project_id), c.engine_projects[0].design.id);
        if let Some(count) = in_rocket {
            c.rocket_projects[0].design.stage_groups[0][0].engine_count = count;
            c.manufacturing.inventory.rockets[0].stage_engine_flaws = vec![crate::manufacturing::StageEngineFlaws {
                group_index: 0, stage_index: 0, source, engine_id, revision: 0, flaws: vec![eng],
            }];
            c.order_retrofit_rocket(item, &balance).expect("stale");
        } else {
            let item_id = crate::manufacturing::InventoryItemId(77);
            c.manufacturing.inventory.engines.push(crate::manufacturing::InventoryEngine {
                item_id, source, engine_id, engine_name: "Lifter".into(), build_cost: 0.0, revision: 0, flaws: vec![eng], improvements: Vec::new(),
            });
            c.order_retrofit_engine(item_id, &balance).expect("stale");
        }
        c.manufacturing.orders.last().unwrap().work_required
    };
    let work = crate::balance_config::BalanceConfig::default().work;
    let (anchor, small) = (work.engine_build_mass_anchor_kg, work.engine_build_mass_anchor_kg / 36.0);
    assert_eq!(retrofit_work(anchor, None), work.retrofit_work_per_flaw, "the flat figure is the anchor engine's");
    let ratio = work.engine_build_work(5, small, 1.0) / work.engine_build_work(5, anchor, 1.0);
    assert!((retrofit_work(small, None) / retrofit_work(anchor, None) - ratio).abs() < 1e-9, "scales as the build does");
    assert!((retrofit_work(small, Some(9)) - 9.0 * retrofit_work(small, None)).abs() < 1e-9, "nine in a rocket, nine on the shelf");
}

/// A unit is behind its project the moment the project drops a flaw the
/// unit still carries, revision number or no: a snapshot taken while
/// that revision was in work, or a save from before revisions counted
/// on completion. A revision that left the flaws alone outs nothing.
#[test]
fn a_unit_carrying_a_revised_away_flaw_is_behind_at_the_same_revision() {
    use crate::flaw::{FlawConsequence, FlawPhase};
    let mut gs = GameState::new("Test".into(), 1);
    let _ = shelve_rocket(&mut gs, Vec::new());
    let mut eng = certain_flaw(50, FlawPhase::Burn, 0, FlawConsequence::EngineLoss);
    eng.stage_group = None;
    gs.player_company.engine_projects[0].flaws = vec![eng];
    let design = gs.player_company.rocket_projects[0].design.clone();
    gs.player_company.manufacturing.inventory.rockets[0].stage_engine_flaws =
        crate::launch::engine_snapshots_for(&design, &gs.player_company.engine_projects, &[]);

    // The Lifter's project loses the flaw without the counter moving.
    gs.player_company.engine_projects[0].flaws.clear();
    let r = &gs.player_company.manufacturing.inventory.rockets[0];
    assert_eq!(gs.player_company.rocket_retrofit_changes(r), Some(2), "one engine snapshot per Lifter stage");

    // A revision behind with the same flaws is nothing to retrofit.
    let mut gs = GameState::new("Test".into(), 1);
    let _ = shelve_rocket(&mut gs, Vec::new());
    gs.player_company.rocket_projects[0].revision += 1;
    let r = &gs.player_company.manufacturing.inventory.rockets[0];
    assert!(gs.player_company.rocket_retrofit_changes(r).is_none());
}

/// The sequence that left a fixed flaw flying: a flaw found, its
/// revision started, and auto-retrofit taking the shelved unit in the
/// next morning while the fix was still in work, copying the flaw back
/// on under the new revision number. Now the unit waits on the shelf
/// until the revision lands, then goes in and comes back without it.
#[test]
fn auto_retrofit_waits_for_the_revision_to_land() {
    use crate::flaw::{FlawConsequence, FlawPhase};
    let mut gs = GameState::new("Test".into(), 1);
    let item = shelve_rocket(&mut gs, Vec::new());
    let mut eng = certain_flaw(50, FlawPhase::Burn, 0, FlawConsequence::EngineLoss);
    eng.stage_group = None;
    eng.discovered = true;
    let ep = &mut gs.player_company.engine_projects[0];
    ep.flaws = vec![eng];
    ep.status = crate::engine_project::EngineDesignStatus::Testing { work_completed: 0.0 };
    ep.auto_revise = true;
    ep.teams_assigned = 4;
    let design = gs.player_company.rocket_projects[0].design.clone();
    gs.player_company.manufacturing.inventory.rockets[0].stage_engine_flaws =
        crate::launch::engine_snapshots_for(&design, &gs.player_company.engine_projects, &[]);
    let balance = gs.balance.clone();
    gs.player_company.hire_manufacturing_team("Line 1".into(), &balance);

    let events = gs.advance_day();
    assert!(events.iter().any(|e| matches!(e, GameEvent::AutoRevisionStarted { .. })), "{events:?}");
    assert_eq!(gs.player_company.engine_projects[0].revision, 0, "the revision counts when it lands");

    // While the fix is in work the unit stays put; the day it lands,
    // the unit goes in.
    let mut landed = None;
    for _ in 0..100 {
        let events = gs.advance_day();
        if events.iter().any(|e| matches!(e, GameEvent::Project { event: crate::event::ProjectEvent::RevisionComplete, .. })) {
            landed = Some(events);
            break;
        }
        assert!(!events.iter().any(|e| matches!(e, GameEvent::RetrofitOrdered { .. })), "not while revising: {events:?}");
        assert_eq!(gs.player_company.manufacturing.inventory.rockets.len(), 1);
    }
    let events = landed.expect("the revision completes");
    assert_eq!(gs.player_company.engine_projects[0].revision, 1);
    assert!(gs.player_company.engine_projects[0].flaws.is_empty());
    assert!(events.iter().any(|e| matches!(e, GameEvent::RetrofitOrdered { .. })), "{events:?}");

    // And comes back without the flaw.
    let mut done = false;
    for _ in 0..200 {
        if gs.advance_day().iter().any(|e| matches!(e, GameEvent::RetrofitComplete { .. })) {
            done = true;
            break;
        }
    }
    assert!(done);
    let r = &gs.player_company.manufacturing.inventory.rockets[0];
    assert_eq!(r.item_id, item);
    assert!(r.stage_engine_flaws.iter().all(|s| s.flaws.is_empty()), "the fix applied: {:?}", r.stage_engine_flaws);
    assert_eq!(r.revision, 0, "the rocket project itself never revised");
    assert!(gs.player_company.rocket_retrofit_changes(r).is_none());
}

/// Auto-retrofit orders the retrofit the day a unit falls behind, and
/// a rocket in retrofit still counts as stock for the auto-build target.
#[test]
fn auto_retrofit_orders_on_its_own_and_counts_as_stock() {
    use crate::flaw::{FlawConsequence, FlawPhase};
    let mut gs = GameState::new("Test".into(), 1);
    let old = certain_flaw(1, FlawPhase::Burn, 0, FlawConsequence::EngineLoss);
    let item = shelve_rocket(&mut gs, vec![old]);
    gs.player_company.rocket_projects[0].status = crate::rocket_project::RocketDesignStatus::Testing { work_completed: 0.0 };
    gs.player_company.auto_build_targets.insert(RocketProjectId(1), 1);

    // Off: a revision leaves the unit stale on the shelf.
    gs.player_company.rocket_projects[0].auto_retrofit = false;
    gs.player_company.rocket_projects[0].flaws.clear();
    gs.player_company.rocket_projects[0].revision += 1;
    gs.advance_day();
    assert_eq!(gs.player_company.manufacturing.inventory.rockets.len(), 1, "nothing ordered with the flag off");

    // On: it goes in the next day, and the auto-build does not order a replacement.
    gs.player_company.rocket_projects[0].auto_retrofit = true;
    let events = gs.advance_day();
    assert!(events.iter().any(|e| matches!(e, GameEvent::RetrofitOrdered { .. })), "{events:?}");
    assert!(gs.player_company.manufacturing.inventory.rockets.is_empty());
    assert_eq!(gs.player_company.manufacturing.rockets_in_retrofit(RocketProjectId(1)), 1);
    assert_eq!(gs.player_company.manufacturing.pending_integration_orders(RocketProjectId(1)), 0,
        "a rocket in retrofit is stock, not a gap to fill");
    let _ = item;
}

/// The fixture with its first stage flying back downrange (25_3_REUSE.md
/// §2.1–2.4): legs, a landing burn on one pressure-fed engine, the
/// reserve solved on the stack; `flaws` on the project and the shelf.
fn shelve_flyback_rocket(gs: &mut GameState, flaws: Vec<crate::flaw::Flaw>) -> crate::manufacturing::InventoryItemId {
    use crate::stage::{Flyback, FlybackMode, LandingBurn, Legs};
    let item = shelve_rocket(gs, flaws);
    let rp = &mut gs.player_company.rocket_projects[0];
    let s1 = &mut rp.design.stage_groups[0][0];
    s1.engine.cycle = crate::engine::EngineCycle::PressureFed;
    s1.legs = Some(Legs { mass_kg: 300.0 });
    s1.landing = Some(LandingBurn {
        engines: 1, on: crate::location::LocationId::of("earth_surface"),
        flyback: Some(Flyback { mode: FlybackMode::Downrange, reserve_kg: 0.0, budget: None }),
    });
    crate::edl::fit_flyback(&mut rp.design, 10.0, "earth_surface", &gs.balance);
    let f = rp.design.stage_groups[0][0].flyback().expect("fitted");
    assert!(f.budget.is_some_and(|b| b.fits) && f.reserve_kg > 0.0, "the fixture's booster can fly back: {:?}", f.budget);
    item
}

/// An engine project's uprate reaches the rocket designs through the
/// daily sync; a flyback booster's reserve, solved for the old engines,
/// is solved again with the new ones (at an empty manifest), so the
/// booster is never short for a change it never saw.
#[test]
fn an_engine_change_refits_the_boosters_reserve() {
    use crate::edl::FlybackVerdict;
    let mut gs = GameState::new("Test".into(), 1);
    shelve_flyback_rocket(&mut gs, Vec::new());
    let before = gs.player_company.rocket_projects[0].design.stage_groups[0][0].flyback().unwrap().reserve_kg;
    let engine_id = gs.player_company.rocket_projects[0].design.stage_groups[0][0].engine.id;
    let ep = gs.player_company.engine_projects.iter_mut().find(|ep| ep.design.id == engine_id).expect("the booster's project");
    ep.design.thrust_n *= 1.3;
    gs.refresh_rocket_engines();
    let design = &gs.player_company.rocket_projects[0].design;
    let s1 = &design.stage_groups[0][0];
    assert!((s1.engine.thrust_n - ep_thrust(&gs, engine_id)).abs() < 1e-6, "the stage took the new engine");
    let after = s1.flyback().unwrap();
    assert!((after.reserve_kg - before).abs() > 1.0, "the reserve was solved again: {before} vs {}", after.reserve_kg);
    assert!(matches!(crate::edl::flyback_verdict(design, 0, 0), Some(FlybackVerdict::Ok(_))), "{:?}", after.budget);
}

fn ep_thrust(gs: &GameState, engine_id: crate::engine::EngineId) -> f64 {
    gs.player_company.engine_projects.iter().find(|ep| ep.design.id == engine_id).map(|ep| ep.design.thrust_n).unwrap()
}

/// A flyback booster separates, flies its own way back inside the
/// launch, and comes home: a landing record and its event, the stage
/// back on the shelf flown once, the ship busy for its turnaround — and
/// the launch itself goes on to orbit. Without a free ship a downrange
/// flyback does not launch at all.
#[test]
fn a_flyback_booster_comes_back_after_separation() {
    use crate::launch::LandingOutcome;
    use crate::manufacturing::StageCondition;
    let mut gs = GameState::new("Test".into(), 1);
    let item = shelve_flyback_rocket(&mut gs, Vec::new());
    assert!(gs.launch_blocker(item).is_some_and(|w| w.contains("buy one")), "no ship yet");
    assert!(gs.launch_rocket(item, "leo", vec![Payload::TestMass { mass_kg: 10.0 }], false).is_none(), "refused without a ship");
    let money = gs.player_company.money;
    let evt = gs.player_company.buy_recovery_ship(&gs.balance).expect("bought");
    assert!(matches!(evt, GameEvent::RecoveryShipBought { .. }), "{evt:?}");
    assert!((money - gs.player_company.money - gs.balance.flyback.ship_cost).abs() < 1.0);
    assert!(gs.launch_blocker(item).is_none());

    let (events, record) = gs.launch_rocket(item, "leo", vec![Payload::TestMass { mass_kg: 10.0 }], false).expect("launched");
    assert!(record.is_none(), "a clean ascent: {record:?}");
    assert_eq!(gs.active_flights.len(), 1, "the upper stages fly on");
    let landing = gs.player_company.landing_history.last().expect("the booster's landing record");
    assert_eq!(landing.outcome, LandingOutcome::Landed, "{:?}", landing.outcome);
    assert_eq!(landing.rocket_name, "Shelf 1 booster");
    assert_eq!(landing.destination, "earth_surface");
    // Its way back is a scene of its own after the climb, counted apart.
    assert_eq!(gs.scenes.len(), 2);
    let scene = &gs.scenes[1];
    assert!(matches!(&scene.kind, crate::scene::SceneKind::BoosterReturn(way) if way.burn && way.ground == crate::scene::Ground::Ship));
    assert!(scene.full && !scene.trouble() && scene.record.is_none());
    assert_eq!(scene.steps.iter().map(|s| s.event).collect::<Vec<_>>(), crate::launch::BOOSTER_EVENTS);
    let runs = &gs.player_company.rocket_projects[0].clean_runs;
    assert_eq!((runs.launches, runs.booster_returns, runs.landings), (1, 1, 0));
    assert!(events.iter().any(|e| matches!(e, GameEvent::BoosterRecovered { flights: 1, .. })), "{events:?}");
    assert_eq!(gs.player_company.rocket_projects[0].design.stage_groups[0][0].landings, 1, "counted on the project's stage");
    let shelf = &gs.player_company.manufacturing.inventory.stages;
    assert_eq!(shelf.len(), 1);
    assert_eq!((shelf[0].group_index, shelf[0].stage_index, shelf[0].flights, shelf[0].condition), (0, 0, 1, StageCondition::Flown));
    assert_eq!(gs.player_company.manufacturing.inventory.stage_count(RocketProjectId(1), 0, 0), 0, "a flown stage is not ready for integration");
    let ship = &gs.player_company.recovery_ships[0];
    assert_eq!(ship.busy_until, Some(gs.date.add_days(gs.balance.flyback.ship_turnaround_days)));
    // The booster's events are in the flight's record, on the first group.
    let flight = &gs.active_flights[0];
    assert!(flight.events_reached.contains(&crate::launch::FlightEvent::BoosterLanding));
    assert_eq!(crate::launch::FlightEvent::BoosterLanding.group(&flight.design), 0);

    // Another vehicle the same day: the ship is out.
    let design_id = gs.player_company.rocket_projects[0].design.id;
    let second = crate::manufacturing::InventoryItemId(11);
    gs.player_company.manufacturing.inventory.rockets.push(crate::manufacturing::InventoryRocket {
        item_id: second, rocket_project_id: RocketProjectId(1), design_id, rocket_name: "Shelf".into(),
        build_cost: 0.0, revision: 0, rocket_flaws: Vec::new(), grounded_until: None, stage_engine_flaws: Vec::new(),
        stage_costs: Vec::new(), stage_flights: Vec::new(),
    });
    assert!(gs.launch_blocker(second).is_some_and(|w| w.contains("back on")), "{:?}", gs.launch_blocker(second));
    assert!(gs.launch_rocket(second, "leo", vec![Payload::TestMass { mass_kg: 10.0 }], false).is_none());
    // And free again after the turnaround.
    for _ in 0..=gs.balance.flyback.ship_turnaround_days {
        gs.advance_day();
    }
    assert!(gs.launch_blocker(second).is_none());
}

/// The flyback fixture with a second booster like the first.
fn shelve_twin_booster_rocket(gs: &mut GameState) -> crate::manufacturing::InventoryItemId {
    let item = shelve_flyback_rocket(gs, Vec::new());
    let design = &mut gs.player_company.rocket_projects[0].design;
    let mut twin = design.stage_groups[0][0].clone();
    twin.id = crate::stage::StageId(99);
    design.stage_groups[0].push(twin);
    crate::edl::fit_flyback(design, 10.0, "earth_surface", &gs.balance);
    item
}

/// Two downrange boosters need a ship each, and the refusal counts them;
/// with two, both come home, each with its own record, event, ship and
/// place on the shelf.
#[test]
fn two_boosters_both_come_back() {
    use crate::launch::LandingOutcome;
    let mut gs = GameState::new("Test".into(), 1);
    let item = shelve_twin_booster_rocket(&mut gs);
    gs.player_company.money = 1e9;
    assert!(gs.launch_blocker(item).is_some_and(|w| w.contains("Its 2 downrange boosters") && w.contains("buy 2 more")), "{:?}", gs.launch_blocker(item));
    gs.player_company.buy_recovery_ship(&gs.balance);
    assert!(gs.launch_blocker(item).is_some_and(|w| w.contains("you have 1") && w.contains("buy 1 more")), "{:?}", gs.launch_blocker(item));
    assert!(gs.launch_rocket(item, "leo", vec![Payload::TestMass { mass_kg: 10.0 }], false).is_none(), "refused a ship short");
    gs.player_company.buy_recovery_ship(&gs.balance);
    // Both owned, one still out: the day both are in.
    let back = gs.date.add_days(5);
    gs.player_company.recovery_ships[0].busy_until = Some(back);
    assert!(gs.launch_blocker(item).is_some_and(|w| w.contains("1 free") && w.contains(&back.to_string())), "{:?}", gs.launch_blocker(item));
    gs.player_company.recovery_ships[0].busy_until = None;
    assert_eq!(gs.launch_blocker(item), None);

    let (events, record) = gs.launch_rocket(item, "leo", vec![Payload::TestMass { mass_kg: 10.0 }], false).expect("launched");
    assert!(record.is_none(), "a clean ascent: {record:?}");
    let landings = &gs.player_company.landing_history;
    let names: Vec<&str> = landings.iter().map(|l| l.rocket_name.as_str()).collect();
    assert_eq!(names, ["Shelf 1 booster 1", "Shelf 1 booster 2"]);
    assert!(landings.iter().all(|l| l.outcome == LandingOutcome::Landed), "{landings:?}");
    // One of the pair is enough to see in full.
    assert_eq!(gs.scenes.iter().map(|s| s.full).collect::<Vec<_>>(), [true, true, false]);
    assert_eq!(events.iter().filter(|e| matches!(e, GameEvent::BoosterRecovered { flights: 1, .. })).count(), 2);
    let mut shelf: Vec<_> = gs.player_company.manufacturing.inventory.stages.iter().map(|s| (s.group_index, s.stage_index, s.flights)).collect();
    shelf.sort();
    assert_eq!(shelf, [(0, 0, 1), (0, 1, 1)]);
    let until = Some(gs.date.add_days(gs.balance.flyback.ship_turnaround_days));
    assert!(gs.player_company.recovery_ships.iter().all(|s| s.busy_until == until));
    // The review covers the way back once, however many flew it.
    let reached = &gs.active_flights[0].events_reached;
    assert_eq!(reached.iter().filter(|e| **e == crate::launch::FlightEvent::BoosterLanding).count(), 1);
}

/// A booster on its way back answers for its own engines only: a flaw
/// on one booster's engine loses that one, and the other comes home.
#[test]
fn a_booster_is_lost_to_its_own_engine_alone() {
    use crate::flaw::{FlawConsequence, FlawPhase};
    use crate::launch::{simulate_launch, LandingOutcome};
    use crate::manufacturing::StageEngineFlaws;
    use rand::SeedableRng;
    let mut gs = GameState::new("Test".into(), 1);
    shelve_twin_booster_rocket(&mut gs);
    let design = gs.player_company.rocket_projects[0].design.clone();
    let source = crate::engine_project::EngineSource::PlayerDesign(gs.player_company.engine_projects[0].project_id);
    for lost in [0, 1] {
        let flaws = [StageEngineFlaws {
            group_index: 0, stage_index: lost, source, engine_id: design.stage_groups[0][lost].engine.id, revision: 0,
            flaws: vec![certain_flaw(1, FlawPhase::Landing, 0, FlawConsequence::StageLoss)],
        }];
        let mut rng = rand::rngs::StdRng::seed_from_u64(1);
        let sim = simulate_launch(&design, "leo", 10.0, &flaws, &[], &mut rng, &gs.balance);
        assert_eq!(sim.booster_landings.len(), 2);
        for b in &sim.booster_landings {
            assert_eq!(matches!(b.outcome, LandingOutcome::Crashed { .. }), b.stage_index == lost, "{}: {:?}", b.label, b.outcome);
        }
    }
}

/// A booster flaw on the way back is rolled on the first group and can
/// lose the booster alone: the record says so, nothing is shelved, and
/// the launch is still a success. A reserve too small for the way back
/// is a crash with its reason.
#[test]
fn a_booster_can_be_lost_on_its_way_back() {
    use crate::flaw::{FlawConsequence, FlawPhase};
    use crate::launch::LandingOutcome;
    let mut gs = GameState::new("Test".into(), 1);
    let item = shelve_flyback_rocket(&mut gs, vec![certain_flaw(1, FlawPhase::Landing, 0, FlawConsequence::StageLoss)]);
    gs.player_company.buy_recovery_ship(&gs.balance);
    let (events, record) = gs.launch_rocket(item, "leo", vec![Payload::TestMass { mass_kg: 10.0 }], false).expect("launched");
    assert!(record.is_none(), "the launch itself is clean: {record:?}");
    assert_eq!(gs.active_flights.len(), 1);
    let landing = gs.player_company.landing_history.last().expect("a record");
    assert!(matches!(&landing.outcome, LandingOutcome::Crashed { reason } if reason == "certain flaw 1"), "{:?}", landing.outcome);
    assert!(events.iter().any(|e| matches!(e, GameEvent::BoosterLost { .. })));
    assert!(gs.player_company.manufacturing.inventory.stages.is_empty(), "nothing to refurbish");
    assert!(gs.player_company.rocket_projects[0].flaws[0].discovered, "the way back found it");
    assert!(!gs.scenes[0].trouble() && gs.scenes[1].trouble() && gs.scenes[1].record.is_some());
    assert_eq!(gs.scenes[1].steps[2].faults.len(), 1);
    let runs = &gs.player_company.rocket_projects[0].clean_runs;
    assert_eq!((runs.launches, runs.booster_returns), (1, 0));
    assert_eq!(landing.flaws_activated.len(), 1);
    assert_eq!(landing.flaws_activated[0].event, Some(crate::launch::FlightEvent::BoosterLanding));
    // The log says when it bit, on what, and that the flight found it.
    let log: Vec<String> = events.iter().map(|e| e.to_string()).collect();
    let bit = log.iter().position(|l| l.contains("Shelf 1 booster at booster landing") && l.contains("certain flaw 1"));
    let found = log.iter().position(|l| l.contains("found in flight: certain flaw 1"));
    assert!(bit.is_some() && bit < found, "{log:#?}");

    // The design's reserve is a figure (25_4_FLIGHT_RESERVE.md §2.1):
    // fitted at 10 t and flown with a 10 kg test mass, the flight
    // solves its own, larger, and the booster comes home.
    let mut gs = GameState::new("Test".into(), 1);
    let item = shelve_flyback_rocket(&mut gs, Vec::new());
    gs.player_company.buy_recovery_ship(&gs.balance);
    crate::edl::fit_flyback(&mut gs.player_company.rocket_projects[0].design, 10_000.0, "earth_surface", &gs.balance);
    let design_reserve = gs.player_company.rocket_projects[0].design.stage_groups[0][0].flyback_reserve_kg();
    gs.launch_rocket(item, "leo", vec![Payload::TestMass { mass_kg: 10.0 }], false).expect("launched");
    let landing = gs.player_company.landing_history.last().expect("a record");
    assert_eq!(landing.outcome, LandingOutcome::Landed, "{:?}", landing.outcome);
    let flown = landing.reserve_kg.expect("the record says what it held back");
    assert!(flown > design_reserve, "the light manifest held more back: {flown:.0} vs the design's {design_reserve:.0}");

    // The one manifest the fit cannot solve: a tank that cannot hold
    // its own landing burn is expended, and says so.
    let mut gs = GameState::new("Test".into(), 1);
    let item = shelve_flyback_rocket(&mut gs, Vec::new());
    gs.player_company.buy_recovery_ship(&gs.balance);
    gs.player_company.rocket_projects[0].design.stage_groups[0][0].propellant_mass_kg = 1.0;
    gs.launch_rocket(item, "leo", vec![Payload::TestMass { mass_kg: 10.0 }], false).expect("launched");
    let landing = gs.player_company.landing_history.last().expect("a record");
    assert!(matches!(&landing.outcome, LandingOutcome::Crashed { reason } if reason.starts_with("no way back from this manifest")), "{:?}", landing.outcome);
    assert_eq!(gs.scenes[1].steps.iter().map(|s| s.event).collect::<Vec<_>>(), [crate::launch::FlightEvent::BoosterEntry]);
}

/// The payload table and the bid gate judge the rocket as the flight
/// would fly it. The capability figure is solved on a copy whose reserve
/// fits the manifest; read on the design as drawn (reserve fitted at the
/// design payload, more than a heavier manifest needs), that same payload
/// had no route, and LEO was flagged as out of reach.
#[test]
fn the_table_judges_a_flyback_design_as_it_is_flown() {
    let mut gs = GameState::new("Test".into(), 1);
    shelve_flyback_rocket(&mut gs, Vec::new());
    let design = gs.player_company.rocket_projects[0].design.clone();

    let table = gs.payload_table(&design, "earth_surface", &["leo"]);
    assert_eq!(table.len(), 1, "{table:?}");
    let row = &table[0];
    assert!(row.max_payload_kg > 10.0, "lifts more than its fitting mass: {row:?}");
    assert!(row.reachable, "the figure's own payload has a route as flown: {row:?}");
    assert!(row.survives, "and a same-day trip stays lit: {row:?}");
    assert!(gs.survives_trip(&design, "earth_surface", "leo", row.max_payload_kg), "the bid gate agrees");

    // Premise: the design as drawn cannot, at that payload.
    assert!(
        crate::location::DELTA_V_MAP.shortest_path_for_rocket("earth_surface", "leo", &design, row.max_payload_kg).is_none(),
        "the drawn reserve is too much for the heavier manifest",
    );
}

/// A vehicle whose flaws leave it short of the route but inside the
/// partial band flies the legs it was judged on. It used to get no legs
/// at all — the planner could not route the degraded design — so the
/// flight "arrived" where it stood the same day and was paid the partial
/// fraction (TODO, seed 16, basic bot, 2006-03-09).
#[test]
fn a_launch_the_planner_cannot_route_flies_its_nominal_legs() {
    use crate::flaw::{FlawConsequence, FlawPhase};
    use crate::launch::LaunchOutcome;
    let degrade = |pct: u32| certain_flaw(1, FlawPhase::Burn, 0, FlawConsequence::PerformanceDegradation(pct as f64 / 100.0));
    let mission = crate::contract::Mission::to("leo");

    // Loaded near its capability, so a small degradation of the first
    // stage lands in the partial band — the shape of the bug, not a
    // particular number: the pad calls it partial and the planner cannot
    // route the degraded design.
    let probe = GameState::new("Test".into(), 1);
    let (design, _) = make_three_stage_design();
    let payload = crate::rocket_perf::max_payload_to(&design, "earth_surface", "leo", &probe.balance) * 0.97;
    let pct = (1..60).find(|&pct| {
        let mut rng = rand::SeedableRng::seed_from_u64(1);
        let sim = crate::launch::simulate_launch(&design, "leo", payload, &[], &[degrade(pct)], &mut rng, &probe.balance);
        matches!(sim.outcome, LaunchOutcome::PartialFailure { .. })
            && crate::flight::plan_mission_route(&sim.degraded_design, payload, "earth_surface", &mission).is_none()
    }).expect("some degradation is partial on the pad and unroutable for the planner");

    let mut gs = GameState::new("Test".into(), 1);
    let item = shelve_rocket(&mut gs, vec![degrade(pct)]);
    let (_, record) = gs.launch_rocket(item, "leo", vec![Payload::TestMass { mass_kg: payload }], false).expect("launched");
    assert!(record.is_none(), "a partial failure flies: {record:?}");
    let flight = gs.active_flights.last().expect("a flight");
    assert!(flight.launch_partial.is_some(), "judged partial on the pad");
    assert!(!flight.route.is_empty(), "it flies the legs it was judged on");
    assert_eq!(flight.route.last().unwrap().to.name(), "leo");

    let mut all_events = Vec::new();
    for _ in 0..30 {
        all_events.extend(gs.advance_day());
        if gs.active_flights.is_empty() {
            break;
        }
    }
    assert!(gs.active_flights.is_empty(), "the flight ended");
    // Either it fell short on the ascent and was lost, or the burn
    // carried it to orbit; it did not arrive on the pad.
    let arrived_at: Vec<&String> = all_events.iter().filter_map(|e| match e {
        GameEvent::FlightArrived { destination, .. } => Some(destination),
        _ => None,
    }).collect();
    let last = gs.player_company.launch_history.last().expect("a record");
    match &last.outcome {
        LaunchOutcome::Failure { reason } => {
            assert!(reason.starts_with("Fell short of orbit"), "{reason}");
            assert!(arrived_at.is_empty(), "{arrived_at:?}");
        }
        LaunchOutcome::PartialFailure { .. } => {
            assert_eq!(arrived_at, vec![&crate::contract::destination_display_name("leo").to_string()]);
        }
        other => panic!("{other:?}"),
    }
}

/// 30_ANIMATIONS.md §6: a launch leaves a scene with every step it
/// reached and its faults, counts towards its design's being routine
/// when nothing went wrong, and the next day starts with none.
#[test]
fn a_launch_leaves_a_scene_and_counts_when_it_is_clean() {
    use crate::flaw::{FlawConsequence, FlawPhase};
    use crate::launch::FlightEvent;
    let fly = |flaws: Vec<crate::flaw::Flaw>, runs: u32| {
        let mut gs = GameState::new("Test".into(), 1);
        let item = shelve_rocket(&mut gs, flaws);
        gs.player_company.rocket_projects[0].clean_runs.launches = runs;
        gs.launch_rocket(item, "leo", vec![Payload::TestMass { mass_kg: 1_000.0 }], false).expect("launched");
        gs
    };
    let runs = |gs: &GameState| gs.player_company.rocket_projects[0].clean_runs.launches;

    let mut gs = fly(Vec::new(), 0);
    let scene = &gs.scenes[0];
    let design = &gs.player_company.rocket_projects[0].design;
    for (shapes, stages) in scene.stack.groups.iter().zip(&design.stage_groups) {
        let (d, l) = (shapes[0].diameter_m, shapes[0].length_m);
        assert_eq!((d, shapes[0].engines), (stages[0].body_diameter_m(&gs.balance.bodies), stages[0].engine_count));
        assert!((l / d - gs.balance.bodies.tank_fineness).abs() < 1e-9);
    }
    assert_eq!(scene.stack.groups.len(), design.stage_groups.len());
    assert!(scene.full && !scene.trouble() && scene.record.is_none() && scene.unreached.is_empty());
    assert_eq!(scene.steps[..2].iter().map(|s| s.event).collect::<Vec<_>>(), [FlightEvent::Ignition { group: 0 }, FlightEvent::MaxQ]);
    assert_eq!(runs(&gs), 1);
    gs.advance_day();
    assert!(!gs.scenes.iter().any(|s| s.kind == crate::scene::SceneKind::Launch));

    let gs = fly(Vec::new(), 3);
    assert!(!gs.scenes[0].full, "routine");
    assert_eq!(runs(&gs), 3);

    let gs = fly(vec![certain_flaw(1, FlawPhase::MaxQ, 0, FlawConsequence::PerformanceDegradation(0.001))], 3);
    assert!(gs.scenes[0].full && gs.scenes[0].trouble(), "a fault is shown in full");
    assert_eq!(gs.scenes[0].steps[1].faults.len(), 1);
    assert_eq!(runs(&gs), 3, "and it stays routine");

    let gs = fly(vec![certain_flaw(1, FlawPhase::MaxQ, 0, FlawConsequence::StageLoss)], 1);
    let scene = &gs.scenes[0];
    assert_eq!((scene.steps.len(), scene.unreached.first()), (2, Some(&FlightEvent::Burn { group: 0 })));
    assert!(scene.record.is_some());
    assert_eq!(runs(&gs), 1);

    let gs = fly(vec![certain_flaw(1, FlawPhase::Ignition, 0, FlawConsequence::PadAbort { delay_days: 5 })], 0);
    assert!(matches!(gs.scenes[0].ending, crate::scene::SceneEnding::Held(_)), "{:?}", gs.scenes[0].ending);
    assert_eq!(runs(&gs), 0);
}

/// A change that can bring new flaws costs a design one of its clean
/// runs, and hardware new to it starts that kind over
/// (30_ANIMATIONS.md §6.2).
#[test]
fn risky_changes_cost_a_clean_run() {
    use crate::engine_project::{EngineImprovementKind, UprateKind};
    use crate::project::{DesignStatus, Improvement, ImprovementId};
    let mut gs = GameState::new("Test".into(), 1);
    shelve_rocket(&mut gs, Vec::new());
    let id = RocketProjectId(1);
    let full = crate::scene::CleanRuns { launches: 3, booster_returns: 3, landings: 3, dockings: 3, burns: 3, deploys: 3 };
    gs.player_company.rocket_projects[0].status = DesignStatus::Testing { work_completed: 0.0 };
    gs.player_company.rocket_projects[0].clean_runs = full.clone();
    let mut groups = gs.player_company.rocket_projects[0].design.stage_groups.clone();
    groups[0][0].propellant_mass_kg += 5_000.0;
    groups[2][0].legs = Some(crate::stage::Legs { mass_kg: 20.0 });
    gs.apply_rocket_modification(id, groups).expect("modified");
    let runs = &gs.player_company.rocket_projects[0].clean_runs;
    assert_eq!((runs.launches, runs.burns, runs.landings), (2, 2, 0));

    // An uprate on one of its engines, through the day's research.
    gs.player_company.rocket_projects[0].clean_runs = full;
    let engine = &mut gs.player_company.engine_projects[0];
    let uprate = |id: u64, flaw_rolls| Improvement {
        id: ImprovementId(id), description: "Uprate".into(), actualized: false, accepted: true,
        kind: EngineImprovementKind::Uprate { kind: UprateKind::Production, magnitude: 1.3, flaw_rolls, flaw_chance: 0.0 },
    };
    engine.improvements = vec![uprate(1, 2), uprate(2, 0)];
    engine.status = DesignStatus::Testing { work_completed: 0.0 };
    engine.teams_assigned = 5;
    assert!(engine.start_revision());
    for _ in 0..400 {
        gs.advance_day();
        if gs.player_company.engine_projects[0].improvements.iter().all(|i| i.actualized) { break; }
    }
    assert!(gs.player_company.engine_projects[0].improvements.iter().all(|i| i.actualized), "the revision ends");
    assert_eq!(gs.player_company.rocket_projects[0].clean_runs.launches, 2, "one of the two was risky");
}

/// A stage destroyed on the climb is the end of the launch, however much
/// delta-v the stages above it have: judged on that alone, a second stage
/// blowing up under a third with enough to spare used to be a success.
#[test]
fn a_stage_destroyed_on_the_climb_loses_the_vehicle() {
    use crate::flaw::{FlawConsequence, FlawPhase};
    use crate::launch::LaunchOutcome;
    for (phase, group) in [
        (FlawPhase::Ignition, 0), (FlawPhase::MaxQ, 0), (FlawPhase::Burn, 0), (FlawPhase::Separation, 0),
        (FlawPhase::Ignition, 1), (FlawPhase::Burn, 1), (FlawPhase::Burn, 2),
    ] {
        let mut gs = GameState::new("Test".into(), 1);
        let item = shelve_rocket(&mut gs, vec![certain_flaw(1, phase, group, FlawConsequence::StageLoss)]);
        let (_, record) = gs.launch_rocket(item, "leo", vec![Payload::TestMass { mass_kg: 1_000.0 }], false).expect("launched");
        let outcome = record.unwrap_or_else(|| panic!("{phase:?} S{} flew on", group + 1)).outcome;
        assert!(matches!(&outcome, LaunchOutcome::Failure { reason } if reason == "certain flaw 1"), "{phase:?} S{}: {outcome:?}", group + 1);
        assert!(gs.active_flights.is_empty());
    }
}

/// 30_ANIMATIONS.md §4: a stage that first fires on a later leg and a
/// payload let go are shown while they are new to the design or go
/// wrong, and not at all once they are routine.
#[test]
fn burns_on_the_way_and_deploys_are_shown_until_they_are_routine() {
    use crate::flaw::{FlawConsequence, FlawPhase};
    use crate::launch::FlightEvent;
    use crate::scene::{Scene, SceneEnding, SceneKind};
    // Up to orbit with a satellite, and on from there on what is left.
    let fly = |flaws: Vec<crate::flaw::Flaw>, runs: u32, kg: f64, to: &str| -> (GameState, Vec<Scene>) {
        let mut gs = GameState::new("Test".into(), 1);
        let item = shelve_rocket(&mut gs, flaws);
        let clean = &mut gs.player_company.rocket_projects[0].clean_runs;
        (clean.burns, clean.deploys) = (runs, runs);
        gs.launch_rocket(item, "leo", vec![Payload::TestMass { mass_kg: kg }], true).expect("launched");
        let mut seen = Vec::new();
        for on in [false, true] {
            if on {
                gs.fly_spacecraft(0, to);
                assert_eq!(gs.active_flights.len(), 1, "it can get there");
            }
            for _ in 0..60 {
                gs.advance_day();
                seen.extend(gs.scenes.iter().cloned());
                if gs.active_flights.is_empty() {
                    break;
                }
            }
        }
        (gs, seen)
    };
    let runs = |gs: &GameState| (gs.player_company.rocket_projects[0].clean_runs.burns, gs.player_company.rocket_projects[0].clean_runs.deploys);
    let (gs, seen) = fly(Vec::new(), 0, 100.0, "gto");
    let [deploy, burn] = &seen[..] else { panic!("{seen:?}") };
    assert!(matches!(&deploy.kind, SceneKind::Deploy { parcels, .. } if parcels.len() == 1 && parcels[0].panels), "{:?}", deploy.kind);
    assert!(matches!(burn.kind, SceneKind::Burn { from } if from.name() == "leo"), "{:?}", burn.kind);
    assert_eq!(burn.steps.last().map(|s| s.event), Some(FlightEvent::Burn { group: 2 }));
    assert!(!burn.stack.groups[1].is_empty(), "the stage it drops on the way is on it: {:?}", burn.stack);
    assert!(burn.ending == SceneEnding::Good("Burn complete".into()) && burn.unreached.is_empty());
    assert_eq!(runs(&gs), (1, 1));

    let (gs, seen) = fly(Vec::new(), 3, 100.0, "gto");
    assert!(seen.is_empty(), "routine: {seen:?}");
    assert_eq!(runs(&gs), (3, 3));
    let (gs, seen) = fly(Vec::new(), 0, 0.0, "gto");
    assert!(seen.len() == 1 && runs(&gs) == (1, 0), "nothing aboard to let go: {seen:?}");

    // One that blows up is shown however routine, and ends there.
    let (gs, seen) = fly(vec![certain_flaw(1, FlawPhase::Burn, 2, FlawConsequence::StageLoss)], 3, 100.0, "gto");
    let [burn] = &seen[..] else { panic!("{seen:?}") };
    assert!(burn.full && matches!(burn.ending, SceneEnding::Lost(_)));
    assert_eq!(burn.steps.last().map(|s| (s.event, s.faults.len())), Some((FlightEvent::Burn { group: 2 }, 1)));
    assert_eq!(runs(&gs), (3, 3));
}

/// A stage let go to keep the lights on is shown with it still on, and
/// when the lights go out all the same it says so.
#[test]
fn a_stage_let_go_for_power_is_shown() {
    use crate::launch::FlightEvent;
    use crate::scene::{SceneEnding, SceneKind};
    let mut gs = GameState::new("Test".into(), 1);
    let item = shelve_rocket(&mut gs, Vec::new());
    gs.launch_rocket(item, "lunar_orbit", vec![Payload::TestMass { mass_kg: 100.0 }], false).expect("launched");
    for _ in 0..60 {
        gs.advance_day();
        if gs.active_flights.is_empty() {
            break;
        }
    }
    let [scene] = &gs.scenes[..] else { panic!("{:?}", gs.scenes) };
    assert!(matches!(scene.kind, SceneKind::Burn { .. }));
    assert_eq!(scene.steps.iter().map(|s| s.event).collect::<Vec<_>>(), [FlightEvent::Separation { group: 1 }]);
    assert!(!scene.stack.groups[1].is_empty(), "what it drops is still on it: {:?}", scene.stack);
    assert!(matches!(&scene.ending, SceneEnding::Hurt(why) if why.contains("battery exhausted")), "{:?}", scene.ending);
    assert_eq!(gs.player_company.rocket_projects[0].clean_runs.burns, 0);
}

/// A craft whose only engine died on the way is still drawn as large as
/// it was built, with no engine.
#[test]
fn a_dead_stage_keeps_its_size_in_the_scenes() {
    use crate::flaw::{FlawConsequence, FlawPhase};
    use crate::scene::{SceneKind, Stack};
    let mut gs = GameState::new("Test".into(), 1);
    let item = shelve_rocket(&mut gs, vec![certain_flaw(1, FlawPhase::Burn, 1, FlawConsequence::EngineLoss)]);
    let whole = Stack::of(&gs.player_company.rocket_projects[0].design, &gs.balance.bodies);
    gs.launch_rocket(item, "leo", vec![Payload::TestMass { mass_kg: 1.0 }], true);
    for _ in 0..60 {
        gs.advance_day();
        if gs.active_flights.is_empty() {
            break;
        }
    }
    let dead = gs.scenes.iter().find(|s| matches!(s.kind, SceneKind::Deploy { .. })).expect("it got there").stack.groups[1][0].clone();
    assert_eq!((dead.diameter_m, dead.engines), (whole.groups[1][0].diameter_m, 0));
}

/// A craft that flies on from orbit does not separate a second time from
/// a stage it left behind on the way up, nor lose a payload it does not
/// have.
#[test]
fn what_is_gone_cannot_go_wrong_again() {
    use crate::flaw::{FlawConsequence, FlawPhase};
    use crate::launch::FlightEvent;
    use crate::scene::SceneKind;
    let mut gs = GameState::new("Test".into(), 1);
    let item = shelve_rocket(&mut gs, Vec::new());
    gs.launch_rocket(item, "leo", vec![Payload::TestMass { mass_kg: 100.0 }], true).expect("launched");
    let settle = |gs: &mut GameState| for _ in 0..60 {
        gs.advance_day();
        if gs.active_flights.is_empty() {
            break;
        }
    };
    settle(&mut gs);
    gs.spacecraft[0].rocket_flaws = vec![
        certain_flaw(1, FlawPhase::Separation, 0, FlawConsequence::StageLoss),
        certain_flaw(2, FlawPhase::PayloadDeploy, 2, FlawConsequence::PayloadLoss),
    ];
    gs.fly_spacecraft(0, "gto");
    settle(&mut gs);
    let last = gs.player_company.launch_history.last().unwrap();
    assert_eq!(last.destination, "gto");
    assert!(matches!(last.outcome, crate::launch::LaunchOutcome::Success), "{:?}", last.outcome);
    assert!(last.flaws_activated.is_empty(), "{:?}", last.flaws_activated);
    let burn = gs.scenes.iter().find(|s| matches!(s.kind, SceneKind::Burn { .. })).expect("a burn");
    assert_eq!(burn.steps.iter().map(|s| s.event).collect::<Vec<_>>(), [
        FlightEvent::Ignition { group: 1 }, FlightEvent::Burn { group: 1 },
        FlightEvent::Separation { group: 1 }, FlightEvent::Ignition { group: 2 }, FlightEvent::Burn { group: 2 },
    ]);
}

/// What is still under a capsule when it comes home separates before the
/// air (25_2_EDL_CORE.md §2.3), once, and that can go wrong too.
#[test]
fn a_stage_dropped_before_the_air_rolls_its_separation() {
    use crate::flaw::{FlawConsequence, FlawPhase};
    use crate::launch::{FlightEvent, LandingOutcome};
    use crate::scene::{Scene, SceneEnding, SceneKind};
    let fly = |flaws: Vec<crate::flaw::Flaw>| -> (GameState, Vec<Scene>) {
        let mut gs = GameState::new("Test".into(), 1);
        let item = shelve_capsule(&mut gs);
        gs.launch_rocket(item, "leo", vec![Payload::TestMass { mass_kg: 10.0 }], true).expect("launched");
        let mut seen = Vec::new();
        for home in [false, true] {
            if home {
                let sc = &mut gs.spacecraft[0];
                assert!(sc.rocket.attached_stages_in(&sc.design, 1).next().is_some(), "the second stage came along");
                sc.rocket_flaws = flaws.clone();
                seen.clear();
                gs.fly_spacecraft(0, "earth_surface");
                assert_eq!(gs.active_flights.len(), 1);
            }
            for _ in 0..60 {
                gs.advance_day();
                seen.extend(gs.scenes.iter().cloned());
                if gs.active_flights.is_empty() {
                    break;
                }
            }
        }
        (gs, seen)
    };
    let separations = |seen: &[Scene]| seen.iter().filter(|s| matches!(s.kind, SceneKind::Burn { .. }))
        .flat_map(|s| &s.steps).filter(|s| s.event == (FlightEvent::Separation { group: 1 })).count();

    let (gs, seen) = fly(Vec::new());
    assert_eq!(separations(&seen), 1);
    let [.., drop, land] = &seen[..] else { panic!("{seen:?}") };
    assert!(!drop.stack.groups[1].is_empty() && drop.ending == SceneEnding::Good("Stage let go".into()), "{drop:?}");
    assert!(matches!(land.kind, SceneKind::Landing(_)) && land.stack.groups[1].is_empty(), "the capsule alone: {land:?}");
    assert_eq!(gs.player_company.landing_history.last().unwrap().outcome, LandingOutcome::Landed);

    let (gs, seen) = fly(vec![certain_flaw(1, FlawPhase::Separation, 1, FlawConsequence::StageLoss)]);
    assert_eq!(separations(&seen), 1);
    assert!(matches!(&seen.last().unwrap().ending, SceneEnding::Lost(_)), "{seen:?}");
    assert!(gs.player_company.landing_history.is_empty() && gs.spacecraft.is_empty(), "it never reached the air");
    assert!(matches!(gs.player_company.launch_history.last().unwrap().outcome, crate::launch::LaunchOutcome::Failure { .. }));
}

/// Vacuum engines under it and nothing to come down through air with make
/// a vehicle vacuum only, whatever its thrust, and it is drawn squat at
/// the volume it has; its size for everything else is what it was.
#[test]
fn a_vacuum_only_vehicle_is_drawn_squat() {
    use crate::scene::Stack;
    use crate::stage::{EntryRating, HeatShield, Recovery, RecoveryKind};
    let bodies = crate::balance_config::BalanceConfig::default().bodies;
    let (mut design, _) = make_three_stage_design();
    for (group, sea_level) in [(0, true), (1, false), (2, false)] {
        for stage in &mut design.stage_groups[group] {
            stage.engine.propulsion = crate::engine::Propulsion::nozzle(5.0e6, if sea_level { 15.0 } else { 100.0 }, 1.2, sea_level);
        }
    }
    assert!(!design.is_vacuum_only(), "a launcher, whatever its upper stages have");
    assert!(Stack::of(&design, &bodies).groups.iter().flatten().all(|s| !s.vacuum));

    design.stage_groups.remove(0);
    assert!(design.is_vacuum_only());
    let stack = Stack::of(&design, &bodies);
    for (shape, stage) in stack.groups.iter().flatten().zip(design.stage_groups.iter().flatten()) {
        let volume = |d: f64, l: f64| d * d * l;
        let (d, l) = (stage.body_diameter_m(&bodies), stage.body_length_m(&bodies));
        assert!(shape.vacuum && shape.diameter_m > 1.5 * d);
        assert!((volume(shape.diameter_m, shape.length_m) / volume(d, l) - 1.0).abs() < 1e-9);
    }

    let mut shielded = design.clone();
    shielded.stage_groups[1][0].heat_shield = Some(HeatShield { rating: EntryRating::LeoReturn, areal_density_kg_m2: 0.0, mass_kg: 0.0, rated_heat_j_m2: 0.0 });
    assert!(!shielded.is_vacuum_only(), "home from Mars behind a shield");
    design.stage_groups[1][0].recovery = Some(Recovery { kind: RecoveryKind::Parachutes, rated_mass_kg: 0.0, mass_kg: 0.0, drag_area_m2: 0.0 });
    assert!(!design.is_vacuum_only());
}
