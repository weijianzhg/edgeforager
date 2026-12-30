# EdgeForager security review

30 December 2026 · Rust analyst 0.7.0 and release pipeline · [OpenSSF Baseline Level 2](https://baseline.openssf.org/versions/2026-08-28.html#level-2)

The highest priority is keeping private research out of public requests and unintended recipients. A leak can be irreversible. The next priority is preserving the evidence behind each finding. An incorrect signal can survive in research history even after a feed recovers.

## Actors, interfaces and risk

Use the [architecture](../ARCHITECTURE.md) for the sequence of a scan and [operations guide](operations.md) for host setup and recovery. This review covers design and existing test evidence. Repeat it when a change adds a destination, a permission, a data store or a new way to deliver a result.

| Data flow | Risk and impact | Safeguard and residual exposure |
| --- | --- | --- |
| Researcher → [CLI](../rust/cli.rs) or local HTTP [dashboard](../rust/dashboard.rs) → host | High. A shared dashboard link or remote binding can expose research or allow an unwanted edit. | Use loopback and an SSH tunnel. Keep the token private. [Dashboard tests](../tests/dashboard.rs) exercise access and stale writes. A user with access to the host account still has access to its files. |
| Host scheduler → OpenShell A → [public APIs, RSS and Base RPC](../policies/collector.yaml) → host | High. A private instruction could leak into a query. A feed can supply misleading text or stale prices. | Inspect the public plan, validate inputs and stage timestamped results. [Collection tests](../tests/collection.rs) cover public fields. Providers still observe symbols, queries, timing and IP addresses. |
| Host → OpenClaw in B and C → [model route](../rust/analyst/model.rs) → host decision | High. Untrusted text can mislead the model. A hosted endpoint may retain private inputs. | Limit sandbox access with [policy](../policies/agent.yaml), stage evidence, check citations and apply host limits. Review provider terms before sending private context. Verification cannot establish the truth of every sentence. |
| Host → local warehouse, profiles and [backup](recovery.md) | High. A copied archive can expose holdings and notes long after deletion from the original host. | Keep backups in encrypted storage, restrict access and test restoration with synthetic data. The archive itself is unencrypted. |
| Host → [Telegram](telegram.md) Bot API → paired recipient | High. Misdelivery or a compromised chat can disclose findings. | Check recipient and bot identity before enabling alerts. Test pairing with disposable messages. Telegram and the receiving device can retain delivered text. |
| Maintainer → GitHub Actions → [release downloads](../.github/workflows/release.yml) → Linux, macOS or [WSL](wsl.md) | High impact across installations. A replaced installer can run with the user's privileges. | Review build inputs and [verify the exact asset and tag](../SECURITY.md#verify-a-release). An attestation identifies the build. It cannot prove that its inputs were safe. |

For the optional [EC2 deployment](ec2-launch.md), include the AWS account, instance, network rules and storage in the operator's review. Keep the dashboard behind the tunnel and account for retained volumes when decommissioning. Use [the reproducible checks](../SECURITY.md#reproduce-the-security-checks) and distinguish offline fixtures from [observations on a real host](rust-verification.md).

## Dependency selection and builds

Prefer the existing toolchain when possible. For a new dependency, describe the required capability, maintenance status, licence, known advisories, install scripts and any extra network or filesystem access in the PR. Check the upstream source and review transitive changes before accepting the lockfile.

- On Linux, install the [Rust prerequisites](rust-install.md) and run `cargo build --release --locked --bin edgeforager`. Cargo resolves [declared crates](../Cargo.toml) from the [lockfile](../Cargo.lock). The [EC2 launcher](../deploy/ec2/launcher/Cargo.toml) has a separate lockfile. Review each affected lock with the manifest and run the [test suites](../CONTRIBUTING.md#run-the-tests).
- For UI changes, use Node 24 and `npm ci --ignore-scripts` in [market-alerts/ui](../market-alerts/ui). Run `npm run build` and compare the regenerated files as [CI](../.github/workflows/ci.yml) does. Commit the npm lockfile when dependencies change.
- Check runtime versions and image sources separately from Cargo. Review OpenShell, OpenClaw and model updates against [host setup](operations.md#prepare-the-host) and [Apple silicon builds](macos.md). Verify the upstream commit for [weekly Actions updates](../.github/dependabot.yml).

## Threat model for the Rust analyst and release pipeline

The host account holds private research and decides what leaves the machine.
Collectors, model output, feeds, remote clients and chat messages cross distinct
trust boundaries. The trusted base includes the host OS, OpenShell enforcement,
the selected model provider for any data sent to it, and the release workflow.
A compromised host or maintainer can defeat these controls.

| Boundary and critical path | Threat and impact | Required defence and verification |
| --- | --- | --- |
| Browser → dashboard → saved mandate | A different site or stale session changes the research plan or alert recipient. High impact. | Limit binding, require origin, token and revision checks. Run [dashboard](../tests/dashboard.rs) and [research lifecycle](../tests/research_controls.rs) tests and verify rejection leaves state unchanged. |
| Private profile → collector → network | A private field becomes a remote query or redirects expand the allowed destinations. High impact. | Construct an explicit public projection, enforce destination policy and compare public plans for two synthetic private profiles using [collection tests](../tests/collection.rs). Review new destinations before deploying a feed. |
| Web evidence → agents → host → chat | Provider text steers model conclusions or is forwarded to the wrong user. High impact. | Separate read permissions, validate citations and enforce pairing on the host. Check [analyst fixtures](../tests/analyst.rs) and single-use pairing tests. Treat a plausible but false result as residual risk. |
| Backup → restore → profile store | An untrusted archive overwrites a profile or reintroduces stale credentials. High impact. | Validate manifests and paths before publication, isolate restoration and run [recovery tests](../tests/recovery.rs) for corruption, collisions and rollback. |
| CI build → embedded worker → signed distribution | A compromised dependency becomes trusted on every installed host. High impact. | Run dependency and source checks before packaging. Include the worker's Cargo resolution, verify the final executable hashes and independently check provenance. An authentic build can still include a compromised input. |

The maintainer revisits each row when boundaries or major features change. Before
release, record tests run and remaining exposure on the PR. Escalate any failed
isolation or pairing check privately and hold publication until fixed.
