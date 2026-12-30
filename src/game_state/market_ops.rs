//! Markets and the award pipeline: contract issue, the standing
//! bid-rule engine, sealed-bid resolution, competitor ticks and
//! abstract launches, expiry, and seed-driven market/tech events.


use crate::contract::{self};
use crate::event::GameEvent;
use crate::rocket_project::RocketProjectId;

use super::*;
use crate::company::BidRule;
use crate::seed::WorldQuery;

/// Where a marginal-cost figure comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CostBasis {
    /// The mean of the design's last five recorded builds.
    BuildHistory,
    /// Materials for a first build, from the order formulas; labour
    /// is not in it.
    MaterialEstimate,
}

/// The facts the Place Bid modal shows; see `GameState::bid_basis`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BidBasis {
    /// The cheapest design that can fly the mission, by name; for a
    /// sample, the cheapest saved mission script.
    pub rocket: Option<String>,
    /// That design's marginal cost and its basis.
    pub cost: Option<(f64, CostBasis)>,
    /// The market's standing margin (the rule's, or the default).
    pub margin: f64,
    /// `round_price(cost × (1 + margin))`, the rule engine's price.
    pub suggested: Option<f64>,
}

/// Who a sealed auction went to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Bidder {
    Player,
    Competitor(usize),
}

/// The outcome of one sealed auction.
struct Auction {
    winner: Option<(Bidder, f64)>,
    /// The player bid, and bid more than the customer would pay.
    player_over_ceiling: bool,
}

impl GameState {
    /// Issue mission contracts for won campaigns whose next issue date
    /// has arrived, and retire campaigns that have issued their last
    /// mission. Soliciting campaigns issue nothing — they're waiting on
    /// bid resolution. The winner's missions arrive **pre-accepted** at
    /// the won block price: the block bid was the acceptance.
    pub(super) fn issue_campaign_contracts(&mut self, events: &mut Vec<GameEvent>) {
        for i in 0..self.active_campaigns.len() {
            // by_player, or the winning competitor's index for a
            // competitor-won program.
            let winner_ci = match &self.active_campaigns[i].status {
                contract::CampaignStatus::Won { by_player: true, .. } => None,
                contract::CampaignStatus::Won { by_player: false, company } => {
                    match self.competitors.iter()
                        .position(|k| k.company.name == *company)
                    {
                        Some(ci) => Some(ci),
                        // Winner vanished (competitor disabled after a
                        // save): missions still tick away, unserved.
                        None => continue,
                    }
                }
                contract::CampaignStatus::Soliciting { .. } => continue,
            };
            while self.active_campaigns[i].missions_issued
                < self.active_campaigns[i].missions_total
                && self.date >= self.active_campaigns[i].next_issue_date
            {
                let campaign = &self.active_campaigns[i];
                let mut c = contract::campaign_contract(
                    campaign, &mut self.next_contract_id, self.date,
                );
                c.status = contract::ContractStatus::Accepted;
                match winner_ci {
                    None => {
                        let evt = GameEvent::CampaignMissionIssued {
                            contract_name: c.name.clone(),
                            amount: c.payment,
                        };
                        self.player_company.add_active_contract(c);
                        self.emit(events, evt);
                    }
                    Some(ci) => {
                        // The winner's missions schedule abstract
                        // launches like any competitor award; the
                        // block award was the news, the launches will
                        // be the rest.
                        self.schedule_competitor_launch(ci, c);
                    }
                }

                let campaign = &mut self.active_campaigns[i];
                campaign.missions_issued += 1;
                campaign.next_issue_date = self.date.add_days(campaign.interval_days);
            }
        }
        // A fully-issued campaign stays tracked until its outstanding
        // missions resolve (fly or expire), so the program clause can
        // still catch a late miss; it retires once nothing references
        // it.
        let outstanding: std::collections::HashSet<contract::CampaignId> =
            self.player_company.active_contracts.iter()
                .chain(self.competitors.iter()
                    .flat_map(|k| k.company.active_contracts.iter()))
                .filter_map(|k| k.campaign_id)
                .collect();
        self.active_campaigns.retain(|c|
            c.missions_issued < c.missions_total || outstanding.contains(&c.id)
        );
    }

