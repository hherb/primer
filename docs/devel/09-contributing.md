# Contributing

Welcome. The Primer is a young open-source project — a Socratic AI learning companion for children — and outside contributions are genuinely wanted. This chapter is for the contributor who has read the previous eight chapters (or at least [chapter 1](01-getting-started.md) and [chapter 2](02-architecture-overview.md)), has a change in mind, and wants to know how to land it. It covers the repo workflow, the commit and code-style rules CI enforces, two non-negotiable codebase conventions that deserve special attention because reviewers will flag them every time, where to find work that needs doing, and what to expect when you open a pull request.

The tone of the project is collaborative and direct. Reviewers will ask for changes; this is normal and not personal. The goal is shared — a codebase a child can rely on — and any PR that moves the project toward that goal is welcome, no matter how small.

## Repo workflow

The standard fork-and-PR workflow applies. In brief:

1. Fork the repo on GitHub.
2. Clone your fork and add the upstream remote: `git remote add upstream https://github.com/<upstream-owner>/primer.git`.
3. Branch from `main`. Use a short, descriptive name with a category prefix:
   - `feature/...` for new functionality (e.g. `feature/qnn-backend`)
   - `fix/...` for bug fixes (e.g. `fix/resampler-tail-flush`)
   - `docs/...` for documentation-only changes (e.g. `docs/devel-manual`)
   - `refactor/...`, `test/...`, `chore/...` for the obvious cases
4. Keep PRs focused. One logical change per PR is much easier to review than a sweep of unrelated improvements.
5. Push to your fork and open the PR against `main` upstream.

Rebase on top of `main` before opening the PR, and again if `main` advances during review. Merge commits in feature branches make `git log` noisy.

> **Note:** the `src/` directory is the cargo workspace root, but it is not a git submodule — every change still goes through one PR against the repo root. See [chapter 1](01-getting-started.md) for why the workspace lives one level down.

## Commit conventions

