//! Complexity tables for engines and rockets. Deliberately NOT part of
//! `BalanceConfig`: complexity already drives cost/flaw/work scaling,
//! and these tables are design decisions rather than tuning knobs.
//! Tunable work/cost formulas live in `balance_config`.

use crate::engine::EngineCycle;
use crate::propellant::Propellant;

/// Complexity of an engine cycle type (5-9 range). The expander sits
/// level with the gas generator: no gas generator to light, one fewer
/// combustion device, failures that tend to be benign (21_2 §A).
pub fn cycle_complexity(cycle: EngineCycle) -> u32 {
    match cycle {
        EngineCycle::PressureFed => 5,
        EngineCycle::GasGenerator => 6,
        EngineCycle::Expander => 6,
        EngineCycle::StagedCombustion => 8,
        EngineCycle::FullFlow => 9,
        EngineCycle::NuclearThermal => 10,
        EngineCycle::ElectricPropulsion => 8,
        EngineCycle::SolarSail => 6,
    }
}

/// Complexity contribution from the fuel/propellant type.
/// Room temperature = 3, cryogenic = 4, hydrogen = 5.
pub fn fuel_complexity(propellants: &[Propellant]) -> u32 {
    propellants.iter().map(|p| single_fuel_complexity(*p)).max().unwrap_or(3)
}

fn single_fuel_complexity(p: Propellant) -> u32 {
    match p {
        Propellant::LH2 => 5,
        Propellant::LOX | Propellant::Methane => 4,
        Propellant::RP1 | Propellant::UDMH | Propellant::NTO | Propellant::SolidMix | Propellant::Xenon => 3,
    }
}

/// "Unexpected problems" factor for a propellant mix.
/// Currently only hydrogen has this (metal embrittlement).
/// Future: world seed lookup for exotic propellants.
pub fn problems_factor(propellants: &[Propellant]) -> u32 {
    if propellants.iter().any(|p| matches!(p, Propellant::LH2)) {
        1
    } else {
        0
    }
}

/// Combined complexity from cycle and fuel: the max of cycle and fuel
/// complexity, +1 if they are equal, plus the propellant's problems
/// factor (hydrogen's embrittlement). The problems factor used to count
/// only toward flaws and design work (`effective_complexity`); since
/// 21_ENGINES.md step 5 it counts toward build work too, so a hydrolox
/// engine is one complexity point harder to build as well as to design.
/// The cycle's share of *build* complexity (26_TODO_SWEEP.md §4b): how
/// hard each unit is to make, as against `cycle_complexity`, which is
/// how hard the design is and how many flaws it draws. The closed
/// cycles sit one over the gas generator here rather than two or three:
/// a preburner is more production work than a gas generator, but not
/// twice; their extra is in the design.
pub fn cycle_build_complexity(cycle: EngineCycle) -> u32 {
    match cycle {
        EngineCycle::PressureFed => 5,
        EngineCycle::GasGenerator => 6,
        EngineCycle::Expander => 6,
        EngineCycle::StagedCombustion => 7,
        EngineCycle::FullFlow => 7,
        EngineCycle::NuclearThermal => 8,
        EngineCycle::ElectricPropulsion => 7,
        EngineCycle::SolarSail => 6,
    }
}

/// The fuel rule: the larger of the cycle's and the propellants' figures,
/// one more when they tie, one more for hydrogen.
fn combine(cycle_figure: u32, propellants: &[Propellant]) -> u32 {
    let fc = fuel_complexity(propellants);
    let base = if cycle_figure == fc { cycle_figure + 1 } else { cycle_figure.max(fc) };
    base + problems_factor(propellants)
}

/// Design complexity: the project's stored figure — design work, the
/// flaw pool, the technology penalties.
pub fn combined_complexity(cycle: EngineCycle, propellants: &[Propellant]) -> u32 {
    combine(cycle_complexity(cycle), propellants)
}