    /// Program-clause strike: the winner of `campaign_id` let a
    /// mission expire. Applies the extra reputation hit (on top of the
    /// normal expiry hit the caller already applied), and after
    /// `campaign_max_misses` strikes the customer cancels the
    /// remainder — the campaign is dropped with its unissued missions
    /// and the winner takes the one-time cancellation hit.
    fn campaign_mission_missed(
        &mut self,
        campaign_id: contract::CampaignId,
        contract_name: &str,
        severity: f64,
        events: &mut Vec<GameEvent>,
    ) {
        let Some(idx) = self.active_campaigns.iter()
            .position(|c| c.id == campaign_id)
        else {
            return;
        };
        let (by_player, company_name) = match &self.active_campaigns[idx].status {
            contract::CampaignStatus::Won { by_player, company } =>
                (*by_player, company.clone()),
            _ => return,
        };

        let miss_penalty = self.balance.markets.campaign_miss_rep_penalty;
        let cancel_penalty = self.balance.markets.campaign_cancel_rep_penalty;
        let max_misses = self.balance.markets.campaign_max_misses;
        let rep_cfg = self.balance.reputation.clone();
        let apply_hit = |gs: &mut Self, mult: f64| {
            if mult <= 0.0 {
                return;
            }
            if by_player {
                gs.player_company.reputation.on_contract_expired(&rep_cfg, severity * mult);
            } else if let Some(comp) = gs.competitors.iter_mut()
                .find(|k| k.company.name == company_name)
            {
                comp.company.reputation.on_contract_expired(&rep_cfg, severity * mult);
            }
        };
        apply_hit(self, miss_penalty);

        let campaign = &mut self.active_campaigns[idx];
        campaign.missions_missed += 1;
        let misses = campaign.missions_missed;
        let evt = GameEvent::CampaignMissionMissed {
            program: campaign.name.clone(),
            company: company_name.clone(),
            contract_name: contract_name.to_string(),
            misses,
            max_misses,
        };
        self.emit(events, evt);

        let missions_remaining =
            self.active_campaigns[idx].missions_total - self.active_campaigns[idx].missions_issued;
        if misses >= max_misses && missions_remaining > 0 {
            let campaign = self.active_campaigns.remove(idx);
            apply_hit(self, cancel_penalty);
            let evt = GameEvent::CampaignCancelled {
                program: campaign.name.clone(),
                company: company_name,
                by_player,
                missions_remaining,
            };
            self.emit(events, evt);
        }
    }

    /// Expire competitors' overdue campaign missions. Single awards
    /// reserve a vehicle up front and always fly by their deadline,
    /// but a won program's missions issue on cadence and can outrun
    /// the line — when one expires it costs the normal expiry hit,
    /// leaves the books, drops its scheduled launch, and strikes the
    /// program clause.
    pub(super) fn expire_competitor_campaign_missions(&mut self, events: &mut Vec<GameEvent>) {
        for ci in 0..self.competitors.len() {
            let expired: Vec<(contract::ContractId, contract::CampaignId, String, contract::MarketId)> =
                self.competitors[ci].company.active_contracts.iter()
                    .filter(|c| c.campaign_id.is_some() && self.date > c.deadline)
                    .map(|c| (c.id, c.campaign_id.unwrap(), c.name.clone(), c.market_id))
                    .collect();
            for (cid, campaign_id, name, market_id) in expired {
                let severity = self.market_failure_severity(market_id);
                let comp = &mut self.competitors[ci];
                comp.company.active_contracts.retain(|c| c.id != cid);
                comp.scheduled_launches.retain(|sl| sl.contract_id != cid);
                comp.company.reputation.on_contract_expired(&self.balance.reputation, severity);
                self.campaign_mission_missed(campaign_id, &name, severity, events);
            }
        }
    }

    /// Place (or revise) the player's sealed block bid — one price per
    /// mission, applied to the whole block — on a soliciting campaign.
    /// Returns None if the campaign is unknown, already resolved, or
    /// the bid is not positive.
    pub fn place_campaign_bid(
        &mut self, campaign_id: contract::CampaignId, bid: f64,
    ) -> Option<GameEvent> {
        if bid <= 0.0 {
            return None;
        }
        let campaign = self.active_campaigns.iter_mut()
            .find(|c| c.id == campaign_id)?;
        let contract::CampaignStatus::Soliciting { player_bid, .. } = &mut campaign.status
        else {
            return None;
        };
        *player_bid = Some(bid);
        let evt = GameEvent::CampaignBidPlaced {
            program: campaign.name.clone(),
            amount: bid,
            missions: campaign.missions_total,
        };
        self.log(evt.clone());
        Some(evt)
    }

