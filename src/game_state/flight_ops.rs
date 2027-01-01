//! Launch and flight operations: manifest assembly, launches,
//! in-transit flight advancement, and parked-spacecraft ops
//! (fly / dock / undock).


use crate::engine_project::EngineSource;
use crate::flight::{Flight, FlightStatus, Payload};
use crate::contract::Mission;
use crate::event::{GameEvent, ProjectEvent};
use crate::project::ProjectKind;
use crate::flaw::FoundBy;
use crate::scene::{CleanRuns, Parcel, Scene, SceneEnding, SceneKind, SceneRecord, Stack, WayDown};
use crate::launch::{self, FlawOwner, FlawRoll, FlawTables, LandingOutcome, LandingRecord, LaunchRecord, LaunchOutcome};

use super::*;
use crate::contract::ContractId;
use crate::flight::{contracts_aboard, unload_contract};

/// How a contract's cargo reached its destination, which is what the
/// customer pays on.
enum Handover {
    /// Where it was wanted: the whole price.
    Whole,
    /// By a flight that came up short: `partial_payment_fraction`.
    Partial,
    /// Wrecked on the way out of the vehicle: the contract is forfeit.
    Lost,
}

/// What a launch that was attempted leaves: its events, and a record
/// when it is already over (a scrub or a loss).
pub type Launched = (Vec<GameEvent>, Option<LaunchRecord>);

impl GameState {
    /// Assemble a launch manifest from contract picks and spacecraft
    /// inventory items: resolves the shared destination (all picked
    /// contracts must agree; defaults to LEO with no contract picks),
    /// builds `ContractDelivery` payloads, and takes each picked
    /// inventory rocket, instantiating it as a `Spacecraft` payload
    /// deployed at the destination. Validates everything before
    /// consuming inventory, so on error nothing is taken. An empty
    /// manifest becomes a zero-mass test launch.
    ///
    /// `contract_indices` index into `player_company.active_contracts`.
    pub fn build_launch_payloads(
        &mut self,
        contract_indices: &[usize],
        spacecraft_item_ids: &[crate::manufacturing::InventoryItemId],
    ) -> Result<(Mission, Vec<Payload>), ManifestError> {
        // The mission — destination, and for a return the stop and its
        // dwell — must agree across picked contracts.
        let mut mission: Option<Mission> = None;
        for &i in contract_indices {
            let m = self.player_company.active_contracts[i].mission();
            match &mission {
                None => mission = Some(m),
                Some(d) if *d == m => {}
                Some(d) => {
                    return Err(ManifestError::ConflictingDestinations {
                        first: d.describe(),
                        second: m.describe(),
                    });
                }
            }
        }
        let mission = mission.unwrap_or_else(|| Mission::to("leo"));
        let destination = mission.destination.clone();

        if let Some(c) = contract_indices.iter().map(|&i| &self.player_company.active_contracts[i]).find(|c| c.collect.is_some()) {
            return Err(ManifestError::NothingToLaunch { contract: c.name.clone() });
        }
        let spoken_for = self.contracts_spoken_for();
        if let Some(c) = contract_indices.iter().map(|&i| &self.player_company.active_contracts[i]).find(|c| spoken_for.contains(&c.id)) {
            return Err(ManifestError::ContractSpokenFor { contract: c.name.clone() });
        }

        // Validate spacecraft picks before consuming any inventory.
        for &item_id in spacecraft_item_ids {
            let inv = self.player_company.manufacturing.inventory.rockets.iter()
                .find(|r| r.item_id == item_id)
                .ok_or(ManifestError::SpacecraftMissing)?;
            if !self.player_company.rocket_projects.iter()
                .any(|rp| rp.project_id == inv.rocket_project_id)
            {
                return Err(ManifestError::PayloadProjectMissing);
            }
        }

        let mut payloads: Vec<Payload> = Vec::new();
        for &i in contract_indices {
            let c = &self.player_company.active_contracts[i];
            payloads.push(Payload::ContractDelivery {
                contract_id: c.id,
                payload_kg: c.payload_kg,
            });
        }

        // Take picked inventory rockets and pack them as Spacecraft
        // payloads with full propellant. Nested payload mass is 0 (no
        // recursive picking yet).
        for &item_id in spacecraft_item_ids {
            let inv_rocket = self.player_company.manufacturing.inventory
                .take_rocket(item_id)
                .expect("validated above");
            let design = self.player_company.rocket_projects.iter()
                .find(|rp| rp.project_id == inv_rocket.rocket_project_id)
                .expect("validated above")
                .design.clone();
            let rocket_id = self.next_rocket_id.mint();
            let rocket = inv_rocket.instantiate(&design, rocket_id, 0.0);
            payloads.push(Payload::Spacecraft {
                deploy_at: Some(destination.clone()),
                design,
                rocket,
                nested_payloads: vec![],
                rocket_project_id: inv_rocket.rocket_project_id,
                name: inv_rocket.rocket_name.clone(),
                rocket_flaws: inv_rocket.rocket_flaws.clone(),
                stage_engine_flaws: inv_rocket.stage_engine_flaws.clone(),
            });
        }

        if payloads.is_empty() {
            payloads.push(Payload::TestMass { mass_kg: 0.0 });
        }

        Ok((mission, payloads))
    }

    /// Pack a manifest and launch it. What was packed goes back on the
    /// shelf as it was when nothing leaves the pad: a scrub, or a launch
    /// that is refused (`Ok(None)`).
    pub fn launch_manifest(
        &mut self,
        rocket_item_id: crate::manufacturing::InventoryItemId,
        contract_indices: &[usize],
        spacecraft_item_ids: &[crate::manufacturing::InventoryItemId],
        persist: bool,
    ) -> Result<Option<Launched>, ManifestError> {
        let packed: Vec<_> = self.player_company.manufacturing.inventory.rockets.iter()
            .filter(|r| spacecraft_item_ids.contains(&r.item_id)).cloned().collect();
        let (mission, payloads) = self.build_launch_payloads(contract_indices, spacecraft_item_ids)?;
        let launched = self.launch_mission(rocket_item_id, &mission, payloads, persist);
        let stayed = match &launched {
            None => true,
            Some((_, record)) => record.as_ref().is_some_and(|r| matches!(r.outcome, LaunchOutcome::Scrubbed { .. })),
        };
        if stayed {
            self.player_company.manufacturing.inventory.rockets.extend(packed);
        }
        Ok(launched)
    }

    /// Launch a rocket carrying a manifest of payloads.
    /// `rocket_item_id` identifies the InventoryRocket to use as the carrier.
    /// `payloads` is the full manifest — any combination of contract
    /// deliveries, test masses, and nested Spacecraft. The caller is
    /// responsible for already having taken any nested-rocket inventory
    /// items out of inventory and packed them into Spacecraft payloads.
    /// Returns events; on catastrophic failure, also a LaunchRecord. On
    /// success/partial success, the rocket enters transit and resolves on
    /// arrival.
    pub fn launch_rocket(
        &mut self,
        rocket_item_id: crate::manufacturing::InventoryItemId,
        destination: &str,
        payloads: Vec<Payload>,
        persist: bool,
    ) -> Option<Launched> {
        self.launch_mission(rocket_item_id, &Mission::to(destination), payloads, persist)
    }

