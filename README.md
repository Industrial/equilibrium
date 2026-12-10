# equilibrium

Write software as a network of small tools and libraries, and let the network
keep itself up to date.

`equilibrium` reads a list of GitHub repositories — yours or anyone's — works
out which depends on which from their manifests, and drives every dependee to
its dependencies' **latest release**: a tracking issue and a pull request per
dependee, CI as the gate, an LLM CLI session (Claude Code first) when CI goes
red, and a new semver release of each updated repository so the change
cascades to the next hop. It repeats until nothing is behind: **equilibrium**.

> Status: wave 0 — skeleton and spikes. The commands below are planned; the
> binary answers `--help` and `--version` only.

## Principles

- **Idempotent.** The same world state always yields the same actions; a pass
  run right after a completed pass changes nothing.
- **Stateless.** All durable state is on GitHub: deterministic branch names,
  markers in PR and issue bodies, labels and tags. The local cache is disposable.
- **Polite to other people's repositories.** Where it cannot push, it forks and
  opens a pull request, then waits for their CI and maintainers. It never
  merges, releases or runs an LLM there.
- **Bounded.** LLM sessions have attempt, concurrency and time limits; when they
  run out, the pull request is labelled `equilibrium:needs-human`.

## Usage (planned)

```
equilibrium status    [--config FILE] [--json | --dot]
equilibrium plan      [--config FILE]
equilibrium reconcile [--config FILE] [--dry-run] [--only OWNER/REPO]
equilibrium watch     [--config FILE] [--interval DURATION]
```

## Configuration (planned)

```toml
[agent]
command      = ["claude", "-p", "{brief}"]
max_attempts = 3
concurrency  = 2
timeout      = "45m"

[[repo]]
github = "Industrial/assay"

[[repo]]
github = "someone/their-app"   # not ours: fork + pull request, wait for them
```

Ecosystems: Cargo, Nix flakes, bun/npm and uv first; more by plugin.

## Building

Voltaic (`src/*.vlt`) on id_effect 0.13; `build.rs` compiles the Voltaic into
Rust, so no `voltaic` binary is needed.

```
nix build                   # the package (tests run again in checkPhase)
nix develop -c cargo test
```

Live subprocess tests run on `id_effect::Runtime::global()` (tokio with its IO
driver); everything else runs on `id_effect::testing::run_test` with test doubles.

## License

MIT
