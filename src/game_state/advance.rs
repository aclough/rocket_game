//! The daily tick: `GameState::advance_day` — R&D work, monthly
//! economy/market/contract generation, bidding, manufacturing,
//! competitors, flights, and endurance rolls, in a fixed order
//! (determinism depends on it).
//!
//! `advance_day` is the order; each phase is its own method below, so
//! the order can be read at a glance and a phase tested on its own.

use crate::contract::{self};
use crate::engine_project::EngineSource;
use crate::event::GameEvent;

use super::*;
use crate::seed::WorldQuery;

impl GameState {
    /// Advance the game by one day. Returns events generated this tick.
    ///
    /// The date is *not* bumped first — the tick does today's work under
    /// today's date and only rolls over at the very end. That ordering is
    /// what makes "launch to LEO on the 1st arrives on the 1st" true: the
    /// flight created while the clock read the 1st is resolved by a tick
    /// still stamped the 1st. Bumping first would stamp it the 2nd.
    ///
    /// One consequence: the very first tick of a new game runs its body on
    /// the start date (2001-01-01), so January gets its contracts on day
    /// one instead of the game opening with an empty first month.
    ///
    /// The phases draw from the contingent RNG in this order; reordering
    /// them changes every seed's history.
    pub fn advance_day(&mut self) -> Vec<GameEvent> {
        let mut events = Vec::new();
        self.scenes.clear();

        self.tick_research(&mut events);
        if self.date.is_first_of_month() {
            self.tick_month_start(&mut events);
        }
        self.tick_market_pipeline(&mut events);
        if self.date.is_first_of_year() {
            self.tick_launch_drought();
        }
        self.tick_manufacturing(&mut events);
        self.auto_revise_projects(&mut events);
        self.tick_competitors(&mut events);
        let flight_events = self.advance_flights();
        self.emit_all(&mut events, flight_events);
        self.shelve_landed(&mut events);
        self.tick_parked_spacecraft(&mut events);
        self.advance_missions(&mut events);
        // A mission that ended today lets its vehicles go.
        self.shelve_landed(&mut events);
        self.sync_family_discoveries();
        self.tick_idle_manufacturing_pause(&mut events);

        // Today is done — roll over. Everything above ran under today's date.
        self.date = self.date.next_day();
        // A new month's ledger row opens with the calendar, so what the
        // player spends on the 1st before its tick lands in the right
        // month.
        if self.date.is_first_of_month() {
            self.open_ledger_month();
        }

        events
    }

    /// Daily R&D across the player's project lists, then the
    /// tech-deficiency outcomes it reported. The work tick is a
    /// `Company` method so competitors can eventually run the same
    /// loop; deficiency resolution needs the world's technology table,
    /// so it lives here (`tech_ops`). Engine attempts, engine
    /// completions, reactor attempts, reactor completions: the order
    /// the RNG has always been drawn in.
    fn tick_research(&mut self, events: &mut Vec<GameEvent>) {
        let uprates_before: Vec<usize> = self.player_company.engine_projects.iter().map(|p| p.risky_improvements()).collect();
        let crate::company::ResearchTick {
            events: research_events,
            newly_designed_engines,
            tech_def_attempts,
            newly_designed_reactors,
            reactor_tech_def_attempts,
        } = {
            let world_seed = self.seed.seed();
            self.player_company.tick_daily_research(&mut self.seed.contingent_rng, &self.balance, world_seed)
        };
        self.emit_all(events, research_events);
        // An uprate can bring new flaws to every rocket on that engine.
        let company = &mut self.player_company;
        for (engine, before) in company.engine_projects.iter().zip(uprates_before) {
            for _ in before..engine.risky_improvements() {
                for rocket in company.rocket_projects.iter_mut()
                    .filter(|r| r.design.stage_groups.iter().flatten().any(|s| s.engine.id == engine.design.id))
                {
                    rocket.clean_runs.risky_change();
                }
            }
        }

        self.resolve_tech_attempts::<crate::engine_project::EngineProject>(
            tech_def_attempts, events,
        );
        self.apply_new_design_deficiencies::<crate::engine_project::EngineProject>(
            newly_designed_engines, events,
        );
        self.resolve_tech_attempts::<crate::reactor_project::ReactorProject>(
            reactor_tech_def_attempts, events,
        );
        self.apply_new_design_deficiencies::<crate::reactor_project::ReactorProject>(
            newly_designed_reactors, events,
        );
        // Whatever today's work did to an engine design reaches the
        // rockets built around it.
        self.refresh_rocket_engines();
    }

