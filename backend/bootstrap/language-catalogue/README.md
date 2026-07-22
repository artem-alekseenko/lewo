# Language catalogue bootstrap

This directory contains the reviewed, versioned language catalogue bootstrap. The
production importer embeds both `schema.json` and `v1.json` at compile time; it does not
need this directory at runtime. `v1.json` is product input, not generated test data.

## Embedded publication source

The reviewed `schema.json` and `v1.json` are embedded at compile time. Production
`import_catalogue` performs no runtime filesystem lookup. Catalogue publication source
cannot be overridden through environment variables or runtime settings.

Updating the approved catalogue requires a reviewed source change, digest update,
recompilation, tests, and deployment of a new artifact.

Runtime readiness validates the active database snapshot, not a source-file path. The
rollout gate (T326) later validates the approved active version, digest, and product
language matrix before guided onboarding is enabled.

`schema.json` uses JSON Schema Draft 2020-12 and the repository-relative `$id`
`language-catalogue.schema.json`. It closes the top-level and option objects with
`additionalProperties: false`, permits 1 through 512 options, and applies the Phase 7
database string bounds. A source adapter must additionally reject input larger than
256 KiB before parsing.

The schema validates document structure only. Cross-option uniqueness, canonical BCP 47
component composition, Unicode NFC, digest agreement, script-selection relationships,
and stable identity evolution are domain/application rules. They are deliberately not
encoded as a general JSON-canonicalization scheme.

## Digest `lewo-language-catalogue-digest-v1`

The declared `contentDigest` is lowercase hexadecimal SHA-256 without a `sha256:` prefix.
It hashes the following binary projection, in order:

1. The ASCII bytes of `lewo-language-catalogue-digest-v1`, followed by one zero byte.
2. `schemaVersion` as an unsigned 32-bit big-endian integer.
3. `catalogueVersion` as an unsigned 64-bit big-endian integer.
4. The option count as an unsigned 32-bit big-endian integer.
5. Every option, sorted lexicographically by the raw 16 UUID bytes of
   `languageOptionId`, using this exact field order:
   1. `languageOptionId` as its raw 16 UUID bytes, with no length prefix;
   2. `languageSubtag`;
   3. `scriptSubtag`;
   4. `regionSubtag`;
   5. `bcp47Tag`;
   6. `direction`;
   7. `nativeSupported`;
   8. `learningSupported`;
   9. `targetSupported`;
   10. `requiresScriptSelection`;
   11. `localizedNameKey`;
   12. `autonymNfc`.

Every non-null string is encoded as an unsigned 32-bit big-endian UTF-8 byte length,
followed by exactly that many UTF-8 bytes. Each nullable string starts with one presence
byte: `0` means null and has no following length or data; `1` means present and is followed
by the ordinary length-prefixed string encoding. Each boolean is one byte, `0` for false
or `1` for true. No other presence markers, separators, terminators, or padding are used.

Only `contentDigest` itself is excluded. JSON whitespace, object-key order, source option
order, and the source-file path are not projected, so changing JSON formatting does not
change the digest. Every semantic option field is projected, so changing semantic content
must change the digest.

Strings are hashed as their supplied UTF-8 bytes. The digest implementation never
normalizes text: validation must first require the reviewed casing rules and NFC where the
domain requires it. Opaque UUID identifiers are likewise never normalized or rewritten;
their already-canonical lowercase string form is validated and decoded directly to its 16
identity bytes.

## Small worked vector

This one-option semantic document is the published digest test vector. The shown
`contentDigest` is the digest result and is not part of its own projection.

```json
{
  "schemaVersion": 1,
  "catalogueVersion": 1,
  "contentDigest": "204587ff55592538e566f0862a6e631b6ff031465b0a942ddf07c4e66b68838b",
  "options": [
    {
      "languageOptionId": "00000000-0000-4000-8000-000000000001",
      "languageSubtag": "en",
      "scriptSubtag": null,
      "regionSubtag": null,
      "bcp47Tag": "en",
      "direction": "ltr",
      "nativeSupported": true,
      "learningSupported": true,
      "targetSupported": true,
      "requiresScriptSelection": false,
      "localizedNameKey": "language.en",
      "autonymNfc": "English"
    }
  ]
}
```

The projection is 117 bytes and its SHA-256 digest is
`204587ff55592538e566f0862a6e631b6ff031465b0a942ddf07c4e66b68838b`.

The reviewed `v1.json` projection is 1,020 bytes and its declared digest is
`9c9c099f49e94966cc00d7cd4f5b597df9022768db78d6ac6ac4eeb9fe45c383`.
