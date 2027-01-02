# equilibrium

Write software as a network of small tools and libraries, and let the network
keep itself up to date.

`equilibrium` reads a list of GitHub repositories — yours or anyone's — works
out which depends on which from their manifests, and drives every dependee to
its dependencies' **latest release**: a tracking issue and a pull request per
dependee, CI as the gate, an LLM CLI session (Claude Code first) when CI goes
red, and a new semver release of each updated repository so the change
cascades to the next hop. It repeats until nothing is behind: **equilibrium**.

> Status: waves 0–5 built and tested (the acceptance criteria AC1–AC7 run on an
> in-memory GitHub); `status` and `plan` verified read-only against real
> repositories. See `docs/plan.md` and `docs/plan-architecture.md` §19.

## Principles

- **Idempotent.** The same world state always yields the same actions; a pass
  run right after a completed pass changes nothing.
- **Stateless.** All durable state is on GitHub: the branch
  `equilibrium/update`, a marker in pull request and issue bodies
  (`<!-- equilibrium:target=… attempt=… human=… -->`), labels and tags. The
  local cache (bare mirrors, work trees) is disposable.
- **Polite to other people's repositories.** Where it cannot push, it forks and
  opens a pull request, then waits for their CI and maintainers. It never
  merges, releases or runs an LLM there.
- **Merged by GitHub alone.** equilibrium never merges a pull request itself:
  it arms GitHub's auto-merge in the pass that pushes the update, while the
  checks are still pending, and GitHub merges once the required checks pass
  (never while CI is red). A later pass on a green, unarmed pull request arms
  it as a fallback; GitHub refuses that for one it calls clean, and such a
  pull request is left open, not merged from here.
- **Bounded.** GitHub mutations one at a time. LLM sessions are a queue:
  at most `agent.concurrency` (default 3) at once across all repositories and
  at most that many started per pass, the fix with the fewest attempts spent
  (then the oldest pull request) first and repositories in turn; the rest are
  noted `queued for an agent (4th)` and wait for a later pass. Each session has
  attempt and time limits (the whole process group is killed); when attempts
  run out, the pull request is labelled `equilibrium:needs-human` once.

## Usage

```
equilibrium status    [--config FILE] [--json | --dot]
equilibrium plan      [--config FILE] [--json]
equilibrium reconcile [--config FILE] [--dry-run] [--only OWNER/REPO] [--fail-on-needs-human] [--json]
equilibrium watch     [--config FILE] [--interval DURATION] [--json]
equilibrium doctor    [--config FILE] OWNER/REPO...
equilibrium example-config
```

- `status` — each repository's role, newest release and what it is behind.
- `plan` — what `reconcile` would do now; changes nothing (`reconcile --dry-run`
  is the same).
- `reconcile` — one pass: observe, plan, act; for cron or CI.
- `watch` — a pass every interval (default `10m`); SIGTERM and Ctrl-C stop it
  cleanly.
- `doctor` — whether each repository keeps the contract equilibrium relies on:
  Cargo.toml version = newest tag, CHANGELOG.md, `.github/workflows/publish.yml`,
  a ruleset on the default branch with required checks (`coverage` among them is
  a warning for now), auto-merge allowed, the GitHub App installed (known only
  with an installation token), topic `id-v`. One line per check; exit 1 on any
  failure. The configuration is optional (only its `token_file` is used).

The configuration defaults to `$EQUILIBRIUM_CONFIG`, else `./equilibrium.toml`.
GitHub access: `[github] token_file` (read again for every call, for a rotating
GitHub App installation token), else `GH_TOKEN` / `GITHUB_TOKEN`, else `gh auth`.

Exit codes: `0` done, `1` the pass failed (configuration, auth, a GitHub that
stays down), `2` usage, `101` a bug, `130` interrupted.

## Configuration

`equilibrium example-config` prints a commented one. In short:

