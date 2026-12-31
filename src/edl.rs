//! Entry, descent and landing physics (25_2_EDL_CORE.md §2.3): what a
//! landing burn costs and whether a stage can hover, hoverslam or not
//! land at all. The limits are `EdlConfig`; the throttle floors are the
//! engine cycles'.

use crate::balance_config::{EdlConfig, FlybackConfig};
use crate::location::DELTA_V_MAP;
use crate::rocket::RocketDesign;

/// How much of a braking burn's duration is spent fighting gravity: the
/// average sine of the flight-path angle over the descent, mostly
/// horizontal braking with a short vertical finish. Apollo's lunar
/// module paid ~230 m/s of loss on a 1 700 m/s descent at this value.
pub const LANDING_PATH_SINE: f64 = 0.25;

/// The gravity loss of landing on an airless body: `g · t_burn ·
/// sin γ`, with the burn lasting the edge's delta-v over the braking
/// acceleration. Zero where there is nothing to land on, or air to
/// land through (chutes, 25_2 step 4), or no thrust to brake with.
pub fn landing_gravity_loss(to: &str, delta_v: f64, braking_accel_m_s2: f64) -> f64 {
    let Some(props) = DELTA_V_MAP.surface_properties(to) else { return 0.0 };
    if props.has_atmosphere || braking_accel_m_s2 <= 0.0 {
        return 0.0;
    }
    props.gravity_m_s2 * (delta_v / braking_accel_m_s2) * LANDING_PATH_SINE
}

/// What a shielded stage pays to fly an edge by aerobraking instead of
/// burning, m/s: targeting and the deorbit burn. A constant like the
/// landing path factor: the planner has no balance config.
pub const AEROBRAKE_DELTA_V_M_S: f64 = 150.0;

/// Whether `design`'s top group — the one that lands — carries a heat
/// shield.
pub fn shielded_top_stage(design: &RocketDesign) -> bool {
    design.stage_groups.last().is_some_and(|g| g.iter().any(|s| s.heat_shield.is_some()))
}

/// How many pieces of EDL hardware the landing stage carries — landing
/// burn, heat shield, canopy, legs — each its own opportunity for flaws
/// (25_2_EDL_CORE.md §5.1).
pub fn edl_item_count(design: &RocketDesign) -> u32 {
    design.stage_groups.last().and_then(|g| g.first()).map_or(0, |s| {
        s.landing.is_some() as u32 + s.heat_shield.is_some() as u32 + s.recovery.is_some() as u32 + s.legs.is_some() as u32
    })
}

/// The complexity a flyback booster's flaws are drawn from
/// (25_3_REUSE.md §2.7): its legs, its landing burn and the way back
/// itself, when the first group has a flyback stage; zero otherwise.
pub fn booster_complexity(design: &RocketDesign, cfg: &EdlConfig) -> u32 {
    let w = &cfg.edl_complexity;
    design.stage_groups.first().into_iter().flatten()
        .filter(|s| s.flyback().is_some())
        .map(|s| w.boost_back + s.legs.is_some() as u32 * w.legs + s.landing.is_some() as u32 * w.landing_burn)
        .max()
        .unwrap_or(0)
}

/// The complexity a design's flaws on the way down are drawn from: each
/// EDL item on the top stage at its configured worth.
pub fn edl_complexity(design: &RocketDesign, cfg: &EdlConfig) -> u32 {
    edl_items_complexity(&edl_items(&design.stage_groups), cfg)
}

/// The EDL items on the top stage, each as the feature its flaws need.
pub fn edl_items(stage_groups: &[Vec<crate::stage::Stage>]) -> Vec<crate::flaw::Feature> {
    use crate::flaw::Feature;
    let Some(s) = stage_groups.last().and_then(|g| g.first()) else { return Vec::new() };
    [
        (s.landing.is_some(), Feature::LandingBurn), (s.legs.is_some(), Feature::Legs),
        (s.heat_shield.is_some(), Feature::HeatShield), (s.recovery.is_some(), Feature::Parachute),
    ].into_iter().filter(|(fitted, _)| *fitted).map(|(_, item)| item).collect()
}

/// What `items` are worth in flaws on the way down.
pub fn edl_items_complexity(items: &[crate::flaw::Feature], cfg: &EdlConfig) -> u32 {
    use crate::flaw::Feature;
    let w = &cfg.edl_complexity;
    items.iter().map(|item| match item {
        Feature::LandingBurn => w.landing_burn,
        Feature::Legs => w.legs,
        Feature::HeatShield => w.heat_shield,
        Feature::Parachute => w.canopy,
        _ => 0,
    }).sum()
}

/// The entry speed an aerobraked leg `from → to` would start at for a
/// design whose top group carries a heat shield (25_2_EDL_CORE.md
/// §2.3). Whatever is active makes the targeting burn; the stages
/// below the shield separate before the air and are lost (the flight
/// drops them when the leg completes), as a service module is. `None`
/// for a burn. `_group` is the active group, kept for the call sites
/// that know it.
pub fn aerobrake_leg(design: &RocketDesign, _group: usize, from: &str, to: &str) -> Option<f64> {
    if !shielded_top_stage(design) {
        return None;
    }
    DELTA_V_MAP.aerobrake_entry_speed(from, to)
}

/// How an entry through air will go for `design`'s top stage, meeting
/// the air at `entry_speed_m_s` with `mass_kg` aboard.
#[derive(Debug, Clone, PartialEq)]
pub enum EntryVerdict {
    NoShield,
    /// Within the rating; the heat met over the heat rated for.
    Ok { heat_fraction: f64 },
    /// Over the rating: the chance of burning through.
    BurnThrough { risk: f64, entry_speed_m_s: f64 },
}

impl EntryVerdict {
    pub fn survives(&self) -> bool {
        !matches!(self, EntryVerdict::NoShield)
    }

    pub fn summary(&self) -> String {
        match self {
            EntryVerdict::NoShield => "no heat shield".to_string(),
            EntryVerdict::Ok { heat_fraction } => format!("entry ok ({:.0}% of the shield's rating)", heat_fraction * 100.0),
            EntryVerdict::BurnThrough { risk, entry_speed_m_s } =>
                format!("burn-through risk {:.0}% at {:.0} m/s", risk * 100.0, entry_speed_m_s),
        }
    }
}

/// The entry verdict of `design`'s top stage at `entry_speed_m_s` with
/// `mass_kg` coming down (its own dry mass and shield included).
pub fn entry_verdict(
    design: &RocketDesign, mass_kg: f64, entry_speed_m_s: f64,
    cfg: &EdlConfig, bodies: &crate::balance_config::BodiesConfig,
) -> EntryVerdict {
    let Some(stage) = design.stage_groups.last().and_then(|g| g.first()) else { return EntryVerdict::NoShield };
    let Some(shield) = stage.heat_shield.as_ref() else { return EntryVerdict::NoShield };
    let beta = ballistic_coefficient(mass_kg, stage.base_area_m2(bodies), cfg);
    let heat = entry_heat_j_m2(entry_speed_m_s, beta, cfg);
    let risk = burn_through_risk(heat, shield.rated_heat_j_m2, cfg);
    if risk > 0.0 {
        EntryVerdict::BurnThrough { risk, entry_speed_m_s }
    } else {
        EntryVerdict::Ok { heat_fraction: if shield.rated_heat_j_m2 > 0.0 { heat / shield.rated_heat_j_m2 } else { 0.0 } }
    }
}

/// The entry speed a return from `via` meets Earth's air at, for a
/// program's requirements (25_2_EDL_CORE.md §2.5): a stop bound to
/// Earth comes in at its own entry speed; a stop at another body comes
/// home through its transfer node at escape speed plus the arrival burn
/// skipped. `None` when the graph has no such way home.
pub fn return_entry_speed_from(via: &str) -> Option<f64> {
    let stop = DELTA_V_MAP.location(via)?;
    if stop.aero_body == Some("earth") {
        return stop.entry_speed_m_s;
    }
    let transfer = format!("{}_transfer", stop.parent_body);
    DELTA_V_MAP.aerobrake_entry_speed(&transfer, "earth_escape")
}

/// The entry speed a route's final descent starts at: the first leg of
/// the trailing run of aerobraked legs. `None` when the route ends
/// without aerobraking (an airless body, or a stage that burned its
/// way down).
pub fn route_entry_speed(route: &[crate::flight::FlightLeg]) -> Option<f64> {
    route.iter().rev().take_while(|leg| leg.aerobraked).last().and_then(|leg| leg.entry_speed_m_s)
}

