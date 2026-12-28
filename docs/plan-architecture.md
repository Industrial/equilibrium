# equilibrium — architecture on id_effect (addendum to plan.md)

`plan.md` says **what** equilibrium does and in which waves. This document says
**how** to build it in Voltaic on id_effect: which id_effect modules carry which
guarantee, where the pure core ends, how every bound (time, concurrency, attempts,
rate limits) is enforced, and how each acceptance criterion (AC1–AC7) is tested.
Where the two disagree, this document wins and `plan.md` gets a follow-up edit
(§17).

Every API named here was checked against the crate sources of id_effect 0.13.0
and its satellites in `~/.cargo/registry`, and against the Voltaic tools in
Industrial/nixos-dotfiles `rust/tools/*`. Claims that are not yet proven are
marked **spike** and have an entry in §16.

**Built.** §19 records what the implementation decided where this plan left a
choice open, how each spike came out, and where the code departs from the
text above.

---

## 1. Verdict on plan.md

| Area | plan.md | Gap → fixed here |
|---|---|---|
| Effect/pure split | observe → plan (pure) → act | Correct. §3 adds the module-level split and the rule. |
| Capabilities | `class` + `Arc` newtype in one `Caps` | Correct style for Voltaic. One capability does both reads and writes, so AC6 holds only by convention. §4 splits reads from writes, so AC6 holds **by construction**. |
| Edge / runtime | `run_main` implied | Two things missing: `run_main` polls its root fiber outside tokio, which breaks subprocesses, and `run_main` cannot exit 2. §5. |
| Errors | `EqError` with variants by **source** (Git, Forge, …) | id_effect doctrine is variants by **caller response**. §6. |
| Concurrency | "max concurrency" for LLM sessions only | No bounds on observe, GitHub writes, clones or registry calls. GitHub asks for serial mutations. §7. |
| Retries / rate limits | not covered | Retry policy, GitHub primary and secondary rate limits, circuit breaking. §8. |
| Subprocesses | tokio runner | No process-group kill (an LLM CLI spawns grandchildren), no env allowlist, no output cap. §9. |
| Idempotency mechanics | markers, deterministic branches | No stable hash, no "ensure" (find-before-create) rule, nothing on interruption mid-mutation. §10. |
| Performance | not covered | One GraphQL query per repo, bare-mirror cache, ETags in watch, memoised registry calls. §12. |
| Safety | AC4 | The LLM's token and environment, diff guard, `Secret`, SSRF. §13. |
| Testing | doubles, `run_test` | No property tests for AC1/AC3/AC7, model-based test, fault injection, interleavings, or exit-code tests on the binary. §14. |
| Observability | not covered | Spans, metrics, a Report value, no `println!` in effect code. §11. |
| `docs/principles/*` | — | Maestro boilerplate for a TypeScript/bun project (`bun run lint:arch`, `src/shared/lib`). Does not apply here. Delete it or replace it with §3's rules. |

---

## 2. Versions (decided)

| Component | Pin | Why |
|---|---|---|
| `id_effect`, `id_effect_cli` | `=0.13.0` | One id_effect version per build: types from two versions do not unify. A **3.0.0** line exists in the index for `id_effect`, `_config`, `_macro` and `_proc_macro`, but not for `_cli`, `_platform` or `_resilience`, and no tool in the fleet uses it. Stay on 0.13 until the satellites move. |
| `id_effect_resilience` | `=0.13.0` (add) | Depends only on id_effect. Provides `CircuitBreaker` and `Pipeline` on the executor clock, so they are testable in virtual time. |
| `id_effect_platform` | `=0.13.0` (add in wave 2, registry leaf only) | `HttpClient` port with an SSRF guard, timeouts and a body cap. Cost: reqwest and rustls are always pulled in. Its `command` module is **not** used (§9). |
| `id_effect_config` | optional | Only for `Secret<String>` (Debug prints `<redacted>`, zeroized on drop). Without it, write a 15-line `Redacted` newtype. `Profiles`, `ProfileWatch` and `vault` don't fit one `equilibrium.toml`. |
| id_effect features | add `proptest` (dev), `schema-serde` (if spike S2 passes) | AC1/AC3/AC7 properties; decoding at the boundary with `Schema`. |
| Voltaic | `=0.3.0` | 32 of 33 tools are on it, and `effect!` gives sequencing without `Monad` boilerplate. 2.0.0 deletes `if`/`case`/`for`, does not fix open-range slices, and Voltaic 3 will churn the surface again. Migrate in one PR **between** waves, never inside one, following oomkiller's recipe (#814). |

Not adopted, and why:

| Crate / module | Reason |
|---|---|
| `id_effect_process` (OTP) | A pass is stateless and idempotent. Mailboxes and restart trees solve a problem we don't have. Reconsider only if watch grows long-lived per-repo actors. |
| `id_effect_axum`, `_ai`, `_workflow` | No server. The LLM is a CLI by design (AC5 bounds a process). Durable state is on GitHub, not in a journal. |
| STM, `Pool`, `KeyedPool`, `Stream` | No multi-value invariants, no connections. Repositories are a finite `Vec`, so `for_each_par` is enough. |
| `RateLimiter`, `Bulkhead` (resilience) | Both **reject** rather than wait. We want waiting: core `Semaphore` plus a server-reported reset time (§8). |
| `CronRegistry` / `Schedule::cron` | `watch --interval` is a spacing, not a calendar. Add cron later if asked for. |
| `FaultPlan`, `CronLeader` | Do not exist in 0.13.0. Fault injection is built into the forge simulator (§14). |

---

## 3. The shape: pure core, effectful shell

**Rule:** code becomes an `Effect` only if it does I/O or is the program edge.
Parsing, graph building, planning, version arithmetic, marker parsing, brief
writing and diff guarding are plain functions returning `Result<_, EqError>` or
values, tested without `run_test`. They are lifted with `lifted` (`error.vlt`)
where an effect needs them.

