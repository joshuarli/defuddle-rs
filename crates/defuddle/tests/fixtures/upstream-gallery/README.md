# Upstream gallery fixtures

Unmodified synthetic fixtures and expected Markdown (MIT, see LICENSE), donor
kepano/defuddle at `aabdc3156a69a45a14fce20b9e4d6c6f571dfb0d`.

| File | Upstream Git blob |
| --- | --- |
| tests/fixtures/elements--image-gallery.html | b76437e3ae9b5f8c80754f0fe47ea54587321401 |
| tests/expected/elements--image-gallery.md | f99dd1568cc3d1971cf3a456f955b6d7acf27725 |
| tests/fixtures/elements--figcaption-markup.html | b73ee7ec42ade74fc1eb3191ccfad9586499aae1 |
| tests/expected/elements--figcaption-markup.md | b44ffe5a3e04de47d8ea2ba7744016345fca3f0d |

Rust intentionally omits Markdown image alt text. The gallery integration
oracle compares content and image/link order without requiring upstream
paragraph spacing; exact caption markup is checked separately.