/// Build complexity: what `WorkConfig::engine_build_work` takes. Derived
/// from the cycle and propellants, never stored (26_TODO_SWEEP.md §4b).
pub fn build_complexity(cycle: EngineCycle, propellants: &[Propellant]) -> u32 {
    combine(cycle_build_complexity(cycle), propellants)
}

/// Effective complexity for flaw generation and design work. The
/// problems factor is already inside `combined_complexity`; this stays
/// as the name flaw and design code ask for.
pub fn effective_complexity(cycle: EngineCycle, propellants: &[Propellant]) -> u32 {
    combined_complexity(cycle, propellants)
}

/// Rocket integration complexity based on design characteristics.
/// Factors: number of stages, unique engine types, parallel stages.
/// Range: ~3-8.
pub fn rocket_complexity(
    total_stages: u32,
    unique_engine_types: u32,
    max_parallel_stages: u32,
) -> u32 {
    let base = 3u32;
    let stage_factor = total_stages.saturating_sub(1); // each extra stage adds 1
    let engine_variety = unique_engine_types.saturating_sub(1); // each extra type adds 1
    let parallel_factor = if max_parallel_stages > 1 { 1 } else { 0 }; // boosters add 1

    (base + stage_factor + engine_variety + parallel_factor).min(8)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 26_TODO_SWEEP.md §4b: the closed cycles are harder to design than
    /// to build; the open ones are the same on both counts.
    #[test]
    fn build_complexity_splits_from_design_complexity() {
        let kerolox = [Propellant::LOX, Propellant::RP1];
        let hydrolox = [Propellant::LOX, Propellant::LH2];
        assert_eq!((combined_complexity(EngineCycle::GasGenerator, &kerolox), build_complexity(EngineCycle::GasGenerator, &kerolox)), (6, 6));
        assert_eq!((combined_complexity(EngineCycle::StagedCombustion, &kerolox), build_complexity(EngineCycle::StagedCombustion, &kerolox)), (8, 7));
        assert_eq!((combined_complexity(EngineCycle::FullFlow, &kerolox), build_complexity(EngineCycle::FullFlow, &kerolox)), (9, 7));
        // The fuel rule applies to both: hydrogen's problems factor.
        assert_eq!((combined_complexity(EngineCycle::Expander, &hydrolox), build_complexity(EngineCycle::Expander, &hydrolox)), (7, 7));
        assert_eq!((combined_complexity(EngineCycle::StagedCombustion, &hydrolox), build_complexity(EngineCycle::StagedCombustion, &hydrolox)), (9, 8));
    }

    #[test]
    fn test_cycle_complexity_range() {
        assert_eq!(cycle_complexity(EngineCycle::PressureFed), 5);
        assert_eq!(cycle_complexity(EngineCycle::GasGenerator), 6);
        assert_eq!(cycle_complexity(EngineCycle::Expander), 6);
        assert_eq!(cycle_complexity(EngineCycle::StagedCombustion), 8);
        assert_eq!(cycle_complexity(EngineCycle::FullFlow), 9);
    }

    #[test]
    fn test_fuel_complexity_room_temp() {
        assert_eq!(single_fuel_complexity(Propellant::RP1), 3);
        assert_eq!(single_fuel_complexity(Propellant::UDMH), 3);
        assert_eq!(single_fuel_complexity(Propellant::NTO), 3);
        assert_eq!(single_fuel_complexity(Propellant::SolidMix), 3);
    }

    #[test]
    fn test_fuel_complexity_cryogenic() {
        assert_eq!(single_fuel_complexity(Propellant::LOX), 4);
        assert_eq!(single_fuel_complexity(Propellant::Methane), 4);
    }

    #[test]
    fn test_fuel_complexity_hydrogen() {
        assert_eq!(single_fuel_complexity(Propellant::LH2), 5);
    }

    #[test]
    fn test_fuel_complexity_takes_max() {
        // Kerolox: LOX=4, RP1=3 → max=4
        assert_eq!(fuel_complexity(&[Propellant::LOX, Propellant::RP1]), 4);
        // Hydrolox: LOX=4, LH2=5 → max=5
        assert_eq!(fuel_complexity(&[Propellant::LOX, Propellant::LH2]), 5);
        // Hypergolic: UDMH=3, NTO=3 → max=3
        assert_eq!(fuel_complexity(&[Propellant::UDMH, Propellant::NTO]), 3);
    }

    #[test]
    fn test_problems_factor() {
        assert_eq!(problems_factor(&[Propellant::LOX, Propellant::RP1]), 0);
        assert_eq!(problems_factor(&[Propellant::LOX, Propellant::LH2]), 1);
        assert_eq!(problems_factor(&[Propellant::SolidMix]), 0);
    }

    #[test]
    fn test_combined_complexity_kerolox_gg() {
        // GG=6, Kerolox fuel=4 → max(6,4)=6
        let c = combined_complexity(EngineCycle::GasGenerator, &[Propellant::LOX, Propellant::RP1]);
        assert_eq!(c, 6);
    }

    #[test]
    fn test_combined_complexity_hydrolox_pressure_fed() {
        // PressureFed=5, Hydrolox fuel=5 → equal, so 5+1=6, plus
        // hydrogen's problems factor → 7
        let c = combined_complexity(EngineCycle::PressureFed, &[Propellant::LOX, Propellant::LH2]);
        assert_eq!(c, 7);
    }

    #[test]
    fn test_combined_complexity_hydrolox_expander() {
        // Expander=6, Hydrolox fuel=5 → max(6,5)=6, plus hydrogen's
        // problems factor → 7, level with the hydrolox gas generator
        let c = combined_complexity(EngineCycle::Expander, &[Propellant::LOX, Propellant::LH2]);
        assert_eq!(c, 7);
        assert_eq!(c, combined_complexity(EngineCycle::GasGenerator, &[Propellant::LOX, Propellant::LH2]));
        // Design work and flaws see the same figure as build work.
        assert_eq!(effective_complexity(EngineCycle::Expander, &[Propellant::LOX, Propellant::LH2]), 7);
    }

    #[test]
    fn test_combined_complexity_hypergolic_pressure_fed() {
        // PressureFed=5, Hypergolic fuel=3 → max(5,3)=5
        let c = combined_complexity(EngineCycle::PressureFed, &[Propellant::UDMH, Propellant::NTO]);
        assert_eq!(c, 5);
    }

    #[test]
    fn test_effective_complexity_includes_problems() {
        // Hydrolox Expander: max(6,5)=6, problems=1 → 7
        let e = effective_complexity(EngineCycle::Expander, &[Propellant::LOX, Propellant::LH2]);
        assert_eq!(e, 7);
        // Kerolox GG: combined=6, problems=0 → 6
        let e = effective_complexity(EngineCycle::GasGenerator, &[Propellant::LOX, Propellant::RP1]);
        assert_eq!(e, 6);
    }

    #[test]
    fn test_rocket_complexity_simple() {
        // 2 stages, 1 engine type, no parallel = 3 + 1 + 0 + 0 = 4
        assert_eq!(rocket_complexity(2, 1, 1), 4);
    }

    #[test]
    fn test_rocket_complexity_with_boosters() {
        // 3 stages, 2 engine types, parallel boosters = 3 + 2 + 1 + 1 = 7
        assert_eq!(rocket_complexity(3, 2, 2), 7);
    }

    #[test]
    fn test_rocket_complexity_capped() {
        // Even extreme rockets cap at 8
        assert_eq!(rocket_complexity(6, 4, 3), 8);
    }

    #[test]
    fn test_rocket_complexity_minimum() {
        // Single stage, 1 engine type, no parallel = 3
        assert_eq!(rocket_complexity(1, 1, 1), 3);
    }

}
