# Sprint command line

Build the compiler with a recent stable Rust toolchain (1.91 or later) using `cargo build --release`. The executable is `target/release/sprint`. The examples below assume it's on your PATH. To try the commands without installing, replace `sprint` with `cargo run --quiet --`.

```sh
sprint check examples/array_sum.sp
printf '4\n2 3 -8 12\n' | sprint run examples/array_sum.sp
sprint build examples/array_sum.sp --release -o sum
printf '4\n2 3 -8 12\n' | ./sum
sprint emit examples/array_sum.sp --submission -o solution.cpp
```

Both runs print `9`.

| Command | Behavior |
| --- | --- |
| `check FILE` | Parse and type-check Sprint, without generating C++ or calling a C++ compiler. |
| `emit FILE` | Write standalone C++20 to stdout, or to a file with `-o PATH`. |
| `build FILE` | Compile a binary in the current directory named after the input stem, or use `-o PATH`. |
| `run FILE` | Compile and run in one step, inheriting stdin, stdout and stderr. The temporary executable is cleaned up afterward. |
| `test FILE [--seed N]` | Compile and run with `SP_STRESS=1` (and optional `SP_SEED`) to execute `stress` blocks. |

Use `--stats` with any command to print timing information to stderr. Commands generating C++ also report its byte count. The CLI exits with 2 on invalid usage and 1 on compilation failure. A successful launch forwards the program's exit code, mapping signal termination to 1.

## Building and running

Use a Clang or GCC toolchain with C++20 and 128-bit integer support. The CLI tries `clang++` first, then `g++`. Set `CXX` to a single executable name or path to override this, for example `CXX=g++ sprint run main.sp`.

- `--release` selects `-O3 -DNDEBUG`. The default is `-O0`. Optimization leaves Sprint's checked operations enabled.
- `--asan` enables AddressSanitizer, debug information and frame pointers. The selected compiler must have its sanitizer runtime installed.
- `--submission` removes local debug statements and stress blocks and defines `SP_SUBMISSION` for build, run or emit. With emit the definition is part of the exported file.
- `--pch` caches the precompiled C++ standard headers used by the program. The first build pays for precompilation. Edits that keep the headers and compiler settings unchanged can reuse them. Check for `pch: hit` with `--stats`. The reported compiler time includes header preparation. If precompilation fails, Sprint tries an ordinary build.

The cache uses `$XDG_CACHE_HOME/sprint` or `$HOME/.cache/sprint`. Set `SPRINT_CACHE_DIR` to choose a different directory. Use a private directory and clear it after changing system headers in place. The cache can be deleted between builds. Exported solutions have no dependency on this directory.

## Stress builds

`sprint test FILE [--seed N]` compiles and runs with `SP_STRESS=1`. The optional seed is an unsigned 64-bit integer passed as `SP_SEED` to reproduce a failure. The command accepts `--release`, `--asan`, `--stats` and `--pch`. It rejects `--submission` so stress checks cannot be inadvertently disabled.

## Measuring rebuilds on macOS

If multiple versions of Clang are installed, compiler selection can have a large effect on local compile time. To benchmark Apple's current toolchain directly, set both variables in your shell once, then build twice. The SDK path makes the system headers available when calling the toolchain executable directly.

```sh
export CXX="$(xcrun -f clang++)"
export SDKROOT="$(xcrun --show-sdk-path)"
sprint build examples/array_sum.sp -o sum --pch --stats
time sprint build examples/array_sum.sp -o sum --pch --stats
```

The second build still compiles and links the program. Only its precompiled headers are reused. Use the external elapsed time for the complete CLI invocation.

For a repeatable measurement, run `python3 benchmarks/rebuild.py --runs 7` after building Sprint in release mode. This alternates cached and uncached builds, changes the input source each time, and checks each binary's output. It measures elapsed build time separately from execution.
