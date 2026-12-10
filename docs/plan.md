# equilibrium — design and plan

## Goal

Keep a network of GitHub repositories on each other's latest releases.
`equilibrium` reads an explicit list of repositories (ours or anyone's),
derives the dependency graph from their manifests, and drives every dependee
whose pin is behind its dependency's **latest release** to that release: a
tracking issue and a pull request per dependee, CI as the gate, an LLM CLI
session when CI fails, and — for repositories we own — a new semver release
after the merge, so the change cascades to the next hop. It repeats until
nothing is behind.

## Guarantees

| # | Guarantee |
|---|---|
| AC1 | **Idempotent.** A pass run right after a completed pass performs zero mutations. |
| AC2 | **Stateless.** All durable state is on GitHub (branches, markers in PR/issue bodies, labels, tags). Deleting the local cache loses nothing. |
| AC3 | **Convergent.** On the forge simulator, any acyclic network with green CI reaches equilibrium within `depth + 1` passes after a release. |
| AC4 | **Safe on others' repositories.** No push permission ⇒ fork + PR only; never auto-merge, LLM session or release. |
| AC5 | **Bounded LLM use.** Max attempts, max concurrency, timeout with kill; exhaustion labels `equilibrium:needs-human` once. |
| AC6 | **Dry run is pure.** `plan` / `--dry-run` performs zero mutations and prints exactly what `reconcile` would do. |
| AC7 | **Cycles are reported, not fatal.** A cycle is reported with its path; repositories outside it still reconcile. |

Out of scope for v1: forges other than GitHub, pins that are not semver
releases, observing deployments beyond release/publish, LLM sessions on
repositories we cannot push to.

## Shape

```
equilibrium reconcile  one pass: observe → plan (pure: World → [Action]) → act
equilibrium watch      passes on an interval
equilibrium plan       observe → plan → print (dry-run capabilities)
equilibrium status     observe → drift table / graph (--json, --dot)
```

### Roles (derived from permissions, never configured)

| Role | Condition | May do |
|---|---|---|
| owned | push permission | branch, PR, auto-merge, LLM fix, release, publish |
| downstream | no push, depends on a member | fork + PR; then wait for their CI and maintainers |
| upstream | no push, no member dependencies | read releases only |

### Capabilities

Each is a Voltaic `class` behind an `Arc` newtype, gathered in one `Caps`
value; live implementations and test doubles sit side by side.

| Capability | Live | Doubles |
|---|---|---|
| Forge | `gh api` + GraphQL | `Sim` (in-memory GitHub), `Recording`, `DryRun` |
| Git | `git` through the process runner | real git on temp repositories |
| Ecosystem (Cargo, Nix, npm/bun, uv) | manifest parse/edit; relock commands | fixtures, scripted relock |
| Registry (crates.io, npm, PyPI) | HTTP JSON | canned |
| Agent (LLM CLI) | command template (`claude -p {brief}` first) | scripted |

### One dependee per pass

The unit of work is a **dependee**: all of its drifting edges whose upstream is
**settled** (has no drift of its own). This yields topological waves and makes
a diamond move once. Branch `equilibrium/update`; marker
`<!-- equilibrium:target=<hash> attempt=N -->` in the PR body.

| Observed | Action |
|---|---|
| no drift | — |
| drift, an upstream unsettled | — (waiting) |
| drift, no PR | issue + deterministic branch + PR (fork for downstream) |
| PR open, target changed | rewrite branch, reset attempts |
| PR open, CI pending | — |
| CI green, owned | arm auto-merge |
| CI green, downstream | — (their merge) |
| CI red, owned, attempts left | LLM session in a throwaway worktree → diff guard → equilibrium pushes |
| CI red, attempts exhausted or downstream | label `equilibrium:needs-human` once |
| merged, owned, unreleased commits | next semver from conventional commits → tag + GitHub release → publish (opt-in) |
| closed unmerged, same target | — (declined until the next release) |

## Waves (one leaf = one pull request)

| Wave | Leaves | Files owned |
|---|---|---|
| 0 ✅ | repo-bootstrap | skeleton, CI, spikes |
| 0.5 ✅ | foundations | `error.vlt`, `model.vlt`, module stubs, this document |
| 1 ∥ | config-model · versions · graph · proc-git · forge | `config.vlt` · `version.vlt` · `graph.vlt` · `proc.vlt`+`git.vlt` · `forge.vlt`+`sim.vlt` |
| 2 ∥ | eco-cargo · eco-nix · eco-npm · eco-uv · registry | `eco_*.vlt`, `registry.vlt`, `tests/fixtures/<eco>/` |
| 3 | reconcile-core → cli | `world.vlt`, `planner.vlt`, `executor.vlt`, `cli.vlt`, `app.vlt` |
| 4 ∥ | agent · release | `agent.vlt`, `release.vlt` |
| 5 ∥ | watch · convergence-suite | `watch.vlt`, property tests (AC1–AC7) |
| 6 | dogfood | an `equilibrium.toml` over real repositories |

`error.vlt`, `model.vlt`, `lib.rs` and `Cargo.toml` are shared: change them in
their own pull request, never inside a leaf that runs in parallel with others.

## Building, testing, conventions

```
nix develop -c cargo test
nix develop -c cargo clippy --all-targets --locked -- -D warnings
nix build                      # package; tests run again in checkPhase
```

- Tests are inline `test "…"` blocks in each `.vlt` file.
- Effects over test doubles run on `id_effect::testing::run_test` (virtual
  clock). Live child processes need tokio's IO driver: run those on
  `id_effect::Runtime::global () |> .block_on`.
- Every live capability has a double; no test touches the network.
- Voltaic 0.3.0 rules learned the hard way:
  - multi-line strings use `"""`;
  - `if` takes block form (condition, newline, indented body), not `then … else` inline;
  - `f (x).1` parses as `f ((x).1)`: bind the call to a name first;
  - `"#{x}"` alone lowers to `x`, not a `String`: use `.to_string ()`;
  - write `(expr)?`, not `expr?`; no tuple patterns in `for` heads or lambda
    parameters; no `as` casts; keep functions small (compile time grows
    superlinearly with one body's size); never run `voltaic fmt`;
  - errors from plain `cargo build` point into `OUT_DIR/*.rs`; the `.vlt`
    location is in the build-script diagnostic above them.
- toml_edit: replace values in place; `insert` replaces the key and drops the
  comment above it.
- External commands: the tokio runner (`proc.vlt`), not
  `id_effect_platform::command` (it captures no output and sets no environment).
