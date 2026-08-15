# TA023 live forensics — bounded metadata only (no raw payloads)

Preserved T097 execution (`executionScopeKey`
`IFNWG6YGDOHRYFGEBY7WUTOR5HGFF3XLFXA2JH4KALLMOVK6W42A`).

Raw `review-last-message.txt` bytes remain **only** in authorized local CAP
storage (not in Git):

```text
~/.local/share/lewo-agent-orchestration/cap/reviewer-views/runs/
  IFNWG6YGDOHRYFGEBY7WUTOR5HGFF3XLFXA2JH4KALLMOVK6W42A/
  reviewer-outputs/
    92432caaaadb725afea240b8dfb842a347c8586365232a47a5fe7050d3224f05/
    cd0eeae357f47327a512dfcd0227c73f154d61f15b8f0c85461031e3bb528949/
```

**Prohibition:** verbatim production reviewer JSON MUST NOT be committed as
repository fixtures. CI uses synthetic sanitized malformed payloads that
reproduce the same structural failure classes/categories.

Classification was produced by the production review-result validator
(`inspectReviewResultProtocol` / AJV `allErrors` + cross-field) — not by
hard-coding labels alone.

## Render 0

| Field | Value |
|-------|-------|
| Exact byte length | `1290` |
| SHA-256 | `c5fa20fd662a1abf88e76af3c281082c4ef936ca7e8534065ef65d3e34623bed` |
| JSON parse | ok |
| Production outcome | `review_result_invalid` |
| Closed categories | `commands_reviewed`, `residual_risks`, `verdict_invariant` |
| Structural mismatch (bounded) | `commands_reviewed` missing canonical `required`/`output_ref` and used forbidden extra key; `residual_risks` items were strings; accepted invariant (required:true passed entry) unprovable |

## Render 1

| Field | Value |
|-------|-------|
| Exact byte length | `2032` |
| SHA-256 | `e60794d7d38d7b05983257dba9753bd04c3b4b9d09252725ad46d9075c8227fe` |
| JSON parse | ok |
| Production outcome | `review_result_invalid` |
| Closed categories | `commands_reviewed`, `residual_risks`, `verdict_invariant` |
| Structural mismatch (bounded) | `commands_reviewed` used forbidden extra key + invented status outside `passed\|failed\|not_run`; missing canonical fields; `residual_risks` string shorthand; accepted invariant unprovable |

## Invariants

- Do **not** accept `reported_passed`, `source`, `basis`, or string residual risks
- Do **not** relax `additionalProperties: false`
- Do **not** synthesize missing fields in the validator
- Do **not** increase review render budget
- Fix the **producer**; attach **bounded** runtime diagnostics on invalid renders
