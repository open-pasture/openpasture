# Changelog

What changed in each release, for the people running it. Versions follow
[semantic versioning](https://semver.org); the collar protocol has its own versions, in
[opencollar](https://github.com/open-pasture/opencollar/tree/main/protocol).

Add a line under **Unreleased** in the pull request that makes a change people will notice.
`scripts/set-version.py` doesn't touch this file: rename Unreleased to the new version when you
cut a release (see `docs/RELEASING.md`).

## Unreleased

- Land data: draw the farm boundary and the server imports elevation, soil (United States) and three
  years of satellite greenness (anywhere) for that ground, then keeps the satellite up to date. The
  daily decision reads each paddock's slope, soils, low ground and greenness, and now the water,
  shade and other features drawn on the map. Agents ask about any shape with `describe_land`.
  Settings > Farm shows where it stands. `OPENPASTURE_LAND_DATA=off` turns it off.
- See the farm in 3D: the 3D button on the map lays the satellite photo over the farm's own
  heights, true to scale, to turn and tilt (right-drag, or two fingers). Drawing goes back to the
  flat map meanwhile. Layers adds slope, low ground, soil and greenness on any clear satellite day
  of the last three years, with a key and the value under the pointer. The paddock sheet shows the
  same land data the agent reads.
- Living grass: an estimate of the grass standing on every 10 m of the farm, every day. It grows with
  the weather and soil, is eaten where the collars were (or in the paddock on record), and follows
  each clear satellite pass and every height you measure. The satellite's infrared shows dead grass
  too, so grazing and mowing nobody wrote down still count, and woods and buildings don't. It comes with the range what really stands
  is likely in, which a measured height narrows. Layers > Grass by day plays the last 90
  days and a week ahead; the paddock sheet and the agent's daily decision read it per paddock. Feed
  budgets, strip sizes and forage figures don't use it yet. Weather comes from Open-Meteo.
- Trees and grass in 3D: every tree on and around the farm stands at its own height, bare or in leaf as
  the satellite last saw it, and the grass is as tall and as green as the day's estimate. "Eye level"
  puts you down in the grass, and Layers > Grass by day moves it all through the season. Trees come from
  Meta and the World Resources Institute's map of canopy height (anywhere), a few years old: trees felled
  for pasture since still show. A device too slow to draw them says so and shows the ground alone.
- Land: a page with everything on record about the farm or a paddock, now or on any past day: weather
  alerts, drought since 2000, rain and temperature since 1895, satellite photos and greenness, and
  records of the place (grass grown by year, deeds, crops, fires, old maps and more) once their source
  has them. New kinds of record and new sources are noticed within a day, marked New, and reach the
  agent's daily decision. Search extension guides, papers and thousands of data tools there, or ask a question and
  your decision engine looks it up. It uses Firecrawl Alexandria with your own Firecrawl key, at most 200 credits a day unless you
  change it in Settings > Land lookups. **If a Firecrawl key is already saved, lookups start by themselves
  after this update**; turn them off there.
- Agents get the same: `look_up_land`, `fetch_land`, `find_data_sources` and `query_data_source` over
  MCP and in the daily decision, and `openpasture land`, `research` and `alexandria` at a prompt.
- FEMA flood zones come with the farm's ground (United States): a map layer, a line in the paddock
  sheet, and part of what the agent reads.
- Drawing a paddock or the farm boundary now opens its sheet, with what is known about that ground.
- The herd in 3D: close up, every collared animal stands where its collar says, as cattle, sheep or goats
  in the coat of the breed on its record, and calves as small as their birthday makes them. Each wears a
  collar in the color of its state and is ringed when it needs you. It walks when its collar reports it
  somewhere else, and hovering, clicking and tapping work as on the flat map. The boundary the collars
  hold stands on its line as a curtain of light. "Eye level" now puts you down by the animals nearest the
  middle of the map. Where an animal is comes from its collar, good to a few metres; its steps between two
  reports, which way it faces and when it grazes are only drawn.
- Security: dependency updates for RustSec advisories in lettre (SMTP alert email), cookie,
  rmcp, url, parquet, zip (file imports), serde_json and curve25519-dalek (command signing).
- The herd panel says a herd is held only when its collars apply a boundary, and otherwise says
  what is missing and the next step. While a move runs, the paddock list shows the herd where its
  collars are and the next paddock as "moving here".
- Move a herd from the paddock sheet: Move herd here, or Fence herd here, with the same checks as
  drawing a boundary. Deleting a paddock asks first.
- A move waiting for your answer reads as a question with its reasons on the lock screen, and a tap
  opens the app at that very question, or says it is no longer open. One answered already isn't sent.
  Notifications no longer show the reply code meant for texts.
- The map is the home screen on the desktop: the farm fills the window, and one card over it says
  what openpasture is doing and asks what it needs. Paddocks ([) and the herd panel (]) open
  beside it. Every drawing tool is in one Draw menu that says what each is for, and each paddock
  shows its size and what is going on in it.
- A move under way shows how many animals are across, who is still walking, who was left behind and
  about how many minutes are left.
- Approving a move takes a press held for a moment, so a stray click doesn't send the herd off.
  Enter on the keyboard works as before.
- A move whose way crosses a road, a no-go zone or another hard limit says what is in the way and
  isn't offered, and the server refuses to start it whoever sends it: a person, a timer, an
  automatic move or a program. Before, it could be sent and then stop part way. The time a move
  takes shows for collars that have been reporting a while, too.
- The arrows on a running move point the way the herd is going, and the herd panel and the status
  bar always count the same animals out and near.
- Ask now: have openpasture decide without waiting for the daily call.
- Desktop: a move the safety gate holds shows why, and can be confirmed there.
- Half-screen windows keep the map full width; the sidebar and herd panel slide over it, and what
  openpasture is doing stays in view. Phones have a tab bar along the bottom.
- Larger, clearer text and bigger buttons throughout. Ctrl+K (Cmd+K on a Mac) opens search.
- Drawing takes your first click and says what to do next. Enter finishes a shape; Backspace takes
  back a corner. Paddock names no longer sit under the animals.
- Setup: each step says what to do and can go back, the farm goes where you put the pin, and a
  refused token says so.
- Settings is grouped, everyday things first, and every control says what it does. SQL is shown
  only with Builder tools on (Settings > Advanced).
- The animal page and Herd table lead with where an animal is, when it was last heard and its
  battery; collar diagnostics are folded away.
- The status bar stays "slow" until the server answers again.

## 0.2.2 (2026-10-01)

- Desktop: a workbench layout with a rail, sidebars and tabs. Things that need a person (a move
  to approve, a collar gone quiet) show as asks in place, instead of a separate alerts page.

## 0.2.1 (2026-09-30)

- Desktop: an update button at the foot of the sidebar when a new version is out.

## 0.2.0 (2026-09-30)

- Desktop: the app updates itself from GitHub releases. Updates are signed and checked before
  they install. 0.1.0 has no updater: download the DMG once more.
- A new sidebar layout and design system.
- Field-ready for one farm of 250 collars: people and roles, alerts and approvals by text with
  your own Twilio number, email, webhooks and Web Push, the morning brief, strip schedules
  staged on the collars, pre-send checks, animals and imports, reports and the welfare record,
  and a phone layout that installs over https.
- Self-hosting and texting guides.

## 0.1.0 (2026-09-26)

First release: the server with the web UI built in, the macOS app, server binaries for Linux
and macOS, and a Docker image. Collars report over HTTP and get signed boundaries back;
`collar-sim` speaks the same protocol.
