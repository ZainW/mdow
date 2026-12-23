# Build results

Using Rustup's `ld.lld` saved 830,504 bytes on the release and 1,311,176 bytes on the dev build.
An unchanged build used 8.7% fewer instructions in dev and 5.9% fewer in release.
After one edit the savings were 5.7% and 2.7%. The linker barely changed clean build work.
Clang still compiles 278 objects on a clean release.

## Builds and method

The before and after columns use the same Blood sources through `7dcb9b0`.
Before uses GNU ld. After uses `269bf82`, which lets Blood find Rustup's `ld.lld` when
the system has none. The installer, `tools/keep.sh` and both benchmarks call `tools/build.sh`.
Without either copy of lld, Blood chooses the linker as before.

The [goal](../PERF.md) is 20% below Rust, or 20% below `base` where `base` was already
at least 20% below Rust. `base` is `659bb6c`. Its check and test commands reject the bare
`.Error` pattern at `app/companion_view_tests.blood:149`. The check and test rows use
`9f83d24`, whose only Blood change is the one-line fix to that test.

The size column uses the saved `base` executable. A clean release from its recorded
commit was 94,208 bytes larger at 12,146,824 bytes. `nm -D` showed `socketpair` and
`flock` only in the rebuild. Use the matched before and after columns to isolate the
linker's effect.

```sh
python3 -I tools/bench.py build
python3 -I tools/measure.py build
python3 -I tools/measure.py size
```

The comparison used the build loops from these tools. A temporary driver ran Cargo with
the same instruction counter as Blood, in a private copy of the Rust sources with a separate
target directory. Cargo used the locked dependencies offline, with eight jobs for
dev, release and test. The release profile uses thin LTO and four codegen units.
The test commands run each application's own suite.

