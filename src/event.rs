use std::collections::VecDeque;
use std::fmt;

use serde::{Serialize, Deserialize};

use crate::calendar::GameDate;
use crate::project::ProjectKind;

/// Game events — informational records of things that happened.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum GameEvent {
    GameStarted,
    MonthStart,
    TeamHired { name: String },
    /// Something happened to an R&D project — engine, rocket or reactor
    /// alike. See [`ProjectEvent`].
    Project { kind: ProjectKind, name: String, event: ProjectEvent },
    /// A project started revising on its own because its auto-revise
    /// flag is on. `flaw_count` is *discovered* flaws only — the
    /// number the player can already see in the pane.
    AutoRevisionStarted { project_name: String, flaw_count: usize },
    SalariesPaid { amount: f64 },
    InsufficientFunds { shortfall: f64 },
    EngineContracted { engine_name: String },
    // Manufacturing events
    ManufacturingTeamHired { name: String },
    /// A recovery ship bought for downrange flyback landings
    /// (25_3_REUSE.md §2.3).
    RecoveryShipBought { name: String, cost: f64 },
    EngineBuilt { engine_name: String },
    StageBuilt { stage_name: String },
    RocketIntegrated { rocket_name: String },
    RocketBuildOrdered { rocket_name: String, total_cost: f64 },
    ManufacturingIdle,
    // Contracts & launches
    ContractsRefreshed { count: u32 },
    ContractAccepted { contract_name: String },
    ContractExpired { contract_name: String },
    BidPlaced { contract_name: String, amount: f64 },
    ContractAwarded { contract_name: String, amount: f64 },
    BidRejected {
        contract_name: String,
        /// The customer's budget, disclosed once nobody won; 0.0 in
        /// logs from before it was recorded.
        #[serde(default)]
        ceiling: f64,
    },
    /// A solicitation closed with no bids from anyone.
    SolicitationLapsed { contract_name: String, ceiling: f64 },
    /// A competitor won the award. The winning price is public
    /// market news — losing teaches the player the going rate.
    ContractAwardedToCompetitor {
        contract_name: String,
        company: String,
        amount: f64,
        /// The player's losing bid, when they bid — shown alongside
        /// the winning price, and bumps importance.
        player_bid: Option<f64>,
    },
    /// A competitor flew an awarded contract (abstractly).
    CompetitorLaunch { company: String, contract_name: String, success: bool },
    /// A competitor's manufacturing line finished a vehicle.
    CompetitorRocketBuilt { company: String, rocket_name: String },
    LaunchSuccess { rocket_name: String, destination: String },
    LaunchPartialFailure { rocket_name: String, reason: String },
    LaunchFailure { rocket_name: String, reason: String },
    /// Called off at first ignition by a pad-abort flaw; the vehicle is
    /// grounded for `delay_days`.
    LaunchScrubbed { rocket_name: String, reason: String, delay_days: u32 },
    /// The vehicle arrived but its payload was lost at deploy.
    PayloadLost { rocket_name: String, reason: String },
    /// A shelved unit went in for a retrofit to its designs' current flaws.
    RetrofitOrdered { item: String, flaws: u32 },
    /// A retrofit finished; the unit is back on the shelf.
    RetrofitComplete { item: String },
    /// A flown stage went to the shop (25_3_REUSE.md §2.5).
    RefurbishOrdered { stage_name: String, flights: u32, cost: f64 },
    /// A refurbished stage is back on the shelf, ready to fly again.
    StageRefurbished { stage_name: String, flights: u32 },
    PaymentReceived { amount: f64, contract_name: String },
    EngineBuildOrdered { engine_name: String },
    // Flight events
    FlightDeparted { rocket_name: String, destination: String },
    /// A flight ended and the projects whose hardware flew get a flight
    /// review: their next `cycles` testing cycles find what flew far
    /// more easily (22_FLAWS.md §3.2).
    FlightReviewOpened { rocket_name: String, projects: Vec<String>, cycles: u32 },
    FlightArrived { rocket_name: String, destination: String },
    /// A vehicle came down on a surface in one piece; `outcome` is the
    /// landing record's summary ("landed", "hard landing: …").
    Landed { rocket_name: String, destination: String, outcome: String },
    /// A vehicle was lost on the way down to a surface.
    LandingFailed { rocket_name: String, destination: String, reason: String },
    /// A flyback booster came back and is on the shelf again
    /// (25_3_REUSE.md §2.4): how it landed and how often it has flown.
    BoosterRecovered { rocket_name: String, outcome: String, flights: u32 },
    /// A vehicle back on Earth was taken apart for the shelf.
    VehicleRecovered { name: String, stages: u32, damaged: bool },
    /// A flyback booster was lost on its way back.
    BoosterLost { rocket_name: String, reason: String },
    SpacecraftDeployed { spacecraft_name: String, location: String },
    SpacecraftDocked { small: String, large: String, location: String },
    SpacecraftUndocked { payload: String, carrier: String, location: String },
    /// The player took one off the books.
    SpacecraftRemoved { name: String, location: String },
    SpacecraftStranded { rocket_name: String, location: String },
    /// A mission script was launched (28_NONLINEAR_STAGING.md §7.3).
    MissionStarted { mission: String },
    /// A mission script ran to its last step.
    MissionCompleted { mission: String },
    /// A mission script could not go on: `step` is the line of the
    /// listing, 1-based. What survives is handed back to the player.
    MissionStopped { mission: String, step: usize, reason: String },
    /// Vehicle destroyed mid-flight (a catastrophic stage loss broke the
    /// stack apart), as distinct from merely stranded.
    SpacecraftLost { rocket_name: String, location: String, reason: String },
    PowerLost { rocket_name: String, location: String },
    /// Cargo taken aboard where it is found, moved between two docked
    /// vehicles, or put off with nobody waiting for it
    /// (28_2_DOCKING_AND_CARGO.md §3). `cargo` is the lot in words.
    CargoLoaded { spacecraft: String, cargo: String, location: String },
    CargoTransferred { cargo: String, from: String, to: String },
    CargoPutOff { spacecraft: String, cargo: String, location: String },
    /// A lower stage let go to keep the rest powered (26_TODO_SWEEP.md
    /// §5b): dead mass drawing housekeeping the batteries could not
    /// cover.
    StageShedForPower { rocket_name: String, stage_name: String },
    /// A flaw fired on a vehicle in flight or parked. `source` is the
    /// part it belongs to ("Engine FC 2", "Rocket Upgoer 1 S2",
    /// "Reactor …"), as the launch popup already shows; an upper
    /// stage's engine flaws roll here, not on the pad, and used to be
    /// logged as the rocket's own. Empty in events from older saves.
    MidFlightFlawActivated {
        rocket_name: String,
        #[serde(default)]
        source: String,
        flaw_description: String,
        consequence: String,
        /// The moment of the flight it bit at ("booster entry"); empty
        /// for wear, which has none, and in logs from before this.
        #[serde(default)]
        when: String,
    },
    /// Major economic shift affecting the launch market.
    EconomicShift { condition: String, description: String },
    /// An anchor customer announced a multi-mission program and opened
    /// sealed block bidding (one price per mission for the whole block).
    /// `liftable` = some player Testing design can carry the payload —
    /// those announcements are a pausing decision point; the rest are
    /// background market news.
    CampaignAnnounced {
        program: String,
        market_name: String,
        missions: u32,
        payload_kg: f64,
        destination: String,
        bid_deadline: crate::calendar::GameDate,
        liftable: bool,
    },
    /// The player sealed a block bid on a campaign (per-mission price).
    CampaignBidPlaced { program: String, amount: f64, missions: u32 },
    /// The player won a campaign: every mission will issue pre-accepted
    /// at this per-mission price.
    CampaignAwarded { program: String, amount: f64, missions: u32 },
    /// The player's block bid exceeded the customer's (undisclosed)
    /// budget and the program found no launcher — it lapses.
    CampaignBidRejected {
        program: String,
        #[serde(default)]
        ceiling: f64,
    },
    /// A program closed with no block bids from anyone.
    CampaignLapsed { program: String, ceiling: f64 },
    /// A competitor won the whole program. The per-mission price is
    /// public market news; `player_bid` is set when the player bid
    /// and lost.
    CampaignAwardedToCompetitor {
        program: String,
        company: String,
        amount: f64,
        missions: u32,
        player_bid: Option<f64>,
    },
    /// A won campaign issued its next mission as a pre-accepted
    /// contract at the block price.
    CampaignMissionIssued { contract_name: String, amount: f64 },
    /// A program's winner let a mission expire — a strike against the
    /// program clause (`misses`/`max_misses` used).
    CampaignMissionMissed {
        program: String,
        company: String,
        contract_name: String,
        misses: u32,
        max_misses: u32,
    },
    /// The customer cancelled the remainder of a program after too
    /// many missed missions.
    CampaignCancelled {
        program: String,
        company: String,
        by_player: bool,
        missions_remaining: u32,
    },
}

