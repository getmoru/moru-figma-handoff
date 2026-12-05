---
keyflow_id: sys_figma_handoff_verification
status: review
type: ai-generated
---

# Verification Harness

Figma handoff verification has three layers: offline regression, generated
bundle validation, and optional live smoke testing. It does not require a
specific team's token or Figma file as a default fixture.

## 1. Offline Regression

Rust tests inject synthetic Figma responses and run the packaged commands with
an empty executable search path. Run them from the repository root with
`cargo test --locked`.

The JSON fixtures in `tests/fixtures/` capture output from the previous
reference implementation using synthetic inputs. The Rust test compares every
summary field for visual fidelity, the component catalog, asset deduplication
and component blueprints. The visual fixture covers visibility, transforms,
effects, gradients, variables and text runs.

## 2. Bundle Validator

The Rust `validate` command reads `design-summary.json` and checks schema
invariants and fidelity coverage. The offline tests cover ordering, visibility
exclusions, coverage deduplication and exit status, including JSON and UTF-8
errors. The test suite also checks malformed JSON diagnostics and frame-scale mismatches.

```text
./moru-figma-handoff validate "<bundle>/summary/design-summary.json"
```

- Exit `0`: no schema violations
- Exit `1`: schema invariant violation
- Exit `2`: argument or file-read failure

The CLI runs the same validator during bundle creation and reports problems in
`warnings` and stderr. When adding or changing summary fields, update the
validator, schema document, and synthetic fidelity fixture together.

For schema v4, include a negative control that injects an excluded node into a
rendered implementation list. The validator must reject the overlap or leak;
a passing happy-path fixture alone does not prove the guard.

## 3. Live Smoke

The Rust `smoke` command calls the real Figma API to check frame downloads, requested
render scale, non-empty layout coverage, asset format selection, and image-fill
recovery. It has no embedded default URL; provide a small frame URL that the
caller is authorized to use. Dev Mode is not required, and denied variable
metadata is reported as a non-fatal warning.

```bash
./moru-figma-handoff smoke \
  --url "$FIGMA_SMOKE_URL" --scale 3
```

Use `--quick` to skip asset export and check only the schema, frame PNG, and
layout coverage. Use `--token-env` to select a different environment variable.

- If the token environment variable is missing, the harness prints `SKIP` and exits `0`.
- If a token is present but the URL is missing, it reports a usage error.
- It writes real artifacts to a temporary directory and removes them on exit.
- It does not print tokens or signed render URLs.

Offline tests do not prove behavior that requires the real API. Conversely, a
token-less CI environment should not treat the intentional live-smoke skip as a
failure. A configured token without access to a suitable test file is also not
evidence of a broken CLI; it means the live permission boundary remains
unverified until an authorized URL is supplied.

## 4. Documentation And Independence Checks

Before release, also verify that:

- Markdown links in the skill and tool point to files that exist in this checkout
- shared execution docs contain no external CLI checkout, personal absolute
  path, company identifier, or AI-runtime-specific fallback
- `.figma-handoff-work/`, legacy output directories, tokens, signed URLs, and
  Python caches are not tracked
- the token setup instructions use an environment variable or secret manager,
  never a command-line argument or checked-in file
