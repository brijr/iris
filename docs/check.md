# Check a web interface

Install the [beta binary](https://github.com/brijr/iris/releases/tag/v0.6.0-beta.1) for your platform or build from the GitHub tag with Cargo. Run `iris --version` to confirm your shell finds the beta.

```sh
cargo install --git https://github.com/brijr/iris --tag v0.6.0-beta.1 --locked iris-screenshot
```

## A bug you can reproduce

```sh
iris check --demo
```

The offline example exits 1. On the 390px phone preset the pricing card measures 414px across. Its extra 24px cause horizontal scrolling. At the two larger sizes the card fits.

To try a repair without editing the example, run this in the Iris repository.

```sh
root="$PWD"
demo="$(mktemp -d)"
cp examples/pricing.html "$demo/pricing.html"
cd "$demo"
url="file://$PWD/pricing.html"
iris check "$url" --responsive --inside '#subscribe' --save before
# Expected exit 1. Edit the mobile rule in pricing.html to use width:100%.
iris check "$url" --responsive --inside '#subscribe' --against before --out review
cd "$root"
```

Use an absolute path to the binary if it's outside PATH. The second run should pass the constraints, with a visual change on the phone. Open `review/check.md` and inspect the before and after crops. For an actual project, use a stable URL and rerun from the same working directory.

## Check your app

```sh
iris check localhost:3000/pricing --responsive --ready '#plans' --inside '#subscribe'
iris check localhost:3000/settings --size 390x844 --visible h1 --mask '.email' --json
```

A direct check defaults to one desktop viewport. `--responsive` selects desktop, iPad and iPhone in that order. The names refer to Chrome presets, not physical devices or Safari. Checks use 1× PNG and normal animation settling. Keep `IRIS_UNTHROTTLED` unset for final evidence.

| Rule or option | What it measures |
| --- | --- |
| Default | Compare root scroll width with document client width in CSS pixels. An extra pixel is allowed for rounding. Set `--tolerance N` to change it. |
| `--visible CSS` | The first match has a nonempty rendered box and passes browser visibility checks. It may be below the fold. |
| `--inside CSS` | Also require the box to fit the viewport and clipping ancestors. The center must hit the element or a descendant. This is a geometry and hit test, not a guarantee of keyboard or screen reader access. |
| `--ready CSS` | Wait for the selector after steps, then require it during measurement. Choose a marker unique to the expected state, such as a loaded result. |
| `--allow-overflow REASON` | Skip the root rule for an intentional horizontal canvas. Supply another rule. The report records the reason. |
| `--mask CSS` | Cover matches with opaque ink before returning or saving any pixels. An absent mask makes the view incomplete. |

Repeat target and mask flags for multiple elements. Measurements occur in the top-level document, before visual overlays. A likely contributor is a hint based on geometry. It can be absent or ambiguous. Check the CSS before editing. A hidden root, broken font, unexpected path, unloaded image or scaled viewport deserves attention. Some conditions produce warnings, others make a view incomplete. Use a ready selector for authenticated or dynamic states. A 200 response alone cannot distinguish your app from a login form on the same URL.

## Repeat a project check

Copy [the example project](../examples/iris.yaml) to `iris.yaml` and change the base URL and selectors. With the example files served at the indicated address, the pricing page fails on purpose and the menu case passes.

```yaml
version: 1
base_url: http://127.0.0.1:3000
pages:
  - name: Pricing
    url: /pricing
    responsive: true
    ready: '#plans'
    checks:
      - no-horizontal-overflow
      - inside: '#subscribe'
  - name: Open help
    url: /settings
    size: iphone
    steps:
      - open: '#help'
    ready: '[role=dialog]'
    checks:
      - visible: '#answer'
```

```sh
iris check
iris check --config iris.yaml --out review-01 --json
```

Each page has a unique name. Relative routes start with a slash. Per-page options live in YAML when using a project. A page also accepts `size`, `color_scheme` (light, dark, system), `timeout_seconds`, `tolerance`, `allow_overflow`, `visible`, `inside` and `mask`. The last three are arrays of selectors. The existing `iris --workflow` recipes still capture images in their original format.

Run trusted local cases with seeded data. Each view gets a fresh browser context and can repeat the steps. Checks accept ordered `hover`, `wait_for` and `open` steps. Open targets a summary or a control with aria-expanded, aria-haspopup or popovertarget. Links and form submission controls are excluded. A page can still attach side effects to any interaction. Review a project's cases first. Use the MCP `capture` tool or ordinary screenshot flags for separate signed-in workflows.

The default deadline is 30 seconds per view, measured from the start of the batch through capture, including queue time. The limit is 120 seconds. Four captures can run at once. Each run allows up to 24 cases, 12 megapixels per view and 64 megapixels total. Export and offline comparison time are additional.

## Interpret the evidence

| Exit | Meaning |
| --- | --- |
| 0 | Required checks passed. Review intentional visual differences separately. |
| 1 | At least one constraint failed or a configured change budget was exceeded. |
| 2 | Invalid input, missing evidence, incompatible reference or incomplete execution. Successful views remain in the report when a sibling capture fails. |

`--json` emits a single versioned object. Examine `execution`, `constraints`, `exit` and each entry of `views`. A view has a separate `comparison` of `no_reference`, `unchanged`, `changed`, `incompatible` or `unavailable`. Geometry uses viewport-relative CSS pixels. Region coordinates use the saved image's pixel grid. The report includes scroll position and scale. A context crop can be downsampled. Use the original image for precise measurements.

For each comparison, Iris counts changed pixels and groups adjacent 24px tiles. It reports up to three regions with 16px of surrounding context and the total region count. A CSS change can cause horizontal scrolling with zero pixel differences. Pixel changes by themselves require review. To enforce a budget, add `--against before --max-percent 0.1 --threshold 4`. The threshold ignores per-channel differences up to 4, then the budget permits up to 0.1% changed pixels per view. `iris diff` retains its original standalone behavior.

## Where images go

- `--out NEW_DIRECTORY` exports all current frames with requested masks, failure context, paired region previews, JSON and Markdown. Use a new directory under an existing parent. The export stays until you delete it.
- Without an export, a CLI failure can write a context preview to a project-scoped local cache. It retains up to 16 generated previews, pruning old entries on subsequent writes. MCP sends one preview inline by default and writes no preview to disk.
- `--save NAME` creates an immutable local reference for complete captures, even if a rule fails. It never promotes a capture automatically. Names allow letters, digits, underscores and hyphens. Keep references only as long as needed. Use `iris check --cache-path` to locate them. `IRIS_CACHE_DIR` selects a separate cache root, useful in CI and tests.
- `--against NAME` requires the same project directory, ordered cases, route and state, viewport, mask policy and compatible environment. Iris checks a fingerprint and the saved image digests. Browser builds, fonts, locale and platform can affect rendering. A mismatch requires a new reference, never a silent overwrite.
- References and exports may contain sensitive pixels. Use synthetic content. The URL query is omitted from the report, but route paths, selectors, case names and opt-out reasons are visible. Avoid including secrets in any of them. A CSS mask covers only its matches. Iris does not upload reports or install telemetry. The page itself can use the network.

## Give an agent the same check

```sh
iris init codex --instructions --dry-run
iris init codex --instructions
iris doctor --agent codex
```

Choose `claude` or `cursor` instead when appropriate. The optional guide is appended once to AGENTS.md or CLAUDE.md, or written as a separate Cursor rule. Review any project changes. Complete the client's usual approval flow. Doctor exercises both tools over stdio and verifies project setup. It cannot approve the server for your client.

The MCP tool name is `check`. A request accepts one page using the same fields as YAML, plus an optional comparison object.

```json
{
  "url": "http://localhost:3000/pricing",
  "responsive": true,
  "ready": "#plans",
  "inside": ["#subscribe"],
  "comparison": { "save": "pricing" }
}
```

On the next call replace `save` with `against`. Set `comparison.full_images` to true to receive all current frames inline. A failed constraint is a completed tool call with exit 1 in structured content. Execution failures use the MCP error flag. Use the existing `capture` tool for unrestricted visual inspection.

## CI

Start in advisory mode with [these workflow steps](../examples/check-ci.yml). Pin the browser and font environment. Keep references and the candidate in the same workspace. Use a clean runner with no saved sessions, no secrets and a reviewed case file. Exporting artifacts and blocking a merge are separate decisions. Read [the evaluation protocol](../evaluation/README.md) before making a rule mandatory.