    /// Rocket designs follow their engine projects (21_ENGINES.md, after
    /// step 6). A rocket design keeps a copy of each engine as its stages
    /// were laid out; when an engine project's design changes — an
    /// improvement or uprate applied, a technology deficiency added or
    /// solved, a rename — every rocket design using it takes the new
    /// figures, each stage keeping its own bell, and the stage's thrust
    /// structure grows or shrinks with the thrust (the rest of its
    /// structure, however it was sized, is left alone). A solar panel
    /// auto-sized to the stage's demand is re-sized to the new demand, so
    /// a heavier stage doesn't silently brown out. Free and immediate: built engines'
    /// revisions aren't tracked yet, so rockets already in inventory fly
    /// A flaw found on any rocket of a family — a project and its
    /// variants, which share the flaw ids of the hardware they have in
    /// common (26_1_VARIANTS.md §2.2) — is found on all of them, quietly
    /// (Q4). Revision stays per project: each removes its own copy.
    pub(crate) fn sync_family_discoveries(&mut self) {
        use std::collections::HashSet;
        let projects = &mut self.player_company.rocket_projects;
        if projects.iter().all(|p| p.variant_of.is_none()) {
            return;
        }
        let parent_of: std::collections::HashMap<_, _> = projects.iter()
            .filter_map(|p| p.variant_of.map(|v| (p.project_id, v)))
            .collect();
        let count = projects.len();
        let root_of = |mut id: crate::rocket_project::RocketProjectId| {
            let mut hops = 0;
            while let Some(&up) = parent_of.get(&id) {
                id = up;
                hops += 1;
                if hops > count { break; }
            }
            id
        };
        let found: HashSet<(crate::rocket_project::RocketProjectId, crate::flaw::FlawId)> = projects.iter()
            .flat_map(|p| p.flaws.iter().filter(|f| f.discovered).map(move |f| (root_of(p.project_id), f.id)))
            .collect();
        for p in projects.iter_mut() {
            let root = root_of(p.project_id);
            for f in p.flaws.iter_mut().filter(|f| !f.discovered) {
                if found.contains(&(root, f.id)) {
                    f.discovered = true;
                }
            }
        }
    }

    /// the current design too. Flights and spacecraft already launched
    /// keep the vehicle they flew. Contracted engines have no project and
    /// never change.
    pub(crate) fn refresh_rocket_engines(&mut self) {
        let cfg = self.balance.nozzle.clone();
        let fineness = self.balance.bodies.tank_fineness;
        let company = &mut self.player_company;
        let mut changed = false;
        let mut refit: Vec<usize> = Vec::new();
        for (ri, rp) in company.rocket_projects.iter_mut().enumerate() {
            for (gi, group) in rp.design.stage_groups.iter_mut().enumerate() {
                for stage in group.iter_mut() {
                    let Some(ep) = company.engine_projects.iter().find(|ep| ep.design.id == stage.engine.id) else {
                        continue;
                    };
                    // The long bell is the one that fits this stage's own
                    // diameter (25_1_BODIES.md step 1).
                    let budget = stage.bell_exit_budget_m(fineness);
                    let current = ep.design_variant_for_stage(stage.engine.is_vacuum_variant(), &cfg, budget);
                    if current == stage.engine {
                        continue;
                    }
                    let thrust_structure = |e: &crate::engine::EngineDesign| {
                        let base = crate::structure::thrust_structure_mass_kg(e, stage.engine_count);
                        base + crate::structure::aero_shell_mass_kg(base, crate::structure::is_exposed_to_airflow(gi))
                    };
                    let delta = thrust_structure(&current) - thrust_structure(&stage.engine);
                    // Panels sized to exactly this stage's demand (the
                    // designer's and the bot's default) follow the new
                    // demand; one sized by hand is left as it is.
                    let before = stage.clone();
                    stage.structural_mass_kg = (stage.structural_mass_kg + delta).max(0.0);
                    stage.engine = current;
                    crate::power::refit_auto_panels(&before, stage);
                    changed = true;
                    if !refit.contains(&ri) {
                        refit.push(ri);
                    }
                }
            }
        }
        // A flyback booster's reserve was solved for the engines it had:
        // with new ones the stack stages elsewhere and the way back
        // costs something else, so it is solved again — at an empty
        // manifest, the flight that asks the most of it (25_3_REUSE.md
        // step 4) — or the booster flies short of what it needs and is
        // lost for a design change it never saw.
        let bal = &self.balance;
        for ri in refit {
            let design = &mut self.player_company.rocket_projects[ri].design;
            let from = design.stage_groups.first()
                .and_then(|g| g.iter().find(|s| s.flyback().is_some()))
                .and_then(|s| s.landing.as_ref())
                .map(|b| b.on.to_string());
            if let Some(from) = from {
                crate::edl::fit_flyback(design, 0.0, &from, bal);
            }
        }
        if changed {
            self.clear_capability_caches();
        }
    }