    /// `launch_rocket` for a whole mission: a return flies out, holds,
    /// and comes home on one route (25_2_EDL_CORE.md §2.4).
    pub fn launch_mission(
        &mut self,
        rocket_item_id: crate::manufacturing::InventoryItemId,
        mission: &Mission,
        payloads: Vec<Payload>,
        persist: bool,
    ) -> Option<Launched> {
        let destination = mission.destination.as_str();
        let total_payload_kg: f64 = payloads.iter().map(|p| p.mass_kg()).sum();

        // A vehicle standing down after a pad abort cannot launch yet,
        // nor a downrange flyback without a ship to land on.
        if self.rocket_grounded_until(rocket_item_id).is_some() || self.launch_blocker(rocket_item_id).is_some() {
            return None;
        }

        // Take the rocket from inventory
        let mut inv_rocket = self.player_company.manufacturing.inventory.take_rocket(rocket_item_id)?;

        // Find the rocket project for this rocket
        let rp = self.player_company.rocket_projects.iter()
            .find(|rp| rp.project_id == inv_rocket.rocket_project_id)?;

        // The vehicle flies with the flaws it was built with — the
        // inventory item's snapshots, not the projects as they are now.
        let rocket_flaws = &inv_rocket.rocket_flaws;
        let flight_rocket_flaws = inv_rocket.rocket_flaws.clone();
        let flight_engine_flaws = inv_rocket.stage_engine_flaws.clone();
        let rp_design_for_review = rp.design.clone();

        // Simulate flaw activation at launch
        let sim = launch::simulate_launch_mission(
            &rp.design,
            mission,
            total_payload_kg,
            &inv_rocket.stage_engine_flaws,
            rocket_flaws,
            &mut self.seed.contingent_rng,
            &self.balance,
        );

        let mut events = Vec::new();

        // Mark what fired as discovered on the projects that own it.
        let discoveries = FlawDiscoveries {
            engines: sim.engine_discoveries.clone(),
            rockets: sim.rocket_flaw_discoveries.iter()
                .map(|&id| (inv_rocket.rocket_project_id, id))
                .collect(),
            reactors: Vec::new(),
        };
        let mut discovered = Vec::new();
        self.apply_flaw_discoveries(discoveries, &mut discovered);

        // Scrubbed at first ignition: the flaw is found (above), the
        // vehicle goes back on the shelf grounded for the stand-down,
        // nothing flew. The record carries the scrub so the popup and
        // the launch history show it.
        if let LaunchOutcome::Scrubbed { reason, delay_days } = &sim.outcome {
            self.emit_all(&mut events, discovered);
            let until = self.date.add_days(*delay_days);
            let mut grounded = inv_rocket;
            grounded.grounded_until = Some(until);
            let rocket_name = grounded.rocket_name.clone();
            let rocket_project_id = grounded.rocket_project_id;
            self.player_company.manufacturing.inventory.rockets.push(grounded);
            // The ascent's hardware was lit, so review what it reached.
            self.open_flight_reviews(
                rocket_project_id, &rocket_name, &rp_design_for_review, &sim.events_reached, 0, &mut events,
            );
            self.show_launch(rocket_project_id, &rocket_name, destination, &rp_design_for_review, &sim);
            self.emit(&mut events, GameEvent::LaunchScrubbed {
                rocket_name: rocket_name.clone(), reason: reason.clone(), delay_days: *delay_days,
            });
            let record = LaunchRecord {
                boosters: Vec::new(),
                launch_date: self.date,
                rocket_name,
                contract_id: None,
                destination: destination.to_string(),
                payload_kg: total_payload_kg,
                outcome: sim.outcome.clone(),
                flaws_activated: sim.flaws_activated,
            };
            self.set_scene_record(&record);
            self.speed = GameSpeed::Paused;
            return Some((events, Some(record)));
        }

        // It leaves the pad: the vehicle and those it carries get their
        // numbers.
        let mut payloads = payloads;
        self.number_vehicle(inv_rocket.rocket_project_id, &mut inv_rocket.rocket_name, &mut payloads);

        self.show_launch(inv_rocket.rocket_project_id, &inv_rocket.rocket_name, destination, &rp_design_for_review, &sim);

        // What bit on the way up and on each booster's way back, by the
        // name it flew under, then what that taught.
        let mut bites = Vec::new();
        push_activation_events(&mut bites, &inv_rocket.rocket_name, &sim.flaws_activated);
        for b in &sim.booster_landings {
            push_activation_events(&mut bites, &format!("{} {}", inv_rocket.rocket_name, b.label), &b.flaws_activated);
        }
        self.emit_all(&mut events, bites);
        self.emit_all(&mut events, discovered);

        // Flight heritage: every player engine design on this rocket has
        // flown once more, whatever the outcome (21_ENGINES.md step 7).
        self.credit_engine_flights(inv_rocket.rocket_project_id);
        // Each flyback booster's way back (25_3_REUSE.md §2.3–2.4):
        // recorded, and the stage back on the shelf if it landed.
        let boosters: Vec<launch::BoosterRecord> = sim.booster_landings.iter()
            .map(|b| launch::BoosterRecord { label: b.label.clone(), outcome: b.outcome.clone(), reserve_kg: Some(b.reserve_kg) })
            .collect();
        for (n, b) in sim.booster_landings.iter().enumerate() {
            // One of a launch's boosters is enough to see in full, unless
            // something goes wrong with another.
            self.show_booster_return(&inv_rocket, &rp_design_for_review, b, n > 0);
            self.booster_came_back(&inv_rocket, &rp_design_for_review, b, &mut events);
        }
        // A vehicle lost on the way up is still a flight: review it now.
        if matches!(sim.outcome, LaunchOutcome::Failure { .. }) {
            self.open_flight_reviews(
                inv_rocket.rocket_project_id, &inv_rocket.rocket_name, &rp_design_for_review,
                &sim.events_reached, 0, &mut events,
            );
        }


        // Update launch tracking
        self.player_company.last_launch_date = Some(self.date);

        // Catastrophic failure at launch — resolve immediately. The carrier
        // and all nested Spacecraft payloads are destroyed (the `payloads`
        // Vec is dropped here — by user spec, nothing returns to inventory).
        // All on-manifest contracts are forfeited.
        if matches!(sim.outcome, LaunchOutcome::Failure { .. }) {
            let mut contract_id_for_record: Option<crate::contract::ContractId> = None;
            let manifest_contract_ids = contracts_aboard(&payloads);
            if let Some(first) = manifest_contract_ids.first() {
                contract_id_for_record = Some(*first);
            }

            let severity = self.manifest_failure_severity(&manifest_contract_ids);
            self.player_company.reputation.on_launch_failure(
                &self.balance.reputation, severity, !manifest_contract_ids.is_empty(),
            );

            for cid in &manifest_contract_ids {
                if let Some(ci) = self.player_company.active_contracts.iter()
                    .position(|c| c.id == *cid)
                {
                    self.player_company.active_contracts.remove(ci);
                }
            }

            let reason = match &sim.outcome {
                LaunchOutcome::Failure { reason } => reason.clone(),
                _ => unreachable!(),
            };
            let evt = GameEvent::LaunchFailure {
                rocket_name: inv_rocket.rocket_name.clone(),
                reason: reason.clone(),
            };
            self.emit(&mut events, evt);

            let record = LaunchRecord {
                boosters,
                launch_date: self.date,
                rocket_name: inv_rocket.rocket_name,
                contract_id: contract_id_for_record,
                destination: destination.to_string(),
                payload_kg: total_payload_kg,
                outcome: sim.outcome,
                flaws_activated: sim.flaws_activated,
            };
            self.player_company.launch_history.push(record.clone());
            self.set_scene_record(&record);
            self.speed = GameSpeed::Paused;
            return Some((events, Some(record)));
        }

        // Success or partial failure — create a flight in transit.
        // Refuse to launch if the active group's engines have no
        // electrical power available at takeoff (e.g. ion stage with no
        // panels). Chemical engines always have nominal thrust regardless.
        // In vacuum terms: the ascent charges the pad's air separately.
        let avail_power_at_takeoff = sim.degraded_design.power_for_engines_w(1.0);
        let first_group_thrust = sim.degraded_design
            .group_effective_thrust_n(0, avail_power_at_takeoff, &crate::engine::ThrustEnvironment::VACUUM_1AU);

        // Build the route on the degraded design, power-aware per leg so
        // burn times reflect each leg's sun-distance (Phase 2b); a return
        // carries its stop and the way home. A vehicle degraded below
        // what the planner can route flies the legs it was judged on and
        // falls short of orbit or strands on them (TODO 2026-11: it used
        // to get no legs, "arrive" on the pad the same day and be paid
        // the partial fraction).
        let route = if first_group_thrust <= 0.0 {
            Vec::new()
        } else {
            crate::flight::plan_mission_route(&sim.degraded_design, total_payload_kg, "earth_surface", mission)
                .map_or(sim.nominal_legs, |r| r.legs)
        };

        let flight_id = self.next_flight_id.mint();

        // Instantiate a Rocket with per-stage propellant tracking
        let rocket_instance_id = self.next_rocket_id.mint();
        let mut rocket_instance = inv_rocket.instantiate(
            &sim.degraded_design, rocket_instance_id, total_payload_kg,
        );
        rocket_instance.extra_draw_w = sim.extra_draw_w;

        let leg_days = route.first().map(|l| l.total_days()).unwrap_or(0);

        let dest_display = crate::contract::destination_display_name(destination);

        let flight = Flight {
            id: flight_id,
            // launch_rocket is the player's pad; competitor flights
            // stay abstract until they get a real launch path.
            company: crate::flight::CompanyRef::Player,
            rocket_name: inv_rocket.rocket_name.clone(),
            rocket_project_id: inv_rocket.rocket_project_id,
            design: sim.degraded_design,
            rocket: rocket_instance,
            payloads,
            current_location: crate::location::LocationId::of("earth_surface"),
            route,
            current_leg: 0,
            leg_days_remaining: leg_days,
            status: FlightStatus::InTransit,
            flaws_activated: sim.flaws_activated,
            launch_date: self.date,
            persist,
            launch_partial: match &sim.outcome {
                LaunchOutcome::PartialFailure { reason } => Some(reason.clone()),
                _ => None,
            },
            flaw_rolled_groups: sim.flaw_rolled_groups,
            rocket_flaws: flight_rocket_flaws,
            events_reached: sim.events_reached,
            stage_engine_flaws: flight_engine_flaws,
            reactor_flaws_rolled: false, landings: Vec::new(), payload_lost: None,
        };

        self.active_flights.push(flight);

        let evt = GameEvent::FlightDeparted {
            rocket_name: inv_rocket.rocket_name,
            destination: dest_display.to_string(),
        };
        self.emit(&mut events, evt);

        self.speed = GameSpeed::Paused;

        Some((events, None))
    }

    /// Put a launch on the list for the screen, and count it towards its
    /// design's being routine (30_ANIMATIONS.md §6).
    fn show_launch(&mut self, project: RocketProjectId, vehicle: &str, destination: &str, design: &RocketDesign, sim: &launch::LaunchSimResult) {
        let clean = matches!(sim.outcome, LaunchOutcome::Success) && sim.flaws_activated.is_empty();
        let full = self.count_run(project, clean, |runs| &mut runs.launches);
        self.scenes.push(Scene::launch(vehicle, destination, Stack::of(design, &self.balance.bodies), sim, full));
    }

    /// The record of the launch just shown.
    fn set_scene_record(&mut self, record: &LaunchRecord) {
        if let Some(scene) = self.scenes.last_mut() {
            scene.record = Some(SceneRecord::Launch(record.clone()));
        }
    }

    /// Process daily flight advancement. Returns events generated.
    pub(super) fn advance_flights(&mut self) -> Vec<GameEvent> {
        let mut events = Vec::new();
        let tables = FlawTables::snapshot(&self.player_company);
        let mut discoveries = FlawDiscoveries::default();
        let mut ended: Vec<(usize, FlightEnd)> = Vec::new();
        let mut scenes: Vec<(RocketProjectId, Scene)> = Vec::new();

        let today = self.date;
        for (i, flight) in self.active_flights.iter_mut().enumerate() {
            if !matches!(flight.status, FlightStatus::InTransit) {
                continue;
            }
            let end = tick_flight(
                flight, &tables, &mut self.seed.contingent_rng, &mut events, &mut discoveries,
                &self.balance, today, &mut scenes,
            );
            if let Some(end) = end {
                ended.push((i, end));
            }
        }

        self.apply_flaw_discoveries(discoveries, &mut events);
        for (project, scene) in scenes {
            self.show_flown(project, scene);
        }

        // Landings made today — at a stop on the way, or the arrival —
        // go into the record; a crash there ends the flight as a landing,
        // not a launch failure.
        let mut crashed_landing: std::collections::HashSet<usize> = std::collections::HashSet::new();
        for (i, flight) in self.active_flights.iter_mut().enumerate() {
            for record in flight.landings.drain(..) {
                let destination = crate::contract::destination_display_name(&record.destination).to_string();
                match &record.outcome {
                    LandingOutcome::Crashed { .. } => {
                        crashed_landing.insert(i);
                        events.push(GameEvent::LandingFailed {
                            rocket_name: record.rocket_name.clone(), destination, reason: record.outcome.summary(),
                        });
                    }
                    _ => events.push(GameEvent::Landed {
                        rocket_name: record.rocket_name.clone(), destination, outcome: record.outcome.summary(),
                    }),
                }
                self.player_company.landing_history.push(record);
            }
        }

        // Resolve arrived / stranded / lost flights. Process in reverse
        // index order so removals don't shift the indices still to remove.
        ended.sort_by_key(|&(i, _)| std::cmp::Reverse(i));
        let mut arrival_discoveries = FlawDiscoveries::default();
        for (i, end) in ended {
            let mut flight = self.active_flights.remove(i);
            let location = crate::contract::destination_display_name(flight.current_location.name())
                .to_string();
            let manifest = contracts_aboard(&flight.payloads);
            // Cargo a mission is still taking somewhere is not deployed
            // here: its deploy flaws roll at the script's `Deliver`.
            let staying = flight.payloads.iter().any(|p| matches!(
                p, Payload::ContractDelivery { contract_id, .. } if self.mission_slot(*contract_id).is_some()
            ));
            // The customer's cargo may already have been wrecked at a
            // touchdown on the way (`come_down`).
            let mut payload_lost: Option<String> = flight.payload_lost.clone();
            // Arriving: the top stage releases the payload, if it has one
            // to release here, and the flaws of that moment roll
            // (22_FLAWS.md §3.3).
            let releases = flight.payloads.iter().any(|p| self.is_let_go(p, flight.current_location.name()));
            if matches!(end, FlightEnd::Arrived) && !flight.design.stage_groups.is_empty() && !staying && releases {
                let going = if payload_lost.is_none() { self.parcels_for_here(&flight) } else { Vec::new() };
                let stack = Stack::in_flight(&flight.design, &flight.rocket, &self.balance.bodies);
                let roll = roll_flight_event(
                    &mut flight, launch::FlightEvent::PayloadDeploy, &mut self.seed.contingent_rng,
                    &mut events, &mut arrival_discoveries,
                );
                if let Some(a) = roll.activations.iter()
                    .find(|a| matches!(a.consequence, crate::flaw::FlawConsequence::PayloadLoss))
                {
                    payload_lost.get_or_insert_with(|| a.flaw_description.clone());
                }
                if !going.is_empty() {
                    self.show_flown(flight.rocket_project_id, Scene::deploy(
                        (&flight.rocket_name, stack), going, flight.current_location, &roll.activations,
                    ));
                }
            }
            // However it ended, the flight exercised what it reached.
            let days = flight.launch_date.days_until(&self.date);
            let (rp_id, name, design, reached) = (
                flight.rocket_project_id, flight.rocket_name.clone(), flight.design.clone(),
                flight.events_reached.clone(),
            );
            self.open_flight_reviews(rp_id, &name, &design, &reached, days, &mut events);
            match end {
                FlightEnd::Arrived => {
                    let arrival_events = self.resolve_arrived_flight(flight, payload_lost);
                    events.extend(arrival_events);
                }
                FlightEnd::Stranded => {
                    events.push(GameEvent::SpacecraftStranded {
                        rocket_name: flight.rocket_name.clone(),
                        location,
                    });
                }
                FlightEnd::Lost => {
                    // Vehicle destroyed mid-flight — the mission (and any
                    // payload) is a total loss, and it dents reputation
                    // like a launch failure.
                    let reason = match &flight.status {
                        FlightStatus::Failed { reason } => reason.clone(),
                        _ => "stage loss".to_string(),
                    };
                    let severity = self.manifest_failure_severity(&manifest);
                    self.player_company.reputation.on_launch_failure(
                        &self.balance.reputation, severity, !manifest.is_empty(),
                    );
                    // A crash on the way down is a landing in the record
                    // (already there); any other loss is a failed launch.
                    if crashed_landing.contains(&i) {
                        continue;
                    }
                    self.player_company.launch_history.push(LaunchRecord {
                        boosters: Vec::new(),
                        launch_date: flight.launch_date,
                        rocket_name: flight.rocket_name.clone(),
                        contract_id: manifest.first().copied(),
                        destination: flight.destination().to_string(),
                        payload_kg: flight.total_payload_kg(),
                        outcome: LaunchOutcome::Failure { reason: reason.clone() },
                        flaws_activated: flight.flaws_activated.clone(),
                    });
                    events.push(GameEvent::SpacecraftLost {
                        rocket_name: flight.rocket_name.clone(),
                        location,
                        reason,
                    });
                }
            }
        }
        self.apply_flaw_discoveries(arrival_discoveries, &mut events);

        events
    }

