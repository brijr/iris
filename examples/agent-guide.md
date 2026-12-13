<!-- iris:check v1 -->
## Verifying web UI edits with Iris

- Identify the expected state and the smallest check that can confirm it. Use trusted local test data. Avoid private sessions and repeated actions that submit data.
- For layout changes, run `iris check URL --responsive --ready SELECTOR --json` or use the MCP `check` tool. Add `--inside SELECTOR` for controls that must fit on screen. For behavior like scrolling, test the interaction directly. If the existing browser test already covers the task, skip duplicate checks.
- When you need screenshots, include `--out NEW_DIRECTORY` in that same check or set `comparison.full_images` to true over MCP. Inspect the returned frames. Use a separate capture only if you need a different view.
- For a visual comparison, use `--save NAME` before editing and `--against NAME` afterward with the same settings and working directory. After a fix, rerun the affected views and review unexpected changes. Never hide content, weaken a rule or replace a baseline to pass.
- If the expected state is unavailable, report what you saw and leave it unverified. Stop after a repeated failure or two unsuccessful repairs. State which views you checked and what remains uncertain.
<!-- /iris:check -->
