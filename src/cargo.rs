//! Cargo that comes from somewhere (28_2_DOCKING_AND_CARGO.md §3): what
//! kinds there are, and what a contract that wants some asks for.
//! `Payload::Cargo` is a lot of it aboard a vehicle;
//! `location::LocationId::cargo_offered` is where it is found.

use serde::{Deserialize, Serialize};

use crate::contract::ContractId;
use crate::location::LocationId;

/// What cargo is. Materials and propellants will join these wrapped
/// from the lists the game already has (`Material(Resource)`,
/// `Propellant(Propellant)`), once there is somewhere to make or use
/// them away from Earth.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CargoKind {
    LunarRegolith,
    AsteroidRegolith,
    MarsSoil,
}

impl CargoKind {
    pub fn name(self) -> &'static str {
        match self {
            CargoKind::LunarRegolith => "lunar regolith",
            CargoKind::AsteroidRegolith => "asteroid regolith",
            CargoKind::MarsSoil => "Mars soil",
        }
    }
}

/// What a contract wants collected, and where: its `payload_kg` of
/// `kind`, from there and nowhere else, brought to its destination.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Collect {
    pub kind: CargoKind,
    pub from: LocationId,
}

/// Whose cargo is being loaded. It is settled here and never changes:
/// a customer's lot is the contract's mass, and a lot of your own can
/// never be sold to a contract that turns up later.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LoadFor {
    Contract(ContractId),
    Own { kg: f64 },
}
