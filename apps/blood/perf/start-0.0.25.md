# Where the 0.0.25 round starts

One computer (Ryzen AI Max+ 395), quiet (load 1 to 4). `rust` is `main` at `45b4a256`; `port21` the last release on
Blood 0.0.21; `now` the same code on 0.0.25. Medians, from `tools/bench.py`.

| | Rust | port21 | now | now/Rust |
| --- | ---: | ---: | ---: | ---: |
| Program, bytes | 71,954,096 | 12,830,944 | 12,580,344 | 0.17 |
| Launch: window, ms | 20.2 | 13.0 | 13.0 | 0.64 |
| Launch: Minstr | 1485.3 | 238.6 | 238.6 | 0.16 |
| Launch: memory, MB | 111.9 | 36.5 | 34.7 | 0.31 |
| Cold launch: window, ms | 19.9 | 12.6 | 12.4 | 0.62 |
| Cold launch: Minstr | 5508.9 | 402.0 | 402.1 | 0.07 |
| Capture of the README, Minstr | 1753.3 | 288.2 | 288.9 | 0.16 |
| Capture of settings, Minstr | 1827.7 | 327.0 | 327.6 | 0.18 |
| Capture of the companion, Minstr | 1966.1 | 364.7 | 364.8 | 0.19 |
| Capture of the long document, Minstr | 1396.7 | 437.2 | 429.4 | 0.31 |

Two rounds only, so rougher:

| | Rust | now | now/Rust |
| --- | ---: | ---: | ---: |
| Open README.md, ms | 13.1 | 7.9 | 0.60 |
| Open long.md, ms | 34.7 | 11.7 | 0.34 |
| Zoom in, ms | 7.1 | 4.9 | 0.69 |
| Sidebar, ms | 4.2 | 1.2 | 0.29 |
| Find, ms | 11.6 | 5.2 | 0.45 |
| Twelve actions, Minstr | 929.3 | 759.7 | 0.82 |
| Memory after them, MB | 140.7 | 52.4 | 0.37 |
| Scrolling `features.md`, Minstr/s | 198.1 | 201.1 | 1.01 |
| Hover, Minstr/s | 73.0 | 60.9 | 0.83 |