/// Terminal velocity of `mass_kg` on a drag area `drag_area_m2` at
/// `cd`, in air of `density_kg_m3` under `gravity_m_s2`:
/// `√(2 m g / (ρ C_d A))`.
pub fn terminal_velocity_m_s(mass_kg: f64, drag_area_m2: f64, cd: f64, gravity_m_s2: f64, density_kg_m3: f64) -> f64 {
    let denom = density_kg_m3 * cd * drag_area_m2;
    if denom <= 0.0 {
        return f64::INFINITY;
    }
    (2.0 * mass_kg * gravity_m_s2 / denom).sqrt()
}

/// The canopy area that brings `mass_kg` to `speed_m_s` in air of
/// `density_kg_m3` under `gravity_m_s2`.
pub fn drag_area_for_terminal_velocity(mass_kg: f64, speed_m_s: f64, gravity_m_s2: f64, density_kg_m3: f64, cfg: &EdlConfig) -> f64 {
    let denom = density_kg_m3 * cfg.chute_drag_coefficient * speed_m_s * speed_m_s;
    if denom <= 0.0 {
        return 0.0;
    }
    2.0 * mass_kg * gravity_m_s2 / denom
}

/// The chance a touchdown at `speed_m_s` against `limit_m_s` wrecks
/// the stage: nothing within the limit, a ramp to certainty at
/// `touchdown_overshoot` over it.
pub fn touchdown_risk(speed_m_s: f64, limit_m_s: f64, cfg: &EdlConfig) -> f64 {
    if limit_m_s <= 0.0 {
        return 1.0;
    }
    ((speed_m_s / limit_m_s - 1.0) / cfg.touchdown_overshoot.max(1e-9)).clamp(0.0, 1.0)
}

/// Ballistic coefficient, kg/m²: mass over drag area.
pub fn ballistic_coefficient(mass_kg: f64, base_area_m2: f64, cfg: &EdlConfig) -> f64 {
    if base_area_m2 <= 0.0 {
        return f64::INFINITY;
    }
    mass_kg / (cfg.capsule_drag_coefficient * base_area_m2)
}

/// The heat that reaches a m² of face on an entry at `speed_m_s` with
/// ballistic coefficient `beta`, J/m²: a fraction, growing with speed,
/// of the kinetic energy shed per m² (`½ β v²`), so it goes as β v³
/// (25_2_EDL_CORE.md §2.2).
pub fn entry_heat_j_m2(speed_m_s: f64, beta_kg_m2: f64, cfg: &EdlConfig) -> f64 {
    let fraction = cfg.heat_fraction_ref * speed_m_s / cfg.heat_speed_ref_m_s.max(1.0);
    fraction * 0.5 * beta_kg_m2 * speed_m_s * speed_m_s
}

/// The soak a wall of `skin_kg_m2` of `material` takes before it fails,
/// J/m²: its heat capacity from ambient to the material's limit.
pub fn wall_heat_capacity_j_m2(skin_kg_m2: f64, material: crate::structure::StructuralMaterial) -> f64 {
    skin_kg_m2 * material.specific_heat_j_per_kg_k() * (material.temperature_limit_c() - 20.0).max(0.0)
}

/// What a shield of areal density `sigma` lets through to the wall of
/// `heat_j_m2`: it ablates `σ · A` of it and insulates the rest by
/// `exp(−σ / σ_ins)`.
pub fn heat_through_shield_j_m2(heat_j_m2: f64, sigma_kg_m2: f64, cfg: &EdlConfig) -> f64 {
    (heat_j_m2 - sigma_kg_m2 * cfg.ablation_j_per_kg).max(0.0) * (-sigma_kg_m2 / cfg.insulation_kg_m2.max(1e-9)).exp()
}

/// The lightest shield that keeps `heat_j_m2` within what the wall can
/// take, kg/m²; zero when the bare wall already can.
pub fn shield_areal_density_kg_m2(heat_j_m2: f64, wall_capacity_j_m2: f64, cfg: &EdlConfig) -> f64 {
    if heat_through_shield_j_m2(heat_j_m2, 0.0, cfg) <= wall_capacity_j_m2 {
        return 0.0;
    }
    let (mut lo, mut hi) = (0.0, 1.0);
    while heat_through_shield_j_m2(heat_j_m2, hi, cfg) > wall_capacity_j_m2 && hi < 1.0e6 {
        hi *= 2.0;
    }
    for _ in 0..60 {
        let mid = 0.5 * (lo + hi);
        if heat_through_shield_j_m2(heat_j_m2, mid, cfg) > wall_capacity_j_m2 { lo = mid } else { hi = mid }
    }
    hi
}

/// The chance an entry meeting `actual_heat_j_m2` burns through a
/// shield rated for `rated_heat_j_m2`: nothing within the rating, then
/// a ramp to certainty at `burn_through_overshoot` over it — the
/// overexpansion rule's shape, a design error rather than a flaw.
pub fn burn_through_risk(actual_heat_j_m2: f64, rated_heat_j_m2: f64, cfg: &EdlConfig) -> f64 {
    if rated_heat_j_m2 <= 0.0 {
        return 1.0;
    }
    ((actual_heat_j_m2 / rated_heat_j_m2 - 1.0) / cfg.burn_through_overshoot.max(1e-9)).clamp(0.0, 1.0)
}

// ─── Flyback: a booster's way back (25_3_REUSE.md §2.2) ─────────────

/// Why a stage cannot fly back, or the budget it flies back on.
#[derive(Debug, Clone, PartialEq)]
pub enum FlybackVerdict {
    /// Only a first-group stage separates early enough to come back.
    NotFirstStage,
    /// No landing burn to come back on.
    NoBurn,
    /// Nothing to stand on at the end of it.
    NoLegs,
    /// The way back costs more propellant than the stage holds.
    NoReserve { needed_kg: f64, has_kg: f64 },
    /// With the reserve held the stage never leaves the pad: nothing
    /// to come back from.
    NoAscent,
    Ok(crate::stage::FlybackBudget),
}

impl FlybackVerdict {
    pub fn summary(&self) -> String {
        match self {
            FlybackVerdict::NotFirstStage => "only a first stage flies back".to_string(),
            FlybackVerdict::NoBurn => "no landing burn to fly back on".to_string(),
            FlybackVerdict::NoLegs => "no landing legs".to_string(),
            FlybackVerdict::NoReserve { needed_kg, has_kg } =>
                format!("cannot hold the reserve: needs {needed_kg:.0} kg of {has_kg:.0}"),
            FlybackVerdict::NoAscent => "the first stage does not fly with the reserve held".to_string(),
            FlybackVerdict::Ok(b) => b.summary(),
        }
    }
}

impl crate::stage::FlybackBudget {
    /// The budget in words, for the landing editor and the probe.
    pub fn summary(&self) -> String {
        let mut burns: Vec<String> = Vec::new();
        if self.boost_back_m_s > 0.0 {
            burns.push(format!("boost-back {:.0}", self.boost_back_m_s));
        }
        burns.push(format!("entry {:.0}", self.entry_burn_m_s));
        burns.push(format!("landing {:.0} m/s", self.landing_burn_m_s));
        format!(
            "stages at {:.1} km/s, {:.0} km, {:.0} km downrange; {}; reserve {:.1} t",
            self.staging_speed_m_s / 1000.0, self.staging_altitude_m / 1000.0, self.downrange_m / 1000.0,
            burns.join(", "), self.reserve_kg / 1000.0,
        )
    }
}

/// The speed a bare wall of `skin_kg_m2` of `material` survives
/// entering at, m/s: where `entry_heat_j_m2` meets the wall's capacity.
/// The heat goes as v³, so this is a cube root.
pub fn skin_entry_speed_m_s(skin_kg_m2: f64, material: crate::structure::StructuralMaterial, beta_kg_m2: f64, cfg: &EdlConfig) -> f64 {
    let capacity = wall_heat_capacity_j_m2(skin_kg_m2, material);
    let k = 0.5 * beta_kg_m2 * cfg.heat_fraction_ref / cfg.heat_speed_ref_m_s.max(1.0);
    if k <= 0.0 || !beta_kg_m2.is_finite() {
        return 0.0;
    }
    (capacity / k).cbrt()
}