    /// Mark the flaws that fired today as discovered on the projects
    /// that own them, with a discovery event for each newly revealed
    /// one. Contracted engines' flaws are marked but not announced —
    /// they are someone else's design.
    fn apply_flaw_discoveries(&mut self, discoveries: FlawDiscoveries, events: &mut Vec<GameEvent>) {
        let mut news = Vec::new();
        // By id: a vehicle's snapshot may predate a revision; a flaw the
        // project no longer has was already fixed there.
        for (source, flaw_id) in &discoveries.engines {
            match source {
                EngineSource::PlayerDesign(project_id) => {
                    if let Some(ep) = self.player_company.engine_projects.iter_mut()
                        .find(|ep| ep.project_id == *project_id)
                    {
                        let Some(flaw) = ep.flaws.iter_mut().find(|f| f.id == *flaw_id) else { continue };
                        if !flaw.discovered {
                            flaw.discovered = true;
                            let description = flaw.description.clone();
                            news.push(GameEvent::project(
                                ProjectKind::Engine, ep.design.name.clone(),
                                ProjectEvent::FlawDiscovered { description, found_by: FoundBy::Flight },
                            ));
                        }
                    }
                }
                EngineSource::Contracted(ce_id) => {
                    if let Some(ce) = self.player_company.contracted_engines.iter_mut()
                        .find(|ce| ce.id == *ce_id)
                    {
                        if let Some(flaw) = ce.flaws.iter_mut().find(|f| f.id == *flaw_id) {
                            flaw.discovered = true;
                        }
                    }
                }
            }
        }
        for (project_id, flaw_id) in &discoveries.rockets {
            if let Some(rp) = self.player_company.rocket_projects.iter_mut()
                .find(|rp| rp.project_id == *project_id)
            {
                // By id: the vehicle's snapshot may predate a revision
                // that removed flaws before this one.
                let Some(flaw) = rp.flaws.iter_mut().find(|f| f.id == *flaw_id) else { continue };
                if !flaw.discovered {
                    flaw.discovered = true;
                    let description = flaw.description.clone();
                    news.push(GameEvent::project(
                        ProjectKind::Rocket, rp.design.name.clone(),
                        ProjectEvent::FlawDiscovered {
                            description, found_by: FoundBy::Flight,
                        },
                    ));
                }
            }
        }
        for (reactor_id, flaw_index) in &discoveries.reactors {
            if let Some(rp) = self.player_company.reactor_projects.iter_mut()
                .find(|rp| rp.design.id == *reactor_id)
            {
                if *flaw_index < rp.flaws.len() && !rp.flaws[*flaw_index].discovered {
                    rp.flaws[*flaw_index].discovered = true;
                    news.push(GameEvent::project(
                        ProjectKind::Reactor, rp.design.name.clone(),
                        ProjectEvent::FlawDiscovered {
                            description: rp.flaws[*flaw_index].description.clone(), found_by: FoundBy::Flight,
                        },
                    ));
                }
            }
        }
        events.extend(news);
    }

    /// Resolve a flight that has arrived at its destination.
    /// `payload_lost` is the words of a `PayloadLoss` flaw that fired at
    /// deploy: the vehicle is fine, the payload is gone — contracts on
    /// the manifest fail with the lost-payload reputation hit, nothing
    /// is paid, spacecraft payloads for this stop are destroyed, and the
    /// record reads as a partial failure.
    pub(super) fn resolve_arrived_flight(&mut self, flight: Flight, payload_lost: Option<String>) -> Vec<GameEvent> {
        let mut events = Vec::new();
        let destination = flight.destination().to_string();
        let dest_display = crate::contract::destination_display_name(&destination);
        let total_payload_kg = flight.total_payload_kg();

        let evt = GameEvent::FlightArrived {
            rocket_name: flight.rocket_name.clone(),
            destination: dest_display.to_string(),
        };
        events.push(evt);

        // Determine outcome based on launch sim result (stored in flight)
        let partial_reason = match &payload_lost {
            Some(words) => Some(format!("Payload lost at deploy: {words}")),
            None => flight.launch_partial.clone(),
        };
        let is_partial = partial_reason.is_some();
        let wrecked = flight.payload_lost.is_some();

        let manifest = contracts_aboard(&flight.payloads);
        if let Some(words) = &payload_lost {
            // What rides inside a carried vehicle is not hurt.
            let exposed: Vec<ContractId> = flight.payloads.iter()
                .filter(|p| is_exposed(p, wrecked)).filter_map(|p| p.contract()).collect();
            let severity = self.manifest_failure_severity(&exposed);
            self.player_company.reputation.on_launch_failure(&self.balance.reputation, severity, !exposed.is_empty());
            events.push(GameEvent::PayloadLost { rocket_name: flight.rocket_name.clone(), reason: words.clone() });
        } else if is_partial {
            let severity = self.manifest_failure_severity(&manifest);
            self.player_company.reputation.on_launch_partial_failure(
                &self.balance.reputation, severity,
            );
        } else {
            self.player_company.reputation.on_launch_success(&self.balance.reputation);
        }

        // The customers' cargo first. A mission's stays aboard until its
        // script delivers it, and remembers how this flight went; any
        // other is settled at its own destination and otherwise stays
        // aboard too (28_1_MISSIONS_TAB.md §5.2).
        let mut payloads = flight.payloads;
        let mut contract_id_for_record = None;
        for contract_id in manifest {
            let exposed = payloads.iter().any(|p| p.contract() == Some(contract_id) && is_exposed(p, wrecked));
            let sample = payloads.iter().any(|p| matches!(p, Payload::Cargo { contract: Some(c), .. } if *c == contract_id));
            if sample && exposed {
                // There is more where it came from: the contract stays
                // open to its deadline (28_2_DOCKING_AND_CARGO.md §3.3).
                unload_contract(&mut payloads, contract_id);
                continue;
            }
            let handover = if payload_lost.is_some() && exposed {
                Handover::Lost
            } else if let Some(slot) = self.mission_slot_mut(contract_id) {
                slot.partial = flight.launch_partial.clone();
                continue;
            } else if self.player_company.active_contracts.iter().any(|c| c.id == contract_id && c.destination != destination) {
                continue;
            } else if is_partial && payload_lost.is_none() {
                Handover::Partial
            } else {
                Handover::Whole
            };
            unload_contract(&mut payloads, contract_id);
            contract_id_for_record = Some(contract_id);
            self.settle_contract(contract_id, handover, &mut events);
        }

        // Then each payload. Spacecraft payloads marked for this
        // destination are detached and pushed into the fleet; test
        // masses are discarded; the rest stays aboard.
        let mut deployed_spacecraft: Vec<Payload> = Vec::new();
        let mut remaining_payloads: Vec<Payload> = Vec::new();
        for payload in payloads {
            match payload {
                Payload::TestMass { .. } => {
                    // No payment for test launches.
                }
                // The player's own: broken open at a hard landing, or
                // home, where there is nothing to do with it.
                Payload::Cargo { .. } if wrecked => {}
                Payload::Cargo { contract: None, .. } if destination == "earth_surface" => {}
                Payload::Spacecraft { deploy_at: Some(ref d), .. } if *d == destination => {
                    if payload_lost.is_none() {
                        deployed_spacecraft.push(payload);
                    }
                }
                other => {
                    // Bound for somewhere else, or staying until it is
                    // let go: the carrier keeps it.
                    remaining_payloads.push(other);
                }
            }
        }

        // Generate outcome event
        let outcome = if let Some(reason) = partial_reason {
            let evt = GameEvent::LaunchPartialFailure {
                rocket_name: flight.rocket_name.clone(),
                reason: reason.clone(),
            };
            events.push(evt);
            LaunchOutcome::PartialFailure { reason }
        } else {
            let evt = GameEvent::LaunchSuccess {
                rocket_name: flight.rocket_name.clone(),
                destination: dest_display.to_string(),
            };
            events.push(evt);
            LaunchOutcome::Success
        };

        // Persist as spacecraft if requested. One that is home goes back
        // to the shelf from there, asked for or not (`shelve_landed`).
        let persist = flight.persist || destination == "earth_surface";
        let rocket_instance = flight.rocket;
        let design_clone = flight.design;
        let rocket_name = flight.rocket_name;
        let dest_for_spacecraft = destination.clone();
        let (flight_rocket_flaws, flight_engine_flaws) = (flight.rocket_flaws, flight.stage_engine_flaws);

        let record = LaunchRecord {
            boosters: Vec::new(),
            launch_date: flight.launch_date,
            rocket_name: rocket_name.clone(),
            contract_id: contract_id_for_record,
            destination: destination.clone(),
            payload_kg: total_payload_kg,
            outcome,
            flaws_activated: flight.flaws_activated,
        };
        self.player_company.launch_history.push(record);

        if persist {
            let sc_id = self.next_spacecraft_id.mint();
            self.spacecraft.push(Spacecraft {
                id: sc_id,
                name: rocket_name,
                rocket: rocket_instance,
                design: design_clone,
                location: crate::location::LocationId::of(&dest_for_spacecraft),
                rocket_project_id: flight.rocket_project_id,
                payloads: remaining_payloads,
                rocket_flaws: flight_rocket_flaws,
                stage_engine_flaws: flight_engine_flaws,
            });
        }

        // Detach Spacecraft payloads at this destination into the fleet.
        for payload in deployed_spacecraft {
            if let Payload::Spacecraft {
                design, rocket, nested_payloads, rocket_project_id, name, rocket_flaws, stage_engine_flaws, ..
            } = payload {
                let sc_id = self.next_spacecraft_id.mint();
                let evt = GameEvent::SpacecraftDeployed {
                    spacecraft_name: name.clone(),
                    location: dest_display.to_string(),
                };
                events.push(evt);
                self.spacecraft.push(Spacecraft {
                    id: sc_id,
                    name,
                    rocket,
                    design,
                    location: crate::location::LocationId::of(&destination),
                    rocket_project_id,
                    payloads: nested_payloads,
                    rocket_flaws,
                    stage_engine_flaws,
                });
            }
        }

        events
    }

    /// Settle with the customer: pay what the handover earned and close
    /// the contract. The one place a delivery is paid for. A contract
    /// that has expired on the way is no longer there to settle.
    fn settle_contract(&mut self, contract: ContractId, handover: Handover, events: &mut Vec<GameEvent>) {
        let Some(ci) = self.player_company.active_contracts.iter().position(|c| c.id == contract) else { return };
        let contract = self.player_company.active_contracts.remove(ci);
        let amount = match handover {
            Handover::Whole => contract.payment,
            Handover::Partial => contract.payment * self.balance.flight.partial_payment_fraction,
            Handover::Lost => return,
        };
        self.player_company.credit(amount);
        self.player_company.reputation.on_contract_launch(&self.balance.reputation);
        events.push(GameEvent::PaymentReceived { amount, contract_name: contract.name });
    }

