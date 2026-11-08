# 25_2 — EDL core

Sub-plan of `25_EDL.md`: the entry, descent and landing timeline, the
hardware that survives it, the physics that says whether a design can,
the campaigns that pay for it, and the bots that prove it stays
possible. Reuse is `25_3`. Decisions already taken in the top-level
plan: landers and capsules before reuse; heat shield, chutes and legs
are stage attributes (chutes bought like panels); same abstraction as
launch, no new test actions; no restarts, throttle floor per cycle; the
campaigns are Orbital Foundry, Asteroid Prospecting, Lunar Surface
Program and COTS downmass, with long lead times; DinoSoar stays
expendable; first splashdown ~60 %, first body landing ~35 %.

---

## 1. What the code gives us

- **A flight is legs.** `Flight.route: Vec<FlightLeg {from, to,
  delta_v_cost, burn_days, coast_days}>`; `tick_flight` counts a leg
  down, burns it (`burn_sequential`), and on the last leg returns
  `FlightEnd::Arrived`; `advance_flights` then rolls `PayloadDeploy`,
  opens the flight review on `events_reached`, and
  `resolve_arrived_flight` pays contracts whose destination this is,
  detaches spacecraft marked for it, and parks the vehicle if
  `persist`. A surface is just another node: today a flight to
  `lunar_surface` burns the edge's delta-v and arrives.
- **Flaws come from pools by words.** `generate_single_flaw` draws a
  consequence, an exposure and then a pool entry whose `requires`
  features the design has; the entry's words carry its phase. So EDL
  flaws exist the moment there are entries requiring EDL features and
  designs that have them, with no change to generation; a design with
  no EDL features draws none. The count is the design's effective
  complexity, so EDL hardware must *add* complexity or it would dilute
  ascent flaws instead of adding its own.
- **Events roll flaws.** `roll_event_flaws(rng, design, event, engines,
  rockets, on_pad)` rolls every flaw in the event's phase on the
  event's group; `FlightEvent::group(design)` says which. New events
  with new phases plug in the same way; the flight review covers
  `(phase, group)` pairs reached, so a launch never covers EDL.
- **Surfaces know themselves.** `SurfaceProperties {gravity, radius,
  has_atmosphere, atmosphere_density, ambient_pressure, scale_height}`
  per surface node — enough for entry speed, terminal velocity and a
  landing burn's gravity loss.
- **Campaigns** (`CampaignSpec`, `spawn_campaign`) announce a block, take
  one bid, then issue missions on an interval; each mission is a
  contract with one destination.
- **Stages carry items** (`power_sources`) edited in a sub-mode of the
  designer; `Stage` just grew `material` and a derived diameter.

---

## 2. Design

### 2.1 The EDL timeline

When a flight's last leg ends on a surface node, before `PayloadDeploy`:

```
Entry    — only if the body has an atmosphere
Descent  — chutes (atmosphere) or the braking burn (airless)
Landing  — touchdown: legs / splashdown / the final burn
```

Three `FlightEvent`s and three `FlawPhase`s, rolled on the group that
lands (the top group, as `PayloadDeploy` is) with the same
`roll_event_flaws`. Consequences keep their meaning: `StageLoss` or a
last-engine `EngineLoss` during the landing burn is a crash (vehicle
and payload lost, `FlightEnd::Lost`), `PerformanceDegradation` is a
hard or off-target landing (the contract pays the partial fraction,
the vehicle is damaged — not reusable, 25_3), `PayloadLoss` is the
cargo wrecked on touchdown. A `LandingRecord` beside the launch record,
the popup and the history list, and the flight review covers the
three phases.

Physics failures are rolled the same way as overexpansion is today:
a deterministic *risk* from the design's shortfall (shield under
rating, touchdown over the legs' limit, no hover authority), applied
at the event as a destruction probability, zero when the design is
right. So a correct design dies only to flaws, and a wrong one dies
to physics whether or not it has flaws — the designer shows the
physics verdict up front, as it shows "cannot reach" today.

### 2.2 Hardware on the stage

All three are stage attributes with mass and cost; none is a project.

- **Heat shield** — `Stage.heat_shield: Option<EntryRating>`: the
  player picks what the stage is rated to enter from (cycled in the
  designer: Mars orbit 4 000 m/s, Mars direct 6 000, LEO 8 000, lunar
  return 11 500, asteroid return 12 500) and the shield's areal density
  is *solved* from the heat, the stage's density and the structure
  behind it, over the base area from the derived diameter:
  - entry heat per m² of face: `Q = f_ref · (v / v_ref) · ½ β v²`, with
    `β = m / (C_d · π d² / 4)` the ballistic coefficient and `f_ref`
    0.01 at `v_ref` 7 800 m/s the fraction of the shed kinetic energy
    that reaches the vehicle (so Q ∝ β v³; LEO return at β 300 is
    ~90 MJ/m², lunar ~260, asteroid ~380, a broad Mars lander ~20);
  - a shield of areal density σ ablates `σ · A_abl` of it (`A_abl`
    2.5 MJ/kg effective) and passes `exp(−σ / σ_ins)` of the rest to
    the wall (`σ_ins` 15 kg/m²: each 15 kg/m² of insulation cuts the
    soak by e);
  - the structure takes `H = skin_kg_per_m² · c_p · (T_limit − 20 °C)`
    before it fails: the material's temperature limit and specific
    heat (Al 900, steel 500, composite 1 000 J/kg·K) over the skin's
    areal mass from the tank geometry, so a steel capsule takes about
    three times the soak an aluminium one does;
  - σ is the smallest with `(Q − σ A_abl)⁺ · exp(−σ / σ_ins) ≤ H`
    (bisection, like the bell fit). At LEO, β 300, a 20 kg/m² wall:
    steel ~27 kg/m², aluminium ~32; lunar return ~52 / ~61; Mars
    direct, β 150: ~6 / ~8. Lighter shield on a tougher structure,
    which is the point of steel here; the saving grows a little with
    speed, since the insulation the wall needs is what the extra
    density buys (Apollo-like ~70 kg/m² with its structure). The shield
    is fitted at the stage's wet mass plus the designer's payload: a
    stage enters as dense as its landing propellant makes it.
  Bill of materials: composites. An entry hotter than the rating
  (faster, or denser than designed) carries a burn-through risk
  ramping with the overshoot `Q_actual / Q_rated − 1` (the
  overexpansion rule's shape; a design error, not a flaw); a stage with
  *no* shield does not survive any entry through air. β also drives the
  descent: terminal velocity, and on Mars whether a chute can open at
  all (`max_chute_beta` ~200 kg/m² per body).
- **Legs** — `Stage.legs: bool`: a mass fraction of the stage's dry
  mass (`legs_mass_fraction`, ~4 %), a touchdown-speed limit (~3 m/s),
  `Feature::Legs`. A propulsive landing without legs is a crash on
  land and fine on water.
- **Parachutes** — `Stage.recovery: Option<Recovery>` from a
  two-item catalogue, picked in a `[R] Recovery` sub-mode like the
  power editor and sized at fit time to the stage's touchdown mass
  class: `Parachutes` (the drogue + main package, subsonic deploy, so
  thick air only: Earth, Venus, Titan; ~3 % of rated mass) and
  `Supersonic Chute` (one disk-gap-band canopy, opens at Mach 2 in
  thin air; ~2 % of rated mass; on Earth it acts as a drogue alone).
  Each has a drag area and a cost; `Feature::Parachute`. Terminal
  velocity under the fitted chute on the body's air sets the touchdown
  speed: `v = √(2 m g / (ρ C_d A))`.
- **Landing engines** — `Stage.landing_engines: u8`, how many of the
  group's engines light for the landing burn (default 1), set in the
  designer; what the hover and hoverslam gates read.
- **EDL complexity** — a design's EDL items (a landing burn, a
  shield, a canopy, legs) are a second flaw complexity
  (`EdlConfig::edl_complexity`, a worth per item kind: the landing
  burn 3, legs, shield and canopy 1 each), drawn as a
  second count of flaws worded from the way down only
  (`flaw::Words::Edl`: Entry / Descent / Landing entries, always per
  flight), on top of the ascent's count, which is what it always was.
  Step 7 found the first form of this — the items raising the one
  complexity — added mostly ascent flaws, since EDL entries are a small
  part of the pool, and moved the landing curve not at all. A
  modification that changes the way down rolls its flaw from the way
  down too. This is the knob the landing curves are tuned with, with
  the exposure mix (EDL entries lean `Integrated` / `Analysis`, which
  the stand finds slowly) and `FlawsConfig::edl_discovery_penalty`,
  added to the ground exponent of an EDL flaw (0 to start: the sweep
  at step 7 showed it moves little while the items draw few flaws).