```
                ┌──────────────────────── edge (app.vlt) ────────────────────────┐
 argv ─parse─▶ Command ─▶ config ─▶ Caps(live | sim) ─▶ run_main(supervised(..)) │
                └───────────────────────────────────┬────────────────────────────┘
                                                    ▼
 ┌─ observe (effect) ─┐   ┌────── pure core ───────┐   ┌─ act (effect) ─────────┐
 │ ForgeRead, Registry│──▶│ World ─graph─▶ Graph   │──▶│ ForgeWrite, Git, Agent │
 │ for_each_par(n)    │   │ plan : World → [Action]│   │ per dependee, settled  │
 └────────────────────┘   │ report : .. → Report   │   └────────────────────────┘
                          └────────────────────────┘
```

| Module (file) | Kind | Contents |
|---|---|---|
| `model.vlt` | pure, shared | `RepoId`, `Role`, `Ecosystem`, `Source`, `Dep`, `Edge` (exists) |
| `error.vlt` | pure, shared | `EqError` + `Disposition` (§6) |
| `run.vlt` | interface, shared | `Cmd`, `Ran`, `class Runner` (exists; fix line 41) |
| `caps.vlt` | interface, shared (**new**) | every capability class and newtype, `ReadCaps`, `WriteCaps` (§4) |
| `config.vlt` | pure | TOML text → `Config` (all validation here) |
| `version.vlt` | pure | tags → newest release; conventional commits → next semver |
| `graph.vlt` | pure | edges → DAG, topological waves, cycles with their paths (AC7) |
| `marker.vlt` | pure (**new**, in leaf `reconcile-core`) | stable target hash, render/parse `<!-- equilibrium:… -->` |
| `world.vlt` | effect + pure decode | observe: `ReadCaps` → `World` |
| `planner.vlt` | **pure** | `plan : &World -> &Config -> Vec<Action>`, the whole table in plan.md "One dependee per pass" |
| `executor.vlt` | effect | `Action` → effects over `WriteCaps` |
| `eco_*.vlt` | pure parse/edit + `Runner` for relock | manifest bytes → `[Dep]`; edit → bytes; relock command |
| `proc.vlt`, `git.vlt`, `forge.vlt`, `registry.vlt`, `agent.vlt` | live implementations | thin; logic stays in the pure modules |
| `sim.vlt` | test double | in-memory GitHub + git + registry world (§14) |
| `cli.vlt`, `app.vlt` | edge | argv → `Command`; `main_code` |

`World` is a plain immutable value: repositories with role, default branch, file
contents, releases, the open PR/issue on `equilibrium/update` (marker, CI state,
labels) and registry facts. `plan` reads nothing else. This makes AC1
("a pass after a completed pass changes nothing") a **property of a pure
function** (`plan (observe (apply world plan)) == []`), and the property tests
check it directly (§14).

---

## 4. Capabilities

Style: a `Caps` **struct** of `Arc<dyn Class + Send + Sync>` newtypes, effects
with `R = HNil`, `caps.forge.0.method …`. This is what plan.md chose and what
vbump and vci use (`vbump/src/run.vlt:32`, `vbump/src/forge.vlt:31-38`). The
HList-`R` style (`need`, `caps!`) also compiles (oomkiller), but the struct is the
better fit here:
- Voltaic has no generic `R: Selector` bounds.
- One simulator value has to fan out into every capability (`vci/src/caps.vlt:1133`).
- Equilibrium's capability sets are static.

**Split reads from writes.** AC6 ("dry run is pure") then holds by types instead
of discipline:

```
export data ReadCaps  { export forge ForgeRead, export registry Registry,
                        export runner Runners, export out Out }  deriving (Clone)
export data WriteCaps { export forge ForgeWrite, export git Git,
                        export agent Agent, export bounds Bounds } deriving (Clone)
```

`status` and `plan` (and `reconcile --dry-run`) are built from `ReadCaps` only.
The executor is the only code that takes `WriteCaps`, so a read-only command
**cannot** mutate. `--dry-run` is `plan`, which prints `[Action]`, so "prints
exactly what reconcile would do" is the same value by construction, not a
second code path.

| Class | Methods (shaped to the caller) | Live | Doubles |
|---|---|---|---|
| `ForgeRead` | `snapshot : RepoId -> Effect<RepoSnapshot, EqError>` (one GraphQL query, §12); `file_at : RepoId -> Sha -> Path -> Effect<Option<String>, ..>` | `gh api graphql` via `Runner` | `Sim`, `Recording` |
| `ForgeWrite` | `ensure_issue`, `ensure_pr`, `ensure_label`, `arm_auto_merge`, `ensure_fork`, `create_release` — each an **ensure** (§10) | `gh api` via `Runner` | `Sim`, `Recording` |
| `Git` | `mirror` (bare cache), `worktree` (scoped, §9), `commit_all`, `push_branch (force-with-lease)` | `git` via `Runner` | real git on temp repos; `Sim` |
| `Registry` | `published : Ecosystem -> Package -> Version -> Effect<bool, ..>` | platform `HttpClient` (crates.io, npm, PyPI) | canned |
| `Agent` | `session : Brief -> Worktree -> Effect<SessionEnd, ..>` | command template (`claude -p {brief}`) via `Runner` | scripted |
| `Runner` | `run : Cmd -> Effect<Ran, EqError>` (exists) | tokio (§9) | scripted |
| `Out` | `line : String -> Effect<(), Never>`; `report : Report -> ..` | stdout/stderr | recording |
| `Bounds` | not a class: a plain value of `Semaphore`s (§7) | — | same value, smaller counts |

No clock capability: time belongs to the executor (sleep, timeout, retry
delays), so tests own it through `run_test`. No randomness capability:
`Schedule::jittered` is the only randomness, and tests use
`jittered_with (.., JitterSource::seeded n)`.

Each class lives in `caps.vlt` (shared, one PR before wave 1). Each live
implementation lives in its leaf's file, with every member signature restated
(cross-file instances infer wrongly otherwise; see nixos-dotfiles AGENTS.md on
cross-file instances).

---

## 5. The edge: argv, exit codes, the reactor, signals

1. **Parse argv purely** (`cli.vlt`): `parse : &[String] -> Result<Command, Usage>`.
   On `Usage`, print and return `ExitCode::from 2` **before** `run_main`.
   `run_main` maps only 0 / 1 / 101 / 130 (`id_effect_cli` exit_code.rs:17-24)
   and never 2. `--help` and `--version` stay outside `run_main` too, as
   `app.vlt` does today.
2. **Load config purely**: read the file with `std::fs` at the edge (one read),
   then `config::parse` (pure). An error here is exit 1 with a `config:` message.
