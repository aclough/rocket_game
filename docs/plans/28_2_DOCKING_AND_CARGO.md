# 28.2 — Docking ports, cargo and the sample return

The rest of 28_NONLINEAR_STAGING.md: its steps 4 (docking port and
rendezvous flaw), 5 (tagged cargo) and 6 (a bot, and filing). Steps 1–3
are done, the third as 28.1. Hand-over stays parked: the outermost
vehicle drives.

At the end of it this flies, and pays:

```
roles  Booster (on pad) · Tug (on Booster) · Lander (on Tug)
slot   Sample: 60 kg of asteroid regolith, collected on Bennu
 1  Fly      Booster → LEO
 2  Release  Booster lets go Tug
 3  Abandon  Booster
 4  Fly      Tug → Bennu orbit
 5  Release  Tug lets go Lander
 6  Fly      Lander → Bennu surface
 7  Load     Sample aboard Lander
 8  Fly      Lander → Bennu orbit
 9  Dock     Lander onto Tug
10  Transfer Sample, Lander → Tug
11  Release  Tug lets go Lander
12  Abandon  Lander
13  Fly      Tug → Earth surface
14  Deliver  Sample
```

## 1. The docking port

Settled in plan 28 (Q10, Q14): a fitting in the designer, wanted on both
sides of a `Dock`, by script or by hand; none for riding up stacked.

- `Stage.docking_port: Option<DockingPort>`, with
  `DockingPort { mass_kg }`; the mass comes from balance, 50 kg (Q1).
- On the **top stage** only, the one still there after the others are
  dropped, as the heat shield and legs are.
- A missing port is a new `StepProblem` naming the vehicle, so the
  editor, the Missions tab and the launch all say so. The manual dock
  refuses with the same words.
- Old saves: every spacecraft and flight already off the ground, at any
  depth of nesting, gets a 0 kg port. Designs and units in inventory get
  none. Scripts with a `Dock` in them stop closing until their designs
  have ports.

## 2. The rendezvous flaw

Settled (Q4): mild, never a loss.

- `FlawPhase::Rendezvous`, needing a new `Feature::DockingPort`. Its
  flaws are a count of their own, as landing flaws are, so a design with
  no port draws exactly what it draws today.
- `FlawConsequence::ExtraDeltaV(m/s)`: the docking vehicle (`who`) burns
  that much more, or whatever it has left. The dock always succeeds.
- Rolls at every `Dock`, manual too (Q2). It is found in flight, or on
  the ground like any other.
- If the lost delta-v means a later step no longer closes, the run stops
  there and hands back, as now. The dry run does not hold a reserve for
  it; the margin column is where you leave one.

## 3. Cargo

### 3.1 What it is

```rust
Payload::Cargo { kind: CargoKind, mass_kg: f64, origin: LocationId, contract: Option<ContractId> }
```

Beside `ContractDelivery`, which stays as it is for outbound payloads.
Which kinds a location offers is fixed data next to the location graph:
lunar regolith on the Moon, asteroid regolith on Bennu and Eros, Mars
soil on Mars (Q3).

```rust
pub enum CargoKind { LunarRegolith, AsteroidRegolith, MarsSoil }
// later, when there is somewhere to make or sell them:
//   Material(Resource)      aluminium, steel, … the list rockets are built from
//   Propellant(Propellant)  for the depot
```

The later kinds wrap the lists the game already has, so a kilogram of
aluminium in orbit is the same aluminium a tank is costed from, and
adding them breaks no save. They are not added until something uses them.

**The tag is set at loading and never changes.** Cargo loaded for a
contract carries its id; cargo loaded with none is yours, and no contract
will ever take it. So regolith parked in LEO can't be sold to a sample
contract that turns up later (Q3), but a depot or a processing plant can
use it.

### 3.2 In a script

28.1 gave scripts contract slots, which plan 28 was written before. A
sample is a slot too, one that starts at a place and not aboard a role:

```rust
pub enum SlotStart {
    Aboard(RoleId),                                  // today's slots
    Collected { kind: CargoKind, from: LocationId }, // picked up on the way
}
Step::Load     { slot: ContractSlotId, who: RoleId }
Step::Transfer { slot: ContractSlotId, to: RoleId }
```

- `Load` works for a free vehicle at the slot's `from`, once per slot,
  instantly and for nothing (plan 28, Q11).
- `Transfer` moves a slot's cargo between two roles when one is aboard
  the other. It works for outbound payloads too: a parked tug could
  take the comsat and let the vehicle that brought it go.
- `Deliver` is unchanged: the slot's cargo, where its contract wants it.
- `planning_kg` is what the margins assume, as now, so "how much can the
  lander bring up" is changing that number and watching the column.
- `ContractSlot.aboard` becomes `start: SlotStart`; saved scripts are
  migrated.

A sample slot flown with no contract still loads its planning mass (Q4).

### 3.2.1 By hand (Q5)

Two keys on the Launches tab, beside dock and undock, for parked
spacecraft that no mission is flying:

- **Load**: pick a spacecraft where something can be collected, the kind,
  and what it is for: one of your contracts collecting that kind there,
  which sets the mass, or nobody, and you type the mass.
- **Transfer**: pick a docked pair, then a cargo or contract payload
  aboard either one, and it moves to the other.
- **Dump**: from the same list, for cargo too heavy to lift off with.

The mission steps and the keys call the same functions, so they can't
come to differ. A contract's cargo pays when it arrives at the
destination, whichever way it was flown.

### 3.3 The contract

`Contract` gains `collect: Option<Collect { kind, from }>`: bring
`payload_kg` of `kind` from there to `destination`.

- **Asteroid Prospecting** gets a second sort of campaign: samples from
  Bennu or Eros back to Earth's surface, light and well paid (Q6). The
  landings stay.
- **Who can bid.** `mission_can_serve` judges one design, and no one
  design can fly this. For a collect contract the question becomes "is
  there a saved mission that closes and delivers it?", which decides the
  contract's colour and gives the bid basis its cost: one of each unit
  the mission uses. You may still bid without one (Q7).
- Standing bid rules and the bots skip collect contracts.
- It flies as a mission or by hand (§3.2.1). The launch screen's contract
  list leaves it out, since nothing for it is aboard at launch.
- One contract's sample can't be aboard twice: loading it again is
  refused until the first is lost or dumped.
- Losing the sample leaves the contract open until its deadline, as
  losing any cargo after launch does.

## 4. The Δv planner

It goes, with its two modals and its state (Q15 of plan 28, Q4 of 28.1).
A one-role mission with a slot already does its "drop payload": the slot
weighs `planning_kg` until its `Deliver`. The planner's key opens the
editor on an unsaved one-role mission, for the design or spacecraft under
the cursor. That also brings a way to leave the editor without saving,
which 28.1 left open.

## 5. Steps

1. **The port.** Fitting, designer control, mass, both docks, the
   migration, the step problem. Bots unchanged, since none dock.
2. **The rendezvous flaw.** Phase, words, consequence, both docks.
3. **Cargo.** The payload, what places offer, `Collected` slots, `Load`,
   `Transfer`, the editor and the listings, then the same by hand. A test
   flies the mission at the top of this file to the end.
4. **The sample contract.** The market, who can bid, the bid basis, the
   delivery. Playable from here.
5. **The planner goes.**
6. **File 28 and 28.2.** No bot and no band (Q8).

One commit each, each with help, hints, render smoke and an old save
loading.

## 6. Questions

1. **What a port weighs.** One fixed mass is simple, but a figure that
   suits a crewed ship is most of a small sample lander. I would use
   50 kg, about right for a robotic craft and light for an Apollo.
   Alternatively a fraction of what it holds, as legs are, which gives
   one number to a port that may meet many things. I prefer the fixed
   50 kg.
   USER:  Given that we don't want to get into lots of different types of ports
   the 50 kg looks reasonable.
   CLAUDE: Fixed 50 kg, in the balance config.

