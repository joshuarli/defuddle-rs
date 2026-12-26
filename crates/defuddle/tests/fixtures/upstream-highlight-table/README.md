# Upstream highlighted row-code fixture

Unmodified synthetic HTML, expected Markdown and MIT license, donor
kepano/defuddle at `aabdc3156a69a45a14fce20b9e4d6c6f571dfb0d`.

| File | Upstream Git blob |
| --- | --- |
| tests/fixtures/codeblocks--highlight-table.html | 0b69550e8ca620cc8311392f94b3ed2ecedc1df5 |
| tests/expected/codeblocks--highlight-table.md | 25db4f5b7302e0a70098fbec9232d85e60685850 |

The complete Markdown body matches exactly after removing the donor metadata
envelope. The Rust port recognizes the explicit source-table marker and safe
single language token, a single attribute-free tbody, and one attribute-free text-only td per attribute-free row; accepts only the original table class and language attributes and rejects
ambiguous shapes/metadata. Decoded source text is not trimmed or reparsed as
HTML. One newline per row preserves even the first/last blank source row via
the existing fenced renderer. The 4096-row control tests all exact source
bytes in extracted HTML and Markdown, not benchmark timing. The broader
donor two-column gist and generic pre line-span cases are not qualified by
this adaptation.