    /// Resolve campaigns whose block-bid window has closed. Bids are
    /// gathered like single solicitations — the player's sealed price
    /// first, then each competitor's scripted block bid — and scored
    /// once for the whole block with the same logistic formula; ties
    /// break toward the player. The winner's `payment_per_mission`
    /// becomes the won bid and missions start issuing. Unbid programs
    /// lapse quietly — the customer found no launcher.
    pub(super) fn resolve_campaign_bids(&mut self, events: &mut Vec<GameEvent>) {
        let mut i = 0;
        while i < self.active_campaigns.len() {
            let (deadline, ceiling, player_bid) = match self.active_campaigns[i].status {
                contract::CampaignStatus::Soliciting {
                    bid_deadline, budget_ceiling_per_mission, player_bid,
                } => (bid_deadline, budget_ceiling_per_mission, player_bid),
                _ => { i += 1; continue; }
            };
            if self.date <= deadline {
                i += 1;
                continue;
            }

            let campaign = self.active_campaigns[i].clone();
            let auction = self.run_sealed_auction(
                campaign.market_id, ceiling, player_bid,
                |comp| comp.compute_block_bid(&campaign, &self.balance, &self.seed),
            );

            // Block awards land in the same price-discovery history
            // as single solicitations, tagged with the mission count
            // (the amount is per mission).
            let record_date = self.date;
            let record_outcome =
                move |outcome: contract::AwardOutcome, c: &contract::Campaign| {
                    contract::AwardRecord {
                        date: record_date,
                        market_id: c.market_id,
                        contract_name: c.name.clone(),
                        destination: c.destination.clone(),
                        payload_kg: c.payload_kg,
                        missions: Some(c.missions_total),
                        outcome,
                    }
                };
            match auction.winner {
                Some((Bidder::Player, bid)) => {
                    let name = self.player_company.name.clone();
                    let campaign = &mut self.active_campaigns[i];
                    campaign.payment_per_mission = bid;
                    campaign.status = contract::CampaignStatus::Won {
                        by_player: true,
                        company: name,
                    };
                    // First mission issues immediately; the rest follow
                    // on the program's cadence.
                    campaign.next_issue_date = self.date;
                    let evt = GameEvent::CampaignAwarded {
                        program: campaign.name.clone(),
                        amount: bid,
                        missions: campaign.missions_total,
                    };
                    let record = record_outcome(
                        contract::AwardOutcome::PlayerWon { amount: bid },
                        campaign,
                    );
                    self.push_award_record(record);
                    self.emit(events, evt);
                    // Winning a program is a decision point (schedule
                    // builds for the whole block) — stop the clock.
                    self.speed = GameSpeed::Paused;
                    i += 1;
                }
                Some((Bidder::Competitor(ci), bid)) => {
                    let company_name = self.competitors[ci].company.name.clone();
                    let campaign = &mut self.active_campaigns[i];
                    campaign.payment_per_mission = bid;
                    campaign.status = contract::CampaignStatus::Won {
                        by_player: false,
                        company: company_name.clone(),
                    };
                    campaign.next_issue_date = self.date;
                    let evt = GameEvent::CampaignAwardedToCompetitor {
                        program: campaign.name.clone(),
                        company: company_name.clone(),
                        amount: bid,
                        missions: campaign.missions_total,
                        player_bid,
                    };
                    let record = record_outcome(
                        contract::AwardOutcome::CompetitorWon {
                            company: company_name,
                            amount: bid,
                            player_bid,
                        },
                        campaign,
                    );
                    self.push_award_record(record);
                    self.emit(events, evt);
                    i += 1;
                }
                None => {
                    let campaign = self.active_campaigns.remove(i);
                    if auction.player_over_ceiling {
                        // Over budget: no award, and with nobody paid
                        // the customer's per-mission budget is public.
                        let record = record_outcome(
                            contract::AwardOutcome::PlayerRejected {
                                bid: player_bid.unwrap_or(0.0),
                                ceiling,
                            },
                            &campaign,
                        );
                        self.push_award_record(record);
                        let evt = GameEvent::CampaignBidRejected {
                            program: campaign.name.clone(),
                            ceiling,
                        };
                        self.emit(events, evt);
                    } else {
                        // No bid at all: the program lapses with its
                        // budget on the record.
                        let record = record_outcome(
                            contract::AwardOutcome::Lapsed { ceiling }, &campaign,
                        );
                        self.push_award_record(record);
                        let evt = GameEvent::CampaignLapsed {
                            program: campaign.name.clone(),
                            ceiling,
                        };
                        self.emit(events, evt);
                    }
                }
            }
        }
    }

    /// Resolve solicitations whose bid window has closed. With the
    /// player as sole bidder (M3 Task 1), a bid wins iff it fits the
    /// customer's hidden budget; `contract::bid_score` ranks bidders
    /// once DinoSoar enters (Task 2). Unbid solicitations lapse
    /// quietly.
    /// The standing-rule auto-bidder (M3 Task 3). For each unbid
    /// solicitation whose market has an enabled rule: find the
    /// cheapest capable Testing design with real build-cost history,
    /// gate on free stock, and place marginal cost × (1 + margin).
    ///
    /// Free stock = capable rockets in inventory − rockets already
    /// promised (accepted contracts not currently flying, plus
    /// outstanding sealed bids — counting bids goes beyond the bare
    /// awarded-unflown reservation so the engine can never promise
    /// five launches against one rocket). Same gate shape as
    /// DinoSoar's script and, later, other competitors.
    /// Player contracts accepted but not yet on a flight — the
    /// reservation count every readiness gate subtracts from stock.
    pub fn player_accepted_unflown(&self) -> usize {
        let spoken_for = self.contracts_spoken_for();
        self.player_company.active_contracts.iter()
            .filter(|c| matches!(c.status, contract::ContractStatus::Accepted)
                && !spoken_for.contains(&c.id))
            .count()
    }

    /// The player's capable Testing designs for a mission, and the
    /// cheapest mean-of-last-5 marginal cost among those with real
    /// build history. Capability = payload within `markets.bid_payload_margin`
    /// of the physics cap (cached) — the one rule shared by the
    /// bid-rule engine, announcement liftability, and the sim bot's
    /// block bids. Cost is None when no capable design has history.
    pub fn player_capable_cost(
        &mut self, destination: &str, payload_kg: f64,
    ) -> (Vec<RocketProjectId>, Option<f64>) {
        self.player_capable_cost_for(&crate::contract::Mission::to(destination), payload_kg)
    }