### 2.3 Physics gates

- **Entry speed** per body: from its own orbit (LEO → Earth 7 800 m/s,
  Mars orbit → Mars 3 600, lunar orbit → Moon n/a), or faster when the
  flight arrives from outside (Earth from the Moon or an asteroid
  ~11 200–11 800, Mars from transfer 5 500–7 000). The route knows where the vehicle came
  from; no new edges. A shield lets the stage *aerobrake a chain*: the
  consecutive inbound edges that end at the surface — the heliocentric
  arrival burn into the body's boundary node (`bennu_transfer →
  earth_escape`, `mars_transfer → mars_capture`) and every bound edge
  after it (`earth_escape → lunar_orbit → leo → earth_surface`) — each
  charged `aerobrake_delta_v_m_s` (150, targeting and deorbit) instead
  of its delta-v, flown by the shielded stage alone. The entry speed is
  the energy the chain starts with: `Location.entry_speed_m_s` on the
  bound nodes of bodies with air (LEO/SSO 7 800, GTO 10 300, MEO/GEO,
  lunar orbit, L1/L2, Earth escape 11 200; Mars orbit 3 600, Mars
  capture 4 900), or, when the chain starts with a skipped heliocentric
  arrival burn, the body's escape speed `√(2 g R)` from
  `SurfaceProperties` plus that edge's delta-v — the Oberth identity
  for a periapsis burn (Earth from Mars 11 570, from Bennu 11 580, from
  Eros 11 780; Mars from transfer 5 015 + its capture delta-v). No
  shield: every edge propulsive as today, which is "you cannot land
  this through air". All speeds in m/s, heat in J/m², density kg/m².
  USER:  These are all going to be the existing delta-v edges, right?
  CLAUDE: Mostly, with one correction to how they are charged and a few
  new edges. Today every `orbit → surface` edge carries the *ascent*
  delta-v (LEO → Earth surface is 7 800 m/s, Mars orbit → Mars 4 100)
  with `can_aerobrake` set and ignored; nothing has landed on an
  atmosphere body yet so it never mattered. For EDL the aerobrake
  edges get two fields: `deorbit_delta_v` (what a shielded stage pays
  propulsively: ~150 m/s from LEO, ~100 from Mars orbit, 0 on a direct
  entry) and `entry_speed_km_s`. The planner charges the full
  propulsive value only when the stage has no shield, which is the
  "you cannot land this through air" case anyway. Then the new edges:
  direct entries that skip the parking orbit, which is how a lunar or
  asteroid return actually comes home — `lunar_orbit → earth_surface`
  (TEI ~900 m/s, entry 11.0), `earth_escape → earth_surface` (0 m/s,
  entry 11.2; an asteroid return would arrive this way, Bennu/Eros
  12.0–12.5 carried on their own transfer → surface edges), and
  `mars_transfer → mars_surface` (0 m/s, entry 6.0; today's route
  would make you capture first). Airless edges are unchanged apart
  from the landing charge in §2.3. The `only_surface_ascents_are_
  atmospheric` test keeps holding: descents are still never charged
  drag.
  USER:  Rather than adding a large number of edges is there some way we could
  work with our existing abstraction of the solar system to reduce the number of
  edges to somethign close to our current number?  Possibly with some
  re-arranging or addition to our current nodes, and/or breaking delta-v into
  both Holman tranfer burns?  The entry speed of a fast Mars return isn't that
  much more than the return from GTO but since peak heating is something like
  v^3 I guess it matters.
  Also, keep all our units in mks.
  CLAUDE: Done, rewritten above: no new edges, no new edge fields.
  The graph already separates the two Hohmann burns (`earth_escape →
  mars_transfer` is the departure, `mars_transfer → mars_capture` the
  arrival), so aerobraking is "skip the arrival burn and the bound
  edges after it", and the entry speed falls out of what was skipped:
  a node's own entry speed when the chain starts bound, or escape
  speed + the skipped arrival delta-v (periapsis-burn identity) when
  it starts from a transfer. That makes the ladder's small numbers
  honest: Mars return 11 570 m/s against lunar 11 200 is 11 % more heat,
  which is what the v³ model is for. Data added: one optional m/s
  field on ~12 bound nodes and the escape speed derived from the
  gravity and radius the bodies already carry. Units mks throughout;
  the earlier km/s in this file are gone.
- **Descent on an airless body** is the landing burn. The surface edge
  gets a landing charge the way the ascent gets `ascent_gravity_cost`:
  `landing_loss_fraction` (~15 %) of the edge's delta-v for gravity
  loss and hover margin. Throttle: each cycle has a floor
  (`EngineCycle::throttle_floor`: pressure-fed 10 %, expander 20 %,
  staged combustion 40 %, gas generator 60 %, solid 100 %); the
  minimum thrust is `T_min = landing_engines × thrust × floor`, and
  the excess acceleration at touchdown `a_x = T_min / m − g`, in
  m/s² whatever the body. `a_x ≤ 0` hovers: the engines can throttle
  down to the stage's weight. Above that the landing is a hoverslam,
  which cashes out as flaws, not a fixed risk, and gets harder for
  every m/s² of excess whatever the local gravity: the design gets
  `Feature::Hoverslam` and draws extra flaws from the pool entries
  that require it — `hoverslam_complexity_max` (3) × `a_x /
  landing_max_excess_m_s2` of them, all `Analysis` exposure (a stand
  cannot exercise a landing burn; flight review finds them) — and
  every Landing-phase flaw on the stage activates `1 + a_x / a_max`
  times harder. Above `landing_max_excess_m_s2` (20 m/s², absolute,
  config) the burn cannot be timed at all: the designer says "cannot
  land: too much thrust" and a flight that tries is lost at `Landing`.
  The designer verdict reads "hover" or "hoverslam (+2 flaws, ×1.6)".
  USER: To do a good hover the rocket should be able to accelerate
  down to only 100 % of local gravity, but the hoverslam gets more
  difficult for every 1 m/s² above that whatever local gravity is.
  CLAUDE: Fixed above: hover is `a_x ≤ 0`, no ratio margin, and the
  difficulty scale is absolute.
  `Landing`-phase *engine* flaws (deep-throttle instability,
  landing-burn timing) exist only for engines on a stage with
  `Feature::LandingBurn`.
  USER:  The Falcon 9 can do a hoverslam where it isn't actually able to hover.
  We should allow that but make it much more dangerous.
  CLAUDE: Agreed, and that also needs the other half of what Falcon 9
  does: it lands on one engine of nine. So `Stage.landing_engines:
  u8` (how many of the group's engines light for the landing burn,
  default 1, set in the designer) and the gate uses `lit × thrust ×
  floor` against `m g`. Define the touchdown ratio
  `r = T_min / (m g)`: `r ≤ 1.2` is a hover and the Landing event rolls
  only its flaws; above that it is a hoverslam with a physics risk that
  rises with `r` — `hoverslam_risk = max_risk × (r − 1.2) / (r_max −
  1.2)` with `r_max` 3.0 and `max_risk` 0.35 to start (config, tuned
  against the lander bot) — and above `r_max` the burn cannot be timed
  at all, risk 1. The designer verdict reads "hover", "hoverslam
  (risk 18 %)" or "cannot land: too much thrust", and Landing-phase
  engine flaws activate harder under a hoverslam (activation × 2),
  since timing margin is what they eat. A Merlin-class GG engine at
  the 60 % floor on a 25 t stage is r ≈ 2.0, risk ~16 %: dangerous,
  not forbidden, which is where the real one started.
  USER:  We want this to cash out as flaws rather than an irreducable risk.  We
  can have a maximum viable acceleration over local gravity (it should probably
  be in absolute terms) but between that and hoving increase the number and
  difficulty of landing flaws to represent the difficulty.
  CLAUDE: Rewritten above. The ceiling is absolute,
  `landing_max_excess_m_s2` 20 m/s² (one Merlin-class engine at the
  60 % floor on a 25 t stage is ~12 m/s² excess on Earth; the same
  stage on the Moon ~18); between hovering and the ceiling the design
  draws up to three extra Landing flaws, analysis-exposure so only
  flight finds them, and all its Landing flaws activate harder in
  proportion. That is reducible the way launch is: fly it, find them,
  fix them. The only irreducible outcome left is the ceiling itself.
- **Descent with an atmosphere**: chutes bring the stage to its
  terminal velocity; Earth's air brings a sensibly chuted capsule to
  ~7 m/s (splashdown fine), Mars's thin air leaves even a clustered
  stage at 60 m/s above ~1 t, so Mars needs a landing burn after the
  chutes, and a stage denser than the body's `max_chute_beta` gets no
  chute at all and must burn from supersonic — the designer computes
  touchdown speed from the fitted chute and says whether legs, water
  or a burn is needed.
- **Touchdown**: speed against the limit — legs 3 m/s, splashdown
  10 m/s, a bare stage 0 (nothing to land on) — with a risk ramp above
  it, the overexpansion rule's shape.
- **Mass**: shield, legs, chutes and landing propellant come out of
  payload through the planner as today; nothing is hand-set.
- **Designer**: the feasibility table gains an EDL column per surface
  destination — "lands", "splashes down", "burn-through at 11 200 m/s",
  "cannot hover", "no legs" — computed from the design and the body.

### 2.4 Return missions

A mission that comes back: `Contract.itinerary: Option<Itinerary {
via: LocationId, dwell_days: u32 }>` beside `destination` (which is
then `earth_surface`). The route is launch → `via`, a hold leg of
`dwell_days` (zero delta-v, the endurance flaws and the power budget
keep ticking), → `earth_surface`; `launch_rocket` builds it when the
manifest carries such a contract, and the Launches tab shows
"returning". The contract pays on landing; a loss at any point fails
it with the customer's cargo aboard (sample return: irreplaceable,
severity high). `Payload::ContractDelivery` needs nothing new; the
flight does. A landed vehicle on another body persists as a spacecraft
there if `persist`.

### 2.5 Campaigns with lead time

`CampaignSpec` gains `lead_days_range`: the first mission is issued
that long after the announcement, so a program announced in 2004 for
2006 is the player's two years to design, build and test. The bid
window is months. Four archetypes, each a market whose steady volume
is zero (campaign-only), with the destinations and prices below;
every mission pays on landing.

| archetype | from | destination | payload | per mission | missions | lead | notes |
|---|---|---|---|---|---|---|---|
| Orbital Foundry | 2010 | LEO, dwell 30–60 d, return to Earth | 200–600 kg | ~$12–25M | 3–6 every 90–180 d | 1–2 yr | Varda; steady from then on |
| Asteroid Prospecting | 2012 | an asteroid surface (Bennu, Eros) | 300–800 kg | ~$100–120M | 1–2 | 2–3 yr | a mining company; a landing only — the sample return waits on cargo transfer between spacecraft (see the note after step 6) |
| Lunar Surface Program | start | lunar surface | 500–2 000 kg | ~$120–200M | 3–5 every 180–360 d | 2–3 yr | government; failures draw hearings |
| COTS downmass | with COTS | ISS (LEO), dwell, return | 500–1 500 kg | the COTS rate + a return premium | a share of resupply missions | as COTS | reliable once COTS is present |

(Prices are the game's scale, two to three times real, like everything
else; the pot is sized so a lander program is a year's income for the
medium bot, not a side line.) The Programs modal shows what the block
needs: payload, destination, return or not, the entry speed the
vehicle will see.

### 2.6 Bots and bands

- `capsule`: the medium bot's vehicle with a third, capsule stage
  (steel skin, LEO-rated shield, Parachutes, no legs, the upper
  family's bell for the deorbit burn, 300 kg of propellant) that bids
  Orbital Foundry and NASA Cargo Return; its first-splashdown rate is
  the band (~60 % was the guess).
- `lander`: the medium bot's engine families on a heavier stack —
  three boosters under 140 t, one upper bell under 25 t — under a
  pressure-fed hypergolic lander stage (2.5 t, a 0.7-scale engine, a
  hoverslam 1 m/s² over hover) with legs that bids the Lunar Surface
  Program; ~590 kg to the lunar surface, so the 500 kg blocks. The
  medium vehicle itself lands nothing: its upper stage is spent
  reaching orbit and a 3 t hypergolic stage cannot do 6 km/s from
  there alone. Four engineering teams (one per project: with three,
  the family left idle never gets its flaw revised and the readiness
  gate never opens) and one vehicle on the shelf (`stock_target`,
  2 for the rest), which took bankruptcies from 3/20 to 2/20. First
  landing ~35 % was the guess.
- The bot template takes `engines: &[BotEngine]` and `stages:
  &[BotStage]`, a stage naming its family by index and carrying its
  EDL kit (`BotEdl`), fitted by `fit_edl` for `edl_payload_kg`; the
  two-stage templates behave as before (oracle). The sweep syntax
  takes one tank per stage.
- Both curves measured at 200 seeds × 12 years (the programs they
  land for emerge from 2006 on; 8 years sees almost none) and banded
  under the measurement, with a ceiling on the intact rate so a
  landing stays a risk; the launch bands stay as they are.

---

## 3. Steps (one commit each)

1. **Timeline.** `FlawPhase::{Entry, Descent, Landing}`,
   `FlightEvent::{Entry, Descent, Landing}`, `Feature::{HeatShield,
   Parachute, Legs, LandingBurn}`, pool entries requiring them (a
   dozen per phase per domain, exposure leaning integrated/analysis),
   the arrival timeline in `advance_flights` on surface nodes,
   `LandingRecord`, popup, history, review coverage. No design has the
   features and no bot lands: oracle byte-identical, saves unchanged
   (new phases are new enum variants; old flaws keep theirs).
2. **Landing burn and hover.** `EngineCycle::throttle_floor`, the
   surface edge's landing charge in the planner and the route,
   `landing_engines`, the hover test (`a_x ≤ 0`), `Feature::Hoverslam` with its
   targeted extra draws and activation scaling, the absolute ceiling,
   `Feature::LandingBurn` on a design whose top stage is
   asked to land propulsively, `Landing`-phase engine pool; the
   designer's EDL verdict column (airless bodies). Capability probe
   records lunar-surface payloads before and after; bots unaffected.
3. **Heat shield and legs** on stages: `EntryRating`, the heat model
   and the solved areal density over the derived diameter and β,
   legs' mass and limit, `Location.entry_speed_m_s`, the planner's
   aerobraked chain (`aerobrake_delta_v_m_s`, shielded stage alone,
   entry speed from the chain start or the Oberth identity), the entry
   check (rating; no shield never lands through air), the EDL complexity
   bonus, designer rows, costs; the bills of materials; save defaults
   `None` / `false`.
4. **Parachutes**: the two-item catalogue, the `[R] Recovery` editor,
   terminal velocity per body, `max_chute_beta`, touchdown speed
   against legs / water, the
   `Descent` rolls; Mars's "chutes are not enough" shown.
5. **Return itineraries**: `Itinerary` on contracts, the hold leg, the
   route builder, pay-on-landing, the Launches tab's "returning".
6. **Campaigns with lead time**: `lead_days_range`, the four
   archetypes as campaign-only markets, requirements in the Programs
   modal, reputation severities. Supply probe prints a few worlds'
   programs.
7. **Bots and bands**: the three-stage template, `capsule` and `lander`,
   200-seed measurement, thresholds proposed, `[fleet …]` lines.
8. **Record, file**; the dry-mass TODO line goes.

---

## 4. Questions

1. **Shield tiers** (Light / Medium / Heavy by entry speed) rather than
   a continuous rating — agree? And bare steel surviving a Mars entry
   is the one place a shield-less stage lands through air; everything
   else needs a tier.
   USER:  As I understand it only a spacecraft with a very low ballistic
   coefficient can survive reentry without a heat shield on Mars.
   CLAUDE: You are right; the bare-steel exception goes. Every entry
   through air needs a shield, and the tiers stay the heating gate by
   speed. What steel then buys is the ballistic coefficient, which the
   plan uses anyway: `β = m / (C_d · π d² / 4)` from the derived
   diameter. β sets the terminal velocity on the body's air and, on
   Mars, whether the chute can open at all: the atmosphere runs out
   before a dense vehicle slows to chute speed, so Mars has a
   `max_chute_beta` (~200 kg/m², MSL was ~140) above which the
   Descent verdict is "too dense for Mars's air: no chute deploy", and
   the only way down is a landing burn from supersonic, which is
   allowed and charged (the hoverslam rules apply). Shield areal
   densities also scale a little with β (a dense body heats longer),
   `shield_beta_reference` 300 kg/m² with a √ term, so a fat light
   capsule gets a cheaper shield than a slim dense one.
   USER:  We definety want something that results in a *lighter* shield with a
   sturcture behind it that can tolerate more heating.  What can we do to
   simulate this with spherical cow physics?  Maybe calculate the energy being
   shed and then apply a fraction (varying with heat shield) of that to the
   structure.  Minus some value for an ablatative heat shield.
   CLAUDE: That is now the model in §2.2: the shed kinetic energy per
   m² of face, a fraction of it (growing with speed, so Q ∝ β v³)
   reaching the vehicle, the shield ablating a fixed amount per kg and
   insulating the remainder exponentially, and the wall's own heat
   capacity from its skin mass, specific heat and temperature limit
   deciding how much soak it can take. The shield mass is solved from
   those, so the player picks a rating (the entry speed class) and a
   steel capsule gets a ~20 % lighter shield at LEO speeds, less at
   lunar speeds where ablation dominates. Tiers are gone in favour of
   ratings with derived mass; the five rating speeds are the
   discoverable part.

2. **Chute catalogue** of three (drogue, main, cluster) sized by the
   mass class, picked like panels — enough? A capsule would carry
   drogue + main.
   USER:  Would the parachute on a Mars lander be considered a drogue or a main?
   I think for a normal Earth reentry the drogue+main system should be
   considered a single item for simplicity?  But then what to call a Mars
   parachuet?
   CLAUDE: Two items, named by what they do rather than by canopy:
   `Parachutes` — the drogue + main package, one item, rated for a
   touchdown mass class (mass ~3 % of rated, deploys subsonic, so it
   needs thick air: Earth, Venus, Titan) — and `Supersonic Chute` — a
   single disk-gap-band canopy that opens at Mach 2 in thin air
   (Mars), ~2 % of rated mass, which on Mars brings β ≈ 100 to
   ~60 m/s, so a Mars lander is "supersonic chute + landing burn", and
   on Earth it behaves like a drogue alone (~40 m/s, not a landing).
   Each is sized at fit time to the stage's touchdown mass like a
   panel is to its power draw. A capsule carries `Parachutes`; a Mars
   lander carries `Supersonic Chute` and legs and burns. Clusters go
   away: the mass class covers them.
   USER:  Sounds good

3. **EDL complexity bonus** +2 on any design with EDL features as the
   starting knob for "as hard as launch", tuned with the exposure
   mix against the measured curves?
   USER:  Sounds like a good starting point.
   CLAUDE: Noted.

4. **Return itineraries** as a `via` + dwell on the contract, with the
   route built by `launch_rocket` — any other mission shapes you want
   now (two stops, a rendezvous)?
   USER:
   CLAUDE: No answer, so via + dwell only for this pass; a second stop
   or a rendezvous can be a `Vec` of legs later without changing the
   contract's shape (an `Itinerary` with one `via` is the one-element
   case).

5. **Campaign table** (§2.5): destinations, payloads, prices, lead
   times. Anything to move? Should Prospector target a named asteroid
   per campaign (Bennu, Eros, Ryugu-style) so the dwell and the return
   speed differ?
   USER:  Those all look good and the multi-target asteroid campaign would be
   great.
   CLAUDE: Prospector picks a target per campaign from the asteroids
   the graph has a surface for (Bennu, Eros; Vesta and Ceres later if
   we want a bigger payload tier), and the campaign's requirements line
   names it with its return entry speed, since that decides the shield
   rating; both fit under the asteroid-return rating.
   USER:  Lets avoid asteroids with significant gravity wells in the same
   mission, like Ceres.
   CLAUDE: Prospector targets Bennu or Eros only; Vesta and Ceres are
   a different mission class and stay out.
   USER (after testing step 6): a sample return is a booster, a tug
   hauling a lander, the lander down and back to the tug, the tug home
   — or one craft on ion engines out and a hypergolic thruster down.
   Missions satisfied by a combination of spacecraft, and nonlinear
   staging, are pinned in ROADMAP.md; for now the prospector is a
   landing only.

6. **Lander bot** needs a three-stage template; worth doing in this
   sub-plan, or measure the lunar program with the capsule bot's
   machinery and a probe, and build the lander bot with 25_3's work
   on templates?
   USER:  I think we want the lander bot as part of this step to do it right.
   CLAUDE: Agreed; step 7 takes `stages: Vec<BotStage>` with an engine
   per stage (the two-stage templates are unchanged in behaviour, the
   oracle checks that) and builds `lander` on it.

7. **Mars**: physics in (entry speeds, thin-air descent) but no market
   yet — right for this pass?
   USER:  Right.
   CLAUDE: Noted.

---

## 5. Adjustments after testing (steps 5a, 5b)

Playtesting steps 1–5 turned up two things to change before the
campaigns: how hoverslam flaws come about, and how a stage's landing
hardware is edited.

### 5.1 Hover and hoverslam flaws (step 5a)

Today a landing-burn design draws hoverslam flaws only if, at design
completion, its burn reads as a hoverslam on the body it was designed
for, at its empty mass; the count is `hoverslam_complexity_max ×
excess / ceiling` on top of the normal draw; and at the Landing event
*every* landing flaw activates `1 + excess / ceiling` times harder. So
the designer's "+2 flaws" is a prediction about a draw that happens
once, and a lander that only hoverslams on a heavier body than it was
designed for carries no hoverslam words at all.

Proposed instead:

- **Every landing-burn design draws both kinds.** `Feature::Hoverslam`
  goes; hoverslam entries require `LandingBurn` alone, so a lander's
  draw has hover words ("landing leg damper bottoms out") and hoverslam
  words ("landing burn timed off a stale altitude") mixed by the
  pool, as a launcher's draw mixes ignition and separation words. The
  targeted extra draw (`flaw_targeted`, `hoverslam_complexity_max`)
  goes with it.
- **Room for them.** The plan's `edl_complexity_bonus` (§2.2, never
  built) comes in: a design with a landing burn, a shield, legs or a
  canopy draws from a complexity raised by `edl_complexity_bonus` (+2),
  so the EDL words add to the ascent's rather than dilute it. Config
  under `EdlConfig`.
- **Armed by the landing actually flown.** A pool entry carries an
  arming condition, `FlawEntry.arms: Arms { Always, HoverslamOver
  { excess_m_s2 } }`, stored on the flaw (`Flaw.arms`, serde default
  `Always`). At the Descent/Landing events the roll gets the landing's
  excess (`touchdown_excess_m_s2` on the mass that comes down, the
  figure the verdict already computes): a `HoverslamOver { t }` flaw
  rolls only when the excess is over `t` — a hover never rolls one —
  and when it rolls, its activation is scaled by `1 + (excess − t) /
  (ceiling − t)`, so the same flaw bites harder the further past its
  threshold the burn is. `Always` flaws (the hover words) roll at their
  own chance, unscaled. The six hoverslam entries get thresholds: the
  timing ones arm at 0 (any hoverslam), the flip and the slow-start
  ones at 5 and 10 m/s² — a gentle hoverslam does not meet them.
- **What the designer says.** The verdict reads "hover" or "hoverslam,
  7 m/s² over: arms flaws up to 7" — a statement about the burn, not
  a flaw count — and the project's flaw list shows "arms over 5 m/s²"
  on a hoverslam flaw.
- **Reviews and stands.** A hoverslam flaw's exposure stays Analysis;
  the flight review covers it when the Landing phase was reached,
  whether or not it armed (the review is about the phase flown).

Questions:

1. Thresholds as per-entry pool data (0 / 5 / 10 m/s² to start) — fine,
   or would you rather a single config threshold for all hoverslam
   words?
   USER:  Those sounds good.
   CLAUDE: Per-entry data it is: 0 / 5 / 10 m/s² on the six hoverslam
   entries, in the pool beside their words.

2. The hover words roll unscaled under a hoverslam, only the armed
   hoverslam words scale — right? (Today everything at Landing scales.)
   USER:  Yes
   CLAUDE: Noted.

3. `edl_complexity_bonus` +2 for any EDL hardware, or per item (+1 burn,
   +1 shield, +1 canopy, legs 0)?
   USER:  Just give each its own opportunity to have flaws.
   CLAUDE: Per item then: `EdlConfig::edl_complexity_per_item` (1) for
   each of landing burn, heat shield, canopy and legs the design
   carries, added to the complexity the flaw count is drawn from.

### 5.2 The landing editor (step 5b)

`[T]`, `[G]`, `[H]`, `[K]`, `[R]` on the main designer are five keys
for one subject, with their results read off the EDL line and the
feasibility rows. Replace them with one sub-mode, like the power
editor: `[E] EDL` opens an editor for the selected stage with one row
per feature —

```
 Material        aluminium      (steel, composite)        structure 1 240 kg
 Heat shield     LEO return     8 000 m/s, 27 kg/m²       210 kg
 Canopy          parachutes     410 m² for 2 100 kg        63 kg
 Landing burn    1 engine       hover on Lunar Surface      —
 Legs            fitted                                     45 kg
 ─────────────────────────────────────────────────────────────
 On Lunar Surface: hover · entry n/a
 On Earth Surface: splashdown at 6 m/s · entry ok (82 % of rating)