    /// Everything that happens on the 1st: salaries, the economy and
    /// (in January) the geopolitical arc, market modifiers and events,
    /// (in January) tech unlock rolls, this month's contracts, campaign
    /// announcements. (The month's ledger row was opened when the
    /// calendar rolled over, so anything spent today is already in it.)
    fn tick_month_start(&mut self, events: &mut Vec<GameEvent>) {
        self.emit(events, GameEvent::MonthStart);
        self.pay_salaries(events);
        self.tick_economy(events);
        if self.date.month == 1 {
            self.tick_geopolitics(events);
        }
        self.tick_markets(events);
        if self.date.month == 1 {
            self.check_tech_unlocks(events);
        }
        self.generate_monthly_contracts(events);
        self.announce_campaigns(events);
    }

    /// Charge the month's salaries — the player's with an event and a
    /// debt warning, the competitors' silently.
    fn pay_salaries(&mut self, events: &mut Vec<GameEvent>) {
        let salary = self.player_company.monthly_salary_cost();
        if salary > 0.0 {
            self.player_company.debit(salary);
            self.emit(events, GameEvent::SalariesPaid { amount: salary });

            if self.player_company.money < 0.0 {
                let evt = GameEvent::InsufficientFunds {
                    shortfall: -self.player_company.money,
                };
                self.emit(events, evt);
            }
        }
        for comp in &mut self.competitors {
            let salary = comp.company.monthly_salary_cost();
            comp.company.debit(salary);
        }
    }

    /// Advance the economic condition; a change is news and stops the
    /// clock.
    fn tick_economy(&mut self, events: &mut Vec<GameEvent>) {
        let prev_condition = self.economy.condition;
        if let Some(new_condition) = crate::economy::advance_economy(
            &mut self.economy, &self.seed, self.date, &self.balance.economy,
        ) {
            if new_condition != prev_condition {
                let evt = GameEvent::EconomicShift {
                    condition: new_condition.display_name().to_string(),
                    description: new_condition.flavor_text().to_string(),
                };
                self.emit(events, evt);
                self.speed = GameSpeed::Paused;
            }
        }
    }

    /// Roll the geopolitical arc for the year. Runs before market
    /// modifiers expire so a state entered this January is applied
    /// before anything gets a chance to look at the markets.
    fn tick_geopolitics(&mut self, events: &mut Vec<GameEvent>) {
        let year = self.date.year;
        if let Some(shift) = crate::geopolitics::advance_geopolitics(
            &mut self.geopolitics, &self.seed, year, &self.balance.geopolitics,
        ) {
            let geo_events = self.apply_geopolitical_shift(shift);
            self.emit_all(events, geo_events);
            // A war is at least as worth stopping for as a recession.
            self.speed = GameSpeed::Paused;
        }
    }

    /// Expire market modifiers, then fire any seed-driven market
    /// emergence due this month (which stops the clock).
    fn tick_markets(&mut self, events: &mut Vec<GameEvent>) {
        for market in &mut self.markets {
            market.expire_modifiers(self.date);
        }
        let market_events = self.check_market_events();
        if !market_events.is_empty() {
            self.speed = GameSpeed::Paused;
        }
        self.emit_all(events, market_events);
    }

    /// This month's solicitations from every active market. No
    /// reputation gate (M3): visibility is universal, the reputation
    /// question lives in award scoring.
    ///
    /// Each market draws from its own monthly stream, so one market's
    /// volume can never shift another's draws — the year-1 floor can't
    /// be starved by stream reshuffling, and the additive-only property
    /// holds exactly.
    fn generate_monthly_contracts(&mut self, events: &mut Vec<GameEvent>) {
        let econ_mod = self.economy.modifier;
        let mut generated = 0u32;
        for market in self.markets.iter_mut() {
            let mut rng = self.seed.world_query(WorldQuery::MonthlyContracts {
                year: self.date.year, month: self.date.month, market: market.id,
            });
            let cs = contract::generate_market_contracts(
                market, &mut rng, &mut self.next_contract_id,
                self.date, econ_mod, &self.balance.markets,
            );
            generated += cs.len() as u32;
            self.available_contracts.extend(cs);
        }
        if generated > 0 {
            self.sort_available_contracts();
            self.emit(events, GameEvent::ContractsRefreshed { count: generated });
        }
    }