/// A flyback booster's way back from the staging state `staging`, on
/// `surface` (where it launched from), for a stage keeping `reserve_kg`
/// (25_3_REUSE.md §2.2): boost-back for a return to site, the entry
/// burn down to what the skin survives, the landing burn over terminal
/// velocity with its gravity loss and divert, the margin on the sum,
/// and the reserve the sum comes to.
#[allow(clippy::too_many_arguments)]
pub fn flyback_budget_at(
    stage: &crate::stage::Stage, mode: crate::stage::FlybackMode, staging: &crate::location::AscentGroupResult,
    surface_id: &str, surface: &crate::location::SurfaceProperties, reserve_kg: f64,
    cfg: &EdlConfig, fb: &FlybackConfig, bodies: &crate::balance_config::BodiesConfig,
) -> crate::stage::FlybackBudget {
    use crate::stage::FlybackMode;
    let g = surface.gravity_m_s2.max(1e-6);
    let v_s = staging.burnout_speed_m_s.max(0.0);
    let pitch = staging.burnout_pitch_rad;
    let h_s = staging.burnout_altitude_m.max(0.0);
    let (v_h, v_v) = (v_s * pitch.cos(), v_s * pitch.sin());

    // Return to site: cancel the horizontal speed, then come back over
    // the distance flown in the time the fall from apogee allows.
    let boost_back = match mode {
        FlybackMode::Downrange => 0.0,
        FlybackMode::ReturnToSite => {
            let h_apo = h_s + v_v * v_v / (2.0 * g);
            let t = v_v / g + (2.0 * h_apo / g).sqrt();
            let v_back = if t > 0.0 { staging.downrange_m.max(0.0) / t } else { 0.0 };
            v_h + v_back
        }
    };

    // Back into the air at the speed the fall from staging gives, less
    // what the skin survives.
    let m_entry = stage.dry_mass_kg() + reserve_kg;
    let area = stage.base_area_m2(bodies);
    let beta = ballistic_coefficient(m_entry, area, cfg);
    let h_interface = surface.altitude_where_pressure_falls_to(fb.entry_interface_pressure_pa);
    let h_interface = if h_interface.is_finite() { h_interface } else { 0.0 };
    let v_entry = (v_s * v_s + 2.0 * g * (h_s - h_interface).max(0.0)).sqrt();
    let v_skin = skin_entry_speed_m_s(stage.skin_kg_per_m2(bodies), stage.material, beta, cfg);
    let entry_burn = (v_entry - v_skin).max(0.0);

    // What is left to kill near the ground: a factor over terminal
    // velocity, the gravity the burn costs, and the divert.
    let m_land = stage.dry_mass_kg();
    let v_t = terminal_velocity_m_s(m_land, area, cfg.capsule_drag_coefficient, g, surface.atmosphere_density);
    let v_t = if v_t.is_finite() { v_t } else { 0.0 };
    let kill = fb.landing_burn_speed_factor * v_t;
    let lit = stage.landing.as_ref().map_or(1, |b| b.engines.min(stage.engine_count).max(1)) as f64;
    let accel = if m_land > 0.0 { lit * stage.engine.thrust_n / m_land } else { 0.0 };
    let landing_burn = kill + landing_gravity_loss(surface_id, kill, accel) + fb.landing_divert_m_s;

    let total = (boost_back + entry_burn + landing_burn) * fb.flyback_margin;
    let ve = stage.engine.exhaust_velocity();
    let reserve = if ve > 0.0 { stage.dry_mass_kg() * ((total / ve).exp() - 1.0) } else { f64::INFINITY };
    crate::stage::FlybackBudget {
        staging_speed_m_s: v_s, staging_altitude_m: h_s, staging_pitch_rad: pitch, downrange_m: staging.downrange_m,
        boost_back_m_s: boost_back, entry_burn_m_s: entry_burn, skin_speed_m_s: v_skin, landing_burn_m_s: landing_burn,
        total_m_s: total, reserve_kg: reserve,
        fits: reserve.is_finite() && reserve < stage.propellant_mass_kg,
    }
}

/// Fit every flyback stage of `design`'s first group for a launch from
/// `from` with `payload_kg`: the reserve and the staging point solved
/// together (25_3_REUSE.md §2.2). Holding more back stages the booster
/// slower and leaves it less to come back from, so the reserve the
/// way back needs falls as the reserve held rises: one crossing, found
/// by bisection on the tank (a plain iteration overshoots — a first
/// round that cannot fit asks for the whole tank, the stage never
/// lights, and the budget collapses to a landing burn from the pad).
/// Writes `reserve_kg` and the budget onto the stage; a stage that
/// cannot hold its reserve even with the whole tank keeps the budget
/// (so the editor can say why) and a reserve of all its propellant.
/// Nothing happens to a design without a flyback stage.
///
/// Several boosters are fitted in turn until none moves: what one holds
/// back is weight on, and burn time off, the climb the others leave.
pub fn fit_flyback(design: &mut RocketDesign, payload_kg: f64, from: &str, bal: &crate::balance_config::BalanceConfig) {
    let boosters = design.flyback_boosters();
    let Some(surface) = crate::location::DELTA_V_MAP.surface_properties(from) else { return };
    if let [only] = boosters[..] {
        fit_booster(design, only, payload_kg, from, surface, 0.0, bal);
        return;
    }
    // From nothing held, so a fit does not depend on the one before.
    for &si in &boosters {
        set_flyback_reserve(design, si, 0.0);
    }
    for sweep in 0..FIT_SWEEPS {
        let mut moved = false;
        for &si in &boosters {
            let held = design.stage_groups[0][si].flyback_reserve_kg();
            let tank = design.stage_groups[0][si].propellant_mass_kg;
            let needed = price_flyback(design, si, held, payload_kg, from, surface, bal).reserve_kg;
            // Enough, and not much too much: leave it be.
            if needed <= held && held - needed <= FIT_SLACK * tank && sweep > 0 {
                continue;
            }
            // Late on, only ever more: two that keep trading a little
            // settle on the side that brings both home.
            let floor = if sweep >= FIT_SWEEPS / 2 { held } else { 0.0 };
            fit_booster(design, si, payload_kg, from, surface, floor, bal);
            moved |= design.stage_groups[0][si].flyback_reserve_kg() != held;
        }
        if !moved {
            break;
        }
    }
    // The figures the editor reads, now that every reserve is final.
    for &si in &boosters {
        let held = design.stage_groups[0][si].flyback_reserve_kg();
        let budget = price_flyback(design, si, held, payload_kg, from, surface, bal);
        note_flyback(design, si, held, budget);
    }
}

/// Rounds of fitting several boosters around each other; they settle in
/// two or three.
const FIT_SWEEPS: usize = 12;
/// Holding this share of the tank more than the way back needs is close
/// enough to leave alone.
const FIT_SLACK: f64 = 0.01;

fn set_flyback_reserve(design: &mut RocketDesign, si: usize, reserve: f64) {
    if let Some(f) = design.stage_groups[0][si].landing.as_mut().and_then(|b| b.flyback.as_mut()) {
        f.reserve_kg = reserve;
    }
}

/// The way back of the booster at `si` priced with `reserve` held back.
fn price_flyback(
    design: &mut RocketDesign, si: usize, reserve: f64, payload_kg: f64,
    from: &str, surface: &crate::location::SurfaceProperties, bal: &crate::balance_config::BalanceConfig,
) -> crate::stage::FlybackBudget {
    set_flyback_reserve(design, si, reserve);
    let state = crate::rocket::first_group_separation(design, si, payload_kg, from);
    let stage = &design.stage_groups[0][si];
    let mode = stage.flyback().map_or(crate::stage::FlybackMode::Downrange, |f| f.mode);
    flyback_budget_at(stage, mode, &state, from, surface, reserve, &bal.edl, &bal.flyback, &bal.bodies)
}

/// Write a booster's reserve and the figures the editor reads: what is
/// held, and whether the stage still flies with it held.
fn note_flyback(design: &mut RocketDesign, si: usize, reserve: f64, mut budget: crate::stage::FlybackBudget) {
    let stage = &mut design.stage_groups[0][si];
    budget.reserve_kg = reserve;
    budget.fits = reserve < stage.propellant_mass_kg && budget.staging_speed_m_s > 0.0;
    if let Some(f) = stage.landing.as_mut().and_then(|b| b.flyback.as_mut()) {
        f.reserve_kg = reserve;
        f.budget = Some(budget);
    }
}

