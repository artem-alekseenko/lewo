# Contract regeneration: LookupResult.meanings limit (T004, D1, FR-006)

`LookupResult.meanings` in `specs/018-vocabulary-core/contracts/v1/models.tsp` changed
from `@maxItems(20)` to `@maxItems(60)`. `generated/` was regenerated with the pinned
toolchain (Node.js v26.15.1 from `.nvmrc`, TypeSpec 1.19.0 from the lockfile). The only
generated changes are `maxItems: 60` in `json-schema/LookupResult.json` and in
`openapi/vocabulary.v1.openapi.yaml`.

Command: `bash scripts/contracts/verify-generated.sh` (exit 0). Status lines:

```text
verify-generated: language-profile: baseline comparison: PASS
verify-generated: language-profile: path comparison: PASS
verify-generated: language-profile: byte-hash comparison: PASS
verify-generated: language-profile: PASS
verify-generated: account-policy: Node.js v26.15.1
verify-generated: account-policy: baseline comparison: PASS
verify-generated: account-policy: path comparison: PASS
verify-generated: account-policy: byte-hash comparison: PASS
verify-generated: account-policy: PASS
verify-generated: vocabulary: Node.js v26.15.1
verify-generated: vocabulary: baseline comparison: PASS
verify-generated: vocabulary: path comparison: PASS
verify-generated: vocabulary: byte-hash comparison: PASS
verify-generated: vocabulary: PASS
verify-generated: PASS
```

`cargo test -p lewo_tests --test vocabulary_contract_fixtures`: 6 passed, including
`contract_vocabulary_lookup_result_allows_sixty_meanings`.
