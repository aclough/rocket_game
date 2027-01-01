# 30 — Watching it happen: animations for launch, landing and docking

From the roadmap: *Animations for launch and landing.* You asked for
animations at launch, EDL and other risky events, going through the phases
where faults can show up and telling the player when one does: about 10
seconds when the danger is greatest, faster once it is routine.

Comments as `USER:`, answers as `CLAUDE:`. All but one of
the questions in §8 are settled; the last waits for some playing.

## 1. Decided already

- **Full length is about 10 seconds**, and routine ones are much shorter.
- **A fault always gets the full length, from the start.** A routine flight
  that opens on the long version means something is about to go wrong, and
  that dread is wanted.
- **Routine means 3 clean ones** of that kind by that design: launches,
  landings and so on each count for themselves. A variant starts again; a
  risky change to the design costs one of the three (§6.2).
- **Mission scripts are no exception:** a risky event is shown whoever
  ordered it.

## 2. What happens today

- **A launch** resolves all at once. A failure or a scrub opens the Launch
  Result popup. A launch that works shows only "Flight departed — in
  transit" in the status line, even if a fault cost it some performance.
- **A landing** opens the Landing Result popup, if nothing else is open. Two
  on the same day show only the last.
- **A flyback booster** is resolved with its launch, and has a line in the
  launch popup and a landing record.
- **Upper stages that first fire on a later leg** separate, ignite and burn
  in the daily tick. Their faults only reach the event log.
- **Payload deploy** rolls on arrival, not during the climb. Event log only.
- **Docking** rolls when the two meet. Event log only.

All of these already roll as an ordered list of events (`FlightEvent`), with
each fault tagged by the event it fired at. `22_FLAWS.md` §3.12 set that up
with animations in mind. Nothing about how flaws roll has to change.

## 3. What the player sees

The animation takes the whole screen, like the designer does. That is also
what hides the money, the reputation and the event log, which already know
how it ends.

The picture is on the left. On the right is a checklist of the steps, ticked
off as they pass:

```
┌ Pusher 3 → Low Earth Orbit ────────────────────────────────────────────┐
│                                              │                         │
│                              . · ˙ ▲         │  ✓ S1 ignition          │
│                          . ˙                 │  ✓ max-Q                │
│                       . ˙                    │  ✓ S1 burn              │
│                     .˙                       │  ✓ S1 separation        │
│                    .                         │  ▶ S2 ignition          │
│                   :                          │    S2 burn              │
│                   :                          │                         │
│   ▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁┴▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁     │                         │
└──────────────────────────────────────────────────────── [any key] Skip ┘
```

When a fault fires, its step turns red, the picture reacts, and the words of
the flaw appear under the checklist. The animation holds there for a moment
so that they can be read:

```
│                              . · ˙ ✸         │  ✓ S1 separation        │
│                          . ˙      · .        │  ✗ S2 ignition          │
│                       . ˙                    │                         │
│                     .˙                       │  Engine FC 2:           │
│                    .                         │  Turbopump bearing      │
│                                              │  seizes at start        │
```

### 3.1 The scenes

| Scene | Steps | Picture |
|---|---|---|
| Launch | countdown; then for each stage that fires: separation of the one below, ignition, max-Q (first stage only), burn | on the pad with smoke, then the climb along a curve |
| Booster return | entry, descent, landing | the booster flipping, its burns, the ship or the pad |
| Landing with air | entry, descent, touchdown | a glowing shield, then a canopy or a landing burn |
| Landing without air | descent, touchdown | a long braking burn down to the ground |
| Docking | approach, contact | two craft closing |
| Burn in space | separation, ignition, burn | the stack against stars, the planet's edge below |
| Payload deploy | deploy | the payload drifting off the top stage |

The last two are shown only while they are new, or when a fault fires.

### 3.2 What a fault looks like

| Fault | Picture |
|---|---|
| Stage lost | explosion and debris; the animation ends there |
| Engine lost | a flash, then a thinner flame |
| Lost performance | the flame flickers, the path sags |
| Pad abort | the engines light and shut down; still on the pad |
| Payload lost | the payload tumbles away |
| Power draw, extra delta-v | words only |

