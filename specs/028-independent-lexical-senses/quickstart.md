# Quickstart: Preservation of Independent Lexical Senses

Everything runs on a local copy of the dictionary. No step touches `test` or production.

1. Database A: the pinned file under the active rule, links and ranks as on `main`. Database B: a copy of A with the 027 links of the research.
2. Warm both with the word lists, so that old and new lookup read the same stored rows. Record row counts and digests of L1, L2 and provenance.
3. Run the comparison test for the old revision and the new one over
   - the 19,414 words with native language `ru`, all other languages requested;
   - the 2,025 of them in the first 10,000, for all 11 native languages;
   - `affected-words.txt` on B for all 11 native languages, once with only the native language and once with all.
4. Check SC-001 to SC-004 and SC-006. Look at `colours`, `coloured`, `neighbors`, `neighboring`, `organised`, `utilized` one by one.
5. SC-005: 400 words for each path, alternating old and new, nothing else running.
6. Write the results to `evidence/`.

The word lists, the prototype and its results are kept outside the repository in `~/.cache/lewo-knowledge/research-028/` until 027 is finished.