/// What happened to an R&D project. One vocabulary for every kind of
/// design; the kind and the design's name ride alongside on
/// `GameEvent::Project`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ProjectEvent {
    DesignStarted,
    DesignComplete,
    FlawDiscovered {
        description: String,
        #[serde(default)]
        found_by: crate::flaw::FoundBy,
    },
    RevisionComplete,
    ImprovementDiscovered { description: String },
    ImprovementActualized { description: String },
    /// A freshly completed design inherited its technology's deficiencies.
    TechDeficienciesFound { tech_name: String, deficiencies: String },
    /// A revision attempt on a deficiency failed.
    TechDeficiencyUnresolved { description: String },
    /// The player modified an existing project's tankage / power
    /// (rockets only today). `new_flaw` is true when the modification
    /// roll introduced a fresh undiscovered flaw.
    DesignModified { new_flaw: bool },
    /// A variant of `parent` (26_1_VARIANTS.md): the parent's drawings
    /// and, by hardware, its flaws.
    VariantStarted { parent: String },
}

impl GameEvent {
    /// A project event for `name`, a design of `kind`.
    pub fn project(kind: ProjectKind, name: impl Into<String>, event: ProjectEvent) -> Self {
        GameEvent::Project { kind, name: name.into(), event }
    }
}

impl fmt::Display for GameEvent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            GameEvent::GameStarted => write!(f, "Company founded"),
            GameEvent::MonthStart => write!(f, "New month"),
            GameEvent::TeamHired { name } => write!(f, "Hired team: {}", name),
            GameEvent::Project { kind, name, event } => {
                let k = kind.label();
                match event {
                    ProjectEvent::DesignStarted =>
                        write!(f, "Started {} design: {}", kind.noun(), name),
                    ProjectEvent::VariantStarted { parent } =>
                        write!(f, "Started {} design: {}, a variant of {}", kind.noun(), name, parent),
                    ProjectEvent::DesignComplete =>
                        write!(f, "{} design complete: {}", k, name),
                    ProjectEvent::FlawDiscovered { description, found_by } =>
                        write!(f, "{} flaw in {}{}: {}", k, name, found_by.words(), description),
                    ProjectEvent::RevisionComplete =>
                        write!(f, "{} revision complete: {}", k, name),
                    ProjectEvent::ImprovementDiscovered { description } =>
                        write!(f, "Improvement found for {}: {}", name, description),
                    ProjectEvent::ImprovementActualized { description } =>
                        write!(f, "Improvement applied to {}: {}", name, description),
                    ProjectEvent::TechDeficienciesFound { tech_name, deficiencies } =>
                        write!(f, "{} deficiencies on {}: {}", tech_name, name, deficiencies),
                    ProjectEvent::TechDeficiencyUnresolved { description } =>
                        write!(f, "{}: {}", name, description),
                    ProjectEvent::DesignModified { new_flaw } => {
                        if *new_flaw {
                            write!(f, "Modified {} — introduced a new design flaw", name)
                        } else {
                            write!(f, "Modified {}", name)
                        }
                    }
                }
            }
            GameEvent::AutoRevisionStarted { project_name, flaw_count } =>
                write!(f, "Auto-revising {}: {} discovered flaw(s)",
                    project_name, flaw_count),
            GameEvent::SalariesPaid { amount } =>
                write!(f, "Salaries paid: ${:.0}", amount),
            GameEvent::InsufficientFunds { shortfall } =>
                write!(f, "Warning: ${:.0} in debt", shortfall),
            GameEvent::EngineContracted { engine_name } =>
                write!(f, "Contracted engine: {}", engine_name),
            GameEvent::ManufacturingTeamHired { name } =>
                write!(f, "Hired manufacturing team: {}", name),
            GameEvent::RecoveryShipBought { name, cost } =>
                write!(f, "Bought {} for ${:.1}M", name, cost / 1e6),
            GameEvent::EngineBuilt { engine_name } =>
                write!(f, "Engine built: {}", engine_name),
            GameEvent::StageBuilt { stage_name } =>
                write!(f, "Stage built: {}", stage_name),
            GameEvent::RocketIntegrated { rocket_name } =>
                write!(f, "Rocket ready: {}", rocket_name),
            GameEvent::RocketBuildOrdered { rocket_name, total_cost } =>
                write!(f, "Ordered build: {} ({})", rocket_name, crate::resources::format_money(*total_cost)),
            GameEvent::ManufacturingIdle =>
                write!(f, "Manufacturing teams idle — no orders to work on"),
            GameEvent::ContractsRefreshed { count } =>
                write!(f, "{} new contract(s) available", count),
            GameEvent::ContractAccepted { contract_name } =>
                write!(f, "Accepted contract: {}", contract_name),
            GameEvent::ContractExpired { contract_name } =>
                write!(f, "Contract expired: {}", contract_name),
            GameEvent::BidPlaced { contract_name, amount } =>
                write!(f, "Bid placed: {} at {}", contract_name, crate::resources::format_money(*amount)),
            GameEvent::ContractAwarded { contract_name, amount } =>
                write!(f, "Contract awarded: {} at {}", contract_name, crate::resources::format_money(*amount)),
            GameEvent::BidRejected { contract_name, ceiling } => {
                write!(f, "No award on {}: the bid exceeded the customer's budget", contract_name)?;
                if *ceiling > 0.0 {
                    write!(f, " of {}", crate::resources::format_money(*ceiling))?;
                }
                Ok(())
            }
            GameEvent::SolicitationLapsed { contract_name, ceiling } =>
                write!(f, "No bids on {}: the customer's budget was {}",
                    contract_name, crate::resources::format_money(*ceiling)),
            GameEvent::ContractAwardedToCompetitor { contract_name, company, amount, player_bid } => {
                match player_bid {
                    Some(b) => write!(f, "Outbid: {} goes to {} at {} (you bid {})",
                        contract_name, company,
                        crate::resources::format_money(*amount),
                        crate::resources::format_money(*b)),
                    None => write!(f, "{} awarded to {} at {}",
                        contract_name, company, crate::resources::format_money(*amount)),
                }
            }
            GameEvent::CompetitorLaunch { company, contract_name, success } => {
                if *success {
                    write!(f, "{} launched {} successfully", company, contract_name)
                } else {
                    write!(f, "{} launch failure — {} lost", company, contract_name)
                }
            }
            GameEvent::CompetitorRocketBuilt { company, rocket_name } =>
                write!(f, "{} rolled out a new {}", company, rocket_name),
            GameEvent::LaunchSuccess { rocket_name, destination } =>
                write!(f, "Launch success: {} to {}", rocket_name, destination),
            GameEvent::LaunchPartialFailure { rocket_name, reason } =>
                write!(f, "Launch partial failure: {} ({})", rocket_name, reason),
            GameEvent::LaunchFailure { rocket_name, reason } =>
                write!(f, "Launch failed: {} ({})", rocket_name, reason),
            GameEvent::PaymentReceived { amount, contract_name } =>
                write!(f, "Payment received: {} for {}",
                    crate::resources::format_money_exact(*amount), contract_name),
            GameEvent::EngineBuildOrdered { engine_name } =>
                write!(f, "Ordered engine build: {}", engine_name),
            GameEvent::FlightDeparted { rocket_name, destination } =>
                write!(f, "Flight departed: {} → {}", rocket_name, destination),
            GameEvent::LaunchScrubbed { rocket_name, reason, delay_days } =>
                write!(f, "Launch scrubbed: {} — {} ({}-day stand-down)", rocket_name, reason, delay_days),
            GameEvent::PayloadLost { rocket_name, reason } =>
                write!(f, "Payload lost at deploy on {}: {}", rocket_name, reason),
            GameEvent::RetrofitOrdered { item, flaws } =>
                write!(f, "Retrofit ordered: {} ({} flaw{} to change)", item, flaws, if *flaws == 1 { "" } else { "s" }),
            GameEvent::RetrofitComplete { item } =>
                write!(f, "Retrofit complete: {} is back on the shelf", item),
            GameEvent::RefurbishOrdered { stage_name, flights, cost } =>
                write!(f, "Refurbishment ordered: {} after flight {} (${:.1}M in parts)", stage_name, flights, cost / 1e6),
            GameEvent::StageRefurbished { stage_name, flights } =>
                write!(f, "Refurbished: {} is ready for flight {}", stage_name, flights + 1),
            GameEvent::FlightReviewOpened { rocket_name, projects, cycles } =>
                write!(f, "Flight review of {}: the next {} test cycles on {} find what flew",
                    rocket_name, cycles, projects.join(", ")),
            GameEvent::FlightArrived { rocket_name, destination } =>
                write!(f, "Flight arrived: {} at {}", rocket_name, destination),
            GameEvent::Landed { rocket_name, destination, outcome } =>
                write!(f, "Landing: {} on {} — {}", rocket_name, destination, outcome),
            GameEvent::LandingFailed { rocket_name, destination, reason } =>
                write!(f, "Vehicle lost landing on {}: {} — {}", destination, rocket_name, reason),
            GameEvent::VehicleRecovered { name, stages, damaged } => write!(
                f, "Recovered: {} — {} stage{} on the shelf to refurbish{}",
                name, stages, if *stages == 1 { "" } else { "s" }, if *damaged { ", damaged" } else { "" },
            ),
            GameEvent::BoosterRecovered { rocket_name, outcome, flights } =>
                write!(f, "Booster recovered: {} — {} (flight {})", rocket_name, outcome, flights),
            GameEvent::BoosterLost { rocket_name, reason } =>
                write!(f, "Booster lost: {} — {}", rocket_name, reason),
            GameEvent::SpacecraftDeployed { spacecraft_name, location } =>
                write!(f, "Deployed: {} at {}", spacecraft_name, location),
            GameEvent::SpacecraftDocked { small, large, location } =>
                write!(f, "Docked: {} onto {} at {}", small, large, location),
            GameEvent::SpacecraftRemoved { name, location } => write!(f, "Removed: {} at {}", name, location),
            GameEvent::SpacecraftUndocked { payload, carrier, location } =>
                write!(f, "Undocked: {} from {} at {}", payload, carrier, location),
            GameEvent::SpacecraftStranded { rocket_name, location } =>
                write!(f, "Spacecraft stranded: {} at {}", rocket_name, location),
            GameEvent::MissionStarted { mission } => write!(f, "Mission started: {}", mission),
            GameEvent::MissionCompleted { mission } => write!(f, "Mission complete: {}", mission),
            GameEvent::MissionStopped { mission, step, reason } =>
                write!(f, "Mission stopped: {} at step {} — {}", mission, step, reason),
            GameEvent::SpacecraftLost { rocket_name, location, reason } =>
                write!(f, "Vehicle destroyed: {} at {} ({})", rocket_name, location, reason),
            GameEvent::PowerLost { rocket_name, location } =>
                write!(f, "Power lost: {} stranded at {} (battery exhausted)",
                    rocket_name, location),
            GameEvent::CargoLoaded { spacecraft, cargo, location } =>
                write!(f, "Loaded at {}: {} aboard {}", location, cargo, spacecraft),
            GameEvent::CargoTransferred { cargo, from, to } =>
                write!(f, "Transferred: {}, {} to {}", cargo, from, to),
            GameEvent::CargoPutOff { spacecraft, cargo, location } =>
                write!(f, "Put off at {}: {} from {}", location, cargo, spacecraft),
            GameEvent::StageShedForPower { rocket_name, stage_name } =>
                write!(f, "{}: {} shed to keep the lights on", rocket_name, stage_name),
            GameEvent::MidFlightFlawActivated { rocket_name, source, flaw_description, consequence, when } => {
                let at = if when.is_empty() { String::new() } else { format!(" at {when}") };
                if source.is_empty() {
                    write!(f, "In-flight flaw on {}{}: {} ({})", rocket_name, at, flaw_description, consequence)
                } else {
                    write!(f, "In-flight flaw on {}{} — {}: {} ({})", rocket_name, at, source, flaw_description, consequence)
                }
            }
            GameEvent::EconomicShift { condition, description } =>
                write!(f, "Economic shift — {}: {}", condition, description),
            GameEvent::CampaignAnnounced {
                program, market_name, missions, payload_kg, destination, bid_deadline, ..
            } =>
                write!(f, "New program: {} ({}) — {} flights of {:.0} kg to {}, block bids close {}",
                    program, market_name, missions, payload_kg, destination, bid_deadline),
            GameEvent::CampaignBidPlaced { program, amount, missions } =>
                write!(f, "Block bid placed: {} at {}/mission x {}",
                    program, crate::resources::format_money(*amount), missions),
            GameEvent::CampaignAwarded { program, amount, missions } =>
                write!(f, "Program won: {} at {}/mission x {}",
                    program, crate::resources::format_money(*amount), missions),
            GameEvent::CampaignBidRejected { program, ceiling } => {
                write!(f, "No award on program {}: the block bid exceeded the customer's budget", program)?;
                if *ceiling > 0.0 {
                    write!(f, " of {} per mission", crate::resources::format_money(*ceiling))?;
                }
                Ok(())
            }
            GameEvent::CampaignLapsed { program, ceiling } =>
                write!(f, "No bids on program {}: the customer's budget was {} per mission",
                    program, crate::resources::format_money(*ceiling)),
            GameEvent::CampaignAwardedToCompetitor { program, company, amount, missions, player_bid } => {
                match player_bid {
                    Some(b) => write!(f, "Outbid: {} program goes to {} at {}/mission x {} (you bid {})",
                        program, company,
                        crate::resources::format_money(*amount), missions,
                        crate::resources::format_money(*b)),
                    None => write!(f, "{} program awarded to {} at {}/mission x {}",
                        program, company, crate::resources::format_money(*amount), missions),
                }
            }
            GameEvent::CampaignMissionIssued { contract_name, amount } =>
                write!(f, "Program mission issued: {} at {}",
                    contract_name, crate::resources::format_money(*amount)),
            GameEvent::CampaignMissionMissed { program, company, contract_name, misses, max_misses } =>
                write!(f, "Program mission missed: {} let {} expire ({} strike {}/{})",
                    company, contract_name, program, misses, max_misses),
            GameEvent::CampaignCancelled { program, company, missions_remaining, .. } =>
                write!(f, "Program cancelled: the customer pulled {} from {} after repeated misses ({} missions forfeited)",
                    program, company, missions_remaining),
        }
    }
}

