# Build results

Two rounds. The second cut source rather than settings, and is told first.

## Round two

On the final code the release is 10,989,552 bytes, 883,184 fewer (7.4%) than `blood/port` with the same features,
and the installed app 20,878,042, 1,546,432 fewer (6.9%). A clean release takes 7.9% less work. No goal
was met.

| Measure | Rust | `base` | Start | `blood/port` | End | Goal | Met |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| check clean, Ginstr | 1340.7 | 185.3 | 200.9 | 209.6 | 206.8 | 148.2 | no |
| dev clean, Ginstr | 8889.9 | 478.6 | 487.8 | 505.0 | 482.5 | 382.9 | no |
| release clean, Ginstr | 5348.6 | 1179.2 | 1174.0 | 1228.4 | 1131.8 | 943.4 | no |
| release one line, Ginstr | 2608.1 | 41.3 | 43.3 | 41.9 | 42.2 | 33.0 | no |
| test clean, Ginstr | 8950.9 | 796.3 | 929.7 | 1089.5 | 1069.5 | 637.0 | no |
| Executable, bytes | 71,888,304 | 12,052,616 | 11,423,904 | 11,872,736 | 10,989,552 | 9,642,092 | no |
| Installed, bytes | 71,888,304 | 22,604,354 | 21,975,642 | 22,424,474 | 20,878,042 | 18,083,483 | no |
| Objects, release and test | | | 278, 166 | 278, – | 278, – | | |

Start is `313d087`. `blood/port` is `878c58e`, which End has merged, so those two columns have the
same features with and without this round. In between the app gained a painter for the first frame and
screen reader support, and its suite went from 226 to 250 tests; `base` had 147. Start's test run had one
failure, because the copy it was built in lacks the website it reads. Each build is one run from an empty
store and object cache; two clean releases of the same code gave the same bytes.

Each kept change is a commit with its own numbers, and [build.tsv](build.tsv) has every attempt.
The sizes in both are of incremental builds. One came out 7 KB smaller than the clean one: Blood groups
functions by what the store has seen. Only the table above compares clean builds.

### Where the bytes are

Code by package in End, from an incremental build:

| Package | Bytes |
| --- | ---: |
| Standard library | 1,729,273 |
| `highlights` | 886,670 |
| `mdow` | 836,691 |
| `ui` | 696,823 |
| `diagrams` | 619,472 |
| `image` | 575,349 |
| `media` | 492,374 |
| C, and names without a package | 413,880 |
| `tls` | 413,023 |
| `companion` | 396,937 |
| `kit` | 347,653 |
| `svg` | 271,310 |
| `md` | 202,324 |
| `http` | 193,471 |
| `notion` | 186,825 |
| `reader` | 139,506 |
| `data` | 134,986 |
| `atspi` | 108,903 |
| `doc` | 87,450 |
| `look` | 62,734 |

Outside the code, `.rodata` has 1.24 MB: about 370 KB of constant tables, 163 KB of records that place a
trap, 35 KB of shader, and the rest strings and jump tables. Some 430 KB of the strings are source
locations, 145 KB of that the hashed folder names of locked packages. `.blood_blame` has 310 KB.

The installed app is the executable, 7,675,432 bytes of wgpu and 2,213,058 of assets. The wgpu library
is the official release build, and `tools/install.sh` strips it already.

### Where the work goes

At the start, Clang took 775 of the 1,174 Ginstr of a clean release over 278 objects. The eight
costliest objects took 136, mostly the standard library's SHA-256 and curves, and `tls`.

`blood check mdow` spends about 41 of its some 200 Ginstr on the app's own tests. Emptying the toolkit's unused
widgets and token files saved nothing, since what nobody calls isn't checked.

### Which check to run

| | first | nothing changed | one line changed |
| --- | ---: | ---: | ---: |
| `blood check`, Ginstr | 548 | 0.14 | 2.6 |
| `blood check mdow`, Ginstr | 207 | 206 | 209 |

The bare command costs less from the third check on, and covers every package. The scoped one starts
again every time, so it suits only a machine that checks once.

### That nothing changed

- `tools/parity.py --all` in both themes: 68 pictures and 68 trees, byte for byte as `blood/port` has them, but for the process
  number in a temporary folder's name, which `notion-companion`'s tree says and every run changes.
- Every glyph of the maths font, its tables' answers, and 1,792 formulas (both corpora, and those in the
  documents and tests) drawn at two sizes: the same SVG, PNG or refusal.
- 2,218 Markdown documents, 1,906 of them strings from the parser's tests: the same exported page.
- `tools/bench.py snap`'s captures, in Minstr, medians of three:

| Capture | `blood/port` | End |
| --- | ---: | ---: |
| README | 405.3 | 404.8 |
| Settings | 451.7 | 451.3 |
| Companion | 504.8 | 504.6 |
| Long document | 552.3 | 552.2 |
| A page of code | 355.4 | 355.2 |

The formulas and documents were compared before the last merges, which touch neither. How Blood groups
functions moves these numbers by itself: an earlier End read the long document in 705.6 when built clean and 701.6
when built on an older store, with `blood/port` at 703.6. Sorting names with the new tables wasn't measured by itself.

[bgpu.md](bgpu.md) has the waits, one round of each beside Rust's; `python3 -I tools/bench.py build --rounds 5` measures more.

### What stands between this and the goals

- **Executable, 1.35 MB over.** The standard library, `image`, `tls` and `http` have about 2.9 MB of the code and
  aren't ours to change. A profile-guided build took 7.4% off, not enough alone, and wasn't adopted: it goes stale with each
  merge, and what the profile misses gets slower.
- **Installed, 2.79 MB over.** The wgpu library alone is 42% of the goal.
- **Builds.** Most of a clean build is Clang on code from the standard library and locked packages.
  A one-line release relinks everything; an unchanged one already costs 19 of the 42 Ginstr.
- **Check and tests.** The checker does the package's 17,000 checks again each time.

## Round one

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
