# Vendored Defuddle Test Snapshot

Source path: `../defuddle/tests`

Source commit:

```text
6c39f0959a2f566469a93a190b50e4b34bcf52c4
```

Vendored contents:

- `tests/upstream/defuddle/fixtures`
- `tests/upstream/defuddle/expected`

`fixture_harness_discovers_current_fixture_set` in [`crates/defuddle/tests/fixture_harness.rs`](../../crates/defuddle/tests/fixture_harness.rs) checks the current fixture and expected-file counts.

Targeted expected-output update: `extractor--chatgpt-citations.md` incorporates
only the table-row line-break change from upstream
`7fab5a3948da8d93bd401671ed45b19d1be80a38`. The remaining snapshot stays pinned
to the commit above; the new airports fixture is separately pinned.

The two caption-link lines in `issues--227-noscript-lazy-images.md` likewise
incorporate only the exact upstream `a912a94987cc62eaf65f3c51eee4ab781feede2b`
change, retaining the existing Rust alt-text policy.
