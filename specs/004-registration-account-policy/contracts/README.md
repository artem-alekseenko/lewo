# Account policy contracts

This TypeSpec project is the canonical external wire-contract source for the
additive `/api/v1/account-policy` surface (FR-010, Constitution II). TypeSpec
source under this directory is authoritative. OpenAPI and JSON Schema under
`generated/` are derived: do not edit them manually.

Pinned toolchain: TypeSpec 1.14.0 and Node 24.18.0 (`package.json` / lockfile).
Reuse those pins; do not bump them from this project.

```bash
npm ci --prefix specs/004-registration-account-policy/contracts
npm run check --prefix specs/004-registration-account-policy/contracts
npm run generate --prefix specs/004-registration-account-policy/contracts
```

`npm run check` compiles with warnings as errors and does not emit. `npm run
generate` writes OpenAPI 3.1 to `generated/openapi/` and JSON Schema to
`generated/json-schema/`. Commit the complete generated trees.

Compatibility fixtures live under `fixtures/v1/` and are classified by
`fixtures/v1/manifest.json` as schema-valid, schema-invalid, or
schema-valid/application-invalid. Unknown body fields, including identity
material, are schema-invalid and cannot supply identity authority. Fixtures are
non-production only and do not contain legal document text.

The authoritative regeneration gate is `bash scripts/contracts/verify-generated.sh`
from the repository root. It verifies this project after the language-profile
TypeSpec project and fails on drift, unexpected generated files, or a second
clean generation that is not byte-identical. Account-policy verification
requires Node.js v24.18.0 (`engines` in `package.json`). The gate uses that pin
when it is already on `PATH`, and otherwise selects an installed Node.js
v24.18.0, failing closed if the pin is absent. CI invokes that script;
do not reimplement generation in workflow YAML.