2. **The flaw on a manual dock** as well as in a mission? I would say
   yes: otherwise docking by hand is the way to avoid it.
   USER:  Yes, absolutley.
   CLAUDE: Both, from one function.

3. **How many kinds of cargo** to start with? I suggest the three in
   §3.1. Only the asteroid ones would have a customer at first.
   USER:  Since we plan on getting into industrial uses eventually all the
   substnaces that go into contstrucing a rocket should also eventually be in
   cargo types.  We don't want the user grabbing a bunch of lunar regolith and
   parking it in LEO for future delivery since beyond the abastraction barrier
   its supposed to be from different Moon sites but our `Option<ContractId>`
   takes care of that.  Those kinds are fine but do think about how this will be
   extended later.
   CLAUDE: §3.1 now says how it grows: materials and propellants come in
   by wrapping the `Resource` and `Propellant` lists the game already
   has. And yes, `Option<ContractId>` stops the stockpiling, as long as
   the tag is only set at loading, which is now a stated rule.

4. **Samples with no contract.** Should a mission be able to bring
   regolith home with nobody asking? I would let it fly and be worth
   nothing, as a practice run, until there is a depot or a market to
   sell to.
   USER:  Yes, certainly.  We'll definetly want people bringing back regolith
   for processing or ratiation/debris shielding later.
   CLAUDE: Good. It stays aboard as untagged cargo, any mass you like.
   Landed on Earth it is simply gone, until something there wants it.

5. **Load and transfer by hand** on the Launches tab? If a mission stops
   half way with a sample aboard the lander, you can still dock the
   lander by hand and fly the pair home, but only if the pair can land.
   A manual transfer would save more missions. I would leave it out
   until it is missed.
   USER:  I think we ought to include it for completeness now.
   CLAUDE: In, as §3.2.1. It means a sample contract can be flown wholly
   by hand, so the "only through a mission" rule in §3.3 is gone. I added
   dumping cargo, or a lander loaded too heavy by hand would be stuck.

6. **The sample contract's numbers.** I had in mind 20–100 kg, at least
   $250M, 1–2 missions a campaign with 2–3 years' lead: more than the
   landing's $100M floor, for three vehicles in place of one. I would
   check the cost against a real mission in step 4 before settling it.
   USER:  That sounds plausible to me off hand but of course we'll have to test.
   CLAUDE: I'll bring you the cost of a real mission in step 4.

7. **Bidding without a mission that closes:** allowed with a warning, or
   refused? A campaign has years of lead, so I would allow it: win it,
   then design for it.
   Yes, I think that's right.
   CLAUDE: Allowed, with the warning.

8. **Is a bot worth it?** It would need its own logic for designing
   three vehicles and flying a script, for one contract a decade. The
   tests already fly the whole mission. I would run the sample mission
   200 times with full flaws as a band ("arrives home this often"), and
   leave a mission-flying bot until more contracts need one.
   USER:  Eh, too far away from what an actual player or AI company would do.
   CLAUDE: I read that as no to the 200-run band, and I wouldn't build the
   mission-flying bot either yet. So step 6 is only filing, and the test
   in step 3 is what keeps the mission working. If you meant you do want a
   bot that plays these properly, say so and I'll plan it on its own.

## 7. Record

**Step 1 (the port)** done. The fitting is a row in the stage's landing
editor (`[E]` in the designer), above Flyback. Decisions on the way:

- Two vehicles that meet with no port do not stop the planning: the
  editor marks the dock and goes on as if it held, so the steps after it
  keep their figures. The mission still does not close or launch.
- The docking lists on the Launches tab mark a craft that has no port.
- Found and fixed: the design fingerprint the route caches are keyed on
  left out shields, legs and canopies, so fitting one could show the
  route worked out before it. It now takes the whole dry mass.
