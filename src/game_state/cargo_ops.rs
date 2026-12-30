//! Cargo collected away from Earth (28_2_DOCKING_AND_CARGO.md §3):
//! loading it where it is found, moving it between docked vehicles and
//! putting it off. A mission's steps and the Launches tab's keys both
//! come through here.

use super::*;
use crate::cargo::{CargoKind, LoadFor};
use crate::flight::{contracts_aboard, Payload};

impl Spacecraft {
    /// Bring the vehicle's idea of what it carries up to date with what
    /// it carries.
    fn weigh_payloads(&mut self) {
        self.rocket.payload_mass_kg = self.payloads.iter().map(|p| p.mass_kg()).sum();
    }
}

impl GameState {
    /// The contracts the cargo of `kind` at `from` could be loaded for
    /// by hand: on the books, asking for just that, and with none of it
    /// aboard anything or promised to a mission.
    pub fn contracts_collecting(&self, kind: CargoKind, from: crate::location::LocationId) -> Vec<crate::contract::ContractId> {
        let spoken_for = self.contracts_spoken_for();
        self.player_company.active_contracts.iter()
            .filter(|c| c.collect == Some(crate::cargo::Collect { kind, from }) && !spoken_for.contains(&c.id))
            .map(|c| c.id).collect()
    }

    /// Take cargo aboard a parked spacecraft where it is found: at once,
    /// for nothing, as much as is asked. What it can then lift is the
    /// limit.
    pub fn load_cargo(&mut self, spacecraft_index: usize, kind: CargoKind, load: LoadFor) -> Result<(), String> {
        let sc = self.spacecraft.get(spacecraft_index).ok_or("No such spacecraft")?;
        let from = sc.location;
        if !from.cargo_offered().contains(&kind) {
            return Err(format!("There is no {} at {}", kind.name(), from.location().display_name));
        }
        let (mass_kg, contract) = match load {
            LoadFor::Own { kg } if kg.is_finite() && kg > 0.0 => (kg, None),
            LoadFor::Own { .. } => return Err("There is nothing to load".into()),
            LoadFor::Contract(id) => {
                let c = self.player_company.active_contracts.iter().find(|c| c.id == id)
                    .ok_or("The contract it was for has expired")?;
                if c.collect != Some(crate::cargo::Collect { kind, from }) {
                    return Err(format!("{} does not want {} from {}", c.name, kind.name(), from.location().display_name));
                }
                let already = self.active_flights.iter().map(|f| &f.payloads)
                    .chain(self.spacecraft.iter().map(|s| &s.payloads))
                    .any(|p| contracts_aboard(p).contains(&id));
                if already {
                    return Err(format!("The cargo for {} is already on its way", c.name));
                }
                (c.payload_kg, Some(id))
            }
        };
        let cargo = Payload::Cargo { kind, mass_kg, origin: from, contract };
        let sc = &mut self.spacecraft[spacecraft_index];
        let event = GameEvent::CargoLoaded {
            spacecraft: sc.name.clone(), cargo: cargo.describe(), location: from.location().display_name.to_string(),
        };
        sc.payloads.push(cargo);
        sc.weigh_payloads();
        self.log(event);
        Ok(())
    }

    /// Move one lot of cargo between a parked spacecraft and a vehicle
    /// docked to it (`payloads[docked]`): payload `item` of the
    /// spacecraft goes `down` into the docked vehicle, or `item` of that
    /// comes up.
    pub fn transfer_cargo(&mut self, spacecraft_index: usize, docked: usize, down: bool, item: usize) -> Result<(), String> {
        let sc = self.spacecraft.get_mut(spacecraft_index).ok_or("No such spacecraft")?;
        let Some(Payload::Spacecraft { nested_payloads, .. }) = sc.payloads.get(docked) else {
            return Err(format!("Nothing is docked with {} there", sc.name));
        };
        let source = if down { &sc.payloads } else { nested_payloads };
        if !source.get(item).is_some_and(|p| p.is_cargo()) {
            return Err("That is not cargo".into());
        }
        // Taking it off the spacecraft's own list moves what is after it.
        let (from_top, docked) = if down {
            (Some(sc.payloads.remove(item)), if item < docked { docked - 1 } else { docked })
        } else {
            (None, docked)
        };
        let Payload::Spacecraft { nested_payloads, rocket, name, .. } = &mut sc.payloads[docked] else { unreachable!("found above") };
        let docked_name = name.clone();
        let (cargo, up) = match from_top {
            Some(cargo) => {
                let words = cargo.describe();
                nested_payloads.push(cargo);
                (words, None)
            }
            None => {
                let cargo = nested_payloads.remove(item);
                (cargo.describe(), Some(cargo))
            }
        };
        rocket.payload_mass_kg = nested_payloads.iter().map(|p| p.mass_kg()).sum();
        sc.payloads.extend(up);
        sc.weigh_payloads();
        let (from, to) = if down { (sc.name.clone(), docked_name) } else { (docked_name, sc.name.clone()) };
        self.log(GameEvent::CargoTransferred { cargo, from, to });
        Ok(())
    }

    /// Put a collected lot off a parked spacecraft, or off the vehicle
    /// docked to it as `payloads[docked]`: it is gone. A contract it was
    /// for can be loaded for again.
    pub fn put_off_cargo(&mut self, spacecraft_index: usize, docked: Option<usize>, item: usize) -> Result<(), String> {
        let sc = self.spacecraft.get_mut(spacecraft_index).ok_or("No such spacecraft")?;
        let location = sc.location.location().display_name.to_string();
        let (name, hold) = match docked {
            None => (sc.name.clone(), &mut sc.payloads),
            Some(d) => match sc.payloads.get_mut(d) {
                Some(Payload::Spacecraft { name, nested_payloads, .. }) => (name.clone(), nested_payloads),
                _ => return Err(format!("Nothing is docked with {} there", sc.name)),
            },
        };
        if !matches!(hold.get(item), Some(Payload::Cargo { .. })) {
            return Err("Only cargo collected out there can be put off".into());
        }
        let cargo = hold.remove(item).describe();
        if let Some(Payload::Spacecraft { nested_payloads, rocket, .. }) = docked.and_then(|d| sc.payloads.get_mut(d)) {
            rocket.payload_mass_kg = nested_payloads.iter().map(|p| p.mass_kg()).sum();
        }
        sc.weigh_payloads();
        self.log(GameEvent::CargoPutOff { spacecraft: name, cargo, location });
        Ok(())
    }
}