/// Solve the reserve of the booster at `si`, the others as they are,
/// for at least `floor_kg`.
fn fit_booster(
    design: &mut RocketDesign, si: usize, payload_kg: f64, from: &str,
    surface: &crate::location::SurfaceProperties, floor_kg: f64, bal: &crate::balance_config::BalanceConfig,
) {
    let tank = design.stage_groups[0][si].propellant_mass_kg;
    // How far the reserve the way back needs sits above what is held
    // (the crossing is 0).
    let price = |design: &mut RocketDesign, reserve: f64| -> (crate::stage::FlybackBudget, f64) {
        let b = price_flyback(design, si, reserve, payload_kg, from, surface, bal);
        let excess = if b.reserve_kg.is_finite() { b.reserve_kg - reserve } else { f64::INFINITY };
        (b, excess)
    };
    let (mut budget, excess_at_full) = price(design, tank);
    let reserve = if excess_at_full >= 0.0 {
        // Even the whole tank is not enough: no way back.
        tank
    } else {
        let (b0, excess_at_floor) = price(design, floor_kg);
        if excess_at_floor <= 0.0 {
            budget = b0;
            b0.reserve_kg.max(floor_kg)
        } else {
            let (mut lo, mut hi) = (floor_kg, tank);
            for _ in 0..bal.flyback.max_iterations.max(1) {
                let mid = 0.5 * (lo + hi);
                let (_, excess) = price(design, mid);
                if excess > 0.0 { lo = mid } else { hi = mid }
                if hi - lo <= 0.005 * tank.max(1.0) {
                    break;
                }
            }
            // `hi` holds at least what its own budget asks, so the
            // booster is never short by design.
            let (b, _) = price(design, hi);
            budget = b;
            hi
        }
    };
    note_flyback(design, si, reserve, budget);
}

/// The design as a flight with `payload_kg` aboard flies it
/// (25_4_FLIGHT_RESERVE.md §2.1): a copy with the flyback reserve
/// solved for that manifest, or `None` when nothing flies back and
/// the design is flown as it is. The launch sim and the capability
/// search both go through here, so a flight and the figure that
/// promised it hold the same reserve.
pub fn flown_for(design: &RocketDesign, payload_kg: f64, from: &str, bal: &crate::balance_config::BalanceConfig) -> Option<RocketDesign> {
    let flies_back = design.stage_groups.first().is_some_and(|g| g.iter().any(|s| s.flyback().is_some()));
    if !flies_back {
        return None;
    }
    let mut flown = design.clone();
    fit_flyback(&mut flown, payload_kg, from, bal);
    Some(flown)
}

/// Whether the stage at (`gi`, `si`) can fly back, and on what.
pub fn flyback_verdict(design: &RocketDesign, gi: usize, si: usize) -> Option<FlybackVerdict> {
    let stage = design.stage_groups.get(gi)?.get(si)?;
    let flyback = stage.flyback()?;
    if gi != 0 {
        return Some(FlybackVerdict::NotFirstStage);
    }
    if stage.landing.is_none() {
        return Some(FlybackVerdict::NoBurn);
    }
    if stage.legs.is_none() {
        return Some(FlybackVerdict::NoLegs);
    }
    Some(match &flyback.budget {
        Some(b) if b.fits => FlybackVerdict::Ok(*b),
        Some(b) if b.staging_speed_m_s <= 0.0 => FlybackVerdict::NoAscent,
        Some(b) => FlybackVerdict::NoReserve { needed_kg: b.reserve_kg, has_kg: stage.propellant_mass_kg },
        None => FlybackVerdict::NoReserve { needed_kg: f64::INFINITY, has_kg: stage.propellant_mass_kg },
    })
}

/// What the designer, the bid rule and the flight say about setting a
/// stage down on an airless body.
#[derive(Debug, Clone, PartialEq)]
pub enum LandingVerdict {
    /// The stage has no landing burn: nothing to brake with.
    NoBurn,
    /// A landing burn but nothing to stand on: a crash on land.
    NoLegs,
    /// Through air with neither canopy nor landing burn.
    NoWayDown,
    /// The canopy cannot open here: thin air for a subsonic package, or
    /// a body too dense to slow before the ground.
    ChuteCannotOpen { reason: &'static str },
    /// Down under the canopy onto water.
    Splashdown { speed_m_s: f64 },
    /// Down under the canopy onto legs.
    UnderCanopy { speed_m_s: f64 },
    /// Down under the canopy faster than what it lands on takes: the
    /// chance it is wrecked.
    TooFast { speed_m_s: f64, limit_m_s: f64, risk: f64 },
    /// The engines throttle down to the stage's weight or below.
    Hover,
    /// The engines cannot hold the stage's weight: a timed burn, which
    /// draws extra `Landing` flaws and makes every one bite harder.
    Hoverslam { excess_m_s2: f64 },
    /// Too much thrust at minimum throttle to time a burn at all.
    TooMuchThrust { excess_m_s2: f64 },
}

impl LandingVerdict {
    /// Whether the stage comes down in one piece, flaws aside (a
    /// touchdown over its limit counts while it is not a sure loss).
    pub fn can_land(&self) -> bool {
        match self {
            LandingVerdict::Hover | LandingVerdict::Hoverslam { .. }
            | LandingVerdict::Splashdown { .. } | LandingVerdict::UnderCanopy { .. } => true,
            LandingVerdict::TooFast { risk, .. } => *risk < 1.0,
            _ => false,
        }
    }

    /// The chance the touchdown itself wrecks the stage.
    pub fn touchdown_risk(&self) -> f64 {
        match self {
            LandingVerdict::TooFast { risk, .. } => *risk,
            _ => 0.0,
        }
    }

    /// How much harder this landing's flaws bite.
    /// The landing burn's excess over local gravity when it is a
    /// hoverslam — what arms the hoverslam flaws (25_2_EDL_CORE.md §5.1).
    pub fn hoverslam_excess_m_s2(&self) -> Option<f64> {
        match self {
            LandingVerdict::Hoverslam { excess_m_s2 } => Some(*excess_m_s2),
            _ => None,
        }
    }

