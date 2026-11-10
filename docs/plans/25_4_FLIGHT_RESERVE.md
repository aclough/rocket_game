# 25_4 — The flyback reserve is solved per mission

Follow-up to `docs/plans/25_3_REUSE.md` Q11. The user's model: the
propellant a booster holds back for its way home is a flight-planning
quantity, not a property of the hardware. Today it is fixed on the
design and the flight only checks it.

## 1. Where we are

`Flyback.reserve_kg` is solved once: by the designer at the design
payload (`refresh_derived`), by the bot at an empty manifest, and
again by the daily engine sync at an empty manifest (25_3 step 4).
The launch sim flies the ascent with that reserve held back, and
`fly_booster_back` prices the way back from the staging point the
*flown* manifest produced; if the fixed reserve holds less than that
price, the booster is lost "reserve short". A lighter manifest stages
faster and asks more, so the design's number can be wrong for a
flight nobody did anything wrong on.

## 2. Design

### 2.1 Solved at launch

`simulate_launch_mission` starts from a clone of the design with the
reserve solved for *this* manifest: `edl::fit_flyback(&mut flown,
payload_kg, from, bal)` when the first group has a flyback stage, the
same bisection the designer runs. Everything downstream — the route
plan and its planner Δv, the ascent groups and events, the degraded
copy the flaws act on, the booster's way back — reads `flown`, so the
ascent is flown with the reserve this flight needs and the booster
holds exactly what its way back prices. A lighter payload holds more
back and stages slower; the upper stages are judged against the
mission with what the booster then gives them, as any ascent is.

The "reserve short" branch in `fly_booster_back` stays as the one
case the fit cannot solve: a manifest for which even the whole tank
is not enough (`fits == false`). Its message becomes "no way back
from this manifest: the way back from X km/s needs N m/s, the whole
tank holds M" — the booster is expended and the launch goes on, judged
on its payload as today. (See Q3 for refusing instead.)

### 2.2 The design-level reserve stays a figure

The reserve on the design remains what the designer shows and the
bid gate reads: `Stage.flyback().reserve_kg`, the budget summary in
the landing editor, the stage line's tag, the two payload figures.
It is solved at the design payload, so for a heavier manifest it is
more than the flight needs (the capability it implies is
conservative) and for a lighter one less (the flight corrects it).
`max_payload_to` and `mission_capability` keep using it (Q2).

The daily engine sync's refit (25_3 step 4) stays, at an empty
manifest, so the designer's figures follow an uprate; it no longer
decides whether a booster comes home (Q1).

