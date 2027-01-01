# Changelog

This log covers changes that affect users and contributors. Check [GitHub Releases](https://github.com/weijianzhg/edgeforager/releases) for downloads and the [security policy](SECURITY.md) for supported releases.

## Unreleased

- Update OpenClaw to 2026.12.26 for the analyst, verifier and full EC2 setup. Refresh the [WSL image](docs/wsl.md#verify-the-sandbox-and-run) and rebuild the document image with `./deploy/documents.sh` if you use private files.

- Attach [private files](docs/private-files.md) to one research mandate in OpenShell. Terminal studies and folder sync use a separate library.

- Build a standalone Pi extension archive with `node integrations/pi/pack.mjs`. It uses the same adapter as the analyst CLI.
- [Bring Mo to your desktop](docs/mascot.md#desktop-pet) with `edgeforager mo`. Close the terminal once the cube appears. Click Mo to start, pause or resume research and open the dashboard.

## 0.8.0 · Draft

### Research from your existing agent

- Install the [native OpenClaw plugin](docs/agent-workflows.md#openclaw) as a package or load the adapter from your local EdgeForager installation. Choose one method per Gateway.
- [Set up a mandate in OpenClaw or Pi](docs/agent-workflows.md), review the sources and frequency, then save it paused or start monitoring. Findings return to the same private conversation. [Watch the OpenClaw demo with simulated prices](README.md#use-with-your-existing-agent).
- Check one US stock against QQQ, SPY, DIA or IWM once or on a schedule. The fixed rule measures underperformance since the previous close and skips stale or misaligned quotes.
- [Try a one-off market question](README.md#use-with-your-existing-agent) with the read-only ClawHub skill or MCP tools, including a [LangChain example](docs/sources.md#langchain). The README release badge now requests a five-minute cache.

### Alert review

- Market Insights remembers each mandate’s priorities and recent alerts. A second model pass can edit or suppress a draft. Compare the commentary with the underlying readings in **Why & evidence**.
- Eligible instant research alerts also use a drafting and review step. Hosted models can incur additional charges.

### Security

- Verify the attested CycloneDX inventory and match file hashes for the three executables and two Debian packages.
- Run dependency, licence, known malware and static checks in CI and before packaging. Document [support windows, credential handling and remediation deadlines](docs/security-policy.md).

[Full release notes and upgrade instructions](deploy/release/notes/v0.8.0.md)

## [0.7.1](https://github.com/weijianzhg/edgeforager/releases/tag/v0.7.1) · 2026-12-30

### Security

- Verify release downloads against the repository, workflow and tag with [GitHub artifact attestations](SECURITY.md#verify-a-release).
- Review [external interfaces and safeguards](docs/security-review.md) and the coordinated vulnerability disclosure process.

[Full release notes and upgrade instructions](deploy/release/notes/v0.7.1.md)

## [0.7.0](https://github.com/weijianzhg/edgeforager/releases/tag/v0.7.0) · 2026-12-30

### Added

- Run `edgeforager demo` to [explore 22 simulated markets](README.md#try-the-offline-demo). Follow a price move from the chart to the alert and open **Why & evidence** to check the numbers. Switch to **Live** with an enabled Market Insights watch.
- Fresh setup offers two starters. Polymarket and Kalshi check prices every ten minutes without a model. Market Insights uses your configured chat model every five minutes. Skip model selection to leave Market Insights paused.
- [Compare AI alerts, Watch and Rules](docs/mandates.md#mandate-guided-market-insights-review) on the same readings. See the price windows, both volume baselines and changes in hourly return correlation. Replay a saved day against the rules.
- **Findings → For review** includes the past 24 hours of alerts from both watches. [Telegram messages](docs/telegram.md#market-insights-delivery) identify the mandate. Market Insights delivery is opt-in.

### Changed and fixed

- Pause a built-in mandate or make an editable copy. Watches due together can share one public snapshot while keeping separate schedules, comparison points and alert histories.
- Scheduled mixed-market scans identify scheduled closures and rank open instruments. Missing or invalid target quotes and stale open-market prices still block analysis.
- Read timestamp-aligned volume with `yahoo.get_history` or [backfill completed five-minute bars](docs/operations.md#five-minute-price-and-volume-history). Five-minute volume survives a quote or longer bar at the same timestamp.
- The private analyst can check local history and test competing explanations over multiple steps. The Agent map shows each active reviewer's position in the team.
- Updated the analyst, verifier, WSL image and full EC2 setup to OpenClaw 2026.12.22. On WSL, [refresh the image](docs/wsl.md#verify-the-sandbox-and-run) before scanning.

[Full release notes and upgrade instructions](deploy/release/notes/v0.7.0.md)

## [0.6.0](https://github.com/weijianzhg/edgeforager/releases/tag/v0.6.0) · 2026-12-28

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