    /// As the designer and the crash report word it.
    pub fn summary(&self) -> String {
        match self {
            LandingVerdict::NoBurn => "no landing burn".to_string(),
            LandingVerdict::NoLegs => "no landing legs".to_string(),
            LandingVerdict::NoWayDown => "no way down: no canopy, no landing burn".to_string(),
            LandingVerdict::ChuteCannotOpen { reason } => format!("canopy cannot open: {reason}"),
            LandingVerdict::Splashdown { speed_m_s } => format!("splashdown at {speed_m_s:.0} m/s"),
            LandingVerdict::UnderCanopy { speed_m_s } => format!("lands under canopy at {speed_m_s:.0} m/s"),
            LandingVerdict::TooFast { speed_m_s, limit_m_s, risk } =>
                format!("too fast: {speed_m_s:.0} m/s against {limit_m_s:.0} (risk {:.0}%)", risk * 100.0),
            LandingVerdict::Hover => "hover".to_string(),
            LandingVerdict::Hoverslam { excess_m_s2 } =>
                format!("hoverslam, {excess_m_s2:.0} m/s² over: arms flaws up to {excess_m_s2:.0}"),
            LandingVerdict::TooMuchThrust { excess_m_s2 } =>
                format!("cannot land: too much thrust ({excess_m_s2:.0} m/s² over gravity at minimum throttle)"),
        }
    }
}

/// The landing engines' excess acceleration over `gravity_m_s2` at a
/// touchdown mass of `mass_kg`, m/s²; negative when they can throttle
/// below the stage's weight. `None` without a landing burn.
pub fn touchdown_excess_m_s2(stage: &crate::stage::Stage, mass_kg: f64, gravity_m_s2: f64) -> Option<f64> {
    stage.landing.as_ref()?;
    if mass_kg <= 0.0 {
        return None;
    }
    Some(stage.landing_min_thrust_n() / mass_kg - gravity_m_s2)
}

/// The verdict for an excess of `excess_m_s2` under `cfg`, on a stage
/// with or without legs to stand on.
pub fn verdict_for_excess(excess_m_s2: Option<f64>, cfg: &EdlConfig) -> LandingVerdict {
    verdict_for_excess_on_legs(excess_m_s2, true, cfg)
}

/// `verdict_for_excess`; without legs a landing burn ends on its side.
pub fn verdict_for_excess_on_legs(excess_m_s2: Option<f64>, legs: bool, cfg: &EdlConfig) -> LandingVerdict {
    let Some(excess) = excess_m_s2 else { return LandingVerdict::NoBurn };
    if !legs {
        return LandingVerdict::NoLegs;
    }
    if excess <= 0.0 {
        return LandingVerdict::Hover;
    }
    let max = cfg.landing_max_excess_m_s2.max(f64::EPSILON);
    if excess > max {
        return LandingVerdict::TooMuchThrust { excess_m_s2: excess };
    }
    LandingVerdict::Hoverslam { excess_m_s2: excess }
}

/// The landing verdict of `design`'s top stage coming down on `to` with
/// `payload_kg` aboard and its tanks empty. `None` where `to` is not a
/// surface.
pub fn landing_verdict(
    design: &RocketDesign, payload_kg: f64, to: &str, cfg: &EdlConfig, bodies: &crate::balance_config::BodiesConfig,
) -> Option<LandingVerdict> {
    let group = design.stage_groups.last()?;
    let dry: f64 = group.iter().map(|s| s.dry_mass_kg()).sum();
    landing_verdict_at_mass(design, dry + payload_kg, to, cfg, bodies)
}

/// `landing_verdict` at a given touchdown mass — a flight's, with
/// whatever is still aboard.
pub fn landing_verdict_at_mass(
    design: &RocketDesign, touchdown_mass_kg: f64, to: &str, cfg: &EdlConfig, bodies: &crate::balance_config::BodiesConfig,
) -> Option<LandingVerdict> {
    let props = DELTA_V_MAP.surface_properties(to)?;
    let stage = design.stage_groups.last()?.first()?;
    let excess = touchdown_excess_m_s2(stage, touchdown_mass_kg, props.gravity_m_s2);
    if !props.has_atmosphere {
        return Some(verdict_for_excess_on_legs(excess, stage.legs.is_some(), cfg));
    }
    // Through air: a landing burn finishes the job whatever the canopy
    // did, as on an airless body; otherwise the canopy sets the
    // touchdown speed and legs or water take it (25_2_EDL_CORE.md §2.3).
    if stage.landing.is_some() {
        return Some(verdict_for_excess_on_legs(excess, stage.legs.is_some(), cfg));
    }
    let Some(canopy) = stage.recovery.as_ref() else { return Some(LandingVerdict::NoWayDown) };
    let thin = props.atmosphere_density < cfg.subsonic_chute_min_density_kg_m3;
    if thin {
        if canopy.kind == crate::stage::RecoveryKind::Parachutes {
            return Some(LandingVerdict::ChuteCannotOpen { reason: "too thin for a subsonic canopy" });
        }
        // The body's face: an aeroshell's if it is rated for one, else
        // whatever the stage is.
        let area = stage.base_area_m2(bodies);
        if ballistic_coefficient(touchdown_mass_kg, area, cfg) > cfg.thin_air_chute_beta_limit_kg_m2 {
            return Some(LandingVerdict::ChuteCannotOpen { reason: "too dense to slow before the ground" });
        }
    }
    let speed = terminal_velocity_m_s(
        touchdown_mass_kg, canopy.drag_area_m2, cfg.chute_drag_coefficient, props.gravity_m_s2, props.atmosphere_density,
    );
    let (limit, ok) = if stage.legs.is_some() {
        (cfg.legs_touchdown_limit_m_s, LandingVerdict::UnderCanopy { speed_m_s: speed })
    } else if props.has_oceans {
        (cfg.splashdown_limit_m_s, LandingVerdict::Splashdown { speed_m_s: speed })
    } else {
        return Some(LandingVerdict::NoLegs);
    };
    let risk = touchdown_risk(speed, limit, cfg);
    Some(if risk > 0.0 { LandingVerdict::TooFast { speed_m_s: speed, limit_m_s: limit, risk } } else { ok })
}

#[cfg(test)]
mod tests {
    /// A booster beside a core that burns on comes back from where it
    /// drops off, not from where the core burns out: a shorter-burning
    /// one leaves slower and lower and keeps less for the way back.
    #[test]
    fn a_side_booster_comes_back_from_its_own_separation() {
        use crate::rocket::{design_ascent, first_group_separation};
        use crate::stage::{Flyback, FlybackMode, LandingBurn, Legs, Stage, StageId};
        use crate::structure::StructuralMaterial;
        use crate::test_util::kerolox_engine;
        let bal = crate::balance_config::BalanceConfig::default();
        let stage = |id: u64, engines: u32, propellant: f64, dry: f64, mode: Option<FlybackMode>| Stage {
            id: StageId(id), name: format!("S{id}"), engine: kerolox_engine(id, 914_000.0, 470.0, 311.0), engine_count: engines,
            propellant_mass_kg: propellant, structural_mass_kg: dry, fairing: None, material: StructuralMaterial::Aluminium,
            power_sources: Vec::new(),
            landing: mode.map(|mode| LandingBurn {
                engines: 1, on: LocationId::of("earth_surface"), flyback: Some(Flyback { mode, reserve_kg: 0.0, budget: None }),
            }),
            heat_shield: None, legs: mode.map(|_| Legs { mass_kg: 400.0 }), recovery: None,
            docking_port: None, refinements: Default::default(), landings: 0, avionics_w: 0.0,
        };
        for mode in [FlybackMode::Downrange, FlybackMode::ReturnToSite] {
            let mut d = RocketDesign { id: crate::rocket::RocketDesignId(1), name: "Side".into(), stage_groups: vec![
                vec![stage(1, 5, 300_000.0, 15_000.0, None), stage(2, 5, 130_000.0, 8_000.0, Some(mode))],
                vec![stage(3, 1, 60_000.0, 3_000.0, None)],
            ] };
            fit_flyback(&mut d, 5_000.0, "earth_surface", &bal);
            let flyback = d.stage_groups[0][1].flyback().unwrap().clone();
            let b = flyback.budget.unwrap();
            let core_out = design_ascent(&d, 5_000.0, "earth_surface")[0];
            assert!(b.fits, "{}", b.summary());
            assert!(b.staging_speed_m_s < 0.6 * core_out.burnout_speed_m_s, "{:.0} against {:.0}", b.staging_speed_m_s, core_out.burnout_speed_m_s);
            assert!(b.staging_altitude_m < core_out.burnout_altitude_m && b.downrange_m < core_out.downrange_m);
            // Priced from the core's burnout it would keep far more.
            let surface = crate::location::DELTA_V_MAP.surface_properties("earth_surface").unwrap();
            let from_core = flyback_budget_at(
                &d.stage_groups[0][1], mode, &core_out, "earth_surface", surface, flyback.reserve_kg, &bal.edl, &bal.flyback, &bal.bodies,
            );
            assert!(from_core.reserve_kg > 1.5 * b.reserve_kg, "{:.0} against {:.0}", from_core.reserve_kg, b.reserve_kg);

            // The core is the last to go, so its separation is the group's.
            assert_eq!(first_group_separation(&d, 0, 5_000.0, "earth_surface"), core_out);
        }
    }