Capability is solved the way the flight is flown (Q2): `max_payload_to`
and `max_payload_for_mission` take the balance and, for a design whose
first group flies back, test each candidate payload on a copy refit at
that payload (`edl::flown_for`) — a bisection on payload around the
reserve's bisection on the tank. Heavier manifests stage slower and
need less reserve, so the figure is higher than the one at the design
payload, and it is the figure the bid gate, the capability caches and
the designer's payload lines all read. The caches (`payload_capability
_cache`, keyed by fingerprint) hide the cost from the bid gate; the
designer pays it on a keystroke — the user will try the responsiveness
and may send this back.

### 2.3 What is recorded

The booster's `LandingRecord` says the reserve flown and the landing
popup shows it ("Reserve held back for the way home: 7.4 t"); the
launch popup's booster line carries it too, on the launch record a
failed ascent writes (a clean launch's record is written at arrival
and has no booster line to carry it). `BoosterLanding` gains
`reserve_kg`. No save migration: the fields are new on records.

### 2.4 Bots and bands

The bot is unchanged: it fits its design at an empty manifest for the
figure, and every flight solves its own. The reuse bot's remaining
early "reserve short" losses (a few per 200 worlds at the 30 setting)
disappear; the curve is re-measured at 200 × 8 and the bands in
`sim_bands.rs` move if it moved. The other bots: oracle identical (no
flyback, no clone, no fit).

### 2.5 Cost

One `fit_flyback` per launch of a flyback design: ~40 ascent
integrations in the bisection, the same work the designer does on a
keystroke. Nothing for designs without a flyback.

## 3. Steps (one commit, asked)

1. **The reserve per mission.** The clone and fit at the top of
   `simulate_launch_mission`; `fly_booster_back` on the flown copy
   with the one unsolvable case reworded; `reserve_kg` on
   `BoosterLanding` and the records; the popup lines. Tests: a design
   fitted at 10 t flown with a 10 kg test mass comes home (today's
   short-reserve test inverted); a design whose booster has no way
   back at any reserve (a tank too small for its own entry burn) is
   expended with the message and the launch still goes; the reserve
   flown appears on the record; same seed, same flight. Oracle
   identical; render smoke; the reuse bands re-measured and recorded.

2. **The readers judge the rocket as flown** (follow-up, 2026-11-09).
   The capability figure moved to the flown copy in step 1; the trip
   checks beside it did not. `GameState::survives_trip` (the bid gate's
   last rule, the payload tables' flag) and `entry_verdict_for` plan on
   `edl::flown_for` at the payload asked about. The tables say "cannot
   reach it" when the planner finds no route and keep the power line
   for a route that goes dark. Test: a flyback design's LEO row is
   reachable and lit at its own figure, where the design as drawn had
   no route.

## 4. Questions

1. **The sync's refit** (§2.2): keep it at an empty manifest (the
   conservative figure; a player who wants their design payload's
   figure back reopens the landing editor), or drop the refit now that
   nothing rides on it? I lean to keeping it: the stage line and the
   payload figures should not go stale after an uprate.
   USER:  Sure
   CLAUDE: Kept, at an empty manifest.
2. **Capability** (§2.2): `max_payload_to` for a flyback design could
   solve the reserve per candidate payload (heavier manifests need
   less reserve, so the true capability is higher than the figure at
   the design payload). It is a bisection inside a bisection and the
   bid gate runs it often; the capability caches would hide most of
   it. I lean to leaving capability conservative in this pass and
   noting it for later.
   USER:  I think it's best to do the nested bisection to find our actual
   payload capability but I'll test the UI responsiveness and might change my
   mind after trying it.
   CLAUDE: Done as §2.2 now says: `max_payload_to` and
   `max_payload_for_mission` take the balance and refit per candidate
   payload through `edl::flown_for`; one source of truth for every
   reader. If the designer drags, the fallback is a cache of the
   payload table keyed by the design's fingerprint, not a second
   formula.
3. **No way back at any reserve** (§2.1): expend the booster with the
   message and fly the launch (today's shape), or refuse the launch
   from the manifest? Refusing needs the manifest's mass at
   `launch_blocker`, which today takes the item alone. I lean to
   expending: the player chose the manifest, the design said what it
   could do, and the launch itself is sound.
   USER:  Yes, expending is the right answer here.
   CLAUDE: Expended, with the message naming the manifest.

## 5. Record

**Step 1 — the reserve per mission.** `edl::flown_for(design,
payload_kg, from, bal) -> Option<RocketDesign>`: a copy with the
flyback reserve solved for that manifest, `None` without a flyback.
`simulate_launch_mission` shadows `design` with it before the route
plan, so the ascent groups, the degraded copy, the Δv judgement and
`fly_booster_back` all fly the manifest's reserve; the one case the
fit cannot solve is expended with "no way back from this manifest:
…". `max_payload_to` and `max_payload_for_mission` take `&Balance
Config` and test each candidate payload on `flown_for` at that
payload, so the bid gate, the capability caches and the designer's
"with the booster coming back" figure are the flight's figure (Q2).
`BoosterLanding.reserve_kg`; `LandingRecord.reserve_kg: Option<f64>`
(the booster's records; the landing popup's line) and
`LaunchRecord.booster_reserve_kg: Option<f64>` (the launch popup's
booster line), both serde-defaulted. The sync's refit stays at an
empty manifest (Q1). Cost: the reuse bot's 200-seed band run went from
12 s to 86 s — the nested solve on every new fingerprint the bid gate
asks about; the other bots are untouched and the oracle byte-identical.
Re-measured 200 × 8 at boost-back 30: bankrupt 7/200, profitable year
194/200, median 17 launches, aggregate 90.8 %, 82.4 % of flybacks
recovered (16 / 26 / 48 / 94 % by ordinal), a booster back in 199/200
worlds; the bands of 25_3 step 4 hold unchanged. Checks: a design
fitted at 10 t and flown with a 10 kg test mass comes home holding
more back than the design did, and the record says what; a tank that
cannot hold its own landing burn is expended with the message and the
launch still goes; at the capability figure the flight's own reserve
reaches orbit and 300 kg more does not, the heavier manifest holding
less back than the 10 t fit; a design without a flyback has nothing
to solve.

**Step 2 — the readers judge the rocket as flown.** Playtest: a
flyback design's Rocket list showed "Low Earth Orbit 18.9 t ▲ no power
to reach it". The 18.9 t was solved on the flown copy (reserve refit at
18.9 t); `survives_trip` planned the route on the design as drawn, whose
reserve at the design payload is more than 18.9 t needs, found no
route, and `is_some_and` folded "no route" into "no power". The bid
gate read the same answer and would have refused contracts near the
true figure. `GameState::trip_survival(design, from, to, payload) ->
Option<bool>` (memoized; `None` no route, `Some` lit or dark) plans on
`flown_for` at that payload; `survives_trip` is `== Some(true)`;
`entry_verdict_for` plans its route the same way. `PayloadReach.
reachable`; the Rocket list and the designer's table say "cannot reach
it" for no route and "goes dark en route — add power" for dark. The
designer's mission line was already right: `refresh_derived` fits the
reserve at the design payload, so its temp design is the flown copy.
Oracle identical (no flyback in the basic bot).
