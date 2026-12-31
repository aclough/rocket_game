//! The hand-written markets: the eight that open the game and the
//! event-driven templates the archetypes realise from.

use super::*;

pub const MARKET_GEO_COMSATS: MarketId = MarketId(1);
pub const MARKET_GOV_SCIENCE: MarketId = MarketId(2);
/// Small satellites buying their own launch. The archetype key stays
/// `market_rideshare` (it seeds the world's growth draw and is in
/// saves); the market was renamed when it stopped pricing by the
/// kilogram alone (24_STRATEGIES.md step 5).
pub const MARKET_SMALLSAT: MarketId = MarketId(3);
pub const MARKET_COTS: MarketId = MarketId(4);
pub const MARKET_LEO_CONSTELLATION: MarketId = MarketId(5);
pub const MARKET_MEO_CONSTELLATION: MarketId = MarketId(6);
pub const MARKET_NSSL: MarketId = MarketId(7);
pub const MARKET_EARTH_OBS: MarketId = MarketId(8);
/// The EDL programs (25_2_EDL_CORE.md §2.5): campaign-only markets whose
/// steady volume is zero.
pub const MARKET_LUNAR_SURFACE: MarketId = MarketId(9);
pub const MARKET_ORBITAL_FOUNDRY: MarketId = MarketId(10);
pub const MARKET_PROSPECTOR: MarketId = MarketId(11);
pub const MARKET_COTS_DOWNMASS: MarketId = MarketId(12);

/// A sample order from an asteroid. The round trip is 380 days to Bennu
/// and 480 to Eros.
fn asteroid_sample(from: &str) -> Option<SampleOrder> {
    Some(SampleOrder {
        collect: crate::cargo::Collect { kind: crate::cargo::CargoKind::AsteroidRegolith, from: crate::location::LocationId::of(from) },
        payload_step_kg: 5.0,
        program_names: vec!["Regolith Return".into(), "Core Sample Series".into(), "Ore Grade Survey".into()],
        interval_days_range: (660, 840),
    })
}