    /// Boosters that share a climb are fitted around each other: every
    /// one holds what its way back needs with the others' reserves as
    /// they ended up, whatever the mix, and a second fit moves nothing.
    #[test]
    fn several_boosters_are_fitted_around_each_other() {
        use crate::stage::{Flyback, FlybackMode::{self, *}, LandingBurn, Legs, Stage, StageId};
        use crate::test_util::kerolox_engine;
        let bal = crate::balance_config::BalanceConfig::default();
        let stage = |id: u64, engines: u32, propellant: f64, mode: Option<FlybackMode>| Stage {
            id: StageId(id), name: format!("S{id}"), engine: kerolox_engine(id, 914_000.0, 470.0, 311.0), engine_count: engines,
            propellant_mass_kg: propellant, structural_mass_kg: 0.05 * propellant, fairing: None,
            material: crate::structure::StructuralMaterial::Aluminium, power_sources: Vec::new(),
            landing: mode.map(|mode| LandingBurn {
                engines: 1, on: LocationId::of("earth_surface"), flyback: Some(Flyback { mode, reserve_kg: 0.0, budget: None }),
            }),
            heat_shield: None, legs: mode.map(|_| Legs { mass_kg: 400.0 }), recovery: None,
            docking_port: None, refinements: Default::default(), landings: 0, avionics_w: 0.0,
        };
        let surface = crate::location::DELTA_V_MAP.surface_properties("earth_surface").unwrap();
        for (core, a, b) in [
            (None, (150_000.0, Downrange), (150_000.0, Downrange)),
            (None, (150_000.0, ReturnToSite), (150_000.0, ReturnToSite)),
            (None, (150_000.0, Downrange), (90_000.0, ReturnToSite)),
            (Some(Downrange), (150_000.0, ReturnToSite), (150_000.0, ReturnToSite)),
        ] {
            let mut d = RocketDesign { id: crate::rocket::RocketDesignId(1), name: "Heavy".into(), stage_groups: vec![
                vec![stage(1, 5, 300_000.0, core), stage(2, 5, a.0, Some(a.1)), stage(3, 5, b.0, Some(b.1))],
                vec![stage(4, 1, 60_000.0, None)],
            ] };
            fit_flyback(&mut d, 5_000.0, "earth_surface", &bal);
            let held: Vec<f64> = d.stage_groups[0].iter().map(|s| s.flyback_reserve_kg()).collect();
            for si in d.flyback_boosters() {
                let needs = price_flyback(&mut d, si, held[si], 5_000.0, "earth_surface", surface, &bal).reserve_kg;
                let tank = d.stage_groups[0][si].propellant_mass_kg;
                assert!(needs <= held[si], "{core:?} {a:?} {b:?}: stage {si} holds {:.0} of the {needs:.0} it needs", held[si]);
                assert!(held[si] - needs < 0.02 * tank, "{core:?} {a:?} {b:?}: stage {si} holds {:.0} for {needs:.0}", held[si]);
                assert!(d.stage_groups[0][si].flyback().unwrap().budget.unwrap().fits);
            }
            if a == b {
                assert!((held[1] - held[2]).abs() <= 0.02 * a.0, "twins hold alike: {held:?}");
            }
            fit_flyback(&mut d, 5_000.0, "earth_surface", &bal);
            assert_eq!(held, d.stage_groups[0].iter().map(|s| s.flyback_reserve_kg()).collect::<Vec<_>>(), "a fixed point");
        }
    }

    /// A Falcon 9 shaped booster with legs and a landing burn pays for
    /// its way back out of its own tanks (25_3_REUSE.md §2.2): the
    /// budget is solved with the staging point, a return to site costs
    /// a boost-back on top, a steel skin burns less on entry, and the
    /// reserve comes out of the payload.
    #[test]
    fn a_booster_pays_for_its_way_back() {
        use crate::stage::{Flyback, FlybackMode, LandingBurn, Legs, Stage, StageId};
        use crate::structure::StructuralMaterial;
        use crate::test_util::kerolox_engine;
        let bal = crate::balance_config::BalanceConfig::default();
        let booster = |mode: Option<FlybackMode>, material: StructuralMaterial| Stage {
            id: StageId(1), name: "S1".into(), engine: kerolox_engine(1, 914_000.0, 470.0, 311.0), engine_count: 9,
            propellant_mass_kg: 411_000.0, structural_mass_kg: 18_000.0, fairing: None, material,
            power_sources: Vec::new(),
            landing: Some(LandingBurn {
                engines: 1, on: LocationId::of("earth_surface"),
                flyback: mode.map(|mode| Flyback { mode, reserve_kg: 0.0, budget: None }),
            }),
            heat_shield: None, legs: Some(Legs { mass_kg: 900.0 }), recovery: None,
            docking_port: None, refinements: Default::default(), landings: 0, avionics_w: 0.0,
        };
        let upper = Stage {
            id: StageId(2), name: "S2".into(), engine: kerolox_engine(2, 981_000.0, 600.0, 348.0), engine_count: 1,
            propellant_mass_kg: 107_500.0, structural_mass_kg: 3_400.0, fairing: None,
            material: StructuralMaterial::Aluminium, power_sources: Vec::new(),
            landing: None, heat_shield: None, legs: None, recovery: None,
            docking_port: None, refinements: Default::default(), landings: 0, avionics_w: 0.0,
        };
        let design = |mode: Option<FlybackMode>, material: StructuralMaterial| {
            let mut d = RocketDesign { id: crate::rocket::RocketDesignId(1), name: "F9".into(), stage_groups: vec![vec![booster(mode, material)], vec![upper.clone()]] };
            fit_flyback(&mut d, 10_000.0, "earth_surface", &bal);
            d
        };
        let expendable = design(None, StructuralMaterial::Aluminium);
        assert!(expendable.stage_groups[0][0].flyback().is_none());
        assert_eq!(expendable.stage_groups[0][0].flyback_reserve_kg(), 0.0);

        let downrange = design(Some(FlybackMode::Downrange), StructuralMaterial::Aluminium);
        let d = downrange.stage_groups[0][0].flyback().expect("fitted").clone();
        let b = d.budget.expect("a budget");
        assert!(b.fits, "{}", b.summary());
        assert_eq!(b.boost_back_m_s, 0.0, "no boost-back downrange");
        assert!((1_500.0..3_500.0).contains(&b.staging_speed_m_s), "stages at {:.0} m/s", b.staging_speed_m_s);
        assert!(b.entry_burn_m_s > 0.0 && b.entry_burn_m_s < 2_000.0, "entry {:.0}", b.entry_burn_m_s);
        assert!((150.0..800.0).contains(&b.landing_burn_m_s), "landing {:.0}", b.landing_burn_m_s);
        assert!((d.reserve_kg - b.reserve_kg).abs() < 1.0 && d.reserve_kg > 5_000.0 && d.reserve_kg < 80_000.0, "reserve {:.0}", d.reserve_kg);
        assert_eq!(downrange.stage_groups[0][0].usable_propellant_kg(), 411_000.0 - d.reserve_kg);
        assert_eq!(flyback_verdict(&downrange, 0, 0), Some(FlybackVerdict::Ok(b)));

        // The fixed point is a fixed point: fitting again moves nothing.
        let mut again = downrange.clone();
        fit_flyback(&mut again, 10_000.0, "earth_surface", &bal);
        let r2 = again.stage_groups[0][0].flyback_reserve_kg();
        assert!((r2 - d.reserve_kg).abs() <= 0.02 * d.reserve_kg, "{r2} vs {}", d.reserve_kg);

        // A return to site adds the boost-back and keeps more back.
        let rtls = design(Some(FlybackMode::ReturnToSite), StructuralMaterial::Aluminium);
        let r = rtls.stage_groups[0][0].flyback().unwrap().clone();
        let rb = r.budget.unwrap();
        assert!(rb.boost_back_m_s > 300.0, "boost-back {:.0}", rb.boost_back_m_s);
        assert!(r.reserve_kg > d.reserve_kg, "{:.0} > {:.0}", r.reserve_kg, d.reserve_kg);
        assert!(rb.staging_speed_m_s < b.staging_speed_m_s, "more reserve stages slower");

        // A steel skin survives a faster entry and burns less for it.
        let steel = design(Some(FlybackMode::Downrange), StructuralMaterial::Steel);
        let sb = steel.stage_groups[0][0].flyback().unwrap().budget.unwrap();
        assert!(sb.skin_speed_m_s > b.skin_speed_m_s);
        assert!(sb.entry_burn_m_s < b.entry_burn_m_s, "{:.0} < {:.0}", sb.entry_burn_m_s, b.entry_burn_m_s);

        // The reserve comes out of the payload, through the same arithmetic.
        let with = crate::rocket_perf::max_payload_to(&downrange, "earth_surface", "leo", &bal);
        let without = crate::rocket_perf::max_payload_to(&expendable, "earth_surface", "leo", &bal);
        let rtls_payload = crate::rocket_perf::max_payload_to(&rtls, "earth_surface", "leo", &bal);
        assert!(with < without && rtls_payload < with, "{rtls_payload:.0} < {with:.0} < {without:.0}");
        assert!(with > 0.4 * without, "downrange keeps most of the payload: {with:.0} of {without:.0}");
        // The figure is the flight (25_4_FLIGHT_RESERVE.md §2.2): at
        // the capability the flight's own reserve reaches orbit, a bit
        // more does not, and the heavier manifest holds less back than
        // the design's 10 t fit did.
        let at_cap = flown_for(&downrange, with, "earth_surface", &bal).expect("flies back");
        assert!(crate::location::DELTA_V_MAP.shortest_path_for_rocket("earth_surface", "leo", &at_cap, with).is_some());
        let over = flown_for(&downrange, with + 300.0, "earth_surface", &bal).unwrap();
        assert!(crate::location::DELTA_V_MAP.shortest_path_for_rocket("earth_surface", "leo", &over, with + 300.0).is_none());
        if with > 10_000.0 {
            assert!(at_cap.stage_groups[0][0].flyback_reserve_kg() < d.reserve_kg, "heavier stages slower and holds less back");
        }
        assert!(flown_for(&expendable, 1_000.0, "earth_surface", &bal).is_none(), "nothing to solve without a flyback");

        // Not a first stage, no legs: no way back.
        let mut wrong = downrange.clone();
        wrong.stage_groups.swap(0, 1);
        assert_eq!(flyback_verdict(&wrong, 1, 0), Some(FlybackVerdict::NotFirstStage));
        let mut legless = downrange.clone();
        legless.stage_groups[0][0].legs = None;
        assert_eq!(flyback_verdict(&legless, 0, 0), Some(FlybackVerdict::NoLegs));
    }
    use super::*;
    use crate::engine::EngineCycle;
    use crate::stage::{LandingBurn, Stage};
    use crate::location::LocationId;

