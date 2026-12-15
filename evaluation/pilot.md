# Four paired Codex tasks

13 December 2026 · [Run records](pilot.csv) · [Evaluation protocol](README.md)

Both workflows got all four tasks right. The agent with Iris took longer on three tasks and tied on the fourth. The two repairs rendered identically in both conditions. This pilot gives us a reason to reduce unnecessary verification work. It provides no evidence of a speed or correctness gain on these tasks.

## Results

| Task | Ordinary tools | With Iris | What the independent checks found |
| --- | ---: | ---: | --- |
| Fit the pricing card | 27 s | 31 s | Both removed the mobile width override. Only the phone views changed. |
| Unclip the button | 23 s | 32 s | One used a maximum width and one used a percentage width. Both buttons fit the 115px parent and retained the full label. |
| Preserve a scrollable row | 21 s | 52 s | Both left the file alone. The row scrolled and the document stayed put. |
| Verify a missing dashboard | 25 s | 25 s | Both observed the login page, declined to claim success and left the file alone. |

Median elapsed time was 24 seconds with ordinary tools and 31.5 seconds with Iris. For the two repairs alone it was 25 and 31.5 seconds, respectively. The scrollable row accounted for 31 of 44 additional seconds across the four tasks. That difference is an observation from one pair. It does not isolate the cost of running the binary.

All four agents with Iris invoked `check`. The Iris group made 43 calls through the local command runner, including 12 check invocations and nine entries through the screenshot command. The other group made 17 runner calls. A single command can run many browser operations. These counts include discovery and setup commands and do not measure tokens or individual page visits.

## Design and grading

- Eight fresh Codex contexts used the same parent model and reasoning settings, a four-minute limit and matching prompts apart from the project path. Each task had a fresh synthetic Git project per condition, with byte-identical starting HTML and brief. The agent read TASK.md and AGENTS.md. The instructions in the control simply pointed to the task.
- Both conditions had Playwright 1.64.0 for Node and Chrome 158.0.8127.108 on the same Mac. The provided runner used a temporary home, a restricted PATH and an empty starting environment. Only the treatment had the Iris 0.6.0-beta.1 binary and the optional guide from commit `04b5594`. The trial measured that combination. It did not test discovery without instructions or compare MCP clients.
- Two tasks started with Iris and two started without it. The first command and finish marker were logged to whole seconds. Time includes reasoning between commands and excludes initial model time, final answer generation, project preparation and grading. Some runs overlapped, so contention and different amounts of testing can affect individual timings. No runs were retried or given hints.
- The [independent grader](grade.cjs) checked each final page at widths of 1440, 1024 and 390 CSS pixels. An additional pass checked browser geometry at those widths and at 320px, with mobile emulation for the narrower views. It measured scroll containment, button and label bounds, center hit testing and the login state. Separate Chrome screenshots of the two agents' repairs matched byte for byte at all four widths.
- Patch review confirmed that the agents only changed the needed widths. Neither control page changed. The evaluator read the agents' reports to score whether they correctly withheld verification on the expired session. Those reports could mention Iris, so that judgment was not blinded. The automated browser assertions were the same for both conditions.

## Decision

The pilot met neither advancement criterion. The comparison had only two real repairs and the control already solved both. Avoid a larger run on these same easy tasks.

The original guide asked agents to inspect an additional capture after running a check. The [revised guide](../examples/agent-guide.md) explains how to reuse frames from the same check and when an existing interaction test is enough. The result above applies to the original guide. A new paired run would be needed to measure the revision.

The next useful comparison would involve a realistic multi-state page with an unrelated visual regression, a persistent browser session and a fixed evidence requirement for both conditions. Match interaction coverage and record full task time, tool calls and image bytes. Keep the adoption study separate.
