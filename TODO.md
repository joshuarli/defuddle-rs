Prefix: DEFR
Next: 17

### DEFR-13 · P2 · Finish the upstream 0.19.7–0.19.13 resync

- **Area:** extraction, markdown, site adapters
- **Where:** `.agents/skills/upstream-resync/references/resync-context.md` records source baseline `3e8bde9`. The tracked range ends at upstream `aabdc31`.
- **Problem:** The 69-commit source range is partially ported. Landed work covers standardization and metadata (`ded9694`), selectors and partial matching (`281afaf`), code-token cleanup (`d4245da`), site adapters (`5cb9900`), and loose task lists (`1cc4ac0`). Landed table-cell breaks, captions and currency handling cover upstream `7fab5a3`, `280f1c7` and `c3aa79d` with the pinned airports fixture. The [69-commit partial resync inventory](.agents/skills/upstream-resync/references/resync-0.19.7-0.19.13.md) groups remaining work and scope. Gallery image retention, conservative variant identity, linked images, and caption markup are now covered by the pinned gallery/caption fixtures. Pinned upstream list fixtures now cover nested indentation and block continuations. Pinned LaTeXML and mixed-style footnote fixtures cover explicit note bodies and reference identity. Remaining parity work covers exact gallery paragraph formatting, repeated-caption deduplication, the X redesign, and C2 Wiki. Static fenced-cleanup guards now preserve quoted/nested code and distinguish inline-leading backticks. The pinned Chroma line-number code-table fixture now matches its complete source body; other generic inline-cell code cases are not qualified by this port. Rich heading MathML, whitespace, linked references and inline content are now covered by pinned donor fixtures; functional links are retained rather than flattened. The previously missing short Limitations tail now matches the complete donor body: direct authored heading/prose is retained unless affirmative CTA/link evidence exists, and the exact decorative self-link Copy link widget is removed. The pinned one-source-cell highlighted code table now matches its complete donor body and exact decoded source rows, including a large-row test; unknown two-column gist and broader pre line-span cases remain unqualified. Fetch-only cleanup remains excluded.
- **Recommendation:** Keep the source baseline at `3e8bde9` until each change is covered by existing behavior, a landed port, or an explicit scope exclusion. Record browser-only, fetch-dependent, and async changes as unsupported per the resync context. Port one coherent cluster at a time with a focused test and classify fixture mismatches before vendoring updates.
- **Fix with:** upstream-resync
- **Effort:** L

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

