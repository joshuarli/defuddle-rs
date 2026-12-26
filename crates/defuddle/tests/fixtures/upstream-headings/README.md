# Upstream rich heading fixtures

Unmodified synthetic fixtures and expected Markdown (MIT, see LICENSE), donor
kepano/defuddle at `aabdc3156a69a45a14fce20b9e4d6c6f571dfb0d`.

| File | Upstream Git blob |
| --- | --- |
| tests/fixtures/headings--footnote-references.html | e97536f1a301d519b4c21f3867b2f474ef7877a5 |
| tests/expected/headings--footnote-references.md | d6927e80613d85971123d78410d1449afea09e37 |
| tests/fixtures/headings--inline-content.html | c4ec502be2e43f9e4a0046b48d4a66f44188d969 |
| tests/expected/headings--inline-content.md | d179c54f3eb7f5d6d5278641be655f523d3478c7 |

The references oracle compares the complete Markdown body, retaining the
functional link destination that the donor deliberately flattens and the
incumbent spaces before explicit reference markers. The inline-content
oracle compares its complete body, retaining emphasis and the actual
method link. The direct CTA predicate and public parser formerly dropped
the Limitations section, including its genuine prose. They now retain that
section and remove only its corroborated self-permalink Copy link widget.
The returned HTML preserves the actual MathML and
heading ID; safe TeX conversion occurs in the Markdown-only path.
