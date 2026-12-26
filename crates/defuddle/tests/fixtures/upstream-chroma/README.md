# Upstream Chroma line-number table fixture

Unmodified synthetic fixture and expected Markdown (MIT, see LICENSE), donor
kepano/defuddle at `aabdc3156a69a45a14fce20b9e4d6c6f571dfb0d`.

| File | Upstream Git blob |
| --- | --- |
| tests/fixtures/code-blocks--chroma-linenums.html | b6b09d2a9fff65e1af60c52c1873cbb13ca5da2e |
| tests/expected/code-blocks--chroma-linenums.md | bd0a184cba4224a784bc0809ef4e71d21fe1291e |

The integration oracle compares the entire Markdown body (excluding donor
metadata), including source indentation, blank lines, lambda syntax, languages,
and surrounding prose. The Rust extractor moves the original code container
rather than reconstructing highlighted source or importing the TS converter.
