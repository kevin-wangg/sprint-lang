# Measuring Sprint

Use a release build of Sprint. The Python scripts use the standard library and generate all inputs locally. They exit on a wrong answer or compiler failure.

```sh
cargo build --release
python3 benchmarks/solutions.py --runs 7 --seed 2024
python3 benchmarks/rebuild.py --runs 7
```

## Standalone C++20 submissions

The [solutions benchmark](../benchmarks/solutions.py) exports each Sprint solution with `--submission`, checks a 64,000-byte source budget and compiles all programs with the same compiler and `-std=c++20 -O3`. Select that compiler with `CXX` or `--cxx`. Build time includes Sprint export if applicable and one C++ compilation and link. Runtime includes process startup, input parsing, the algorithm and output. The harness runs each solution once to warm up, rotates the run order, then reports medians. Python checks every answer independently.

- **Array sum** reads one million signed integers and compares checked and unchecked loops with [hand-written C++](../benchmarks/array_sum_ref.cpp).
- **[Codeforces 230B](https://codeforces.com/problemset/problem/230/B)** uses 100,000 queries, including exact squares and boundary cases. [Sprint](../benchmarks/solutions/t_primes.sp) and [C++](../benchmarks/solutions/t_primes.cpp) sieve primes up to one million and test whether each query is a prime square.
- **[Advent of Code 2024, day 1](https://adventofcode.com/2024/day/1)** uses the first puzzle and 100,000 generated pairs of location IDs. [Sprint](../benchmarks/solutions/historian.sp) and [C++](../benchmarks/solutions/historian.cpp) read to EOF, sort both columns and sum pairwise distances.

The C++ baselines use buffered input. For the two contest tasks the harness includes the shared input reader in the measured C++ source size.

### Sample run on Apple silicon

Homebrew Clang 22.1.2, seven timed runs, seed 2024. These are local measurements. Small timing differences can come from system load and process startup.

| Source | C++ bytes | Build ms | Median runtime ms |
| --- | ---: | ---: | ---: |
| Array sum, C++ | 1,003 | 452 | 13.82 |
| Array sum, checked Sprint | 2,983 | 764 | 14.07 |
| Array sum, unchecked Sprint | 2,336 | 428 | 13.87 |
| T-primes, C++ | 1,241 | 419 | 9.13 |
| T-primes, Sprint | 4,268 | 434 | 6.58 |
| Historian, C++ | 1,179 | 438 | 8.66 |
| Historian, Sprint | 4,089 | 486 | 8.65 |

## Deep recursion

Run `python3 benchmarks/graph_benchmark.py` after building the release compiler. The script generates a path of 200,000 vertices and checks that each traversal finds one connected component. It uses five timed runs for each program and a separate run to measure peak resident memory with `wait4` where available.

| Traversal | C++ size | Median ms | Peak MiB |
| --- | ---: | ---: | ---: |
| Sprint, OS stack | 5.95 KiB | 9.12 | 15.16 |
| Sprint, `@deep` | 7.05 KiB | 11.49 | 25.12 |
| Hand-written C++, OS stack | 1.68 KiB | 8.86 | 15.34 |

These local measurements used a 256 MiB stack reservation for the two OS-stack builds on macOS. On Linux the script raises the soft stack limit up to 256 MiB, subject to the existing hard limit, and restores it after the measurement. `@deep` uses the default OS stack and keeps recursion frames in a growing vector. It used more time and memory here, but works without judge-specific linker flags or permission to adjust stack limits.

## Edit and rebuild

The [rebuild benchmark](../benchmarks/rebuild.py) edits the initial sum on each build, times the complete CLI invocation and runs the binary separately to verify the edit took effect. It uses a fresh header cache per benchmark. See [compiler selection](cli.md#measuring-rebuilds-on-macos) for Apple Clang setup.

With Apple Clang selected via `xcrun`, the first cached build took 527 ms. Seven warm edits had a median of **89.5 ms** (87.6–90.6 ms), compared with **380.1 ms** (376.1–382.7 ms) without precompilation. This run met the sub-100 ms goal. Earlier runs included warm builds over 100 ms. Results vary by toolchain and load.
