# hash-tree

Walks a directory, hashes every regular file with sha256 and prints `<hex>  <path>` sorted
by path; the file count, bytes and milliseconds go to stderr. The logic is in `common.ts`
and the two entry files only wire it to a runtime. Symlinks are skipped, 8 files are
hashed at a time.

```
target/release/nerv run examples/hash-tree/nerv.ts <directory>
bun examples/hash-tree/bun.ts <directory>
```

## Measured

Real data, read only: 1665 files, 1.72 GB of screenshots (`journal/files/photo/2026`, a
spinning disk, read from the page cache after a warm-up run). One warm-up, then 3 runs of
each, alternating; the median wall time and the largest RSS of the three.

| | wall time (median) | max RSS | output |
| --- | --- | --- | --- |
| nerv | 2.06 s | 31 MiB | identical (`cmp`) |
| bun 1.3.11 | 4.58 s | 101 MiB | identical (`cmp`) |

nerv is about 2.2 times faster and uses a third of the memory. Its hashing never leaves
Rust (no bytes into JS), while the Bun version passes every chunk of every file through JS
to the hasher; where Bun's time actually goes was not profiled. The same walk over the whole `photo` folder (3.8 GB, 11488 files) did not fit the
page cache here, so it read from the disk: one run each took 57 s on nerv and 169 s on Bun,
which says more about the disk than about either runtime, so it is not in the table.

## What was missing or awkward

- `performance.now()` does not exist; the timing uses `Date.now()` (millisecond steps).
- There are no streams, so a file can only be hashed by `sha256File`; hashing a part of a
  file or a pipe needs another op.
- `readDir` returns every entry's type in one call, but the size takes one `stat` op per
  file. It did not show up in the time (11k extra round trips cost less than the hashing),
  but a `readDir` that also returns sizes would remove them.
- The directory walk is sequential, one `readDir` at a time. It is fast on this folder
  (few directories, many files); a tree of many small directories would want the same pool.
- Nothing was slower than Bun, so no runtime change came out of this.