    /// Hand over the cargo of `contract` from a parked spacecraft, in
    /// whose own hold it is (28_1_MISSIONS_TAB.md §5). The deploy flaws
    /// roll now, as they do on a flight that arrives with its cargo to
    /// deliver — but not for cargo collected out there, which is carried
    /// off, not deployed. `partial` says the flight that brought it came
    /// up short.
    pub(super) fn deliver_from_spacecraft(
        &mut self, spacecraft_index: usize, contract: ContractId, partial: bool, events: &mut Vec<GameEvent>,
    ) {
        let event = launch::FlightEvent::PayloadDeploy;
        let mut news = Vec::new();
        let sc = &mut self.spacecraft[spacecraft_index];
        let collected = sc.payloads.iter().any(|p| matches!(p, Payload::Cargo { contract: Some(c), .. } if *c == contract));
        let going: Vec<Parcel> = sc.payloads.iter().filter(|p| p.contract() == Some(contract))
            .filter_map(|p| Parcel::of(p, &self.balance.bodies)).collect();
        unload_contract(&mut sc.payloads, contract);
        if collected {
            self.settle_contract(contract, if partial { Handover::Partial } else { Handover::Whole }, &mut news);
            return self.emit_all(events, news);
        }
        let rockets = launch::rocket_flaw_table(sc.rocket_project_id, &sc.rocket_flaws);
        let engines = launch::engine_flaw_table_from(&sc.stage_engine_flaws);
        let roll = launch::roll_event_flaws(&mut self.seed.contingent_rng, &mut sc.design, event, &engines, &rockets, false);
        sc.rocket.extra_draw_w += roll.extra_draw_w;
        push_activation_events(&mut news, &sc.name, &roll.activations);
        let scene = Scene::deploy(
            (&sc.name, Stack::in_flight(&sc.design, &sc.rocket, &self.balance.bodies)), going, sc.location, &roll.activations,
        );
        // The flight that brought it here has its review open already;
        // the deploy is one more thing that flight showed.
        let (project, exercised) = (sc.rocket_project_id, (event.phase(), event.group(&sc.design)));
        if let Some(rp) = self.player_company.rocket_projects.iter_mut().find(|rp| rp.project_id == project) {
            rp.add_to_flight_review(exercised, &self.balance.flaws);
        }
        self.show_flown(project, scene);
        let mut discoveries = FlawDiscoveries::default();
        discoveries.record(&roll);
        self.apply_flaw_discoveries(discoveries, &mut news);

        let lost = roll.activations.iter().find(|a| matches!(a.consequence, crate::flaw::FlawConsequence::PayloadLoss));
        let handover = if let Some(a) = lost {
            let severity = self.manifest_failure_severity(&[contract]);
            self.player_company.reputation.on_launch_failure(&self.balance.reputation, severity, true);
            news.push(GameEvent::PayloadLost {
                rocket_name: self.spacecraft[spacecraft_index].name.clone(), reason: a.flaw_description.clone(),
            });
            Handover::Lost
        } else if partial {
            Handover::Partial
        } else {
            Handover::Whole
        };
        self.settle_contract(contract, handover, &mut news);
        self.emit_all(events, news);
    }

    /// Send a spacecraft on a new flight to a destination. Any payloads
    /// the spacecraft is still carrying ride along; those whose `deploy_at`
    /// matches the destination will be detached on arrival (via the regular
    /// arrival path).
    pub fn fly_spacecraft(&mut self, spacecraft_index: usize, destination: &str) {
        if spacecraft_index >= self.spacecraft.len() {
            return;
        }
        let mut sc = self.spacecraft.remove(spacecraft_index);
        // Recompute payload mass from current carried payloads (live value
        // may differ from rocket.payload_mass_kg if payloads were detached
        // earlier). Sync the rocket's cached payload mass too so dv math
        // stays correct.
        let payload_mass: f64 = sc.payloads.iter().map(|p| p.mass_kg()).sum();
        sc.rocket.payload_mass_kg = payload_mass;

        // Refuse the flight if the active group's electric engines
        // can't produce thrust at the spacecraft's current location.
        let sun_au_at_takeoff = crate::location::DELTA_V_MAP
            .location(sc.location.name())
            .map_or(1.0, |l| l.sun_distance_au());
        let avail_power = sc.design.power_for_engines_w(sun_au_at_takeoff);
        let first_group_thrust = sc.design
            .group_effective_thrust_n(0, avail_power, &crate::engine::ThrustEnvironment::at_sun(sun_au_at_takeoff));
        if first_group_thrust <= 0.0 {
            self.spacecraft.insert(spacecraft_index, sc);
            return;
        }

        // Planned on the vehicle as it stands, not the design with full
        // tanks: a part-spent craft is not sent where it cannot get to.
        let path = crate::location::DELTA_V_MAP
            .shortest_path_for_rocket_state(
                sc.location.name(), destination, &sc.design, &sc.rocket,
            );
        let route = match path {
            Some((path, _)) => crate::flight::build_route_for_rocket(
                &path, &sc.design, &sc.rocket, payload_mass,
            ),
            None => {
                // No valid path — put the spacecraft back and abort
                self.spacecraft.insert(spacecraft_index, sc);
                return;
            }
        };
        if route.is_empty() {
            self.spacecraft.insert(spacecraft_index, sc);
            return;
        }

        let flight_id = self.next_flight_id.mint();

        let leg_days = route.first().map(|l| l.total_days()).unwrap_or(0);
        let dest_display = crate::contract::destination_display_name(destination);

        let flight = Flight {
            id: flight_id,
            // Spacecraft ops are player-only today.
            company: crate::flight::CompanyRef::Player,
            rocket_name: sc.name.clone(),
            // The spacecraft's own project: what its flaws fire on, where
            // the discoveries land and whose flight review opens. (It
            // used to be a placeholder 0, so a flaw that fired on a flown
            // spacecraft was never found and fired again next time.)
            rocket_project_id: sc.rocket_project_id,
            design: sc.design,
            rocket: sc.rocket,
            payloads: sc.payloads,
            current_location: sc.location,
            route,
            current_leg: 0,
            leg_days_remaining: leg_days,
            status: FlightStatus::InTransit,
            flaws_activated: vec![],
            launch_date: self.date,
            persist: true, // spacecraft flights always persist
            launch_partial: None,
            flaw_rolled_groups: std::collections::HashSet::new(),
            rocket_flaws: sc.rocket_flaws,
            events_reached: Vec::new(),
            stage_engine_flaws: sc.stage_engine_flaws,
            reactor_flaws_rolled: false, landings: Vec::new(), payload_lost: None,
        };

        self.active_flights.push(flight);

        let evt = GameEvent::FlightDeparted {
            rocket_name: sc.name,
            destination: dest_display.to_string(),
        };
        self.log(evt);
    }

    /// Dock spacecraft `small_idx` onto `large_idx`. Both must be at the
    /// same location and refer to different spacecraft. The smaller is
    /// removed from `game.spacecraft` and re-wrapped as a
    /// `Payload::Spacecraft` (with `deploy_at = None`, meaning manual
    /// undock only) on the larger. Both need a docking port, and the
    /// smaller pays for what is wrong with either's
    /// (`roll_rendezvous`). `Err` says why they do not dock.
    pub fn dock_spacecraft(&mut self, small_idx: usize, large_idx: usize) -> Result<(), String> {
        let (Some(small), Some(large)) = (self.spacecraft.get(small_idx), self.spacecraft.get(large_idx)) else {
            return Err("No such spacecraft".into());
        };
        if small_idx == large_idx {
            return Err(format!("{} cannot dock with itself", small.name));
        }
        if small.location != large.location {
            return Err(format!("{} and {} are not in the same place", small.name, large.name));
        }
        if let Some(sc) = [small, large].into_iter().find(|sc| !sc.design.has_docking_port()) {
            return Err(crate::mission::no_port_words(&sc.name));
        }
        let fired = self.roll_rendezvous(small_idx, large_idx);
        self.show_docking(small_idx, large_idx, &fired);
        // Remove the smaller first; if its index was below the larger's,
        // the larger's index has shifted down by one.
        let small = self.spacecraft.remove(small_idx);
        let adjusted_large = if small_idx < large_idx { large_idx - 1 } else { large_idx };
        let location = small.location;
        let small_name = small.name.clone();
        let large_name = self.spacecraft[adjusted_large].name.clone();

        let payload = crate::flight::Payload::Spacecraft {
            deploy_at: None,
            design: small.design,
            rocket: small.rocket,
            nested_payloads: small.payloads,
            rocket_project_id: small.rocket_project_id,
            name: small.name,
            rocket_flaws: small.rocket_flaws,
            stage_engine_flaws: small.stage_engine_flaws,
        };
        self.spacecraft[adjusted_large].payloads.push(payload);

        let evt = GameEvent::SpacecraftDocked {
            small: small_name,
            large: large_name,
            location: crate::contract::destination_display_name(location.name()).to_string(),
        };
        self.log(evt);
        Ok(())
    }

    /// The rendezvous flaws of a docking pair (28_2_DOCKING_AND_CARGO.md
    /// §2): each side's port can make it harder, and the one doing the
    /// docking burns the difference, or whatever it has left. What fired,
    /// each with the name of the craft it fired on.
    fn roll_rendezvous(&mut self, docking: usize, target: usize) -> Vec<launch::FlawActivation> {
        let mut fired = Vec::new();
        let event = launch::FlightEvent::Rendezvous;
        let mut news = Vec::new();
        let mut discoveries = FlawDiscoveries::default();
        let mut extra_dv = 0.0;
        for i in [docking, target] {
            let sc = &mut self.spacecraft[i];
            let rockets = launch::rocket_flaw_table(sc.rocket_project_id, &sc.rocket_flaws);
            let engines = launch::engine_flaw_table_from(&sc.stage_engine_flaws);
            let roll = launch::roll_event_flaws(&mut self.seed.contingent_rng, &mut sc.design, event, &engines, &rockets, false);
            push_activation_events(&mut news, &sc.name, &roll.activations);
            discoveries.record(&roll);
            extra_dv += roll.extra_dv_m_s;
            fired.extend(roll.activations.into_iter().map(|a| launch::FlawActivation { source: format!("{}, {}", sc.name, a.source), ..a }));
            let (project, exercised) = (sc.rocket_project_id, (event.phase(), event.group(&sc.design)));
            if let Some(rp) = self.player_company.rocket_projects.iter_mut().find(|rp| rp.project_id == project) {
                rp.add_to_flight_review(exercised, &self.balance.flaws);
            }
        }
        let sc = &mut self.spacecraft[docking];
        sc.rocket.payload_mass_kg = sc.payloads.iter().map(|p| p.mass_kg()).sum();
        sc.rocket.burn_at_most(&sc.design, extra_dv, sc.location.name());
        self.apply_flaw_discoveries(discoveries, &mut news);
        for event in news {
            self.log(event);
        }
        fired
    }

    /// Put a docking on the list for the screen and count it towards both
    /// designs' being routine (30_ANIMATIONS.md §6): it takes the two of
    /// them, so it is routine when it is for both.
    fn show_docking(&mut self, docking: usize, target: usize, fired: &[launch::FlawActivation]) {
        let (project, other) = (self.spacecraft[docking].rocket_project_id, self.spacecraft[target].rocket_project_id);
        let mut full = self.count_run(project, fired.is_empty(), |runs| &mut runs.dockings);
        if other != project {
            full |= self.count_run(other, fired.is_empty(), |runs| &mut runs.dockings);
        }
        let side = |i: usize| {
            let sc = &self.spacecraft[i];
            let mut stack = Stack::in_flight(&sc.design, &sc.rocket, &self.balance.bodies);
            self.size_as_built(&mut stack, sc.rocket_project_id);
            (sc.name.as_str(), stack)
        };
        let scene = Scene::docking(side(docking), side(target), self.spacecraft[target].location, fired, full);
        self.scenes.push(scene);
    }

    /// Take a spacecraft off the books with everything docked to it, for
    /// nothing (29_SPACECRAFT_UI.md §4). A contract whose cargo was
    /// aboard stays open to its deadline. Its name, or why it stays.
    pub fn remove_spacecraft(&mut self, id: SpacecraftId) -> Result<String, String> {
        let index = self.spacecraft.iter().position(|s| s.id == id).ok_or("No such spacecraft")?;
        let sc = &self.spacecraft[index];
        if let Some(run) = self.vehicle_on_mission(sc.rocket.id).or_else(|| self.mission_aboard(&sc.payloads)) {
            return Err(format!("{} is on a mission: {}", sc.name, run.script.name));
        }
        let sc = self.spacecraft.remove(index);
        self.log(GameEvent::SpacecraftRemoved {
            name: sc.name.clone(), location: sc.location.location().display_name.to_string(),
        });
        Ok(sc.name)
    }