Commit messages follow [Conventional Commits](https://www.conventionalcommits.org/). The shape is `type(scope): subject`, where the type is one of the following — these are the ones in active use in `git log`:

- `feat:` — new user-visible feature
- `fix:` — bug fix
- `docs:` — documentation only
- `refactor:` — internal restructure with no behaviour change
- `test:` — adding or fixing tests, no production change
- `chore:` — build, tooling, deps

Scope is optional but encouraged — `feat(speech):` or `docs(devel):` reads better than a bare `feat:` in `git log --oneline`. The subject should be imperative mood, lowercase, no trailing period: `add silero VAD wrapper`, not `Added silero VAD wrapper.`.

> **Note:** commits produced with AI assistance (Claude Code) carry a `Co-Authored-By:` trailer crediting the model, matching the convention already visible in `git log` and the "Claude" row in [ROADMAP.md](../../ROADMAP.md)'s contributor table. Keep the trailer on the final commit line so attribution is greppable.

> **Gotcha:** never use `--no-verify` to skip pre-commit hooks. Hooks exist for a reason; if one fails, fix the underlying issue instead of bypassing it. Likewise, never `git commit --amend` after pushing a branch — force-pushing rewrites history out from under reviewers and breaks line-comment threads. If you need to fix a pushed commit, add a follow-up commit; squashing happens at merge time.

## Code style

CI is the source of truth for style. The required CI job runs four commands, all from `src/`:

```bash
cd src
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --document-private-items
RUSTFLAGS="-D warnings" cargo test --workspace --no-fail-fast
```

[scripts/techdebt-gate.sh](../../scripts/techdebt-gate.sh) runs exactly these four from anywhere in a checkout, so you don't have to remember the environment variables.

The CI workflow at [.github/workflows/ci.yml](../../.github/workflows/ci.yml) runs them in its `cargo test (default features)` job, plus drift guards in separate jobs: `feature-combos` (Linux `cargo check` / clippy / a few test runs and `cargo doc` for the non-default features), `feature-combos-macos` (the Apple-native speech features and fastembed), `android-cross-compile` (the `primer` binary, the Tauri-mobile `primer-gui` and the QNN pieces for `aarch64-linux-android`), and a Gradle-wrapper check. A PR that fails any of these will not merge until it does. Run the four commands locally before pushing — turnaround is faster on your machine than in GitHub Actions.

> **Note:** a PR that touches only `**/*.md`, `docs/**`, `.gitignore`, or `LICENSE` still gets every check, but a cheap `changes` job (`dorny/paths-filter`) tells the heavy jobs to skip themselves, and a skipped job counts as passing. If the `changes` job itself fails, the heavy jobs run anyway. Anything under `data/` is *not* docs: a seed-corpus or ingest change can move retrieval-test results, so it runs the full suite.

### The `cargo doc` gate

`cargo doc` runs with `-D warnings`, so a broken intra-doc link fails CI. Four rules keep it green (details in [CLAUDE.md](../../CLAUDE.md)):

1. A façade module (`mod x;` + `pub use x::*;`) whose `//!` docs link its private submodules carries a module-level `#![allow(rustdoc::private_intra_doc_links)]` with a comment saying why. Keep the links; don't make the submodules `pub` to silence the lint.
2. A link to an item behind a *different* `cfg` gate than the doc (a feature-gated module, a `cfg(test)` item, a `cfg(mobile)` fn, a C symbol) is plain backticked code, not an intra-doc link — it cannot resolve in every build.
3. Never give a module both an outer `///` doc on its `mod` line and inner `//!` docs in its file: rustdoc then resolves every link in the file from the parent's scope. Keep the description in the file's `//!` block and use a plain `//` comment on the `mod` line.
4. No wiki-style `[[name]]` links in doc comments; rustdoc parses the inner `[...]` as a link.

CI does not build the `macos-native-26` arm (it needs the macOS 26 Swift SDK); check it locally with `cargo doc --no-deps --document-private-items -p primer-speech --features voice-loop,silero,cpal,macos-native-26` if you touch it.

The toolchain is pinned to **1.100** in [rust-toolchain.toml](../../src/rust-toolchain.toml), honoured only by the rustup proxy binaries — invoke cargo as `~/.cargo/bin/cargo` so a Homebrew `cargo` on `$PATH` doesn't silently shadow it (see [chapter 8](08-testing-and-debugging.md)).

### The pre-commit hook

A version-controlled pre-commit hook lives at [.githooks/pre-commit](../../.githooks/pre-commit). On any commit that touches `.rs` files it runs `cargo fmt --all -- --check` from `src/` (and fast-skips otherwise), so a formatting drift fails locally instead of after a CI round-trip. Opt in once per clone:

```bash
git config core.hooksPath .githooks
```

The CI step is the source of truth; the hook is an early-warning copy. It skips with a one-line warning when `cargo` isn't on `PATH` and `$CARGO` is unset, so docs-only contributors aren't forced to install rustup.

### Branch protection

Branch protection on `main` is the merge-boundary backstop, and it is wired: the repo settings require the `cargo test (default features)` status check to pass before a PR can merge to `main`. The local hook complements this but does not replace it — the hook closes the loop for direct `git commit`; branch protection closes it at the merge boundary regardless of contributor discipline.

Before opening a PR:

```bash
cd src
cargo fmt
cd .. && scripts/techdebt-gate.sh   # fmt --check, clippy, cargo doc, cargo test, as CI runs them
```

`cargo fmt` writes the changes; `cargo fmt --all -- --check` (what CI runs) only verifies. The `-D warnings` flag promotes every clippy lint to a hard error, matching CI. If clippy flags something you genuinely cannot fix, prefer a narrowly-scoped `#[allow(clippy::lint_name)]` with a comment explaining why, over a workspace-level allow.

> **Note:** the `embedding` feature is now in `default` and built by CI (the cdn.pyke.io ORT download is proven on Linux + macOS). The `speech`, `llamacpp`, `qnn`, and the Apple-native (`macos-native` / `macos-native-26`) features pull heavy native deps (ONNX Runtime, espeak-ng, llama.cpp, the QAIRT SDK, a Swift sidecar) and are *not* part of the default `cargo test` job — CI covers them with clippy/cross-compile drift guards rather than a full test run. If your change touches `primer-speech`, `primer-inference` local backends, or `primer-embedding`, build and test the relevant features locally — see [chapter 7](07-speech-and-voice-loop.md), [chapter 8](08-testing-and-debugging.md), and [chapter 4](04-knowledge-and-retrieval.md).

## No magic numbers

Every numeric in this codebase has a home. Reviewers will flag inline literals every time, so save yourself a round-trip and place them correctly the first time:

- **Invariant constants** go in [primer-core::consts](../../src/crates/primer-core/src/consts/mod.rs), a directory module with one file per area (`retry`, `retrieval`, `pedagogy`, `router`, `speech`, `vocab`, …; add a new `consts/<area>.rs` rather than growing an unrelated one). These are values that have a single right answer for the whole codebase — the BM25-only minimum-score floor `KB_BM25_ONLY_MIN_SCORE`, the RRF fusion `k=60`, the retry budget.
- **Per-subsystem tunables** go into a `*Settings` struct (`ClassifierSettings`, `ExtractorSettings`, `ComprehensionSettings`, `HybridParams`). Every numeric field on a `*Settings` struct is backed by a default const — the struct is the runtime knob; the const is the source of truth for the default. `HybridParams` reads `primer_core::consts::retrieval`; the three analysis crates each keep their defaults in their own `consts.rs` (e.g. [primer-classifier/src/consts.rs](../../src/crates/primer-classifier/src/consts.rs)).
- **Test-only literals** can stay inline; tests are pinning specific scenarios, not establishing project-wide invariants.

A drift test like `default_mirrors_consts` (see [HybridParams in primer-core](../../src/crates/primer-core/src/knowledge.rs)) pins the `*Settings::default()` impls to their `consts.rs` values, so changing one without the other fails the test.

> **Why:** numerics that drift in two places silently degrade behaviour. Centralising them in the `consts` modules makes the next person tuning the system able to find every related value in one place — and makes the next sweep test (see [chapter 8](08-testing-and-debugging.md)) easy to write.

## Categorical text columns are normalised

Every categorical text column in every SQLite schema in this codebase is stored as an integer foreign key into a lookup table — never as inline text. This applies to `speakers`, `pedagogical_intents`, `understanding_depths`, `concepts`, `embedding_models`, and any future categorical column. For closed Rust enums (`Speaker`, `PedagogicalIntent`, `UnderstandingDepth`), the Rust enum is the single source of truth and the lookup table is a derived projection that the storage layer regenerates and validates on every `open()`. Drift — a known id with a different name, or an unknown id — is a hard error.

The full mechanics, including how to add a new variant or a new categorical column without writing a custom migration, are in [chapter 5](05-storage-and-sessions.md). When in doubt: enum first, lookup-table seeding follows automatically.

> **Why:** unbounded text in categorical columns is how schemas drift over months. The hard-error discipline catches drift the first time it happens, not the tenth.

## Where to find open work

Several entry points, in rough order of curation:

- **[ROADMAP.md](../../ROADMAP.md)** — the phase plan. Tells you what is shipped, what is in flight, and what is next. The "what is next" section is the place to look for substantial features that match the project's direction.
- **GitHub Issues** — bugs and feature requests, with labels for `good first issue` and `help wanted` when appropriate. If an issue is unassigned and you want to take it, comment to claim it before starting work. The maintainers also triage issues into `loop:*` labels for their automated tech-debt loop (below): `loop:ready` means one PR's worth of work fixable from the repo alone, `loop:in-progress` means a loop session has claimed it, `loop:needs-human` means it needs a design or product decision first, and `loop:blocked` / `loop:epic` mean waiting on something else or too big for one PR. Avoid issues marked `loop:in-progress`.
- **`// TODO` markers in source** — small, well-scoped tasks left by previous contributors. `git grep -n TODO src/crates` lists them. Each TODO usually has enough context inline to act on; if it does not, ask in the issue tracker before guessing.
- **[SPECULATIONS_AND_IDEAS.md](../../SPECULATIONS_AND_IDEAS.md)** — open-ended ideas, possible directions, things worth exploring but not yet specced. A good place to find work if you want to propose something the maintainers have not committed to. Open an issue first to discuss before writing code against an idea here — these are exploration prompts, not commitments.

> **Note:** the maintainers run a tech-debt elimination loop: the `/techdebt-loop` and `/techdebt-next` skills under [.claude/skills/](../../.claude/skills/) plus the driver [scripts/techdebt-loop.sh](../../scripts/techdebt-loop.sh), which works `loop:ready` issues one fresh agent session at a time, each through plan, tests, review, PR, and merge. You don't need any of it to contribute, but it explains PRs that close one small issue each and the `loop:*` labels.

For larger changes, open an issue or a draft PR first to discuss the approach. A 200-line PR that needs to be rewritten is more painful than a 20-line design sketch that can be redirected.

## How to ask for review

Open the PR when CI is green locally. The PR description should answer three questions:

1. **What** does this change do? One paragraph, plain language.
2. **Why** is the change needed? Link to the issue, the spec, or the user-visible symptom.
3. **How** to verify? The exact commands a reviewer can run to see the change work — usually `cargo test -p <crate>` plus, for behaviour changes, a CLI invocation.

What reviewers will check:

- **Clippy clean and tests added.** Behaviour changes need test coverage; bug fixes need a regression test that fails without the fix.
- **`decide_intent` characterization tests.** If your change touches intent routing, every existing test in the [decide_intent suite](../../src/crates/primer-pedagogy/src/prompt_builder/tests.rs) (the `prompt_builder::tests` sibling module) must still pass, and any new branch in the heuristic needs a new characterization test pinning its behaviour. See [chapter 3](03-inference-and-pedagogy.md) for why this suite is load-bearing.
- **CLAUDE.md updated if conventions changed.** [CLAUDE.md](../../CLAUDE.md) is the agent-facing source of truth for codebase conventions and gotchas. If your change adds, removes, or modifies a convention — a new schema version, a new background-task pattern, a new `*Settings` field, a new gotcha worth warning the next contributor about — update CLAUDE.md in the same PR.
- **Schema migrations are idempotent and additive.** If you added a new schema version, the migration must follow the pattern in [chapter 5](05-storage-and-sessions.md) — `CREATE IF NOT EXISTS`, `pragma_table_info` checks before `ALTER`, the whole body wrapped in `conn.unchecked_transaction()`. Review will be strict here.
- **No `unwrap()` or `expect()` in production code paths.** Test code is fine; production code propagates via `?` or maps to a `PrimerError` variant.
- **Fix it or file it.** If you run into a flaw that is not part of your change — during review, while implementing, while investigating — either fix it in scope, or open a GitHub issue for it as soon as you have confirmed it is real, with file references, a concrete failure scenario, and (where known) a suggested fix. A finding mentioned only in a PR description or a code comment gets lost.

> **Note:** the project does not currently ship a PR template under `.github/`. Use the three-question structure above and you will be in the right shape.

Reviewers aim to leave first feedback within a few days. If a PR sits for longer than a week with no comment, ping it — sometimes things slip.

## License

The Primer is licensed under the **GNU Affero General Public License v3.0** — see [LICENSE](../../LICENSE) for the full text. The AGPL was chosen deliberately: it ensures that downstream users of the Primer (including those running it as a hosted service) retain the same right to inspect, modify, and rebuild the system that the original users have. For a children's product where the data flow includes deeply personal conversational records, that transparency is the point.

Contributions are accepted under the same license — by opening a PR you agree your contribution is licensed under AGPL-3.0. The project does not currently require a separate Contributor License Agreement.
