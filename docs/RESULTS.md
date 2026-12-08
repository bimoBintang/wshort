# Benchmark results

Thresholds: `docs/BENCHMARK_THRESHOLDS.toml`  
Machine: `windows-11-gate-vm` (see threshold file)

| Date | Phase | Threshold SHA | Result | Notes |
|---|---|---|---|---|
| pending | 1 | pending | pending | Calibration run not executed yet. |

Do not record numbers from macOS as Windows gate results. Run:

```bash
cargo run -p bench-check -- --phase 1
```
