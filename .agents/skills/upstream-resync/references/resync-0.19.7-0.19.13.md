# Partial 0.19.7–0.19.13 resync (DEFR-13)

Source range: `3e8bde9f5f855bc968e95837a750c5968a9fe639..aabdc3156a69a45a14fce20b9e4d6c6f571dfb0d` (69 commits). This inventory groups the exact range by port ownership and scope. Open groups are **triage, not qualification**. Neither the source baseline nor the independent full fixture snapshot advances until the entire range is dispositioned.

| Classification / status | Upstream commits (unique abbreviated IDs within this range) |
| --- | --- |
| Prior port (`ded9694`): standardization/metadata | `9321840`, `661ee15`, `25b6b5d`, `0ea39bb`, `d53fe54` |
| Prior port (`281afaf`): selector fixes | `5616c0d`, `2546223`, `494a9ba`, `b1566b2`, `e6412cd`, `c4dd919`, `a5fca90`, `daf6383` |
| Prior port (`d4245da`): code cleanup | `143643a` |
| Prior port (`5cb9900`): site adapters | `559a36f`, `7cfa7c9`, `182e018` |
| Prior port (`1cc4ac0`): task lists | `798ab04` |
| Table Markdown adaptation (landed `c1a7354`) | `7fab5a3`, `280f1c7`, `c3aa79d` |
| Excluded: JS tooling, website, release versions/browser bundle naming | `5aefd87`, `0ccf587`, `ffad298`, `e32c045`, `694f4b9`, `6888a26`, `319cc98`, `a06d2b3`, `23b99fd`, `bffa914`, `aabdc31` |
| Excluded from core: fetch/transcripts/live shadow DOM; transcript changes belong to separate extension owner | `057f934`, `97aa78b`, `d43f74c`, `37da908`, `9ccf69e` |
| Open: extraction, selector, heading, picture source selection and code-scan parity | `54e23bb`, `06520f5`, `30886aa`, `f0007f9`, `b4241e9`, `13937e0`, `ba4b31b` |
| Nested list and block-continuation adaptation | `32e7862`, `b9e7617`, `d5910a6` |
| Explicit LaTeXML and mixed footnote identity adaptation | `f1353bb`, `023b44b` |
| Footnote ID and fence guard tests adapted | `5777f59` |
| Open: narrower Rust whitespace pass vs upstream full pass | `6774741`, `89e4c14`, `c861a6e` |
| Fenced-body cleanup and pinned Chroma code-table fixture adapted; fetch excluded | `b56ed24` |
| Not applicable: JS placeholder regex optimization and unused TS default; Rust uses direct state | `d627939` |
| Open: static API/retry/image-option behavior; live DOM mutations excluded | `6ca661f`, `f2957bb`, `d40f4bc`, `71feda6`, `0daeb53`, `fbddfe4` |
| Open: X redesign and static C2 Wiki adaptation; no fetch | `e9829b8`, `74c3ed7` |
| Gallery content/identity adaptation (paragraph spacing still open) | `3c7dcbe`, `f39c7c0`, `479a382`, `4fa4608` |
| Caption markup adaptation (repeated-caption text behavior still open) | `a912a94` |
| Open: repeated-caption deduplication/complexity, if needed by Rust implementation | `82e593f` |

The table cluster is a DOM/API adaptation of 7fab5a3, 280f1c7 and c3aa79d in `markdown.rs`, `pipeline.rs` and vendored htmd's table handler. The pinned synthetic upstream fixture and its original Markdown expected output live under `crates/defuddle/tests/fixtures/upstream-table/`. Existing HTML extraction and safe URL handling are unchanged; runtime fetch/browser/async remain excluded. Preserve Rust's existing pipe escaping and faithful-mode behavior rather than importing Turndown or changing public options. Verify the new fixture and the existing full corpus before changing expected outputs.