/// How important an event is, for UI display and pause decisions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum EventImportance {
    /// Routine housekeeping (month ticks). Shown dim.
    Routine,
    /// Notable events worth reading. Shown bright.
    Notable,
    /// Critical events that auto-pause the game and switch to Events tab.
    Critical,
}

impl GameEvent {
    pub fn importance(&self) -> EventImportance {
        match self {
            GameEvent::MonthStart | GameEvent::SalariesPaid { .. }
            | GameEvent::CompetitorRocketBuilt { .. }
            // Every market's unbid solicitations close somewhere every
            // month; the price is for the record, not the feed.
            | GameEvent::SolicitationLapsed { .. }
            | GameEvent::CampaignLapsed { .. } =>
                EventImportance::Routine,
            GameEvent::ContractAwardedToCompetitor { player_bid, .. } => {
                if player_bid.is_some() { EventImportance::Notable } else { EventImportance::Routine }
            }
            GameEvent::CompetitorLaunch { success, .. } => {
                if *success { EventImportance::Routine } else { EventImportance::Notable }
            }
            GameEvent::GameStarted
            | GameEvent::TeamHired { .. }
            | GameEvent::Project { .. }
            | GameEvent::AutoRevisionStarted { .. }
            | GameEvent::InsufficientFunds { .. }
            | GameEvent::EngineContracted { .. }
            | GameEvent::ManufacturingTeamHired { .. }
            | GameEvent::RecoveryShipBought { .. }
            | GameEvent::EngineBuilt { .. }
            | GameEvent::StageBuilt { .. }
            | GameEvent::RocketIntegrated { .. }
            | GameEvent::RocketBuildOrdered { .. }
            | GameEvent::ManufacturingIdle
            | GameEvent::ContractsRefreshed { .. }
            | GameEvent::ContractAccepted { .. }
            | GameEvent::ContractExpired { .. }
            | GameEvent::BidPlaced { .. }
            | GameEvent::ContractAwarded { .. }
            | GameEvent::BidRejected { .. }
            | GameEvent::LaunchSuccess { .. }
            | GameEvent::LaunchPartialFailure { .. }
            | GameEvent::LaunchFailure { .. }
            | GameEvent::PaymentReceived { .. }
            | GameEvent::EngineBuildOrdered { .. }
            | GameEvent::FlightDeparted { .. }
            | GameEvent::FlightReviewOpened { .. }
            | GameEvent::RetrofitOrdered { .. }
            | GameEvent::RetrofitComplete { .. }
            | GameEvent::RefurbishOrdered { .. }
            | GameEvent::StageRefurbished { .. }
            | GameEvent::FlightArrived { .. }
            | GameEvent::Landed { .. }
            | GameEvent::BoosterRecovered { .. }
            | GameEvent::VehicleRecovered { .. }
            | GameEvent::SpacecraftDeployed { .. }
            | GameEvent::SpacecraftDocked { .. }
            | GameEvent::SpacecraftUndocked { .. }
            | GameEvent::SpacecraftRemoved { .. }
            | GameEvent::SpacecraftStranded { .. }
            | GameEvent::MissionStarted { .. }
            | GameEvent::MissionCompleted { .. }
            | GameEvent::CargoLoaded { .. }
            | GameEvent::CargoTransferred { .. }
            | GameEvent::CargoPutOff { .. }
            | GameEvent::PowerLost { .. }
            | GameEvent::StageShedForPower { .. }
            | GameEvent::MidFlightFlawActivated { .. }
            | GameEvent::CampaignBidPlaced { .. }
            | GameEvent::CampaignAwarded { .. }
            | GameEvent::CampaignBidRejected { .. }
            // Losing a program is always news (programs are rare and
            // the price sets the market), unlike routine per-contract
            // competitor awards.
            | GameEvent::CampaignAwardedToCompetitor { .. }
            | GameEvent::CampaignMissionIssued { .. }
            | GameEvent::CampaignMissionMissed { .. }
            | GameEvent::LaunchScrubbed { .. }
            | GameEvent::PayloadLost { .. } => EventImportance::Notable,
            // Losing your own program is a Critical stop-the-presses
            // moment; a competitor fumbling theirs is market news.
            GameEvent::CampaignCancelled { by_player, .. } => {
                if *by_player { EventImportance::Critical } else { EventImportance::Notable }
            }
            // A program you could actually fly is a pausing decision
            // point (the game stops at announcement); one beyond your
            // fleet is background market news.
            GameEvent::CampaignAnnounced { liftable, .. } => {
                if *liftable { EventImportance::Critical } else { EventImportance::Notable }
            }
            GameEvent::SpacecraftLost { .. }
            | GameEvent::MissionStopped { .. }
            | GameEvent::LandingFailed { .. }
            | GameEvent::BoosterLost { .. }
            | GameEvent::EconomicShift { .. } => EventImportance::Critical,
        }
    }
}

