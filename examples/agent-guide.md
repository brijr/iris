<!-- iris:check v1 -->
## Verifying web UI edits with Iris

- For a UI task, identify the local route, expected state and element that matters. Use a trusted, read-only page with test data. Avoid private sessions and repeating actions that submit data.
- Before editing, use Iris to capture a reference if the previous appearance matters. For example, run `iris check URL --responsive --ready SELECTOR --save NAME --json` with a fresh name. Keep the same project directory and settings for the rerun.
- After editing, call the Iris MCP `check` tool or run `iris check URL --responsive --ready SELECTOR --json`. Add `--against NAME` only for a real pre-edit reference. Use `--inside SELECTOR` for controls that must fit on screen. Inspect the relevant screenshots with `capture` as well.
- Treat missing views, incompatible references and timeouts as unverified. Inspect intended changes and unexpected changes separately. Fix the cause, preserve content, and rerun every requested size. Never hide overflow, weaken a check or replace a reference just to pass.
- Stop after two unsuccessful repairs or a repeated failure. Report the route, states and sizes checked, any unresolved issues and the most useful evidence. A passing rule alone cannot establish visual quality.
<!-- /iris:check -->
