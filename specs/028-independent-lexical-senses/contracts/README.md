# Contracts

| Contract | Change |
|---|---|
| `LookupResult.meanings`, `specs/018-vocabulary-core/contracts/v1/models.tsp` | `@maxItems(20)` becomes `@maxItems(60)`; the generated files and the README table of that project follow |
| `Meaning`, `SenseView`, errors, paths | none |
| Internal port `KnowledgeSource` | one method `form_links` replaces `base_forms` and `alternative_forms` |

**Compatibility.** The old limit is part of the generated schema that the page checks. A page loaded before the release rejects a result with more
than 20 meanings as an invalid answer until it is reloaded. In the prototype 17% of the 19,414 words of this feature get such a result. Server and
page are released in one image, and the only client is this page. A new page with the old server works.