Some failures are not flaws: a shield that burns through, a landing too fast
to stop, a launch that falls short of its delta-v. They have a reason too,
and it is shown at the last step reached.

### 3.3 How it is drawn

Ratatui's canvas draws in Braille dots, 2×4 to a character, enough for a
path, a planet's edge, flames and debris. The rocket on the pad is drawn from
the design: its stages, their sizes and the side boosters.

The pictures are a schematic, not a physics replay. The path always curves
the same way; only the steps and the faults are real.

## 4. Timing

| | Full | Routine |
|---|---|---|
| Launch | 10 s | 2.5 s |
| Booster return, landing | 8 s | 2 s |
| Docking | 6 s | 1.5 s |
| Burn in space, payload deploy | 4 s | not shown |

- The time is shared among the steps, so three stages take as long as two.
  The countdown and the burns get larger shares.
- Each fault adds 1.5 seconds, to read it.
- Any key skips to the end. Keys in the first half second are ignored, so
  that the `Enter` that launched does not skip it as well. USER:  Lets have it
  skip to the next fault or failure if there is one coming up.

  CLAUDE: Yes. A key goes to the next fault, and the next key to the one after
  it; with none left, to the end. Nothing that went wrong can be skipped past
  unseen.
- The game clock does not run meanwhile.
- A launch and its booster's return are two scenes, one after the other. The
  launch can be routine while the booster's return is still full length.  USER:
  Yup, that's what I was thinking of on my walk and I'm glad you thought the
  same thing.

## 5. When it is over

- **Something went wrong:** the Launch Result or Landing Result popup, as
  today.
- **It worked:** a last line, "In orbit" or "Landed on Mars Surface", for a
  second. A landing then opens its popup as it does today; a launch goes back
  to the game.
- **Several on one day** play one after another, each followed by its own
  result. That also fixes the landing popup that shows only the last.

## 6. Data

Two changes. The second goes into the saves.

### 6.1 A scene, handed from the game to the screen

```rust
struct Scene {
    vehicle: String,                // "Pusher 3"
    destination: String,
    stack: Stack,                   // each stage's size, for drawing it
    steps: Vec<SceneStep>,          // in order, up to the one that ended it
    unreached: Vec<FlightEvent>,    // what would have come after
    ending: SceneEnding,            // good, hurt, held on the pad or lost, in words
    full: bool,                     // at full length, or the routine one
    record: Option<LaunchRecord>,   // the result popup, when there is one
}

struct SceneStep {
    event: FlightEvent,
    faults: Vec<FlawActivation>,
}
```

The game puts scenes on a list as it resolves things, and the UI takes them
off and plays them. The list is not saved, and it is emptied at the start of
each day, so the simulated companies, which have no screen, do not pile them
up.

I said earlier that this would take a new field in each launch and landing
record. This is better: nothing extra is kept in the history, and docking
needs no record of its own.

### 6.2 Clean runs, on the rocket project

```rust
/// How many of each risky thing this design has done without a fault,
/// up to the number that makes it routine.
struct CleanRuns {
    launches: u32,
    booster_returns: u32,
    landings: u32,        // on any surface
    dockings: u32,
    burns: u32,           // in space
    deploys: u32,
}
```

- A clean run adds one, up to 3. At 3 that kind is routine.
- One with a fault, however small, adds nothing and takes nothing away. It is
  still shown in full.
- **A change that can bring new flaws takes one off every kind**, so a
  routine design plays once more in full and is routine again if that goes
  well. Those are a modification of the design, and an uprate that lands on an
  engine it uses. Two such changes take two off.
- **A revision that only fixes flaws takes nothing off.** It cannot add any.
- Fitting different landing hardware, a different docking port or a different
  flyback draws that hardware's flaws afresh, so that one kind goes back to
  zero.
- A variant is a project of its own, so it starts at zero.
- History cannot be used instead: launch and landing records hold the
  vehicle's name, not which design it was.
- In your save every design starts at zero, so each plays in full three
  times before it counts as routine.

### 6.3 Numbers

The lengths, the count of 3 and the time per fault go in the balance config
as a section of their own, beside `docking`.

## 7. Risks