    /// `player_capable_cost` for a whole mission (25_2_EDL_CORE.md §2.4).
    pub fn player_capable_cost_for(
        &mut self, mission: &crate::contract::Mission, payload_kg: f64,
    ) -> (Vec<RocketProjectId>, Option<f64>) {
        let mut capable_projects: Vec<RocketProjectId> = Vec::new();
        let mut best_cost: Option<f64> = None;
        for rp in &self.player_company.rocket_projects {
            // `mission_can_serve` is shared with the contract list's
            // colours, so a white row and a placed bid now agree.
            if !self.mission_can_serve(rp, mission, payload_kg) {
                continue;
            }
            capable_projects.push(rp.project_id);
            if let Some(h) = self.player_company.rocket_cost_history.get(&rp.design.id) {
                if !h.is_empty() {
                    let recent = &h[h.len().saturating_sub(5)..];
                    let cost = recent.iter().sum::<f64>() / recent.len() as f64;
                    if best_cost.is_none_or(|b| cost < b) {
                        best_cost = Some(cost);
                    }
                }
            }
        }
        (capable_projects, best_cost)
    }

    /// What a bidder wants in front of them before naming a price for
    /// `available_contracts[index]`: the cheapest design that can fly
    /// it, that design's marginal cost and where the figure comes from,
    /// the market's standing margin, and the price the rule engine would
    /// bid (`round_price(cost × (1 + margin))`). Missing pieces are
    /// `None` rather than guesses.
    pub fn bid_basis(&self, index: usize) -> BidBasis {
        let Some(c) = self.available_contracts.get(index) else {
            return BidBasis::default();
        };
        self.mission_bid_basis(&c.mission(), c.payload_kg, c.market_id)
    }

    /// `bid_basis` for a program: what one of its missions costs.
    pub fn campaign_bid_basis(&self, id: contract::CampaignId) -> BidBasis {
        self.active_campaigns.iter().find(|c| c.id == id)
            .map_or_else(BidBasis::default, |c| self.mission_bid_basis(&c.mission(), c.payload_kg, c.market_id))
    }

    /// One unit's marginal cost: a built design by its record, an
    /// unbuilt one by estimate, so a first bid still has a number to
    /// stand on.
    pub(super) fn unit_cost(&self, rp: &crate::rocket_project::RocketProject) -> (f64, CostBasis) {
        match self.player_company.rocket_cost_history.get(&rp.design.id) {
            Some(h) if !h.is_empty() => {
                let recent = &h[h.len().saturating_sub(5)..];
                (recent.iter().sum::<f64>() / recent.len() as f64, CostBasis::BuildHistory)
            }
            _ => (self.player_company.estimated_build_cost(rp, &self.balance), CostBasis::MaterialEstimate),
        }
    }

    fn mission_bid_basis(&self, mission: &contract::Mission, payload_kg: f64, market_id: contract::MarketId) -> BidBasis {
        let margin = self.player_company.bid_rules.get(&market_id)
            .map_or(BidRule::default().margin, |r| r.margin);
        // Cheapest capable design, or script where it takes one.
        let best = if mission.collect.is_some() {
            self.script_for_mission(mission, payload_kg).map(|(script, cost, basis)| (script.name.clone(), cost, basis))
        } else {
            self.player_company.rocket_projects.iter().filter(|rp| self.mission_can_serve(rp, mission, payload_kg))
                .map(|rp| {
                    let (cost, basis) = self.unit_cost(rp);
                    (rp.design.name.clone(), cost, basis)
                }).min_by(|a, b| a.1.total_cmp(&b.1))
        };
        match best {
            Some((rocket, cost, basis)) => BidBasis {
                rocket: Some(rocket),
                cost: Some((cost, basis)),
                margin,
                suggested: Some(contract::round_price(cost * (1.0 + margin))),
            },
            None => BidBasis { rocket: None, cost: None, margin, suggested: None },
        }
    }

    pub(super) fn run_bid_rules(&mut self, events: &mut Vec<GameEvent>) {
        if self.player_company.bid_rules.is_empty() {
            return;
        }
        let total_stock = self.player_company.manufacturing.inventory.rockets.len();
        if total_stock == 0 {
            return;
        }

        for i in 0..self.available_contracts.len() {
            let (market_id, dest, payload_kg) = {
                let c = &self.available_contracts[i];
                if !c.is_solicitation() || c.player_bid.is_some() {
                    continue;
                }
                (c.market_id, c.mission(), c.payload_kg)
            };
            let Some(rule) = self.player_company.bid_rules.get(&market_id) else {
                continue;
            };
            if !rule.enabled {
                continue;
            }
            let margin = rule.margin;

            // Capable designs (Testing only), and the cheapest real
            // marginal cost among those that have been built before.
            // No cost history → no cost basis → no bid.
            let (capable_projects, best_cost) = self.player_capable_cost_for(&dest, payload_kg);
            let Some(cost) = best_cost else { continue };

            // Readiness gate: free stock must cover this new bid. Shared
            // with the contract list, which paints a contract amber rather
            // than white when this is what's holding a bid back.
            if self.free_capable_stock(&capable_projects) == 0 {
                continue;
            }

            let bid = contract::round_price(cost * (1.0 + margin));
            if bid <= 0.0 {
                continue;
            }
            if let Some(evt) = self.place_bid(i, bid) {
                events.push(evt);
            }
        }
    }

