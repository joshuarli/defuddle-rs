Prefix: DEFR
Next: 16

### DEFR-13 · P2 · Finish the upstream 0.19.7–0.19.13 resync

- **Area:** extraction, markdown, site adapters
- **Where:** `.agents/skills/upstream-resync/references/resync-context.md` source baseline `3e8bde9`; upstream HEAD `aabdc31`
- **Problem:** The current 69-commit source range is only partially ported. Already landed: standardization/metadata (`ded9694`), selectors/partial matching (`281afaf`), code-token cleanup (`d4245da`), site adapters (`5cb9900`), loose task lists (`1cc4ac0`). Still unported: table caption/cell breaks and prices-as-math, nested list indentation, blank lines between list-item blocks, code-fence-safe cleanup, figure galleries/multiple images/links and emphasis in captions, gallery/dedup image selection, LaTeXML and mixed-style footnote numbering, X redesign, C2 Wiki, browser/fetch/async parse changes (out of core scope).
- **Recommendation:** Keep the recorded source baseline at `3e8bde9` until the range is complete so the remaining behaviors are not silently considered resynced. Skip browser-only, fetch-dependent, and async behavior per the resync context. Port one coherent cluster at a time with a focused test; vendor fixtures only after classifying each mismatch.
- **Fix with:** upstream-resync
- **Effort:** L

### DEFR-14 · P2 · --images-out sidecar names collide across runs into one directory

- **Area:** CLI
- **Where:** crates/defuddle-cli/src/sidecar.rs (prepare_sidecars)
- **Problem:** Sidecars are named `image-<index>.<ext>` with the index restarting at 1 for every invocation. When a shared output directory already contains `image-1.png` from an earlier run and the new payload differs, the existing file is kept and the page references the wrong bytes without any error. Converting many saved pages into one corpus is a documented use of the flag, so the collision is reachable.
- **Recommendation:** Name sidecars from a content digest so identical bytes deduplicate and different bytes cannot collide, or verify existing contents and advance the index on mismatch.
- **Fix with:** none
- **Effort:** S

### DEFR-15 · P2 · --images-out sidecar paths become absolute URLs when --url is set

- **Area:** CLI
- **Where:** crates/defuddle-cli/src/main.rs (prepare_sidecars call); crates/defuddle/src/standardize/urls.rs
- **Problem:** `prepare_sidecars` rewrites inline images to output-relative paths, then extraction resolves every relative `src` against the page URL, so `--markdown --output out.md --images-out img --url https://example.com/post` writes `![](https://example.com/img/image-1.png)`. The archive references remote URLs that were never uploaded, and the local sidecar is unusable. Using a URL is required for adapter selection, so callers cannot avoid the combination.
- **Recommendation:** Keep sidecar references relative: mark inserted references so URL resolution skips them, or have the CLI map the resolved form back to the relative path before writing.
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
- **Where:** crates/defuddle/benches/fixture_bench.rs; docs/performance.md
- **Problem:** The corpus consumes output lengths but does not assert expected outputs; comparisons and readiness are manual, with no automated regression verdict. Allocator counters omit RSS and process-tree memory, and phase timings do not attribute allocation, CPU samples or I/O. No regression is demonstrated.
- **Recommendation:** Tie correctness to the fixture oracle, capture reproducible interleaved comparisons and host validity, and document low-overhead CPU and allocation attribution separately from timing.
- **Fix with:** bench-pyramid
- **Effort:** M