    /// Roll anchor-customer campaign announcements. Seeded per month
    /// like contract generation, so identical runs get identical
    /// programs.
    ///
    /// A customer with a program still putting missions out isn't in the
    /// market for another one. Note this is "still issuing", not "still
    /// flying": once the last mission has been handed over, the market
    /// is free to announce again even though those contracts are
    /// outstanding. Waiting for them to land instead would hold the
    /// market shut through the whole tail of a program — and would do it
    /// to whoever *lost* the block bid just as hard, locking them out
    /// for the years a rival spends flying it.
    fn announce_campaigns(&mut self, events: &mut Vec<GameEvent>) {
        let econ_mod = self.economy.modifier;
        let mut campaign_rng = self.seed.world_query(WorldQuery::MonthlyCampaigns {
            year: self.date.year, month: self.date.month,
        });

        let still_issuing: std::collections::HashSet<crate::contract::MarketId> =
            self.active_campaigns.iter()
                .filter(|c| matches!(c.status, contract::CampaignStatus::Soliciting { .. })
                    || c.missions_issued < c.missions_total)
                .map(|c| c.market_id)
                .collect();
        // Program names are drawn from a small pool, so without this a
        // market can run two "Commercial Resupply Cycle A" programs at
        // once and issue two contracts of the same name and number.
        let mut taken_names: Vec<String> =
            self.active_campaigns.iter().map(|c| c.name.clone()).collect();

        let mut announced: Vec<contract::Campaign> = Vec::new();
        for arch in &self.balance.markets.archetypes {
            let Some(spec) = &arch.campaign else { continue };
            let Some(market) = self.markets.iter().find(|m| m.id == arch.template.id)
            else { continue };
            if !market.active {
                continue;
            }
            // The roll happens either way and its result is dropped if
            // the market is busy, so blocking a program doesn't shift
            // the draws every other archetype sees this month.
            if let Some(campaign) = contract::spawn_campaign(
                market, spec, &mut campaign_rng,
                &mut self.next_campaign_id, self.date, econ_mod,
                &taken_names,
            ) {
                if still_issuing.contains(&campaign.market_id) {
                    continue;
                }
                taken_names.push(campaign.name.clone());
                announced.push(campaign);
            }
        }
        for campaign in announced {
            let market_name = self.markets.iter()
                .find(|m| m.id == campaign.market_id)
                .map(|m| m.name.clone())
                .unwrap_or_default();
            let bid_deadline = match campaign.status {
                contract::CampaignStatus::Soliciting { bid_deadline, .. } => bid_deadline,
                _ => self.date,
            };
            // Same capability rule the bid engine and the contract
            // colours use — a program worth pausing for is one you
            // could actually bid on. A block commitment is a decision,
            // not a ticker item.
            let mission = campaign.mission();
            let liftable = self.can_fly_mission(&mission, campaign.payload_kg);
            if liftable {
                self.speed = GameSpeed::Paused;
            }
            let evt = GameEvent::CampaignAnnounced {
                program: campaign.name.clone(),
                market_name,
                missions: campaign.missions_total,
                payload_kg: campaign.payload_kg,
                destination: campaign.destination_display.clone(),
                bid_deadline,
                liftable,
            };
            self.emit(events, evt);
            self.active_campaigns.push(campaign);
        }
    }

    /// The daily contract market: resolve campaign block bids whose
    /// window closed, then issue due mission contracts (resolution first
    /// so a just-won program issues its first mission the same day);
    /// standing bid rules place the player's automatic bids; sealed bids
    /// whose window closed are awarded (before delivery-deadline expiry —
    /// bid windows are shorter than any delivery deadline); contracts
    /// past deadline expire (player, then competitors' overdue campaign
    /// missions — both feed the program clause); and competitors fly
    /// the awarded contracts that reached their launch day.
    fn tick_market_pipeline(&mut self, events: &mut Vec<GameEvent>) {
        self.resolve_campaign_bids(events);
        self.issue_campaign_contracts(events);
        self.run_bid_rules(events);
        self.resolve_bids(events);
        self.expire_contracts(events);
        self.expire_competitor_campaign_missions(events);
        self.process_competitor_launches(events);
    }

    /// A year without a launch costs reputation, checked each January 1st.
    fn tick_launch_drought(&mut self) {
        let days_since = match self.player_company.last_launch_date {
            Some(last) => last.days_until(&self.date),
            // Never launched: the clock started at the founding date.
            None if self.date != self.start_date => self.start_date.days_until(&self.date),
            None => return,
        };
        if days_since >= 365 {
            self.player_company.reputation.on_year_without_launch(&self.balance.reputation);
        }
    }