    pub(super) fn resolve_bids(&mut self, events: &mut Vec<GameEvent>) {
        let mut i = 0;
        while i < self.available_contracts.len() {
            let due = {
                let c = &self.available_contracts[i];
                c.bid_deadline.is_some_and(|bd| self.date > bd)
            };
            if !due {
                i += 1;
                continue;
            }
            let mut c = self.available_contracts.remove(i);

            let auction = self.run_sealed_auction(
                c.market_id, c.budget_ceiling, c.player_bid,
                |comp| comp.compute_bid(&c, &self.balance, &self.seed),
            );

            let record_date = self.date;
            let record_outcome = move |outcome: contract::AwardOutcome, c: &contract::Contract| {
                contract::AwardRecord {
                    date: record_date,
                    market_id: c.market_id,
                    contract_name: c.name.clone(),
                    destination: c.destination.clone(),
                    payload_kg: c.payload_kg,
                    missions: None,
                    outcome,
                }
            };
            match auction.winner {
                Some((Bidder::Player, bid)) => {
                    let record = record_outcome(
                        contract::AwardOutcome::PlayerWon { amount: bid }, &c,
                    );
                    self.push_award_record(record);
                    c.payment = bid;
                    c.status = contract::ContractStatus::Accepted;
                    let evt = GameEvent::ContractAwarded {
                        contract_name: c.name.clone(),
                        amount: bid,
                    };
                    self.player_company.add_active_contract(c);
                    self.emit(events, evt);
                    // Winning a contract is a decision point (schedule
                    // the launch, adjust rules) — stop the clock.
                    self.speed = GameSpeed::Paused;
                }
                Some((Bidder::Competitor(ci), bid)) => {
                    let company_name = self.competitors[ci].company.name.clone();
                    let record = record_outcome(
                        contract::AwardOutcome::CompetitorWon {
                            company: company_name.clone(),
                            amount: bid,
                            player_bid: c.player_bid,
                        },
                        &c,
                    );
                    self.push_award_record(record);
                    c.payment = bid;
                    c.status = contract::ContractStatus::Accepted;
                    let evt = GameEvent::ContractAwardedToCompetitor {
                        contract_name: c.name.clone(),
                        company: company_name,
                        amount: bid,
                        player_bid: c.player_bid,
                    };
                    self.schedule_competitor_launch(ci, c);
                    self.emit(events, evt);
                }
                None if auction.player_over_ceiling => {
                    // Over budget: no award, and with nobody paid the
                    // customer's budget becomes public.
                    let record = record_outcome(
                        contract::AwardOutcome::PlayerRejected {
                            bid: c.player_bid.unwrap_or(0.0),
                            ceiling: c.budget_ceiling,
                        },
                        &c,
                    );
                    self.push_award_record(record);
                    let evt = GameEvent::BidRejected {
                        contract_name: c.name.clone(),
                        ceiling: c.budget_ceiling,
                    };
                    self.emit(events, evt);
                }
                None => {
                    // No valid bids: the mission lapses, and its budget
                    // goes on the record so the player learns what work
                    // they could not (yet) fly would have paid.
                    let record = record_outcome(
                        contract::AwardOutcome::Lapsed { ceiling: c.budget_ceiling }, &c,
                    );
                    self.push_award_record(record);
                    let evt = GameEvent::SolicitationLapsed {
                        contract_name: c.name.clone(),
                        ceiling: c.budget_ceiling,
                    };
                    self.emit(events, evt);
                }
            }
        }
    }

    /// Score the sealed bids on one solicitation or program block. The
    /// player's price is considered first, then each competitor's, all
    /// against the customer's hidden `ceiling`; the highest
    /// `contract::bid_score` wins, and ties go to the earlier entry, so
    /// an exactly-matched player never loses to a coin flip. Bids over
    /// the ceiling never score; the player's is remembered as rejected.
    fn run_sealed_auction(
        &self,
        market_id: contract::MarketId,
        ceiling: f64,
        player_bid: Option<f64>,
        competitor_bid: impl Fn(&crate::competitor::Competitor) -> Option<f64>,
    ) -> Auction {
        let market = self.markets.iter().find(|m| m.id == market_id);
        let rep_scale = self.balance.markets.rep_scale;
        let score = |bid: f64, rep: f64| {
            market.map_or(0.0, |m| contract::bid_score(bid, ceiling, rep, m, rep_scale))
        };

        let mut auction = Auction { winner: None, player_over_ceiling: false };
        let mut best_score = f64::NEG_INFINITY;
        let mut consider = |who: Bidder, bid: f64, s: f64| {
            if s > best_score {
                best_score = s;
                auction.winner = Some((who, bid));
            }
        };
        if let Some(bid) = player_bid {
            if bid <= ceiling {
                consider(Bidder::Player, bid, score(bid, self.player_company.reputation.total()));
            } else {
                auction.player_over_ceiling = true;
            }
        }
        for (ci, comp) in self.competitors.iter().enumerate() {
            if let Some(bid) = competitor_bid(comp) {
                if bid <= ceiling {
                    consider(Bidder::Competitor(ci), bid, score(bid, comp.company.reputation.total()));
                }
            }
        }
        auction
    }

