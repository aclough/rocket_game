//! Campaigns: multi-launch block programmes a market announces, bid
//! on as a block and fulfilled contract by contract.

use super::*;

/// Per-market campaign generation parameters: how often an anchor
/// customer announces a multi-flight program, and what its missions
/// look like.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CampaignSpec {
    /// Chance per month (while the market is active and visible) that
    /// a new campaign is announced.
    pub spawn_chance_per_month: f64,
    /// Missions per campaign, drawn uniformly.
    pub mission_count_range: (u32, u32),
    /// Days between mission contract issues, drawn once per campaign.
    pub interval_days_range: (u32, u32),
    /// Block-buy discount off the market rate (0.15 = 15% off),
    /// drawn once per campaign.
    pub discount_range: (f64, f64),
    /// Program name pool ("Meridian Constellation Flight 3").
    pub program_names: Vec<String>,
    /// Days between announcement and block-bid close. Longer than
    /// single-solicitation windows: a program commitment deserves
    /// deliberation time.
    #[serde(default = "default_campaign_bid_window_days")]
    pub bid_window_days: u32,
    /// Days between the announcement and the first mission, drawn once
    /// per campaign (25_2_EDL_CORE.md §2.5): a program announced in 2004
    /// for 2006 is the bidder's two years to design, build and test.
    /// `(0, 0)` issues the first mission on award, as before.
    #[serde(default = "zero_days")]
    pub lead_days_range: (u32, u32),
}

fn default_campaign_bid_window_days() -> u32 {
    30
}

fn zero_days() -> (u32, u32) {
    (0, 0)
}

/// A live anchor-customer program: a block of correlated missions
/// (same payload, destination, and per-mission price) competed as one
/// sealed-bid solicitation, then issued on a fixed cadence to the
/// winner.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Campaign {
    pub id: CampaignId,
    /// Program name (mission contracts are "{name} Flight {n}").
    pub name: String,
    pub market_id: MarketId,
    pub destination: String,
    pub destination_display: String,
    pub payload_kg: f64,
    /// Per-mission price — the single source of truth for campaign
    /// pricing. Holds the hidden discounted reference while bids are
    /// open, then the winning block bid; mission contracts read it at
    /// issue time.
    pub payment_per_mission: f64,
    pub missions_total: u32,
    pub missions_issued: u32,
    /// Missions the winner let expire — the program-clause strike
    /// count. At `campaign_max_misses` the customer cancels the
    /// remainder.
    #[serde(default)]
    pub missions_missed: u32,
    pub next_issue_date: GameDate,
    pub interval_days: u32,
    #[serde(default = "pre_redesign_campaign_status")]
    pub status: CampaignStatus,
    /// A program that brings its missions back (25_2_EDL_CORE.md §2.5):
    /// the stop and the dwell every mission carries.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub itinerary: Option<Itinerary>,
    /// A program of samples: what every mission collects, and where.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub collect: Option<crate::cargo::Collect>,
}

impl Campaign {
    /// The trip each mission of this program is.
    pub fn mission(&self) -> Mission {
        Mission { destination: self.destination.clone(), itinerary: self.itinerary.clone(), collect: self.collect }
    }
}

/// Lifecycle of a campaign after announcement.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum CampaignStatus {
    /// Announced; sealed block bids are open until the deadline. The
    /// per-mission ceiling is hidden from the UI (discovery rule),
    /// like a single solicitation's `budget_ceiling`.
    Soliciting {
        bid_deadline: GameDate,
        budget_ceiling_per_mission: f64,
        player_bid: Option<f64>,
    },
    /// Awarded: missions issue on cadence to the winner at the won
    /// `payment_per_mission`.
    Won { by_player: bool, company: String },
}

/// Serde default for saves written before campaigns were competed.
/// No such save can actually contain a campaign (specs shipped as
/// `None` until the redesign), so treat a hypothetical survivor as a
/// player-won program — the closest analog of the old open-offer flow.
fn pre_redesign_campaign_status() -> CampaignStatus {
    CampaignStatus::Won { by_player: true, company: String::new() }
}

