# Upstream nested list fixtures

Unmodified synthetic fixtures and expected Markdown (MIT, see LICENSE), donor
kepano/defuddle at `aabdc3156a69a45a14fce20b9e4d6c6f571dfb0d`.

| File | Upstream Git blob |
| --- | --- |
| tests/fixtures/elements--list-item-blocks.html | 2bcc5240d08b7aeab88f6f07b79ce565d7ae9caa |
| tests/expected/elements--list-item-blocks.md | 2f50bf678b02cae03c7b801156f4b4094c3e201f |
| tests/fixtures/content-patterns--nested-list-after-colon.html | 1ecb577b04275d6917565e6bf4192619b1636cf0 |
| tests/expected/content-patterns--nested-list-after-colon.md | e4703fe7f22495649395b45a7cd610c7d5cac06d |

The integration oracle compares the complete Markdown body after separating the
donor's metadata envelope. Nested list depth, block continuations, blank lines
and opening/closing fences are compared exactly, not normalized.