    /// Book an awarded contract to competitor `ci` and schedule its
    /// abstract launch: the configured lead time out, or the deadline
    /// if that comes first.
    fn schedule_competitor_launch(&mut self, ci: usize, contract: contract::Contract) {
        let launch_date = {
            let d = self.date.add_days(self.balance.competitor.launch_lead_days);
            if d > contract.deadline { contract.deadline } else { d }
        };
        let comp = &mut self.competitors[ci];
        comp.scheduled_launches.push(crate::competitor::ScheduledLaunch {
            contract_id: contract.id,
            launch_date,
        });
        comp.company.active_contracts.push(contract);
    }

    /// Append to the award-history record, dropping the oldest entries
    /// past the cap (bounds save size; ~15 awards/year game-time).
    pub(super) fn push_award_record(&mut self, record: contract::AwardRecord) {
        const AWARD_HISTORY_CAP: usize = 400;
        self.award_history.push(record);
        if self.award_history.len() > AWARD_HISTORY_CAP {
            let excess = self.award_history.len() - AWARD_HISTORY_CAP;
            self.award_history.drain(..excess);
        }
    }

    /// Daily manufacturing tick for scripted competitors: the same
    /// machinery the player runs, with only finished vehicles making
    /// the news.
    pub(super) fn tick_competitors(&mut self, events: &mut Vec<GameEvent>) {
        for ci in 0..self.competitors.len() {
            let comp = &mut self.competitors[ci];
            let mfg_events = comp.company.manufacturing.advance_day(&self.balance.costs);
            let mut news = Vec::new();
            for me in mfg_events {
                if let crate::manufacturing::ManufacturingEvent::RocketIntegrated {
                    design_id, rocket_name, build_cost, ..
                } = me
                {
                    comp.company.rocket_cost_history
                        .entry(design_id)
                        .or_default()
                        .push(build_cost);
                    news.push(GameEvent::CompetitorRocketBuilt {
                        company: comp.company.name.clone(),
                        rocket_name,
                    });
                }
            }
            comp.company.try_unblock_manufacturing_orders();
            // Auto-build events are the competitor's internal
            // bookkeeping, not news.
            let _ = comp.company.auto_reorder_rockets(&self.balance);
            comp.company.assign_manufacturing_teams();
            self.emit_all(events, news);
        }
    }

    /// Fly competitors' awarded contracts whose scheduled day arrived:
    /// consume a real inventory rocket, roll its snapshot flaws once
    /// (per-flight), settle payment and reputation, make the news.
    pub(super) fn process_competitor_launches(&mut self, events: &mut Vec<GameEvent>) {
        use rand::Rng;

        for ci in 0..self.competitors.len() {
            let due: Vec<crate::competitor::ScheduledLaunch> = {
                let comp = &mut self.competitors[ci];
                let mut d = Vec::new();
                let mut j = 0;
                while j < comp.scheduled_launches.len() {
                    if self.date >= comp.scheduled_launches[j].launch_date {
                        d.push(comp.scheduled_launches.remove(j));
                    } else {
                        j += 1;
                    }
                }
                d
            };
            for launch in due {
                let taken = {
                    let comp = &mut self.competitors[ci];
                    let pos = comp.company.active_contracts.iter()
                        .position(|c| c.id == launch.contract_id);
                    let ridx = comp.company.manufacturing.inventory.rockets.iter()
                        .position(|r| r.rocket_project_id == comp.rocket_project_id);
                    match (pos, ridx) {
                        (Some(pos), Some(ridx)) => {
                            let contract = comp.company.active_contracts.remove(pos);
                            let rocket = comp.company.manufacturing.inventory.rockets.remove(ridx);
                            Some((contract, rocket))
                        }
                        (Some(_), None) => {
                            // Out of stock: single awards reserve a
                            // rocket up front, but a won campaign's
                            // missions issue on cadence and can outpace
                            // the line. Retry weekly until a vehicle
                            // integrates (the miss/cancellation clause
                            // in campaign plan Task 3 puts a price on
                            // running this late).
                            comp.scheduled_launches.push(crate::competitor::ScheduledLaunch {
                                contract_id: launch.contract_id,
                                launch_date: self.date.add_days(7),
                            });
                            None
                        }
                        (None, _) => None,
                    }
                };
                let Some((contract, rocket)) = taken else { continue };

                let severity = self.market_failure_severity(contract.market_id);
                let mut rng = self.seed.world_query(WorldQuery::DinoLaunch(contract.id));
                let failed = rocket.rocket_flaws.iter()
                    .any(|fl| rng.gen::<f64>() < fl.activation_chance);

                let comp = &mut self.competitors[ci];
                if failed {
                    comp.company.reputation.on_launch_failure(&self.balance.reputation, severity, true);
                } else {
                    comp.company.credit(contract.payment);
                    comp.company.reputation.on_launch_success(&self.balance.reputation);
                    comp.company.reputation.on_contract_launch(&self.balance.reputation);
                }
                comp.company.last_launch_date = Some(self.date);
                let evt = GameEvent::CompetitorLaunch {
                    company: comp.company.name.clone(),
                    contract_name: contract.name.clone(),
                    success: !failed,
                };
                self.emit(events, evt);
            }
        }
    }