/// Create the markets that are active at game start.
pub fn initial_markets() -> Vec<Market> {
    vec![
        Market {
            id: MARKET_GEO_COMSATS,
            name: "GEO Communications".into(),
            description: "Commercial geostationary communications satellites".into(),
            active: true,
            base_volume: 1.5,
            destinations: vec![
                MarketDestination {
                    location_id: "gto".into(), display_name: "GTO".into(),
                    min_payload_kg: 2_000.0, max_payload_kg: 7_000.0,
                    rate_per_kg: 40_000.0, weight: 0.6, min_payment: 0.0, return_via: None, sample: None,
                },
                MarketDestination {
                    location_id: "geo".into(), display_name: "GEO".into(),
                    min_payload_kg: 2_000.0, max_payload_kg: 5_000.0,
                    rate_per_kg: 80_000.0, weight: 0.4, min_payment: 0.0, return_via: None, sample: None,
                },
            ],
            rep_target: 50.0,
            w_cost: 0.6,
            w_rep: 0.4,
            budget_tolerance: 1.2,
            economy_sensitivity: EconomySensitivity::Moderate,
            name_prefixes: vec!["ComSat".into(), "BroadcastSat".into(), "RelaySat".into()],
            modifiers: Vec::new(),
            annual_growth: 0.0,
            activation_date: None,
            deadline_days: Some((90, 240)),
            failure_severity: 1.2,
            cadence: Cadence::Steady,
            volume_accumulator: 0.0,
        },
        Market {
            id: MARKET_GOV_SCIENCE,
            name: "Government Science".into(),
            description: "NASA, ESA and other agency science missions".into(),
            active: true,
            base_volume: 0.3,
            destinations: vec![
                MarketDestination {
                    location_id: "leo".into(), display_name: "LEO".into(),
                    min_payload_kg: 500.0, max_payload_kg: 5_000.0,
                    rate_per_kg: 50_000.0, weight: 0.3, min_payment: 0.0, return_via: None, sample: None,
                },
                MarketDestination {
                    location_id: "sso".into(), display_name: "SSO".into(),
                    min_payload_kg: 500.0, max_payload_kg: 3_000.0,
                    rate_per_kg: 60_000.0, weight: 0.3, min_payment: 0.0, return_via: None, sample: None,
                },
                MarketDestination {
                    location_id: "l1".into(), display_name: "L1".into(),
                    min_payload_kg: 200.0, max_payload_kg: 3_000.0,
                    rate_per_kg: 80_000.0, weight: 0.15, min_payment: 0.0, return_via: None, sample: None,
                },
                MarketDestination {
                    location_id: "l2".into(), display_name: "L2".into(),
                    min_payload_kg: 200.0, max_payload_kg: 3_000.0,
                    rate_per_kg: 80_000.0, weight: 0.15, min_payment: 0.0, return_via: None, sample: None,
                },
                MarketDestination {
                    location_id: "lunar_orbit".into(), display_name: "Lunar Orbit".into(),
                    min_payload_kg: 200.0, max_payload_kg: 2_000.0,
                    rate_per_kg: 120_000.0, weight: 0.1, min_payment: 0.0, return_via: None, sample: None,
                },
            ],
            rep_target: 40.0,
            w_cost: 0.4,
            w_rep: 0.6,
            budget_tolerance: 1.3,
            economy_sensitivity: EconomySensitivity::Low,
            name_prefixes: vec!["Observatory".into(), "SciSat".into(), "Probe".into(), "WeatherSat".into()],
            modifiers: Vec::new(),
            annual_growth: 0.0,
            activation_date: None,
            deadline_days: Some((120, 360)),
            failure_severity: 0.7,
            cadence: Cadence::Steady,
            volume_accumulator: 0.0,
        },
        Market {
            id: MARKET_SMALLSAT,
            name: "Smallsat Launch".into(),
            description: "Universities, startups, and small agencies buying a dedicated ride for CubeSats and microsats to their own orbit".into(),
            active: true,
            base_volume: 0.5,
            // Priced per kilogram above a per-launch floor: below ~250 kg
            // the customer is buying the rocket (Electron: ~$7.5M a
            // flight whatever the mass), above it the kilograms.
            destinations: vec![
                MarketDestination {
                    location_id: "leo".into(), display_name: "LEO".into(),
                    min_payload_kg: 50.0, max_payload_kg: 500.0,
                    rate_per_kg: 25_000.0, weight: 0.6, min_payment: 6_000_000.0, return_via: None, sample: None,
                },
                MarketDestination {
                    location_id: "sso".into(), display_name: "SSO".into(),
                    min_payload_kg: 50.0, max_payload_kg: 300.0,
                    rate_per_kg: 40_000.0, weight: 0.4, min_payment: 7_500_000.0, return_via: None, sample: None,
                },
            ],
            rep_target: -10.0,
            w_cost: 0.8,
            w_rep: 0.2,
            budget_tolerance: 1.15,
            economy_sensitivity: EconomySensitivity::Moderate,
            name_prefixes: vec!["CubeSat Bundle".into(), "University Payload".into(), "TechDemo".into()],
            modifiers: Vec::new(),
            annual_growth: 0.0,
            activation_date: None,
            deadline_days: Some((60, 150)),
            failure_severity: 1.0,
            cadence: Cadence::Steady,
            volume_accumulator: 0.0,
        },
        // A government lander program, there from the start and the first
        // reason to build a landing stage (25_2_EDL_CORE.md §2.5).
        // Campaign-only: no steady volume. Priced over what the same launch
        // earns from GEO — a kilogram landed takes some 3.5 to lunar
        // orbit — with a lander's research spread on 3-5 flights.
        Market {
            id: MARKET_LUNAR_SURFACE,
            name: "Lunar Surface Program".into(),
            description: "Government payloads set down on the Moon: a lander with a \
                          landing burn and legs. Failures draw hearings".into(),
            active: true,
            base_volume: 0.0,
            destinations: vec![
                MarketDestination {
                    location_id: "lunar_surface".into(), display_name: "Lunar Surface".into(),
                    min_payload_kg: 500.0, max_payload_kg: 2_000.0,
                    rate_per_kg: 350_000.0, weight: 1.0, min_payment: 200_000_000.0,
                    return_via: None, sample: None,
                },
            ],
            rep_target: 50.0,
            w_cost: 0.5,
            w_rep: 0.5,
            budget_tolerance: 1.25,
            economy_sensitivity: EconomySensitivity::Low,
            name_prefixes: vec!["Lunar Lander".into(), "Surface Science".into()],
            modifiers: Vec::new(),
            annual_growth: 0.0,
            activation_date: None,
            deadline_days: Some((180, 360)),
            failure_severity: 1.8,
            cadence: Cadence::Steady,
            volume_accumulator: 0.0,
        },
    ]
}

