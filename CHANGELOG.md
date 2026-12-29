# Changelog

This log covers changes that affect users and contributors. Check [GitHub Releases](https://github.com/weijianzhg/edgeforager/releases) for downloads and the [security policy](SECURITY.md) for supported releases.

## Unreleased

### Added

- Market Insights explains price changes, volume comparisons and hourly correlations in AI alerts and Watch. Open **Why & evidence** to see each baseline and how to interpret the reading.

- [Mandate-guided Market Insights review](docs/mandates.md#mandate-guided-market-insights-review) uses your profile's configured chat model to prioritize and review findings against the mandate. Compare AI alerts, quiet watch items and rules in live Market Insights while keeping Polymarket and Kalshi price alerts model-free.

- Fresh setup offers Market Insights every five minutes alongside the ten-minute Polymarket and Kalshi watch. `edgeforager demo` opens the [simulated dashboard](README.md#try-the-offline-demo). Select **Live** to view readings from your enabled Market Insights mandate.

### Changed

- Scheduled mixed-market scans now rank open instruments while clearly identifying scheduled closures. Missing, invalid or stale open-market prices still block analysis.
- Request timestamp-aligned volume with `yahoo.get_history` or import completed five-minute bars with [warehouse backfill](docs/operations.md#five-minute-price-and-volume-history).

- The Agent map shows the active reviewer's position and team size, such as “Verification agent 2 of 3”, even in Working only.
- Update the analyst, verifier, WSL image and full EC2 setup to OpenClaw 2026.12.22. On WSL, rerun [the image setup](docs/wsl.md#verify-the-sandbox-and-run) before scanning.

## 0.6.0 · Draft

### Added

- Check your setup with `doctor` and preview enabled watches with `watch --dry-run`.
- Use [`status`, `why`, `history` and `diff`](docs/history.md) to inspect watch health, explain alerts and compare saved decisions.
- [Preview and install five research templates](docs/mandates.md) or share your own JSON mandate. Installed copies start paused.
- [Back up, restore or roll back a profile](docs/recovery.md). Recovery checks the backup and creates a separate profile with research stopped and notifications set to local. Backups are unencrypted.
- Install with a [Homebrew formula or Debian package](docs/packages.md), or try the experimental [Windows 11 installer for WSL 2](docs/wsl.md).

### Changed and fixed

- Find selected feeds by symbol, review suggested feeds without losing schedule edits, and get a warning before leaving unsaved mandate changes.
- Retry a failed manual study review from saved drafts. Detect truncated model replies and verify that reviewers received the correct evidence.
- Preserve panel observations during recovery and evaluate pinned verification examples at the original block time.
- Improve Apple silicon builds, test the collector during gateway setup and account for memory pressure when using external models. Model switches now reject missing or empty local files.
- Add contributor templates, a [roadmap](ROADMAP.md) and [governance guide](GOVERNANCE.md). Refresh installation guidance and links to the original hackathon evidence.

[Full release notes and upgrade instructions](deploy/release/notes/v0.6.0.md)

## [0.5.0](https://github.com/weijianzhg/edgeforager/releases/tag/v0.5.0) · 2026-12-27

Set public feeds and schedules per mandate. Compare evidence as it was known at a particular time, and inspect independent verification in the decision report. [Detailed notes](deploy/release/notes/v0.5.0.md)

## [0.4.0](https://github.com/weijianzhg/edgeforager/releases/tag/v0.4.0) · 2026-12-25

Added guided setup, broader financial data coverage and the private analyst on Apple silicon. See the [upgrade guide](docs/desktop.md#upgrading-from-the-older-quote-only-dashboard) if you used the earlier quote dashboard.

## [0.3.0](https://github.com/weijianzhg/edgeforager/releases/tag/v0.3.0) · 2026-12-24

Added desktop onboarding and a starter watch for prediction markets, with more context on price alerts.

## [0.2.0](https://github.com/weijianzhg/edgeforager/releases/tag/v0.2.0) · 2026-12-23

Introduced release downloads, Findings and Activity views, and working hours for scheduled research.