```

`↑ ↓` pick the row, `← →` / `Enter` cycle it (legs toggle), `Esc`
back; every change refits (`refresh_derived`) and the footer re-reads
the verdicts for the mission destination and, when different, for
Earth. The main designer's EDL line stays as the summary; the five
keys and their help entries go. The `[T]` material key moves in here
too, as you asked.

Questions:

4. `[E]` for the key and "EDL" for the name, or "Landing"? The power
   editor is `[W] Power`; this would read `[E] EDL` beside it.
   USER:  "Landing" is probably more recognizable to more people.
   CLAUDE: `[E] Landing` then — `E` because `L` is the launch site
   and `N` reads as nothing; the label is what people see.

5. The footer verdicts: the mission destination plus Earth always, or
   every surface the active markets serve (what the feasibility table
   lists)?
   USER:  Add "Earth Surface" if there's some sort of reentry equipment and add
   the hover if there's a destionation.  If there are landing legs but no
   destination that needs them add a prompt to add a destination that lets the
   user select from only surfaces.
   CLAUDE: The footer shows Earth Surface when the stage carries a
   shield or a canopy, and the mission destination's verdict when
   that is a surface. With a landing burn or legs and no surface
   destination it reads "set a landing site — [M]", and `[M]` inside
   the editor opens the destination picker filtered to surfaces.

Steps: **5a** the flaw arming (data, roll, designer wording, record);
**5b** the editor (sub-mode, draw, keys, smoke, record). Each its own
commit; 5a is gated on the oracle (no bot lands) and 5b on the render
smoke.

---

## 6. Record

**Step 1 — timeline.** `FlawPhase::{Entry, Descent, Landing}` and
`FlightEvent::{Entry, Descent, Landing}` (top group, like payload
deploy; `landing_events(atmosphere)` gives Entry only through air);
`Feature::{HeatShield, Parachute, Legs, LandingBurn}` with 23 rocket
pool entries requiring them, Integrated/Analysis exposure (engine
Landing-phase words wait for step 2, where an engine learns it lands).
`advance_flights` walks the landing events on a surface arrival before
`PayloadDeploy`: a stage loss, or the last engine lost on an airless
body, is a crash (`LandingFailed`, Critical, no launch record, the
contract's cargo lost, reputation as a launch failure); a degradation
is a hard landing that pays the partial fraction; a `PayloadLoss` at
touchdown wrecks the cargo. `LandingRecord`/`LandingOutcome` in
`Company.landing_history`, a Landing Result popup the day it happens
(pauses the clock), a Landing History section on the Launches tab once
there is one, `landings:` in the report, the sim tally counts a crash
as a vehicle lost. The flight review covers the phases reached. No
design has the features and nothing crashes: 100 seeds byte-identical.

**Step 2 — landing burn and hover.** `EngineCycle::throttle_floor`
(pressure-fed 0.10, expander 0.20, staged/full-flow 0.40, gas
generator 0.60, nuclear 0.50; solids 1 via
`EngineDesign::min_thrust_fraction`). `Stage.landing: Option<LandingBurn
{ engines, on }>` — how many engines light to land and the body the
burn is designed for, set with `[G]` in the designer (cycles none, 1,
…, all), re-aimed at the mission destination whenever that is an
airless surface; the stage line shows "⤓1". The body is on the stage
because flaws are drawn once, at design completion, and the hover
question needs a gravity. `edl.rs`: `touchdown_excess_m_s2 = lit ×
thrust × floor / m − g`; `LandingVerdict::{NoBurn, Hover (≤ 0),
Hoverslam, TooMuchThrust}` under `EdlConfig { landing_max_excess_m_s2:
20, hoverslam_complexity_max: 3 }`; the hoverslam's extra flaws and
activation scale (1 + excess / max) are linear in the excess. The
landing charge is physics rather than a knob, like the ascent's gravity
loss: `landing_gravity_loss = g · (Δv / a_braking) · 0.25` on airless
surface edges, charged by the planner (`GroupPerformance::accel_m_s2`
of the group that starts the edge) and the route builder alike —
Apollo's module pays ~230 m/s on 1 700. `Feature::{LandingBurn,
Hoverslam}` from the design; a hoverslam design draws
`extra_flaws` targeted `Landing` flaws on top of its count
(`generate_flaws_targeted`, `Design::flaw_targeted`; the plain draw is
unchanged) from six new hoverslam entries; the flight scales every
Descent/Landing activation by the verdict at the mass that actually
comes down (`roll_event_flaws_scaled`), and `NoBurn` / `TooMuchThrust`
is a crash at the descent before any flaw rolls. `project_can_serve`
refuses an airless-surface delivery the stage cannot set down, and the
feasibility table's rows read "hover", "hoverslam (+1 flaws, ×1.2)",
"▲ no landing burn — [G]" or "▲ cannot land: too much thrust (…)".
Not done: engine-domain Landing words (an engine project does not know
it lands; the rocket pool carries them), the Launch Manifest's red for
a landing the stage cannot make (it reads capability only). Checks:
the 5 kN pressure-fed test lander hovers where any gas generator on the
same stage cannot both brake and hover — which is what landers are
pressure-fed for; 100 seeds byte-identical; the capability probe's
lunar-surface column (added) is 0 for every template before and after,
so the charge waits for the lander bot to be measured.

**Step 3 — heat shield, legs and the aerobrake chain.**
`Stage.heat_shield: Option<HeatShield { rating: EntryRating, areal_density_kg_m2,
mass_kg, rated_heat_j_m2 }>` and `Stage.legs: Option<Legs { mass_kg }>`,
both solved by `Stage::fit_edl(payload, &EdlConfig, &BodiesConfig)`
whenever the designer refreshes (after the structure), and counted in
`dry_mass_kg`. `[H]` cycles the rating (none, Mars orbit 4 000, Mars
direct 6 000, LEO 8 000, lunar 11 500, asteroid 12 500 m/s, none), `[K]`
toggles legs; the stage line reads "hs8 legs". A shielded stage is a
blunt body: `Stage::body_diameter_m` sizes it on tanks plus dry kit at
`BodiesConfig::bulk_density_kg_m3` (300) and `capsule_fineness` (1),
and that face carries the shield (a 1.5 t steel stage with 300 kg of
propellant comes out ~2 m across). The model in `edl.rs`:
`ballistic_coefficient`, `entry_heat_j_m2` (`EdlConfig::heat_fraction_ref`
0.01 at 7 800 m/s, so Q ∝ β v³), `wall_heat_capacity_j_m2` (the structure
spread over the body's skin, times `StructuralMaterial::specific_heat_j_per_kg_k`
900/500/1 000 and the temperature limit), `heat_through_shield_j_m2`
(`ablation_j_per_kg` 2.5 MJ, `insulation_kg_m2` 15), the bisection
`shield_areal_density_kg_m2`, and `burn_through_risk` ramping to 1 at
`burn_through_overshoot` 0.5 over the rated heat. Costs: `heat_shield_bom`
(composites) and `legs_bom` priced as fitted through `edl_hardware_cost`
in the stage order and the estimate. The graph: `Location.aero_body` and
`entry_speed_m_s` from `graph_data::ENTRY_SPEEDS` (21 nodes of Earth,
Mars and Venus; the surface is 0), `SurfaceProperties::escape_speed_m_s`,
and `DeltaVMap::aerobrake_entry_speed(from, to)`: inward between two
nodes of the same body at the origin's speed, or from outside the well
at escape speed plus the arrival burn skipped (Earth from Mars 11 570,
from Bennu 11 580; Mars direct ~5 900). `edl::aerobrake_leg` lets the
shielded top group alone fly such an edge for `AEROBRAKE_DELTA_V_M_S`
(150, a constant like the landing path factor), in the planner and the
route builder; `FlightLeg.aerobraked` / `entry_speed_m_s` and
`route_entry_speed` read the descent's speed off the first leg of the
trailing aerobraked run. The flight judges the shield at `Entry` on
the mass that comes down (`entry_verdict`): no shield, or a roll under
the burn-through risk, is a crash before any flaw; a landing burn
without legs is `LandingVerdict::NoLegs`, a crash, on any surface; and
through air a landing burn is judged like an airless one (chutes are
step 4's other way down). `PayloadReach.entry` and the feasibility rows
read "▲ no heat shield — [H]" or "▲ burn-through risk 100% at 11 000
m/s"; `project_can_serve` refuses both. Not done: aerocapture passes
that end in orbit roll no `Entry` (only a surface arrival does), and
the A* heuristic still counts the undiscounted edges, so a shielded
route may be a little longer than optimal. Checks: a capsule parked in
LEO with an LEO-rated shield, a pressure-fed landing burn and legs
lands for a 150 m/s descent; bare, it needs 20 t of propellant to reach
an entry it does not survive; rated for Mars orbit it burns through at
7 800 m/s; the 100-seed oracle and the capability probe are unchanged
(no template has a shield or lands). Found on the way: a launch whose
flaws degrade it past what the planner can route gets a flight with no
legs, which "arrives" the same day where it stands — Earth's surface —
and is paid the partial fraction; step 3 first read that as an entry
without a shield. The landing now needs a flown leg, which keeps the
old behaviour, but the empty-route arrival itself looks like a bug to
decide on (TODO).

**Step 4 — canopies.** `Stage.recovery: Option<Recovery { kind:
RecoveryKind, rated_mass_kg, mass_kg, drag_area_m2 }>`, two kinds named
by what they do: `Parachutes` (the drogue + main package, 3 % of the
touchdown mass it is rated for, sized by `drag_area_for_terminal_velocity`
to `parachutes_design_speed_m_s` 7 on Earth's air) and `SupersonicChute`
(2 %, sized to `supersonic_chute_design_speed_m_s` 60 on Mars's air),
`chute_drag_coefficient` 0.8. `[R]` cycles none, parachutes, supersonic
chute, none — a two-item catalogue wants a cycle key like `[H]` and
`[G]`, not a sub-mode — and the EDL line reads "parachutes 410 m²
(30 kg)". Through air (`landing_verdict_at_mass`): a landing burn
finishes the job as on an airless body; else the canopy sets the
touchdown at the body's `terminal_velocity_m_s`, legs take
`legs_touchdown_limit_m_s` 3, water (`SurfaceProperties::has_oceans`,
Earth only, `graph_data::SURFACES_WITH_OCEANS`) takes
`splashdown_limit_m_s` 10, and over the limit the touchdown is a risk
ramping to 1 at `touchdown_overshoot` 1.0 (double the limit), rolled at
`Landing` before the flaws. `LandingVerdict::{NoWayDown,
ChuteCannotOpen, Splashdown, UnderCanopy, TooFast}`; the rows read
"splashdown at 6 m/s", "▲ no way down — [R] canopy or [G] burn",
"▲ canopy cannot open: too thin for a subsonic canopy". Thin air
(`subsonic_chute_min_density_kg_m3` 0.1, i.e. Mars) takes only the
supersonic canopy, and only under `thin_air_chute_beta_limit_kg_m2`
200 — which made the shape matter: a Mars-rated shield is a broad
aeroshell (`BodiesConfig::aeroshell_fineness` 0.4; Viking and MSL) and
the dry kit's `bulk_density_kg_m3` is 200 (was 300), so an 800 kg
lander with 300 kg of propellant comes out β ≈ 180 and its canopy
opens at ~45 m/s, while a 5 t brick (β ≈ 250) gets no canopy and must
burn from supersonic. `Feature::Parachute`; `canopy_bom` in
`edl_hardware_cost`. The verdict functions take `&BodiesConfig` now.
Checks: a capsule parked in LEO behind an LEO shield with parachutes
and nothing else splashes down and is paid; at Mars its parachutes
cannot open; a Mars-rated aeroshell with a supersonic canopy, a
landing burn and legs sets down from a 200 km orbit; 100 seeds
byte-identical; the capability probe unchanged.

**Step 5 — return itineraries.** `Contract.itinerary: Option<Itinerary
{ via: LocationId, dwell_days }>` and `contract::Mission { destination,
itinerary }` (`Contract::mission()`, `Mission::to(dest)`, `key()`,
`describe()`): what the planner, the launch and the capability checks
are now asked about. `flight::plan_mission_route(design, payload, from,
&Mission) -> MissionRoute { legs, planner_dv }` builds a delivery as
before (same path, same figure, so the oracle holds) or a return as the
path to the stop, `FlightLeg::hold(via, days)` (from == to, zero
delta-v), and the path home planned on the vehicle's state after the
trip out (`shortest_path_for_rocket_state`). `launch_mission` /
`simulate_launch_mission` / `ascent_groups_for_route` take the mission;
`launch_rocket` and `simulate_launch` are the plain wrappers.
`build_launch_payloads` returns the `Mission` and refuses two contracts
whose missions differ. `GameState::{mission_capability,
mission_survives, mission_can_serve, capable_projects_for_mission}` and
`player_capable_cost_for` judge the whole trip
(`rocket_perf::max_payload_for_mission` searches it); the contract
list's colours, the bid engine, the bid basis and the manifest's red
all go through them; the contracts tab's destination column reads
"LEO↩EARTH". Landings moved out of the arrival into `come_down`, run
from `tick_flight` whenever a leg ends on a surface — a stop on an
asteroid counts as much as the arrival — with records on
`Flight.landings` and a wrecked cargo on `Flight.payload_lost`, drained
into the history and the `Landed`/`LandingFailed` events each day; a
crash there ends the flight as a landing. An aerobraked leg can now
start with lower stages still attached: whatever is active makes the
targeting burn and separates before the air, as a service module does
(`tick_flight` drops the groups below the shield when the leg
completes) — without that the fixture's full second stage made the
planner fly the way home propulsively. `FlightPhase::{Holding,
Returning}` on the Launches tab. Not done: `mission_survives` judges
each segment's power on its own and leaves the dwell's drain to the
flight; the hold leg's own endurance and power ticks run as on any
leg. Checks: a shielded capsule's return route is three legs with the
home leg aerobraked at 7 800 m/s and costed at the planner's LEO figure
plus 150; unshielded there is no route home; a return contract via LEO
with a five-day dwell is launched from the manifest, reads Holding,
splashes down and is paid then; two dwells are two missions; 100 seeds
byte-identical; the capability probe unchanged.

**Step 5a — hover and hoverslam flaws.** `flaw::Arms { Always,
HoverslamOver { excess_m_s2 } }` on every pool entry (`e` is always
on; `ea(…, excess)` arms on a hoverslam) and on every flaw
(`Flaw.arms`, serde default `Always`; the flaw list reads "S3 landing,
arms over 5 m/s²"). The six hoverslam entries require `LandingBurn`
alone and arm at 0, 0, 0, 5, 10 and 10 m/s², so every lander's draw
mixes hover and hoverslam words; `Feature::Hoverslam`, the targeted
extra draw (`flaw_targeted`, `generate_flaws_targeted`,
`generate_targeted_flaw`, `pick_requiring`, `flaw_requires`,
`design_landing_verdict`) and `hoverslam_complexity_max` are gone.
Room for the words: `Designable::flaw_complexity` takes the balance
config and a rocket's is the project's complexity plus
`EdlConfig::edl_complexity_per_item` (1) for each of landing burn,
shield, canopy and legs on the landing stage (`edl::edl_item_count`);
fitting or changing any of them, or the material, is a full change to
a modification (`modification_changes`), so a lander reworked from a
launcher rolls for its new hardware too. The roll:
`launch::LandingRoll { excess_m_s2, ceiling_m_s2 }` goes to
`roll_event_flaws_in` for the Descent and Landing events (`come_down`
builds it from `LandingVerdict::hoverslam_excess_m_s2`); `armed_chance`
skips a `HoverslamOver` flaw off a hoverslam or under its threshold and
scales its chance by `1 + (excess − threshold) / (ceiling −
threshold)` past it, to certainty at the ceiling; `Always` flaws roll
at their own chance, unscaled. `LandingVerdict::Hoverslam { excess_m_s2
}` reads "hoverslam, 7 m/s² over: arms flaws up to 7". Checks: a
lander's draw holds both kinds and a launcher's holds neither; a 5 m/s²
flaw never fires on a hover or at 3, fires at about its own chance at 6
and always at the ceiling, while the hover word beside it is unmoved;
EDL hardware raises the draw's complexity by one each and counts as a
change; 100 seeds byte-identical.

**Step 5b — the landing editor.** `DesignerSubMode::LandingEditor {
group_index, stage_index, cursor }`, opened with `[E] Landing` on the
selected stage (beside `[W] Power`; `[V] Nozzle` moved off the footer
into the help modal to make the room). Five rows — material, heat
shield, canopy, landing burn, legs — each showing what it came to when
fitted; `↑ ↓` pick, `← →`, `Enter` or `Space` cycle (legs toggle), every
change refits through `refresh_derived`. `[M]` in the editor opens the
destination picker filtered to surfaces (`LocationPickerTarget::
LandingSite { group_index, stage_index }`) and returns to the editor's
burn row; a landing burn now follows the mission destination whenever
that is a surface, Mars included, and is designed for the Moon until
one is set. The footer reads the top stage's way down: Earth Surface
when the stage carries a shield or a canopy, the mission destination
when that is a surface, or "▲ set a landing site — [M]" when it has a
burn or legs and no surface to land on; a stage below the top says so.
The `[T] [G] [H] [K] [R]` keys and their help entries are gone. Checks:
the editor cycles each row and only on the selected stage, the site
picker lists surfaces alone and comes back to the editor, the render
smoke draws it; UI only, no oracle.

**Step 6 — campaigns with lead time.** `CampaignSpec.lead_days_range`
(serde default `(0, 0)`): the first mission is due that long after the
announcement, drawn once per program and only when the range is set,
so older programs roll exactly what they did. `MarketDestination.
return_via: Option<ReturnLeg { via, dwell_days_range }>` makes a
destination a return: the contract's destination is the surface it
lands on and `draw_itinerary` gives every mission its stop and dwell;
`Campaign.itinerary` is drawn at announcement and copied onto each
mission, `Campaign::mission()` is what the bot and the liftable check
judge. Four markets, campaign-only (base volume 0), with ids 9–12 and
archetypes appended after every older one so the shared campaign
stream is unchanged: Lunar Surface Program (start, 500–2 000 kg to the
Moon at $100k/kg, floor $120M, 3–5 missions every 180–360 d, lead
2–3 years, severity 1.8), Orbital Foundry (emerges 2009–2012, 200–600
kg to LEO for 30–60 days and home, $40k/kg floor $12M, 3–6 every
90–180 d, lead 1–2 years), Prospector Sample Return (2011–2014, Bennu
or Eros per program, 300–800 kg, $300k/kg floor $150M, 1–2 missions a
year or so apart, lead 2–3 years, severity 1.9; cut back to a landing
after testing, below) and NASA Cargo Return
(2006–2010, 500–1 500 kg to the ISS for 30–90 days and home, $60k/kg
floor $30M, 2–4 every 60–120 d, lead 6–12 months, severity 1.9). The
crew market stays the strictly harshest (`severity_data_shape`), so the
programs sit just under its 2.0. The Programs modal reads what each
block needs — payload, trip, the stop and its dwell, the entry speed a
return meets (`edl::return_entry_speed_from`), the first flight's due
date. Old saves adopt the new archetypes and markets on load
(`refresh_market_pricing`), emerging at their trigger year like any
other. The supply probe prints the programs three worlds announce over
twelve years: seed 1 sees five lunar programs (500–2 000 kg, $106–174M a
mission, leads of 2.2–2.8 years), three cargo-return blocks from 2009
($56–80M, leads 7–12 months), a foundry series in 2012 (200 kg, $11M)
and an Eros sample return ($149M, lead 2.5 years); seed 2 three lunar
programs and a foundry series; seed 3 four lunar, two cargo-return and
three foundry — a lander program is worth a year of the medium bot's
income, as the plan asked. Checks: a foundry program carries a lead in range and a
LEO stop with a dwell in range onto its missions, a plain program is
unchanged; the four archetypes are appended, campaign-only, with leads
and valid stops; 100 seeds byte-identical.

**After testing step 6 (2026-11-07).** The asteroid sample return
asks for a mission flown by several spacecraft — a booster to orbit, a
tug out with a lander, the lander down and back to the tug, the tug
home — or one craft that cruises on ion engines and lands on a
hypergolic thruster. Neither is a single stack burned in order, so
the market is cut back to what the game can fly: **Asteroid
Prospecting** lands 300–800 kg on Bennu or Eros at $150k/kg, floor
$100M, severity 1.8, no return (`return_via: None`). Two features are
pinned in ROADMAP.md to bring the return back: cargo transfer between
spacecraft, and nonlinear staging. The NASA Cargo Return rate, which
playtesting found low for a capsule that rendezvouses, dwells and comes
home, rises from $60k/kg floor $30M to $100k/kg floor $50M. A save's
market takes the fresh destination set whole when the template's
destinations were redrawn (`refresh_market_pricing`), since live
programs carry their own copy.

**Step 7 — bots and bands.** `BotTemplate` takes `engines:
&[BotEngine]` and `stages: &[BotStage]`, a stage naming its family by
index and carrying `BotEdl` (material, shield rating, canopy, legs, a
landing site); `build_template` builds any number of stages — the
first on the sea-level bell, the rest on the vacuum bell of their
family — then bells, structure, panels and `fit_edl` for
`edl_payload_kg`, the designer's order; `stock_target` sets the shelf.
The five launch templates are unchanged in behaviour (100 seeds
byte-identical). The bot's accept-and-launch judges a pre-priced
contract by its whole mission (`mission_can_serve`), and the sweep
syntax takes one tank per stage (`lander:4,4,140000,25000,2500`).
`capsule` (CLV-1): the medium vehicle under a capsule stage with
300 kg of propellant on the upper family's bell — steel, a LEO-return
shield (105 kg), parachutes (64 kg), 508 kg dry; 3.7 t on a LEO
round trip, splashdown at 5 m/s. `lander` (LLV-1): three boosters
under 140 t, one upper bell under 25 t, a 2.5 t hypergolic
pressure-fed lander stage (0.7 scale, 21.6 kN, hoverslam 1 m/s²
over hover) with legs; 590 kg to the lunar surface, so the 500 kg
blocks. The medium vehicle under a 3 t lander lands nothing (its
upper stage is spent reaching orbit); four boosters under 200 t and
two upper bells under 40 t land 820 kg but went bankrupt in 39/200
worlds to the smaller stack's 26, so the smaller stack with one
vehicle on the shelf and four engineering teams (one per project —
with three, the idle family's flaw is never revised and the launch
gate never opens) is the bot. The sim tallies landings
(`Tally::landing_outcomes`, `landing_curve_line`, printed only when
something came down, so the launch bots' output is unchanged) and
the band test prints them on the `[fleet …]` line.

Measured 200 × 12 (the programs emerge from 2006 on; eight years see
almost no landings), the first form of the EDL complexity — the items
raising the one complexity, drawn from the whole pool — gave a first
landing of 87 % (capsule) and 78 % (lander) and did not move with the
knob (1 → 4 per item: 87 → 78 % and 78 → 67 %, while bankruptcies rose
33 → 43 and 28 → 41 as the extra flaws landed in the ascent), nor with
an EDL discovery penalty of 2–6 on the ground exponent (87 → 86 %,
78 → 78 %): EDL entries are a small part of the pool, so the items
were adding ascent flaws. The items now draw a second count worded
from the way down (`flaw::Words::Edl`, §2.2), and a modification of the
way down rolls its flaw from there too; the ascent's count and stream
are untouched (oracle byte-identical). With that, 200 × 12:

| EDL complexity | capsule: bankrupt, worlds landed, intact, first landing | lander: the same |
|---|---|---|
| 2 (one per item) | 37/200, 92, 81.1 %, 66 % | 26/200, 38, 79.7 %, 53 % |
| 3 (burn 2) | — | 31/200, 39, 82.0 %, 54 % |
| 4 (one per item ×2, or burn 3) | 36/200, 94, 68.4 %, 46 % | 35/200, 46, 79.5 %, 46 % |
| 5 (burn 4) | — | 27/200, 46, 70.4 %, 26 % |
| 6 (burn 4, legs 2) | — | 39/200, 39, 63.5 %, 26 % |

The plan guessed ~60 % and ~35 %. The user asked for the lander to
succeed a bit less, so the worth is per item kind
(`EdlConfig::edl_complexity`): the landing burn 3, legs, shield and
canopy 1 each — the capsule at 66 % and the lander at 46 %
(2nd 83 %, 3rd 94 %), with 26 % a step away at a burn worth 4. The
bands sit under that (bankrupt ≤ 25 %, profitable year ≥ 85 %,
aggregate ≥ 85 %, landed in ≥ 60 / ≥ 20 worlds, intact 65–95 % /
60–95 % — the ceiling so a landing stays a risk).
`FlawsConfig::edl_discovery_penalty` stays as a knob at 0. The band
tests' lines: `[fleet capsule] bankrupt 37/200, kept $25M 147/200,
profitable 106/200, profitable year 196/200, aggregate success 92.9%,
median launches 28, landed in 92/200 worlds, 264 landings 81.1%
intact, first landing 66% (61/92)`; `[fleet lander] bankrupt 35/200, kept $25M 135/200, profitable
114/200, profitable year 192/200, aggregate success 94.8%, median
launches 25, landed in 46/200 worlds, 176 landings 79.5% intact,
first landing 46% (21/46)`. Checks: the EDL
bots build a third stage with its kit and the sweep syntax takes one
tank per stage; EDL items draw a second count of flaws on the way
down after an unchanged ascent count; a modification of the way down
rolls its flaw from there; EDL flaws hide from the ground by the
penalty and not from a landing's review; landings tally intact or
not and print only when there were any; 100 seeds byte-identical.

**Step 8 — record, file.** The plan is filed under `docs/plans`; the
dry-mass TODO line goes with it (25_1 derived the bodies, 25_2 put
the shield, canopy and legs on them). Tabled for later, in ROADMAP
or TODO: the stage-vs-engine labour rebalance; engine-domain Landing
flaw words; manifest red for un-landable deliveries; an aerocapture
pass ending in orbit rolls no Entry; the A* heuristic ignores
aerobrake discounts; the asteroid sample return behind cargo transfer
between spacecraft and nonlinear staging. Next: `25_3_REUSE.md`.
