# engine-compare

Measures what batching is worth: the same workloads one call at a time and in one op,
under nerv, and one call at a time under Bun for a reference point. `common.ts` holds the
workloads with the system injected; the two entry files only wire it to a runtime.

1000 small files (64-byte writes, reads and removes) and 20000 sqlite inserts into an
in-memory table. Bun has no batched fs calls, so its column is the single-call form only.

```
target/release/nerv run examples/engine-compare/nerv.ts
bun examples/engine-compare/bun.ts
```

## Measured

Three runs of each, alternating; the median. Linux x86_64, temp directory on the same
disk, `target/release` nerv against bun 1.3.11.

| workload | nerv, one by one | nerv, batched | bun, one by one |
| --- | --- | --- | --- |
| write 1000 files | 43.6 ms | 10.3 ms (`writeMany`) | 34.3 ms |
| read 1000 files | 38.7 ms | 8.5 ms (`readMany`) | 23.0 ms |
| remove 1000 files | 42.7 ms | 6.1 ms (`removeMany`) | 21.1 ms |
| 20000 inserts | 93.6 ms | 21.4 ms (`runMany`) | 38.2 ms |

The batched form wins everywhere, by 4 to 7 times over nerv's own single calls and 1.8 to
3.5 times over Bun's. The single calls are 1.2 to 2.4 times behind Bun: each one is a trip
across the bridge, which is the interpreter cost the plan is about. The insert batch also
avoids a transaction per row; the fs batches save only the crossings.