/// A timestamped event log with a maximum size (ring buffer).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EventLog {
    events: VecDeque<(GameDate, GameEvent)>,
    max_size: usize,
    /// Monotonic count of every event ever pushed (survives ring-buffer
    /// trimming). Lets headless consumers tally per-tick deltas.
    #[serde(default)]
    total_pushed: u64,
}

impl EventLog {
    pub fn new(max_size: usize) -> Self {
        EventLog {
            events: VecDeque::with_capacity(max_size),
            max_size,
            total_pushed: 0,
        }
    }

    /// Push a new event. If at capacity, the oldest event is dropped.
    pub fn push(&mut self, date: GameDate, event: GameEvent) {
        if self.events.len() >= self.max_size {
            self.events.pop_front();
        }
        self.events.push_back((date, event));
        self.total_pushed += 1;
    }

    /// Monotonic count of every event ever pushed.
    pub fn total_pushed(&self) -> u64 {
        self.total_pushed
    }

    /// Get the N most recent events (newest first).
    pub fn recent(&self, n: usize) -> Vec<&(GameDate, GameEvent)> {
        self.events.iter().rev().take(n).collect()
    }

    /// Total number of events currently stored.
    pub fn len(&self) -> usize {
        self.events.len()
    }

    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    /// Iterate all events oldest-first.
    pub fn iter(&self) -> impl Iterator<Item = &(GameDate, GameEvent)> {
        self.events.iter()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(day: u32) -> GameDate {
        GameDate::new(2001, 1, day)
    }

    #[test]
    fn test_push_and_recent() {
        let mut log = EventLog::new(100);
        log.push(date(1), GameEvent::GameStarted);
        log.push(date(1), GameEvent::MonthStart);
        log.push(date(2), GameEvent::MonthStart);

        assert_eq!(log.len(), 3);

        let recent = log.recent(2);
        assert_eq!(recent.len(), 2);
        // Newest first
        assert_eq!(recent[0].0, date(2));
        assert_eq!(recent[1].0, date(1));
    }

    #[test]
    fn test_ring_buffer() {
        let mut log = EventLog::new(3);
        for d in 1..=5 {
            log.push(date(d), GameEvent::MonthStart);
        }
        assert_eq!(log.len(), 3);
        // Should have days 3, 4, 5
        let all: Vec<_> = log.iter().collect();
        assert_eq!(all[0].0, date(3));
        assert_eq!(all[2].0, date(5));
    }

    #[test]
    fn test_recent_more_than_available() {
        let mut log = EventLog::new(100);
        log.push(date(1), GameEvent::GameStarted);
        let recent = log.recent(10);
        assert_eq!(recent.len(), 1);
    }

    #[test]
    fn test_display_game_started() {
        assert_eq!(GameEvent::GameStarted.to_string(), "Company founded");
    }

    #[test]
    fn test_importance() {
        use super::EventImportance;
        assert_eq!(GameEvent::MonthStart.importance(), EventImportance::Routine);
        assert_eq!(GameEvent::GameStarted.importance(), EventImportance::Notable);
        assert_eq!(GameEvent::TeamHired { name: "test".into() }.importance(), EventImportance::Notable);
    }

    #[test]
    fn test_empty_log() {
        let log = EventLog::new(10);
        assert!(log.is_empty());
        assert_eq!(log.len(), 0);
        assert!(log.recent(5).is_empty());
    }

    /// M5 Task 0: a design-complete event must not disclose how many
    /// flaws the new design has. It used to print the *total* flaw
    /// count — every one of them undiscovered at that moment — which
    /// handed the player the number the whole test/discover loop
    /// exists to hide, and let them compute exactly how long to keep
    /// testing. The count is no longer a field on these events at all,
    /// so it can't come back by accident.
    #[test]
    fn design_complete_events_do_not_disclose_flaw_counts() {
        // Exact strings, not a "contains no digits" heuristic — design
        // names legitimately carry digits ("Mk1", "BLV-1").
        let cases = [
            (GameEvent::project(ProjectKind::Engine, "Mk1", ProjectEvent::DesignComplete),
             "Engine design complete: Mk1"),
            (GameEvent::project(ProjectKind::Rocket, "Smol", ProjectEvent::DesignComplete),
             "Rocket design complete: Smol"),
            (GameEvent::project(ProjectKind::Reactor, "Mk1", ProjectEvent::DesignComplete),
             "Reactor design complete: Mk1"),
        ];
        for (e, want) in &cases {
            let text = e.to_string();
            assert!(
                !text.to_lowercase().contains("flaw"),
                "design-complete event leaks flaw information: {text:?}",
            );
            assert_eq!(&text, want, "nothing may be appended to the name");
        }
    }
}