    /// The running mission of something in `payloads`, at any depth.
    fn mission_aboard(&self, payloads: &[Payload]) -> Option<&crate::mission::MissionRun> {
        payloads.iter().find_map(|p| match p {
            Payload::Spacecraft { rocket, nested_payloads, .. } =>
                self.vehicle_on_mission(rocket.id).or_else(|| self.mission_aboard(nested_payloads)),
            _ => None,
        })
    }

    pub fn rename_spacecraft(&mut self, id: SpacecraftId, name: &str) -> Result<(), String> {
        if name.is_empty() {
            return Err("Name cannot be empty".into());
        }
        self.spacecraft.iter_mut().find(|s| s.id == id).ok_or("No such spacecraft")?.name = name.into();
        Ok(())
    }

    /// Undock the `payload_idx`-th payload of `carrier_idx` and add it to
    /// the fleet at the carrier's location. The payload must be a
    /// `Payload::Spacecraft`. Returns true on success.
    pub fn undock_payload(&mut self, carrier_idx: usize, payload_idx: usize) -> bool {
        if carrier_idx >= self.spacecraft.len() { return false; }
        if payload_idx >= self.spacecraft[carrier_idx].payloads.len() { return false; }
        let is_spacecraft = matches!(
            self.spacecraft[carrier_idx].payloads[payload_idx],
            crate::flight::Payload::Spacecraft { .. },
        );
        if !is_spacecraft { return false; }

        let location = self.spacecraft[carrier_idx].location;
        let carrier_name = self.spacecraft[carrier_idx].name.clone();
        let payload = self.spacecraft[carrier_idx].payloads.remove(payload_idx);
        let crate::flight::Payload::Spacecraft {
            design, rocket, nested_payloads, rocket_project_id, name, rocket_flaws, stage_engine_flaws, ..
        } = payload else {
            return false; // unreachable given the matches! above
        };
        let payload_name = name.clone();

        let sc_id = self.next_spacecraft_id.mint();
        self.spacecraft.push(Spacecraft {
            id: sc_id, name, rocket, design,
            location,
            rocket_project_id,
            payloads: nested_payloads,
            rocket_flaws, stage_engine_flaws,
        });

        let evt = GameEvent::SpacecraftUndocked {
            payload: payload_name,
            carrier: carrier_name,
            location: crate::contract::destination_display_name(location.name()).to_string(),
        };
        self.log(evt);
        true
    }
}

/// Whether what went wrong with a flight's payload went wrong with this
/// one: a customer's payload is there to be deployed, while collected
/// cargo is only lost if the landing `wrecked` it.
fn is_exposed(payload: &Payload, wrecked: bool) -> bool {
    match payload {
        Payload::ContractDelivery { .. } => true,
        Payload::Cargo { .. } => wrecked,
        Payload::TestMass { .. } | Payload::Spacecraft { .. } => false,
    }
}

/// A hard landing is hard on everything that came down in it.
fn mark_damaged(rocket: &mut crate::rocket::Rocket, aboard: &mut [Payload]) {
    for state in rocket.stage_states.iter_mut().flatten().filter(|s| s.attached) {
        state.damaged = true;
    }
    for payload in aboard {
        if let Payload::Spacecraft { rocket, nested_payloads, .. } = payload {
            mark_damaged(rocket, nested_payloads);
        }
    }
}

/// What the shelf keeps of a stage that came back.
struct FlownStage {
    build_cost: f64,
    /// This one included.
    flights: u32,
    damaged: bool,
}

// ── Back on Earth ────────────────────────────────────────────────────

impl GameState {
    /// Whatever is down on Earth and on no running mission goes back to
    /// the shelf, as flown stages (29_SPACECRAFT_UI.md §4b). One whose
    /// design is not on the books stays where it is.
    pub(super) fn shelve_landed(&mut self, events: &mut Vec<GameEvent>) {
        let mut i = 0;
        while i < self.spacecraft.len() {
            let sc = &self.spacecraft[i];
            let home = sc.location.name() == "earth_surface"
                && self.vehicle_on_mission(sc.rocket.id).is_none() && self.mission_aboard(&sc.payloads).is_none()
                && self.player_company.rocket_projects.iter().any(|rp| rp.project_id == sc.rocket_project_id);
            if !home {
                i += 1;
                continue;
            }
            let sc = self.spacecraft.remove(i);
            self.take_apart(sc.name, sc.rocket_project_id, &sc.rocket, &sc.stage_engine_flaws, sc.payloads, events);
        }
    }

    /// Shelve the stages a vehicle still has, then those of the vehicles
    /// it carries. Anything else aboard goes with it.
    fn take_apart(
        &mut self, name: String, project: crate::rocket_project::RocketProjectId, rocket: &crate::rocket::Rocket,
        engines: &[crate::manufacturing::StageEngineFlaws], aboard: Vec<Payload>, events: &mut Vec<GameEvent>,
    ) {
        if let Some(rp) = self.player_company.rocket_projects.iter().find(|rp| rp.project_id == project) {
            // For one that launched before its stages' costs were kept.
            let unit_cost = self.unit_cost(rp).0;
            let back: Vec<_> = rocket.stage_states.iter().enumerate()
                .flat_map(|(gi, group)| group.iter().enumerate().map(move |(si, state)| ((gi, si), state)))
                .filter(|(_, state)| state.attached)
                .map(|((gi, si), state)| ((gi, si), FlownStage {
                    build_cost: state.build_cost.unwrap_or_else(|| unit_cost * rp.design.stage_dry_share(gi, si)),
                    flights: state.flights + 1,
                    damaged: state.damaged,
                }))
                .collect();
            let stages = back.len() as u32;
            let damaged = back.iter().any(|(_, s)| s.damaged);
            for (at, stage) in back {
                self.shelve_flown_stage(project, at, engines, stage);
            }
            self.emit(events, GameEvent::VehicleRecovered { name, stages, damaged });
        }
        for payload in aboard {
            if let Payload::Spacecraft { name, rocket_project_id, rocket, stage_engine_flaws, nested_payloads, .. } = payload {
                self.take_apart(name, rocket_project_id, &rocket, &stage_engine_flaws, nested_payloads, events);
            }
        }
    }

    /// Put a stage that flew on the shelf, to be refurbished
    /// (25_3_REUSE.md §2.4).
    fn shelve_flown_stage(
        &mut self, project: crate::rocket_project::RocketProjectId, (group_index, stage_index): (usize, usize),
        engines: &[crate::manufacturing::StageEngineFlaws], stage: FlownStage,
    ) {
        use crate::manufacturing::{InventoryStage, StageCondition};
        let company = &mut self.player_company;
        let Some(rp) = company.rocket_projects.iter_mut().find(|rp| rp.project_id == project) else { return };
        let stage_name = format!("{} {}", rp.design.name, rp.design.stage_label(group_index, stage_index));
        // Counted on the project's stage, where testing looks for a
        // turnaround to find (27_ROCKET_IMPROVEMENTS.md §2.2).
        if let Some(s) = rp.design.stage_groups.get_mut(group_index).and_then(|g| g.get_mut(stage_index)) {
            s.landings += 1;
        }
        let item_id = company.manufacturing.next_inventory_id.mint();
        company.manufacturing.inventory.stages.push(InventoryStage {
            item_id,
            rocket_project_id: project,
            group_index, stage_index, stage_name,
            build_cost: stage.build_cost,
            engine_snapshot: engines.iter().find(|s| s.group_index == group_index && s.stage_index == stage_index).cloned(),
            flights: stage.flights,
            condition: if stage.damaged { StageCondition::Damaged } else { StageCondition::Flown },
        });
    }
}

// ── Parked spacecraft ────────────────────────────────────────────────

impl GameState {
    /// The daily tick for spacecraft sitting at a location: the same
    /// power balance flights run — brownout kills the craft (loss of
    /// attitude/comms, the same lethal outcome as a flight stranding),
    /// and anything aboard is lost with it — then the endurance flaws of
    /// its rocket design roll, as they do in transit.
    ///
    /// No "had charge before" guard on the brownout: a fuel-cell-only
    /// craft never has battery charge yet still dies on the day its
    /// propellant runs out, and removing-on-brownout is self-debouncing
    /// (the spacecraft is gone after one event).
    pub(super) fn tick_parked_spacecraft(&mut self, events: &mut Vec<GameEvent>) {
        let mut browned_out: Vec<usize> = Vec::new();
        let mut shed: Vec<GameEvent> = Vec::new();
        for (i, sc) in self.spacecraft.iter_mut().enumerate() {
            let sun_au = crate::location::DELTA_V_MAP
                .location(sc.location.name())
                .map_or(1.0, |l| l.sun_distance_au());
            // A parked craft sheds a dark lower stage the way a flight
            // does (26_TODO_SWEEP.md §5b, Q12): a transfer stage kept to
            // LEO with no power of its own is let go, not died with.
            let day = sc.rocket.run_daily_power_tick_shedding(&sc.design, sun_au);
            for &gi in &day.shed {
                shed.push(GameEvent::StageShedForPower {
                    rocket_name: sc.name.clone(),
                    stage_name: sc.design.stage_groups.get(gi).and_then(|g| g.first())
                        .map_or_else(String::new, |s| s.name.clone()),
                });
            }
            if day.dark {
                browned_out.push(i);
            }
        }
        for evt in shed {
            self.emit(events, evt);
        }
        for &i in browned_out.iter().rev() {
            let sc = self.spacecraft.remove(i);
            // A customer's cargo lost with it is a lost payload, as it
            // is when a flight carrying it is lost.
            let manifest = contracts_aboard(&sc.payloads);
            if !manifest.is_empty() {
                let severity = self.manifest_failure_severity(&manifest);
                self.player_company.reputation.on_launch_failure(&self.balance.reputation, severity, true);
            }
            let evt = GameEvent::PowerLost {
                rocket_name: sc.name,
                location: crate::contract::destination_display_name(sc.location.name())
                    .to_string(),
            };
            self.emit(events, evt);
        }

        // Endurance flaws age a parked vehicle the same way they age a
        // flight. A StageLoss disables the stage but the parked craft
        // stays — there is no mission to lose.
        let tables = FlawTables::snapshot(&self.player_company);
        let mut discoveries = FlawDiscoveries::default();
        let mut news = Vec::new();
        for sc in &mut self.spacecraft {
            let roll = crate::launch::roll_endurance_flaws(
                &mut self.seed.contingent_rng, &mut sc.design, &sc.rocket,
                sc.rocket_project_id, &tables.rockets,
            );
            sc.rocket.extra_draw_w += roll.extra_draw_w;
            for activation in &roll.activations {
                news.push(GameEvent::MidFlightFlawActivated {
                    rocket_name: sc.name.clone(),
                    source: activation.source.clone(),
                    flaw_description: activation.flaw_description.clone(),
                    consequence: activation.consequence.to_string(),
                    when: activation.event.map_or(String::new(), |e| e.word()),
                });
            }
            discoveries.record(&roll);
        }
        self.emit_all(events, news);
        // Parked craft don't announce discoveries (they never did); the
        // project just learns the flaw is real.
        let mut quiet = Vec::new();
        self.apply_flaw_discoveries(discoveries, &mut quiet);
    }
}

// ── One flight, one day ──────────────────────────────────────────────

/// Why a flight left the active list this tick.
enum FlightEnd {
    Arrived,
    Stranded,
    Lost,
}