- **Giving away the ending.** Launching applies the money and the reputation
  at once. The full-screen picture hides them, but the jump to the Events
  tab, the guide's popups and the status line all have to wait until the
  animation is over.
- **Frame rate.** The loop waits up to 100 ms for a key when paused. While a
  scene plays it has to wait about 40 ms, for 25 frames a second. Ratatui
  sends only the cells that changed, so this should be fine over a slow
  connection as well.
- **Fonts without Braille.** They would show boxes instead of dots. Step 1
  will show how it looks in your terminal, and half blocks are the fallback.
- **Small terminals.** At 80×24 the picture is about 50×20 characters. It has
  to be readable there.
- **The dice.** Building scenes must not roll anything. The simulated
  companies have to come out exactly as before, which the tests can check.

A frame depends only on the scene and the time elapsed, so tests can draw any
moment of any scene without waiting for it.

## 8. Questions

1. **Burns in space and payload deploy.** They are risky and nobody sees them
   today. I would show them at 4 seconds while they are new or when a fault
   fires, and not at all once routine: a trip to Mars should not stop the game
   four times.

   USER:  Yes, sounds good.

   CLAUDE: Done that way, each with a count of its own.

2. **Do landings count per surface?** I would say yes. Three clean landings on
   the Moon say little about the first on Mars.

   USER:  There are a lot of small airless bodies out there and this would
   potentially get tedious for them.  Also, we're probably use different designs
   for Mars and the Moon.  I think the balance of considerations means not doing
   this per body.

   CLAUDE: Agreed: one count for landings on any surface. §6.2 is simpler for
   it.

3. **Does a small fault reset the count?** I would say yes, even one that only
   cost some performance: the design has shown that it is not routine yet.

   USER:  I think a launch with a small fault shouldn't count towards the 3 we
   need to become routine but once a launch is routine we shouldn't reset that
   count until the design changes.  We might want something in between where a
   modification or unlocking a risky update to an engine increases the count by
   1 while a new varient gives the full 3?

   CLAUDE: That works well, and the game already knows which changes are risky:
   a modification and an engine uprate roll for new hidden flaws, a revision
   that fixes flaws does not. So the first two cost one each and a fix costs
   nothing; the rules are in §6.2. The one thing I added is that newly fitted
   landing, docking or flyback hardware starts its own kind over, since it
   comes with a full set of new flaws.

4. **Pausing.** Every launch pauses the game today, a mission script's too. I
   would keep that for launches made by hand, and let a script's launch go
   back to the speed the game was running at unless there was a fault.

   USER:  Sounds good.

   CLAUDE: Settled. A script's launch pauses only when there was a fault.

5. **Skipping routine ones entirely.** I would keep the 2.5 seconds: any key
   ends it, and it is good to see an old workhorse go up. The other way is to
   stop showing them after, say, 10 clean runs.

   USER:  I think I want to see how I feel after playing a bit and asking some
   other people before deciding.

   CLAUDE: Left open. Routine ones play at 2.5 seconds for now. The lengths are
   in the balance config, so other lengths are easy to try.

## 9. Steps

Each can be tried and committed by itself.

1. **The launch.** Scenes, clean runs, the player, the timing, the climb and
   the checklist with its faults. The largest step, and the one that shows
   whether it looks good enough to go on with.
2. **Close-ups for the launch.** The rocket on the pad drawn from its design,
   the countdown, separation, explosions.
3. **Landings and booster returns.** With and without air, several on one day.
4. **Docking.**
5. **Burns in space and payload deploy.**

## 10. Record

**Step 1, the launch.** Built as above, in `src/scene.rs`, `src/ui/scene.rs`
and `src/ui/draw/scene.rs`. What differs from the plan, or turned up on the
way:

- The scene has the steps still to come as well (`unreached`): the checklist
  shows them, and the pace is set by the whole launch, so that one cut short
  does not play slower and give itself away. The kind of scene and the design
  come in with the steps that need them.
- A mission script's first launch happens as you start the mission, not in the
  daily tick, so scenes are picked up after any key as well as after a day.
- The simulated companies come out exactly as before.
- **A stage destroyed on the climb could still be a success.** The launch was
  judged only on whether what was left had the delta-v, so a second stage that
  blew up under a third with enough to spare "made it". Fixed on its own: it
  loses the vehicle, as it always has on a later leg.