```toml
label    = "equilibrium"   # on issues and pull requests
interval = "10m"           # watch

[agent]                    # the LLM CLI for red CI; {brief} or {brief_file}; {cause}, {purpose}
command      = ["claude", "-p", "{brief}"]
max_attempts = 3
concurrency  = 3           # agent sessions at once: a queue (see Bounded)
timeout      = "45m"
max_files    = 50          # the diff guard: the most one session may change
max_lines    = 2000        # (lines added + removed); raise both for major-version ports
guide        = "…"         # optional: the operator's notes for this round of updates, in every brief

[[repo]]
github = "Industrial/assay"

[[repo]]
github    = "Industrial/id_effect"
manifests = ["tools/extra/Cargo.toml"]   # optional: workspaces are discovered; list anything else

[[repo]]
github  = "Industrial/voltaic"
release = true             # release PR + tag after merged work, anyone's (default)

[[repo]]
github = "someone/their-app"   # not ours: fork + pull request, wait for them

[[repo]]
github = "someone/pinned"
ignore = ["voltaic-driver"]   # dependencies to leave where they are (noted in status/plan)

[[repo]]
github = "Industrial/nixos-dotfiles"
split  = ["rust/tools/*"]  # each child directory its own lane (see below)

[[discover]]               # members by GitHub topic, asked every pass: a repository
topic     = "id-v"         # given the topic is managed from the next pass on, with
owner     = "Industrial"   # [[repo]] defaults (a listed one keeps its own settings);
installed = true           # only the GitHub App installation's repositories
ignore    = ["id_effect"]  # optional: a found repository's [[repo]] ignore
```

With `[[discover]]`, the `[[repo]]` list may be empty.

### Releases