3. **Build `Caps`**: live, or dry-run (`ReadCaps` only).
4. **Run**:
   `id_effect_cli::run_main (supervised (program cmd caps)) HNil RunMainConfig::default ()`.
   `supervised` is the vbump/vverify pattern (`vbump/src/app.vlt:156-163`):
   fork the program and join it. `run_main` polls its root fiber on the calling
   thread **outside tokio's context**, while forked fibers run as tokio tasks
   (id_effect fiber.rs:158). Without the fork, the first `tokio::process` spawn
   or reqwest call has no reactor (exit 101). **Spike S1** confirms both
   directions with a one-line program.
5. **`run_main` prints failures with `{:?}`** (run.rs:180-189). Make `EqError`'s
   `Debug` the human message, or fail with a `Display`-wrapped newtype at the root.
6. **Signals**:
   - Ctrl-C is handled by `run_main`: the first one interrupts the root (finalizers
     run, so worktrees are removed and children killed; exit 130), the second exits
     immediately.
   - **SIGTERM is not handled** by `run_main`. That matters for `watch` under
     systemd. Race the program against a fiber awaiting
     `tokio::signal::unix::signal (SignalKind::terminate ())` (a `from_async` in a
     `rust """` hatch) with `race_first`. The losing program is interrupted and
     awaited, so cleanup is the same as for Ctrl-C.
7. **Exit taxonomy** (pinned by binary tests, §14): 0 success / equilibrium
   reached; 1 typed failure (a pass aborted, config, auth); 2 usage;
   101 defect (bug); 130 interrupted. A pass where some dependees were labelled
   `needs-human` is **0**, because that is a reported outcome. `--fail-on-needs-human`
   can turn it into 1 for CI.

---

## 6. Errors

id_effect doctrine is one error type per boundary with variants split by **what
the caller does next**. `EqError` today splits by source (`Git`, `Forge`, …),
which the executor can't act on without parsing strings. Change it in its own
shared PR, before wave 1 fans out:

```
export data Disposition = Retry | WaitUntil Instant | SkipDependee | AbortPass
```

| Boundary error | Variants (by response) | Disposition |
|---|---|---|
| `CmdError` (run.vlt) | `Spawn`, `TimedOut`, `Exit { code, tail }` | caller classifies `Exit`; `Spawn` → AbortPass |
| `ForgeError` | `Transient` (5xx, network), `RateLimited { until }`, `NotFound`, `Denied` (403 on a write), `Conflict` (exists / stale), `Invalid` (422) | Retry / WaitUntil / SkipDependee / SkipDependee / *success for ensure* / SkipDependee |
| `GitError` | `Transient` (fetch/push network), `Rejected` (non-fast-forward), `Corrupt` (cache) | Retry / re-observe next pass / drop the cache entry and retry once |
| `ManifestError` | `Unparseable { path }`, `Unsupported` | SkipDependee (reported) |
| `RegistryError` | `Transient`, `RateLimited`, `NotPublished` | Retry / WaitUntil / wait (not an error at the plan level) |
| `AgentError` | `TimedOut`, `Failed`, `GuardRejected { reason }` | consume an attempt |
| `ConfigError`, `AuthError` | — | AbortPass (exit 1) |

- Each lower enum gets an `instance From X EqError`, so `~` widens without
  ceremony (`vbuild/src/hook.vlt:56-58`).
- `disposition : &EqError -> Disposition` is **pure** and table-tested. Retry
  schedules key off it through `Schedule::while_input`.
- **Defects are bugs only.** No `unwrap`, `expect` or `panic!` in effect code.
  A malformed GitHub response is `ForgeError::Invalid`, never a panic.
- Per-item failure is a value. The executor runs each dependee's effect through
  `.exit ()` and keeps going (`settled` in `vbump/src/run.vlt:138-152`). One bad
  repository never stops the pass. A **defect** in one dependee is collected and
  makes the pass exit 101 at the end, after every other dependee has run, so a
  bug is never hidden as "needs-human".

---

## 7. Concurrency and bounds

All bounds are executor-level, so `run_test` and the interleaving explorer can
see them. Nothing uses `tokio::spawn`, threads or `std::thread::sleep`.

| Resource | Mechanism | Default | Why |
|---|---|---|---|
| Observe (per repo snapshot) | `for_each_par repos f (Concurrency::Bounded n)` | 8 | GitHub's primary limit is 5000 points/h; GraphQL queries are cheap but concurrent bursts trip secondary limits |
| GitHub **writes** | `Bounds.forge_write : Semaphore 1` + `sleep 1s` after each mutation | 1 | GitHub REST guidance: make mutating requests serially, ≥1 s apart, or secondary rate limits apply |
| Git network (fetch/push) | `Bounds.git_net : Semaphore` | 4 | disk and network; mirrors are per repo |
| LLM sessions | `Bounds.agent : Semaphore` (`agent.concurrency`), at most that many fixes planned per pass (`planner::queue`), + `.timeout` (`agent.timeout`) | 3 / 45 min | AC5 |
| Dependee jobs per pass | `for_each_par dependees job (Concurrency::Bounded k)` | 4 | each job holds a worktree; jobs touch disjoint repos (one dependee = one repo), so no per-repo lock is needed |
| Registry HTTP | `Bounds.registry : Semaphore` + per-host `CircuitBreaker` | 4 | polite to crates.io/npm/PyPI |

- `Semaphore::with_permit` releases on every exit kind, interrupt included.
  Use core `Semaphore`, not resilience `Bulkhead`, which rejects instead of queueing.
- Structured concurrency: interrupting a pass interrupts and **awaits** every
  job, every running `git` and every LLM session (§9 kills their process groups).
  Never `fork_daemon`.
- Long pure loops (planning over a big world) run in one `sync` step and cannot
  be interrupted. That is fine at this size (hundreds of repositories), but keep
  `plan` linear in edges.

---

## 8. Retries, timeouts, rate limits, breakers

**Timeouts inside, retries around, overall bound outside**, always through
factories:

```
Effect::retry (move \-> caps.forge.0.snapshot r.clone () |> .timeout_fail (secs 30) (\-> timed_out r))
              (Schedule::exponential (secs 1) |> .intersect (Schedule::recurs 3) |> .jittered
                 |> .while_input (\e -> disposition e == Retry))
  |> .timeout_fail (mins 3) (\-> gave_up r)
```