- Saves are version 11.

**Step 2 (the rendezvous flaw)** done. A port draws two flaws on average,
each costing 20–150 m/s when it bites, found on the ground or in flight
like any other. Decisions on the way:

- Either side's port can bite: the target's flaws roll too, and the craft
  doing the docking burns the total.
- A port fitted to a design that is already finished draws its flaws in
  full, not the one-in-ten chance other modifications have. Otherwise
  every design from before ports would have had a nearly perfect one.
  Taking the port off takes its flaws with it.

**Step 3 (cargo)** done. Lunar regolith, asteroid regolith (Bennu, Eros)
and Mars soil can be collected, moved between docked vehicles and
delivered, in a mission or by hand; the sample return at the top of this
plan flies to payment in a test. No contract asks for any yet. Decisions
on the way:

- In the editor `[C]` on the left offers the places next to the roles,
  and `Load` and `Transfer` are `[L]` and `[T]` among the steps. On the
  Launches tab `[L]` was taken, so it is `[C]` Collect and `[T]`
  Transfer, with putting cargo off at the end of the `[T]` list.
- Only collected cargo can be put off, not a customer's satellite.
- The deploy flaws do not roll for collected cargo, which is carried off
  and not deployed. A touchdown that wrecks the payload does wreck it,
  and the contract stays open.
- Your own cargo is gone when it lands on Earth. A `Deliver` of it
  anywhere else puts it off there.
- Saves are version 12.

**Step 4 (the sample contract)** done. Asteroid Prospecting orders samples
from Bennu and Eros about as often as landings: 20–100 kg, 1–2 missions,
2–3 years' lead, bid on as a program like the rest. Decisions on the way:

- The round trip is about 380 days to Bennu and 480 to Eros, longer than
  the shortest time a landing contract gives, so samples have a range of
  their own: 660–840 days each.
- **What one costs** (`sample_return_cost` in `tests/probes.rs`): $36M in
  materials and labour, $31M of it the booster, for 20 or 100 kg. The
  lander bot's vehicle is $33M against a $100M floor. The floor here is
  $200M, about five and a half times cost: down from the $250M of Q6, but
  not to the lander's ratio, since getting there can take technology
  development out of the player's way.
- A sample can be flown if a saved mission closes with it on finished
  designs that are not retired. The contract is red without one, yellow
  until every unit is on the shelf, then white or green.
- The block bid now shows what one mission costs, for every program and
  not only samples, and warns when nothing can fly it.
- Rivals do not bid on samples, so the only price to beat is the
  customer's budget.
- Cargo no step delivers is pointed out in the Missions tab, the editor
  and the launch dialog, since such a mission can take no contract. It is
  a warning and not a fault: the cargo may be the player's own.
- The launch dialog starts each slot on the contract due soonest that the
  mission can fly, where it used to start empty (28.1).

**Step 5 (the planner goes)** done: both modals, their state and
`src/ui/planner.rs`. Decisions on the way:

- `[P]` on Launches opens the editor on a new mission with the ready
  rocket under the cursor and a 1,000 kg payload on it, in the steps. The
  cursor there does not run over spacecraft, so with no rocket under it
  the mission is empty; a role can still be started in space.
- **One rule for leaving, in every editor**: `[D]` saves, and `[Esc]`
  leaves without saving. The mission editor, which used to save on
  `[Esc]`, and the rocket designer ask first if something would be lost;
  a new engine or reactor is too little work to ask about.
- Panels whose changes are made as they are typed (power, landing, bid
  rules, a reactor in design, an engine from inside the rocket designer)
  have nothing to save, and `[Esc]` goes back.
- Leaving a rocket without saving also undoes edits made from inside it to
  engines already in design or revision. They used to stay.
- A new mission saved from Launches is shown on the Missions tab.

**Step 6 (filing)** done: this and 28 are in `docs/plans/`, and the
roadmap has cargo transfer and nonlinear staging as shipped, with
hand-over left for later.