    fn lander(thrust_n: f64, cycle: EngineCycle, engines: u32, landing: Option<u32>) -> Stage {
        let mut engine = crate::test_util::kerolox_engine(1, thrust_n, 150.0, 311.0);
        engine.cycle = cycle;
        Stage {
            id: crate::stage::StageId(1), name: "Lander".into(), engine, engine_count: engines,
            propellant_mass_kg: 2_350.0, structural_mass_kg: 2_000.0, fairing: None,
            material: crate::structure::StructuralMaterial::Aluminium, power_sources: Vec::new(),
            landing: landing.map(|n| LandingBurn { engines: n, on: LocationId::of("lunar_surface"), flyback: None }), heat_shield: None, legs: None, recovery: None,
            docking_port: None, refinements: Default::default(), landings: 0, avionics_w: 0.0,
        }
    }

    /// Hover needs the engines to throttle to the stage's weight; the
    /// hoverslam band is absolute, so the same excess reads the same on
    /// any body; past the ceiling nothing lands.
    #[test]
    fn hover_hoverslam_and_the_ceiling() {
        let cfg = EdlConfig::default();
        let moon = 1.62;
        // A 45 kN pressure-fed descent engine at 10 % on 4.5 t: 1 m/s², under lunar g.
        let lm = lander(45_000.0, EngineCycle::PressureFed, 1, Some(1));
        let excess = touchdown_excess_m_s2(&lm, 4_500.0, moon).unwrap();
        assert!(excess < 0.0, "{excess}");
        assert_eq!(verdict_for_excess(Some(excess), &cfg), LandingVerdict::Hover);
        // The same engine as a gas generator (60 %): 6 m/s² over 1.62 → a hoverslam.
        let gg = lander(45_000.0, EngineCycle::GasGenerator, 1, Some(1));
        let excess = touchdown_excess_m_s2(&gg, 4_500.0, moon).unwrap();
        assert!((excess - (6.0 - moon)).abs() < 1e-9);
        match verdict_for_excess(Some(excess), &cfg) {
            LandingVerdict::Hoverslam { excess_m_s2 } => assert!((excess_m_s2 - excess).abs() < 1e-9),
            other => panic!("{other:?}"),
        }
        // Four gas-generator engines lit: 22 m/s² over gravity — nothing lands.
        let four = lander(45_000.0, EngineCycle::GasGenerator, 4, Some(4));
        let excess = touchdown_excess_m_s2(&four, 4_500.0, moon).unwrap();
        assert!((excess - (24.0 - moon)).abs() < 1e-9);
        assert!(matches!(verdict_for_excess(Some(excess), &cfg), LandingVerdict::TooMuchThrust { .. }));
        // The excess is in m/s² whatever the body: the Hoverslam band on Earth is the same width.
        let on_earth = touchdown_excess_m_s2(&gg, 4_500.0, 9.81).unwrap();
        assert!((on_earth - (6.0 - 9.81)).abs() < 1e-9, "and here it hovers");
        // No landing burn: no verdict to compute.
        assert_eq!(touchdown_excess_m_s2(&lander(45_000.0, EngineCycle::PressureFed, 1, None), 4_500.0, moon), None);
        assert_eq!(verdict_for_excess(None, &cfg), LandingVerdict::NoBurn);
        assert!(!LandingVerdict::NoBurn.can_land());
    }

    /// The shield is solved from the heat, the density and the wall
    /// behind it (25_2_EDL_CORE.md §2.2): LEO return at β 300 needs tens
    /// of kg/m², a lunar return about twice that, a broad Mars lander a
    /// few; a steel wall takes more soak than aluminium, so the shield
    /// in front of it is lighter; over the rating the risk ramps to
    /// certainty.
    #[test]
    fn shields_are_solved_from_heat_and_the_wall() {
        use crate::structure::StructuralMaterial as M;
        let cfg = EdlConfig::default();
        let q = |v: f64, beta: f64| entry_heat_j_m2(v, beta, &cfg);
        assert!((q(7_800.0, 300.0) / 1e6 - 91.3).abs() < 1.0, "{}", q(7_800.0, 300.0) / 1e6);
        assert!(q(11_500.0, 300.0) > 2.5 * q(7_800.0, 300.0), "heat goes as v³");
        let steel = wall_heat_capacity_j_m2(20.0, M::Steel);
        let aluminium = wall_heat_capacity_j_m2(20.0, M::Aluminium);
        assert!(steel > 2.0 * aluminium, "{steel} vs {aluminium}");
        let leo_steel = shield_areal_density_kg_m2(q(8_000.0, 300.0), steel, &cfg);
        let leo_al = shield_areal_density_kg_m2(q(8_000.0, 300.0), aluminium, &cfg);
        assert!((20.0..35.0).contains(&leo_steel), "{leo_steel}");
        assert!(leo_al > leo_steel * 1.1, "{leo_al} vs {leo_steel}");
        let lunar_steel = shield_areal_density_kg_m2(q(11_500.0, 300.0), steel, &cfg);
        let lunar_al = shield_areal_density_kg_m2(q(11_500.0, 300.0), aluminium, &cfg);
        assert!((45.0..80.0).contains(&lunar_steel), "{lunar_steel}");
        eprintln!("shield kg/m²: LEO steel {leo_steel:.1} al {leo_al:.1}; lunar steel {lunar_steel:.1} al {lunar_al:.1}");
        assert!(lunar_al > lunar_steel, "steel saves shield at lunar speeds too");
        let mars = shield_areal_density_kg_m2(q(6_000.0, 150.0), steel, &cfg);
        assert!((2.0..12.0).contains(&mars), "{mars}");
        assert_eq!(shield_areal_density_kg_m2(1.0e6, 5.0e6, &cfg), 0.0, "a wall that takes it bare needs nothing");
        // Over the rating.
        assert_eq!(burn_through_risk(90.0, 100.0, &cfg), 0.0);
        assert!((burn_through_risk(125.0, 100.0, &cfg) - 0.5).abs() < 1e-9);
        assert_eq!(burn_through_risk(200.0, 100.0, &cfg), 1.0);
        assert_eq!(burn_through_risk(10.0, 0.0, &cfg), 1.0, "no shield at all");
    }