    /// Place (or revise) a sealed bid on an available solicitation.
    /// Returns None if the index is invalid, the contract is
    /// pre-priced (campaign missions, legacy saves), or the bid is
    /// not positive.
    pub fn place_bid(&mut self, index: usize, bid: f64) -> Option<GameEvent> {
        let c = self.available_contracts.get_mut(index)?;
        if !c.is_solicitation() || bid <= 0.0 {
            return None;
        }
        c.player_bid = Some(bid);
        let evt = GameEvent::BidPlaced {
            contract_name: c.name.clone(),
            amount: bid,
        };
        self.log(evt.clone());
        Some(evt)
    }

    /// Expire contracts past their deadline and update reputation.
    pub(super) fn expire_contracts(&mut self, events: &mut Vec<GameEvent>) {
        // Check available contracts
        let mut expired_available = Vec::new();
        for (i, c) in self.available_contracts.iter().enumerate() {
            if self.date > c.deadline {
                expired_available.push(i);
            }
        }
        for i in expired_available.into_iter().rev() {
            self.available_contracts.remove(i);
        }

        // Check accepted contracts on the company
        let mut expired_accepted = Vec::new();
        for (i, c) in self.player_company.active_contracts.iter().enumerate() {
            if self.date > c.deadline {
                expired_accepted.push((i, c.name.clone(), c.market_id, c.campaign_id));
            }
        }
        for (i, name, market_id, campaign_id) in expired_accepted.into_iter().rev() {
            self.player_company.active_contracts.remove(i);
            let severity = self.market_failure_severity(market_id);
            self.player_company.reputation.on_contract_expired(&self.balance.reputation, severity);
            let evt = GameEvent::ContractExpired { contract_name: name.clone() };
            self.emit(events, evt);
            // A missed program mission also strikes the campaign
            // clause on top of the normal expiry hit.
            if let Some(campaign_id) = campaign_id {
                self.campaign_mission_missed(campaign_id, &name, severity, events);
            }
        }
    }

    /// Reputation-penalty severity for a market (1.0 if unknown).
    pub(super) fn market_failure_severity(&self, market_id: contract::MarketId) -> f64 {
        self.markets.iter()
            .find(|m| m.id == market_id)
            .map_or(1.0, |m| m.failure_severity)
    }

    /// Harshest failure severity across the contracts on a manifest
    /// (1.0 when no contracts are aboard, e.g. test-mass flights).
    pub(super) fn manifest_failure_severity(&self, contract_ids: &[contract::ContractId]) -> f64 {
        contract_ids.iter()
            .filter_map(|cid| {
                self.player_company.active_contracts.iter().find(|c| c.id == *cid)
            })
            .map(|c| self.market_failure_severity(c.market_id))
            .fold(1.0, f64::max)
    }

    /// The market's order: by market, so the Contracts tab's headers
    /// group them and the selection index is the list index, then by
    /// the day each leaves the market, soonest first (26_TODO_SWEEP.md
    /// §1), then deadline and id so the order is total.
    pub fn sort_available_contracts(&mut self) {
        self.available_contracts.sort_by_key(|c| (c.market_id.0, c.closes_on(), c.deadline, c.id.0));
    }

    /// Accept a pre-priced contract from the available market
    /// (campaign missions and pre-M3 saves). Solicitations must be
    /// bid on instead — see [`GameState::place_bid`].
    pub fn accept_contract(&mut self, index: usize) -> Option<GameEvent> {
        if index >= self.available_contracts.len()
            || self.available_contracts[index].is_solicitation()
        {
            return None;
        }
        let mut c = self.available_contracts.remove(index);
        let name = c.name.clone();
        c.status = contract::ContractStatus::Accepted;
        self.player_company.add_active_contract(c);
        let evt = GameEvent::ContractAccepted { contract_name: name };
        self.log(evt.clone());
        Some(evt)
    }

    /// Check yearly tech unlock rolls.
    pub(super) fn check_tech_unlocks(&mut self, events: &mut Vec<GameEvent>) {
        use rand::Rng;
        let mut unlocked = Vec::new();
        for tech in &mut self.technologies {
            if tech.unlocked {
                continue;
            }
            let mut rng = self.seed.world_query(WorldQuery::TechUnlock(tech.id, self.date.year));
            let chance = self.balance.technology.unlock_chance(tech.difficulty);
            if rng.gen::<f64>() < chance {
                tech.unlocked = true;
                unlocked.push(GameEvent::EconomicShift {
                    condition: format!("Technology Available: {}", tech.name),
                    description: tech.description.clone(),
                });
            }
        }
        if !unlocked.is_empty() {
            self.speed = GameSpeed::Paused;
        }
        self.emit_all(events, unlocked);
    }

