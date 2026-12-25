# Feature: Scheduler catch-up after a missed slot

> Last updated: 2026-12-25

## Context

The daily bank sync defaults to 08:00 in `APP_TIMEZONE` (configurable on the admin page to 1 to 4
distinct local times) and the daily balance snapshots follow 5 minutes after the first sync of the
day (08:05 by default, clamped to 23:59 on the same local day). A laptop that is asleep or off at
that time, or a NAS that rebooted, used to skip the day. The desktop app (#235) makes this the
normal case, so the backend now makes up a missed slot once. Docker installs get the same behaviour
through the tick, even though the image keeps the startup sync off (`APP_STARTUP_SYNC_ENABLED=false`).

## How it works

`CatchUpScheduler` owns the cron jobs of `SchedulerService` (daily bank sync, daily snapshots,
monthly property valuation, weekly security profiles, weekly dividend history, weekly share
splits). `refreshPrices` keeps its own hourly fixed delay.

Every minute (first tick one minute after startup), it reads `scheduler.daily-sync-times` from
`app_setting` (default `08:00`, so admin changes apply without a restart) and, for each job in that
order:

1. Read its last run from `app_setting` (`scheduler.last-run.<job>`, an ISO instant).
2. Compute the first cron slot after it, in `APP_TIMEZONE` (`AppClock::zone()`). For
   `daily-bank-sync`, that is the earliest of the configured times.
3. If that slot is already past, run the job and store the time it finished as its last run, even
   when it failed. A last run in the future (clock set back) is reset to now.

### Direct bank connectors

The [shared import path](../decisions/2026-12-14-scheduled-sidecars.md) includes
Sofidy, Caisse d'Épargne, Banque Populaire, DEGIRO and
[Groupama Épargne Salariale](groupama-epargne-salariale.md). Groupama reads the
PEE with its saved session and never replays credentials. The two BPCE banks
queue an account import and DEGIRO reads the portfolio. Only an active
session is eligible. A confirmed expiry stops these reads until the member
signs in again. The optional startup job follows the same rules. A queued import finishes
asynchronously. Check the connector's final status before treating a run as
successful.

If a worker cannot move a queued session to running, the shared queue tries to
record a retryable failure on that same session. A later slot or a manual sync
can then try again. A persistent database outage can still prevent that write.

### Key files

- `backend-rs/src/jobs/catch_up.rs` — the tick, the job list, `runNow`
- `backend-rs/src/jobs/scheduler.rs` — the jobs themselves
- `backend-rs/src/sync/member_sync.rs` — ordered sources for full and scheduled imports
- `backend-rs/src/jobs/startup.rs` — the optional startup sync,
  now through `runNow` so it counts as the day's run

## Technical choices

| Choice | Why | Rejected alternative |
|--------|-----|----------------------|
| One wall-clock tick per minute | Spring's cron trigger waits on a monotonic clock that stops while a laptop sleeps on Linux and macOS, so it fires hours late after a wake | Keep `@Scheduled(cron)` and only add a startup check: misses the wake case |
| Last run in `app_setting` | Survives restarts, no migration, already the place for instance-wide state | A new table, ShedLock |
| At most 4 bank syncs per local day, the startup sync included | Banks commonly cap unattended PSD2 accesses at 4 a day per account, and times edited during the day could otherwise add runs | Count scheduled runs only: a restart day with 4 times would exceed the quota |
| One run however many slots were missed | A sync fetches everything since the last one; replaying a week of 08:00 runs adds nothing | Replay each missed slot |

## Gotchas / Pitfalls

- **First start after the upgrade does not run anything.** A job with no stored last run records
  now and waits for its next slot, so an upgrade at 10:00 does not trigger a surprise sync.
- **A failing job is still recorded.** The scheduler waits for its next slot.
- **A job already running is skipped, not queued**, so a long startup sync and the first tick
  cannot run the bank sync twice.
- **A wake without network still consumes a slot.** An [eligible snapshot read](bank-sync.md#recovering-a-snapshot-after-a-brief-outage)
  gets one more attempt after five seconds within the running import. If it
  fails again, the next automatic attempt waits for the next configured slot.
  Other sources and the daily counter are unaffected by the second read.
- **A failed save keeps the run in memory**, so the job is not run again at every tick; it is
  stored again at its next run.
- The ticks share Spring's single scheduler thread with `refreshPrices`, as the cron jobs did.
- **A catch-up can be followed by the regular run the same day.** The stored time is when the job
  finished, so a catch-up that ends before that day's slot (a wake at 07:58, or at 00:10 after
  missing the previous 08:00) is followed by the 08:00 run: two unattended bank logins that day.
- **The daily limit.** Every `daily-bank-sync` run, by the tick or by `run_now` (the startup
  sync), counts against `scheduler.daily-sync-count` (`YYYY-MM-DD=N`, local date), checked before
  the run starts. Once 4 runs are counted, a due slot is recorded as the last run without running,
  so it is not caught up after midnight. Manual syncs from the UI are attended and not counted.
  When the count cannot be read (database error), the run is refused and the slot stays pending, so
  the next tick retries; a stored count that does not parse starts the day from zero.
- **One instance only.** The last run is cached in memory and never re-read, so two replicas would
  both run the jobs. The Helm chart already refuses `replicaCount > 1`.

## Tests

- `backend-rs/tests/integration/connectors/sofidy.rs` covers a missed slot, a pending login
  for another member, session expiry, a worker failing to start, brief and persistent
  outages, a manual sync during recovery and a session replaced during the wait.
- `backend-rs/tests/integration/connectors/sidecar.rs` checks the number of reads
  per bank during a shared outage. `corum.rs` covers a failed credential renewal.

- `CatchUpSchedulerTest` — missed slot, several missed days, restart after a run, first start,
  weekly catch-up, failing job, failed save, job already running, DST night, last run in the
  future, persistence across restarts, `runNow`, unreadable stored value, several sync times, the
  daily limit after edits and across a restart, late first sync
- `StartupSyncServiceTest` — the startup sync goes through `runNow`
