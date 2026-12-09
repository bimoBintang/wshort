## Checklist

- [ ] `cargo test --locked --workspace` passes locally.
- [ ] CI is green, including the Windows cross-check, `cargo audit`, and the
      scoped clippy gate.
- [ ] No new `#[ignore]` test without an explanation.

### Word / COM changes

Required for any PR that touches `WordComAdapter`, the Word contract suite, or
COM behaviour:

- [ ] Ran `cargo test -p wshort-word-com -- --ignored` on a Windows machine
      with Microsoft Word installed.
- [ ] Attached the full log to this PR.
- [ ] Noted the Word version and build target (x64 / ARM64) used.
- [ ] Re-ran the manual procedures in `docs/WORD_ADAPTER.md` §8 that changed.

### Dependencies

- [ ] Explained why the dependency is needed.
- [ ] Reviewed the `Cargo.lock` diff limited to `name`/`version`; no exact
      pin moved without a reason.
- [ ] Licenses and advisories checked (`cargo audit` job).