/// The vehicle comes down onto the surface it has just reached — entry,
/// descent, landing — on its top stage (25_2_EDL_CORE.md §2.1–2.3).
/// Through air the shield is judged first; without air the landing burn;
/// then the touchdown; then each event's flaws. A stage loss, or a
/// verdict that cannot land, is a crash: the flight is failed and `true`
/// comes back. The record goes on `flight.landings`; a wrecked cargo on
/// `flight.payload_lost`; a hard landing on `flight.launch_partial`; and
/// the scene of it, still to be counted, on `scenes`.
fn come_down(
    flight: &mut Flight,
    today: crate::calendar::GameDate,
    balance: &crate::balance_config::BalanceConfig,
    rng: &mut rand::rngs::StdRng,
    events: &mut Vec<GameEvent>,
    discoveries: &mut FlawDiscoveries,
    scenes: &mut Vec<(RocketProjectId, Scene)>,
) -> bool {
    let here = flight.current_location.name();
    let Some(has_atmosphere) = crate::location::DELTA_V_MAP.surface_properties(here).map(|p| p.has_atmosphere) else {
        return false;
    };
    let manifest_first = contracts_aboard(&flight.payloads).first().copied();
    let first = flight.flaws_activated.len();
    // As it is before anything breaks.
    let first_event = flight.events_reached.len();
    let stack = Stack::in_flight(&flight.design, &flight.rocket, &balance.bodies);
    let way = flight.design.stage_groups.last().and_then(|g| g.first()).map(|top| WayDown::of(top, here, has_atmosphere));
    let mut outcome = LandingOutcome::Landed;
    let touchdown_mass = flight.rocket.attached_mass_kg(&flight.design) + flight.total_payload_kg();
    let verdict = crate::edl::landing_verdict_at_mass(
        &flight.design, touchdown_mass, here, &balance.edl, &balance.bodies,
    );
    // The burn being flown arms the hoverslam flaws (§5.1).
    let landing_roll = verdict.as_ref().and_then(|v| v.hoverslam_excess_m_s2()).map(|excess_m_s2| launch::LandingRoll {
        excess_m_s2, ceiling_m_s2: balance.edl.landing_max_excess_m_s2,
    });
    // The legs flown so far: the entry speed is read off the trailing
    // aerobraked run that ends on this surface.
    let flown: Vec<crate::flight::FlightLeg> = flight.route[..(flight.current_leg + 1).min(flight.route.len())].to_vec();
    for event in launch::landing_events(has_atmosphere) {
        if event == launch::FlightEvent::Entry {
            let entry_speed = crate::edl::route_entry_speed(&flown)
                .or_else(|| flown.last().and_then(|l| l.from.location().entry_speed_m_s))
                .unwrap_or(0.0);
            let entry = crate::edl::entry_verdict(
                &flight.design, touchdown_mass, entry_speed, &balance.edl, &balance.bodies,
            );
            let burned = match &entry {
                crate::edl::EntryVerdict::NoShield => true,
                crate::edl::EntryVerdict::BurnThrough { risk, .. } => rand::Rng::gen::<f64>(rng) < *risk,
                crate::edl::EntryVerdict::Ok { .. } => false,
            };
            if burned {
                flight.events_reached.push(event);
                outcome = LandingOutcome::Crashed { reason: match entry {
                    crate::edl::EntryVerdict::NoShield => "no heat shield".to_string(),
                    other => format!("burned through: {}", other.summary()),
                } };
                break;
            }
        }
        if event == launch::FlightEvent::Descent {
            if let Some(v) = verdict.as_ref().filter(|v| !v.can_land()) {
                flight.events_reached.push(event);
                outcome = LandingOutcome::Crashed { reason: v.summary() };
                break;
            }
        }
        if event == launch::FlightEvent::Landing {
            let risk = verdict.as_ref().map_or(0.0, |v| v.touchdown_risk());
            if risk > 0.0 && rand::Rng::gen::<f64>(rng) < risk {
                flight.events_reached.push(event);
                outcome = LandingOutcome::Crashed { reason: verdict.as_ref().map_or_else(String::new, |v| v.summary()) };
                break;
            }
        }
        let roll = roll_flight_event_in(
            flight, event, rng, events, discoveries, if event.is_landing() { landing_roll } else { None },
        );
        if let Some(words) = roll.lost {
            outcome = LandingOutcome::Crashed { reason: words };
            break;
        }
        for a in &roll.activations {
            match a.consequence {
                crate::flaw::FlawConsequence::PayloadLoss => {
                    flight.payload_lost.get_or_insert_with(|| a.flaw_description.clone());
                }
                crate::flaw::FlawConsequence::PerformanceDegradation(_) if outcome == LandingOutcome::Landed => {
                    outcome = LandingOutcome::HardLanding { reason: a.flaw_description.clone() };
                }
                _ => {}
            }
        }
        // Without air the engines are the only brake: losing the last
        // one on the way down is a crash.
        let engine_gone = roll.activations.iter()
            .find(|a| matches!(a.consequence, crate::flaw::FlawConsequence::EngineLoss));
        if let Some(a) = engine_gone.filter(|_| !has_atmosphere) {
            let top = flight.design.stage_groups.last().is_none_or(|g| g.iter().all(|s| s.engine_count == 0));
            if top {
                outcome = LandingOutcome::Crashed {
                    reason: format!("{} — no engine left for the landing burn", a.flaw_description),
                };
                break;
            }
        }
    }
    let crashed = matches!(outcome, LandingOutcome::Crashed { .. });
    match &outcome {
        LandingOutcome::Crashed { reason } => {
            flight.status = FlightStatus::Failed { reason: format!("Crashed on landing: {reason}") };
        }
        LandingOutcome::HardLanding { reason } => {
            flight.launch_partial.get_or_insert_with(|| format!("Hard landing: {reason}"));
            mark_damaged(&mut flight.rocket, &mut flight.payloads);
        }
        LandingOutcome::Landed => {}
    }
    let record = LandingRecord {
        date: today,
        rocket_name: flight.rocket_name.clone(),
        contract_id: manifest_first,
        destination: here.to_string(),
        payload_kg: flight.total_payload_kg(),
        outcome,
        flaws_activated: flight.flaws_activated[first..].to_vec(), reserve_kg: None,
    };
    if let Some(way) = way {
        scenes.push((flight.rocket_project_id, Scene::landing(stack, way, &flight.events_reached[first_event..], &record)));
    }
    flight.landings.push(record);
    crashed
}

/// Roll one event of a flight since its launch — of a burn, a landing or
/// the payload deploy — logging what fired.
fn roll_flight_event(
    flight: &mut Flight,
    event: launch::FlightEvent,
    rng: &mut rand::rngs::StdRng,
    events: &mut Vec<GameEvent>,
    discoveries: &mut FlawDiscoveries,
) -> FlawRoll {
    roll_flight_event_in(flight, event, rng, events, discoveries, None)
}

/// `roll_flight_event` on a landing burn: `landing` arms the hoverslam
/// flaws (25_2_EDL_CORE.md §5.1).
fn roll_flight_event_in(
    flight: &mut Flight,
    event: launch::FlightEvent,
    rng: &mut rand::rngs::StdRng,
    events: &mut Vec<GameEvent>,
    discoveries: &mut FlawDiscoveries,
    landing: Option<launch::LandingRoll>,
) -> FlawRoll {
    flight.events_reached.push(event);
    let rockets = launch::rocket_flaw_table(flight.rocket_project_id, &flight.rocket_flaws);
    let engines = launch::engine_flaw_table_from(&flight.stage_engine_flaws);
    let roll = launch::roll_event_flaws_in(rng, &mut flight.design, event, &engines, &rockets, false, landing, None);
    flight.rocket.extra_draw_w += roll.extra_draw_w;
    flight.flaws_activated.extend(roll.activations.iter().cloned());
    push_activation_events(events, &flight.rocket_name, &roll.activations);
    discoveries.record(&roll);
    roll
}

/// Roll the events `planned` of a burn, or of a stage let go, on a
/// flight on its way, with the scene of it on `scenes`, still to be
/// counted. The vehicle was `stack` at the place it happened; `already`
/// is what has gone wrong there without a roll here. What destroyed it,
/// if anything did.
#[allow(clippy::too_many_arguments)] // tick_flight's own, passed on
fn roll_on_the_way(
    flight: &mut Flight,
    planned: &[launch::FlightEvent],
    (stack, from): (Stack, crate::location::LocationId),
    already: Vec<launch::FlawActivation>,
    rng: &mut rand::rngs::StdRng,
    events: &mut Vec<GameEvent>,
    discoveries: &mut FlawDiscoveries,
    scenes: &mut Vec<(RocketProjectId, Scene)>,
) -> Option<String> {
    let mut fired = already;
    let mut lost = None;
    let first = flight.events_reached.len();
    for &event in planned {
        let roll = roll_flight_event(flight, event, rng, events, discoveries);
        fired.extend(roll.activations);
        lost = roll.lost;
        if lost.is_some() {
            break;
        }
    }
    scenes.push((flight.rocket_project_id, Scene::burn(
        (&flight.rocket_name, stack), (from, flight.destination()),
        planned, &flight.events_reached[first..], &fired, lost.as_deref(),
    )));
    lost
}

/// The burn just put on `scenes` was not enough.
fn came_up_short(scenes: &mut [(RocketProjectId, Scene)], lost: bool, why: String) {
    if let Some((_, scene)) = scenes.last_mut() {
        scene.ending = if lost { SceneEnding::Lost(why) } else { SceneEnding::Hurt(why) };
    }
}

/// Flaws that fired today, to be marked discovered on their owners once
/// the vehicles they were snapshotted for have all been ticked.
#[derive(Default)]
struct FlawDiscoveries {
    engines: Vec<(EngineSource, crate::flaw::FlawId)>,
    rockets: Vec<(crate::rocket_project::RocketProjectId, crate::flaw::FlawId)>,
    reactors: Vec<(crate::reactor::ReactorId, usize)>,
}

impl FlawDiscoveries {
    fn record(&mut self, roll: &FlawRoll) {
        for &(owner, fi, id) in &roll.discoveries {
            match owner {
                FlawOwner::Engine { source, .. } => self.engines.push((source, id)),
                FlawOwner::Rocket(pid) => self.rockets.push((pid, id)),
                FlawOwner::Reactor(rid) => self.reactors.push((rid, fi)),
            }
        }
    }
}

/// The news for each flaw a roll set off.
fn push_activation_events(events: &mut Vec<GameEvent>, rocket_name: &str, activations: &[launch::FlawActivation]) {
    for a in activations {
        events.push(GameEvent::MidFlightFlawActivated {
            rocket_name: rocket_name.to_string(),
            source: a.source.clone(),
            flaw_description: a.flaw_description.clone(),
            consequence: a.consequence.to_string(),
            when: a.event.map_or(String::new(), |e| e.word()),
        });
    }
}

/// Roll the flaws of every reactor on an attached stage. A reactor runs
/// from flight start, so its one-shot `PerFlight` flaws roll once — on
/// the flight's first in-transit tick — while `PerDay` endurance flaws
/// roll every day. Each installed reactor rolls independently; a
/// `StageLoss` stops everything.
fn roll_reactor_flaws(
    rng: &mut rand::rngs::StdRng,
    design: &mut crate::rocket::RocketDesign,
    rocket: &crate::rocket::Rocket,
    roll_perflight: bool,
    table: &[crate::launch::FlawRef],
) -> FlawRoll {
    use rand::Rng;
    use crate::flaw::{FlawConsequence, FlawTrigger};

    let mut roll = FlawRoll::default();
    let mut instances: Vec<(usize, usize, crate::reactor::ReactorId, String)> = Vec::new();
    for (gi, si, stage, _) in rocket.attached_stages(design) {
        for src in &stage.power_sources {
            if let crate::power::PowerSourceKind::Reactor { design: rd } = &src.kind {
                instances.push((gi, si, rd.id, rd.name.clone()));
            }
        }
    }
    'reactors: for (gi, si, reactor_id, reactor_name) in instances {
        for rf in table.iter().filter(|f| f.owner == FlawOwner::Reactor(reactor_id)) {
            if roll.lost.is_some() {
                break 'reactors;
            }
            let fires = match rf.trigger {
                FlawTrigger::PerDay => rng.gen::<f64>() < rf.daily_rate,
                FlawTrigger::PerFlight =>
                    roll_perflight && rng.gen::<f64>() < rf.activation_chance,
            };
            if fires {
                launch::apply_reactor_consequence_to_stage(
                    design, &rf.consequence, gi, si, reactor_id,
                );
                if let FlawConsequence::PowerDraw(w) = rf.consequence {
                    roll.extra_draw_w += w;
                }
                roll.activations.push(launch::FlawActivation {
                    flaw_description: rf.description.clone(),
                    consequence: rf.consequence.clone(),
                    source: format!("Reactor {reactor_name}"),
                    event: None,
                });
                roll.discoveries.push((rf.owner, rf.flaw_index, rf.id));
                if matches!(rf.consequence, FlawConsequence::StageLoss) {
                    roll.lost = Some(rf.description.clone());
                }
            }
        }
    }
    roll
}