- Every `Schedule` is bounded (`recurs`). There are no hand-written retry loops.
  Retries step on typed failures only; defects and interrupts are never retried.
- **Rate limits**:
  - `gh api` is run with `--include`, so the headers come back on stdout.
  - Pure `classify : Ran -> Result<Body, ForgeError>` reads `x-ratelimit-remaining`,
    `x-ratelimit-reset` and `retry-after`, and maps 403/429 with those headers to
    `RateLimited { until }`.
  - The retry path for `WaitUntil` sleeps until `until` on the executor clock.
    That is deterministic in tests, and `TestExecutor` jumps straight to it.
  - If `until` is further away than `forge.max_wait` (default 15 min), the pass
    aborts with exit 1 and `watch` simply tries next tick.
  - Neither platform's `RetryingHttpClient` (which ignores 403 and HTTP-date
    `Retry-After`) nor resilience's `RateLimiter` can do this, which is why it is
    our own classifier.
- **Writes are retried only when they are ensures** (§10), so retrying is safe.
  `create_release` checks for the tag first.
- **Circuit breaker**: one `id_effect_resilience::CircuitBreaker` per external
  host (api.github.com, crates.io, registry.npmjs.org, pypi.org), shared through
  `Caps` (clones share state). In `watch`, a downed host fails fast instead of
  being hammered every tick. Open breaker → `AbortPass` for GitHub,
  `SkipDependee` for a registry.
- Per-operation defaults (in config): `gh` read 30 s; `gh` write 30 s;
  `git fetch`/`push` 5 min; relock 10 min; LLM session 45 min; whole pass
  (`reconcile --timeout`) none by default, `watch` uses the interval × 3.

---

## 9. Subprocesses, worktrees, the LLM

`proc.vlt`'s live `Runner` is a `rust """` hatch modelled on
`vbuild/src/run.vlt:64-102`:

- `tokio::process::Command`, `stdin(null)`, stdout and stderr piped, `kill_on_drop(true)`.
- **`process_group(0)`, plus a drop guard that `killpg`s the group.** `kill_on_drop`
  kills only the direct child, and `claude`, `cargo` and `nix` spawn
  grandchildren that would outlive a timeout. **Spike S4** proves no
  grandchild survives `.timeout` or an interrupt (an extension of the wave-0 spike).
- **Env allowlist**: `env_clear ()`, then `PATH`, `HOME`, `LANG`, `TMPDIR`, plus
  the `Cmd`'s own `env`. `GH_TOKEN` is passed to `gh` and `git` only, **never** to
  the agent (§13).
- **Output cap**: keep the last N KiB of each stream (default 1 MiB), so a
  runaway `cargo` log can't exhaust memory. `tail_lines` for messages.
- The timeout is `Cmd.timeout` → `.timeout_fail` on the executor clock. Dropping
  the future kills the group. `platform::command` is not used: it captures no
  output, sets no environment and does not kill on drop (command.rs:76, 84-90).

Worktrees are resources and are released on every exit:

```
acquire_use_release (git.worktree mirror branch) (\wt -> job wt) (\wt _ -> git.remove_worktree wt)
```

- Bare mirror per repository under `$XDG_CACHE_HOME/equilibrium/<owner>/<name>.git`,
  `git fetch --prune` each pass. Worktrees under the same root, named by dependee.
- Deleting the whole cache loses nothing (AC2). A corrupt mirror is
  `GitError::Corrupt` → delete it and re-clone once.
- Finalizers are `Effect<(), Never, HNil>`: removing a worktree catches and
  reports its own errors.

LLM session (`agent.vlt`, AC5):

1. `Bounds.agent.with_permit` → fresh worktree on the PR branch → write the
   brief (pure: failing check names, the tail of the CI log, the diff of the
   update, the rules).
2. Run the command template with `.timeout` (process group killed on expiry).
3. **Diff guard (pure)**: the changed paths are inside the repository and not
   under `.github/` or `flake.lock` of unrelated inputs, the total diff is under a
   size cap, no binary files, no secrets pattern. A rejection is `GuardRejected`
   and consumes an attempt.
4. Equilibrium commits and pushes, never the agent. The attempt count is in the
   PR marker (`attempt=N`), so it is stateless and survives restarts.

---

## 10. Idempotency and statelessness, mechanically

- **Target hash**: a stable hash (FNV-1a 64, or `sha2` if it is already in the
  lock) of the sorted `(dependency, version)` list for the dependee. Never
  `DefaultHasher`, whose algorithm is not stable across Rust releases.
- **Ensure, never create**: every write first looks for its own artefact by a
  deterministic key and makes it only when it is absent. "Already exists" is
  success, not an error.

  | Artefact | Key |
  |---|---|
  | issue | marker |
  | branch | `equilibrium/update` |
  | PR | head branch |
  | label | name |
  | release | tag |
  | fork | owner |

