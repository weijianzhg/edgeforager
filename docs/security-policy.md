# Security and release policy

The repository maintainer owns this policy. It applies to every change to main, including
build tooling, and to every stable or prerelease build. Report incidents through
[private reporting](../SECURITY.md). Never put credentials or exploit details in a public issue.

## Support window

We support the latest stable version from publication until the next stable version
replaces it. During that window we triage bugs and security reports and ship fixes
in a new version. Publication of a new stable release ends security updates and
backports for every previous version. Prereleases are for testing and carry no
maintenance commitment. We still accept reports about any version. Include the
replacement version and upgrade instructions in each release announcement.

## People and credentials

Before granting additional access to source, merge controls, publishing, CI secrets
or private reports, the owner must verify the contributor's identity through an
established independent channel, review prior work and security practices, confirm
MFA and record the need, scope, approver and review date in a private access log.
Grant the smallest role for the shortest practical time. Review permissions quarterly
and revoke them on role change or departure. Update the public responsibilities list
without disclosing private reports or identifiers.

Prefer short-lived workload identities. Store unavoidable release tokens in the
repository or environment secret store. Keep local credentials in the operator's
credential manager. Never commit them or expose them to forks, logs, test fixtures,
artifacts or issue reports. Restrict issuance to the release job that needs it.
Record issuer, owner, scope and expiry, never the value. Rotate long-lived credentials
at least every 90 days and on access changes. For suspected exposure, revoke first,
pause affected publications, review access logs and artifacts, replace the credential,
verify the new scope and operation and coordinate disclosure under SECURITY.md.

## Change and release decisions

The maintainer triages findings within one working day. Count deadlines from discovery.
Record a private tracking item with owner, affected versions, due date and evidence
of the fix. If overdue, pause releases until resolved. Escalate active exploitation
immediately regardless of rating.

| Finding | Merge and publication rule | Remediation target |
| --- | --- | --- |
| Malicious package or active exploitation | Stop and remove it, investigate exposure | Immediately |
| Critical dependency vulnerability | Block | 24 hours |
| High dependency vulnerability or error from the blocking static analysis rules | Block | 7 days |
| Medium vulnerability or static analysis warning | Record and triage | 30 days |
| Low vulnerability or informational static finding | Record and triage | 90 days |
| Forbidden licence | Block, remove or replace | Before merge |
| Unknown or restricted licence, unscored advisory | Review applicability and distribution rights before release | Before publication |

Run the security checks on every pull request and again on the exact release revision.
Review direct and transitive changes, package provenance, install scripts and all
licences, including packages without licence metadata. Record the decision on the PR
or in the private report for sensitive issues. A scanner outage, missing inventory or
unresolved blocking finding stops publication. Only ship a tested main commit.
Do not use an ignored finding, a skipped job or a clean scan of a different revision
as evidence. Review the generated inventory against the shipped packages and verify
the published hashes and attestations before announcing the release.

## Exceptions and disclosure

For each component advisory determined not to affect a release, publish a versioned
[OpenVEX](https://github.com/openvex/spec) document in docs/vex/ linking the advisory,
exact affected component package URL and product version, status, dated assessment
and evidence explaining why users are unaffected. Link it from the release notes.
Reassess on any relevant change and supersede stale statements. Never claim an
unassessed issue is harmless. VEX cannot waive malware or licensing restrictions.
For a static analysis false positive, document the specific code path and a regression
test. Change the rule only after validating both positive and negative fixtures.