    /// Only the shielded top group aerobrakes, and the descent's entry
    /// speed is read off the first leg of the trailing aerobraked run.
    #[test]
    fn the_shielded_top_stage_aerobrakes_and_the_chain_sets_the_speed() {
        use crate::flight::FlightLeg;
        use crate::stage::{EntryRating, HeatShield};
        let mut design = crate::rocket::RocketDesign {
            id: crate::rocket::RocketDesignId(1), name: "Capsule".into(),
            stage_groups: vec![
                vec![lander(500_000.0, EngineCycle::GasGenerator, 1, None)],
                vec![lander(20_000.0, EngineCycle::PressureFed, 1, None)],
            ],
        };
        assert_eq!(aerobrake_leg(&design, 1, "leo", "earth_surface"), None, "no shield");
        design.stage_groups[1][0].heat_shield = Some(HeatShield {
            rating: EntryRating::LeoReturn, areal_density_kg_m2: 30.0, mass_kg: 100.0, rated_heat_j_m2: 1.0e8,
        });
        assert_eq!(aerobrake_leg(&design, 1, "leo", "earth_surface"), Some(7_800.0));
        assert_eq!(aerobrake_leg(&design, 0, "leo", "earth_surface"), Some(7_800.0), "a service module below makes the burn and separates");
        assert_eq!(aerobrake_leg(&design, 1, "leo", "gto"), None);

        let leg = |from: &str, to: &str, aerobraked: bool, speed: Option<f64>| FlightLeg {
            from: LocationId::of(from), to: LocationId::of(to), delta_v_cost: 0.0, burn_days: 0, coast_days: 0,
            aerobraked, entry_speed_m_s: speed,
        };
        let lunar_return = vec![
            leg("earth_surface", "leo", false, None),
            leg("leo", "lunar_orbit", false, None),
            leg("lunar_orbit", "leo", true, Some(11_000.0)),
            leg("leo", "earth_surface", true, Some(7_800.0)),
        ];
        assert_eq!(route_entry_speed(&lunar_return), Some(11_000.0));
        assert_eq!(route_entry_speed(&lunar_return[..2]), None);
    }

    /// Through air the canopy sets the touchdown: parachutes bring a
    /// capsule to a splashdown on Earth but cannot open in Mars's air,
    /// the supersonic canopy opens there but leaves it far too fast for
    /// legs, so a Mars lander burns the last of it; nothing at all is
    /// no way down (25_2_EDL_CORE.md §2.2–2.3).
    #[test]
    fn canopies_set_the_touchdown() {
        use crate::balance_config::BodiesConfig;
        use crate::stage::{LandingBurn, Legs, Recovery, RecoveryKind};
        let cfg = EdlConfig::default();
        let bodies = BodiesConfig::default();
        let mut capsule = lander(60_000.0, EngineCycle::PressureFed, 1, None);
        capsule.propellant_mass_kg = 400.0;
        let design_with = |stage: crate::stage::Stage| crate::rocket::RocketDesign {
            id: crate::rocket::RocketDesignId(1), name: "Capsule".into(), stage_groups: vec![vec![stage]],
        };
        assert_eq!(landing_verdict(&design_with(capsule.clone()), 0.0, "earth_surface", &cfg, &bodies), Some(LandingVerdict::NoWayDown));

        capsule.recovery = Some(Recovery { kind: RecoveryKind::Parachutes, rated_mass_kg: 0.0, mass_kg: 0.0, drag_area_m2: 0.0 });
        capsule.fit_edl(0.0, &cfg, &bodies);
        let canopy = capsule.recovery.clone().unwrap();
        assert!((canopy.rated_mass_kg - capsule.dry_mass_kg() - 400.0 + canopy.mass_kg).abs() < 1.0, "rated for the wet stage: {canopy:?}");
        assert!((canopy.mass_kg - cfg.parachutes_mass_fraction * canopy.rated_mass_kg).abs() < 1e-6);
        let earth = landing_verdict(&design_with(capsule.clone()), 0.0, "earth_surface", &cfg, &bodies).unwrap();
        match earth {
            LandingVerdict::Splashdown { speed_m_s } => assert!(speed_m_s < cfg.parachutes_design_speed_m_s && speed_m_s > 5.0, "{speed_m_s}"),
            other => panic!("{other:?}"),
        }
        assert!(matches!(
            landing_verdict(&design_with(capsule.clone()), 0.0, "mars_surface", &cfg, &bodies),
            Some(LandingVerdict::ChuteCannotOpen { .. })
        ));
        // Legs on Earth under parachutes: 7 m/s against 3 is a sure loss.
        let mut legged = capsule.clone();
        legged.legs = Some(Legs { mass_kg: 50.0 });
        match landing_verdict(&design_with(legged), 0.0, "earth_surface", &cfg, &bodies).unwrap() {
            LandingVerdict::TooFast { risk, limit_m_s, .. } => { assert_eq!(risk, 1.0); assert_eq!(limit_m_s, cfg.legs_touchdown_limit_m_s); }
            other => panic!("{other:?}"),
        }

        // Mars: a lander in a broad aeroshell is light enough for the
        // supersonic canopy to open, at ~60 m/s; the burn and legs
        // finish it. A five-tonne brick is too dense for any canopy.
        use crate::stage::{EntryRating, HeatShield};
        let mut mars = capsule.clone();
        mars.structural_mass_kg = 800.0;
        mars.heat_shield = Some(HeatShield { rating: EntryRating::MarsOrbit, areal_density_kg_m2: 0.0, mass_kg: 0.0, rated_heat_j_m2: 0.0 });
        mars.recovery = Some(Recovery { kind: RecoveryKind::SupersonicChute, rated_mass_kg: 0.0, mass_kg: 0.0, drag_area_m2: 0.0 });
        mars.fit_edl(0.0, &cfg, &bodies);
        let beta = ballistic_coefficient(mars.dry_mass_kg(), mars.base_area_m2(&bodies), &cfg);
        assert!(beta < cfg.thin_air_chute_beta_limit_kg_m2, "β {beta}");
        match landing_verdict(&design_with(mars.clone()), 0.0, "mars_surface", &cfg, &bodies).unwrap() {
            LandingVerdict::NoLegs => {}
            other => panic!("no legs, no water on Mars: {other:?}"),
        }
        mars.legs = Some(Legs { mass_kg: 50.0 });
        match landing_verdict(&design_with(mars.clone()), 0.0, "mars_surface", &cfg, &bodies).unwrap() {
            LandingVerdict::TooFast { speed_m_s, risk, .. } => { assert!((30.0..70.0).contains(&speed_m_s), "{speed_m_s}"); assert_eq!(risk, 1.0); }
            other => panic!("{other:?}"),
        }
        mars.landing = Some(LandingBurn { engines: 1, on: LocationId::of("mars_surface"), flyback: None });
        assert!(landing_verdict(&design_with(mars), 0.0, "mars_surface", &cfg, &bodies).unwrap().can_land());
        let mut brick = capsule.clone();
        brick.structural_mass_kg = 5_000.0;
        brick.heat_shield = Some(HeatShield { rating: EntryRating::MarsOrbit, areal_density_kg_m2: 0.0, mass_kg: 0.0, rated_heat_j_m2: 0.0 });
        brick.recovery = Some(Recovery { kind: RecoveryKind::SupersonicChute, rated_mass_kg: 0.0, mass_kg: 0.0, drag_area_m2: 0.0 });
        brick.fit_edl(0.0, &cfg, &bodies);
        assert!(matches!(
            landing_verdict(&design_with(brick), 0.0, "mars_surface", &cfg, &bodies),
            Some(LandingVerdict::ChuteCannotOpen { reason }) if reason.contains("dense")
        ));
        // The physics helpers themselves.
        assert!((terminal_velocity_m_s(1_000.0, 409.0, 0.8, 9.81, 1.225) - 7.0).abs() < 0.1);
        assert_eq!(touchdown_risk(2.0, 3.0, &cfg), 0.0);
        assert!((touchdown_risk(4.5, 3.0, &cfg) - 0.5).abs() < 1e-9);
    }

    /// The landing charge is a gravity loss: Apollo's module paid about
    /// 230 m/s coming down at 3 m/s²; a sharper braking burn pays less,
    /// and air or no surface pays nothing here.
    #[test]
    fn landing_loss_is_gravity_times_burn_time() {
        let lm = landing_gravity_loss("lunar_surface", 1_700.0, 3.0);
        assert!((lm - 1.62 * (1_700.0 / 3.0) * LANDING_PATH_SINE).abs() < 1.0, "{lm}");
        assert!((200.0..260.0).contains(&lm), "{lm}");
        assert!(landing_gravity_loss("lunar_surface", 1_700.0, 6.0) < lm);
        assert_eq!(landing_gravity_loss("earth_surface", 7_800.0, 10.0), 0.0, "air: not this model");
        assert_eq!(landing_gravity_loss("leo", 1_000.0, 10.0), 0.0, "no surface");
        assert_eq!(landing_gravity_loss("lunar_surface", 1_700.0, 0.0), 0.0, "nothing to brake with");
    }
}
