# API

The contract between the UI, the crates, and collars. JSON everywhere. Geometry is
GeoJSON, `[longitude, latitude]`, WGS 84. Times are RFC 3339 UTC. IDs are prefixed
ULIDs (`farm_…`, `pad_…`, `herd_…`, `ani_…`, `col_…`, `bnd_…`, `dec_…`; newer types name
theirs, e.g. `usr_…`, `alr_…`, `sch_…`).

Errors: HTTP status plus `{ "error": "message" }`. A failure inside the server (500) says only
`Something went wrong on the server (ref <10 characters>). The details are in the server log.`;
the full error is logged at `error` with `log_ref=<the same reference>`.

Units, factory tests, provisioning, firmware rollout and the herd network: [`api/fleet.md`](api/fleet.md).

`/api/*` and `/mcp` need `Authorization: Bearer <token>`, wherever the request comes from:
the app token (`openpasture token`; no read shows it, the owner reveals it on purpose), an owner
session (`opo_…`, see "Owner sign-in"), a person's own token (`opu_…`, see "People, roles and
sign-in"), or a brain run's token on `/mcp?scope=brain`. Being on this machine grants nothing: a
reverse proxy on it (nginx's default `proxy_pass`) makes every internet request look local. The
owner on this machine signs in with a one-time code instead (the desktop app's launch, the URL
`openpasture serve` prints). A token in the query string (`?token=`) counts only on `/api/live`
(which also takes it as a `Sec-WebSocket-Protocol` value) and `/mcp`; elsewhere it would end up in
access logs. A peer that sends 30 wrong tokens in a minute gets 429 (`Retry-After: 60`) until the
minute is up. Debug builds also allow CORS from the Vite dev server (`http://localhost:5173`,
`http://127.0.0.1:5173`); it still needs a token. `/collar/v1/*` uses collar keys, `/v1/*`
hosted keys (`oph_…`) and `/hooks/twilio/*` Twilio's signature, never the app token.

## Farm (op-core)

| Method | Path | Body / query | Returns |
| --- | --- | --- | --- |
| GET | `/api/state` | | `{ farm: Farm \| null, herds: Herd[], paddocks: Paddock[], settings: Settings }` |
| GET | `/api/farm` | | `Farm` (404 before there is one) |
| POST | `/api/farm` | `{ name, center: [lon, lat], timezone? }` | 201 `Farm` (409 once there is one) |
| PATCH | `/api/farm` | partial `Farm` | `Farm` |
| GET POST | `/api/paddocks` | `{ name, geometry: Polygon }` | `Paddock[]` / `Paddock` |
| GET PATCH DELETE | `/api/paddocks/:id` | partial | `Paddock` / 204 |
| GET POST | `/api/herds` | `{ name, species, count, paddock_id? }` | `Herd[]` / `Herd` |
| GET PATCH DELETE | `/api/herds/:id` | partial (incl. `autonomy`) | `Herd` / 204 |
| GET POST | `/api/animals` | `{ tag, name?, herd_id, collar_id? }` | `Animal[]` / `Animal` |
| GET PATCH DELETE | `/api/animals/:id` | partial (not `removed_at`/`removed_reason`) | `Animal` / 204 |
| GET PUT | `/api/settings` | partial `Settings` | `Settings` |
| GET | `/api/secrets` | | `{ name, set: bool }[]` (never values) |
| PUT DELETE | `/api/secrets/:name` | `{ value }` | 204 |

```ts
Farm     { id, name, timezone, center: [lon, lat], created_at }
Paddock  { id, name, geometry: Polygon, area_ha, status: "resting"|"grazing"|"planned", notes?, grazed_until?, created_at,
           props?: { fsa_farm?, fsa_tract?, fsa_field?, … } }
Herd     { id, name, species: "cattle"|"sheep"|"goats", count, paddock_id?, autonomy: "propose"|"timer"|"auto", timer_minutes, created_at }
Animal   { id, tag, name?, herd_id, collar_id?, eid? /* 15 digits */, breed?, sex?: "female"|"male"|"castrated",
           born?: "YYYY-MM-DD", notes?, removed_at?, removed_reason?: "sold"|"died"|"culled"|"moved_off" }
Settings { brain: { id: BrainId, model?: string }, decision_time: "HH:MM",
           server: { bind: string, port: number, public_url?: string, app_token: string },
           units: "metric"|"imperial" }
BrainId  = "codex"|"claude"|"anthropic"|"openai"|"compatible"|"hosted"|"heuristic"
```

Secret names: `anthropic_api_key`, `openai_api_key`, `compatible_api_key`,
`compatible_base_url`, `hosted_api_key`, `hosted_url` (optional, default
`https://api.openpasture.dev`), `firecrawl_api_key` (the farm's key to Firecrawl Alexandria, see "Alexandria"), `twilio_account_sid`,
`twilio_auth_token`, `smtp_password`, `webhook_secret` (see Texting) and `vapid_private_key` (Web
Push). Any lowercase name may be stored; these are the ones the server reads.

The farm's `timezone` comes from its `center` (offline lookup, `tzf-rs`) on create and
whenever a PATCH moves the centre; a body `timezone` is used only where the location has no zone.

`PUT /api/settings` is a JSON merge patch: `null` clears an optional field (e.g.
`{ "brain": { "id": "heuristic", "model": null } }`). Concurrent updates each merge into the
latest stored settings (one write transaction), so none is lost. A herd created in a resting
paddock marks that paddock `grazing`.

Autonomy follows the website's switch: `propose` waits for approval, `timer` applies after
`timer_minutes` unless the farmer stops it, `auto` applies at once. Changing a herd's
`autonomy` (or `timer_minutes` while on timer) also moves its open proposed MOVE: timer sets
`apply_at = now + timer_minutes`, auto sends it at once, propose clears `apply_at`.

**Paddock areas stored before op-geo measured rings whichever way they wind** (a clockwise
outer ring, or a hole wound like its outer ring) are measured again from their geometry when
the data dir opens, in `paddocks` and in the geometry history reports use. Rows that are
right are left alone.

## Identity, people, shared records (op-core)

| Method | Path | Returns |
| --- | --- | --- |
| GET | `/api/me` | `{ role, via, user?: { id, name, phone?, phone_verified?: bool, email? } }` |

```ts
Role     = "viewer"|"hand"|"manager"|"owner"          // ordered
Via      = "local"|"app_token"|"user_token"|"brain"|"text"|"system"|"anonymous"
Actor    { via: Via, user_id?, name? }                 // who did something, stored on records
User     { id /* usr_… */, name, role: Role, phone? /* E.164 */, phone_verified_at?, email?, created_at, disabled_at? }
Severity = "info"|"warning"|"critical"
Finding  { code, severity: Severity, text, geometry?: GeoJSON, targets?: [kind, id][] }
Alert    { id /* alr_… */, kind, key, severity, status: "open"|"acked"|"resolved", herd_id?, title, body?,
           at?: [lon, lat], targets: [kind, id][], data, opened_at, updated_at, acked_at?, acked_by?: Actor,
           resolved_at?, resolved_by?: Actor, rolled_into? }
MessageLog { id /* ntf_… */, direction: "out"|"in", channel: "sms"|"whatsapp"|"email"|"webhook"|"relay"|"push",
           address, user_id?, kind: "alert"|"brief"|"reply"|"test"|"verify"|"inbound", text, subject?,
           status: "queued"|"sending"|"sent"|"delivered"|"failed"|"received"|"ignored", error?,
           alert_id?, decision_id?, provider_id?, attempts, created_at, updated_at }
MapFeature { id /* fea_… */, kind: "exclusion"|"no_go"|"water"|"gate"|"shade"|"hazard"|"road"|"neighbour_line"|"farm_boundary",
           name?, geometry: Point|LineString|Polygon, paddock_id? /* none = farm-wide */, notes?, props,
           active_from?, active_until?, created_at, updated_at }
```

Every request carries an identity. The app token and an owner session are the owner
(`via: "app_token"` / `"local"`, signed in on this machine); a brain token on `/mcp?scope=brain` is the brain (a viewer that
lists and calls only its tools); `/collar/v1`, `/v1/*` and `/hooks/*` authenticate themselves.
`/hooks/*` paths that don't exist are JSON 404s. A handler that needs a role answers 401 without
credentials and 403 `{"error": "Your role can't do this."}` when the role is too low.

People (`users`) need no sign-in: someone who only texts is a user with a phone. Phones are stored
as E.164 (10 digits are a US number); changing a phone clears its verification. `users`,
`messages` and the other tables holding phone numbers are never readable through `/api/sql` or
export.

Map features: an exclusion or a no-go zone is one polygon ring; water, shade and hazards are a
point or a polygon (a hazard point needs `props.radius_m`; `props.hard: true` makes one no
boundary may take in); a gate is a point; roads and neighbour lines are lines; there is at most
one farm boundary (409). A feature is active from `active_from` (inclusive) to `active_until`
(exclusive); either may be absent; a no-go zone has neither (400): it is permanent. Exclusions
become boundary holes on sends whose activation time falls in their window, and no-go zones on
every send; the rest are checked before a send, and the safety gate refuses the hard findings
(see "Safety gate").

Numbers people read (reports, texts, the brief) go through the farm's `settings.units`: metric
(ha, m, cm, kg, m²/hd, AU/ha) or imperial (ac, ft, in, lb, ft²/hd, AU/ac), rounded the same in
op-core and the UI: area one decimal (two below 0.1, none from 1,000), lengths whole (nearest 10
from 100), heights whole, mass and area per head three significant figures, density one decimal,
"," between thousands. The API is always SI.

Pasture history (`/api/analytics/pasture`) reads daily dwell from `paddock_days`: the rollup's own
days plus imported position history.

## People, roles and sign-in (op-core, op-server)

| Method | Path | Body / query | Returns |
| --- | --- | --- | --- |
| GET | `/api/users` | | `Person[]`, enabled first, by name |
| POST | `/api/users` | `{ name, role, phone?, email? }` | 201 `Person` (no sign-in); 409 phone or email taken |
| GET | `/api/users/:id` | | `Person` / 404 |
| PATCH | `/api/users/:id` | `{ name?, role?, phone?, email?, disabled? }` (`null` clears phone, email) | `Person`; a new phone clears its verification; `disabled: true` also revokes every token and open link |
| DELETE | `/api/users/:id` | | 204 / 404; their tokens and links go too, records keep the name they stored |
| POST | `/api/users/:id/revoke` | | `Person`: every token revoked, open link dropped, every push subscription of theirs removed (no browser of theirs gets alerts) |
| GET | `/api/invites` | | `Invite[]` open (not accepted, not expired), newest first |
| POST | `/api/invites` | `{ user_id }` or `{ name, role, phone?, email? }` (adds the person now) | 201 `Invite & { code, url }`; `code` and `url` are shown once; replaces the person's open link |
| DELETE | `/api/invites/:id` | | 204 / 404 (open links only) |
| POST | `/api/invites/accept` | `{ code, label? }`, no token needed | `{ token, user: User }`; `token` (`opu_` + 64 hex) is shown once. 404 unknown or dropped link, 410 used, expired or person disabled, 429 after 5 tries a minute from one peer |
| GET | `/api/tokens` | | `TokenInfo[]` not revoked, newest first |
| DELETE | `/api/tokens/:id` | | 204 / 404; that browser gets 401 on its next request |
| PATCH | `/api/me/profile` | `{ name?, phone?, email? }` | `User` (your own; 404 when you aren't in People; role can't be changed here) |
| GET | `/api/me/tokens` | | your own `TokenInfo[]` |
| DELETE | `/api/me/tokens/:id` | | 204 / 404 |
| POST | `/api/me/signout` | | 204: revokes the token this request came with (400 without one) and removes the push subscriptions made under it (revoking a token in `/api/me/tokens` or `/api/tokens` does the same); the app also unsubscribes the browser and forgets its offline copy |

```ts
Person    = User & { tokens: number /* browsers signed in */, last_used?, invite_until? /* open link expires */ }
Invite    { id /* inv_… */, user_id, name, role: Role, phone?, email?, created_by?: Actor, created_at, expires_at, accepted_at? }
TokenInfo { id /* tok_… */, user_id, label, created_at, last_used?, revoked_at? }
```

**Sign-in.** No passwords. Adding a person gives them no sign-in: someone who only texts is a
person with a phone. A sign-in link is `{base_url}/#/join/<code>` (a 128-bit code in hex, valid
7 days, accepted once; the code rides in the URL fragment, which browsers don't send). Accepting
it returns a person token (`opu_…`) that the browser keeps and sends as
`Authorization: Bearer opu_…` (or `?token=` on the WebSocket and MCP), everywhere the app token
works. A token unused for 30 days, or 180 days old, stops working (401): a new link signs in
again. A
person may have several tokens (one per browser); a new link for the same person signs in another
browser. Codes and tokens are stored as sha256 only. Tokens resolve through a 30 s cache;
revoking a token or a person's sign-in, or changing, disabling or removing a person, applies to
the next request. `last_used` is written at most once a minute. A revoked, expired or unknown
person token is 401, from this machine too. The app token and an owner session are the owner;
when the owner added themselves to People (as an owner), they act as the first enabled owner
person (`/api/me` shows it, records name them).

**Roles** (`viewer < hand < manager < owner`), checked for every `/api` request before the route.
Every route is listed (`op-server/src/policy.rs`) with the lowest role that may use it; a route on
no list is the owner's alone, and a test that reads every crate's routes fails until it is listed.

- viewer: the reads (`GET`/`HEAD`) except the ones below; `/api/live`; MCP read tools but `run_sql`.
  Every role may also use `/api/me` and `/api/me/*` and `POST`/`DELETE /api/push/subscriptions*`.
- hand: a viewer plus `POST /api/alerts/:id/ack`, `POST /api/alerts/:id/resolve`,
  `PUT /api/alerts/prefs/me`, `POST /api/herds/:id/move/stop`, `POST /api/collars/:id/escape/stop`,
  `POST /api/collars/:id/park`, `POST /api/collars/:id/unpark`, `POST /api/fleet/:id/fit-checks`,
  `POST /api/fleet/fit-checks`, `POST /api/paddocks/:id/heights`, `POST /api/feed-log`,
  `POST /api/herds/:id/check`; MCP read tools plus `ack_alert`, `resolve_alert`.
- manager: the writes listed for managers (everything that isn't a hand's or the owner's);
  `GET /api/messages` and `GET /api/alerts/prefs` are managers' reads; all MCP tools.
- owner: also `PUT /api/settings`, `POST /api/settings/app-token/*`, `/api/secrets*`,
  `/api/users*`, `/api/invites*` (except `accept`, which needs no sign-in), `/api/tokens*`,
  `/api/brains/hosted/keys*`, `/api/notify/*`, `/api/texting*`, `PUT /api/push/settings`,
  `POST /api/collars/:id/rekey`.

A role too low is 403 `{"error": "Your role can't do this."}`. No read sends the app token:
`GET /api/settings`, `GET /api/state` and `PUT /api/settings` carry `server.app_token: ""` for
everyone, the owner included, and a `PUT` can't change it. `POST /api/sql` is a manager's, and so is
MCP `run_sql` (a brain run keeps it under its own token). MCP lists and calls tools as the caller:
a viewer or hand never sees `propose_boundary` or `run_sql`, and calling one answers "Unknown tool".

### Owner sign-in (op-server)

| Method | Path | Body | Returns |
| --- | --- | --- | --- |
| POST | `/api/session` | `{ code }`, no token needed (5 tries a minute per peer) | 201 `{ token }` (`opo_` + 64 hex, shown once); 401 used, expired or unknown code |
| DELETE | `/api/session` | | 204: signs this owner session out (400 for any other token) |
| POST | `/api/settings/app-token/reveal` | | `{ app_token }` (owner) |
| POST | `/api/settings/app-token/rotate` | | `{ app_token }`: a new one; the old one stops working at once (owner) |

The owner on this machine signs in with a one-time code: 128 bits in hex, good once within 10
minutes, stored as a hash. The desktop app opens its window on `{url}/#/signin/<code>`;
`openpasture serve` prints such a URL when it starts, and `openpasture sign-in` prints another for
the running server (it writes the code into the data dir's database, so only someone who can write
there can sign in). The app trades the code at `POST /api/session` for an owner session, kept as a
hash in `owner_sessions`, `via: "local"` on records; one unused for 30 days, or 180 days old, stops
working.

**Who answered.** `POST /api/decisions/:id/respond` records the caller:
`inputs.farmer_response.by = Actor` (e.g. `{ via: "user_token", user_id, name: "Ana" }`, or
`{ via: "local" }` for the owner on this machine without a person), and the activity events the
answer causes (`decision.approved`, `decision.rejected`, `decision.applied`) carry the name in
`payload.by` ("owner" for the app token or a local request without a person). A proposal made
through MCP `propose_boundary` keeps its caller as `inputs.by`.

## Collars and boundaries (op-ingest)

| Method | Path | Body / query | Returns |
| --- | --- | --- | --- |
| GET | `/api/collars` | `?herd_id` | `Collar[]` |
| POST | `/api/collars` | `{ name?, herd_id, simulated? }` | `{ collar: Collar, key: string, endpoint?: string, no_endpoint?: string, public_key: string }` (key shown once; `endpoint` is the collar address + `/collar/v1`, absent until one is set, with `no_endpoint` saying why) |
| GET PATCH DELETE | `/api/collars/:id` | `{ name?, herd_id?, animal_id? }` (only these columns are written; `fw`, `caps`, `outside_since`, `parked_*` come from the collar and other routes) | `Collar` / 204 |
| GET | `/api/herds/:id/boundary` | | `BoundaryStatus` |
| POST | `/api/herds/:id/boundary` | `{ geometry: Polygon, warn_m?, hysteresis_m?, effective_at? }` | 201 `Move` (records a farmer decision and starts a move; see Moves) |
| GET | `/api/positions` | `?herd_id` | `Position[]` latest per collar |

```ts
Collar   { id, name, herd_id, animal_id?, last_seen?, battery? /* 0-1 */,
           boundary_version?, state: "inside"|"warning"|"outside"|"unknown", last_fix?: Fix,
           fw?, caps?: string[], outside_since?, parked_at?, parked_reason?: "charging"|"shelf"|"repair",
           simulated?: true /* run by the simulator: linked so, or reported the `sim` cap; never cleared */ }
Fix      { at, point: [lon, lat], accuracy_m, sats, cn0?, ttf_s? }
Position { collar_id, animal_id?, fix: Fix, state }
Boundary { id, herd_id, version, geometry: Polygon, warn_m, hysteresis_m, effective_at?,
           decision_id, created_at, collar_id? /* one collar's own, see Escapes */ }
BoundaryStatus { active?: Boundary, pending?: Boundary, proposed?: { decision_id, geometry },
           acks: { collar_id, version, status: "received"|"applied"|"rejected", reason?, at }[],
           move?: Move, escapes?: Escape[], staged?: Boundary[], slots?: SlotCount[] }
SlotCount { version, effective_at?, applied, stored, rejected, collars }
```

Boundary versions come from one sequence shared by every herd (herd A may hold v1, v3, v4 and
herd B v2); `active`/`pending` are still per herd. A collar moved to another herd starts over
(`boundary_version` cleared, state `unknown`). It still holds its old herd's versions, applied
and staged, and asks only for versions above the highest; so when any of the new herd's
boundaries sits at or below what it holds (applied or staged), or what it holds isn't known, it
is handed copies of the new herd's boundary in effect and of each staged one, its own
(`collar_id` + `copy_of`, new versions): the copy in effect drops the old herd's strips, and the
rest of the new herd downloads nothing.
`POST /api/herds/:id/boundary` writes the farmer decision, the move and its first boundary
together, then supersedes the herd's open proposals and moves the herd to the paddock under the
target. A target over several paddocks moves the herd on the record only when another paddock holds
more of it than the one the herd is in (half each, as for P1 + P2, leaves the herd grazing P1: its
stay goes on and P1 doesn't rest); an applied brain MOVE with a boundary does the same.

Collar state and `last_fix` only move with fixes newer than the current `last_fix`; late or
backfilled fixes are stored but don't move the collar or send `fix` events.

`outside_since` is the time of the first fix outside after the last one inside (as escapes count
it), cleared once a newer fix is back in (inside or warning) or the fence goes away. A parked
collar (`parked_at` set) still reports: its battery, health and `last_seen` are kept, but its
fixes and cues are not stored and it gets no fence or escape work. Each ack also updates
`collar_boundary_state` (the collar's highest acked version and that version's latest status),
so nothing scans `acks` for it.

### Moves: target and sweep

The farmer (or an approved decision) sets a **target**. The collars enforce the **active**
boundary. The server never sends an active boundary that leaves an animal outside it.

- If every tracked animal is already inside the target by at least `warn_m + 2` m, the target
  is sent as the active boundary directly and the move is `done` at once.
- Otherwise the server runs a **sweep**. Each step is an active boundary that contains every
  animal still in the sweep and the target, clipped to the old active boundary ∪ the target. Its
  back edge follows the back of the herd: a wedge behind every animal (45°, the animal
  `0.7 × warn_m` from both sides), and the edge is the rearmost of them, so every animal at the
  back of the herd is in its warning zone at once and the cue pushes it on toward the target,
  while one animal lagging behind holds back only its own stretch of the edge. Sides tighten
  around the herd as it bunches. The next step goes out once the herd's back line (where nine in
  ten of its animals are ahead of it) has moved up `0.1 × warn_m`, or the edge would move up that
  much on the animals it cues, and at most one step every 25 s. The last step is the target
  itself.
- An animal whose fixes show it not moving up for 5 minutes becomes a **straggler**. It's dropped
  from the sweep (the next step may leave it outside, and it is never cued there; see the collar
  rule) and listed on the move for the farmer.
- A sweep only moves on what the collars say. While half or more of the collars with the herd
  (heard in the day before the move started, not parked) have sent no fix for 10 minutes (the
  farm's link or the cell is down), it holds, from its first step on: no step, no target, nobody
  dropped. It goes on 2 minutes after the silence ends (collars come back one report at a time),
  with the straggler clocks started over. A move started then sends nothing until they report
  (`step` 0), and its first step keeps a future `effective_at`. Fewer silent collars hold the
  sweep where they were last fixed (it never steps past an animal it can't see) and are never
  taken as stuck; one silent for 15 minutes outside such a hold is taken as gone (a flat battery,
  a lost collar), listed as a straggler, and the sweep goes on without it.
- A new target replaces the running move. Stop keeps the current active boundary and ends the move.

Details. "Tracked" animals are collars in the herd with a fix from the last 10 minutes. Where an
animal is: its fixes of the last 12 s before its newest that agree with it (within twice their
accuracy), averaged by `1 / accuracy²` (one fix wanders by metres), or its newest fix when that is further
back along the sweep (an animal walking back is behind its average, and its collar judges the fence
from its newest fix); the edge behind it leaves
extra room of half that average's spread plus 0.05 m per second since the fix, at most 0.5 m, so
it stays in its warning zone. The edge uses at most half the corners the herd's collars hold (64
of V0's 128; a herd with legacy collars plans for their 64 corners, 32 for the edge); past that its
smallest bumps are straightened, which only moves it back. A step goes out only if every animal
keeps its room (half its warning zone less a quarter metre, or what it had) in the fence each of
the herd's collars gets, after exclusions and the fit to that collar; else it is planned again with
fewer corners, and after four tries nothing is sent that pass. The sweep
direction (herd centroid toward target centroid) is fixed for the whole move; when the herd
surrounds the target (its centroid is about on the target), the steps close in from every side
instead (the hull of the herd, buffered by `0.6 × warn_m`). The last step is sent when every
animal in the sweep is inside the target by 1.5 m (with the sweep's own edge behind them, nobody
needs a back line past the target's rear first). `remaining_m` is from the back line (nine in
ten ahead) to the target's rear edge. Only animals holding the sweep up (the few within a stride, 0.1 ×
`warn_m`, of the rearmost animal, or those not held by the next step) run the 5-minute straggler clock, timed by their own fixes
(silence never counts as being stuck); moving up 1 m restarts it, and so does every step. Parked collars aren't tracked. Animals already outside the active boundary when a move
starts are listed as stragglers at once. When the old active boundary and the target don't touch
(paddocks drawn with a gap), the first step spans the convex hull of both, so the herd has a way
across. Every step is a new boundary version under the move's decision (`decision_id`), signed
with `herd_id` like any other. A move started with a future `effective_at` stages its first
boundary; the sweep waits while a staged boundary is pending. Sweeping moves carry on after a
restart. Stop answers 409 when no move is running.

| Method | Path | Body | Returns |
| --- | --- | --- | --- |
| POST | `/api/herds/:id/boundary` | as above; the geometry is the **target** | `Move` |
| POST | `/api/herds/:id/move/stop` | | `Move` (409 when none is running) |

```ts
Move { id, herd_id, decision_id, target: Polygon, status: "sweeping"|"done"|"stopped",
       step: number, remaining_m: number /* back line to target */, stragglers: string[] /* collar ids */,
       started_at, updated_at }
BoundaryStatus.move?: Move   // the running move, or the last one for 10 min after it ends
Event { type: "move", move: Move }   // on start, each step, each new straggler, done, stopped
```

Decisions: approving (or auto/timer applying) a MOVE starts a move with the decision's geometry as
the target, through the same path.

### Escapes: one animal's own boundary

An animal that stays outside its herd's active boundary gets a boundary of its own, so it can be
cued back without opening the paddock for the rest of the herd to follow it out.

- A collar whose state has been `outside` for 60 s (its own outside tone stops after 10 s) with a
  fix from the last 10 minutes starts an **escape**. Its collar is sent the herd's active
  boundary joined to a pen around the animal: the sweep planner's step for that one animal with
  the herd's boundary as the target. The animal sits in the pen's warning band at the back, so
  it is cued toward the herd; the pen reaches no further out than the animal.
- A pen keeps out the exclusions in effect that its own ground would take in (cut or made holes,
  as on any herd boundary). When that leaves the animal, or most of the herd's boundary, out of
  it (a creek between them), no pen goes. Nor does one for an animal off the herd's own ground
  (its paddock, or ground it was fenced to in the last day) and more than 100 m outside its
  boundary: it went far, or its collar was moved to a herd across the farm. Such an animal stays
  outside, uncued, and the farmer sees it (the `outside` alert); a later pen is tried as its
  fixes come in.
- The pen closes in behind the animal like a sweep step: at most every 25 s, and only once the
  animal is `max(2 m, 0.3 × warn_m)` further along. It never gives up on its own; an animal that
  doesn't move stays held where it is.
- When the herd's boundary changes (a sweep step, a new target), the pen is rebuilt against it at
  once. An animal that gets out of its pen too gets a new pen where it is.
- It is **back** when the planner would send the target itself (inside the herd's boundary by
  `warn_m + 2` m, or past its near edge and 1.5 m in). Its collar then gets a copy of the herd's
  boundary with a new version (a collar never goes back to an older version); the copy carries
  the herd version it copies, and its ack is reported with that version in
  `BoundaryStatus.acks`. Herd boundaries staged at that moment are stored again above the copy.
- The farmer can **let it go**: the collar gets the herd's boundary, which leaves the animal
  outside and so uncued. It isn't given another escape until it has had a fix inside.
- The rest of the herd never sees a pen. A move's sweep leaves escaped animals out of its
  positions. Pens are boundary versions like any other, under the decision the herd is on, with
  `collar_id` set; `active`/`pending` only ever show the herd's.

A collar out on an escape is served only its own boundary on `/collar/v1/boundary`, and
`latest_version` in its report replies is its own. Its fixes keep their state against the herd's
boundary: `outside` means outside where the herd should be.

| Method | Path | Body | Returns |
| --- | --- | --- | --- |
| POST | `/api/collars/:id/escape/stop` | | `Escape` (409 when none is open) |

```ts
Escape { id, herd_id, collar_id, status: "returning"|"back"|"stopped",
         geometry?: Polygon /* the collar's own boundary now */, version?, step: number,
         remaining_m: number /* pen's back line to the herd's boundary */, started_at, updated_at, ended_at? }
BoundaryStatus.escapes?: Escape[]   // open ones, and those ended in the last 10 min
Event { type: "escape", escape: Escape }   // on start, each step, back, stopped
```

### Collar rule: only cue a crossing

A collar cues only when the animal goes from inside (or warning) to outside under the boundary
it holds. After boot or a new boundary the fence is unarmed; the first fix anywhere inside the
polygon (warning zone included) arms it, so sweep steps cue the rearmost animals at once. If a
new boundary leaves the animal outside it stays silent (state `outside`, no cue). Once the
collar has seen the animal outside, only a fix clear of the warning zone re-arms it, so an
animal walking back in isn't cued on its way. A crossing plays the outside tone (10 s limit)
and disarms. This is in the firmware
(`cue.c`), `op-geo`'s cue port, and `collar-sim`.

### Device endpoints (collars)

Per `../opencollar/protocol/README.md`. HTTP + JSON for V0. `Authorization: Bearer <collar key>`.

| Method | Path | Body | Returns |
| --- | --- | --- | --- |
| POST | `/collar/v1/report` | position report (`collar_id`, `boundary_version`, `fixes`, `cues`, `battery`, optional `health`) | `{ latest_version }` |
| GET | `/collar/v1/boundary?have=N` | | 204 if N is current, else the boundary command plus `sig` |
| POST | `/collar/v1/ack` | `{ command_id, version, status, reason?, at }` | 204 |

Reports are idempotent: a report sent again (the reply was lost and the collar retried) stores
nothing new and announces nothing. A fix is one per collar per instant (`(collar_id, at)` to the
millisecond), a cue one per collar, instant and kind (`warn` and `outside` at the same instant are
two cues), an episode one per collar and start. A record that carries the collar's own sequence
number (`seq`, protocol v2) is also one per `(collar_id, seq)`; `seq` must never repeat for a
collar. `health` keeps one row per report received, its `fixes` and `cues` counting only the ones
that report added.

`sig` is an Ed25519 signature (base64) over the command's canonical JSON without `sig`.
The server's key pair lives in the data directory; the public key is given at link time.
The command carries `herd_id` (signed with the rest); a collar rejects a command for a herd
other than its own. Commands without `herd_id` (older servers) are accepted.

**Wire log.** The server keeps each collar's last 64 messages on `/collar/v1` in memory (not on
disk, gone on restart), so a real collar can be debugged without `sqlite3`: what it sent, what it
got back, and the reason when a report or ack was refused.

| Method | Path | Query | Returns |
| --- | --- | --- | --- |
| GET | `/api/collars/:id/wire` | `limit` (1–64, default 64) | `{ collar_id, entries: WireEntry[] }`, oldest first (managers and up; 404 for an unknown collar) |

```ts
WireEntry { at, dir: "in"|"out",                       // in: collar → server
            route: "report"|"boundary"|"ack"|"config", // config: the one on a report reply
            status?,                                   // HTTP status, on out entries
            bytes, body, truncated?,                   // body (a download's query) cut to 512 bytes
            note?,                                     // "60 fixes, 2 cues, 0 episodes, enforcing v4", "has v3",
                                                       // "v4 bnd_…", "nothing newer", "latest v4", "config v2",
                                                       // "v4 applied", or the error the collar was given
            ms? }                                      // time the server took, on out entries
```

Only requests with a known collar key are kept (a wrong key can't fill the log). Fields named
`key`, `k`, `token`, `app_token`, `secret` or `password` are replaced with `[redacted]`. Each
entry also goes out live as `collar_wire { collar_id, entry }` to managers and up. At most 4,096
collars are kept (the quietest goes first), about 40 KB each at most.
`collar-bridge` (`tools/collar-bridge`) drives these routes for a collar on USB serial.

## Protocol v1 on the server (op-ingest)

The collar protocol v1 (holes, slots, collar-scoped boundaries, cue kinds, episodes, signed
configs) as the server speaks it. Firmware 0.1 collars (no `caps`) keep working: every new field
is optional, and they get what they can hold. The protocol itself, v2 (draft) and what any server
must do are in `../opencollar/protocol/` (`README.md`, `v2/`, `v2/server.md`); this section is
openpasture's side.

Uplink values are lenient: a cue kind, episode outcome or slot status the server doesn't know is
stored as sent (an unknown slot status reads as `received`), and an ack with an unknown status is
answered 204 and not stored, so a newer collar's report is never refused for one new word.

| Method | Path | Body / query | Returns |
| --- | --- | --- | --- |
| GET | `/api/herds/:id/slots` | | `HerdSlots` |
| GET | `/api/collars/:id/slots` | | `CollarSlots` |
| GET PUT | `/api/collars/config` | `CollarsConfig` (each 10-3600) | `CollarsConfig` (PUT gives every collar that takes configs a new version) |
| POST | `/collar/v1/report` | position report, see below | `{ latest_version, config?: ConfigCommand }` |
| GET | `/collar/v1/boundary?have=&free=&free_bytes=` | | 204, or the boundary command for this collar |
| POST | `/collar/v1/ack` | `{ command_id, version, status, reason?, code?, at }` | 204 |

```ts
CollarLimits { outer, holes, hole_vertices, total, slots, slot_bytes }   // LEGACY 64/0/0/64/2/0, V0 128/16/32/384/16/24576, V1 … 32/262144
HeldSlot     { version, copy_of? /* herd version it copies */, status: "applied"|"received"|"rejected", effective_at?, reported_at, code? }
CollarSlots  { collar_id, fw?, caps?: string[], limits: CollarLimits, slots: HeldSlot[],
               config?: { version, herd_id?, endpoint?, report_s, poll_s, fast_report_s?, fast_poll_s?, fast_until?, refused?: true },
               parked?: true, escaped?: true }
HerdSlots    { counts: SlotCount[] /* the herd's active and staged versions */, collars: CollarSlots[] }
CollarsConfig { report_s: 60, poll_s: 60, fast_report_s: 10, fast_poll_s: 10 }   // setting `collars.config`
BoundaryStatus.staged: Boundary[]   // every staged version still alive, version order
BoundaryStatus.slots: SlotCount[]   // per active/staged version: applied, stored, rejected of `collars`
BoundaryStatus.acks[].code?         // the reject code of a collar's latest ack
```

**Every herd boundary is prepared** before it is stored (farmer draw, applied decision, each
sweep step, schedule stage): the shape is validated and fitted to the strictest limits
among the herd's collars that hold holes (V0 when none report caps). Outer rings only shrink and
holes only grow. An invalid shape is 400 with a sentence, e.g. "Holes need 13 m between them and
from the edge." (gap `2·warn_m + 2 m` plus 0.5 m server slack, in the farm's units). A shape
with nowhere at least `warn_m + hysteresis_m` from every edge and hole (narrower than two warning
zones) is 400 too, "Nowhere in it is clear of the warning zone. Make it at least 22 m across.":
every animal in it would be cued whatever it did. Missing
`warn_m`/`hysteresis_m` default to 5 m and 1 m (a training herd's `warn_m` while training is on,
so schedule strips are checked at the margins they go out with). Holes are allowed: `POST /api/herds/:id/boundary`
takes a Polygon with inner rings. Sweep steps carry the target's holes, and holes of the previous
boundary that still lie whole inside the step with the gap.

**Downloads are per collar.** The command for a collar is fitted to its caps and limits: `holes`,
`collar_id` and `cue_mode` only when in its caps. A collar with no caps (firmware 0.1) gets the
outer ring fitted to 64 vertices and no holes; the server-side fence for that collar uses the same
ring, so `state` matches what the collar enforces. Selection: its boundary set (the herd's,
with its own copies after an escape; only its pen while out on one) split at now by the
activation rule (the highest version whose `effective_at`, or receipt, has passed is in effect; a
staged version is dead once a higher one takes effect at or before it); versions it refused for
good are dropped (every code except `slots_full`, and a rejection without a code; `wrong_herd`
and `bad_sig` refusals made before the collar's current config last went out are offered again
once it reports holding that config, since it has then checked the server's signature and knows
its herd); then the
version in effect if newer than `have`, else the lowest staged one above `have` when `free` > 0
and its record (`192 + 8 × vertices` bytes) fits `free_bytes`. A collar that sends no `free`
(firmware 0.1) has its slots less what its acks say it holds. `latest_version` in report replies is
the highest version of that set it hasn't refused.

**Out of step.** When a report's `slots` show a collar can't get some version of its set the
usual way (one it doesn't hold, hasn't refused, sits at or below the highest it holds: its record
of the boundary in effect was lost, it holds another herd's versions), it is handed copies of its
herd's boundary in effect and of each staged one, as after an escape, and `latest_version` names
them. The server-side fence starts from `unknown` when the herd's boundary took effect after the
collar's last report, as the collar rearms on a new boundary.

**Reports** may carry `device { fw, caps, limits, config_version, config_reject, device_class }` (stored
on the collar: `fw` and `caps` show on `Collar`, limits in `CollarSlots`; `sim` in `caps` marks the
collar `simulated` for good; `device_class` (`node`, `anchor`, `direct`) is its role in the herd
network view, sent by the simulator until protocol v2), `slots` (the complete
list; replaces the collar's applied/received rows), `episodes` (stored once per collar and start),
cue `kind`/`ring`/`dur_ms`/`boundary_version`, fix `hdop`/`boundary_version`, and health
`fix_attempts`, `fix_ok`, `cell { rsrp_dbm, rsrq_db, snr_db, mode, band, cell_id, tac }`,
`still_s`, `tilt_deg`, `temp_c`, `battery_v`, `charging`, `uptime_s`, `reset`. Cues without a kind
(firmware 0.1) are stored with `kind` NULL; the live `cue` event carries `outside` when
`margin_m` < 0, else `warn`. Acks store `code` on the ack and in `collar_boundary_state`; between
reports (and for firmware 0.1) acks keep the collar's slot rows: `applied` drops every lower
version, as the collar does.

**Configs**: each collar with the `config` cap has one signed `ConfigCommand` (`cfg_…`,
version per collar). It gets a new version when its herd changes (at once on the PATCH), when
the collar address changes (`server.collar_url`, the `endpoint`; never this machine's own URL, and
absent until a collar address is set; seen on the collar's next report), when a move starts for its herd or an escape for it (a fast window: `fast_until` = the
estimated end, at 4 m/min of `remaining_m` kept between 5 and 30 min, plus 10 min; extended while
the move runs once under 5 min is left; never cut short), and when `collars.config` changes. A
report whose `device.config_version` is lower (or absent) gets it in the reply; a version the
collar refused (`config_reject`) isn't sent again, and one above the server's (a restored
database) is overtaken by a new version.

**Escapes** keep the herd boundary's holes in the pen, open a fast window for the collar, use
`outside_since`, and end with copies for that collar alone: the herd's active boundary and each
staged one (`collar_id` + `copy_of`, same `effective_at`), so the rest of the herd downloads
nothing. The activation watcher announces a staged boundary only if it is in effect when its time
comes.

Tables: `collar_slots(collar_id, version, status, effective_at, reported_at, code)`,
`episodes(id epi_…, collar_id, herd_id, animal_id, start_t, end_t, start_at, end_at,
boundary_version, ring, cues, max_level, min_margin_m, outcome)`, `collar_config(collar_id,
version, body, updated_at, reject_version, reject_code, sent_at)`; boundary indexes `(herd_id, collar_id,
version)`, `(effective_at)`, `(version)`.

## Map features (op-core)

| Method | Path | Returns |
| --- | --- | --- |
| GET | `/api/features?kind=&paddock_id=&active=` | `MapFeature[]` in the order they were stored. `active=true`: in effect now; `active=<RFC 3339>`: in effect then; absent: all, whatever their window |
| POST | `/api/features` | `{ kind, geometry, name?, paddock_id?, notes?, props?, active_from?, active_until? }` → 201 `MapFeature` |
| GET | `/api/features/{id}` | `MapFeature` |
| PATCH | `/api/features/{id}` | JSON merge patch → `MapFeature`. `null` clears a field (`paddock_id: null` = farm-wide, `active_until: null` = lasting); `id`, `kind` and the timestamps don't change |
| DELETE | `/api/features/{id}` | 204 |

Geometry per kind (400 otherwise, e.g. `{"error": "A gate is drawn as a point."}`): exclusion and
no-go zone a one-ring Polygon (a no-go zone with `active_from` or `active_until` is 400); water, shade and hazard a Point or a Polygon (a hazard point needs `props.radius_m` > 0);
gate a Point; road and neighbour line a LineString (≥ 2 points); farm boundary a Polygon.
Coordinates are stored to 7 decimals and polygon rings closed. A second farm boundary is 409
(`"The farm already has a boundary. Edit that one instead."`); an unknown `paddock_id` is 400;
`active_until` must be after `active_from` (400); names ≤ 200 and notes ≤ 2,000 characters.
Deleting a paddock deletes its features. Every create, change and delete publishes a `feature`
event (`deleted: true` on delete). Writes are manager and up.

MCP: `list_features` (read) `{ kind?, paddock_id?, active?: bool }` → `MapFeature[]`.

Place phrases in texts and replies (`op_core::place::describe`) name the nearest named gate,
water or shade in effect within 200 m: `"60 m N of east gate"`, `"at east gate"` (under 10 m),
`"in north pond"` (inside a water or shade area); otherwise the paddock: `"in P3"`,
`"60 m N of P3"`. Distances are in the farm's units.

## Animals and collar linking (op-import)

| Method | Path | Body | Returns |
| --- | --- | --- | --- |
| POST | `/api/animals/import/preview` | CSV text (≤ 5 MB; comma, semicolon or tab; UTF-8, UTF-16 or Windows-1252), `?herd_id` optional | `{ import_id, columns, mapping, rows, total, errors }` |
| POST | `/api/animals/import/:import_id/commit` | `{ mapping, herd_id }` | `{ created, updated, unchanged, total, errors }` (404 once the preview expired) |
| POST | `/api/animals/:id/remove` | `{ reason: "sold"\|"died"\|"culled"\|"moved_off", at? }` | `Animal` (409 when already removed) |
| POST | `/api/animals/:id/swap` | `{ collar_id }` | `Animal` |
| POST | `/api/collars/:id/park` | `{ reason: "charging"\|"shelf"\|"repair" }` | `Collar` |
| POST | `/api/collars/:id/unpark` | | `Collar` |
| POST | `/api/collars/bulk` | CSV rows `tag,collar name` with `?herd_id`, or `{ herd_id, items: [{ tag?, name? }] }` | 201 `{ batch_id, collars: [{ collar, key, endpoint, public_key, tag? }] }` (keys shown once) |
| POST | `/api/collars/:id/rekey` | | `{ collar, key, endpoint, public_key, tag? }` (owner) |
| POST | `/api/cards` | `{ items: [{ collar_id, key }] }` | `[{ collar_id, qr_svg }]` |

```ts
Mapping    = { tag: column, eid?, name?, breed?, sex?, born?, collar?, notes? }   // field → column name
RowError   { row /* spreadsheet row, header = 1 */, error }
```

`POST /api/animals` and `PATCH /api/animals/:id` also take `eid` (15 digits; spaces, dashes and dots
are dropped), `breed`, `sex` (`female`\|`male`\|`castrated`), `born` (`YYYY-MM-DD`, not in the future)
and `notes`. A tag names one animal on the farm per herd (409 `Tag 214 is already in this herd.`);
an EID names one animal for good, removed ones included (409 `That EID is on 214.`). A removed
animal frees its tag.

**Head count.** Once a herd has any animal rows, `herds.count` is its animals on the farm (not
removed), kept by every create, delete, herd change, import, remove and swap; `PATCH` of another
`count` on such a herd is 400 `Count follows the animals in this herd.`. Every such change publishes
`animals_changed { herd_id }`. When the last animal moves out of a herd (or is deleted) its count
goes to 0, and with no animal rows left the farmer can set it again. A removal dated earlier (`at`)
takes the head off the herd's history from that date, so reports count it only until it left: each
`herd_history` row from `at` on drops by one and a row at `at` starts the lower count (a date before
the animal's record began counts from the record). The mark and the count are one write, so an
animal added or moved in the herd at the same moment never takes a removal's backdate with it; a
second remove of the same animal is 409.

**Import.** The preview guesses the mapping from the header (Tag, Visual ID, Ear tag; EID, RFID,
ISO; Name; Breed; Sex, Gender; DOB, Birth date, Born; Collar; Notes, Comments), returns the first 20
rows as they are in the file and the rows the guessed mapping would skip (with `herd_id`, checked
against that herd too). Previews live in memory for 30 minutes (the file itself, 64 MB for all of
them together, oldest out first). A row filling more than 256 columns is 400 `Row N has more than
256 columns.`; cells past a row's end read as empty. A commit creates animals whose tag
isn't in the herd and updates those whose tag is; an empty cell leaves the field as it is, so
committing the same file twice changes nothing. Sex reads F/female/cow/heifer, M/male/bull,
steer/castrated; birth dates read `2022-04-01`, `4/1/2022` (one way for the whole file: the way its
dates that read only one way show, like `13/4/2022`, else month first on a farm in a US time zone and
day first elsewhere), `4/1/22`, `01.04.2022` (always day first). A `collar` column names a
collar of the herd by name or id and puts it on the animal (a parked collar goes back on duty). A
row with any error is skipped and listed; the rest go in, in one transaction.

**Remove and swap.** Removing keeps the animal's row and fixes, takes its collar off and parks it
(`shelf`). A swap puts another collar of the same herd on the animal; the old one comes off and is
parked (`shelf`). Fixes carry `animal_id`, so both collars' fixes stay the animal's. Both write an
activity event (`animal.removed`, `collar.swapped`; `payload.by` is the person's name when known).

**Park.** A parked collar raises no alerts, isn't drawn or counted in slot counts, and its reports
keep only battery, health and `last_seen`. Parking forgets its fence state and stops an open escape
for it; parking again only changes the reason.

**Bulk linking.** CSV rows `tag,collar name` with or without a header (columns found by header
when there is one). An empty tag makes a spare collar; an empty name takes the tag, else
`Collar N`. All or nothing: any row to fix is 400 `{ error, errors: [{ row, error }] }` (no animal
with that tag in the herd, the animal already wears a collar, a repeated tag or name, a name
already used in the herd) and nothing is created. `endpoint` is the collar address +
`/collar/v1`; until one is set (Settings, Server) it is absent and `no_endpoint` says why. A new
key (`rekey`, owner only) stops the old one at once.

**Cards.** `qr_svg` is an inline SVG QR code (error correction M) of the provisioning payload,
compact JSON in this order: `{"v":1,"c":"<collar id>","h":"<herd id>","k":"<collar key>","e":"<collar address>/collar/v1","s":"<server public key, base64>"}`.
Keys only ever travel in request bodies; each must be the collar's current key (400 otherwise:
print again from a new key). Cards need the collar address (409 otherwise), because the endpoint
is written into the collar.

MCP: `list_animals` (read) `{ herd_id?, q?, removed? }` → `{ count, animals: [Animal & { herd, collar?: { id, name, state, battery?, last_seen?, position?, fix_at?, parked? } }] }`;
animals on the farm unless `removed` is true.

## Paddock files and position history (op-import)

| Method | Path | Body / query | Returns |
| --- | --- | --- | --- |
| POST | `/api/import/paddocks/preview` | multipart `file` (≤ 20 MB): GeoJSON, KML, KMZ, or a zipped shapefile | `PaddockPreview` |
| POST | `/api/import/paddocks/commit` | `{ import_id, keep: number[], names?: (string\|null)[] }` | 201 `{ paddocks: Paddock[] }` |
| POST | `/api/import/positions/preview` | multipart `file` (≤ 64 MB): CSV, GPX or GeoJSON points; optional fields `mapping` (JSON) and `zone` | `PositionPreview` |
| POST | `/api/import/positions/{id}/preview` | `{ mapping?, zone? }` (the same file read again) | `PositionPreview` |
| POST | `/api/import/positions/{id}/commit` | `{ mapping?, zone?, animals?: Record<label, animal_id \| null> }` | 201 `PositionCommit` |
| GET | `/api/import/positions` | | `PositionImport[]` (newest first) |
| GET | `/api/import/positions/{id}` | | `PositionImport & { days: ImportedDay[] }` |
| DELETE | `/api/import/positions/{id}` | | 204 (its points and days go too) |
| GET | `/api/import/positions/tracks` | `animal_id?&import_id?&from?&to?&max_points?` (default 2000) | `ImportTrack[]` |

```ts
Draft           { name, layer?, geometry: Polygon, area_ha, props?: { fsa_farm?, fsa_tract?, fsa_field? } }
PaddockPreview  { import_id /* imp_… */, file, drafts: Draft[], errors: string[] }   // errors: polygons left out, one sentence each
Mapping         { tag?, time?, lat?, lon?, accuracy? }        // CSV column or GeoJSON property per field; no tag = one animal per file
ImportLabel     { label, points, from, to, animal_id?, tag? } // matched by tag, EID, collar name, then a numeric tag without leading zeros
PositionPreview { import_id, file, source: "csv"|"gpx"|"geojson", columns?: string[], mapping: Mapping, rows?: string[][] /* first 20 */,
                  total, points, labels: ImportLabel[], tracks: { label, points: [lon, lat, t_unix_seconds][] }[] /* ≤ 200 each */,
                  needs_zone: boolean, zone, errors: string[] }
PositionImport  { id, file_name, source, zone?, fixes, animals, from?, to?, created_by: Actor, created_at }
PositionCommit  { import: PositionImport, duplicates, collar_covered /* points the animal's collar already recorded */,
                  skipped: string[] /* labels left out */, errors: string[] }
ImportedDay     { date /* YYYY-MM-DD UTC */, animal_id, paddock_id /* "" = outside every paddock */, fixes, dwell_s }
ImportTrack     { animal_id, points: [lon, lat, t_unix_seconds][] }   // first point per time bucket + the last, like Track
```

Paddock files: every polygon (and each part of a multipolygon) is a draft; holes stay holes. Zips
are searched at any depth, so a John Deere Operations Center export with nested folders and several
layers gives drafts from every polygon layer (points and lines are skipped, as are `__MACOSX/`
shadows). Names come from the attributes `NAME`, `FIELD_NAME`, `FIELD` (and similar), else the KML
Placemark name, else `Field <CLU number>`, else the layer name. FSA numbers come from
`FARM_NBR`/`FARMNBR`, `TRACT_NBR`/`TRACTNBR` and `CLU_NBR`/`CLUNBR`/`FIELD_NBR`. Shapefile
projections are read from the `.prj` (ESRI or OGC WKT 1): geographic WGS 84 or NAD83, Transverse
Mercator (UTM and state plane TM zones) and Lambert Conformal Conic with one or two standard
parallels (e.g. Iowa North/South, EPSG 26975/26976 in metres and 3417/3418 in US survey feet), in
metres, US survey feet or feet. NAD83 is taken as WGS 84 (they differ by under 2 m). Anything else
is refused with the projection, datum or unit named. A shapefile with no `.prj` is read as longitude
and latitude only when its coordinates fit. GeoJSON is WGS 84; an old `crs` member naming a UTM or
Iowa state plane EPSG code is projected. At most 2,000 polygons per file and 20,000 corners per ring.
A preview waits 30 minutes for its commit; a commit uses it up. Commit needs the farm.

Position history: CSV columns are guessed from the headers (tag, time, lat, lon, accuracy) and can
be changed with `mapping`; GPX tracks are labelled by their names (the animal's tag); GeoJSON Points
take time and tag from properties. Times with an offset (RFC 3339, `…-05:00`, `Z`, ` UTC`) or unix
seconds/milliseconds are exact; times without one are read in `zone` (default the farm's time zone),
and `needs_zone` says so; in the hour the clocks go back through, each point is read from the same
animal's point before it (the same local time again is the hour's second pass, else the nearer of
the two instants, and on a tie the one the track is heading to), so both hours stay at any fix
rate. Slash dates are read one way per file: day first when its dates show it (`13/06/2026`), month
first when they show that, else by `zone` (month first in a US zone); a row the other way is an
error row. Years are 2000 to 2099 (`06/14/26` is 2026). A CSV header wider than 256 columns is 400
`The CSV has more than 256 columns.`; preview rows are as wide as the header. A point at `0,0` or out
of range is an error row. Each animal keeps one
point per instant (`duplicates` counts the rest; a file with nothing new is 409). Commit stores the points in `imported_fixes` and
each animal's daily dwell per paddock in `imported_paddock_days` (today's paddocks, the rollup's
30-minute gap rule), so pasture history's rest days and last grazed include it; the rollup never
touches either table. Points are written in transactions of 5,000 so a large file never holds the
database long. After a commit or a delete: `animals_changed` for each herd concerned.

**Imported history and collar data.** Committing a position import leaves out points the
animal's collar already recorded (`collar_covered`), so an animal-hour's dwell is counted once,
from the collar. "Recorded" is read at the dwell rule's resolution: for hot fixes, the 30-minute buckets
holding a fix of that collar and animal; for days already rolled to Parquet, the stretch the
collar day's dwell covers, ending 30 minutes after its last fix, credited to the animal the
collar is on now. A file with nothing new left is 409.

## Strips and layouts (op-engine)

| Method | Path | Body / query | Returns |
| --- | --- | --- | --- |
| POST | `/api/strips/preview` | `{ paddock_id, herd_id?, orientation_deg, width_m? \| count? \| days?, head?, warn_m? }` | `StripPreview` |
| GET POST | `/api/layouts` | `?paddock_id=` / `{ paddock_id, herd_id?, name?, orientation_deg, width_m? \| count? \| days?, head?, warn_m? }` | `Layout[]` / `Layout` (201) |
| GET PATCH DELETE | `/api/layouts/:id` | PATCH `{ name }` | `Layout` / 204 |
| POST | `/api/layouts/:id/apply` | `{ herd_id?, head? }` | `AppliedLayout` |
| POST | `/api/paddocks/:id/copy` | `{ name?, offset_m?: [east, north] }` | `Paddock` (201) |

```ts
StripParams   { orientation_deg, width_m?, count?, days?, head?, warn_m? }   // exactly one of width_m, count, days
StripFacts    { geometry: Polygon, area_ha, grazeable_ha, days? }
StripPreview  { paddock_id, strips: StripFacts[], width_m, depth_m, head, animal_units,
                forage_kg_dm_per_ha?, forage_source?, warn_m }
Layout        { id /* lay_… */, paddock_id, name, params: StripParams, strips: Polygon[], created_by: Actor, created_at, updated_at }
AppliedLayout = StripPreview & { layout: Layout }
```

Strips are parallel bands across the paddock. `orientation_deg` is the compass bearing they
advance toward: 0 = strips run east-west and advance north (strip 1 is the southernmost), 90 =
they run north-south and advance east. `width_m` cuts bands of that width from the start (the
last keeps what is left), `count` cuts that many equal bands, and `days` picks the width that
gives that many days per strip. A band thinner than two warning zones and the collar's gap
between them (`2·warn_m + 2.5` m, 12.5 m at the default 5 m) joins its neighbour, so the result
can hold fewer strips than asked. On a concave paddock a band can fall into pieces; each piece is
its own strip, in order across the band, and a thin wedge joins the piece it shares the longest
cut with. The strips always cover the whole paddock; holes stay holes. More than 200 strips is a
400. `width_m` in the answer is the band width used (for `count`, depth ÷ count).

`grazeable_ha` is the strip less the exclusions in effect now (farm-wide and the paddock's).
`days` = 60 % of forage × `grazeable_ha` ÷ (animal units × 11.8 kg DM a day), to 0.1 d (the rule
the pre-send check and the grazing signals use too, so a strip and its check say the same days), where forage is
the paddock's standing forage above the residual from its grazing signals (a cached land report,
or a measured height when one is recorded; never fetched here). Without forage or animals there
are no days, and sizing by `days` is 400. Head is `head`, else the herd's count; animal units
follow the herd's species (cattle when no herd). Exclusion holes are not cut into strips: sending
a strip is the farmer drawing that boundary (`POST /api/herds/:id/boundary`), which applies them.

A layout keeps its settings and its strips. Sized by `days`, it also keeps the `width_m` that
chose, so its strips stay put when the forage changes. `apply` lays it on its paddock now: the
stored strips with today's grazeable ground and days for the herd (or `head`, else the head it
was sized for); if the paddock changed shape since, the strips are cut again from the same
settings and stored. Default names are `"12 strips"`, then `"12 strips 2"`… Deleting a paddock
deletes its layouts.

`copy` makes a new paddock of the same shape named `"P3 copy"` (then `"P3 copy 2"`…), moved by
`offset_m` metres east and north (each within 10 km) when given. Notes, props and grazing history
stay with the original.

## Pre-send check (op-engine, op-ingest)

| Method | Path | Body | Returns |
| --- | --- | --- | --- |
| POST | `/api/herds/:id/check` | `CheckRequest` (hand) | `CheckResult`; 400 when the shape can't be sent, 404 for an unknown herd |

```ts
CheckRequest { geometry: Polygon, warn_m?, effective_at?, sweep?: boolean }
CheckResult  { sent: Polygon, legacy?: Polygon, facts: CheckFacts, findings: Finding[], sweep?: SweepPreview,
               gate: { confirm: string[], never: string[] } }
CheckFacts   { area_ha, head, m2_per_head, grazing_days?, forage_kg_dm?, forage_source?: "ndvi" | "measured",
               rest_days?, sweep_minutes?, vertices, holes }
SweepPreview { back_lines: LonLat[][], minutes, refused?: Finding[] }
Finding      { code, severity: "info" | "warning" | "critical", text, geometry?, targets?: [kind, id][] }
```

What a boundary would do, without sending it. Nothing is stored. `gate` says what the safety gate
will make of a person sending it: the critical codes they would have to confirm (`confirm`), and
those nobody may send (`never`).

**Every herd boundary is shaped by the exclusions in effect when it takes effect** (its
`effective_at` when that is ahead, else now): farm-wide ones and those of the paddocks it touches.
An exclusion inside becomes a hole (grown to 110 m² when smaller), one across the edge is cut out,
one closer to the edge than the collars' gap is joined to it by a notch, close ones merge into one
hole, one covering the whole shape is left alone. This happens on every path (a farmer's draw, an
applied decision, each sweep step, a staged boundary, a reissue), so an exclusion that starts later
takes effect on the first send at or after it starts, and one that has ended no longer shapes
sends. A no-go zone is kept out the same way, always. Drawing an exclusion doesn't by itself send the boundary in effect again; when it changes
a strip schedule's staged moves, those are staged again and the current strip goes again with them
(see Schedules). An exclusion the shape already keeps out is left as it is, so a prepared boundary sent again
doesn't change. Hazards, roads, neighbour lines, water and the farm boundary don't change the
shape; the critical findings are what the safety gate refuses.

`sent` is what sending the same shape now stores, byte for byte (holes and cuts from exclusions,
fitted to the herd's collars); a sweep toward it ends on exactly this shape. `legacy` is the single
ring (at most 64 corners, no holes) that firmware 0.1 collars enforce, when the herd has one.

Facts (SI): `area_ha` of `sent`; `head` the herd's count; `m2_per_head`; forage from the paddock
holding the shape's centre (a height measured in the last 21 days, else imagery; nothing while snow
or dormancy withholds imagery): `forage_kg_dm` above the residual over the shape and `grazing_days`
= 60 % of it at 11.8 kg DM per animal unit a day (as strip days); `rest_days` since that paddock was last grazed
(0 while a herd with head is in it; else the latest of `grazed_until`, an applied move out of it and the
last collar grazing day there, any herd, by the rest-days rule); `vertices` and `holes` of `sent`; `sweep_minutes` when previewed.

Findings, most severe first:

| Code | Severity | When | `geometry` |
| --- | --- | --- | --- |
| `enters_no_go` | critical | it still takes in a no-go zone: the zone covers all of it, or it is a hole that collars without holes won't keep | the overlap |
| `crosses_road` | critical | a road runs through it | the road inside |
| `crosses_neighbour_line` | warning | a neighbour line runs through it | the line inside |
| `crosses_farm_boundary` | critical | it goes past the farm boundary | the part outside |
| `overlaps_hazard` | warning, critical | it takes in a hazard (a point's `radius_m`, or an area); critical for one with `props.hard` | the overlap |
| `overlaps_exclusion` | info, critical | it overlapped an exclusion: kept out (info), or the exclusion covers all of it (critical) | the overlap |
| `no_water` | warning, critical | the farm has water mapped and none is inside; critical when the farm requires water (`/api/gate/settings`) | |
| `water_inside` | info | one per water point or area inside | the water |
| `forage_short` | warning | grass for under half a day | |
| `area_per_head_low` | warning | under 25 m²/hd for cattle, 4 for sheep and goats | |
| `rested_short` | warning | its paddock rested under 21 days and the herd isn't on it | |
| `weak_coverage` | warning | 3+ 10 m cells inside with median accuracy ≥ 5 m or under 90 % of fixes, last 7 days | the cells, clipped |
| `collars_offline` | warning | herd collars (not parked) with no report for 20 min | their last fixes |
| `collars_no_holes` | warning | it has holes and some collars can't hold them | |
| `animals_in_new_holes` | warning | animals inside a hole the active boundary doesn't have | their positions |
| `way_unknown` | warning (critical in `sweep.refused`) | no step of the previewed sweep can go yet; in `refused`, it began but couldn't be followed to its end | |
| `animals_outside` | warning (info when a previewed sweep walks them in) | animals outside it | their positions |
| `slots_full` | warning | staged, and some collars have no free slot or slot bytes for it yet | |
| `simplified` | info | fitting to the collars changed the shape | |

Targets name what a finding is about: `["collar", id]`, `["feature", id]`, `["paddock", id]`.

**Sweep preview** (`sweep: true`): the move driver's own planner and step rule, run forward from
the herd's fresh positions (escaped and parked collars left out): each step at least 25 s after
the last, and every animal inside a step's warning band walking on along the sweep until 1 m
clear of it (again at each wait while it is still in it). `back_lines` are where the back of the
sweep will be, first to last, about every 10 m (across the step at its back line). `minutes` is
the sweep's length (the first step's `remaining_m`) over the pace, plus half a base report
interval for the first step to reach the collars. The pace is this herd's own over its last
finished sweeps (five at most, of five steps or more: length over minutes), else `13.1 ×
head^-0.23` metres a minute (7.4 for 12 head, 4.9 for 72, 3.7 for 250; measured with collar-sim
at the default 10 s fast intervals), slower in proportion when the fast intervals are longer. No
preview when the herd is already inside, has no fresh positions, or no step can go yet (then the
`way_unknown` finding says the way wasn't checked, and it is checked before the first step goes).

`refused` are the hard findings of the first step the safety gate would refuse on the way, the
target included as the last step; or one `way_unknown` when the sweep couldn't be followed to its end
(over 2000 steps, or the herd stuck on the way). Absent when the way is clear. The steps are judged on the map as it is
at `effective_at`, in every shape the herd's collars would enforce. A sweep step can't be confirmed
past one, so the server won't start such a move, whoever sends it (see Safety gate), and the app
doesn't offer it.

MCP `check_boundary` (read) `{ herd_id?, geometry, warn_m?, effective_at?, sweep? }` returns the
same `CheckResult`.

## Safety gate (op-ingest)

| Method | Path | Body / query | Returns |
| --- | --- | --- | --- |
| GET | `/api/gate/log` | `?herd_id&decision_id&refused=true&limit` (1–500, default 100) | `GateEntry[]` newest first |
| GET PUT | `/api/gate/settings` | `{ require_water?: bool }` (PUT: manager) | `GateSettings` |

```ts
GateEntry    { id /* gat_… */, at, herd_id, collar_id? /* a pen's, a copy's, a download's */, sender: Sender, by?: Actor,
               decision_id?, allowed: boolean, codes: string[] /* hard findings */, confirmed: string[],
               findings: Finding[] /* the hard ones, with geometry */, geometry?: Polygon, reason?,
               stage: "send"|"preview"|"copy"|"delivery"|"recheck"|"activation",
               revision?: number /* the map's policy revision it was judged at */, geometry_hash?: string,
               credential?: Via /* how the sender signed in */, boundary_id?, version? /* what it became, once stored */ }
Sender       = "farmer"|"api"|"mcp"|"brain"|"timer"|"auto"|"schedule"|"sweep"|"escape"|"system"
GateSettings { require_water: boolean }
```

Every herd boundary passes one gate before it can reach a collar, whoever sends it: the farmer
drawing one (`POST /api/herds/:id/boundary`: `farmer` for a signed-in person, `api` for the app
token), a person approving or changing a decision (`farmer`), the timer (`timer`) and autonomy
auto (`auto`) applying one the brain (`brain`) or an MCP agent (`mcp`) proposed, a strip
schedule's moves (`schedule`), each sweep step (`sweep`), an escaped animal's pen (`escape`), and
the server's reissues (`system`).

**Hard findings** are the critical ones of the pre-send check: `enters_no_go`, `crosses_road`,
`crosses_farm_boundary`, `overlaps_hazard` (hard hazards), `overlaps_exclusion` (all of it in one)
and `no_water` (when required; with no water mapped at all, every boundary is `no_water`). Contact
counts: a road, no-go zone or hard hazard within 0.5 m of the boundary (a corner on it, a few
centimetres in, along an edge) is crossed or taken in, and a corner more than 5 cm past the farm
boundary crosses it. No-go zones are cut out with 1 m of ground around them. A shape that can't be
sent at all (self-crossing, too small, no room clear of the warning zone) is refused before the
gate (400).

**The exact shapes.** The gate judges the stored shape and the shape each kind of collar in the
herd enforces for it (a collar without holes: the outer ring alone, fitted to its corners). Each
download (`GET /collar/v1/boundary`) checks the command for that one collar again, on the map as
it is then, under what the boundary went out with: refused is 409 (logged `delivery`, activity
`boundary.refused`), never a command that takes in a no-go zone.

- Nobody sends a boundary into a no-go zone (`never`): change the shape, or remove the zone.
- Only a signed-in person (an owner session or their own token: `farmer`) may send one with any
  other hard finding, by naming each code in `confirm` together with the `confirm_token` the
  refusal gave (on `POST /api/herds/:id/boundary` and `POST /api/decisions/:id/respond`). The
  token binds the confirmation to that exact shape and map revision: a changed shape or map is
  409 again with a new token. Without it the answer is 409
  `{ error, findings, confirm: [codes to name], never: [codes], confirm_token }` and nothing is
  stored (a decision still waits). An approval by text can't confirm: it gets the findings back
  and is approved in the app.
- Every other sender, the app token included, is refused on any hard finding (409, the same body
  with `confirm: []`). A move's sweep steps are refused on any hard finding too; a step the gate
  refuses stops the move (`move.refused` activity) with the active boundary left as it is.
- The whole way is judged before a move starts, as the pre-send check previews it: a send, an
  approval, a timer or an automatic move with a step the gate would refuse is 409 with the findings
  and `confirm: []`, and nothing is stored or sent. An approval refused so still waits; a decision on
  a timer stops counting down and waits for a person. A move that waits for silent collars is judged
  when its first step is due. The herd can still walk otherwise and the map can change, so each step
  is judged again as it goes.
- Sweep steps and escape pens are passing shapes: water isn't asked of them. A pen is judged
  whole: what the herd's own boundary takes in is no excuse. Refused, no pen goes and it is looked
  at again a minute later.
- Copies of a stored boundary for one collar (after an escape, a handover, a collar out of step)
  and resends of the same shape are judged on the map as it is now, keeping only what was
  confirmed for that shape; refused, no copy is made (logged `copy`).
- A strip schedule whose strips have a hard finding is refused when it is made (409, logged
  `preview`). When the current strip can't go again past the gate (the map now forbids the
  ground the herd is on), nothing is sent: the schedule is paused and the activity says why
  (`schedule.held`).

**Map changes.** Every change to a map feature or the gate's settings bumps the map's policy
revision (in the same transaction). A boundary is stored only by one checked insert: when the
revision moved since the check, it is judged again under the write lock, so a no-go zone drawn
while a send waits refuses it. Each boundary keeps the gate row that let it through and the
revision it was stored at. When the revision moves, every staged boundary still alive is judged
again: one the gate now refuses is withdrawn by sending the boundary in effect again as a newer
immediate version (collars drop every staged slot below it; still-passing staged boundaries go
again above it), activity `boundary.withdrawn`; when nothing the gate passes can replace it,
activity `boundary.unsafe` names how many collars hold it. A staged boundary is judged again as
it takes effect too (logged `activation`). A collar offline past a staged boundary's time still
opens what it holds: only the collar can prevent that (protocol v2 zones and leases).

Every gate check is logged, allowed or refused, with its stage, sender, credential, revision, the
shape's hash and what was confirmed; an allowed send names the boundary it became.

**Escape plausibility.** Before a first pen the collar's own fixes have to make a believable
escape: at least 2 fixes since it went out, each good to 30 m, none back inside, and no two in a
row (the last one before it went out included) further apart than 12 m/s allows once their
accuracies are taken off. Otherwise no pen, and an `escape.implausible` activity once per trip out.

## Farm rules (op-engine)

| Method | Path | Body | Returns |
| --- | --- | --- | --- |
| GET | `/api/rules` | | `FarmRule[]` in force, oldest first |
| POST | `/api/rules` | `{ text }` (≤ 500 characters, at most 100 rules) | 201 `FarmRule` |
| PATCH | `/api/rules/:id` | `{ text }` | `FarmRule` |
| DELETE | `/api/rules/:id` | | 204 (kept on record with who removed it and when) |
| POST | `/api/rules/:id/convert` | | 201 `{ rule, feature: MapFeature }`: the no-go zone or exclusion it suggests; 409 when it suggests none |

```ts
FarmRule   { id /* rul_… */, text, feature_id?, created_by: Actor, created_at, updated_by?: Actor, updated_at,
             suggestion?: Suggestion }
Suggestion { kind: "no_go"|"exclusion", name, geometry: Polygon, paddock_id?, active_from?, active_until?,
             text /* "Make Creek a no-go zone" */ }
```

Plain-language rules the owner and managers give the farm agent ("never put the heifers in the
creek paddock before July", "always leave 30 m from the neighbour's bull pasture"). Writes are a
manager's. Every decision prompt carries them (`farm_rules` in the decision context, with the
no-go zones), MCP agents read them (`list_farm_rules`, and in every write tool's description),
and the brain says how its decision follows them (`rules` in its answer).

A rule read as ground and dates: it names a paddock or a map feature, says never / no / keep out /
stay out of / avoid / leave N m from, maybe with dates ("before July", "until 15 June", "after
March 1", "between November 1 and March 1", each year), and maybe a herd by name. When it names
no herd and no animals that aren't a herd, it offers to become a map feature (`suggestion`): a
no-go zone, or an exclusion for its next window when it has dates; N m becomes a band that far
around the ground.

**Review.** A MOVE or HOLD from the brain or an MCP agent is reviewed when it is recorded, and a
timer decision again when its time comes: the safety gate as the proposer, then every rule in
force. A rule that became a feature is kept by the gate; a rule read as ground and dates is
checked on the map (in force today, the herd it names, the ground it touches); any other rule goes
to a second pass of the farm's brain as reviewer (`COMPLIES`, `VIOLATES` or `UNSURE`; a brain that
can't answer is unsure) when the decision would go on its own. A hard finding, a broken rule, any
doubt, or no statement from an LLM brain about the rules: the decision stays proposed with no
timer, `inputs.review = { clean: false, reasons: string[], gate: Finding[], rules: RuleCheck[], at }`
says why (`decision.held` activity), and a person approves or rejects it. Rule text never lets
anything past the gate.

## Strip schedules (op-ingest, op-engine)

A herd walked across a paddock's strips on a cadence. Each open and each back-fence step is
**staged on the collars ahead of time** (a boundary with `effective_at`), so strips open on the
collars' own clocks when the server or the network is away.

| Method | Path | Body / query | Returns |
| --- | --- | --- | --- |
| GET | `/api/schedules` | `?herd_id&status=active\|paused\|done\|running` | `Schedule[]` newest first (`running` = active or paused) |
| POST | `/api/schedules` | `NewSchedule` | 201 `Schedule`; 400 bad strips/times, 409 the herd runs one already or has no boundary yet |
| POST | `/api/schedules/preview` | `NewSchedule` | `{ schedule: Schedule, moves: ScheduledMove[] }`, checked the same way, nothing stored |
| GET | `/api/schedules/:id` | | `Schedule` |
| GET | `/api/schedules/:id/moves` | | `ScheduledMove[]` in time order: history, held and skipped places, the queue |
| POST | `/api/schedules/:id/skip` | `{ index }` | `Schedule`: strip `index` (0-based) doesn't open; later strips move up one occurrence each |
| POST | `/api/schedules/:id/hold` | | `Schedule`: today's strip again; the next open and everything after move one occurrence later |
| POST | `/api/schedules/:id/move-now` | | `Schedule`: the next strip opens now (immediate); later opens keep their times |
| POST | `/api/schedules/:id/time` | `{ index, at }` | `Schedule`: that open (and its back-fence steps) at `at`; 400 when it would fall before the move before it or past the next open |
| POST | `/api/schedules/:id/pause` | | `Schedule`: nothing staged or opened until resumed |
| POST | `/api/schedules/:id/resume` | | `Schedule`; opens that passed meanwhile move on by whole occurrences |
| POST | `/api/schedules/:id/end` | | `Schedule` (`done`); 409 once ended |

Reads are any role's; every other method is a manager's.

```ts
NewSchedule { herd_id, layout_id?, paddock_id?, strips?: Polygon[], next_index?,
              cadence?: Cadence /* daily 07:00 */, starts_at? /* the next time the farm's clock reads cadence.at */,
              back_fence?: BackFence }
Cadence   { every_days /* 1-60 */, at: "HH:MM" /* farm time */ }
BackFence { enabled: true, lag_strips: 0, close_after_min: 240, close_steps: 3, close_every_min: 10 }  // defaults
Schedule  { id /* sch_… */, herd_id, paddock_id, layout_id?, strips: Polygon[], next_index /* next strip to open, 0-based */,
            cadence, starts_at, back_fence, status: "active"|"paused"|"done", created_by: Actor,
            created_at, updated_at, planned_end? /* when the last strip was planned to be done, as made */, ended_at? }
ScheduledMove { schedule_id, index /* strip */, step /* 0 open, 1.. back-fence steps */, at, geometry /* as planned, before prepare */,
                boundary_version?, skipped?: "late"|"skipped"|"held", state: "planned"|"staged"|"done"|"skipped",
                applied_at? /* the first collar's own apply time */ }
```

**Strips and shapes.** `strips` are copied (a layout re-cuts when its paddock is reshaped); with
`layout_id` and no `strips` they come from the layout, and the paddock from the layout, else the
herd's. The first strip to open (`next_index`) defaults to the one after the strip the herd's
boundary covers now, so the usual start is: send strip 1 (`POST /api/herds/:id/boundary`), then
schedule. An open never takes ground away: opening strip k stages the ground the herd has before
it (the boundary in effect for the first open, else what the move before leaves) joined to the
strips up to k and those between (skipped strips are walked through). Without a back fence that
is `strips[0..=k]` and whatever ground the herd had. With one, `close_steps` steps per strip of old
ground behind strip k, `close_after_min` after the open and `close_every_min` apart (pressed
closer when they would reach the next open), close that ground from its far side, the last leaving
`strips[k-lag..=k]`. Ground ahead of strip k (a herd that had more than the strips before it, or
was moved on further) is never closed: the herd stands on it with no reason to leave, and a timed
step would leave it outside, uncued; those strips open in their turn. So with the herd on strip
k-1 the open is `strips[k-1-lag..=k]`, and a schedule made while the herd has the whole paddock
opens strip 1 as the whole paddock, then each later open's back fence takes the strip behind it.
Every shape goes through `prepare` when it is staged (exclusions active at its time, fitting).

**Times.** Occurrence 0 is `starts_at`; occurrence n is `cadence.at` on the farm-local date
n × `every_days` days later, so "daily 07:00" opens at 07:00 local on both sides of a DST change
(a time the clocks skip opens just after the gap; in a repeated hour, the first).

**Staging.** Staged versions must rise with their times, so the staged moves are always a prefix
of the queue in time order. How far ahead: what the smallest `free` and `free_bytes` among the
herd's reporting collars allow (parked collars, and collars silent 20 minutes, are left out; they
are restaged when they report), never more than `limits.slots - 1`. The server works `free` out
from what each collar holds (`collar_slots`): its slots less the alive herd versions it holds that
aren't this schedule's, counting the herd's active version whether or not it holds it yet; bytes
the same way with `CollarLimits::record_bytes`. A V0 collar takes 15 moves ahead: at an open and
three back-fence steps a day, about 3.75 days. A schedule's boundaries carry its id as `decision_id`.

**Immediates.** A sweep step, a farmer's draw or any immediate herd boundary drops the staged
moves on the collars. The schedule stages again above it when the sequence settles: at the end of
the move, or 60 s after a lone boundary. A move whose time passed without taking effect is
applied at once if at most 30 minutes late, else marked `late` and never applied (an open that is
late or can't be sent takes its back-fence steps with it); later moves go ahead. Whenever the
boundary in effect isn't the move before the next one (a move marked late or skipped, a boundary
from elsewhere, move now), the moves still to come are planned again from the ground the herd is
on, so no open or back-fence step leaves it outside. Move now skips what is left of the strip
before's back fence: the open keeps that ground and its own back fence closes it. A staged move is
never replaced in place (a collar with no free slot is never offered the new version, so its own
clock would apply the old one): whenever a staged move no longer stands (planned again from the
ground the herd is on, or shaped again, below), the current strip goes again first as a new
immediate version and the moves are staged afresh above it. When an exclusion is drawn, changed or
removed, each staged move goes through `prepare` again, and if any now comes out otherwise the
moves are staged afresh that way, so tonight's exclusion is kept out of tomorrow's strip (the
current strip, sent again, takes it too). Queue edits that change
what is staged (skip, hold, edit time, pause, end) send the herd's current strip again as a new
immediate version so collars drop the staged moves, then stage the new plan. Move now sends the
strip itself. An escape's pen drops only that collar's staged slots; when it ends the collar gets
copies at the same times (see "Protocol v1 on the server").

**Decisions.** While a schedule is active the daily decision is about it: the context has
`schedule` (below). `STAY` keeps it (the next strip opens on time), `HOLD` (new action) repeats
today's strip (as `/hold`), and a `MOVE` off the schedule's paddock ends the schedule when it applies
(to another paddock or to ground in no mapped paddock; a farmer's draw included, ended as it is
drawn). A boundary in effect that lies mostly off the strips ends it too on the driver's next pass. `HOLD` without an active schedule fails the decision. `respond` with
`reject` on a proposed `STAY` while the herd's schedule is active holds: the decision becomes
`action: "HOLD"`, `status: "applied"`, `inputs.proposed_action: "STAY"`. The approval text reads
`Cows: strip 4 of 12 opens 07:00. Reply Y to keep, N to hold. Code 4821`. HOLD follows the herd's
autonomy like a MOVE (timer, auto).

```ts
// Decision context, while a schedule runs (null otherwise)
schedule: { id, status, paddock_id, strips /* count */, strip? /* the one the herd is on, 1-based */,
            cadence, back_fence: boolean,
            next: { strip, of, opens_at, opens /* "07:00" | "Wed 07:00" farm time */, stored?, collars? } | null,
            today?: { area_ha, forage_kg_dm?, days? },   // what today's strip holds for the herd
            rule: string }
```

**Alert** `schedule_not_stored` (warning, "Next strip not on every collar [120] min before it
opens"): the next move of an active schedule is due within `after_min` and some collar expected to
hold it doesn't (collars on duty that report, not out on an escape, five minutes after it was
staged). One alert per schedule, targets `("schedule", id)` and the collars that lack it:
`Cows: 12 of 250 collars missing strip 4 (opens 07:00). Check coverage`.

**Brief** line `schedule` (order 20): `Strip 4 of 12 opens 07:00, 248/250 stored`, or
`Schedule paused before strip 4 of 12.`

**MCP.** `get_schedule { herd_id? }` (read): `{ herd_id, schedule | null, moves, next? }`.
`schedule_strips { herd_id?, layout_id? | orientation_deg + count | width_m | days, every_days?,
at?, starts_at?, back_fence?: boolean, next_index? }` (manager): makes one; strips come from the
layout or are cut across the herd's paddock. Neither is a decision-brain tool.

**Reports.** `paddock_record` and `nrcs_528` gain "Planned days" (a schedule's `planned_end` less
the stay's start) and "Residual at exit" (a `residual_cm` recorded within two days of the day out
and not before the day in, or a plain `height_cm` measured in the two days after the herd left; the
one nearest the day out), each only when some row has a value. A height taken before the herd left
is the grass it was about to graze, not a residual.

**Moves.** A sweep now waits only on its own staged first step (a farmer's target sent for
later), not on a schedule's staged boundaries; `move_stalled`'s "waiting on a staged boundary"
reads the same way.

## Decisions and brains (op-engine, op-brain)

| Method | Path | Body / query | Returns |
| --- | --- | --- | --- |
| GET | `/api/decisions` | `?herd_id&limit` | `Decision[]` newest first |
| GET | `/api/decisions/:id` | | `Decision` |
| POST | `/api/herds/:id/decide` | | `Decision` with `status: "running"` (progress on `/api/live`) |
| POST | `/api/decisions/:id/respond` | `{ action: "approve"\|"reject"\|"modify", geometry?, note?, confirm?: string[], confirm_token?: string }` | `Decision` (409 unless `proposed`; 409 with `findings` when the safety gate holds it) |
| GET | `/api/brains` | `?refresh=1` re-detects now | `Brain[]` |
| POST | `/api/brains/:id/test` | | `{ ok, detail, ms }`: one real decision on this farm's record, no MCP; `detail` is `ACTION (model)` or a one-line error |
| GET POST | `/api/brains/hosted/keys` | `{ label? }` | `HostedKey[]` / 201 `HostedKey & { key }` (key shown once, `oph_…`) |
| DELETE | `/api/brains/hosted/keys/:id` | | 204 / 404 |
| POST | `/v1/decide` | `{ context, instructions?, schema? }`, `Authorization: Bearer oph_…` | `DecisionOutput` |
| GET | `/api/knowledge` | `?q&limit` | `{ id, title, kind, body, source }[]`; empty `q` lists lessons then seed |
| GET | `/api/land/:paddock_id` | `?refresh=true` skips the 6 h cache. Land reports: weather from Open-Meteo, flood zones and drought as the farm has them on record | `{ paddock_id, report_id, source, as_of, cached, summary: string[], sections }` |
| GET | `/api/signals` | `?herd_id` | `Signals` |

```ts
Decision { id, herd_id, source: "brain"|"farmer"|"heuristic", brain?: BrainId, model?,
           status: "running"|"proposed"|"approved"|"applied"|"rejected"|"failed"|"superseded",
           action?: "STAY"|"MOVE"|"NEEDS_INFO"|"HOLD" /* HOLD: strip schedules */, to_paddock_id?, geometry?: Polygon,
           reasoning?, confidence?, need?, inputs, apply_at?, boundary_id?, error?,
           created_at, responded_at?, outcome? }
Brain    { id: BrainId, name, available: boolean, signed_in: boolean, needs: string[] /* secret names */,
           models: string[], detail?: string }
HostedKey { id, label, created_at, last_used? }
DecisionOutput { action: "STAY"|"MOVE"|"NEEDS_INFO"|"HOLD", to_paddock_id, geometry, reasoning, confidence, need,
                 rules /* how it follows the farm's rules; null when there are none */, model }
Signals  { as_of, herd_id, current_paddock_id, position_source, herd_animal_units, feed_budget_days_current,
           behavior, risk_flags, assumptions,
           paddocks: { paddock_id, name, status, area_ha, current, rest_days, grazing_pressure, forage, recovery, risk_flags }[] }
```

A brain is ready when `available && signed_in`. `needs` lists every secret field the brain
reads, optional ones included (compatible: `compatible_base_url`, `compatible_api_key`;
hosted: `hosted_api_key`, `hosted_url`). `detail` is a short status such as "ChatGPT sign-in",
"Add API key", "Sign in with codex login".

**Responding.** `approve` sends a MOVE (STAY and NEEDS_INFO become `approved`); `reject`
never sends; `modify` needs `geometry`, sends the farmer's shape and keeps the brain's in
`inputs.proposed_geometry`. `inputs.farmer_response = { action, at, note?, geometry? }`.
A `note` becomes a farm lesson and appears in the next decision's context as an
`observations` entry with `source: "farmer-note"` (and in `history[].farmer_response`).
The app answers a NEEDS_INFO decision by posting the farmer's reply as `approve` + `note`,
then starting a new decision.

**Autonomy.** `propose` waits. `timer` sets `apply_at = now + timer_minutes` on a proposed
MOVE and the server sends it then unless it was answered. `auto` sends a MOVE at once. Timer and
auto only when the review is clean (see "Farm rules"); otherwise it waits like `propose`.
STAY and NEEDS_INFO always wait. The daily decision runs for every herd with collars once
the farm's local time reaches `settings.decision_time` (within the following hour, once a day).

**Hosted brain.** `/v1/decide` is outside `/api`, so the app token does not apply; the
hosted key does. It runs this server's own configured brain: 401 bad key, 409 when this
server's brain is itself `hosted` or is `codex` (Codex's tools can read files on the host even
in its read-only sandbox, so outside prompts never reach it), 503 brain not set up, 502 brain
failed. Claude Code serves with no built-in tools, no MCP, `--restricted` and `--safe-mode`. Point another
server at it with the `hosted_url` and `hosted_api_key` secrets and brain `hosted`.

### Decision context

What the engine hands a brain (`DecisionRequest.context`, also the `context` of
`/v1/decide`). Any field may be `null` or empty.

```ts
{ as_of, farm: Farm, herd: Herd & { animal_units },
  autonomy: { mode, timer_minutes },
  current_paddock_id, position_source: "collar"|"farm_record"|"unknown",
  paddocks: { id, name, status, area_ha, geometry, rest_days, last_grazed, notes?, grazed_until? }[],
  candidate_paddock_ids: string[],
  boundary: BoundaryStatus /* with move: the target being swept into, if any */,
  collars: { count, reporting_24h, quiet: string[], low_battery: string[] /* < 0.2 */,
             states: { inside, warning, outside, unknown }, fixes_24h, cues_24h,
             dominant_paddock_id, paddock_fix_counts: Record<paddock_id, number> },
  positions: { collar_id, animal_id?, point, at, state, paddock_id? }[],
  signals: { as_of, herd_animal_units, rest_days, last_grazed, forage, recovery, grazing_pressure,
             feed_budget_days_current, behavior, risk_flags, risk_flags_by_paddock, assumptions },
  land_reports: Record<paddock_id, { report_id, source, as_of, sections }>,
  land_report_notes: Record<paddock_id, string>,
  land: { paddocks: Record<paddock_id, AreaLand /* without recent */>, notes: string[] } | null /* see "Land data" */,
  land_library: { alerts?, drought?, place?, climate? /* each a layer's data & { asked_at } */,
                  records?: { looked_up: Record<Kind, { status, about, total, asked_at, new_since?, newest?: { summary, describes, match }[] }>,
                              more: { name, credits, about?, new_since? }[], note } } | null /* see "Land library" */,
  map_features: { id, kind, geometry, name?, paddock_id?, notes?, props? }[] /* in effect now: water, shade,
                  gates, hazards, roads, neighbour lines, exclusions */,
  knowledge: { id, title, kind, body, source }[],
  observations: { content, paddock_id?, at?, source: "farmer-note" /* dated, last 7 days */
                  | "paddock-note" /* the paddock's standing notes */ }[],
  history: { id, created_at, source, status, action, from_paddock_id, to_paddock_id,
             reasoning, confidence, need, farmer_response?, outcome? }[] /* last 10, newest first */,
  units,
  schedule /* the herd's strip schedule while it runs, see "Strip schedules" */,
  farm_rules: { rules: { id, text }[], no_go_zones: { id, name?, geometry }[] } }
```

"Where the herd is": the paddock holding at least half of the herd's collar fixes from the
last 24 h since its current boundary took effect, else `herds.paddock_id`.

## Questions and the morning brief (op-brain, op-engine)

| Method | Path | Body / query | Returns |
| --- | --- | --- | --- |
| GET | `/api/brief` | `?herd_id` (optional when the farm has one herd) | `Brief` (404 no such herd, 400 more than one herd and no `herd_id`) |
| POST | `/v1/ask` | `{ question, context?, max_chars? /* default 320, at most 2000 */ }`, `Authorization: Bearer oph_…` | `{ answer }` |

```ts
Brief { herd_id, lines: string[], text /* GSM-7, at most 480 characters */ }
```

**The brief** is written from the decision record, no LLM: the same record gives the same
brief. For today's decision (the herd's newest since the last `settings.decision_time` in farm
time, superseded ones left out) it gives the call (`Cows: MOVE to P4 (30.6 ac).`, the area the
boundary's, as in the approval text,
`Cows: STAY in P3.`, `Cows: NEEDS_INFO.`), where it stands (`Reply Y or N.` while it waits,
`Sends 07:40 unless you reply N.` on a timer, `Sent, 248/250 collars confirmed, 200 ft to go.`
once sent: collars not parked that applied its active boundary, and the sweep still left),
the one thing to check when the decision asks for it, then up to four reasons as the record
has them (left out once the farmer changed the call: a HOLD made from a STAY, or their own
boundary for the proposed one). When today's decision is still running, failed or missing, one
line says so (`Cows: no decision yet today.`). Then stale or missing data (`3 of 250 collars
silent for a day.` for collars that reported before; `2 of 250 collars not reported yet.` for
ones that never have, `Herd position from the farm record, not collars.`, `Imagery for P3 is 20
days old.`, `No field note in 7 days.`) and the lines other features add, in order. Numbers are in the
farm's units. `text` is the lines as one text: GSM-7 (curly quotes, dashes and accents made
plain, emoji left out), at most 480 characters, giving up the fourth and third reason first,
then stale-data lines, the second reason, other features' lines, the check and the first
reason; the call and where it stands always stay. MCP: `get_morning_brief { herd_id? }` (read).

**Questions** (`Brain::ask`, used by texting) get a short answer from a farm summary and read
tools, never `run_sql`: the Anthropic, OpenAI and compatible brains call up to 6 tools within
45 s; Claude Code reaches this server's `/mcp?scope=brain` with a token that lists and calls only
those tools; the hosted brain asks another server's `/v1/ask`; Codex and the heuristic don't
answer questions. Answers are plain text cut to `max_chars` at a sentence end. A compatible
server that refuses tools answers from the summary alone.

`/v1/ask` is the hosted side: the hosted key applies, and this server's own brain answers from
the `context` sent, with no tools. 401 bad key, 400 empty question, 409 when this server's brain
is itself `hosted`, 501 `{"error": "This server's brain doesn't answer questions."}` for Codex
and the heuristic, 503 brain not set up, 502 brain failed.

**The brief after a stopped move.** When today's decision is a MOVE (or HOLD) whose move someone
stopped before the target, where it stands reads `Stopped 610 ft short, 250/250 collars
confirmed.` (the distance through the farm's units), also the next morning.

## Alerts (op-alerts)

| Method | Path | Returns |
| --- | --- | --- |
| GET | `/api/alerts?status=&herd_id=&from=&to=&limit=` | `Alert[]`. `status`: `open` (unacked), `acked`, `resolved`, `all`; absent = open and acked, critical first, then newest. `from`/`to` (RFC 3339) bound `opened_at`; `limit` 1–1000, default 100 |
| GET | `/api/alerts/{id}` | `Alert` |
| POST | `/api/alerts/{id}/ack` | `Alert`; hand and up. Stops re-notification and escalation; acking again returns it unchanged; resolved → 409 |
| POST | `/api/alerts/{id}/resolve` | `Alert`; hand and up. Stays closed while its cause lasts; resolved → 409 |
| GET | `/api/alerts/rules` | `{ rules: RuleView[], policy: Policy, configured: string[], person_channels: ("sms"\|"whatsapp"\|"email"\|"push")[] }` |
| PUT | `/api/alerts/rules` | same; manager and up. Body `{ rules?: { <kind>: Partial<RuleConfig> }, policy?: Partial<Policy> }` (merge; `null` puts a rule's number back to its default and clears quiet hours) |
| GET | `/api/alerts/prefs` | `PersonPrefs[]`, every person; manager and up |
| GET | `/api/alerts/prefs/me` | `PersonPrefs` of the caller's person; 404 when the sign-in isn't a person |
| PUT | `/api/alerts/prefs/me` | `PersonPrefs`; hand and up. Body: JSON merge patch of `AlertPrefs` |
| PUT | `/api/alerts/prefs/{user_id}` | `PersonPrefs`; owner only |

```ts
RuleConfig { enabled: bool, severity: Severity, after_min?: number, threshold?: number, notify: bool }
RuleView   = RuleConfig & { kind, sentence /* "Collar silent for {n}" */, unit: "min"|"%"|"m"|"", cadence_s, default: RuleConfig }
Policy     { renotify_every_min: 30, renotify_max: 3, escalate_after_min: 15, group_window_s: 60, rollup_min: 4,
             herd_silent_share: 0.5, clear_after_min: 2, start_grace_min: 20, critical_window_s: 10,
             quiet_start?: "HH:MM", quiet_end?: "HH:MM" /* the farm's, farm time */ }
AlertPrefs { channels: ("sms"|"whatsapp"|"email"|"push")[] /* ["sms"] */, min_severity: Severity /* "warning" */,
             herds?: string[] /* absent = every herd */, muted_kinds: string[], quiet_start?, quiet_end? /* absent = the farm's */,
             critical_in_quiet: bool /* true */, on_duty: bool /* false */ }
PersonPrefs = AlertPrefs & { user_id, name, role: Role, sms_opt_out: bool, updated_at? }
```

Rules (`kind`, default severity, number, notify): `escaped` an open escape (critical) · `outside` outside
the herd's boundary ≥ 5 min with no escape running and not let go on this trip out (warning; critical
when the collar is silent too) · `silent` no report for max(20 min, 3 × its median report interval
over 24 h); held for `start_grace_min` after a server start (warning) · `herd_silent` more than
`herd_silent_share` of a herd's reporting collars silent, at least two (critical; takes in that herd's
`silent` alerts; once open it lasts while more than 80 % of that share is silent) · `low_battery`
< 20 % (warning, no texts; in the brief) · `boundary_not_applied` the herd's boundary in effect
≥ 10 min and the collar holds an older one (or rejected it), not escaped and not silent (warning) ·
`decision_waiting` a proposal unanswered 30 min, or a timer decision at once (warning; the 6-digit
approval code is only in its text, never in the API, the MCP tools or live events) · `move_stalled` a
sweeping move with no step for 15 min (warning; `data.staged` when it waits on a staged boundary) ·
`stragglers` a move left animals behind (info) · `drop_off` every fix (sampled every 5 min) within 4 m
of their median for 240 min (warning) · `gps_degraded` median accuracy over the last 10 min worse than
10 m, or no fix for 10 min while reports arrive (info, no texts). Parked collars and removed animals
never alert.

Keys are `<kind>:<subject id>`. Four or more collar alerts of one kind in one herd at once (`rollup_min`)
are one alert `<kind>:herd:<herd id>` (titled "31 collars outside P3", "5 collars GPS weak": a count
always with its noun, never read as a collar's label; `data.count`, `data.members`), which keeps its
members until the last clears; members already open resolve with `rolled_into`. Once people were told
about a rollup (a text or an ack), animals that join it are a new breakout when they are at least as
many as the told ones still in it: it opens again as a new alert with every member (the old one
resolves with `rolled_into` the new one) and is sent like any new alert. So an acked "6 outside P3"
with one animal still out texts "3 outside P3" when two more get out, and a breakout that keeps
growing texts again each time it doubles. A rollup closed by hand stays closed while animals it was
closed with stay out; animals out since then alert on their own, or as a new rollup of every member
once there are `rollup_min` of them. A key gone for `clear_after_min`, and at least two runs of its
rule (10 min for `drop_off`), resolves by itself (`resolved_at` without `resolved_by`); back within
that time it keeps its row; back after it resolved it opens a new row. `decision_waiting` resolves as
soon as the decision is answered. `data` carries what the texts need: `label`, `herd`, `paddock`,
`since`, …

Rules run on a 10 s tick (each on its `cadence_s`: `drop_off` 300 s, `low_battery` and `gps_degraded`
60 s) and early, after 2 quiet seconds, on bus `escape`, `decision`, `move`, `ack` and `boundary`
events; never on `fix` or `collar`.

Notifications are queued as `messages` (kind `alert`, `alert_id`, `decision_id` for decisions) for the
sender to deliver. A person gets an alert when its severity is at least theirs, its herd and kind are
theirs, and they can be reached over a configured channel: sms and whatsapp only to a verified phone
that hasn't texted STOP; with no Twilio of the farm's own, sms goes over the relay (channel `relay`,
address the phone); email only over the farm's own SMTP (the relay can't prove an address is the
person's); WhatsApp only with an approved template. The approval prompt (`decision_waiting`) goes only to
managers and the owner, who alone may answer it. When anyone matching is on duty, may answer it (OK
is for hands and up, Y or N for managers and up) and is not held by quiet hours, the first send goes
only to them; otherwise to everyone matching (those held get it when their quiet hours end). Warnings
wait `group_window_s` and go as one text per kind and herd ("3 outside P3: 214 031 118"); critical
waits `critical_window_s` (a breakout of 250 is one text); info never pushes. Quiet hours (the
person's, else the farm's) hold warnings until they end and let critical through unless
`critical_in_quiet` is off. A prompt with a deadline (a timer decision's `apply_at`, or the `opens_at`
of the strip a schedule call is about) goes after `critical_window_s` and through quiet hours like a
critical alert, unless those end at least 30 min before the deadline: then it waits for their end.
Past the deadline it is a plain warning. A prompt whose decision was answered before it went out is
resolved, not sent, and one answered while its message was queued is not delivered ("Resolved before it
could be sent."). Unacked critical alerts are sent again every `renotify_every_min` up to
`renotify_max` times and escalate every `escalate_after_min` to matching people of the next role up not
yet told (hand → manager → owner). The farm webhook (channel `webhook`) gets every notified alert once.

Texts are GSM-7, at most 160 characters, names cut to fit, numbers in the farm's units:
`214 outside P3, 200 ft N of east gate, 6m. Reply OK to ack` · `31 outside P3 since 06:12. Reply OK to
ack` · `Cows: 180 of 250 collars silent 25m. Check coverage or the server` · `Cows: move to P4 (30.6 ac,
3 d)? Reply Y or N. Code 4821`.

MCP tools: `list_alerts` (read; `status?`, `herd_id?`, `limit?`), `ack_alert` and `resolve_alert` (hand;
`id`). The morning brief's `attention` line lists what doesn't text: "Battery low: 031 14%, 118 16%.
GPS weak: 207".

**Someone else's alert prefs.** `PUT /api/alerts/prefs/{id}` is the owner's at the guard (people
ids are `usr_…`), so a manager is refused before the body is read; `PUT /api/alerts/prefs/me`
stays a hand's.

## Texting and delivery (op-alerts)

Farm side. `/api/notify/*` is the owner's; `/api/messages` is for managers and up (it shows phone
numbers).

| Method | Path | Returns |
| --- | --- | --- |
| GET | `/api/notify/channels` | `Channels` |
| PUT | `/api/notify/channels` | `ChannelsPatch` → `Channels`; 400 with the reason (a relay that refused says why). When the relay becomes how this server texts (it turns on or gets a new key or URL while the farm has no Twilio SMS, or Twilio goes while it is on), phones the relay hasn't verified for this key lose `phone_verified_at`, so Verify (a code from the relay) shows beside them again; phones it has keep theirs and get the dead-man flag by role |
| POST | `/api/notify/test` | `{ channel, to? }` → `{ ok, detail }` — sends now; without `to` Twilio checks the account and the relay lists its recipients. Push is tested per browser (`POST /api/push/subscriptions/:id/test`) |
| POST | `/api/notify/verify` | `{ user_id }` → `{ via: "sms"\|"relay", verified?: true }`; 400 no phone · 409 already verified or nothing can text · 429 within 30 s · 502 the provider's words |
| POST | `/api/notify/verify/confirm` | `{ user_id, code }` → `{ verified: true, phone_verified_at }`; 400 wrong or no code · 410 expired · 429 after 5 tries |
| GET | `/api/messages` | `?direction=in\|out&limit=&from=&to=&user_id=` → `MessageLog[]`, newest first (limit 100, at most 1,000) |
| GET/PUT | `/api/notify/hosting` | `Hosting` (PUT is a merge patch) |

```ts
Channels = {
  sms: { from? /* E.164, or a Messaging Service SID MG… */ },
  whatsapp: { from?, template_sid? /* HX…, one {{1}} body variable, used for alerts and briefs; replies go as text. Without it WhatsApp isn't offered for alerts or briefs (only replies within 24 h) */ },
  email: { host?, port /* 587 */, user?, from?, tls: "starttls"|"tls"|"none" },
  webhook: { url? },
  relay: { enabled /* only after the relay answered GET /v1/notify/recipients with 200 */, checked_at? },
  twilio_api_base /* "https://api.twilio.com" */,
  secrets: { name: "twilio_account_sid"|"twilio_auth_token"|"smtp_password"|"webhook_secret"|"hosted_url"|"hosted_api_key", set }[],
  configured: ("sms"|"whatsapp"|"email"|"webhook"|"relay"|"push")[],   // what can send now
}
ChannelsPatch = merge patch over the config (null clears) + { secrets?: { [name]: value | null }, relay?: { enabled } }
Hosting  = { enabled /* false */, per_key_minute /* 30 */, per_key_day /* 500 */, deadman_after_min /* 15 */ }
```

Anything that wants to reach a person enqueues a message (`op_core::messages::enqueue`); the sender
delivers it. It claims at most 10 queued messages at a time and 4 per channel, and a message is
sent once however many senders run. A send that may work later goes back in the queue: Twilio,
email and relay at 5 s, 30 s and 2 min; webhooks at 1 s, 5 s and 25 s; then `failed`. A provider
this server can't connect to at all (the farm's internet or DNS is down, the connection refused)
never saw the message, and neither did a relay answering 5xx (its proxy's 502 or 503 while it
redeploys or restarts), so that isn't counted as a try: the message stays `queued` and is tried
again after 5 s, then as often as every minute, for up to 6 h (then `failed`, "… can't be reached.
Gave up after 6 h."). An alert's text or email that had to wait (a minute or more) isn't sent once
its alert has resolved (`failed`, "Resolved before it could be sent."). A 4xx from
Twilio fails at once with Twilio's words (`"Twilio 21211: The 'To' number … is not a valid phone
number."`). Twilio texts are `sent` and read back at 30 s, 2 min and 10 min until Twilio says
delivered (`delivered`) or undelivered (`failed` with the reason), so failed deliveries show
without a public URL. A message for a channel that isn't set up fails ("SMS isn't set up.").

- **Twilio**: `POST {twilio_api_base}/2010-04-01/Accounts/{sid}/Messages.json`, basic auth, form
  `To`, `From` (or `MessagingServiceSid`), `Body`. WhatsApp uses `whatsapp:` addresses and, with a
  template and for anything but a reply, `ContentSid` + `ContentVariables {"1": text}`.
- **Email**: the farm's SMTP server, plain text, subject from the message (default "openpasture").
- **Webhook**: `POST url` with `{ "type": "alert", "alert": Alert, "text" }` for an alert (else
  `{ "type": "message", "message": MessageLog }`) and
  `x-openpasture-signature: t=<unix>,v1=<hex HMAC-SHA256(webhook_secret, "<t>.<body>")>`. Check it
  over the raw body, e.g. `printf '%s.%s' "$t" "$body" | openssl dgst -sha256 -hmac "$secret"`, and
  refuse an old `t`. A 2xx is `delivered`; 408, 429 and 5xx are retried.
- **Relay**: `POST {hosted_url}/v1/notify` with `Authorization: Bearer <hosted_api_key>` (the
  hosted brain's URL and key; the URL defaults to `https://api.openpasture.dev`). The message id is
  the idempotency key, so a retry is sent once. An address with `@` goes as email, else SMS. A
  text that asks the person about a decision (the decision's own text, a brief that asks, a LATER
  reminder, a reply naming what waits) goes with `prompt: true`. People are offered, and alerts
  and briefs go, by the relay only as SMS: the relay texts only addresses proven to it, and the farm
  can prove phones, not email addresses, so email needs the farm's own SMTP.

**Phone verification.** A person's phone gets texts only once it is proven by a 6-digit code:
through the farm's own SMS, else through the relay (which texts its own code). The code text is
the first text a number gets: `openpasture code 123456. Reply STOP to opt out.` Codes work for 10
minutes and 5 tries, one new code per 30 s; they are stored hashed together with the phone they
went to (a code sent to an old number never proves a new one) and the message log keeps the text
with the code masked. Changing a phone clears its verification. The relay texts only phones proven
to it for this server's key, so when the relay becomes how the farm texts (turned on, a new key or
URL, or the farm's own Twilio removed) phones it hasn't proven lose their verification here and
Verify (a relay code) shows beside them again; phones it has keep theirs, with the dead-man flag set
by role. A phone the relay later refuses as not verified (403 "That recipient isn't verified.") is
unverified the same way.

Relay host side (a server with `notify.hosting.enabled`, texting for the `oph_` keys it issued from
its own channels):

| Method | Path | Returns |
| --- | --- | --- |
| POST | `/v1/notify` | `{ idempotency_key, channel: "sms"\|"whatsapp"\|"email", to, text, subject?, kind?, prompt? /* the text asks about a decision */ }` → 202 `{ id, status: "queued"\|"duplicate" }` |
| POST | `/v1/notify/recipients` | `{ channel, to, deadman? }` → 202 `{ status: "sent"\|"verified" }` (texts or emails a code) |
| POST | `/v1/notify/recipients/verify` | `{ channel, to, code }` → 200 `{ verified: true }`; 404 no code · 400 wrong · 410 expired · 429 after 5 tries |
| GET | `/v1/notify/recipients` | `[{ channel, to, verified_at?, deadman }]` for the calling key |

Every `/v1/notify*` call: 401 without a key this server issued, 403 while hosting is off. `POST
/v1/notify` also: 403 recipient not verified, 409 when this server itself sends through a relay
(loop guard), 503 when it can't send that channel, 429 over `per_key_minute` or `per_key_day`
(codes count too). A repeated idempotency key is answered `duplicate` and sent once.

## Texts in and the morning brief (op-alerts)

People on the farm answer and ask by text. `/api/texting*` is the owner's.

| Method | Path | Returns |
| --- | --- | --- |
| GET | `/api/texting` | `Texting` |
| PUT | `/api/texting` | merge patch over `TextingConfig` → `Texting`; 400 `poll_s` 5–300 · `approve_window_h` 1–72 · `brief.time` HH:MM. The read-only parts may be sent back and are ignored |
| PUT | `/api/texting/people/{id}` | `{ brief: bool }` → `PersonTexting`; 404 no such person |
| POST | `/hooks/twilio/sms`, `/hooks/twilio/whatsapp` | Twilio's webhook (form) → 204; 403 bad or missing signature, another Twilio account, no public URL, or texting in off |
| GET | `/v1/notify/inbox` | relay host: `?since=<cursor>&wait=<s ≤ 25>` → `Inbox`; 401 unknown key · 403 hosting off · 400 bad cursor |

```ts
TextingConfig = { inbound /* true */, poll_s /* 10 */, approve_window_h /* 12 */, brief: { enabled /* false */, time /* "06:30", farm time */ } }
Texting = TextingConfig & {
  inbound_mode: "webhook" | "polling" | "relay" | "off",   // read-only
  hooks?: { sms?, whatsapp? },                              // webhook mode: the URLs to give Twilio
  checked?: { at?, ok_at?, error? },                        // polling / relay: the last check
  people: PersonTexting[],
}
PersonTexting = { user_id, brief /* gets the brief on their alert channels, push included */, sms_opt_out /* texted STOP */, push /* a browser of theirs takes notifications */ }
Inbox = { messages: [{ id /* rin_… */, channel: "sms"|"whatsapp", from /* E.164 */, text, at }], cursor }
```

**How texts come in.** The farm's own Twilio decides: with `server.public_url` set, Twilio posts
each text to `{public_url}/hooks/twilio/sms` (or `/whatsapp`); set that URL as the number's
"A message comes in" webhook. The request must carry `X-Twilio-Signature` = base64(HMAC-SHA1(auth
token, URL + every POST parameter name and value, sorted by name)); the URL is always
`public_url` + path + query string, never the Host a proxy passes on (the default port may be
there or not). Without a public URL (a farm behind NAT) the server reads
`GET {twilio_api_base}/2010-04-01/Accounts/{sid}/Messages.json?To=<number>&DateSent>=<yesterday>`
every `poll_s` seconds instead (a Messaging Service sender is read whole, inbound only). Without
its own Twilio, a farm with the relay on long-polls the relay's inbox. Each text is taken once (by
`MessageSid`, or the relay's id) and stored in `messages` (`direction: "in"`, `kind: "inbound"`,
status `received`, or `ignored` with the reason in `error`). Texts that arrived before polling
began for a number are never acted on. Replies are queued with `kind: "reply"` on the channel the
text came in on.

**Who.** Only a verified phone of an enabled person counts; unknown numbers, unverified phones and
anyone who texted STOP get no reply (`ignored`). A 6-digit code texted back confirms a pending
verification ("Phone verified. Reply STATUS any time.").

**Texts** (case-insensitive; a command is the whole text, so "no thanks" is a question):

| Text | Needs | Does |
| --- | --- | --- |
| `Y` `YES` `SI` `SÍ` `APPROVE` / `N` `NO` `REJECT` [code \| number] | manager | answers a decision (`cycle::respond`, recorded as `{via: "text", user_id, name}`). A bare Y or N answers the decision the newest text asking this number about one was about, while it still waits and no other text in the reply window asked about another that still waits (then the numbered list); when it was answered or replaced, or nothing asked, nothing is decided and the reply names what waits now, with its code ("Cows: move to P2 was replaced. Cows: move to P3? Reply Y or N"), which the next Y answers; several waiting → a numbered list, `Y 2` picks (a number with no list texted gets the list) |
| `LATER` [code \| number] | manager | the approval prompt again in an hour (the decision's own timer is unchanged); not sent if by then the person texted STOP, was switched off, isn't a manager, or that number isn't their verified phone |
| `OK` | hand | acks the alerts the last alert text to that person covered; a decision's own text is passed over (it takes Y or N) |
| `STATUS` | anyone | each herd: head, paddock, a running move, open alerts, what waits for an answer |
| `WHERE IS <tag>`, `WHERE <tag>` [herd] | anyone | the last fix in words, its age and `https://maps.google.com/?q=<lat>,<lon>`. A tag used in more than one herd gets one line per herd (no link) and "Add the herd for a map link, like WHERE 105 Cows."; `WHERE 105 Cows` or `WHERE 105 in Cows` picks |
| `STOP MOVE` [code \| number] | manager | stops the running move where it is |
| `STOP` / `START` | anyone | opts out / in (Twilio's words mirrored: STOPALL, UNSUBSCRIBE, CANCEL, END, QUIT, REVOKE, OPTOUT; UNSTOP, and YES for a number that opted out). No reply on SMS, where Twilio confirms |
| `HELP`, `INFO` | | Twilio answers; nothing from us |
| anything else | anyone | the farm's brain answers with read tools (never `run_sql`), ≤ 320 characters on SMS, 1,000 on WhatsApp; a brain that doesn't answer questions → the list of texts. One question per person at a time and 20 an hour, 2 at once on the farm (the rest wait their turn); a question over a limit isn't asked, the first one over it is told why ("One question at a time. …", "That's 20 questions this hour. …"), the rest are logged `ignored` |

A Y, N or STOP MOVE without the decision's 6-digit code counts only within `approve_window_h` of
our last alert or brief to that number (replies don't count, so texting us can't open the window);
after that the code from the approval text is needed ("Y 482193"; 4-digit codes from before still
read). A code names the decision whose newest `decision_waiting` alert carries it, also after a
hand resolved that alert while the decision still waits, and only from a phone that decision's
text went to in the last 24 h (or `approve_window_h`, when longer). Each code tried is counted
before it is looked at: five in an hour from one number (a right code gives its try back) and
codes from it stop counting for the hour. On a relay host, other farms' texts (idempotency keys `relay:…`) never open its own farm's
window or ask about its decisions.

**The morning brief.** At `brief.time` farm time (while `brief.enabled`), everyone with the brief on
gets each of their herds' brief (`GET /api/brief`'s `text`, ≤ 480 characters) on every way their
alerts reach them. Once a farm day; a server that was down then sends it within two hours, not
later. A brief opens the reply window like an alert, and a bare Y or N to a brief that asks
("Reply Y or N.") answers the decision it asked about. Only managers and up are asked: a hand's or
viewer's brief says where the decision stands without asking ("Sends 07:40.", "Waiting for an
answer.") and is not an asking text (no `decision_id`, not `prompt` on the relay).

**The relay's inbox** (host side). A text to the relay's number reaches only farms whose key has
that number verified, and of those the one it answers: a Y, N, LATER or STOP MOVE with a decision's
code goes to the farm whose text carried "Code 4821"; a bare Y, N or LATER goes to the one farm
that asked the person about a decision (`prompt: true`) in the last 12 h, and when more than one
did, the host answers itself: "More than one farm asked you. Add the code from the text you mean,
like Y 4821.". A bare STOP MOVE goes to the farm when the number has only one; with more, the host
answers "More than one farm texts you. Add the code from the move's text, like STOP MOVE 4821, or
stop it in the app." (a decision prompt says nothing about whose move it is); STOP MOVE and a
number goes to the farm whose reply (the list) was the host's last to that number. OK goes to the
farm whose alert (`kind: alert`) was the host's last to that number; anything else to the farm
whose text to that number was the host's last. The host's own farm
counts as one of them when it has a verified person with that phone; a key that only asked to
verify the number, or was deleted, never does. STOP and START go to every key that has the
number (Twilio opts a phone out per sender number, so STOP to the shared number stops every farm on
it); a 6-digit code from a recipient being verified is tried against every key's pending code for
that number and verifies, and goes on to, the key whose code it is (a wrong one uses a try of each). The
long-poll waits up to `wait` seconds for a text; rows up to the `since` a farm sends back are
delivered and deleted. **Dead-man**: a key that polled before and has been quiet for more than
`notify.hosting.deadman_after_min` texts its `deadman` recipients once per outage ("openpasture:
Test farm hasn't checked in for 16 min. Its power or internet may be down.").

## Web Push (op-alerts)

Alerts and the morning brief as notifications on a phone (the app installed from its manifest) or
in any browser that can take them, free and without Twilio. Only while the server is reached over
https (`server.public_url` or a tunnel): browsers subscribe to push, and install the app, only from a
secure origin. On an iPhone only the app added to the Home Screen can subscribe (iOS 16.4+).

Every role may `POST`/`DELETE` its own subscriptions (and test them); `PUT /api/push/settings` is the
owner's. Turning alerts on in a browser adds `push` to that person's alert channels (their prefs
decide severity, herds, muted kinds and quiet hours as for texts); each subscription is its own
address, so one alert reaches every browser the person turned it on in.

| Method | Path | Returns |
| --- | --- | --- |
| GET | `/api/push` | `PushView`; makes the farm's VAPID key the first time it is asked for over https |
| POST | `/api/push/subscriptions` | a browser's `PushSubscription.toJSON()` (`{ endpoint, keys: { p256dh, auth }, expirationTime? }`) → 201 `MySubscription`; the same endpoint again updates its keys and owner. 400 an endpoint that isn't https (plain http only to a push service on this machine, asked from this machine; asked from anywhere else, https on port 443 at a public address: not this machine, a private, shared or link-local network) or keys that aren't a browser's (`p256dh` a P-256 point, `auth` 16 bytes) · 409 not over https, or no person to send to (a local owner who isn't in People). A person keeps their newest 10 |
| DELETE | `/api/push/subscriptions/:id` | 204; your own (the owner: anyone's), else 404 |
| POST | `/api/push/subscriptions/:id/test` | `{ ok, detail }` — "openpasture test." to that browser now, recorded in `/api/messages` |
| PUT | `/api/push/settings` | `{ enabled?, new_keys? }` → `PushView`. `enabled: false` sends nothing by push (subscriptions stay); `new_keys: true` makes a new key pair and drops every subscription (browsers turn alerts on again) |

```ts
PushView = {
  available: boolean,          // over https and enabled: browsers may subscribe
  enabled: boolean,
  reason?: string,             // why not, when not available
  vapid_public_key?: string,   // base64url uncompressed P-256 point: PushManager.subscribe's applicationServerKey
  key_set: boolean,            // the vapid_private_key secret exists (never its value)
  mine: MySubscription[],      // yours, oldest first
}
MySubscription = { id /* psh_… */, endpoint, created_at, last_ok? /* the push service last took a message for it */ }
```

- Channel `push` is in `configured` (`/api/notify/channels`, `/api/alerts/rules`) while the server is
  reached over https, `push.enabled` is on, the key exists and at least one browser is subscribed;
  `person_channels` then offers it. A `push` message's `address` is the subscription id.
- A message goes as one aes128gcm record (RFC 8291) with a VAPID JWT (RFC 8292; `aud` the push
  service's origin, `exp` 12 h, `sub` the farm's https address), `TTL` 4 h for alerts (a question that
  goes ahead by itself: until then, if sooner), 12 h for the brief, 1 h for a test, `Urgency: high` for alerts, and the alert id as `Topic`. The payload the
  service worker shows: `{ title /* the farm's name */, body, tag /* alert id */, url /* "/#/map?alert=<id>" */, alert_id?, herd_id?, asks? }`;
  a waiting decision has its question as `title`, its reasons (else the farm's name) as `body` and `asks: true`;
  the body is the text without its texting instructions ("Reply OK to ack", "Reply Y or N. Code 4821").
- 404 or 410 from the push service: the browser dropped it; the subscription is removed and the
  message fails "That phone stopped taking notifications.". 408, 429 and 5xx are tried again (5 s,
  30 s, 2 min); a push service that can't be reached at all waits as texts do. A redirect is
  never followed (by any channel: a 3xx is the answer, so push fails "refused it (307)"), and a
  push service's name is only connected to at a public address.
- Settings: `push` = `{ vapid_public_key?, enabled /* true */ }`; secret `vapid_private_key` (PKCS#8,
  base64url). `push_subscriptions` holds personal data and is not in `/api/sql`.

## Analytics (op-analytics)

| Method | Path | Query | Returns |
| --- | --- | --- | --- |
| GET | `/api/tracks` | `collar_id?&herd_id?&from&to&max_points` | `Track[]` |
| GET | `/api/analytics/health` | `herd_id\|collar_id&from&to&bucket` | `CollarHealth[]` |
| GET | `/api/analytics/behaviour` | `herd_id&collar_id?&from&to` | `Behaviour[]`; with `collar_id`, that collar's row only, read from its own fixes (the animal page) |
| GET | `/api/analytics/heatmap` | `herd_id&from&to&cell_m?&normalize?` | `[lon, lat, weight][]` |
| GET | `/api/analytics/pasture` | `herd_id?&from&to` (default 90 days) | `PaddockPasture[]` |
| POST | `/api/sql` | `{ query, limit? }` (manager) | `{ columns: string[], rows: any[][], ms, truncated? }`; no table functions (`range`, `generate_series`), no recursive CTEs, none of the scalar functions that make a value bigger than what they read (`repeat`, `lpad`, `rpad`, `replace`, `regexp_replace`, `array_repeat`, `array_resize`), a query of at most 16 KB, 256 MB for a query's joins, sorts and aggregates ("resources exhausted" past it), an answer of at most 8 MB of JSON (`truncated` past it), two queries at a time (503 after waiting 5 s), 20 s each (408) |
| GET | `/api/export` | `table&format=csv\|geojson\|parquet&from&to&collar_id?&herd_id?` | file download |

`from`/`to`: RFC 3339, `YYYY-MM-DD`, `now`, or relative (`-24h`, `-7d`, `-30m`, `-2w`); default
the last 24 h. `bucket`: `10m`, `1h`, `1d` or seconds; default the smallest step giving at most
150 buckets (at most 2,000 when `bucket` is given, else 400) over the span the collars can have data for (health clips `from` to when the first of
its collars was linked, at least ten minutes, and `to` to now), so a herd linked an hour ago gets
one-minute buckets. Values with no data behind them are `null`, never estimated.

```ts
Track        { collar_id, points: [lon, lat, t_unix_seconds][] }   // first fix per time bucket + the latest
HealthPoint  { t, fixes, fix_rate /* 0-1 */, acc_p50, acc_p95, sats, cn0?, ttf_s?, battery /* 0-1 */, cues }
CollarHealth { collar_id, name, herd_id, animal_id, bucket_s, cadence_s, summary: HealthPoint,
               ack: { version, status, reason, at } | null, points: HealthPoint[] }
Behaviour    { animal_id, collar_id, tag, name, fixes, distance_km, paddock_hours: Record<paddock_id, number>,
               outside_hours, days: string[], cues_per_day: number[], cues,
               learning: { slope_per_day, trend: "falling"|"rising"|"flat" } | null }
PaddockPasture { paddock_id, name, area_ha, status, grazing_days, rest_days, pressure /* AU-days/ha */,
               au_days, last_grazed, ndvi, herds: string[] }
```

Battery history is op-ingest's `health` table (one row per report). `ndvi` is the latest
imagery NDVI mean from the paddock's land reports (so only with the land provider key;
open data has no imagery). SQL is one read-only `SELECT`/`WITH`/`EXPLAIN` over
`fixes`, `cues`, `health`, `acks`, `boundaries`, `decisions`, `collars` (no `key_hash`), `animals`,
`paddocks`, `herds`, at most 10,000 rows, 20 s. A query loads at most 100,000 rows per record
table and the newest 500,000 hot (SQLite) rows per telemetry table, plus the Parquet days. Export `table` is any of those or `tracks`;
GeoJSON works for `fixes`, `cues`, `tracks`, `paddocks` and `boundaries`.

## Map layers, measured heights (op-engine)

| Method | Path | Body / query | Returns |
| --- | --- | --- | --- |
| GET | `/api/layers/paddocks` | | `{ as_of, paddocks: PaddockLayer[] }` from the record and cached land reports only (never fetches) |
| GET | `/api/paddocks/:id/heights` | `?limit` (default 50, at most 500) | `Height[]` newest first |
| POST | `/api/paddocks/:id/heights` | `{ height_cm, residual_cm?, at? }` (hand and up) | 201 `Height` |

```ts
PaddockLayer { paddock_id, grazing?: true /* a herd with head is in it now */, rest_days?, last_grazed?,
               ndvi?, ndvi_at? /* YYYY-MM-DD of the imagery */,
               drought?: { category: "D0"|"D1"|"D2"|"D3"|"D4"|null /* null: not in drought */ },
               flood?: { in_floodplain: boolean, zone?, risk?: "medium"|"high" /* 3-day forecast */ } }
Height       { id /* hgt_… */, paddock_id, at, height_cm, residual_cm?, by: Actor, created_at }
```

A field is absent when nothing is known. Rest days count from when any herd last grazed the
paddock (applied moves, collar days, rolled-up and imported history, `grazed_until`; a paddock
with a herd in it now is 0). Collars graze a paddock on a UTC day when at least 1/24 of the
herd's tracked day is in it (fixes for hot days, dwell for rolled-up and imported ones), the
pasture history's rule; fixes across a fence from a herd next door, or one animal that wandered,
don't count. NDVI, drought and flood come from the newest cached land report:
they need the land provider key (open data has only weather), so without it they are absent.

A height is measured in the paddock (cm, over 0 and at most 300; `residual_cm` is what was left
behind, at most `height_cm`; `at` defaults to now and can't be in the future). `by` is who recorded
it. The newest height measured in the last 21 days replaces the imagery estimate in the grazing
signals (and so in strips, schedules and the pre-send check); older ones stay listed but no longer
count. Nor does one taken before a herd grazed the paddock (more than an hour after it: a stay with
head on the farm record that ended after it, by a move or by the herd being emptied there, a later
`grazed_until`, or a collar grazing day there, as for rest days): the grass it measured has been
eaten. Away from the herds a `residual_cm` is what stands; in a paddock a herd with head is in now,
`height_cm` is the grass ahead of it. A herd with no head (the Training herd once its animals went
back) grazes nothing: its paddock isn't grazed now for rest days, the Rest layer or heights.

Shapes elsewhere:
- `Signals.paddocks[]` has `grazing_days` (days this paddock's forage feeds the herd: 60 % of
  standing forage above a 3 inch residual at 11.8 kg DM per AU a day, capped at 365) and
  `last_grazed`.
- `forage` (in `/api/signals` and the decision context) carries `source: "measured"` with
  `height_cm` and `measured_at` when a height counts. When the paddock's land report shows snow
  deeper than 2 cm or a 7-day mean air temperature under 5 °C, imagery forage is withheld:
  `height_inches`, `available_kg_dm_per_ha` and `source` are null and `reason` is `"snow"` or
  `"dormant"`. A measured height still counts.
- The open-data weather section has `current.snow_depth_cm` and `history[].temp_mean_c`.
- `POST /api/farm` sets `settings.units` from the farm's time zone: imperial in US zones, metric
  elsewhere. Only at creation; moving the farm later leaves the units alone.

**Rest days at 250 collars.** "Last grazed" for signals, the decision context and
`GET /api/layers/paddocks` reads per-day summaries kept by triggers: `fix_paddock_days` (hot
fixes per herd, UTC day and paddock) and `paddock_day_dwell` (rolled-up and imported dwell per
herd, date, paddock), a few rows per paddock and day, not the herd's hot fixes or the collar days
(`fix_paddock_last` is gone); the herd's position over the last
day reads at most 20,000 fixes, sampled per collar and time bucket by index seeks when the day
holds more. No response shape changes.

## Land data (op-engine)

Elevation, soil, flood zones, weather, trees and satellite greenness for this farm's ground, imported onto one grid and
kept in the farm's database, and the standing grass modelled from them. Drawing the farm boundary starts it; nothing is asked of anyone before that.

| Method | Path | Body / query | Returns |
| --- | --- | --- | --- |
| GET | `/api/land-data` | | `{ boundary: bool, grid: { bbox, cell_m, nx, ny } \| null, sources: LandSource[], grass: date \| null /* modelled to */, satellite: { passes, first, last } }` |
| POST | `/api/land-data/refresh` | (manager) | 202; every source is asked again. 409 without a farm boundary |
| GET | `/api/land-data/area` | `?paddock_id` or `?geometry=<GeoJSON Polygon>` | `AreaLand & { area_ha, notes, sources, grass_model? }`; 404 off the grid |
| GET | `/api/land-data/layers/:name` | `elevation`, `slope`, `aspect`, `wetness`, `soil`, `flood`, `ndvi` (`?date=YYYY-MM-DD`, default the latest), `grass` (kg/ha), `grass_green` (the share of it that is green) or `leaves` (how green beside the greenest of the year before, 1 in full leaf); the last three `?date=`, default today | `{ name, meta, bbox, cell_m, nx, ny, values: (number \| null)[] }`, row by row from the north-west corner |
| GET | `/api/land-data/passes` | | `{ date, clear /* share of the grid seen */ }[]`, the satellite days `ndvi` can show, oldest first |
| GET | `/api/land-data/grass` | | `GrassModel & { days: date[] }`, the days `grass` can show, oldest first: 90 back to 7 ahead (every second or third on a very big farm). 404 before there is an estimate |
| GET | `/api/land-data/trees` | | `{ bbox, width_m, height_m, trees: [east, south, height, crown, evergreen][] }`: each tree standing on the grid, in metres from its north-west corner, `crown` a radius, `evergreen` 0 or 1. 404 before they are imported |

```ts
LandSource = { source: "elevation"|"soil"|"flood"|"weather"|"trees"|"satellite", provider,
               status: "pending"|"importing"|"ready"|"unavailable"|"failed", reason?,
               done?, total? /* satellite days, while importing */, checked_at?, updated_at? }
AreaLand = { covered /* share on the grid */,
  terrain?: { elevation_min_m, elevation_max_m, slope_mean_pct, steep_share /* over 15 % */,
              faces: { north?, east?, south?, west?, flat? } /* shares */, wet_share },
  soils?: { share, key, name, drainage?, flooding?, available_water_cm?, production_kg_ha_yr?,
            pasture_kg_ha_yr?, ecological_site? }[],
  flood?: { share, kind: "floodway"|"high"|"moderate"|"undetermined", zone /* FEMA's letters */ }[],
  greenness?: { latest?: Seen, usual_ndvi?, usual_passes, recent?: Seen[] /* last 90 days */ },
  grass?: { date, open_share, standing_kg_ha, likely_low_kg_ha, likely_high_kg_ha, p10, p90, above_residual_kg_ha /* over 3 in */, green_share,
            growth_kg_ha_day /* mean of the last week */, eaten_kg_ha_week, soil_water_share,
            held_by?: "cold"|"heat"|"dry soil", in_a_week_kg_ha? /* forecast weather, left ungrazed */,
            days?: [date, kg_ha][] /* area route and describe_land only */ } }
GrassModel = { date, kg_ha_per_cm /* standing grass a cm of height, to draw it */, weather_holds?: "cold"|"heat", last_pass?: date,
  check: { passes, green_seen_kg_ha, off_kg_ha, bias_kg_ha, unchanged_off_kg_ha, beats_no_change } }
Seen = { date, ndvi, p10, p90, clear }
```

- **Grid.** Square cells over the boundary and 500 m around it (water runs in from uphill of the
  fence): 10 m, or 20 or 30 m on a farm too big for a million cells. A boundary edited while at
  least 250 m of margin is left keeps the data; past that everything is imported again.
- **Elevation** is USGS 3DEP (United States), sampled at 2 m where the farm's size allows and averaged per cell. Slope,
  aspect and a topographic wetness index come from it. `wet_share` is the part of an area in the
  grid's wettest tenth by that index: where water gathers, not whether it is wet now.
- **Soil** is USDA's SSURGO survey (United States). `production_kg_ha_yr` is its estimate of a
  normal year's whole growth on rangeland, and `pasture_kg_ha_yr` of a normal year's yield as pasture
  or grass hay (the better of the two). Neither is standing grass.
- **Flood zones** are FEMA's National Flood Hazard Layer (United States, where it is digital). `high` is
  under water in the flood with a 1 % chance each year, and `floodway` is that flood's current; `moderate`
  is up to a 0.2 % chance, or behind a levee. An empty list means minimal hazard; no `flood` at all means
  there is no map. Small creeks are often not mapped: `soils[].flooding` says more there.
- **Satellite** is Sentinel-2 at 10 m, anywhere: three years of days whose images are under 60 %
  cloud, then a look for new ones every 12 hours. Cells under cloud, shadow, snow or water are
  unknown. `latest` is the newest day that saw at least half the area; `usual_ndvi` is the mean
  within 15 days of today's date in past years. NDVI is greenness, not grass height or mass, and
  the grazing signals' `forage` doesn't use it.
- **Weather** is Open-Meteo, daily: three years back and a week ahead, asked again every 6 hours for
  the farm's middle to a hundredth of a degree.
- **Trees** are found once in the canopy height map of Meta and the World Resources Institute (v2,
  worldwide, pixels of about 1 m, whole metres, CC BY 4.0), read from photos taken over some years:
  around 2015 to 2019 on the farm this was checked on. A tree is a top at least 3 m high and the canopy
  around it. One is left out once a year of passes never saw its ground greener than 0.35 (felled and
  built on), and is evergreen when its ground stays at least 0.72 as green in winter as at its greenest.
  A tree felled for pasture still shows, and one planted since doesn't. Beside USGS lidar of one farm
  the map was 2.6 m low on average (typical miss 3.3 m); inside a wood the single trees are a likely
  layout, not a survey. At most 60,000 are kept: a big wooded farm gets fewer and wider ones.
- **Grass** is an estimate, not a measurement: standing dry matter, green and dead, per cell inside the
  boundary and the paddocks, for UTC days. Growth is light caught by green leaf, held back by cold,
  heat and dry soil, scaled so an average ungrazed year grows what USDA says the soil does as range,
  or else what it yields as pasture and the third that is never harvested. Each
  herd's day of eating (11.8 kg an animal unit, less logged feed) comes off the cells its collars were
  in, else evenly off the paddock imported positions or the farm record have it in. Each clear pass
  moves green toward what its NDVI saw, and everything standing toward what its two shortwave infrared
  bands saw (NDTI, which dead grass shows in too), so grazing or mowing nobody recorded still counts. A
  measured height sets what stands. When the grass wakes, the warmth it likes (fescue or bermudagrass)
  and how it dies back are fitted weekly to the farm's own passes once there are 30.
  It is made whole from the records each hour, and when a source, pass or height arrives.
  `check` compares, over the past year, the green modelled for the day of each pass with what the pass
  then showed: `off_kg_ha` is the mean miss of a cell, `unchanged_off_kg_ha` the miss had nothing
  changed since the pass before, and `beats_no_change` whether the model did at least 5 % better than that.
  `likely_low_kg_ha` to `likely_high_kg_ha` holds what really stands about four times in five: half to
  1.55 times the estimate, closer for 60 days after a measured height, wider when no pass has seen the
  ground for a month. That is how far off it was on 1,016 measurements of grazed plots in Colorado from
  2020 to 2023 that it was not fitted to (mean miss 222 kg/ha where 696 stood, 8 low on average;
  USDA-ARS, doi 10.15482/USDA.ADC/31271986). Humid and heavy pastures haven't been checked; wet ground
  reads somewhat high.
  Ground that ESA's WorldCover map (10 m, 2021, CC BY 4.0) has as trees, buildings, water or mangrove
  grows none: `open_share` is the rest, and the other figures are per hectare of that.
  The decision context has it per paddock in `land.paddocks[id].grass` and `land.grass_model`; the
  grazing signals' `forage`, feed budgets and strip sizes don't use it.
- A source that fails is tried again after an hour and holds up no other. `unavailable` means it
  has nothing for this ground.

## Land library (op-engine)

What is on record about the farm's ground beyond its own land data, now or on any past day: weather
alerts, drought, rain and temperature, satellite photos, and the records of the place: grass grown by
year, deeds, crops, fires, old maps and more. It comes from Firecrawl Alexandria with the farm's own key
(next section). Once there is a key and a farm boundary the server asks by itself and keeps it current,
unless `automatic` is off.

| Method | Path | Body / query | Returns |
| --- | --- | --- | --- |
| GET | `/api/library/land` | `?paddock_id` (id or name) or `?geometry=<GeoJSON Polygon>`, else the farm; `?date=YYYY-MM-DD`, else now; `?layers=drought,climate`; `?kinds=crops,old_maps`; `?brief=true` as an agent reads it: no long series, with `notes` | `Look`. Never spends |
| POST | `/api/library/land` | `{ paddock_id? \| geometry?, date?, layers?, kinds?, again? }` (manager) | `Look`, after asking for what is missing. Answers within about 3 s; while `asking`, read it again. `again` also asks for what is still fresh |
| GET | `/api/library/photos/:id` | | the PNG |
| POST | `/api/library/research` | `{ q }` (manager) | `{ guides, papers, credits, failed }`: university extension guides and research papers, each `{ title, summary, url, from, year }` |
| POST | `/api/library/ask` | `{ question, paddock_id?, date? }` (manager) | 202 `{ id }`. The farm's brain answers, looking further with the tools below. 409 when the brain can't |
| GET | `/api/library/ask/:id` | (manager) | `{ id, done, steps: string[], answer, error }`; kept in memory, the last 50 |

```ts
Look = { scope: { kind: "farm"|"paddock"|"shape", id, name, area_ha }, date, today,
  land?: AreaLand, land_on_day?: { seen?: Seen, seen_days_away?, standing_kg_ha?, weather? },
  needs?: "boundary"|"key",
  layers: Record<"alerts"|"weather"|"drought"|"place"|"climate"|"photos"|"records", Layer>,
  missing?: { layers, credits /* about */ }, credits: { daily, left }, asking: bool,
  refused?: { code, message, url? } /* POST: why nothing was asked (no key, the daily limit) */ }
Layer = { status: "hit"|"empty"|"asking"|"not_asked"|"error"|"no_coverage"|"not_yet",
          reason?, action_url?, asked_at?, sources?: { name, url }[], of?: "farm", data? }
```

- Only `hit` and `empty` (looked, and there is nothing) are facts about the land. `not_yet`: Alexandria
  doesn't have it yet. `action_url` is where a person on the Firecrawl account settles something, such as
  a source's terms: openpasture never accepts terms for them.
- `alerts` is for now only; `weather` only for a past day the farm's own weather doesn't reach (from
  1940). `drought` is weekly by county since 2000, `climate` monthly since 1895 against 1991 to 2020,
  `photos` since November 2016.
- Layers are for the farm and its county. `records` is for a point inside the ground asked about and the
  land round it; a paddock nobody asked about by itself shows the farm's, with `of: "farm"`.
- `records` is `firecrawl/place/history`. Until Alexandria's catalogue lists it, its status is `not_yet`.
  Its `data`:

```ts
Records = { location: { radius_m, parcel?: { id, assessor_address? }, jurisdiction? },
  layers: Record<Kind, { status, reason?, about, group, note?, known_dates?: { from, to }, missing_years?: string[],
                         asked_at, new_since?, total, records: Record[], nearby: Record[] }>,   // looked up
  more: { name: Kind, group, about, from, to, credits /* about */, new_since? }[],    // can be, for a price
  elsewhere: { name: Kind, group, about, covers }[] }                     // no source here
Record = { summary, data?, describes: { from, to, basis }, match, days_away?, evidence?,
           source: { name, url, license?, retrieved_at } }
```

- The kinds are Alexandria's own, from its free list for that spot, read again each day. A kind or a source
  it adds shows up by itself, with `new_since` for 60 days, and a kind already looked up is looked up again
  when a source is added to it.
- Without `kinds` a lookup gets those that matter most to a grazier, up to 75 credits together; now (not
  on a day) also kinds this version has never heard of, up to 25; and what somebody looked up by name
  before. `kinds` looks up exactly those. Each kind is a call of its own, so one slow or failed source holds up no other.
  `weather` and `soils` are left out: the farm has its own.
- On a day, only what is under `records` is about that day: `nearby` is from other dates. Without a day
  they are all there are, newest first. `brief` keeps 8 of each kind unless `kinds` names it; `total` says
  how many there are. Show `source.name` and `source.license` with a record.
- What never changes is asked for once. Alerts are asked again after 12 hours, the drought map after 4
  days, photos after 6, this year's drought after 7, recent months after 20, and the records of the place twice a year, or after 30
  days when a kind had nothing or one of its sources couldn't be read.
- What fails is tried again by itself, and the last good answer stays until a better one comes: after an
  hour, or a day when the try may have cost something or Alexandria has changed the tool.

## Alexandria (op-engine)

[Firecrawl Alexandria](https://docs.firecrawl.dev) is a library of outside data tools. Every request goes
through this server with the `firecrawl_api_key` secret, is on record with who made it and what it
cost, and counts toward the farm's daily limit. `FIRECRAWL_API_URL` points it elsewhere.

| Method | Path | Body / query | Returns |
| --- | --- | --- | --- |
| GET | `/api/alexandria` | | `{ key: bool, daily_credits, automatic, spent_today /* last 24 h */, spent_30_days }` |
| PUT | `/api/alexandria/limits` | `{ daily_credits?, automatic? }` (owner; default 200 and `true`) | as above. 0 stops all spending |
| GET | `/api/alexandria/calls` | `?limit` (manager) | `{ id, at, by, provider, capability, options, status, credits, error }[]`, newest first |
| GET | `/api/alexandria/find` | `?q`, `provider`, `category`, `limit`, `offset` (manager) | `{ tools, total }`; with `provider` and `capability` together, `{ tool }` with its options, answer and an example. Free |
| POST | `/api/alexandria/call` | `{ provider, capability, options?, again? }` (manager) | `{ at, credits, stored, credits_left_today, data }`; the same question within 12 hours is free unless `again` |

A refusal has `code` and, when a person has to settle it, `action_url`: 402 `daily_limit` or `no_credits`,
409 `no_key`, 404 for a tool that isn't there, 502 when the source failed.

The same at a prompt, on the machine the server runs on. All of it prints JSON:

```
openpasture land [--paddock NAME] [--date YYYY-MM-DD] [--layer drought] [--series] [--fetch [--again]]
openpasture research tall fescue toxicity in cattle
openpasture alexandria find hay prices kansas
openpasture alexandria show droughtmonitor-unl-edu/drought/drought_current
openpasture alexandria call PROVIDER/CAPABILITY --options '{"…": "…"}'
openpasture alexandria status
openpasture alexandria log
```

## Coverage and fleet care (op-analytics)

| Method | Path | Query or body | Returns |
| --- | --- | --- | --- |
| GET | `/api/coverage` | `metric=accuracy\|fixes&from&to&cell_m=10&herd_id?` (default the last 7 days) | `Coverage` |
| GET | `/api/fleet` | `herd_id?&collar_id?` | `FleetRow[]` |
| GET | `/api/fleet/{collar_id}/fit-checks` | | `FitCheck[]`, newest first |
| POST | `/api/fleet/{collar_id}/fit-checks` | `{ checked_at?, notes? }` or no body (hand) | 201 `FitCheck` |
| POST | `/api/fleet/fit-checks` | `{ collar_ids: string[], checked_at?, notes? }` (hand; a chute day) | 201 `FitCheck[]` |
| GET | `/api/fleet/settings` | | `{ fit_check_days: 30 }` |
| PUT | `/api/fleet/settings` | `{ fit_check_days }` (1–365; manager) | the same |

```ts
Coverage  { metric: "accuracy"|"fixes", cell_m, unit: "m"|"ratio",
            size?: [dlon, dlat],                 // degrees one cell spans; absent before any fix is counted
            cells: [lon, lat, value, n][] }      // each cell at its centre
FleetRow  { collar_id, name, herd_id, tag? /* the animal wearing it */, battery? /* 0-1 */,
            trend_pct_day?,                      // percentage points a day, last 7 days since the last charge, 2+ days of data
            days_left?,                          // at that trend: only when falling, 3+ days of data
            fit_checked_at?, fit_due_at,         // due = last check (else when the collar was added) + fit_check_days
            last_seen?, parked: boolean,
            daily: (number|null)[] }             // mean battery of each of the last 14 UTC days, oldest first, today last
FitCheck  { id /* fit_… */, collar_id, checked_at, by?: Actor, notes? }
```

Both read only the day tables op-analytics keeps: `coverage_days` (per herd, UTC day and 10 m
cell: fixes, an accuracy histogram of 8 buckets `<1, <2, <3, <5, <8, <12, <20, ≥20 m`, fixes
expected and fixes that came) and `battery_days` (per collar and UTC day: min, max, mean and last
battery). Neither ever reads `fixes` or `health`. A background task rewrites the days that changed
(new rows, or a Parquet day file that gained rows) a minute after start and then every 10 minutes
(less often when a run is slow, at most hourly); its first run covers every day there is data for,
Parquet included. Today is the partial day so far.

- `accuracy`: each cell's median fix accuracy in metres from the histogram; `n` is the fixes in it.
- `fixes`: fixes that came ÷ fixes the collar's cadence called for (its median gap that day), 0–1.
  A fix that never came counts where the animal was before the gap; a gap longer than 6 h means
  the collar was off and counts nothing. `n` is the fixes called for.
- Cells with `n` under 5 are left out. `cell_m` is a multiple of 10 up to 1,000: blocks of 10 m
  cells. Cells are counted from a fixed origin (the farm's centre when the first fix is counted),
  so a cell is the same ground every day.
- A fit check records who made it; the collar's next check is due `fit_check_days` after its latest
  check. Each check is also an activity event `fleet.fit_checked`.

MCP (read, viewers): `get_coverage` `{metric?, from?, to?, cell_m?, herd_id?}` returns a
`Coverage` (at most the 500 weakest cells, with `truncated: <cells there were>` when cut);
`get_fleet` `{herd_id?}` returns `{ fit_check_days, collars: FleetRow[] }`.

## Welfare record and training mode (op-analytics)

The collars are audio only. Cue kinds are `warn` (the warning tone in the zone inside the line,
level 1–4) and `outside` (a tone for up to 10 s after a crossing); there are no others.

| Method | Path | Query or body | Returns |
| --- | --- | --- | --- |
| GET | `/api/welfare/animals` | `herd_id?` (every herd when left out) | `HerdWelfare` |
| GET | `/api/welfare/animals/{animal_id}/cues` | `from&to` (default the last 14 days) | `AnimalWelfare` |
| GET | `/api/welfare/cues/points` | `herd_id?&from&to` (default the last 7 days) | `CuePoints` |
| GET | `/api/welfare/training/{herd_id}` | | `HerdTraining` |
| PUT | `/api/welfare/training/{herd_id}` | `{ enabled?, warn_m?, trained_after? }` (manager; left out keeps) | `HerdTraining` |

```ts
Learning       { status?: "trained"|"learning", since?, streak, // turned back in a row since the last crossing
                 outcomes: { turned_back, crossed, rest, boundary_changed },
                 last_episode_at?, derived?: true }             // some episodes rebuilt from fixes
HerdWelfare    { herd_id?, training?: Training, head /* animals not removed */, trained, learning,
                 animals: (Learning & { animal_id, tag, herd_id, collar_id? })[] }   // in tag order
AnimalWelfare  { animal_id, tag, herd_id, collar_id?, from, to, trained_after,
                 learning: Learning,                            // from all its episodes, now
                 days: { date /* farm day */, warn, outside, tone_s, episodes, longest_s?, max_level? }[],  // every farm day in the range
                 episodes: Episode[],                            // in the range, newest first
                 cues: LedgerRow[], truncated?,                  // newest first, at most 2,000
                 fit_checks: { collar_id, checked_at, by?: Actor, notes? }[],  // of every collar it wore
                 drop_offs: { from, to? }[] }                    // drop_off alerts on it or its collars, merged
Episode        { id /* epi_… */, collar_id, herd_id?, animal_id?, start, end, ring /* 0 edge, 1.. holes */, cues,
                 max_level, min_margin_m, outcome: "turned_back"|"crossed"|"rest"|"boundary_changed",
                 boundary_version?, derived?: true }
LedgerRow      { at, kind: "warn"|"outside", level, tone_ms, dur_ms? /* as the collar reported */, margin_m,
                 ring?, boundary_version?, collar_id, outcome?, episode_id?, derived?: true }
CuePoints      { cell_m: 2, size?: [dlon, dlat], ticks: [lon, lat, warn, outside][], truncated? }  // most cued first, at most 5,000
Training       { enabled: false, warn_m: 10, trained_after: 5 }  // setting `welfare.training`, per herd
HerdTraining   Training & { herd_id }
```

- **Episodes**: a run of warning tones ending `turned_back` (back inside), `crossed`, `rest` (after
  20 s of warning the collar is quiet for 30 s) or `boundary_changed`. Firmware 0.2 collars report
  them. For firmware 0.1 collars (cues with no kind) a background task, every 30 s, rebuilds them
  from the stored fixes (the server fence's state and margin at each fix) and cues by the collar's
  own rules, and stores them in `episodes` with `derived = 1`; an episode whose end hasn't arrived
  waits for the next run, and one with nothing stored after it for 10 minutes is left out. Tone
  for those collars counts 0.3 s a cue (their beep; they don't report it).
- **Learning status**: trained after `trained_after` turned-back episodes in a row with no crossing
  (rest and boundary changes neither count nor break the run); learning once it has any episode;
  no status without episodes. `since`: the episode that made it trained; for learning, the crossing
  that ended being trained, else its first episode. `trained_after` is its herd's. It is read as
  each animal's settled episodes (begun more than six days ago) folded once and kept, plus the days
  since, so a herd's status costs its recent episodes, not a season of them; an animal is folded
  again when a settled episode of it is added or taken off (`welfare_late`, kept by a trigger) or
  its herd's `trained_after` changes.
- **Training mode** per herd: while `enabled`, a boundary sent for the herd without `warn_m` takes
  the training `warn_m` (op-ingest's `default_margins`); a send that names `warn_m` keeps it.
  Boundaries already sent keep theirs. `warn_m` 1–100 m, `trained_after` 1–50.
- Days are farm days (the farm's time zone). Cues are read from SQLite and the Parquet day files
  (a row in both while a rollup deletes counts once).
- MCP (read, viewers): `get_welfare` `{ herd_id?, animal_id?, from?, to? }`: without `animal_id`
  a `HerdWelfare`, with it an `AnimalWelfare` with at most 50 cues and episodes.
- Report `welfare` ("Welfare record", `GET /api/reports/welfare?from&to&herd_id`): per animal,
  cues by kind, tone (total, a day, most in one farm day), longest episode, loudest level;
  episodes by outcome, status and since as of the end of the dates, "From fixes"; fit checks and
  times the collar lay still; the farm days with cues; method notes; an Operator signature line.

Coverage (`/api/coverage`) has two more metrics from the collars' health reports, each report
counted in the cell of that collar's fix nearest in time (within 6 h):
- `fix_rate`: fixes the receivers got ÷ fixes they tried (`health.fix_ok / fix_attempts`), 0–1,
  unit `ratio`; `n` is the attempts.
- `cell`: the median LTE cell signal (`health.rsrp_dbm`, whole dBm), unit `dBm`; `n` is the reports
  that measured it. Only boards with a modem report one.

Alert rules: `drop_off` also reads a collar's IMU (`health.still_s`, `tilt_deg`): still for
45 min (or the rule's `after_min` if sooner) and tilted past 60° is a collar lying on its side
(`data.imu: true`, `tilt_deg`); an IMU collar is judged on that alone. `fit_check_due` (info, no
texts): a collar on an animal whose fit hasn't been checked for `fleet.fit_check_days` since its
last check (else since it was added); the brief counts them ("Fit check due: 5").

## Reports (op-reports)

| Method | Path | Body / query | Returns |
| --- | --- | --- | --- |
| GET | `/api/reports` | | `{ id, title }[]` |
| GET | `/api/reports/:id` | `from?&to?&herd_id?&format=json\|csv` | `ReportDoc`, or one CSV file |
| GET PUT | `/api/reports/settings` | merge patch of `ReportInputs` | `ReportInputs` |
| GET POST | `/api/feed-log` | `herd_id?&from?&to?` / `{ herd_id, date, kg_dm, kind?, note? }` | `FeedEntry[]` (newest first) / `FeedEntry` |
| PATCH DELETE | `/api/feed-log/:id` | partial | `FeedEntry` / 204 |
| GET | `/api/leases` | | `Lease[]` (leases of existing paddocks) |
| GET PUT DELETE | `/api/leases/:paddock_id` | `{ landowner, rate_per, rate_amount, currency?, season_from?, season_to?, notes? }` | `Lease` / `Lease` / 204 |

```ts
ReportDoc     { id, title, farm, from: "YYYY-MM-DD", to: "YYYY-MM-DD", herd_id?, generated_at,
                header: [label, value][],          // Farm, Operator, FSA farm, Dates, Herd: only those known
                sections: ReportSection[], notes: string[] /* method lines */, signatures: string[] /* signature-line labels */ }
ReportSection { title, columns: { key, label, unit?, decimals? /* places a number column prints with */ }[],
                rows: (string|number|null)[][], totals?: (string|number|null)[] }
ReportInputs  { operator?, fsa_farm?, au: { cow: 1.0, bull: 1.35, pair: 1.3, weaned_calf: 0.5 },
                herds: Record<herd_id, { mean_weight_kg?, intake_pct: 2.5, mix?: { cows, bulls, calves, pairs: bool } }> }
FeedEntry     { id /* fed_… */, herd_id, date: "YYYY-MM-DD", kg_dm, kind /* default "hay" */, note?, created_by?: Actor, created_at }
Lease         { paddock_id, landowner, rate_per: "acre_season"|"head_day"|"au_day"|"aum"|"pair_month", rate_amount,
                currency /* ISO 4217, default "USD" */, season_from?, season_to?, notes?, updated_at }
```

Report ids: `paddock_record` (Paddock grazing record), `nrcs_528` (NRCS 528 grazing record),
`organic_season` (Organic grazing season), `lease_head_days` (Lease head-days), `welfare`
(Welfare record, see "Welfare record and training mode"). `from`/`to` are
farm-local days, both included; the default is January 1 of `to`'s year to today. A report never
counts past now. Values are in the farm's units (`settings.units`), rounded; each column's `unit`
names it (`ac`/`ha`, `AU/ac`/`AU/ha`, `lb`/`kg`, `%`, or a currency). `null` is an empty cell.

CSV (`format=csv`, `text/csv`, attachment `<id>-<from>-<to>.csv`): the title row and the header
rows (`label,value`), a blank row (one empty cell), then each section: its title row, the column row (`Label (unit)`),
the rows, the totals row (first cell `Total`), a blank row; then `Notes` and one note per row.
Numbers have no thousands separators and keep their column's `decimals`.

History comes from triggers, not the API: `herd_history` records each herd's count and paddock
whenever either changes (and its creation and deletion), `paddock_geometry_history` each paddock's
shape, area and name. On upgrade both are backfilled once: occupancy from applied MOVE decisions
(the time the activity log says the move was applied, else the response or creation time; where a
herd started from its first move's `from_paddock_id`, or for a farmer-drawn move the one paddock
that move marked `grazed_until`), head counts at the count on upgrade day, which the report notes say. A grazing event is a herd's stay in
one paddock with head: a stretch at 0 head isn't grazing, so a herd made empty and filled by its
animals a moment later goes in when they came, one emptied into another herd and left in place leaves
when its last animal did, and one that never had any is no event (the paddock rests through it).
Head is the count on the day in and head-days follow every count change inside it.

**Simulated herds stay out of reports.** A herd is simulated when the simulator makes it
(`POST /api/herds` with `simulated: true`, refused with 409 on a server with any real herd or
collar), and only simulated collars go on it (`POST /api/collars` with `simulated: true`; 409 the
other way round, and for a collar or animal moved across). A report never changes it, whatever
`device.caps` says. The herd's history, and its collars' fixes, cues and episodes, carry the mark,
so a simulated herd is left out of every report for as long as it existed, even after its collars
or the herd are deleted; its animals are left out of per-animal rows; the notes end with
`Left out: <herd> (simulated).` (Data from before 0.2.3 may hold a real herd with simulated
collars: `<herd> has N simulated collars: head counts include their animals; per-animal rows leave
them out.`) Alerts about simulated collars only (or a simulated herd) carry `data.simulated: true`:
the app shows them and the farm webhook gets them, but no person is texted, pushed or emailed
about them, and the morning brief leaves them out (a herd of simulated collars gets no brief).
Stocking density is AU on the day in over the paddock's area then. Rest before in is the time since
any herd last left the paddock. Collar dwell (`paddock_days`) adds a "Collar days" column where it
exists: UTC days on which the paddock held at least 1/24 of the herd's tracked dwell (the pasture
rule), so a few fixes across a fence don't make one. Animal units: the herd's mix with the `au` factors when a cattle herd has one, else
`cattle 1.0`, `sheep 0.2`, `goats 0.15` per head. A mix's AU stand at its head count and scale with
the count at each stretch of a stay. With `pairs` a cow and her calf are at the pair factor and a
pair is one head. In a herd whose count follows its animal rows, a calf at side may be registered as
an animal of its own, so any count from cows + bulls to cows × 2 + bulls is the mix itself: 100 pairs
are 130 AU at 100, 150 or 200 head (tagging calves through calving never moves the AU, and weaning
them off doesn't either), never 260; a count outside that range scales from its nearer end. The
method note gives the head counts the mix's AU stand at.

- `paddock_record`: every event (paddock, FSA field when present, herd, in, out, days, head, AU,
  head-days, AU-days, stocking density, rest before in), then a line per paddock.
- `nrcs_528`: field, FSA farm/tract/field (only those present; one shared FSA farm goes in the
  header), area, dates in and out, kind and number, AU, days, AUD, rest period; signature lines
  Operator and NRCS planner. Columns openpasture doesn't measure are left out.
- `organic_season`: days on pasture (farm days the herd was in a paddock) against 120; dry matter
  from pasture against 30 % only for herds with `mean_weight_kg` whose feed log has entries in the
  season's first and last week (a 0 kg entry counts): needed = head-days × weight × `intake_pct`,
  from pasture = needed − the feed log's dry matter.
- `lease_head_days`: a section per landowner, a row per leased paddock: dates (the lease season
  inside the report's dates), head-days, AU-days, AUM (AU-days ÷ 30.4), pair-months (pairs × days ÷
  30.4, when a herd's mix has pairs), rate and amount. `acre_season` is a flat rent per area for the
  season, owed when the season meets the report's dates; its `rate_amount` is per hectare, like
  every area in the API (the UI shows and takes it per acre on imperial farms). Signature lines:
  Operator and each landowner.

The feed log's `kg_dm` is dry matter in kg; `date` is the farm-local day. `POST /api/feed-log` is
open to hands; editing and deleting entries, leases and report settings need a manager.
MCP: `get_report` (read) `{ id, from?, to?, herd_id? }` returns the `ReportDoc`.

## Server and live feed (op-server)

| Method | Path | Returns |
| --- | --- | --- |
| GET | `/api/server` | `{ version, data_dir, bind, port, lan_url?, public_url?, collar_url?, capabilities, work, tasks: TaskInfo[], disk: Disk }` |
| GET | `/api/server/retention` | `Retention`: days of raw telemetry kept |
| PUT | `/api/server/retention` | owner; body `Retention` (the whole setting; each value at least 7, or `null`), returns it; applied at the next hourly rollup. 400 when a value is under 7 |
| GET | `/healthz` | no sign-in, nothing private: `{ status: "ok"|"degraded"|"down", version, db: "ok"|"error", jobs: { name, status, restarts }[] }`. 200 for `ok` and `degraded`, 503 for `down` (the database doesn't answer or the server is stopping) |
| POST | `/api/server/collar-address/check` | owner; `{ url }` → `CollarAddressCheck`. Nothing is saved |
| GET | `/api/server/collar-address` | owner; `{ collar_url?, moving: [{ endpoint?, collars }], fixed }`: collars that take configs and haven't moved to the current address yet, by the endpoint they still use (`null`: not known yet), and the count of collars that take no configs (they keep the address they were set up with). An address in `moving` must keep working until it empties |
| PUT | `/api/server/collar-address` | owner; `{ url: string \| null }`: checks `url` again and saves it as `server.collar_url`, then every collar that takes configs gets it in its next one. 422 with the reason when the check fails; `null` clears it. The only way to set it: `PUT /api/settings` changing `server.collar_url` is 409. Returns `{ collar_url?, check?, moving, fixed }` |
| GET | `/collar/v1/reach/:nonce` | no sign-in: 204 when `nonce` is one this process is checking an address with, else 404 |
| GET | `/api/live` | WebSocket, server → client `Event` messages (token as a subprotocol, below) |
| POST | `/mcp` | MCP (streamable HTTP, stateless, protocol up to `2025-11-25`), tools listed and called as the caller's identity; `?scope=brain` narrows any caller to the brain tools under their own role. A brain run gets its own token (`opb_…`, in memory, valid for that run only, opens `?scope=brain` only and lists and calls only the tools it was minted with), on loopback too |

**Limits.** The public routes (`/collar/v1/*`, `/hooks/*`, `/v1/*`) answer before their own
checks are paid for: a peer refused (401, 403, 404) 30 times in a minute gets 429 with
`Retry-After: 60` for the rest of it (collars behind one carrier address or one LoRa anchor share a
peer, so only refusals count); one collar key may post 30 reports a minute (429 with
`Retry-After: 10` past that); at most 64 public requests run at once (503 with `Retry-After: 5`);
each has 30 s (503) and a `Content-Length` of at most 2 MB (413; a body without one meets axum's
2 MB limit). At most 1,024 connections are open at once, and one with nothing sent either way for
120 s is closed (the live feed pings every 15 s). Every response says `X-Frame-Options: DENY`,
`Referrer-Policy: no-referrer` and `X-Content-Type-Options: nosniff`; the UI's pages add their
`Content-Security-Policy` (`frame-ancestors 'none'`).

**Hosted mode** (`OPENPASTURE_HOSTED=1`, the paid hosted service): URLs a person typed (the
webhook, `twilio_api_base`, the `*_url` secrets such as `compatible_base_url` and `hosted_url`)
may only reach the public internet: an IP literal or a name that resolves to this host, a private
network, link-local (cloud metadata) or carrier-grade NAT is 400 when saved and refused again
before each request.

```ts
TaskInfo {
  name,                 // "alerts.engine", "ingest.moves", "ingest.escapes", "ingest.schedules", "ingest.activations",
                        // "engine.scheduler", "notify.workers", "notify.wakes", "notify.status",
                        // "analytics.rollup", "store.checkpoint", …
  status: "running"     // and beating on time
        | "stale"       // no heartbeat for 3 of its intervals (at least 60 s): stuck or very slow
        | "restarting"  // panicked or stopped on its own; starts again after a backoff (1 s doubling to 60 s)
        | "stopped",    // the server is shutting down
  started_at, every_s?, last_beat_at?, restarts, last_error?, last_error_at?
}
Disk { db_bytes, wal_bytes, telemetry_bytes, snapshots_bytes, logs_bytes, total_bytes, free_bytes? }
Work { moves, escapes, live_collars }   // sweeping moves, returning escapes, unparked collars heard from in the last 15 min
CollarAddressCheck {
  ok, url /* as it would be saved */, endpoint /* url + /collar/v1 */,
  passed: Step[], failed?: Step, problem?: string   // the step that failed and why, in a sentence
}
Step = "address"   // https, a host a collar can reach (not this machine), not a quick-tunnel name, short enough
     | "dns"       // the name resolves, and not only to this machine
     | "https"     // it answers over https with a certificate a collar would accept (no redirects)
     | "server"    // what answers is this server: GET <url>/collar/v1/reach/<nonce> comes back 204
Retention { fixes_days: number | null, cues_days: number | null, health_days: number | null }  // null (default): keep for good
```

`capabilities` lists what this server can do (`analytics`, `sql`, `export`, `collar_address_check`,
`live_ping`, …) so a client asks instead of probing. `work` is what stopping the server would cut
short: the desktop app asks before quitting during a move or escape, keeps the Mac awake while
there is any, and installs an update only once no move runs.

**Collar address.** Collars talk only to https, can't reach this machine's loopback, and keep an
address for up to a day after it stops answering, so the address that goes into collars
(`server.collar_url`) is set on its own, after a check: the form, DNS, https with a valid
certificate, and that it reaches this server (the server asks `<url>/collar/v1/reach/<nonce>`
through the address itself, and only this process knows the nonce). A public URL alone is never
handed to collars. `PUT /api/settings` can't change it (409). A collar given a new address tries
it from its next report and keeps the old one until a report through the new one works (back to
the old one after a day of failing); the server counts a collar as moved when it reports holding
the config that carried the new address within that day, and lists the rest in
`GET /api/server/collar-address` so the old address is kept working until they have moved.

`healthz` is `degraded` while any job is `stale` or `restarting`. Retention deletes whole Parquet
days (and SQLite rows) older than that many days; day summaries and episodes are kept.

```ts
Event =
  | { type: "fix", collar_id, animal_id?, herd_id, fix: Fix, state }
  | { type: "cue", collar_id, at, level, margin_m, kind?: "warn"|"outside", ring? }
  | { type: "ack", collar_id, herd_id, version, status, reason?, code? }   // code: protocol v1 reject code, only with rejected
  | { type: "collar", collar: Collar }
  | { type: "boundary", herd_id, boundary: Boundary }
  | { type: "decision", decision: Decision }
  | { type: "move", move: Move }         // a move started, stepped, dropped a straggler, finished or stopped
  | { type: "escape", escape: Escape }   // an escape started, stepped, ended or was stopped
  | { type: "decision_log", decision_id, line }   // brain progress, one line at a time
  | { type: "alert", alert: Alert }      // opened, changed, acked or resolved
  | { type: "message", message: MessageLog }   // queued, sent, failed or came in; managers and up only
  | { type: "feature", feature: MapFeature, deleted?: true }
  | { type: "animals_changed", herd_id? }
  | { type: "schedule", schedule: Schedule }   // made, changed (staged, opened, skipped, held, retimed), paused, resumed or ended
  | { type: "resync" }                   // this socket fell behind and missed events: refetch state
  | { type: "collar_wire", collar_id, entry: WireEntry }   // one /collar/v1 message (see Wire log); managers and up only
  // on /api/live only, never on the bus; they replace fix, ack and cue on the socket:
  | { type: "positions", herd_id, items: PositionItem[] }
  | { type: "ack_batch", herd_id, items: AckItem[] }
  | { type: "cue_batch", herd_id, items: CueItem[] }
  | { type: "batch", events: Event[] }   // one farm window's positions, ack_batch and cue_batch, in herd id order
  | { type: "ping" }                     // every 15 s, so a quiet socket can be told from a dead one

PositionItem { collar_id, animal_id?, fix: Fix, state, battery? /* 0-1 */, last_seen? }  // newest fix and telemetry per collar
AckItem      { collar_id, version, status: "received"|"applied"|"rejected", code?, reason? }  // latest per collar
CueItem      { collar_id, at, level, margin_m, kind?: "warn"|"outside", ring? }              // every cue, in order
```

Each socket gets only the events its identity may see: `message` events (phone numbers) and
`collar_wire` events (raw device traffic) go to managers and up, everything else to every role. A report publishes one `fix` event per
collar (its newest new fix), not one per fix.

**At herd scale.** `/api/live` sends the bus's `fix`, `ack` and `cue` events coalesced per herd
into one `positions`, one `ack_batch` and one `cue_batch` (each only when it has items), gathered
for the whole farm: 500 ms after the first of them for any herd they go out together. A window
holding only one of them sends it as itself; a window holding more sends one `batch`, which
clients read as its events in order. At 250 collars that is about one message a second, and
several herds live at once still make at most two batched messages a second. Every batched event
is for any role; `message` events never ride in a batch. Server-side subscribers (alerts,
schedules) still get every single event. A collar's `rejected` ack with a protocol v1 code
(`hole_too_close`, `slots_full`, …) carries it on the bus (`ack.code`) and in `AckItem.code`.

A `collar` event goes out on its own only when the collar's JSON minus `last_seen`, `battery`,
`last_fix`, `state`, `outside_since` and `boundary_version` changed (renamed, relinked, parked,
moved herd, fields added later). A report's telemetry rides in `positions`; a reported boundary
version with no ack rides in `ack_batch` as `applied`. A collar with no fix yet has no position
to send, so its telemetry-only changes wait for a refetch. Every other event goes out at once,
in bus order; batches can arrive after events published later in the same 500 ms. Each message
is serialized once for all sockets; a socket drops what its identity may not see; a socket (or
the coalescer) that falls behind gets `resync`. A socket opened with a person's token closes
within 5 s once that token is revoked, the person disabled or their role changed; the browser
reconnects as whoever it is now. A client's close gets a close back.

**Liveness and the token.** Every 15 s the server sends `{ "type": "ping" }` and a WebSocket ping;
a socket that sends nothing back (not even the pong) for 45 s is closed. A client that hears
nothing for 45 s should close and reconnect (the app does, and at once on `online` or when the
page is shown again, with jittered backoff otherwise). A browser can't set headers on a WebSocket,
so the token goes in the subprotocol list, `["openpasture", "openpasture.token.<token>"]`; the
server answers with `openpasture`.

## MCP tools

`/mcp` lists and calls tools as the caller. Every tool call is logged at info
(`op_engine::mcp: mcp tool call tool=…`). A viewer or hand never sees a tool above their role, and
calling one answers "Unknown tool". The brain (`?scope=brain`) gets only the tools marked brain.

| Tool | Role | Brain | Arguments |
| --- | --- | --- | --- |
| `get_farm` | viewer | yes | |
| `list_paddocks` | viewer | yes | |
| `get_herd` | viewer | yes | `herd_id?` |
| `get_herd_positions` | viewer | yes | `herd_id?` |
| `get_boundary_status` | viewer | yes | `herd_id?` |
| `get_signals` | viewer | yes | `herd_id?` |
| `get_land_report` | viewer | yes | `paddock_id, refresh?` |
| `search_knowledge` | viewer | yes | `query, limit?` |
| `list_decisions` | viewer | yes | `herd_id?, limit?` |
| `get_decision` | viewer | yes | `decision_id` |
| `run_sql` | manager | yes | `query, max_rows?` |
| `get_morning_brief` | viewer | | `herd_id?` → `Brief` |
| `describe_land` | viewer | | `paddock_id` or `geometry` → as `GET /api/land-data/area` |
| `look_up_land` | viewer | yes | `paddock_id? \| geometry?, date?, layers?` → `Look` with `notes`; free (see "Land library") |
| `fetch_land` | manager | yes | the same, after asking for what is missing; spends credits |
| `find_data_sources` | viewer | yes | `query? \| provider?, capability?, limit?` → as `GET /api/alexandria/find`; free |
| `query_data_source` | manager | yes | `provider, capability, options?, again?` → as `POST /api/alexandria/call`; spends credits |
| `check_boundary` | viewer | | `geometry, herd_id?, warn_m?, effective_at?, sweep?` → `CheckResult` |
| `get_schedule` | viewer | | `herd_id?` → `{ herd_id, schedule \| null, moves, next? }` |
| `list_features` | viewer | | `kind?, paddock_id?, active?: bool` → `MapFeature[]` |
| `list_farm_rules` | viewer | | → `{ rules: { id, text, feature_id?, by?, at }[] }` |
| `list_animals` | viewer | | `herd_id?, q?, removed?` (see Animals) |
| `get_coverage` | viewer | | `metric?, from?, to?, cell_m?, herd_id?` → `Coverage` (at most the 500 weakest cells) |
| `get_fleet` | viewer | | `herd_id?` → `{ fit_check_days, collars: FleetRow[] }` |
| `get_welfare` | viewer | | `herd_id?, animal_id?, from?, to?` → `HerdWelfare`, or `AnimalWelfare` with at most 50 cues and episodes |
| `get_report` | viewer | | `id, from?, to?, herd_id?` → `ReportDoc` |
| `list_alerts` | viewer | | `status?, herd_id?, limit?` → `Alert[]` |
| `ack_alert` | hand | | `id` |
| `resolve_alert` | hand | | `id` |
| `propose_boundary` | manager | | `reasoning, herd_id?, to_paddock_id?, geometry?, rules?, confidence?`: records a decision (reviewed, see "Farm rules"); the herd's autonomy applies only when the review is clean |
| `schedule_strips` | manager | | `herd_id?, layout_id? \| orientation_deg + count \| width_m \| days, every_days?, at?, starts_at?, back_fence?: boolean, next_index?` |

`herd_id` may be left out when the farm has one herd. `run_sql` is one read-only query, as
`/api/sql` (a manager's; a brain run has it under its own token); questions by text never get it.
Every write tool's description ends with the farm's rules, numbered, and what the safety gate
refuses.

## Analytics at 250 collars (op-analytics)

- The hourly rollup streams a day to Parquet per collar in `(collar_id, t)` order, 65,536 rows a
  row group, merging an existing file for that day (a row in both is kept once), and sums pasture
  dwell on the stream. Rows leave SQLite in write transactions of at most 5,000 rows with a pause
  after each, so reports keep landing (a 4.3 M-fix day: memory under 50 MB, no report waits
  250 ms). While those deletes run, a rolled day is in both places: the SQL console, exports and
  health counts can count its rows twice until they finish; tracks and pasture don't.
- `health` rolls up like `fixes` and `cues` and is a table for `/api/sql` and export; battery
  history in `/api/analytics/health` reads both.
- `/api/tracks` seeks each collar's first fix per time bucket by index in SQLite and reads only
  the track columns of Parquet days (row groups outside the range or collar skipped). 250
  collars over a 4.3 M-fix day, `max_points=300`: under a second from SQLite, about 2 s from
  Parquet in a debug build.
- `/api/analytics/pasture` is as of the end of the range (or now): no day or fix after it
  counts, `last_grazed` is the last grazing day up to it (before `from` too, from the daily
  summaries) and `rest_days` runs to it. A day the end falls inside counts whole once rolled.
- `OPENPASTURE_DB_POOL` sets the SQLite pool (1-256, default 16).

## 250 collars

**Sweeps.** See "Moves: target and sweep" for the rule. Each pass of the planner runs on a
blocking thread and is timed: `plan_ms` on every `move` log line, a warning past 150 ms (a pass
for 250 animals takes about 1.5 ms in a debug build). The move row's `sweep` JSON has
`start_m`, the back line's distance to the target at the first step, so a finished sweep has a
pace (metres a minute) for the pre-send preview.

**Collar reports.** A report's fixes go in with one multi-row `INSERT` (64 rows a statement, so a
backlog of any size fits), and so do its cues, inside the report's one short write transaction.

**Write transactions.** `op_core::store::begin_immediate` starts its `BEGIN IMMEDIATE` in a task
of its own. sqlx 0.8 awaits once more after a custom `BEGIN` has run; a request dropped there (a
collar that gave up on its report while the lock was busy) left its pooled connection inside the
transaction, holding the write lock for good: every writer stalled for the busy timeout, then
every begin on that connection failed with "attempted to call begin_with at non-zero transaction
depth" and reports got 500. A task runs to its end, and a transaction no one takes is dropped,
which rolls it back.

**SQLite.** The server checkpoints the WAL in the background (`PRAGMA wal_checkpoint(PASSIVE)`
every second, `op_core::store::spawn_checkpointer`, started with the ingest drivers), so no commit
does it: before, the commit that crossed 1,000 pages of WAL (usually a collar's report) copied
and synced the pages itself and waited on the disk. A commit checkpoints by itself only past
16,384 pages (64 MB, `WAL_AUTOCHECKPOINT_PAGES`), the backstop for tests and tools, and
`journal_size_limit` is 64 MB (`JOURNAL_SIZE_LIMIT`): a WAL that grew while a long read held
checkpoints back is truncated once one catches up. WAL, `NORMAL` sync and the 10 s busy timeout
are as before.

**Analytics at 250 collars.** Reads that summarise a day of 250 collars (4.3 M fixes) no longer
stream every fix through the server:

- `GET /api/analytics/health`: SQLite sums the hot fixes per collar, bucket and accuracy
  (`routes::health_hot_sql`); accuracy percentiles come from those counts (to the centimetre,
  exact for fixes that report decimetres). A collar's cadence, when it has none configured, is
  the median gap over every Parquet day's fixes and a sample of the hot ones (the first 250 fixes
  of each of 8 equal stretches of the hot part, each gap counted for as many hot fixes as the
  sample stands for), so a cadence that changed partway through the range counts. Parquet days
  are read as before.
- `GET /api/analytics/heatmap`: SQLite counts the hot fixes per grid cell, with the same
  arithmetic as the Parquet path (`routes::heat_hot_sql`).
- `GET /api/analytics/behaviour`: days in Parquet are read from their files, with any fix stored
  for such a day after it was rolled (in SQLite until the next rollup); for the hot fixes
  after them SQLite counts each collar's fixes and sums its dwell, and the walk comes from every
  hot fix while the range holds at most 20,000 of them, else from each collar's first fix in each
  of at most 2,000 time buckets (at least a minute each: 1,440 a collar for a day). Distances for
  big ranges are therefore from one fix a minute or so.
- `GET /api/analytics/pasture` (and behaviour's dwell): one SQL pass over the hot range sorted by
  collar (`routes::hot_dwell_sql`) instead of one pass a collar, whose interleaved rows made each
  collar read every page of the day. Its rows are folded in as they stream: fixes with no stored
  paddock come back one each (4.3 M a day at 250 collars) and are never all held in memory.
  A collar's animal is the newest named by its last 200 hot fixes, else its first 200.
- Per-collar reads of one request run six at a time (`routes::PARALLEL_READS`).
- **A day in both places while the rollup deletes it is counted once.** While a scan reads a
  day's Parquet file it learns the highest row id in it; the day's hot rows at or below it are
  the ones the rollup has written and not yet deleted (ids never repeat), and the scan leaves
  them out (`telemetry::Rolled`). The SQL console does the same from the files' statistics. So
  exports, health, behaviour, heatmap and `/api/sql` count each fix once at every moment. Health
  and the heatmap leave out exactly the days their Parquet read took (not a second listing), the
  SQL console lists files and days once, and only days that can still have rows in SQLite (a
  file's highest id at or above the table's lowest) are named in the filter, nested as a tree: a
  farm with years of day files stays under SQLite's expression depth of 1000.

Release build, 250 collars, a 4.32 M-fix hot day, on a machine loaded by other work (times move
with the load): health 34 s → 6-9 s, heatmap 50 s → 2-3 s, behaviour 35 s → about 20 s (for a
day or a week), pasture 9-15 s → 9-15 s (its one pass sorts the day; a per-collar day summary
kept at ingest is what would make it and behaviour's dwell fast).

**Dev tools.** The simulator lives in `simulation/` (`simulation/README.md`): `collar-sim farm`
runs a throwaway simulated farm on its own server, data dir and port (7991), and refuses port 7878
and data dirs with real collars; a plain run refuses port 7878 and servers with real collars.
`--anchors <n>` gives each herd n anchors and the rest nodes (`device.device_class`). `collar-sim --herds Cows=238,Heifers=12` runs several herds in one process (each
with its own paddock and herd view), `--ramp <s>` spreads the collars' first fixes over that many
seconds, `--duration <s>` stops the run. `scripts/soak.sh` runs a server, collar-sim with 250
collars, a counting proxy for the collars' traffic, a farm webhook, a live-socket counter and one
browser for hours, with a move every 30 minutes and a strip schedule advancing every hour, and
writes `report.md` (latency, errors, live rate, CPU and memory, data budget, sweeps).