Every clean Blood command started with an empty `BLOOD_DB` and `BLOOD_OBJ_CACHE`.
The latter ordinarily survives a fresh store. Both builds kept their downloaded dependencies.
The same command ran again, then once more after replacing `see its outline` with
`see its headings` in the sidebar. The driver restored the source after the edit.
`check` means `blood check mdow`. The [workspace check](../PERF.md#building-on-arch-linux-blood-0019)
does more work up front and reuses far more of it.

Each build cell is one successful run. `Ginstr` counts billions of userspace instructions
across threads and child processes. CPU seconds include kernel time. Load exceeded 100 on
32 logical CPUs during some runs. The wall times record individual observations.
Only the repeated link comparison below measures waiting time over 15 rounds.

## Build work

Blood used fewer instructions than Rust on all four clean commands. None reached
the stricter goal against `base`. After a sidebar edit, Cargo rebuilt the Rust application
with thin LTO. Blood compiled one object and linked it with the rest. When nothing changed,
Cargo finished in under a billion instructions for check, dev and release. Blood still
checked the full package or rebuilt the link plan.

The historical Blood suite ran 147 tests. Both matched builds ran 152.
That difference affects comparisons with `base`, especially the unchanged test run.
Cargo reported 299 passed and 12 ignored. Its first one-line run failed
`folder_search_opens_no_match_of_a_query_it_has_replaced` at `src/tests.rs:432`.
The table uses the full passing rerun. Before repeating the edit, the driver restored
the original source and rebuilt the test executable with `cargo test --no-run`.

### Billions of instructions

| Command | Rust | `base` | Before | After | Goal |
| --- | ---: | ---: | ---: | ---: | ---: |
| check clean | 1340.686 | 185.281 | 184.238 | 184.174 | base 148.225 |
| check unchanged | 0.620 | 184.155 | 183.663 | 183.462 | Rust 0.496 |
| check one line | 2.654 | 184.187 | 184.117 | 184.409 | Rust 2.123 |
| dev clean | 8889.858 | 478.623 | 478.706 | 477.197 | base 382.899 |
| dev unchanged | 0.622 | 16.050 | 16.060 | 14.665 | Rust 0.497 |
| dev one line | 32.066 | 24.967 | 24.978 | 23.566 | base 19.974 |
| release clean | 5348.597 | 1179.206 | 1179.778 | 1178.803 | base 943.365 |
| release unchanged | 0.624 | 19.576 | 19.595 | 18.441 | Rust 0.499 |
| release one line | 2608.080 | 41.312 | 41.309 | 40.195 | base 33.049 |
| test clean | 8950.900 | 796.258 | 821.642 | 822.704 | base 637.007 |
| test unchanged | 38.587 | 160.389 | 181.836 | 181.869 | Rust 30.869 |
| test one line | 72.215 | 307.774 | 330.434 | 331.225 | Rust 57.772 |

### CPU seconds

| Command | Rust | `base` | Before | After | Goal |
| --- | ---: | ---: | ---: | ---: | ---: |
| check clean | 469.426 | 40.684 | 38.898 | 37.564 | base 32.547 |
| check unchanged | 0.311 | 42.929 | 39.303 | 39.518 | Rust 0.249 |
| check one line | 1.307 | 42.002 | 39.802 | 38.792 | Rust 1.045 |
| dev clean | 2679.466 | 95.630 | 102.428 | 103.636 | base 76.504 |
| dev unchanged | 0.314 | 4.444 | 4.160 | 3.580 | Rust 0.251 |
| dev one line | 12.498 | 7.174 | 6.353 | 6.413 | base 5.739 |
| release clean | 1505.866 | 271.583 | 276.073 | 247.051 | base 217.266 |
| release unchanged | 0.236 | 5.365 | 5.580 | 4.366 | Rust 0.189 |
| release one line | 658.260 | 11.483 | 11.486 | 10.733 | base 9.187 |
| test clean | 2642.352 | 196.822 | 192.371 | 179.599 | base 157.458 |
| test unchanged | 10.877 | 32.233 | 38.410 | 37.068 | Rust 8.702 |
| test one line | 24.218 | 71.297 | 81.777 | 77.385 | Rust 19.375 |

### Elapsed seconds, one observation

| Command | Rust | `base` | Before | After |
| --- | ---: | ---: | ---: | ---: |
| check clean | 278.595 | 8.781 | 9.729 | 6.406 |
| check unchanged | 1.104 | 13.465 | 7.529 | 7.321 |
| check one line | 2.341 | 13.355 | 6.648 | 9.610 |
| dev clean | 641.956 | 26.700 | 42.473 | 34.954 |
| dev unchanged | 0.780 | 5.434 | 3.732 | 2.015 |
| dev one line | 29.756 | 9.489 | 16.079 | 3.607 |
| release clean | 355.416 | 93.716 | 317.402 | 50.268 |
| release unchanged | 2.156 | 5.815 | 8.068 | 2.157 |
| release one line | 142.740 | 9.191 | 15.372 | 9.940 |
| test clean | 487.281 | 93.184 | 60.169 | 94.398 |
| test unchanged | 3.616 | 35.679 | 21.524 | 33.174 |
| test one line | 20.767 | 41.750 | 36.279 | 51.065 |

## Release size

| Measure | Rust | `base` | Before | After |
| --- | ---: | ---: | ---: | ---: |
| Executable, bytes | 71,888,304 | 12,052,616 | 12,150,920 | 11,320,416 |
| After `strip`, bytes | 71,888,296 | 12,052,616 | 12,150,920 | 11,320,408 |
| `ldd` entries | 5 | 27 | 27 | 27 |
| GPU library, bytes | embedded | 9,330,952 | 9,330,952 | 9,330,952 |
| GPU library after install, bytes | embedded | 7,675,432 | 7,675,432 | 7,675,432 |
| Assets, bytes | embedded | 2,876,306 | 2,876,306 | 2,876,306 |
| Installed payload, bytes | 71,888,304 | 22,604,354 | 22,702,658 | 21,872,154 |

The payload counts the executable, the GPU library after `strip --strip-unneeded`,
and the files under `assets`, including the math font and its licence. The original
`tools/keep.sh` omitted those two files. The `base` column counts both because
`tools/install.sh` installed them. The totals exclude desktop entries, launcher links
and icons. Rust links the renderer into the executable.
The Rust lockfile contains 252 packages.

The release was 6.1% smaller than `base`. It still exceeded the 9,642,092-byte goal by
1,678,324 bytes. The installed payload was 3.2% smaller than `base`, leaving 3,788,671
bytes to save. The [GPU estimate](../PERF.md#building-on-arch-linux-blood-0019)
doesn't count toward these savings.

## Linker checks

Five alternating unchanged release builds used the same 278 cached objects. GNU ld
took a median 19.585 Ginstr (19.579 to 19.617) and 5.359 CPU seconds (5.208 to 5.648).
With lld those figures were 18.449 Ginstr (18.441 to 18.513) and 4.761 CPU seconds
(4.559 to 4.992). The executable retained the same 14,020 diagnostic sites.

The 68 PNGs and their accessibility trees matched byte for byte in both themes.
Five alternating `tools/bench.py snap` rounds gave these medians and ranges in millions
of instructions:

| Capture | GNU ld | lld |
| --- | ---: | ---: |
| README | 671.57 (671.54 to 671.70) | 671.54 (671.46 to 671.79) |
| Settings | 751.25 (751.12 to 751.34) | 751.24 (751.06 to 751.33) |
| Companion | 812.04 (811.97 to 812.36) | 812.12 (812.06 to 812.14) |
| Long document | 6,342.42 (6,339.07 to 6,343.94) | 6,342.83 (6,337.10 to 6,344.17) |

`--opt s` cut 1,556,480 bytes relative to the GNU build but raised long-document
work by 2.45%. With lld, `--opt 2` saved 441,504 bytes. All four capture instruction
ranges rose and 27 source locations disappeared from the linked trap records.
We couldn't verify that every diagnostic survived. Both experiments stayed out.

The [last three trials](build.tsv) used five alternating rounds with the same cached
objects. A larger query cache added 0.15% work. The Clang linker driver added 1.01%.
Eight worker threads saved 0.56%. All three produced identical executables.

## Validation after the merge

`ee979a5` includes `blood/port` through `d7b7983`. On those sources, GNU ld produced a
12,220,552-byte release. The installed lld executable was 11,377,056 bytes, a saving of
843,496 bytes. Both had the same 14,089 owner and source location pairs and 45 expression
records. The payload under `lib/mdow-blood` was 21,928,794 bytes. Without `LD_LIBRARY_PATH`,
the installed command loaded its own stripped GPU library. Its light and dark settings PNGs
and accessibility trees matched the release build byte for byte.

After a warmup, 15 unchanged release builds per linker alternated on the same store.
Each output matched the respective control binary. Median instructions fell 5.72%
and median CPU time fell 11.88%. The shortest wait fell 13.36%, with overlapping ranges.

| Measure | GNU ld, median (range) | lld, median (range) |
| --- | ---: | ---: |
| Ginstr | 19.826 (19.787 to 19.863) | 18.692 (18.650 to 18.705) |
| CPU seconds | 5.297 (4.505 to 5.499) | 4.668 (4.088 to 4.852) |
| Wall seconds | 4.515 (2.144 to 5.706) | 3.731 (1.858 to 5.740) |

On the merged sources, `tools/parity.py --all` gave identical results for the two
linkers in all 68 comparisons, including the raw PNGs and trees.
Against the earlier `7dcb9b0` sources, every PNG was unchanged, but the accessibility
trees gained one or two unlabelled groups. Scores
fell in 64 comparisons, by at most 0.4413 points on `notion-page`. The GNU control
reproduced the change.

`blood check` and `blood check pkg/ui/` passed. `tools/test.sh mdow` passed all 181 tests.
`tools/test.sh pkg/ui` passed all 1,292. Neither skipped or refused a test. This change
adds no C code or threads.

`blood lint mdow` exited 1 with 14 warnings and 51 advice messages. Running it against
an untouched archive of `d7b7983` produced the same 65 findings, with none added or removed.