The gallery cluster adapts `3c7dcbe`, `f39c7c0`, `479a382`, `4fa4608` and the caption-markup portion of `a912a94` in `standardize/images.rs`, `standardize/mod.rs` and canonical footnote handling. The targeted donor fixtures under `crates/defuddle/tests/fixtures/upstream-gallery/` preserve reachable assets, captions, links, and their order. Rust's conservative variant identity preserves origin/directory/non-size query and distinct links; archived resources are not inferred to be duplicates prior to localization. The donor gallery body comparison omits alt labels (existing Rust policy) and paragraph whitespace, but not content. Exact paragraph-level gallery normalization and repeated-caption text deduplication are not qualified by this port. Existing caption URLs/emphasis/citations now match the donor caption lines. No source baseline advance.


The list cluster adapts `32e7862`, `b9e7617`, and `d5910a6` in vendored htmd's list handling and `crates/defuddle/src/markdown.rs`. The targeted donor fixtures under `crates/defuddle/tests/fixtures/upstream-lists/` match the complete Markdown bodies (metadata envelope excluded) with nested depth, block blank lines and aligned fences intact. Defuddle opts into tab-stop list continuation formatting; default and faithful htmd behavior are unchanged. Mixed list kinds and ordered starts, malformed directly nested lists, wide ordered markers, nested tables, fenced literals and ordinary prose have focused controls. Neither the source baseline nor the full fixture snapshot advances.


The explicit footnote cluster adapts `f1353bb` and `023b44b` and the footnote-ID guard portion of `5777f59`. Pinned donor fixtures under `crates/defuddle/tests/fixtures/upstream-footnotes/` cover LaTeXML note bodies (whole Markdown body, existing spacing before references), repeated LaTeXML references, mixed inline sidenote and linked hidden aside/list forms, and one definition found by two selectors. Explicit source identities are resolved before pruning; a deleted duplicate cannot authorize another ID. Preserve only the recognized note sources through pruning, remove unconsumed hidden wrappers, keep unrelated legacy numeric/citation behavior unchanged, and avoid namespace collisions. Reuse only the actual legacy-generated list node. Explicit Markdown body/section markers are admitted only for newly generated node identities; authored classes do not switch the renderer. Explicit MathML note TeX uses normal math formatting for ordinary formulas and inert code for markup-like/delimiter-breaking text. The separate fence-guard portion of `5777f59` is tracked below. Neither upstream baseline nor broad fixture snapshot advances.


The fence cluster adapts the static Markdown-cleanup portion of `b56ed2459ef3a9c3781bf87fe81851b0b631abc8` and the fence guards of `5777f595123e07ecdec3c774ba51acd97bb4c39b` with direct matching state in `crates/defuddle/src/markdown.rs`. Tests adapt the exact upstream synthetic Markdown conversion cases from `tests/markdown.test.ts` at `aabdc3156a69a45a14fce20b9e4d6c6f571dfb0d` (MIT, Git blob `488bcdb0f8dfaa8dbd58a29487d1d8055a66a416`): quoted blank lines, inline-leading backticks, literal top-level code, shorter fences, nested code blank indentation and empty-link boundaries. The Rust nested list case retains its existing valid separator blank before the block; its fenced body matches the donor exactly. Matching delimiter type, length, quote depth and nested list indentation, implicit container exit, and richer quoted literal code have additional controls. `d627939`'s JS placeholder regex optimization and unused TS default are not applicable; Rust uses direct state. The fetch-only cleanup portion is out of scope. Neither the upstream baseline nor the full fixture snapshot advances.

The separate Chroma line-number-table fixture associated with `b56ed24` is now covered. The pinned donor `src/elements/code.ts` (Git blob `95b459f5aea02c7b940467a20763915c0ad3bf5e`) recognizes line-number gutters and language-bearing code; the Rust extraction recognizes only the corroborated Chroma two-column generator structure, validates consecutive ASCII-decimal gutter lines against corroborated source line spans and exact line count; preserves non-generator metadata rather than discarding authored values, and moves the intact source pre/code node before table normalization. The original synthetic HTML and expected Markdown bodies under `crates/defuddle/tests/fixtures/upstream-chroma/` match exactly, including the previously lost literal lambda marker. Ordinary numeric data tables and malformed lookalikes remain tables; existing faithful-mode extraction is unchanged. This is pinned Chroma fixture parity, not a qualification of all generic inline-cell code cases. The source baseline and full fixture snapshot remain unchanged.
