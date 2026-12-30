# Contributing to EdgeForager

Start with the [offline replay](docs/getting-started.md#first-replay) and [architecture](ARCHITECTURE.md). Use a Linux checkout with the [Rust build tools](docs/rust-install.md).

Check the [roadmap](ROADMAP.md) and [decision process](GOVERNANCE.md). For a new research example, follow the [mandate guide](docs/mandates.md). Record user-visible changes under [Unreleased](CHANGELOG.md#unreleased).

## Run the tests

Every major change must add or update automated tests in the same pull request.
This includes new behaviour, interfaces, storage formats, permissions, dependencies
that change runtime behaviour and release tooling. Cover the expected result and a
failure or boundary case. Describe the tests and any platform gaps on the PR.
Follow the [security policy](docs/security-policy.md) before requesting access,
merging changes or publishing a release.


For changes to model providers, supported platforms or background research, follow the [compatibility testing guide](docs/compatibility-testing.md). It includes a participant script, a model switching exercise and a way to verify that scans continue after disconnecting.

```bash
./install.sh --check --replay
cargo fmt --all -- --check
cargo test --locked --all-targets
cargo test --locked --manifest-path deploy/ec2/launcher/Cargo.toml
node --test tests/*.test.cjs
./edgeforager --help
```

On Apple silicon, check the default build with `cargo test --locked --all-targets`. Then [build the analyst](docs/macos.md#install-the-analyst-from-source) and test the full package. The Linux worker stays inside the Mac executable. The tests use simulated OpenShell and Telegram services.

```bash
export EDGEFORAGER_GUEST_BIN="$PWD/target/aarch64-unknown-linux-gnu/release/edgeforager"
cargo test --locked --features macos-analyst --bin edgeforager --test analyst --test dashboard --test event_moves --test monitor --test collection --test replay --test onboarding --test demo --test doctor --test live --test insights --test templates --test recovery
```

For a focused change, run `cargo test --locked --test collection` for public plan handling, `cargo test --locked --test replay` for the offline CLI or `cargo test --locked research::market` for pricing and scoring. Run the [offline benchmark](docs/rust-install.md#check-correctness-and-measure-offline-replay) when comparing replay performance with a trusted historical checkout.

The [analyst integration test](tests/analyst.rs) includes a separate opt-in test with a synthetic local model. On a prepared OpenShell host, run `cargo test --release --locked --test analyst -- --ignored`. On Apple silicon, keep the worker variable above and add `--features macos-analyst` before `--test`. This starts an actual sandbox and may pull its image. Distinguish unit tests from observed sandbox behavior in your report. Run live tests only with appropriate services, synthetic profiles and permission to contact the selected feeds.

## Measure test coverage

Run the two coverage reports from a clean Linux x64 checkout using stable Rust and Node 24. The Rust report includes inline tests under `rust/` and excludes integration test source, examples and deployment tools. The JavaScript report includes every dashboard script, even files the tests never load.

```bash
rustup component add llvm-tools-preview
cargo install cargo-llvm-cov --version 0.9.4 --locked
cargo llvm-cov --locked --all-targets --ignore-filename-regex '(^|/)(tests|examples|deploy)/' --json --summary-only --output-path target/coverage-rust.json
npx --yes c8@12.0.0 --all --include='rust/web/*.js' --reports-dir=target/coverage-web --reporter=text --reporter=json-summary node --test tests/*.test.cjs
```

Use `data[0].totals.lines` in `target/coverage-rust.json` and `total.lines` in `target/coverage-web/coverage-summary.json`. When sharing results in a pull request, include the tested commit, date, test counts and any skipped checks.

## Find the right code

| Area | Start here |
|---|---|
| Entry point and scan lifecycle | [Main](rust/main.rs) · [CLI](rust/cli.rs) · [Scan and watch](rust/scan.rs) |
| Public settings and feeds | [Plan](rust/plan.rs) · [Requests](rust/feed.rs) · [Base](rust/base.rs) · [Import and screening](rust/collection.rs) |
| Dashboard | [HTTP server](rust/dashboard.rs) · [Browser interface](rust/web) |
| Private analysis | [OpenClaw](rust/analyst.rs) · [OpenShell B](rust/analyst/sandbox.rs) · [Guest](rust/analyst/guest.rs) · [Model routing](rust/analyst/model.rs) |
| Prices, scoring and decisions | [Market calculations](rust/research/market.rs) · [Validator](rust/decisions.rs) |
| Historical research | [Study and swarm](rust/research/study.rs) · [Replay](rust/research/replay.rs) · [Memory](rust/decisions/memory.rs) |
| Delivery | [Channel setup](rust/decisions/channels.rs) · [Alert checks](rust/decisions/alerts.rs) |

## Change public collection

For a personal watchlist, use [Collection settings](docs/features.md#choose-what-to-collect). Changing the default instruments for new installations belongs in [config/sources.json](config/sources.json).

1. When adding a feed, define supported public fields and bounds in `Settings` and `Plan`. Validate both the host configuration and the worker input. Keep private instructions, positions, model details and notification settings out of the serialized plan.
2. Add the request and response parser in [the worker](rust/feed.rs). Limit the [collector policy](policies/collector.yaml) to the required host, HTTP method and path. Keep the [analyst policy](policies/agent.yaml) closed to public destinations.
3. Update the CLI, dashboard preview and importer together. Test invalid or stale responses, disabled feeds, saved settings and explicit overrides. Verify that changing private inputs leaves public requests unchanged.
4. Supply a synthetic fixture or a sample you have permission to redistribute. Document the provider and what the request discloses.

## Change scoring or replay

Keep costs, funding checks and position limits deterministic. Test exact threshold values, missing data and the original route at both quote sizes. A model verdict must never override a failed validation check. A later quote or news revision must never change what was visible to an earlier decision.

## Before opening a pull request

Review [dependency selection and security risks](docs/security-review.md) when changing build inputs or trust boundaries.

- Describe the user-visible change, reproduction steps and tests. Identify any missing hardware or service checks.
- Flag changes to network access, retention, model routing or alerts. Document new endpoints and permissions.
- Remove credentials, private paths, positions, recipient IDs and raw logs from screenshots and fixtures.
- If you change [the architecture diagram](docs/architecture.svg), update [the PNG](docs/architecture.png) too.

## Contribution terms

You retain copyright in your original work. Under section 5 of the [Apache License 2.0](LICENSE), contributions intentionally submitted for inclusion in EdgeForager are licensed under the same terms unless you explicitly state otherwise or a separate agreement applies.

Submit only material you have the right to contribute. For third-party code or data, include its source, applicable license and any required notices in your pull request.

## Third-party terms

EdgeForager’s original code and documentation use the [Apache License 2.0](LICENSE). The embedded [Inter](rust/web/inter-OFL.txt), [JetBrains Mono](rust/web/jetbrainsmono-OFL.txt) and [Source Serif 4](rust/web/sourceserif4-OFL.txt) fonts include their Open Font Licenses. Third-party software, model weights and market data remain subject to their own terms. Check the relevant provider’s permissions before collecting or redistributing data.

## Release the private analyst

Use [GitHub Releases](https://github.com/weijianzhg/edgeforager/releases) in this repository. Keep CI artifacts for development and EC2 trials.

1. Choose a tested commit on `main`. Check the version in `Cargo.toml` and `Cargo.lock`. Push the matching new `vMAJOR.MINOR.PATCH` tag on that commit.
2. The [release workflow](.github/workflows/release.yml) builds the analyst for Linux x64, Linux ARM64 and Apple silicon. It tests fresh installs, upgrades and corrupt downloads. A tag creates a **draft** after all checks pass. Pull requests touching release tooling exercise the same packaging without release permissions.
3. Describe functional and security changes in the release notes, including affected versions, workarounds and any public advisories. [Verify provenance](SECURITY.md#verify-a-release) for each draft asset before publishing.
4. Review the notes, three executables, two Debian packages, `edgeforager.rb`, `install.sh`, `edgeforager-windows.cmd`, `LICENSES.txt` and `SHA256SUMS`. Check the tag and commit. Publish the draft as the latest release only when ready. Fix a published build with a new version.

After publishing, test the [README installation commands](README.md#install-and-get-started) from a clean account without GitHub credentials. Check that the installer selects the right asset and verifies its checksum. Keep setup separate so users can install before configuring OpenClaw.
