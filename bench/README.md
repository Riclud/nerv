# Startup benchmark

`bench/startup.sh` builds nerv in release mode once, then times "hello world" on every
runtime that is installed: 200 interleaved rounds (one run of each in turn), after one
warm-up, with the median and the 10th percentile in milliseconds. `RUNS=50 bench/startup.sh`
makes it shorter.

Noisy desktop, compare medians.

| command | median ms | p10 ms |
| --- | --- | --- |
| `nerv run hello.js` | 1.93 | 1.89 |
| `nerv run hello.ts` | 2.03 | 2.00 |
| `bun hello.ts` (1.3.11) | 8.71 | 8.58 |
| `node hello.js` (26.5.0) | 35.83 | 32.01 |
| `qjs hello.js` (QuickJS-ng 0.15.0) | 1.48 | 1.45 |

nerv starts about 0.5 ms behind plain `qjs`; for `.ts` oxc adds another 0.1 ms. Where the
0.5 ms goes (the prelude, `console`, `TextEncoder`, the process itself) was not profiled. hyperfine is not used: it times
one command at a time, so a slow moment of the machine would hit one runtime only.
