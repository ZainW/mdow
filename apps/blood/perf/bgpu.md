# Drawing through bgpu

[bgpu](https://joseluk.github.io/bgpu/) is `wgpu` ported to Blood. It took the place of `wgpu-native` 29, a library in
Rust that lay beside the program. The renderer, `pkg/ui/linux/wgpu_linux.c`, still calls `webgpu.h`; `pkg/bgpu-native`
answers. The shaders are turned into SPIR-V when they change (`pkg/shaders`), not at every launch.

All 68 captures (34 scenes, light and dark) are the same to the byte. The Vulkan validation layer says nothing about
bgpu, and three things about the shaders `wgpu-native` writes.

Medians on one computer (AMD Strix Halo, Mesa) that other work kept busy, the three builds taking turns. Instructions
hardly depend on what else runs; times of a few milliseconds do.

| | Rust | `wgpu-native` | bgpu |
| --- | ---: | ---: | ---: |
| Program, bytes | 71,888,304 | 11,007,312 | 12,815,584 |
| Installed, bytes | 71,888,304 | 20,895,802 | 15,028,642 |
| Launch: window, ms | 22.3 | 14.6 | 13.3 |
| Launch: first draw, ms | 17.1 | 9.5 | 9.7 |
| Launch: Minstr | 1490.5 | 275.7 | 239.3 |
| Launch: memory, MB | 109.5 | 37.2 | 33.1 |
| Cold launch: window, ms | 19.5 | 12.7 | 12.9 |
| Cold launch: Minstr | 5513.8 | 446.1 | 402.8 |
| Scrolling a long document: CPU ms/s | 136.6 | 103.3 | 96.6 |
| Scrolling a long document: Minstr/s | 744.2 | 549.5 | 504.8 |
| Scrolling a long document: p99 frame, ms | 20.0 | 18.6 | 17.5 |
| Scrolling one of everything: Minstr/s | 194.6 | 282.9 | 282.7 |
| Twelve actions: Minstr | 839.4 | 740.9 | 748.2 |
| Twelve actions: CPU ms | 200 | 220 | 250 |
| Memory after them, MB | 125.5 | 51.8 | 47.8 |
| Capture of the README: Minstr | 1758.7 | 326.6 | 289.1 |
| `check` clean: s, Ginstr | 61.5, 1340 | 3.5, 212 | 16.3, 222 |
| dev clean: s, Ginstr | 161.2, 8891 | 26.7, 491 | 33.3, 772 |
| dev, one line: s, Ginstr | 18.5, 32 | 3.0, 26 | 3.9, 39 |
| release clean: s, Ginstr | 135.1, 5348 | 20.9, 1140 | 37.9, 1492 |
| release, one line: s, Ginstr | 47.4, 2609 | 4.0, 43 | 4.1, 59 |
| tests clean: s, Ginstr | 186.8, 8952 | 45.4, 1070 | 62.0, 1498 |
| tests, one line: s, Ginstr | 4.8, 72 | 25.5, 528 | 39.3, 681 |
| Most memory a release build took, MB | 4,364 | 2,747 | 3,720 |

The builds are one round. The 16.3 s of bgpu's clean `check` is most likely another program's doing: a second run
took 4.0 s for as many instructions.

`tools/vendor_bgpu.py` says what is left out of our copy and what is mended in it: each frame left some memory behind.
bgpu allocates on Blood's heap, so nine functions of the toolkit are no longer held to no allocations.
