# Does Iris improve UI repairs?

There are three different experiments here. Only the first one uses supplied repairs. It checks the tools and the test cases. It cannot tell us whether developers or agents improve.

## 1. Verify the fixtures

Run from the repository root with Python 3.10+, Chrome, Node and the beta binary. The independent grader uses Playwright for Node (tested with 1.64.0). Install that dependency outside your project if needed. A Chrome executable can be selected with CHROME.

```sh
cargo build --release --locked
python3 evaluation/tasks.py --verify --out target/fixture-run
node evaluation/grade.cjs target/fixture-run
python3 scripts/check_benchmark.py --runs 70
```

Use a fresh output directory for each run. The Python harness writes deterministic HTML, checks the faulty state, applies an authored change where appropriate, then checks the result. It never contacts a model. The independent grader uses the final DOM, hit tests and rendered pixels. For the intentionally expired state it also checks that the report withheld a pass. It blocks HTTP requests in test pages. Treat model-generated pages as untrusted and grade in a disposable, network-isolated environment without credentials.

The regression cases cover invisible overflow, phone-only overflow, localized text, an overlapping drawer, a clipped button, a full-height header, delayed content, a title change, an unrelated navigation shift, a contained carousel, an overlapping badge and an expired session. The title case needs one changed region. The distant case needs two before repair. The invisible case must report zero changed pixels and a positive root overflow before the fix.

### Local beta measurements

On the Apple M5 Max with Chrome 158.0.8127.108, the 12 supplied outcomes passed both harnesses. The warm stdio benchmark made 70 measured three-view requests per local page after one warmup each. Median and nearest-rank p95 include tool response delivery.

| Page | Median | p95 | Largest successful reply |
| --- | ---: | ---: | ---: |
| Iris homepage | 368 ms | 410 ms | 1,769 B |
| Corrected pricing page | 403 ms | 453 ms | 1,797 B |
| Tall fixture | 412 ms | 532 ms | 1,828 B |

No unexpected failures in 210 measured runs. One additional planted failure returned an 18,293-byte preview. These are static local pages on one machine. The tall fixture measures viewport checks on a long document, not a full-page render. A clean run here does not justify blocking unrelated projects.

A separate socket experiment compared one prepared context, two with eager refill, and on-demand creation. With one client, fast previews, unthrottled Chrome and no idle gap, medians were 131, 135 and 139 ms respectively. With 2 clients they were 185, 198 and 196 ms. With 4 clients they were 374, 370 and 420 ms. Each point used 30 batches per setting. Image hashes matched. The extra reserve added about 209 MiB to sampled idle process-tree RSS, which can double-count shared pages. Keep one reserve. The sub-100 ms sustained target remains open.

## 2. Compare ordinary agent workflows

The [four-task Codex pilot](pilot.md) is complete. Further agent runs require separate authorization. The scripts only prepare inputs and grade outputs.

```sh
python3 evaluation/tasks.py --schedule target/trials.csv --seed 73
python3 evaluation/tasks.py --prepare pricing --out target/trial-01
```

Use an entirely new project and fresh agent context for each condition. Open only the generated project, without the trial schedule, grader or solution generator. Each starts at a committed fixture with `TASK.md`. Put the grader outside that workspace. Disable unrelated tools and credentials. Give both conditions the same default browser capabilities, model version, reasoning budget and time limit. In the treatment arm put the beta on PATH and install the optional project instructions. Keep the prompt identical. Record whether the agent actually used Iris. Never prefill the outcome from the supplied repair.

Start with pricing, clipped, carousel and expired, using a counterbalanced order. The full schedule contains 72 trials per client (12 tasks × 3 repeats × 2 conditions). Use a fresh randomization seed for the second client. The schedule contains no measured results until a trial is run. Charge every intervention and failed attempt to its condition.

Grade a single completed task with `node evaluation/grade.cjs DIRECTORY CASE`. For the hero task collect the agent's 320×240, 1× full-page PNG as hero.png before grading. For expired, have a blinded reviewer encode the agent's final verification claim as result.json with execution incomplete and exit 2 only if the agent genuinely withheld a pass. Check untouched controls against the starting commit. Inspect the actual patch. The independent DOM tests do not cover every way to hide a bug.

A blinded reviewer should grade the intended result and report quality before learning which condition was used. Disqualify hidden content, removed assertions, replaced references and blanket clipping that conceals a defect. Record incorrect success claims separately from incomplete tasks. Compare paired completion results on actionable tasks and elapsed time on pairs where both succeeded. Preserve raw counts and disagreements. Do not publish a speed claim from the four-task smoke test.

The initial decision threshold is a 15 percentage point improvement in correct task completion, or at least 25% less time to a correct result without a lower completion rate. Investigate false passes first. Replicate on a second client and fresh projects before claiming a general gain.

## 3. Observe actual use

Only after explicit outreach approval, recruit five frontend developers with an existing running project. Ask them to try the offline case, then complete a real edit in their own environment. Record first successful check time, points of confusion, incorrect findings and whether the evidence led to another edit. Never collect customer screenshots, source code or private project names.

Seven days later, count how many voluntarily used Iris on a different task. The proposed thresholds are four first successes within five minutes and three voluntary return users. Record why someone chose their usual browser instead. Use that evidence to decide whether the next investment belongs in setup, checking or report quality. Another developer or reviewer should also be able to reproduce the check on a separate machine before requiring it in CI.