    /// The factory floor: a day of work on every order, cost history
    /// and rush bookkeeping for what finished, blocked orders that can
    /// now proceed, auto-build reorders, and team placement — the floor
    /// round-robin (or everything onto a rush job), and every idle
    /// engineer onto a project.
    fn tick_manufacturing(&mut self, events: &mut Vec<GameEvent>) {
        let mfg_events = self.player_company.manufacturing.advance_day(&self.balance.costs);
        for me in mfg_events {
            let evt = match me {
                crate::manufacturing::ManufacturingEvent::EngineBuilt {
                    engine_name, source, build_cost, ..
                } => {
                    // Only player-designed engines have a per-project history.
                    if let EngineSource::PlayerDesign(ep_id) = source {
                        self.player_company.engine_cost_history
                            .entry(ep_id)
                            .or_default()
                            .push(build_cost);
                    }
                    GameEvent::EngineBuilt { engine_name }
                }
                crate::manufacturing::ManufacturingEvent::StageBuilt { stage_name, .. } =>
                    GameEvent::StageBuilt { stage_name },
                crate::manufacturing::ManufacturingEvent::RocketIntegrated {
                    rocket_name, design_id, build_cost, rocket_project_id, ..
                } => {
                    self.player_company.rocket_cost_history
                        .entry(design_id)
                        .or_default()
                        .push(build_cost);
                    // A rush job is over the moment its rocket exists — not
                    // when the project's whole queue drains, or a second
                    // build behind the urgent one would keep the teams
                    // hostage after the deadline was already met.
                    self.player_company.rush_projects.remove(&rocket_project_id);
                    GameEvent::RocketIntegrated { rocket_name }
                }
                crate::manufacturing::ManufacturingEvent::RetrofitComplete { name, .. } =>
                    GameEvent::RetrofitComplete { item: name },
                crate::manufacturing::ManufacturingEvent::StageRefurbished { stage_name, flights, .. } =>
                    GameEvent::StageRefurbished { stage_name, flights },
            };
            self.emit(events, evt);
        }

        self.player_company.try_unblock_manufacturing_orders();

        let auto_events = self.player_company.auto_reorder_rockets(&self.balance);
        self.emit_all(events, auto_events);
        let retrofit_events = self.player_company.auto_retrofit(&self.balance);
        self.emit_all(events, retrofit_events);

        // A rush job is over once its last order has left the queue —
        // clear before assigning, so the floor goes back to normal on the
        // same tick the rocket lands in inventory.
        self.player_company.clear_finished_rush_jobs();
        self.player_company.assign_manufacturing_teams();
        // An idle engineer is pure burn.
        self.player_company.auto_assign_idle_engineering_teams();
    }

    /// Stop the clock once when the floor has teams but nothing they
    /// can work on; re-arm the warning as soon as there is work again.
    fn tick_idle_manufacturing_pause(&mut self, events: &mut Vec<GameEvent>) {
        if !self.player_company.manufacturing_teams.is_empty()
            && !self.player_company.has_actionable_manufacturing_orders()
            && !self.player_company.notified_manufacturing_idle
        {
            self.speed = GameSpeed::Paused;
            self.player_company.notified_manufacturing_idle = true;
            self.emit(events, GameEvent::ManufacturingIdle);
        }
        if self.player_company.has_actionable_manufacturing_orders() {
            self.player_company.notified_manufacturing_idle = false;
        }
    }

    /// Start revisions on projects that have discovered flaws and are
    /// set to auto-revise. Runs after the day's research tick, so a flaw
    /// discovered today starts its revision today. `start_revision`
    /// itself refuses anything not in Testing.
    ///
    /// Deliberately opt-out rather than unconditional: a revision bumps
    /// the project's `revision`, which is stamped onto build orders and
    /// inventory items, so it partially resets the production learning
    /// curve. A player mid-production run may prefer to keep flying a
    /// known-flawed design.
    fn auto_revise_projects(&mut self, events: &mut Vec<GameEvent>) {
        let due: Vec<(crate::project::ProjectRef, String)> = self.player_company.projects()
            .filter(|p| p.auto_revise() && p.discovered_flaw_count() > 0)
            .map(|p| (p.project_ref(), p.name().to_string()))
            .collect();
        let mut started: Vec<(String, usize)> = Vec::new();
        for (r, name) in due {
            if let Some(plan) = self.player_company.start_revision(r) {
                started.push((name, plan.flaws));
            }
        }

        for (project_name, flaw_count) in started {
            let evt = GameEvent::AutoRevisionStarted { project_name, flaw_count };
            self.emit(events, evt);
        }
    }
}
