---
name: wavemap-quality-gate
description: Run the WaveMap RF quality gate (fmt, clippy -D warnings, tests) and update docs/test-matrix.md with the outcomes of the iteration's tests. Use before closing an iteration or merging.
---

# wavemap-quality-gate

Run from the repository root:

```bash
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Then:
1. Compare executed tests with the "Test eseguiti" list of `docs/iterations/it-XX.md`.
2. Update `docs/test-matrix.md` (⬜ → ✅/❌ plus note) only for tests actually run. Never mark a test passed without running it.
3. Report failures with the real output; do not hide or skip them.
4. Performance tests (`--release -- --ignored`) only when the iteration requires them.