`release` (default `true`): once work worth releasing has merged since its
newest GitHub Release, whoever merged it (a person, an agent or equilibrium),
the repository gets its next release. Worth releasing is any commit of the
default branch except equilibrium's own `chore(release)` commits and commits
whose conventional type is `docs`, `ci`, `style` or `test`; a `chore` counts
only when it touches a manifest or lock file (by its pull request's files)
or is marked breaking. A repository that has never released waits, as
before, for equilibrium's own merged work. The release comes in two steps
that are both pull requests and merges and tags, never a GitHub Release or
an upload (owner decision, 2026-12-22; Industrial/equilibrium#13):

1. **The release pull request** on `equilibrium/release`,
   `chore(release): vX.Y.Z`, moves the repository to the next version: the
   root and member manifests at the old version (`[workspace.package]`,
   `[package]`, package.json, pyproject), versioned requirements on the
   repository's own packages, `version = "…";` in flake.nix, a CHANGELOG.md
   section in the file's own heading style, and `cargo update --workspace`
   for Cargo.lock. It is armed for auto-merge like an update; red CI gets
   agent attempts, then `equilibrium:needs-human`.
2. **The tag.** Once the manifests name the version, equilibrium makes the
   annotated tag `vX.Y.Z` at that commit (an ensure; a tag is never moved).

The repository's own tag-push workflow then makes the GitHub Release and
publishes. Until that Release is there the repository counts as pending, so
its dependees wait for it. The next version follows the commits worth
releasing since the newest release, the highest bump among them (`feat` →
minor, `!`/`BREAKING CHANGE` → major, anything else → patch; below 1.0 the
minor is the breaking position, so a breaking change and a `feat` both move
it). A manifest a person moved past the newest release is taken as it is. A
repository that has never released gets its first tag at the version its
manifests name. `publish = true` is refused: publishing is the repository's.

### Lanes

By default a repository has one update: every dependency that is behind,
moved in one pull request on `equilibrium/update`. A repository of standalone
projects (31 crates under `rust/tools/`, say) can be `split`: with
`split = ["rust/tools/*"]` each child directory is a lane, found the way
workspace members are, with its own branch (`equilibrium/lane/rust/tools/vci`),
pull request, marker, agent attempts and `needs-human`. A lane waits only on
the dependencies its own manifests name, so one tool's port neither waits for
nor blocks another's, and the root manifests keep `equilibrium/update` and the
tracking issue. A lane's pull requests are looked up by their head name
(`equilibrium/lane/<dir>`; GitHub's refs do not name them). A repository's
actions run one after another, except its agent fixes, which run side by side
and take turns only for the steps that touch the shared mirror (checkout, push,
clean-up); repositories still run side by side. Lanes apply where equilibrium can
push: a fork gets the one pull request.

### The agent

On a red pull request in a repository it owns, equilibrium checks out the pull
request's head in a throwaway work tree beside its cache, writes a brief beside
it (never inside), and runs `agent.command` there with its environment
allowlist and no GitHub token. The brief names the failing checks and the end
of their logs, the update (a semver-breaking one is marked), and for each
upstream release its notes and source at the tag, with the instruction to read
the CHANGELOG and migration guide and to use a migration tool when the guide
describes one, installing tools under `$TMPDIR`. It points the agent at the
repository's own AGENTS.md / CLAUDE.md, the session's time limit and the diff
guard's limits. `[agent] guide`, when set, goes into every brief under
"Guidance for this update": the operator's notes for a round of updates, such
as which new upstream helpers replace code the repositories copied.

Then the diff guard: nothing under `.github/`, nothing secret-shaped, no
binaries, at most `max_files` files and `max_lines` lines. What passes,
equilibrium commits and pushes; the agent never does. Every attempt is counted
in the pull request's marker. A session cut off by `timeout` keeps its work:
what it changed by then goes through the same guard and is pushed as
unfinished, so the next attempt starts from it rather than from scratch. A
session that fails any other way keeps nothing.

A relock that fails (cargo refusing the new versions: say the update needs
rusqlite 0.41 while the repository pins 0.37, and both link sqlite3) does not
stop the update. The pull request goes out with the manifests moved, the lock
file as it was, cargo's error kept in its body, and auto-merge not armed. The
next pass hands it to an agent attempt whatever CI says; the brief says the
manifest bump is done, quotes the error and asks the session to make the new
versions resolve (move the conflicting dependency, relock) within the diff
guard's limits. An attempt that finishes drops the error from the body and
arms auto-merge; from then on CI judges it. Once attempts run out, the pull
request gets `equilibrium:needs-human` and a comment with the error's last
line. A relock that cannot run, or runs out of time, still fails the update.

A pull request the default branch moved under can stop merging: GitHub
reports it `CONFLICTING`, runs no checks on it and auto-merge cannot merge
it. equilibrium reads `mergeable` for each of its pull requests. Conflicting
and with no agent work on it (the marker's `attempt=0`), the branch is built
again from the default branch, as for a new target. With agent work on it,
which a rebuild would throw away, the next attempt starts by merging the
default branch's head into the work tree; equilibrium commits that merge as
it came out, conflict markers included, and the brief names the conflicted
files and asks the session to resolve them, keeping both sides (the diff guard
then judges only the resolution). A merge without conflicts is pushed with no
session. Once attempts run out, the pull request gets `equilibrium:needs-human`
and a comment that it conflicts with the default branch. While GitHub is
still working out whether a pull request merges (`UNKNOWN`), equilibrium
waits for the next pass.

The agent CLI should run with a configuration of its own, not the operator's
interactive one. For Claude Code, for example:

```toml
command = ["claude", "-p", "--setting-sources", "", "--settings", "/path/to/agent-settings.json",
           "--strict-mcp-config", "--permission-mode", "dontAsk", "--no-session-persistence",
           "Your task is in the file {brief_file}. Read it first and follow it."]
```

`--setting-sources ""` loads no user, project or local settings (so none of
their hooks, plugins or permission rules), `--strict-mcp-config` no MCP servers,
and `dontAsk` denies whatever the settings file does not allow: allow `Read`,
`Edit`, `Write`, `Glob`, `Grep` and `Bash`, and deny `git push`, `git commit`
and `gh` writes there. `{brief_file}` rather than `{brief}` keeps a long brief
out of argv (Linux caps one argument at 128 KiB).

Two more placeholders say where a session came from, for an agent runner that
keeps it: `{cause}` is the pull request's URL and `{purpose}` the brief's first
line. Through vpilot: `"vpilot", "run", ".", "--origin", "equilibrium", "--cause",
"{cause}", "--purpose", "{purpose}", …`, and vatlas groups a pull request's
attempts under it.

After each pass (`reconcile`, every `watch` tick) a summary line counts the
actions by kind, failures, GitHub calls, rate-limited calls, agent attempts
and the pass's duration; `reconcile --json` and `watch --json` print the
plan, outcomes and these metrics as JSON.

Ecosystems: Cargo (`Cargo.toml`/`Cargo.lock`), Nix flakes
(`flake.nix`/`flake.lock`), npm and bun (`package.json` and its lock), uv
(`pyproject.toml`/`uv.lock`) — git pins to a GitHub tag, and registry
dependencies on crates.io, npm and PyPI.

## Building

Voltaic (`src/*.vlt`) on id_effect 0.13; `build.rs` compiles the Voltaic into
Rust, so no `voltaic` binary is needed.

```
nix build                   # the package (tests run again in checkPhase)
nix develop -c cargo test
nix develop -c cargo clippy --all-targets --locked -- -D warnings
```

Live subprocess tests run on `id_effect::Runtime::global()` (tokio with its IO
driver); everything else runs on `id_effect::testing::run_test` with test
doubles, in virtual time. No test touches the network.

## License

MIT
