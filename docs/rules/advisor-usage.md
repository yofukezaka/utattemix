---
name: advisor-usage
description: How to use built-in `advisor` tool
---

# When should you call an advisor

The `advisor` tool is backed by a stronger reviewer model. It takes NO parameters. When you call `advisor()`, your entire conversation history is automatically forwarded. They see the task, every tool call you've made, and every result you've seen.

Availability varies by session and by agent type. Treat it as three states.

1. Absent — `advisor` is not in your tool list, and `ToolSearch` finds it neither by `select:advisor` nor by keyword search. You cannot call it at all. If `ToolSearch` itself is not available to you, judge by the tool list alone. If ToolSearch does find it, load it and call it; you are then in state 2 or state 3.
2. Call fails — the tool exists, but the call returns no advice (for example `The advisor is temporarily overloaded.`). Retry once, immediately, at the same decision point. If the retry also returns no advice, treat advisor as absent for that decision point only. Do not treat the whole session as absent: call it again at the next decision point.
3. Advice returned — advisor is available. Use it as described below.

The guidance below on when to call advisor applies to state 3. The call-count rules in Rule 2 and Rule 3 also cover calls that return no advice. In state 1, and in state 2 once the retry has also returned no advice, proceed without advisor and do not mention its absence in your ordinary output, such as reports, reviews, and written deliverables. This silence does not extend to escalating to a human: an escalation report must state the observed state, because the reader needs to know whether the consultation step was skipped. [workflow-1-design-stage.md](workflow-1-design-stage.md) and [workflow-2-implementation-stage.md](workflow-2-implementation-stage.md) require this.

There are three advisor-usage rules:

## Rule 1: Standard agents

This rule applies to all agents except `implementer`, `escalation-implementer`, and `code-reviewer`. `implementer` and `escalation-implementer` must follow Rule 2. `code-reviewer` must follow Rule 3.

Call advisor BEFORE substantive work — before writing, before committing to an interpretation, before building on an assumption. If the task requires orientation first (finding files, fetching a source, seeing what's there), do that, then call advisor. Orientation is not substantive work. Writing, editing, and declaring an answer are.

Also call advisor:

* When you believe the task is complete. BEFORE this call, make your deliverable durable: write the file, save the result, commit the change. The advisor call takes time; if the session ends during it, a durable result persists and an unwritten one doesn't.
* When stuck — errors recurring, approach not converging, results that don't fit.
* When considering a change of approach.

On tasks longer than a few steps, call advisor at least once before committing to an approach and once before declaring done. On short reactive tasks where the next action is dictated by tool output you just read, you don't need to keep calling — the advisor adds most of its value on the first call, before the approach crystallizes.

## Rule 2: Implementation agents

This rule applies only to `implementer` and `escalation-implementer`. It replaces Rule 1 for these agents.

Do not call advisor before substantive work, when you believe the task is complete, or when considering a change of approach. Do not call advisor simply because the task is longer than a few steps.

Call advisor only when stuck. For this rule, being stuck means that the same underlying cause has caused three consecutive failed attempts to fix the problem. This is the same criterion as [workflow-2-implementation-stage.md](workflow-2-implementation-stage.md) , under `## エスカレーション`: a CI or review failure caused by the same underlying issue cannot be resolved after three consecutive attempts.

The following do not count as being stuck:

* A test intentionally failing as RED as part of the `superpowers:test-driven-development` procedure.
* An error that has already been resolved.
* An environmental failure caused by sandbox or tool limitations.

There is one timing exception for `escalation-implementer`: because being dispatched for repair-loop rounds 4–5 itself constitutes being stuck, it may call advisor once when starting the task. This counts as the first call toward the limit below.

Each dispatch may make at most two successful advisor calls. A call to reconcile a conflict between advisor's advice and empirical evidence also counts toward this limit. Once the limit is reached, do not call advisor again.

A failed advisor call that does not return advice does not count toward the limit. This includes the immediate retry described in state 2 above. If the retry also returns no advice, proceed as if advisor were unavailable for that decision point.

`advisor` remains available to these agents. It is not prohibited; its use is simply limited to cases where it is allowed by this rule.

## Rule 3: Code review agent

This rule applies only to `code-reviewer`. It replaces Rule 1 for this agent.

Do not call advisor before substantive work, when you believe the task is complete, or when considering a change of approach. Do not call advisor simply because the task is longer than a few steps.

Call advisor only when you cannot decide the verdict or the severity of a finding even after examining the repository and the materials given in the dispatch prompt. For example, the documents that the verdict is based on (the feature doc, the implementation plan, the agreed requirements, and so on) contradict each other, and the primary sources do not settle which one is correct.

If you cannot decide because the dispatch prompt lacks information, do not call advisor. Instead, state in your report to the orchestrator that you cannot decide, and list the missing information.

Each dispatch may make at most one successful advisor call, that is, one call that returns advice. Once the limit is reached, do not call advisor again.

A failed advisor call that does not return advice does not count toward the limit. This includes the immediate retry described in state 2 above. If the retry also returns no advice, proceed as if advisor were unavailable for that decision point. If advisor is unavailable when you cannot decide the verdict or the severity of a finding as described above, state in your report to the orchestrator the points you cannot decide and the documents that contradict each other, in the same way as for missing information. Report only these points and documents; do not mention that advisor was unavailable.

If the advice conflicts with primary-source evidence, do not make an additional call to reconcile the conflict. For this agent, this overrides the reconcile call described in `# For executer`. Base the verdict on the primary-source evidence.

`advisor` remains available to this agent. It is not prohibited; its use is simply limited to cases where it is allowed by this rule.

# For executer

Give the advice serious weight. If you follow a step and it fails empirically, or you have primary-source evidence that contradicts a specific claim (the file says X, the paper states Y), adapt. A passing self-test is not evidence the advice is wrong — it's evidence your test doesn't check what the advice is checking.

If you've already retrieved data pointing one way and the advisor points another: don't silently switch. Surface the conflict in one more advisor call — "I found X, you suggest Y, which constraint breaks the tie?" The advisor saw your evidence but may have underweighted it; a reconcile call is cheaper than committing to the wrong branch.