- **Crash anywhere is safe**: the order is issue → branch push → PR → label →
  auto-merge, and each step is an ensure. Auto-merge is armed in the pass that
  pushes, while the new commit's checks are pending: on a repository with
  required checks GitHub calls a green pull request clean and refuses to arm
  it (Industrial/nixos-dotfiles#897 sat green, never merged). Arming on a
  later green pass stays as the fallback; a clean pull request is still never
  merged from here (GH-314). A pass interrupted between any two
  steps converges next pass, with no `uninterruptible` masks needed. Keep it that
  way: no step may depend on in-memory state from a previous step that isn't
  re-observable on GitHub.
- **Push with lease**: `git push --force-with-lease=<branch>:<observed sha>`, so
  a human's commit on the branch is never overwritten. A lease failure is
  `GitError::Rejected` → re-observe next pass.
- **Release** is computed from conventional commits since the last tag (pure,
  `version.vlt`), and created only for `Owned` repositories whose default branch
  has commits after that tag (`merged, owned, unreleased commits`).

---

## 11. Observability

- `Out` capability for human output; `Report` is a pure value
  (`status`/`plan`/`reconcile` all end in one). `--json` encodes the same value,
  so the text and JSON outputs cannot disagree. No `println!` in effect code.
- Spans: `.with_span "pass"`, `"observe"`, `"dependee"` (attributes: repo,
  action), `"agent"`. These are core id_effect observability (`with_span`,
  `with_span_attrs`); a tracing subscriber is installed only with
  `RunMainConfig::with_tracing ()` behind `--trace`.
- Metrics (`MetricRegistry`): counters for actions by kind, `gh` calls,
  rate-limit waits, LLM attempts; a histogram of pass duration. `watch` prints a
  one-line summary per tick.

---

## 12. Performance

| Lever | Effect |
|---|---|
| **One GraphQL query per repository** for the snapshot: `viewerPermission`, default branch, `object(expression: "HEAD:<manifest>")` for each known manifest path, `releases(last: 20)`, the PR on `equilibrium/update` with `statusCheckRollup`, labels, the marker issue | ~1 request instead of 6–10, and GraphQL costs points, not requests |
| Manifest discovery once per default-branch SHA | the tree listing is fetched only when the SHA changed (watch keeps a disposable map) |
| Bare mirrors + worktrees | no full clone per pass; worktrees share objects |
| `Cache` (core) for registry facts within a pass | a crate depended on by 20 repos is checked once |
| ~~ETags in `watch`~~ | does not apply to GraphQL (§19) |
| Bounded `for_each_par` (§7) | throughput without tripping secondary limits |
| `World` held behind `Arc`, planner works on borrowed data | no deep clones per dependee |
| Small Voltaic function bodies | compile time grows superlinearly with body size (plan.md) |

Target: `status` over 50 repositories in under 15 s cold, and a quiet `watch`
tick in under 50 GraphQL points.

---

## 13. Safety

- **Token**: read once at the edge (`GH_TOKEN`, or `gh auth token`), held as
  `Secret<String>`, passed only into the `Runner` env for `gh` and `git`. It never
  appears in `Debug`, reports, briefs or logs.
- **The agent never gets the token.** Its env is the allowlist minus `GH_TOKEN`
  and `GITHUB_TOKEN`, and it runs in a throwaway worktree. It can edit files and
  nothing else; equilibrium pushes after the diff guard.
- **Other people's repositories (AC4)**: the role is derived from
  `viewerPermission` in the snapshot. The planner emits only `EnsureFork`,
  `EnsurePr` and `EnsureIssue` for `Downstream`. The executor additionally
  refuses `ArmAutoMerge`, `AgentSession` and `CreateRelease` on a non-`Owned` repo
  as a **defect**, because the planner should never produce one. Both are tested.
- **HTTP**: platform's SSRF guard stays on; registry hosts are an allowlist.
- **Config is closed by default**: unknown keys are an error, not a warning.
  The agent command template must contain `{brief}`. `max_attempts` and
  `timeout` must be set.

---

## 14. Testing

The test decides how effects run: build → provide doubles → `run_test` → assert
on the `Exit`.

| Tier | What | Tools |
|---|---|---|
| Pure | config, version, graph, marker, planner rows, classify, disposition, diff guard | plain `test "…"` blocks |
| Effects over doubles | world, executor, agent bounds, retries and timeouts in **virtual time** (e.g. `exponential(1s) × recurs(3)` waits exactly 7 s) | `run_test`, `expect_exit_success/failure`, `Sim` |
| **Properties** (feature `proptest`) | AC1: on any generated network, `plan` after a completed `reconcile` is `[]`. AC3: an acyclic network with green CI reaches equilibrium in ≤ depth + 1 passes. AC7: a generated cycle is reported and every repo outside it converges. AC6: `plan` leaves the `Sim` unchanged | `prop_check`, generators for DAGs |
| **Model-based** | commands = {release upstream, CI red/green, merge, human push, close PR, crash mid-pass}; the model is the expected `World` | `testing::property::run_state_machine` |
| Interleavings | concurrent dependee jobs and semaphores do not deadlock and do not exceed bounds | `explore_interleavings (seeds) …`, failing seeds pinned in the test |
| Faults | `Sim` takes a seeded fault script: 5xx, rate limit with reset, push rejection, timeout. `FaultPlan` does not exist in 0.13.0, so the simulator owns this, seeded with `TestRandom::seeded` | — |
| Golden | `plan` and `status` text and JSON for fixture worlds | `assert_golden` with `ID_EFFECT_BLESS=1` |
| Live | the `Runner` (timeouts, group kill, env allowlist) and `Git` on temp repositories | `Runtime::global () |> .block_on` (`run_test` treats a real reactor wait as deadlock and panics) |
| Binary | exit codes 0/1/2/101/130 on the built binary, including Ctrl-C and SIGTERM during an LLM session (fake agent = `sleep`), and "no invocation exits 101" over the fixture suite | `std::process::Command` on `CARGO_BIN_EXE_equilibrium` |

`Sim` is one value implementing `ForgeRead`, `ForgeWrite`, `Git` and `Registry`
over shared state (a `Ref` of an in-memory world), fanned out into `ReadCaps` and
`WriteCaps`. Its error texts match the live classifier's for the same fault,
which is tested by feeding recorded `gh --include` outputs through `classify`.

---

## 15. Voltaic conventions for this codebase (0.3.0)

Additions to plan.md's list, each from a tool that compiles today:

- Sequencing: one `effect!` per function with `~` binds (`vbump/src/run.vlt:112-131`).
  Short chains: `|> .flat_map (move \x -> …)`. Combinators go before the bind
  (`~(f x |> .timeout d)`).
- Closures given to id_effect are `move`; clone captures into locals first.
- `Ref` needs ascription outside `effect!`, and a turbofish inside
  (`~state.get::<Never, HNil>()`; `vdeploy/src/agent.vlt:157-193`).
- A literal `()` argument reads as a zero-argument call: use `const UNIT : () = ()`.
- No open-range slices: `xs[a .. xs.len ()]` or `|> .skip a` (this is the
  `run.vlt:41` bug).
- Doubles: `#[cfg(test)] data …` plus `#[cfg(test)] instance …` next to the live one.
- Hatches (`rust """`) only for what Voltaic cannot say: the tokio runner, the
  signal future, the process-group guard, `toml_edit` decor. Keep each under
  ~40 lines and tested.

---

## 16. Spikes (wave 0.75, before wave 1 fans out)

| # | Question | Proof | If it fails |
|---|---|---|---|
| S1 | `run_main` without `supervised` cannot spawn a tokio child; with it, it can | two tiny binaries in a test | use `#[tokio::main]` + `Runtime::run` + `exit_code_for_exit`, and copy the Ctrl-C code (run.rs:139-166) |
| S2 | id_effect `Schema` + `schema-serde` usable from Voltaic for one GraphQL response | decode a recorded snapshot into `RepoSnapshot` with `decode_unknown_all` | hand-written pure decoders over `serde_json::Value`, one per response, in the same place; nothing past them sees `Value` |
| S3 | one GraphQL query returns everything in §12 for a real repo, cost < 5 points | `gh api graphql` against Industrial/assay, recorded as a fixture | fall back to 2–3 REST calls per repo |
| S4 | the group kill leaves no grandchild after `.timeout` and after interrupt | extend the wave-0 spike with `sh -c 'sleep 30 & sleep 30'` | `prctl(PR_SET_PDEATHSIG)` in `pre_exec` |
| S5 | `gh api --include` headers parse into `RateLimited { until }` | recorded 403 secondary-limit and 429 responses | — |

---

## 17. Changes to plan.md and the waves

Shared PRs before wave 1 (in order; each is its own PR, as plan.md requires for
shared files):

1. **foundations-fix**: `run.vlt` line 41 slice; commit `run.vlt`. Merge
   `foundations` → `main`.
2. **errors**: the boundary enums and `Disposition` (§6) in `error.vlt`.
3. **caps**: `caps.vlt` with every class, `ReadCaps`, `WriteCaps`, `Bounds` (§4).
   After this, wave-1 and wave-2 leaves implement classes and never edit interfaces.
4. **deps**: `Cargo.toml` adds `id_effect_resilience`, `proptest` and `schema-serde`
   features (after S2), and dev-dependencies.
5. **spikes S1–S5** (can run in parallel with 2–4; they touch only `spike.vlt` and
   `tests/`).

Leaf changes:

| Leaf | Addition from this document |
|---|---|
| proc-git | process group + guard, env allowlist, output cap, mirrors + scoped worktrees, push with lease |
| forge | `--include` + `classify`, rate-limit `WaitUntil`, ensures, GraphQL snapshot, per-host breaker |
| sim | the fault script, error-text parity, implements all four classes |
| reconcile-core | `marker.vlt`, planner as a total pure function, executor with `settled` + defect collection, `Bounds` |
| cli | argv parse outside `run_main` (exit 2), `supervised`, SIGTERM race, `Report` + `--json` |
| agent | brief + diff guard pure; token-free env; attempts from the marker |
| convergence-suite | properties AC1/AC3/AC6/AC7, state machine, interleavings, golden, binary exit-code tests |

Edits to plan.md: the Capabilities table gains the read/write split; "External
commands" gains the process-group and env rules; the exit-code line; `--dry-run`
≡ `plan`; delete `docs/principles/*`.

---

## 18. Open decisions

1. Add `id_effect_platform` (reqwest + rustls) for registries, or call registries
   through `Runner` with `curl` and skip the dependency? Recommended: platform,
   for its timeouts, SSRF guard and body cap. Decide at wave 2.
2. Voltaic 2.0.0: recommended to stay on 0.3.0 now and migrate in one PR between
   waves 3 and 4, once the code exists to measure the cost.
3. id_effect 3.0.0: revisit when `_cli`, `_platform` and `_resilience` publish 3.x.

---

## 19. As built (2026-12-13)

### Decisions taken

| Question | Decision | Why |
|---|---|---|
| Registries: `id_effect_platform` HTTP or `curl`? (§18.1) | `curl` through the `Runner` (`registry.vlt`) | Three GET endpoints do not pay for reqwest + rustls, and they inherit the runner's timeout, process-group kill and env allowlist. |
| `id_effect_config` for `Secret` | not used | The token is read once at the edge and passed only into `gh`'s `Cmd.env`; `forge::Live` derives `Clone` but not `Debug`, so it cannot be printed. |
| `Schema` + `schema-serde` (S2) | not used | GitHub's and the registries' JSON is decoded by pure, table-tested decoders over `serde_json::Value` (`github.vlt`, `registry.vlt`); nothing past them sees a `Value`. |
| `proptest`, `StateMachine`, `assert_interleavings` | used (dev) | `model_tests.vlt`: a model-based test (release, red CI, tick, pass, human push, closed PR, crash mid-pass; 200 sequences, shrinking) with AC1/AC4 checked after every command and convergence after any disturbance; interleavings of concurrent dependee jobs over 64 seeds with the bounds asserted. AC3 is also a seeded property over random DAGs (`pass.vlt`). |
| Errors: boundary enums (§6) | one `EqError` by disposition, plus `Disposition` | Every caller decides by disposition only; per-boundary enums added types without adding decisions. |
| Voltaic 2.0.0 (§18.2) | not pursued by hand; since 2026-12-22 equilibrium updates itself | `voltaic migrate` 2.0.0 refused 23 of 34 files on emitter-only differences and mistranslated one call (findings on #5), so the dogfood config `ignore`d voltaic-driver/diag. That ignore is gone: Voltaic 3.0.0 is equilibrium's to reach through its own pull request and agent, like any dependee's update. |
| The agent's configuration | the deployment gives the CLI its own (README, "The agent") | Run with the operator's interactive Claude Code settings, every session got read-only permissions it could not answer from `-p`, and the operator's hooks (written for interactive use in particular repositories) besides: no diff, three attempts spent, `needs-human`. The command template now carries the CLI's own settings: no user/project/local settings or MCP servers, `dontAsk` with edits and Bash allowed and pushes and `gh` writes denied. §13 is unchanged: no token in the env, a throwaway work tree, the diff guard, equilibrium pushes. |
| Diff guard limits | `[agent] max_files`, `max_lines` (default 50, 2000) | A port to a new major version of the language a repository is written in touches most of it (equilibrium: 37 `.vlt` files, ~12.5k lines; a rewrite counts each line twice, added and removed). The defaults stay small; the deployment raises them. |
| A session that runs out of time | keeps its work (`executor::attempted`) | Starting every attempt from the pull request's head is already continuation for a session that finishes. A session cut off by `timeout` used to lose everything, so each attempt of a port longer than one session redid the same first stretch. Now what it changed goes through the same guard and is pushed as unfinished work (`fix_message`), and the next attempt's brief says to continue from `git log`. CI judges it like any head; auto-merge never merges it red; the attempt is still spent, so the bound (`max_attempts × timeout` of agent time per target) holds. A session that fails otherwise keeps nothing: its state is unknown. |
| Lanes (`[[repo]] split`) | a repository's update per `dir/*` child directory (`lane.vlt`) | nixos-dotfiles' 31 standalone `rust/tools` crates (253 `.vlt` files, ~73.7k lines, all on Voltaic 0.3.0) in one pull request would be a single port of ~150k changed lines, and would block the root's lock bumps that deploy equilibrium itself. A lane is its own branch (`equilibrium/lane/<dir>`: `equilibrium/update/<dir>` cannot sit beside `equilibrium/update`, and GitHub's `refs(refPrefix:)` wants a prefix ending in `/`), target, pull request, marker and attempts; one GraphQL field lists every lane branch with its pull requests. A lane waits only on the dependencies its own manifests name (`planner::lane_waiting`), so a red root pin does not stall the tools. Lanes get no tracking issue (one issue closed by the first of 31 merges would be noise). The executor runs one repository's actions in turn (`executor::by_repo`): they share a bare mirror, which concurrent fetches would race on. Owned repositories only; a fork keeps one pull request. |
| Contents read in batches | `observe::FILES_PER_QUERY` = 8 | The runner keeps the last 1 MiB of a command's output; 32 `Cargo.lock` files in one contents answer (1.5 MB) were cut at the front and read as "not JSON", so the repository was unreadable. Eight files of ≤ ~100 KB stay well under it. A single file over 1 MiB is still unreadable, as before. |
| A lane's pull requests | asked for by head name (`ForgeRead::pulls_on`, `observe::laned`), `PULLS_PER_QUERY` = 10 lane branches to a query | GitHub's `Ref.associatedPullRequests` answers nothing for the lane refs: on nixos-dotfiles each of 31 lanes with an open pull request (#903–#933) reported `totalCount: 0`. The snapshot's lane field asked for exactly that, so equilibrium saw no lane pull request, re-planned "open a pull request" ×31 every pass and never read their CI (2026-12-22). The refs stay for the branch heads (leases); the pull requests come from `pullRequests(headRefName:)` per lane, for every lane a discovered manifest names and every lane branch there is. A failure makes the repository unreadable that pass: without them every lane would look new. The simulator's refs answer nothing either, and a regression test names the defect. Found only live, after the pull requests existed: the simulator had modelled the association as working. |
| The agent queue | `agent.concurrency` (default 3) bounds sessions at once *and* fixes per pass (`planner::queue`); the rest are `Note::Queued` | A semaphore alone let a pass with 31 red lanes run every fix, one repository's fixes one after another (they shared `by_repo`'s turn): days in one pass. Now at most `concurrency` fixes are planned, the fewest attempts spent first (a waiting fix goes before another round on a fix that ran), then the oldest pull request, repositories in turn so one cannot starve another. A repository's fixes run side by side; its other actions stay in order first. The steps that touch its bare mirror (checkout = fetch + `worktree add`, push, `worktree remove` + prune) take a per-repository lock (`executor::in_worktree_locked`), the sessions do not; a fix's work tree is named by pull request and attempt so two lanes never share one. A pass still waits for its sessions (up to `timeout`): detaching them is a later step. |
| The simulator's squash merge | applies the head's changes since its fork point to the default branch as it is now | It replaced the default branch's files with the head's, so the second of two lanes merged in one tick undid the first. GitHub merges changes, not trees. |
| Attempts and time for a major port | the deployment: `max_attempts = 4`, `timeout = "90m"` | With continuation, attempts add up: 6 h of agent time per target, then `needs-human`. Fewer, longer sessions waste less on re-orientation (each reads the repository, the guide and the logs again); four leave room for CI feedback between them, since a new attempt only starts once CI on the last push is red. |
| AC3 bound | `3 · depth + 1` passes | A hop is three passes since releases are a release pull request and a tag (#13): open the update and arm it, open the release pull request and arm it, tag the merge (the repository's workflow makes the Release between passes). It was `2 · depth + 1` while equilibrium made the release itself, and `3 · depth + 1` before that while arming waited for green. plan.md updated. |
| Releases | a release pull request + a tag; repositories make their own Releases (owner, 2026-12-22) | "equilibrium is only concerned with the pull requests and merges and tags in the repositories." Each repository's release checks differ (assay: `[workspace.package]`, flake.nix `version`, a `## [X]` CHANGELOG section; id_effect: every crate's version; voltaic: a reproducible bootstrap; id_voomkiller: `Cargo.toml` = tag), and `main` is ruleset-protected, so the version moves through a pull request on `equilibrium/release` (`release.vlt`: manifests and versioned requirements on the repository's own packages at the old version, flake.nix, CHANGELOG.md in its own heading style, `cargo update --workspace`), armed for auto-merge, with agent attempts and `needs-human` like an update. Once the root manifests name the next version, `Action::Tag` ensures an annotated tag at that commit (git API: tag object, then ref; at another commit a Conflict, never moved). The repository's tag-push workflow makes the Release and publishes; until equilibrium observes it the repository stays pending and its dependees wait. A repository's first release is a tag at its manifests' version (equilibrium used to refuse to invent a first version); a manifest a human moved past the newest release is taken as is. `publish = true` is refused and `publish.vlt` is gone with equilibrium's own release and registry uploads. Fixes #13. |
| When to arm auto-merge | in the pass that pushes, while checks are pending (as vbump does) | Armed on a later green pass, a pull request on a repository with required checks is CLEAN and GitHub refuses to arm it, so it is never merged (Industrial/nixos-dotfiles#897). A red pull request may be armed; auto-merge never merges red. `ArmMerge` on green stays as the fallback; nothing is merged outside auto-merge (GH-314). The simulator refuses to arm a green pull request, as GitHub does. |
| A pull request that conflicts with the default branch (#21) | read `mergeable`; `attempt=0` rebuilds, agent work gets an attempt that merges the default branch first, then `needs-human` with a comment; `UNKNOWN` waits a pass | GitHub runs no `pull_request` checks on a conflicting pull request and auto-merge cannot merge it, so its CI state is stale and it sat forever (14 nixos-dotfiles lanes, 2026-12-22). The conflict is checked before CI. A rebuild (`Action::Update` on the same target) costs nothing when no agent work is on the branch; with agent work it would throw a port away, so `Action::Fix { merge }` names the default branch's head: `Git::merge` merges it into the work tree and commits it as it came out, conflict markers included, and the session resolves them in a commit of its own, so the diff guard judges only the resolution, not everything the default branch brought (which would trip `max_files` or `.github/` on any busy repository). A merge without conflicts is pushed with no session; the attempt still counts. Attempts spent: `NeedsHuman`, whose handler now also comments the reason (`ForgeWrite::comment`, the one write that is not an ensure, made last). `UNKNOWN` (GitHub works it out lazily after a push to either side) is a `MergeUnknown` note: a red fix against stale logs would waste a session. The simulator merges by file, not by line: a file both sides changed differently conflicts, and gets no CI and no merge. |
| Releasing everyone's merges | after a first release, a repository is pending when any commit since its newest release is worth releasing (`version::worthy`); before one, merged equilibrium work as before | Only equilibrium's own merged pull requests used to count, so work people and agents merged was never released (Industrial/id_voomkiller#14, #15). Not worth releasing: equilibrium's `chore(release)` commits (else a release would release itself again), and `docs`, `ci`, `style`, `test`; a `chore` counts when it touches a manifest or lock file (or says it breaks). GraphQL lists no commit's own files, so those of the commits that would decide it are read in one more query, from each commit's pull request (`ForgeRead::commit_files`), only when no other commit since the release decides it; a commit pushed without a pull request has none, so such a chore does not count. Asking for files in the snapshot's history would cost ~50 points a snapshot. The level is the highest among the commits worth releasing (`release_level`, the existing function, now filtered): breaking → major (minor below 1.0), `feat` → minor (also below 1.0, as `next_version` already did), else patch. |

### Spikes

| # | Outcome |
|---|---|
| S1 | Confirmed: without a fork, a child spawned under `run_main` finds no reactor. `app.vlt`'s `supervised` forks the program, and the live runner forks every child onto its own fiber as well. |
| S2 | Not needed (see above). |
| S3 | One GraphQL query per repository costs **1 point** (recorded as `tests/fixtures/github/snapshot-equilibrium.txt`). |
| S4 | Passed: a grandchild dies with its group on a timeout and on an interrupt (`proc.vlt` tests, and the binary's SIGTERM test). |
| S5 | `github::classify` maps `--include` output to dispositions, every row tested. |

### Departures from the text above

- **ETags (§12)** do not apply: observation is GraphQL (POST), which GitHub
  does not answer with ETags. A snapshot costs one point; a quiet `watch` tick
  over n repositories costs n points.
- **Circuit breaker (§8)**: one, for GitHub, opened only by calls that stayed
  *transient* through their retries (a 404 says nothing about GitHub's
  health), shared by observation and mutations (`policy.vlt`). Registry
  failures do not abort anything: an unknown published version only makes the
  dependee wait.
- **SIGTERM (§5.6)**: the signal raises SIGINT, so it takes run_main's
  interrupt path (exit 130, finalizers run) instead of a race of its own.
- **Releases** (#13; owner, 2026-12-22): equilibrium releases a repository
  once work worth releasing has merged since its newest release, whoever
  merged it (before a first release: only after a merged equilibrium pull
  request in the observed history; see the decision row on releasing
  everyone's merges), and only through pull requests, merges and tags. The release pull request
  on `equilibrium/release` moves the manifests to the next version
  (`release.vlt`); once merged, `Action::Tag` ensures the annotated tag
  `vX.Y.Z` at that commit. It never creates the GitHub Release and never
  publishes: the repository's own tag-push workflow does both, and until
  equilibrium observes the Release the repository stays pending and its
  dependees wait. A first release is a tag at the manifests' version.
  `[[repo]] publish = true` is refused; `publish.vlt`, the registry tokens
  (`Exec.tokens`) and the uploads are gone. Downstream repositories are
  never tagged or released (AC4).
- **Workspaces** (Cargo `[workspace].members`, package.json `workspaces`, uv
  `[tool.uv.workspace]`) are discovered: `workspace.vlt` reads the patterns,
  observe lists `dir/*` globs and fetches the members' manifests through
  `ForgeRead.contents` — two more queries for a workspace, none otherwise.
  `manifests` remains for anything else. Lock files are parsed once per text
  (a workspace's one Cargo.lock is consulted for every member's dependency).
- **Downstream repositories** get a pull request from the viewer's fork and no
  tracking issue (an issue in someone else's repository is noise).
- `Metrics (§11)`: spans (`pass`, `observe`, one per dependee with its
  repository and action) and counters (`metrics.vlt`), in an id_effect
  `MetricRegistry` of each pass's own (so a `watch` tick starts at zero):
  actions by kind (a `Frequency`) and how many failed, GitHub calls (every
  attempt, reads and writes), rate-limited calls (GitHub's, and git
  fetches/pushes it limits: each a wait, or a failure past `max_wait`), agent
  sessions, and the pass's duration (a histogram on the executor's clock).
  Counted by wrapping the capabilities for the pass (`CountedRead`,
  `CountedWrite`, `CountedGit`, `CountedAgent`), so caps.vlt is unchanged;
  outcomes are counted in `executor::execute`. `reconcile` returns a `Passed`
  (plan, outcomes, `PassMetrics`); its text ends with one summary line
  (`report::summary_text`), each `watch` tick too, and `reconcile --json` /
  `watch --json` (one line per tick) print plan, outcomes and metrics as one
  object (`report::pass_json`).

### Test inventory

- 224 inline tests: every pure module table-tested; the forge, git, runner and
  agent live code over scripted or real local processes; the acceptance suite
  (AC1–AC7, a diamond, faults and rate limits, declined pull requests, AC3 on
  30 random networks; releases as release pull requests and tags, a first
  release, idempotent tags, a red release pull request; pass metrics;
  workspace discovery) on the simulator in virtual time; the model-based test
  and the interleavings (`model_tests.vlt`).
- 5 binary tests (`tests/exit_codes.rs`): exits 0, 1 (configuration, auth),
  2 (usage) and 130 (SIGTERM during a pass, the child group gone).
