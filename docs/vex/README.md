# Unaffected component advisories

This directory is the public register for reviewed non-impact decisions. An absent
record means no assertion. Do not infer that a version is safe. Use the private
reporting channel for investigations, then coordinate publication with the advisory.

From the repository root, set the variables below using the actual release, advisory,
component package URL from the CycloneDX inventory, reviewer, reason and evidence.

~~~sh
python3 .github/actions/security/vex.py "$version" "$advisory" "$component_purl" \
  "$author" "$reason" "$impact_statement" "$public_evidence_url"
python3 .github/actions/security/vex.py --check
~~~

Use the release version without a leading v. Choose the applicable OpenVEX reason
from the [generator](../../.github/actions/security/vex.py). Explain the boundary
or mitigation, link a public test or assessment and confirm the exact package
version. Add other affected components as separate statements. Review changes
in a PR, increment the document version and timestamp on correction, and link
the versioned JSON in the release notes and advisory. If the assessment changes
to affected, withdraw the non-impact assertion and publish the correction through
the [security policy](../../SECURITY.md).

CI checks the project's required fields. It deliberately does not use this directory
as a scanner ignore list. Upgrade or remove blocking dependencies before release.