/// One day for one flight in transit: the vehicle ages (endurance and
/// reactor flaws), a leg that completes today is flown (burn, then the
/// flaws and flow separation of the stages that just fired, then the
/// stranding checks), and the batteries are balanced at wherever it
/// now is. Events go to `events` unlogged — the tick's caller logs
/// them — and discoveries are applied after every flight has been
/// ticked, since they touch the company the tables were snapshotted
/// from.
#[allow(clippy::too_many_arguments)] // the company's parts, borrowed one by one
fn tick_flight(
    flight: &mut Flight,
    tables: &FlawTables,
    rng: &mut rand::rngs::StdRng,
    events: &mut Vec<GameEvent>,
    discoveries: &mut FlawDiscoveries,
    balance: &crate::balance_config::BalanceConfig,
    today: crate::calendar::GameDate,
    scenes: &mut Vec<(RocketProjectId, Scene)>,
) -> Option<FlightEnd> {
    let (flight_cfg, nozzle_cfg) = (&balance.flight, &balance.nozzle);
    if flight.leg_days_remaining > 0 {
        flight.leg_days_remaining -= 1;
    }

    // Endurance flaws of the rocket design.
    let roll = launch::roll_endurance_flaws(
        rng, &mut flight.design, &flight.rocket, flight.rocket_project_id, &tables.rockets,
    );
    push_activation_events(events, &flight.rocket_name, &roll.activations);
    discoveries.record(&roll);
    let mut flight_lost = roll.lost;

    if !tables.reactors.is_empty() {
        if flight_lost.is_none() {
            let roll = roll_reactor_flaws(
                rng, &mut flight.design, &flight.rocket,
                !flight.reactor_flaws_rolled, &tables.reactors,
            );
            push_activation_events(events, &flight.rocket_name, &roll.activations);
            flight.rocket.extra_draw_w += roll.extra_draw_w;
            discoveries.record(&roll);
            flight_lost = roll.lost;
        }
        flight.reactor_flaws_rolled = true;
    }

    // A catastrophic stage loss during the daily rolls destroys the
    // vehicle — fail it now rather than letting the downstream dv check
    // report it as merely stranded.
    if let Some(reason) = flight_lost.take() {
        flight.status = FlightStatus::Failed { reason };
        return Some(FlightEnd::Lost);
    }

    if flight.leg_days_remaining == 0 {
        let leg = flight.route.get(flight.current_leg)
            .map(|l| (l.delta_v_cost, l.from, l.to));
        if let Some((dv_cost, from, to)) = leg {
            // Leg complete — consume propellant for this leg.
            let stack = Stack::in_flight(&flight.design, &flight.rocket, &balance.bodies);
            let gone: Vec<bool> = (0..flight.design.stage_groups.len())
                .map(|gi| flight.rocket.attached_stages_in(&flight.design, gi).next().is_none()).collect();
            let burn_result = flight.rocket.burn_sequential(&flight.design, dv_cost, from.name());
            flight.current_location = to;

            // Flow separation on an atmospheric leg, at pad pressure: only
            // the first burned group faces it; upper groups fire at
            // altitude, and a group already checked on the pad isn't
            // checked again.
            let ambient = crate::location::DELTA_V_MAP.surface_properties(from.name())
                .filter(|p| p.has_atmosphere)
                .map_or(0.0, |p| p.ambient_pressure_pa);
            let mut separated: Vec<launch::FlawActivation> = Vec::new();
            if ambient > 0.0 {
                if let Some(&gi) = burn_result.groups_burned.first() {
                    if !flight.flaw_rolled_groups.contains(&gi) {
                        if let Some(group) = flight.design.stage_groups.get_mut(gi) {
                            for stage in group.iter_mut() {
                                if let Some(loss) = launch::roll_overexpansion(rng, stage, ambient, nozzle_cfg) {
                                    let fired = launch::FlawActivation {
                                        source: launch::rocket_source(&stage.name),
                                        flaw_description: format!(
                                            "{} engine(s) destroyed by flow separation",
                                            loss.engines_lost,
                                        ),
                                        consequence: crate::flaw::FlawConsequence::EngineLoss,
                                        event: Some(launch::FlightEvent::Ignition { group: gi }),
                                    };
                                    events.push(GameEvent::MidFlightFlawActivated {
                                        rocket_name: flight.rocket_name.clone(),
                                        source: fired.source.clone(),
                                        flaw_description: fired.flaw_description.clone(),
                                        consequence: "Engine destruction".to_string(),
                                        when: launch::FlightEvent::Ignition { group: gi }.word(),
                                    });
                                    separated.push(fired);
                                }
                            }
                        }
                    }
                }
            }

            // The events of groups firing for the first time — the group
            // below separates, the new group ignites and burns — with
            // their engine and rocket flaws (before the stranding check:
            // the stage was used even if the burn fell short).
            let mut new_burned: Vec<usize> = burn_result.groups_burned.iter()
                .copied()
                .filter(|gi| !flight.flaw_rolled_groups.contains(gi))
                .collect();
            new_burned.sort_unstable();
            if !new_burned.is_empty() {
                flight.flaw_rolled_groups.extend(new_burned.iter().copied());
                // What dropped off before this burn does not separate again.
                let mut burn = launch::ascent_events(&new_burned, false);
                burn.retain(|e| !matches!(e, launch::FlightEvent::Separation { group } if gone[*group]));
                if let Some(reason) = roll_on_the_way(flight, &burn, (stack, from), separated, rng, events, discoveries, scenes) {
                    flight.status = FlightStatus::Failed { reason };
                    return Some(FlightEnd::Lost);
                }

                // After flaw application, recheck remaining dv for stranding.
                let remaining_dv = flight.rocket.remaining_delta_v(&flight.design);
                let remaining_route_dv: f64 = flight.route.iter()
                    .skip(flight.current_leg + 1)
                    .map(|leg| leg.delta_v_cost)
                    .sum();
                if remaining_route_dv > 0.0
                    && remaining_dv < remaining_route_dv * flight_cfg.remaining_route_strand_cut
                {
                    came_up_short(scenes, false, "not enough left to get there".into());
                    flight.status = FlightStatus::Stranded;
                    return Some(FlightEnd::Stranded);
                }
            }

            // A burn that fell significantly short strands the flight —
            // unless the leg was an ascent from a surface, where short of
            // orbit means the vehicle came back down: lost, not parked.
            if burn_result.dv_achieved < dv_cost * flight_cfg.short_burn_strand_cut {
                if crate::location::DELTA_V_MAP.surface_properties(from.name()).is_some() {
                    flight.current_location = from;
                    let reason = format!(
                        "Fell short of orbit: {:.0} of {:.0} m/s on the ascent",
                        burn_result.dv_achieved, dv_cost,
                    );
                    if !new_burned.is_empty() {
                        came_up_short(scenes, true, reason.clone());
                    }
                    flight.status = FlightStatus::Failed { reason };
                    return Some(FlightEnd::Lost);
                }
                if !new_burned.is_empty() {
                    came_up_short(scenes, false, format!("the burn gave {:.0} of {:.0} m/s", burn_result.dv_achieved, dv_cost));
                }
                flight.status = FlightStatus::Stranded;
                return Some(FlightEnd::Stranded);
            }
        }

        // An aerobraked leg is flown by the shielded top stage alone:
        // whatever was still attached below it made the targeting burn
        // and separates before the air (25_2_EDL_CORE.md §2.3), which
        // can go wrong like any other separation.
        if let Some(from) = flight.route.get(flight.current_leg).filter(|l| l.aerobraked).map(|l| l.from) {
            let top = flight.design.stage_groups.len().saturating_sub(1);
            let dropped: Vec<launch::FlightEvent> = (0..top)
                .filter(|&group| flight.rocket.attached_stages_in(&flight.design, group).next().is_some())
                .map(|group| launch::FlightEvent::Separation { group }).collect();
            if !dropped.is_empty() {
                let stack = Stack::in_flight(&flight.design, &flight.rocket, &balance.bodies);
                for state in flight.rocket.stage_states.iter_mut().take(top).flatten() {
                    state.attached = false;
                }
                let lost = roll_on_the_way(flight, &dropped, (stack, from), Vec::new(), rng, events, discoveries, scenes);
                if let Some(reason) = lost {
                    flight.status = FlightStatus::Failed { reason };
                    return Some(FlightEnd::Lost);
                }
            }
        }
        // A leg that ends on a surface is a landing — a stop on the
        // way as much as the arrival (25_2_EDL_CORE.md §2.1, §2.4).
        if let Some((_, _, to)) = leg {
            if crate::location::DELTA_V_MAP.surface_properties(to.name()).is_some()
                && !flight.design.stage_groups.is_empty()
                && come_down(flight, today, balance, rng, events, discoveries, scenes)
            {
                return Some(FlightEnd::Lost);
            }
        }

        flight.current_leg += 1;
        if flight.current_leg < flight.route.len() {
            flight.leg_days_remaining = flight.route[flight.current_leg].total_days();
        } else {
            // All legs complete. No power tick: the flight is about to
            // become a Spacecraft, and the parked-fleet tick charges it
            // there — after its payload is delivered, and exactly once.
            flight.status = FlightStatus::Arrived;
            return Some(FlightEnd::Arrived);
        }
    }

    // Power tick: drain or recharge batteries from supply vs.
    // housekeeping demand at the current location's solar distance.
    // Brownout strands the flight (housekeeping lost → loss of control).
    // Runs on every design: a stage with a bare power rack still carries
    // its default battery, so nothing is exempt. Runs last, so a leg
    // completed this tick is charged at the location it *reached*.
    let sun_au = crate::location::DELTA_V_MAP
        .location(flight.current_location.name())
        .map_or(1.0, |l| l.sun_distance_au());
    let day = flight.rocket.run_daily_power_tick_shedding(&flight.design, sun_au);
    if !day.shed.is_empty() {
        // A stage let go to keep the lights on is a separation on the
        // way (26_TODO_SWEEP.md §5b): logged, rolled as one, and what is
        // left must still make the route.
        for &gi in &day.shed {
            events.push(GameEvent::StageShedForPower {
                rocket_name: flight.rocket_name.clone(),
                stage_name: flight.design.stage_groups.get(gi).and_then(|g| g.first())
                    .map_or_else(String::new, |s| s.name.clone()),
            });
            // As it was with that stage still on it.
            let mut stack = Stack::in_flight(&flight.design, &flight.rocket, &balance.bodies);
            if let Some(group) = stack.groups.get_mut(gi) {
                group.clone_from(&Stack::of(&flight.design, &balance.bodies).groups[gi]);
            }
            let (event, here) = (launch::FlightEvent::Separation { group: gi }, flight.current_location);
            let lost = roll_on_the_way(flight, &[event], (stack, here), Vec::new(), rng, events, discoveries, scenes);
            if let Some(reason) = lost {
                flight.status = FlightStatus::Failed { reason };
                return Some(FlightEnd::Lost);
            }
        }
        let remaining_dv = flight.rocket.remaining_delta_v(&flight.design);
        let remaining_route_dv: f64 = flight.route.iter()
            .skip(flight.current_leg)
            .map(|leg| leg.delta_v_cost)
            .sum();
        if remaining_route_dv > 0.0
            && remaining_dv < remaining_route_dv * flight_cfg.remaining_route_strand_cut
        {
            came_up_short(scenes, false, "not enough left to get there".into());
            flight.status = FlightStatus::Stranded;
            return Some(FlightEnd::Stranded);
        }
    }
    if day.dark {
        if !day.shed.is_empty() {
            came_up_short(scenes, false, "battery exhausted all the same".into());
        }
        flight.status = FlightStatus::Stranded;
        events.push(GameEvent::PowerLost {
            rocket_name: flight.rocket_name.clone(),
            location: crate::contract::destination_display_name(flight.current_location.name()).to_string(),
        });
        return Some(FlightEnd::Stranded);
    }
    None
}