    /// Apply the market consequences of a geopolitical transition.
    ///
    /// Effects are `MarketModifier`s keyed by a stable id, so entering a
    /// state adds them and leaving removes the same ones by name. The
    /// reconnaissance market is exempt from the debris suppression: its
    /// own satellites are the ones being shot down, which is precisely
    /// why it needs more launches, not fewer.
    pub(super) fn apply_geopolitical_shift(
        &mut self, shift: crate::geopolitics::GeopoliticalShift,
    ) -> Vec<GameEvent> {
        use crate::geopolitics::{self as geo, GeopoliticalShift as Shift};
        let mut events = vec![GameEvent::EconomicShift {
            condition: match shift {
                Shift::WarBegins => "Great Power War".into(),
                Shift::WarEscalates => "ASAT Exchange".into(),
                Shift::WarEndsWithoutDebris | Shift::WarEndsIntoReconstitution =>
                    "War Ends".into(),
                Shift::ReconstitutionEnds => "Reconstitution Complete".into(),
            },
            description: shift.flavor().to_string(),
        }];

        let nro = contract::MARKET_NSSL;
        match shift {
            Shift::WarBegins => {
                // The surge is worthless if the player is locked out, so
                // the war opens the market whether or not this world's
                // seed had it emerging at all. Recorded as fired so the
                // ordinary emergence can't announce it again later.
                if let Some(m) = self.markets.iter_mut().find(|m| m.id == nro) {
                    if !m.active {
                        m.active = true;
                        m.activation_date = Some(self.date);
                        events.push(GameEvent::EconomicShift {
                            condition: format!("{} Market Open", m.name),
                            description: "War prompts the DoD to open national \
                                          security bidding to previously excluded \
                                          entrants".into(),
                        });
                    }
                    m.add_modifier(geo::nro_war_modifier(&self.balance.geopolitics));
                }
                if !self.fired_market_events.iter().any(|k| k == "market_nssl") {
                    self.fired_market_events.push("market_nssl".into());
                }
            }
            Shift::WarEscalates => {
                for market in self.markets.iter_mut().filter(|m| m.id != nro) {
                    market.add_modifier(geo::debris_modifier(&self.balance.geopolitics));
                }
            }
            Shift::WarEndsWithoutDebris => {
                Self::drop_modifier(&mut self.markets, geo::MOD_WAR_NRO);
            }
            Shift::WarEndsIntoReconstitution => {
                Self::drop_modifier(&mut self.markets, geo::MOD_WAR_NRO);
                Self::drop_modifier(&mut self.markets, geo::MOD_ASAT_DEBRIS);
                // The replacement wave expires on its own date, but the
                // state machine also clears it — belt and braces, since a
                // long game could outlive either.
                let until = match self.geopolitics {
                    crate::geopolitics::Geopolitics::Reconstitution { until_year } => until_year,
                    _ => self.date.year + 1,
                };
                let end = GameDate { year: until, month: self.date.month, day: self.date.day };
                for market in self.markets.iter_mut().filter(|m| m.id != nro) {
                    market.add_modifier(geo::reconstitution_modifier(end, &self.balance.geopolitics));
                }
            }
            Shift::ReconstitutionEnds => {
                Self::drop_modifier(&mut self.markets, geo::MOD_RECONSTITUTION);
            }
        }
        events
    }

    fn drop_modifier(markets: &mut [contract::Market], id: &str) {
        for market in markets.iter_mut() {
            market.modifiers.retain(|m| m.id != id);
        }
    }

    /// Check seed-driven market emergence and activate markets whose
    /// trigger year has arrived. Presence and timing are recomputed
    /// from the archetype table each call (`world_query` is
    /// order-independent), so the only persistent state is
    /// `fired_market_events` recording actual activations.
    pub(super) fn check_market_events(&mut self) -> Vec<GameEvent> {
        let mut events = Vec::new();

        let realized = contract::realize_markets(&self.seed, &self.balance.markets.archetypes);
        let mut to_fire: Vec<(String, contract::MarketId, String, Vec<contract::CrossEffect>)> =
            Vec::new();
        for (arch, r) in self.balance.markets.archetypes.iter().zip(&realized) {
            let Some(emergence) = &arch.emergence else { continue };
            if !r.present {
                continue;
            }
            let Some(trigger_year) = r.trigger_year else { continue };
            if self.date.year < trigger_year || self.fired_market_events.contains(&arch.key) {
                continue;
            }
            to_fire.push((
                arch.key.clone(),
                arch.template.id,
                emergence.flavor.clone(),
                emergence.cross_effects.clone(),
            ));
        }

        for (key, market_id, flavor, cross_effects) in to_fire {
            if let Some(market) = self.markets.iter_mut().find(|m| m.id == market_id) {
                market.active = true;
                market.activation_date = Some(self.date);
            }
            for ce in &cross_effects {
                if let Some(target) = self.markets.iter_mut().find(|m| m.id == ce.target) {
                    target.add_modifier(ce.modifier.clone());
                }
            }
            let market_name = self.markets.iter()
                .find(|m| m.id == market_id)
                .map(|m| m.name.clone())
                .unwrap_or_default();
            self.fired_market_events.push(key);

            events.push(GameEvent::EconomicShift {
                condition: format!("New Market: {}", market_name),
                description: flavor,
            });
        }

        events
    }
}