**Step 2, the close-ups.** In `src/ui/draw/closeup.rs`. The picture now cuts
between three views:

- **The pad**, from the countdown until the rocket has climbed out of the
  picture. Every launch has it, routine ones too.
- **Alongside**, at each separation and ignition on the way up, and whenever a
  fault strikes, for as long as it is held. Spent stages fall behind and side
  boosters peel off. A destroyed stage takes the stack apart.
- **The whole climb**, for max-Q and the burns, as in step 1.

A routine launch has only the pad and the climb: at 2.5 seconds, more cuts
would only flicker. The stages are in proportion, from the same diameters the
designer shows. The payload is not drawn, only a nose over it, as wide as the
fairing if there is one.

**Step 3, landings and booster returns.** In `src/ui/draw/descent.rs`. The
picture follows the vehicle through the entry and the descent, then holds still
on the ground for the touchdown. It shows what the vehicle has: a glowing
shield, a canopy, a landing burn, legs, and what it comes down on (rock, sea,
landing pad or recovery ship).

- A scene now says what kind it is, how the vehicle comes down (`WayDown`), and
  has a landing's record as well as a launch's.
- **Several on one day** each play, and each landing has its own popup.
- **A booster that comes back safe has no popup and does not stop the game.**
  Before, a script's launch paused the game with one every time.
- **When a launch has several boosters** and all goes well, only the first is
  shown in full, even while it is new to the design. One with a fault always is.
- One lost without a flaw (no landing burn, too fast, no legs) falls out of the
  step that doomed it and hits the ground.

**Step 4, docking.** In `src/ui/draw/docking.rs`. The two craft close nose to
nose over the edge of the world they circle, or among the stars alone when they
circle none, and a ring of light shows them latching on.

- **Every docking flaw only costs delta-v**, so a fault never stops one. The
  craft is thrown back just before contact and has to come in again. Since the
  flaw can be on either craft, its words say which.
- **It counts for both designs**, and is routine once it is for both. One with a
  fault counts for neither.
- **Craft can dock on a surface**, which the plan had missed. There one hops
  across on its engines to stand beside the other.
- There is no popup and the game does not stop, as with a booster home safe.
- What is already docked to either craft is not drawn.

**Step 5, burns in space and payload deploy.** Burns reuse the view alongside
the rocket from step 2, over the world being left; deploys are in
`src/ui/draw/deploy.rs`. Both take 4 seconds, and are not shown once routine.

- **A burn** is shown when stages first fire on a flight after its launch. Off a
  surface the vehicle lifts away from it, and a stage dropped there is left
  standing. One that strands the flight or falls short says so.
- **A stage let go to save power** is shown as one too: it is a separation and
  can go wrong like any other.
- **A deploy** shows each thing let go: satellites unfold their panels, vehicles
  drift off, and on a surface each is let down beside the lander. A lost payload
  tumbles away. With nothing aboard to let go there is nothing to show.
- A mission's delivery is shown where the script makes it.
- **A vehicle with a dead engine is drawn at the size it was built.** The game
  empties such a stage, and its size comes from its tanks, so landings and
  dockings drew it as a speck.
- The simulated companies come out exactly as before.

**Afterwards**, three things about when flaws roll, which the scenes made plain:

- A craft flying on from orbit rolled the separation of a stage it had already
  left behind. Only what is still attached separates now.
- Deploy flaws rolled, and could cost reputation, on a craft with nothing aboard
  to deploy. They no longer do; a test mass counts as something.
- What is still under a shielded stage when it aerobrakes separated without a
  roll. It now rolls like any other separation, and is shown.

## 11. Afterwards

Not part of this plan; to take up next, and in `TODO.txt`.

- **Landers that look like landers.**

  USER: It ought to not look like a booster, long and narrow, though and I'm
  thinking about how to get these to look more like LEMs and more like Falcon
  boosters. We might want to split spacecraft into aerodynamic, streamlined,
  and vacuum only later which would affect structure mass and could change
  appearance? But lets address that after finishing the existing plan, it
  isn't a big deal and it's nice to have an animation.
