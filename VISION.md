# Our vision for EdgeForager

**We’re building an open-source, fully autonomous hedge fund research desk that you can run on your own computer.**

You set the mandate. The desk decides what deserves attention, investigates competing explanations, challenges its own conclusions and follows each idea long enough to find out where it was wrong.

We want an individual researcher to be able to ask a question in January, come back in June and see how the answer evolved, which evidence changed it and what the desk missed along the way.

## What we mean by a research desk

Imagine giving EdgeForager this assignment.

> Follow the companies building AI infrastructure. Are they turning demand into cash quickly enough to pay for the next round of expansion? Tell me when the evidence changes.

Over the next two quarters, we’d expect the desk to do five things.

1. **Decide where to look.** Build a list of companies, identify upcoming disclosures and explain which unanswered questions deserve the limited research time available.
2. **Form a view.** Read the filings, build a cash flow model and record the assumptions behind it. Estimate what the next quarter should look like if the thesis holds.
3. **Challenge the explanation.** One analyst sees cash flow improving. A reviewer notices the company took longer to pay suppliers. How much of the improvement would survive if payment timing returned to normal?
4. **Look across the portfolio.** Three apparently separate conclusions might all depend on one large customer keeping its spending plans. Surface that shared risk and identify what would change the assessment.
5. **Come back with the result.** When the next filing arrives, compare it with the original estimate. Explain the largest miss, update the model and preserve the earlier view so anyone reviewing the work can reconstruct the decision.

The desk should know when a development warrants an interruption, when to schedule a follow-up and when the evidence is too weak to draw a conclusion.

## Levels of research autonomy

**We place EdgeForager at L2 today, with parts of L3 working in selected studies.** This is our working assessment. Each level describes a responsibility you can hand over to the desk within the limits you set.

| Level | Role | What you can delegate |
| --- | --- | --- |
| L0 | Assistant | Answer a question when asked. |
| L1 | Analyst | Investigate an assigned question, gather evidence and explain the conclusion. |
| **L2 · Today** | **Continuous analyst** | Watch the markets you follow and start an investigation when something changes. |
| **L3 · Next** | **Research team** | Have agents challenge each other’s findings, record disagreements and check the outcome without another prompt. |
| L4 | Research desk | Prioritise competing investigations, allocate a limited budget and maintain a shared research record across months. |
| L5 | Autonomous institution | Evaluate the desk’s own methods, test improvements against fresh evidence and adopt or reverse changes within rules you set. |

### Where we are today

EdgeForager can [monitor markets on a schedule](https://github.com/weijianzhg/edgeforager/blob/main/docs/operations.md), investigate saved quotes and news, and run independent checks on supported studies. Some [research workflows](https://github.com/weijianzhg/edgeforager/blob/main/docs/research-vault.md#review-and-recall) already include a separate review session and tests on data withheld from the analyst. The remaining challenge for L3 is to make review and follow-up reliable parts of an unattended investigation.

Our [silver study](https://github.com/weijianzhg/edgeforager/blob/main/docs/reports/2026-12-21-muse-vs-inkling.md#what-we-tested) illustrates why judgment matters. A prediction market got 18 of 28 days right. Following the morning trend got 17. **The two forecasts disagreed on only five days.** On 12 days we’d set aside for testing, both got five right.

We want the desk to notice how little evidence separates those forecasts, explain the uncertainty and design a better test. Carrying that responsibility across months of research without someone directing every step is still an open problem.

## Principles we’ll build around

- **The researcher stays in control.** You decide what the desk can access, how much it can spend and when it must stop. EdgeForager has no wallet or signing keys and never places orders.
- **Every material claim should be traceable.** Keep the source, when it became available and the calculation behind the claim. Distinguish observations from interpretations.
- **The original record survives.** Save forecasts, deadlines and conditions that would change the view before the outcome is known. Keep revisions, disagreements and failures visible.
- **Independent checks matter.** Two agents can share the same blind spot. Use reproducible calculations and evidence the analyst hasn’t seen to test its claims.
- **Private research stays under your control.** Make [what leaves the machine](https://github.com/weijianzhg/edgeforager/blob/main/docs/faq.md#who-sees-my-research-question) clear. Use public or synthetic examples for shared experiments.

## How we’ll measure progress

Our first proposed test for **L3** is deliberately narrow. **Can the research team take one question from observation to postmortem without a second prompt?**

Suppose CoreWeave falls further than QQQ. Will it continue to underperform over the next hour? An analyst should make the case and a reviewer should challenge it before either sees the outcome. The desk should preserve both views, record a forecast or explain why it passes, then return an hour later to check the result. If the benchmark quote is missing, the outcome stays unscored.

We’ll compare the desk with a single analyst and a simple rule on the same cases. We’ll report when a reviewer caught an error or introduced one, how often the desk abstained, what it cost and how often a person had to intervene. A result where the simpler approach wins is worth publishing.

Over time, we’ll extend those tests from one investigation to a full research agenda across market sessions and earnings cycles.

## Questions we want to answer together

- Which research decisions benefit from a second agent? Where does it just add cost?
- How should the desk choose between revisiting an old thesis and pursuing a new lead?
- How can it recognise when a lesson from a previous market no longer applies?
- What evidence would convince a working analyst to rely on the desk for part of their coverage?

**Bring us a case that could fool the desk.** In [GitHub Discussions](https://github.com/weijianzhg/edgeforager/discussions), describe what was knowable at the time, what came out later and what a careful analyst should have questioned. A short example with invented numbers is enough. If you’d like to turn one into a reproducible test, start with the [contributing guide](https://github.com/weijianzhg/edgeforager/blob/main/CONTRIBUTING.md).
