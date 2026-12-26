# Upstream explicit footnote fixtures

Unmodified synthetic fixtures and expected Markdown (MIT, see LICENSE), donor
kepano/defuddle at `aabdc3156a69a45a14fce20b9e4d6c6f571dfb0d`.

| File | Upstream Git blob |
| --- | --- |
| tests/fixtures/footnotes--latexml-body.html | 50a872845e63d5ba298323bfe803b1e8665c6c6e |
| tests/expected/footnotes--latexml-body.md | da7876102a3352cf2c2e608b65de0250fe3bac5d |
| tests/footnote-numbering.test.ts | eea0c741da82e44c739c6a233eface9eb919c81b |

The Rust integration oracle compares the complete LaTeXML Markdown body after
removing the donor metadata envelope and applying only existing Rust spacing
before the three references. It separately checks unique repeated reference
IDs. The mixed-style cases from the donated test file are adapted as offline
Rust integration cases; the donor's separate fence guards remain open.
