Prefix: DEFR
Next: 17

### DEFR-13 · P2 · Finish the upstream 0.19.7–0.19.13 resync

- **Area:** extraction, markdown, site adapters
- **Where:** `.agents/skills/upstream-resync/references/resync-context.md` records source baseline `3e8bde9`. The tracked range ends at upstream `aabdc31`.
- **Problem:** The 69-commit source range is partially ported. Landed work covers standardization and metadata (`ded9694`), selectors and partial matching (`281afaf`), code-token cleanup (`d4245da`), site adapters (`5cb9900`), and loose task lists (`1cc4ac0`). Remaining parity work covers table captions and cell breaks, prices treated as math, nested list indentation, blank lines between list-item blocks, figures with galleries or multiple images, links and emphasis in captions, gallery image selection and deduplication, LaTeXML and mixed-style footnote numbering, the X redesign, and C2 Wiki. Rust already guards fenced blocks during Markdown postprocessing. Parity with the specific upstream cleanup still needs review against `crates/defuddle/src/markdown.rs`.
- **Recommendation:** Keep the source baseline at `3e8bde9` until each change is covered by existing behavior, a landed port, or an explicit scope exclusion. Record browser-only, fetch-dependent, and async changes as unsupported per the resync context. Port one coherent cluster at a time with a focused test and classify fixture mismatches before vendoring updates.
- **Fix with:** upstream-resync
- **Effort:** L

### DEFR-14 · P2 · Inline image sidecars can silently reuse the wrong bytes

- **Area:** CLI
- **Where:** `crates/defuddle-cli/src/sidecar.rs` (`prepare_sidecars`, `SidecarFiles::save`)
- **Problem:** `--images-out` numbers inline sidecars from 1 on each run. The fallback used for plain HTML reuses an existing `image-1.png` without checking its bytes, so a second page written to the same directory can silently reference the first page's image. Onefile archive extraction checks existing bytes and returns an error on a mismatch.
- **Recommendation:** Use content-derived names and verify existing bytes before reuse, or keep numbered names and advance the index when the existing bytes differ.
- **Fix with:** none
- **Effort:** S

### DEFR-15 · P2 · Inline image sidecar paths become remote URLs when --url is set

- **Area:** CLI
- **Where:** `crates/defuddle-cli/src/main.rs` (`run`, `read_onefile_archive`) and `crates/defuddle/src/standardize/urls.rs` (`resolve_urls`)
- **Problem:** With plain HTML, `prepare_sidecars` substitutes output-relative paths and the CLI passes the rewritten input to `parse_html`. For a retained inline image, `--markdown --output out.md --images-out img --url https://example.com/post` can then emit `![](https://example.com/img/image-1.png)` even though the bytes were written locally. Onefile archives use `parse_html_with_local_images` with the localized path map and preserve local references.
- **Recommendation:** Preserve the CLI-created inline sidecar paths through extraction while keeping normal URL resolution for other references. Check the existing Onefile path handling before adding a separate mechanism.
- **Fix with:** none
- **Effort:** S

### DEFR-10 · P3 · Decide whether to retire profiling snapshot machinery

- **Area:** Needs owner · profiling
- **Where:** crates/defuddle/src/lib.rs (analysis snapshot and overlay phases); crates/defuddle/src/analysis.rs
- **Problem:** Profiling constructs a structural snapshot and empty mutation overlay solely to report their named timings; overlay mutation operations have only unit-test consumers. Maintaining this machinery costs code and profiling work, but removing it changes the phases exposed by parse_html_profiled when profile is enabled.
- **Recommendation:** Decide whether consumers may lose the analysis snapshot and analysis overlay timing phases; if so remove the machinery and its isolated tests together.
- **Fix with:** debloat
- **Effort:** M

### DEFR-11 · P3 · Cover CLI and WASM performance journeys

- **Area:** benchmarks
- **Where:** docs/performance.md; crates/defuddle/benches/fixture_bench.rs
- **Problem:** The corpus measures library extraction only; CLI startup, input and output I/O, archive handling and WASM execution have no representative resource or latency evidence. No regression is demonstrated.
- **Recommendation:** Define representative completed-work workloads and correctness oracles for the public CLI and WASM journeys before setting budgets.
- **Fix with:** bench-pyramid
- **Effort:** M

### DEFR-12 · P3 · Strengthen corpus comparison and attribution evidence

- **Area:** benchmarks
- **Where:** `scripts/bench.py` (`corpus_measurements_complete`), `crates/defuddle/benches/fixture_bench.rs`, `docs/performance.md`
- **Problem:** The Change driver requires five completed samples in each output mode. The timed workload consumes output lengths, and fixture parity is a separate check. Readiness checks and interleaved comparisons are manual, with no automated regression verdict. The allocator reports allocation counts and bytes, while RSS and process-tree memory remain unmeasured. Phase timings provide elapsed time by phase. They provide no allocation, CPU sample, or I/O attribution. No regression is demonstrated.
- **Recommendation:** Run the existing fixture oracle outside timed samples as part of the comparison workflow. Record host readiness and interleaved results, and document separate measurements for process memory and CPU, allocation, and I/O attribution.
- **Fix with:** bench-pyramid
- **Effort:** M

### DEFR-16 · P3 · No version output to name the installed build

- **Area:** Owned-tool CLI
- **Where:** `crates/defuddle-cli/src/main.rs`; `crates/defuddle-cli/tests/cli_tests.rs`; https://github.com/joshuarli/usr/blob/728d4a2b/dotfiles/base/.agents/standards/design-cli.md#owned-tools
- **Problem:** `defuddle` has no `--version`, so nothing on the command line says which build is installed.
- **Recommendation:** Print the name, the version and the source revision embedded at build time for `--version`, and end it with the maintainer footer once when stdout is a terminal. Keep the redirected output one plain line. Test both on a PTY and redirected.
- **Acceptance:** A PTY test and a redirected test cover the version output, and the next release prints it.
- **Fix with:** none
- **Effort:** S