impl GameState {
    /// Count one flight on each distinct player engine design the rocket
    /// project's stages carry. Contracted engines have no project.
    /// The date an inventory rocket's pad-abort stand-down ends, if it is
    /// still grounded today.
    pub fn rocket_grounded_until(&self, rocket_item_id: crate::manufacturing::InventoryItemId) -> Option<crate::calendar::GameDate> {
        self.player_company.manufacturing.inventory.rockets.iter()
            .find(|r| r.item_id == rocket_item_id)
            .and_then(|r| r.grounded_until)
            .filter(|until| *until > self.date)
    }

    /// Why this vehicle cannot launch today, the way the manifest says
    /// it: a downrange flyback with no recovery ship free
    /// (25_3_REUSE.md §2.3). `None` when nothing stands in the way.
    pub fn launch_blocker(&self, rocket_item_id: crate::manufacturing::InventoryItemId) -> Option<String> {
        let inv = self.player_company.manufacturing.inventory.rockets.iter().find(|r| r.item_id == rocket_item_id)?;
        let rp = self.player_company.rocket_projects.iter().find(|rp| rp.project_id == inv.rocket_project_id)?;
        let needed = rp.design.stage_groups.first().into_iter().flatten()
            .filter(|s| s.flyback().is_some_and(|f| f.mode == crate::stage::FlybackMode::Downrange))
            .count();
        // A ship takes one booster (25_3_REUSE.md §2.3).
        let ships = &self.player_company.recovery_ships;
        let free = ships.iter().filter(|s| s.is_free(self.date)).count();
        if free >= needed {
            return None;
        }
        Some(match (self.player_company.recovery_ships_free_on(needed, self.date), needed) {
            (Some(day), 1) => format!("No recovery ship free for the booster's downrange landing — the next is back on {day}"),
            (None, 1) => "No recovery ship for the booster's downrange landing — buy one on the Manufacturing tab".to_string(),
            (Some(day), _) => format!("Its {needed} downrange boosters need a recovery ship each, {free} free — {needed} are free on {day}"),
            (None, _) => format!(
                "Its {needed} downrange boosters need a recovery ship each, you have {} — buy {} more on the Manufacturing tab",
                ships.len(), needed - ships.len(),
            ),
        })
    }

    /// The landing record of a flyback booster's way back.
    fn booster_record(&self, inv_rocket: &crate::manufacturing::InventoryRocket, landing: &launch::BoosterLanding) -> LandingRecord {
        LandingRecord {
            date: self.date, rocket_name: format!("{} {}", inv_rocket.rocket_name, landing.label), contract_id: None,
            destination: "earth_surface".to_string(), payload_kg: 0.0,
            outcome: landing.outcome.clone(), flaws_activated: landing.flaws_activated.clone(), reserve_kg: Some(landing.reserve_kg),
        }
    }

    /// Put a booster's way back on the list for the screen and count it
    /// (30_ANIMATIONS.md §6). `brief` keeps a clean one short.
    fn show_booster_return(
        &mut self, inv_rocket: &crate::manufacturing::InventoryRocket, design: &RocketDesign,
        landing: &launch::BoosterLanding, brief: bool,
    ) {
        let Some(stage) = design.stage_groups.first().and_then(|g| g.get(landing.stage_index)) else { return };
        let record = self.booster_record(inv_rocket, landing);
        let clean = landing.outcome == LandingOutcome::Landed && landing.flaws_activated.is_empty();
        let full = self.count_run(inv_rocket.rocket_project_id, clean, |runs| &mut runs.booster_returns) && !(clean && brief);
        self.scenes.push(Scene::booster_return(stage, landing, &record, full, &self.balance.bodies));
    }

    /// Count something a vehicle has done since its launch, and put it on
    /// the list for the screen. A burn or a deploy is not shown at all
    /// once it is routine (30_ANIMATIONS.md §4).
    fn show_flown(&mut self, project: RocketProjectId, mut scene: Scene) {
        let (kind, always): (fn(&mut CleanRuns) -> &mut u32, bool) = match scene.kind {
            SceneKind::Burn { .. } => (|runs| &mut runs.burns, false),
            SceneKind::Deploy { .. } => (|runs| &mut runs.deploys, false),
            _ => (|runs| &mut runs.landings, true),
        };
        scene.full = self.count_run(project, !scene.trouble(), kind);
        self.size_as_built(&mut scene.stack, project);
        if scene.full || always {
            self.scenes.push(scene);
        }
    }

    fn size_as_built(&self, stack: &mut Stack, project: RocketProjectId) {
        if let Some(rp) = self.player_company.rocket_projects.iter().find(|rp| rp.project_id == project) {
            stack.sized_as(&rp.design, &self.balance.bodies);
        }
    }

    /// Whether a flight arriving `here` deploys this: a test mass, a
    /// vehicle bound for here, or a customer's payload that is not for
    /// somewhere else. Collected cargo is carried off, not deployed.
    fn is_let_go(&self, payload: &Payload, here: &str) -> bool {
        match payload {
            Payload::TestMass { .. } => true,
            Payload::Spacecraft { deploy_at, .. } => deploy_at.as_deref() == Some(here),
            Payload::ContractDelivery { contract_id, .. } =>
                !self.player_company.active_contracts.iter().any(|c| c.id == *contract_id && c.destination != here),
            Payload::Cargo { .. } => false,
        }
    }

    /// What an arrived flight is about to let go of where it is.
    fn parcels_for_here(&self, flight: &Flight) -> Vec<Parcel> {
        flight.payloads.iter().filter(|p| self.is_let_go(p, flight.current_location.name()))
            .filter_map(|p| Parcel::of(p, &self.balance.bodies)).collect()
    }

    /// Count one of a kind of risky thing towards its design's being
    /// routine, and whether to show it in full.
    fn count_run(&mut self, project: RocketProjectId, clean: bool, kind: impl Fn(&mut CleanRuns) -> &mut u32) -> bool {
        self.player_company.rocket_projects.iter_mut().find(|rp| rp.project_id == project)
            .is_none_or(|rp| CleanRuns::count(kind(&mut rp.clean_runs), clean, &self.balance.animation))
    }

    /// A flyback booster's way back is over (25_3_REUSE.md §2.4): the
    /// landing record and its event, the ship busy for its turnaround,
    /// and the stage back on the shelf — flown, or damaged — when it
    /// came down in one piece. A crash leaves nothing to refurbish.
    fn booster_came_back(
        &mut self, inv_rocket: &crate::manufacturing::InventoryRocket, design: &RocketDesign,
        landing: &launch::BoosterLanding, events: &mut Vec<GameEvent>,
    ) {
        if design.stage_groups.first().is_none_or(|g| landing.stage_index >= g.len()) {
            return;
        }
        let record = self.booster_record(inv_rocket, landing);
        let name = record.rocket_name.clone();
        self.player_company.landing_history.push(record);
        if landing.mode == crate::stage::FlybackMode::Downrange {
            let until = self.date.add_days(self.balance.flyback.ship_turnaround_days);
            if let Some(i) = self.player_company.free_recovery_ship(self.date) {
                self.player_company.recovery_ships[i].busy_until = Some(until);
            }
        }
        match &landing.outcome {
            LandingOutcome::Crashed { .. } => {
                self.emit(events, GameEvent::BoosterLost { rocket_name: name, reason: landing.outcome.summary() });
            }
            outcome => {
                let flights = inv_rocket.stage_flights(design, 0, landing.stage_index) + 1;
                self.shelve_flown_stage(inv_rocket.rocket_project_id, (0, landing.stage_index), &inv_rocket.stage_engine_flaws, FlownStage {
                    build_cost: inv_rocket.stage_cost(design, 0, landing.stage_index),
                    flights,
                    damaged: matches!(outcome, LandingOutcome::HardLanding { .. }),
                });
                self.emit(events, GameEvent::BoosterRecovered { rocket_name: name, outcome: outcome.summary(), flights });
            }
        }
    }

    /// A flight ended: open a flight review on the rocket project and on
    /// every player engine project whose engine fired (22_FLAWS.md
    /// §3.2). The rocket's review carries the (phase, group) events the
    /// flight reached; an engine's the phases of the groups its engine
    /// is on. Endurance flaws are covered only on a flight of at least
    /// `flight_review_min_days`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn open_flight_reviews(
        &mut self,
        rocket_project_id: crate::rocket_project::RocketProjectId,
        rocket_name: &str,
        design: &RocketDesign,
        events_reached: &[launch::FlightEvent],
        days: u32,
        events: &mut Vec<GameEvent>,
    ) {
        if events_reached.is_empty() {
            return;
        }
        let cfg = self.balance.flaws.clone();
        let endurance = days >= cfg.flight_review_min_days;
        let exercised: Vec<(crate::flaw::FlawPhase, usize)> = events_reached.iter()
            .map(|e| (e.phase(), e.group(design)))
            .collect();
        let mut reviewed = Vec::new();
        if let Some(rp) = self.player_company.rocket_projects.iter_mut()
            .find(|rp| rp.project_id == rocket_project_id)
        {
            rp.open_flight_review(exercised.clone(), endurance, &cfg);
            reviewed.push(rp.design.name.clone());
        }
        // Each engine: the phases of the groups it is on.
        let mut by_engine: std::collections::BTreeMap<u64, Vec<(crate::flaw::FlawPhase, usize)>> =
            std::collections::BTreeMap::new();
        for &(phase, group) in &exercised {
            for stage in design.stage_groups.get(group).into_iter().flatten() {
                by_engine.entry(stage.engine.id.0).or_default().push((phase, group));
            }
        }
        for (engine_id, exercised) in by_engine {
            if let Some(ep) = self.player_company.engine_projects.iter_mut()
                .find(|ep| ep.design.id.0 == engine_id)
            {
                ep.open_flight_review(exercised, endurance, &cfg);
                reviewed.push(ep.design.name.clone());
            }
        }
        if !reviewed.is_empty() {
            self.emit(events, GameEvent::FlightReviewOpened {
                rocket_name: rocket_name.to_string(), projects: reviewed, cycles: cfg.flight_review_cycles,
            });
        }
    }

    /// Number a vehicle as it launches, then what it carries.
    fn number_vehicle(&mut self, project: crate::rocket_project::RocketProjectId, name: &mut String, aboard: &mut [Payload]) {
        if let Some(rp) = self.player_company.rocket_projects.iter_mut().find(|rp| rp.project_id == project) {
            rp.number_unit(name);
        }
        for payload in aboard {
            if let Payload::Spacecraft { rocket_project_id, name, nested_payloads, .. } = payload {
                self.number_vehicle(*rocket_project_id, name, nested_payloads);
            }
        }
    }

    pub(super) fn credit_engine_flights(&mut self, rocket_project_id: crate::rocket_project::RocketProjectId) {
        let Some(rp) = self.player_company.rocket_projects.iter().find(|rp| rp.project_id == rocket_project_id) else {
            return;
        };
        let mut engine_ids: Vec<crate::engine::EngineId> = rp.design.stage_groups.iter()
            .flatten()
            .map(|stage| stage.engine.id)
            .collect();
        engine_ids.sort_by_key(|id| id.0);
        engine_ids.dedup();
        for id in engine_ids {
            if let Some(ep) = self.player_company.engine_projects.iter_mut().find(|ep| ep.design.id == id) {
                ep.flights += 1;
            }
        }
    }
}
