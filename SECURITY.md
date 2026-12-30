# Security policy

## Reporting a security concern

Please [report a vulnerability privately on GitHub](https://github.com/weijianzhg/edgeforager/security/advisories/new). Keep sensitive details out of public issues, discussions and social posts.

Include the EdgeForager version, operating system, local or hosted model configuration, expected behaviour, observed behaviour and potential impact. Use a synthetic example. Remove tokens, dashboard URLs, holdings, private instructions and identifying data from logs or screenshots.

Our target is to acknowledge reports within five working days. We will coordinate with you on next steps, disclosure timing and any credit you would like to receive.

## Coordinated disclosure

The maintainer checks which versions and configurations are affected, agrees on a private update schedule with the reporter and coordinates a fix or mitigation with affected upstream projects. We aim to publish when a fix is available. If users face immediate harm, we may publish protective steps sooner. We will discuss delays and credit with the reporter before publication.

We publish confirmed vulnerabilities in [GitHub Security Advisories](https://github.com/weijianzhg/edgeforager/security/advisories) and link them in the [release notes](https://github.com/weijianzhg/edgeforager/releases). Each notice should identify affected versions, how to check exposure, impact, workarounds, fixed versions and any CVE. We omit private reports and identifying details unless the reporter agrees.

## Reporting ordinary bugs

For a defect with no security or privacy impact, search [existing issues](https://github.com/weijianzhg/edgeforager/issues) first. If you find no match, [open an issue](https://github.com/weijianzhg/edgeforager/issues/new) with the version, operating system, minimal steps using sample data, expected result and actual result. Leave out raw logs and private data. If you are unsure whether a bug affects security, use the private channel above.

## Supported releases

We support the latest stable release until its successor ships. Older versions
then stop receiving security updates. We welcome reports about all versions.
See the [support, access and remediation policy](docs/security-policy.md) and
[threat model](docs/security-review.md).

## What leaves your machine

Public feeds can see symbols, search terms, IP addresses and request timing. Keep confidential context in private instructions. Your chosen model receives your research question. Hosted providers may also receive holdings, instructions and other evidence. Telegram receives alerts you enable. Protect your local research history and backups.

Before starting a watch, inspect the first mandate’s public plan with `edgeforager collect --dry-run`. Keep the dashboard URL private. Use an SSH tunnel for remote access. See the [privacy FAQ](docs/faq.md#who-sees-my-research-question) for model routing and the [architecture](ARCHITECTURE.md) for sandbox boundaries.

## Verify a release

For releases built with the [attestation step](.github/workflows/release.yml), check the file **before** you run it. Download the file from [GitHub Releases](https://github.com/weijianzhg/edgeforager/releases), set `TAG` to the exact release tag and use a current GitHub CLI. Substitute your downloaded filename for the Linux example.

```sh
gh attestation verify edgeforager-linux-x64 \
  --repo weijianzhg/edgeforager \
  --signer-workflow weijianzhg/edgeforager/.github/workflows/release.yml \
  --source-ref "refs/tags/${TAG:?Set TAG to the release tag}"
```

A match links these bytes to the repository, workflow and tag. If verification fails, stop and check the file and tag. Older releases may lack attestations. A checksum from the same download site can detect corruption but cannot independently establish who built the file.

## Reproduce the security checks

The [security review](docs/security-review.md) maps external interfaces to risks, safeguards and remaining exposure.

Run these from a Linux checkout with Rust installed. They use test profiles and synthetic inputs.

| What to check | Command |
| --- | --- |
| Private instructions and balances stay out of the public collection preview | `cargo test --locked --test collection` |
| Changes to the dashboard require the expected origin, token and revision | `cargo test --locked --test dashboard` |
| Sandbox policy and gateway restrictions | `cargo test --locked --bin edgeforager -- analyst::sandbox::` |
| Credentials stay out of guest configuration | `cargo test --locked --bin edgeforager -- only_one_provider_and_no_secrets_in_guest_configuration` |

These checks cover specific behaviours. They cannot establish how a remote model operator handles data. The [December 2026 isolation benchmark](docs/isolated-privacy.md) measured the historical Python launcher. Its results do not establish privacy for the current Rust implementation. The [OpenSSF Baseline record](https://www.bestpractices.dev/en/projects/18868/baseline-1) is a project self-assessment.