/// Roll a campaign announcement for a market. Consumes the spawn roll
/// and, on success, draws the program's parameters and opens the
/// sealed block-bid window. The hidden discounted reference locks in
/// the announcement-time rate multiplier; the per-mission ceiling
/// follows the same rule as single solicitations
/// (reference × `budget_tolerance`).
/// `taken_names` are program names already in use by live campaigns; the
/// draw avoids them so two concurrent programs can't share a name (and
/// therefore can't issue two contracts called "… Flight 1").
pub fn spawn_campaign(
    market: &Market,
    spec: &CampaignSpec,
    rng: &mut StdRng,
    next_campaign_id: &mut crate::id::IdAllocator<CampaignId>,
    current_date: GameDate,
    economy_modifier: f64,
    taken_names: &[String],
) -> Option<Campaign> {
    if rng.gen::<f64>() >= spec.spawn_chance_per_month {
        return None;
    }
    if spec.program_names.is_empty() {
        return None;
    }
    let dest = pick_destination(market, rng)?;

    let payload_kg = rng.gen_range(dest.min_payload_kg..=dest.max_payload_kg);
    let payload_kg = dest.round_payload(payload_kg);
    let discount = rng.gen_range(spec.discount_range.0..=spec.discount_range.1);
    let rate_mult = market.rate_multiplier(economy_modifier);
    let payment_per_mission =
        round_price((payload_kg * dest.rate_per_kg).max(dest.min_payment) * rate_mult * (1.0 - discount));
    let missions_total =
        rng.gen_range(spec.mission_count_range.0..=spec.mission_count_range.1);
    let (shortest, longest) = dest.sample.as_ref().map_or(spec.interval_days_range, |s| s.interval_days_range);
    let interval_days = rng.gen_range(shortest..=longest);
    // Draws only where there is something to draw, so programs without a
    // lead or a stop roll exactly what they always did.
    let lead_days = if spec.lead_days_range.1 > 0 {
        rng.gen_range(spec.lead_days_range.0..=spec.lead_days_range.1)
    } else {
        0
    };
    let itinerary = dest.draw_itinerary(rng);
    // Prefer a name nobody's using. Falling back to the full pool rather
    // than declining to announce keeps a busy market from going quiet
    // because it ran out of names — with the still-issuing interlock in
    // `advance_month` this shouldn't be reachable anyway, and a duplicate
    // name is a better failure than a missing program.
    let names = dest.sample.as_ref().map_or(&spec.program_names, |s| &s.program_names);
    let free_names: Vec<&String> = names.iter()
        .filter(|n| !taken_names.contains(n))
        .collect();
    let name = if free_names.is_empty() {
        names[rng.gen_range(0..names.len())].clone()
    } else {
        free_names[rng.gen_range(0..free_names.len())].clone()
    };

    let id = next_campaign_id.mint();

    Some(Campaign {
        id,
        name,
        market_id: market.id,
        destination: dest.location_id.clone(),
        destination_display: dest.display_name.clone(),
        payload_kg,
        payment_per_mission,
        missions_total,
        missions_issued: 0,
        missions_missed: 0,
        next_issue_date: current_date.add_days(lead_days),
        interval_days,
        status: CampaignStatus::Soliciting {
            bid_deadline: current_date.add_days(spec.bid_window_days),
            budget_ceiling_per_mission: payment_per_mission * market.budget_tolerance,
            player_bid: None,
        },
        itinerary,
        collect: dest.sample.as_ref().map(|s| s.collect),
    })
}

/// Issue the campaign's next mission as an ordinary offered contract.
/// The caller advances `missions_issued`/`next_issue_date`. A mission
/// expires the day before the next one is issued: a block buy is a
/// cadence, and a resupply flight not flown by the time the next is
/// due is missed, not late.
pub fn campaign_contract(
    campaign: &Campaign,
    next_contract_id: &mut crate::id::IdAllocator<ContractId>,
    current_date: GameDate,
) -> Contract {
    let deadline_days = campaign.interval_days.saturating_sub(1).max(1);
    let id = next_contract_id.mint();

    Contract {
        id,
        name: format!(
            "{} Flight {} to {}",
            campaign.name,
            campaign.missions_issued + 1,
            campaign.destination_display,
        ),
        destination: campaign.destination.clone(),
        payload_kg: campaign.payload_kg,
        payment: campaign.payment_per_mission,
        deadline: current_date.add_days(deadline_days),
        status: ContractStatus::Available,
        market_id: campaign.market_id,
        campaign_id: Some(campaign.id),
        // The block was competed once at announcement; individual
        // missions are pre-priced at the won rate, no per-mission
        // bidding.
        bid_deadline: None,
        budget_ceiling: 0.0,
        player_bid: None,
        itinerary: campaign.itinerary.clone(),
        collect: campaign.collect,
    }
}

#[cfg(test)]
mod edl_tests {
    use super::*;
    use rand::SeedableRng;

    /// A program with a lead issues its first mission that long after
    /// the announcement; a program whose destination comes back carries
    /// the stop and a dwell from the range onto every mission; a program
    /// without either rolls exactly what it always did.
    #[test]
    fn a_program_with_a_lead_and_a_stop_carries_both() {
        let market = crate::contract::event_market_templates().into_iter()
            .find(|m| m.id == crate::contract::MARKET_ORBITAL_FOUNDRY).expect("the foundry");
        let spec = CampaignSpec {
            spawn_chance_per_month: 1.0,
            mission_count_range: (3, 3),
            interval_days_range: (90, 90),
            discount_range: (0.1, 0.1),
            program_names: vec!["Foundry Series A".into()],
            bid_window_days: 45,
            lead_days_range: (365, 730),
        };
        let mut rng = StdRng::seed_from_u64(4);
        let mut ids = crate::id::IdAllocator::<CampaignId>::starting_at(1);
        let today = GameDate::new(2010, 3, 1);
        let c = spawn_campaign(&market, &spec, &mut rng, &mut ids, today, 1.0, &[]).expect("announced");
        let lead = today.days_until(&c.next_issue_date);
        assert!((365..=730).contains(&lead), "lead {lead}");
        let it = c.itinerary.as_ref().expect("a stop");
        assert_eq!(it.via.name(), "leo");
        assert!((30..=60).contains(&it.dwell_days), "{}", it.dwell_days);
        assert_eq!(c.destination, "earth_surface");
        let mut cids = crate::id::IdAllocator::<ContractId>::starting_at(1);
        let mission = campaign_contract(&c, &mut cids, c.next_issue_date);
        assert_eq!(mission.itinerary, c.itinerary);
        assert_eq!(mission.mission().describe(), c.mission().describe());

        // No lead, no stop: the draw is untouched by the new fields.
        let geo = crate::contract::initial_markets().into_iter().find(|m| m.id == crate::contract::MARKET_GEO_COMSATS).unwrap();
        let plain = CampaignSpec { lead_days_range: (0, 0), ..spec.clone() };
        let draw = |spec: &CampaignSpec| {
            let mut rng = StdRng::seed_from_u64(4);
            let mut ids = crate::id::IdAllocator::<CampaignId>::starting_at(1);
            spawn_campaign(&geo, spec, &mut rng, &mut ids, today, 1.0, &[]).expect("announced")
        };
        let a = draw(&plain);
        assert_eq!(a.next_issue_date, today);
        assert!(a.itinerary.is_none());
        let b = draw(&plain);
        assert_eq!(a, b);
    }
}
