---
name: wavemap-golden
description: Regenerate and review golden regression values for WaveMap RF reference floor plans (apartment_2br, townhouse_2floor). Shows dB differences before accepting. Used in it-06, it-08, it-12.
---

# wavemap-golden

Golden files live in `src/wavemap-sim/tests/fixtures/`. Tolerance: ±0.5 dB.

1. Run the regression tests and collect failures (do not regenerate blindly).
2. For each probe point print: old dBm, new dBm, delta dB.
3. Explain the physical cause of every delta > 0.5 dB (changed model, table, order of reflection/diffraction). Unexplained deltas are bugs, not new goldens.
4. Only after the user approves, rewrite the golden files and update `docs/architecture.md` if the physical model changed.
5. Commit goldens separately: `test(sim): update golden values for <reason>`.