/// Market templates for event-opened markets (created inactive).
pub fn event_market_templates() -> Vec<Market> {
    vec![
        Market {
            id: MARKET_COTS,
            name: "NASA Crew & Cargo".into(),
            description: "ISS resupply and crew rotation under commercial contract. \
                          Crew-adjacent missions: failures end careers".into(),
            active: false,
            base_volume: 0.5,
            destinations: vec![
                MarketDestination {
                    location_id: "leo".into(), display_name: "LEO".into(),
                    min_payload_kg: 2_000.0, max_payload_kg: 6_000.0,
                    rate_per_kg: 40_000.0, weight: 1.0, min_payment: 0.0, return_via: None, sample: None,
                },
            ],
            rep_target: 60.0,
            w_cost: 0.5,
            w_rep: 0.5,
            budget_tolerance: 1.25,
            economy_sensitivity: EconomySensitivity::Low,
            name_prefixes: vec!["ISS Resupply".into(), "Station Cargo".into(), "Crew Rotation".into()],
            modifiers: Vec::new(),
            annual_growth: 0.0,
            activation_date: None,
            deadline_days: Some((90, 270)),
            failure_severity: 2.0,
            cadence: Cadence::Steady,
            volume_accumulator: 0.0,
        },
        Market {
            id: MARKET_LEO_CONSTELLATION,
            name: "LEO Constellation".into(),
            description: "Broadband internet constellation deployment".into(),
            active: false,
            base_volume: 1.0,
            destinations: vec![
                MarketDestination {
                    location_id: "leo".into(), display_name: "LEO".into(),
                    min_payload_kg: 500.0, max_payload_kg: 5_000.0,
                    rate_per_kg: 15_000.0, weight: 0.6, min_payment: 0.0, return_via: None, sample: None,
                },
                MarketDestination {
                    location_id: "sso".into(), display_name: "SSO".into(),
                    min_payload_kg: 500.0, max_payload_kg: 3_000.0,
                    rate_per_kg: 20_000.0, weight: 0.4, min_payment: 0.0, return_via: None, sample: None,
                },
            ],
            rep_target: 20.0,
            w_cost: 0.8,
            w_rep: 0.2,
            budget_tolerance: 1.15,
            economy_sensitivity: EconomySensitivity::High,
            name_prefixes: vec!["Constellation Batch".into(), "LEO Deploy".into(), "Network Sat".into()],
            modifiers: Vec::new(),
            annual_growth: 0.0,
            activation_date: None,
            deadline_days: Some((60, 180)),
            failure_severity: 1.0,
            cadence: Cadence::Burst { burst_chance: 0.2 },
            volume_accumulator: 0.0,
        },
        Market {
            id: MARKET_MEO_CONSTELLATION,
            name: "MEO Constellation".into(),
            description: "Navigation and communications constellation in medium Earth orbit".into(),
            active: false,
            base_volume: 0.7,
            destinations: vec![
                MarketDestination {
                    location_id: "meo".into(), display_name: "MEO".into(),
                    min_payload_kg: 500.0, max_payload_kg: 3_000.0,
                    rate_per_kg: 25_000.0, weight: 1.0, min_payment: 0.0, return_via: None, sample: None,
                },
            ],
            rep_target: 30.0,
            w_cost: 0.8,
            w_rep: 0.2,
            budget_tolerance: 1.15,
            economy_sensitivity: EconomySensitivity::High,
            name_prefixes: vec!["NavSat Batch".into(), "MEO Deploy".into(), "Constellation Unit".into()],
            modifiers: Vec::new(),
            annual_growth: 0.0,
            activation_date: None,
            deadline_days: Some((90, 210)),
            failure_severity: 1.0,
            cadence: Cadence::Burst { burst_chance: 0.2 },
            volume_accumulator: 0.0,
        },
        Market {
            id: MARKET_NSSL,
            name: "National Reconnaissance".into(),
            description: "Imaging and signals intelligence satellites for the NRO. \
                          Irreplaceable payloads; failures draw hearings".into(),
            active: false,
            base_volume: 0.3,
            destinations: vec![
                // Reconnaissance flies low and polar. The weighting matters
                // beyond flavour: an ASAT exchange suppresses LEO and SSO
                // for everyone else, and this is the customer whose own
                // satellites were the target.
                MarketDestination {
                    location_id: "leo".into(), display_name: "LEO".into(),
                    min_payload_kg: 1_000.0, max_payload_kg: 10_000.0,
                    rate_per_kg: 60_000.0, weight: 0.4, min_payment: 0.0, return_via: None, sample: None,
                },
                MarketDestination {
                    location_id: "sso".into(), display_name: "SSO".into(),
                    min_payload_kg: 1_000.0, max_payload_kg: 5_000.0,
                    rate_per_kg: 70_000.0, weight: 0.35, min_payment: 0.0, return_via: None, sample: None,
                },
                MarketDestination {
                    location_id: "gto".into(), display_name: "GTO".into(),
                    min_payload_kg: 2_000.0, max_payload_kg: 7_000.0,
                    rate_per_kg: 80_000.0, weight: 0.15, min_payment: 0.0, return_via: None, sample: None,
                },
                MarketDestination {
                    location_id: "geo".into(), display_name: "GEO".into(),
                    min_payload_kg: 2_000.0, max_payload_kg: 5_000.0,
                    rate_per_kg: 150_000.0, weight: 0.1, min_payment: 0.0, return_via: None, sample: None,
                },
            ],
            rep_target: 80.0,
            w_cost: 0.35,
            w_rep: 0.65,
            budget_tolerance: 1.4,
            economy_sensitivity: EconomySensitivity::None,
            name_prefixes: vec!["KEYHOLE Follow-on".into(), "Recon Payload".into(), "Classified Mission".into()],
            modifiers: Vec::new(),
            annual_growth: 0.0,
            activation_date: None,
            deadline_days: Some((120, 360)),
            failure_severity: 1.5,
            cadence: Cadence::Lumpy { quiet_chance: 0.5 },
            volume_accumulator: 0.0,
        },
        Market {
            id: MARKET_EARTH_OBS,
            name: "Earth Observation".into(),
            description: "Imaging, radar, and environmental monitoring satellites".into(),
            active: false,
            base_volume: 0.5,
            destinations: vec![
                // Small imaging satellites buy their own launch too: the
                // same per-launch floors as the smallsat market.
                MarketDestination {
                    location_id: "leo".into(), display_name: "LEO".into(),
                    min_payload_kg: 100.0, max_payload_kg: 1_000.0,
                    rate_per_kg: 25_000.0, weight: 0.4, min_payment: 6_000_000.0, return_via: None, sample: None,
                },
                MarketDestination {
                    location_id: "sso".into(), display_name: "SSO".into(),
                    min_payload_kg: 100.0, max_payload_kg: 800.0,
                    rate_per_kg: 35_000.0, weight: 0.6, min_payment: 7_500_000.0, return_via: None, sample: None,
                },
            ],
            rep_target: 10.0,
            w_cost: 0.75,
            w_rep: 0.25,
            budget_tolerance: 1.15,
            economy_sensitivity: EconomySensitivity::Moderate,
            name_prefixes: vec!["ImagingSat".into(), "RadarSat".into(), "EarthWatch".into()],
            modifiers: Vec::new(),
            annual_growth: 0.0,
            activation_date: None,
            deadline_days: Some((60, 180)),
            failure_severity: 1.0,
            cadence: Cadence::Lumpy { quiet_chance: 0.4 },
            volume_accumulator: 0.0,
        },
        // The return programs (25_2_EDL_CORE.md §2.5): campaign-only
        // markets whose missions come back, so the contract's
        // destination is the surface and the stop is the itinerary. The
        // foundry's floor pays for a whole launch, a capsule and its
        // research over 3-6 flights, and stays under NASA Cargo Return.
        Market {
            id: MARKET_ORBITAL_FOUNDRY,
            name: "Orbital Foundry".into(),
            description: "An orbital manufacturing start-up: fly its furnace to LEO, hold a \
                          month or two, bring the product home".into(),
            active: false,
            base_volume: 0.0,
            destinations: vec![
                MarketDestination {
                    location_id: "earth_surface".into(), display_name: "LEO and back".into(),
                    min_payload_kg: 200.0, max_payload_kg: 600.0,
                    rate_per_kg: 100_000.0, weight: 1.0, min_payment: 45_000_000.0,
                    return_via: Some(ReturnLeg { via: "leo".into(), dwell_days_range: (30, 60) }), sample: None,
                },
            ],
            rep_target: 40.0,
            w_cost: 0.6,
            w_rep: 0.4,
            budget_tolerance: 1.25,
            economy_sensitivity: EconomySensitivity::Moderate,
            name_prefixes: vec!["Foundry Run".into(), "Crystal Furnace".into()],
            modifiers: Vec::new(),
            annual_growth: 0.0,
            activation_date: None,
            deadline_days: Some((120, 240)),
            failure_severity: 1.0,
            cadence: Cadence::Steady,
            volume_accumulator: 0.0,
        },
        Market {
            id: MARKET_PROSPECTOR,
            name: "Asteroid Prospecting".into(),
            description: "A mining company wants its survey package on an asteroid, a long \
                          cruise and a landing with almost no gravity, or a sample of the \
                          asteroid brought home".into(),
            active: false,
            base_volume: 0.0,
            destinations: vec![
                MarketDestination {
                    location_id: "bennu_surface".into(), display_name: "Bennu Surface".into(),
                    min_payload_kg: 300.0, max_payload_kg: 800.0,
                    rate_per_kg: 150_000.0, weight: 0.5, min_payment: 100_000_000.0,
                    return_via: None, sample: None,
                },
                MarketDestination {
                    location_id: "eros_surface".into(), display_name: "Eros Surface".into(),
                    min_payload_kg: 300.0, max_payload_kg: 800.0,
                    rate_per_kg: 150_000.0, weight: 0.5, min_payment: 100_000_000.0,
                    return_via: None, sample: None,
                },
                // Samples, light and well paid: three vehicles in place of
                // one, about a year out and back (28_2_DOCKING_AND_CARGO.md
                // §3.3).
                MarketDestination {
                    location_id: "earth_surface".into(), display_name: "Earth from Bennu".into(),
                    min_payload_kg: 20.0, max_payload_kg: 100.0,
                    rate_per_kg: 3_000_000.0, weight: 0.5, min_payment: 200_000_000.0,
                    return_via: None, sample: asteroid_sample("bennu_surface"),
                },
                MarketDestination {
                    location_id: "earth_surface".into(), display_name: "Earth from Eros".into(),
                    min_payload_kg: 20.0, max_payload_kg: 100.0,
                    rate_per_kg: 3_000_000.0, weight: 0.5, min_payment: 200_000_000.0,
                    return_via: None, sample: asteroid_sample("eros_surface"),
                },
            ],
            rep_target: 60.0,
            w_cost: 0.4,
            w_rep: 0.6,
            budget_tolerance: 1.3,
            economy_sensitivity: EconomySensitivity::Moderate,
            name_prefixes: vec!["Prospector".into()],
            modifiers: Vec::new(),
            annual_growth: 0.0,
            activation_date: None,
            deadline_days: Some((365, 540)),
            failure_severity: 1.8,
            cadence: Cadence::Steady,
            volume_accumulator: 0.0,
        },
        Market {
            id: MARKET_COTS_DOWNMASS,
            name: "NASA Cargo Return".into(),
            description: "Station cargo coming home under commercial contract: up to the \
                          ISS, a month or three berthed, then down in one piece".into(),
            active: false,
            base_volume: 0.0,
            destinations: vec![
                MarketDestination {
                    location_id: "earth_surface".into(), display_name: "ISS and back".into(),
                    min_payload_kg: 500.0, max_payload_kg: 1_500.0,
                    rate_per_kg: 100_000.0, weight: 1.0, min_payment: 50_000_000.0,
                    return_via: Some(ReturnLeg { via: "leo".into(), dwell_days_range: (30, 90) }), sample: None,
                },
            ],
            rep_target: 60.0,
            w_cost: 0.5,
            w_rep: 0.5,
            budget_tolerance: 1.25,
            economy_sensitivity: EconomySensitivity::Low,
            name_prefixes: vec!["Cargo Return".into(), "Downmass".into()],
            modifiers: Vec::new(),
            annual_growth: 0.0,
            activation_date: None,
            deadline_days: Some((90, 270)),
            failure_severity: 1.9,
            cadence: Cadence::Steady,
            volume_accumulator: 0.0,
        },
    ]
}
