#!/usr/bin/env python3
"""Benchmark Sprint connected-components DFS (OS stack vs @deep heap-frame)
against hand-written C++20 adjacency-list DFS on a 200,000-vertex path graph.
Tracks both median runtime and peak RSS memory.
"""

import os
import platform
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SPRINT = ROOT / "target" / "release" / "sprint"

CPP_REF = r"""#include <cstdint>
#include <cstdio>
#include <vector>

struct FastIn {
    static constexpr size_t SZ = 1 << 16;
    char buf[SZ];
    size_t pos = 0, len = 0;
    inline int gc() {
        if (pos >= len) { len = std::fread(buf, 1, SZ, stdin); pos = 0; if (!len) return -1; }
        return (unsigned char)buf[pos++];
    }
    inline int64_t read_i64() {
        int c = gc(); while (c <= ' ' && c >= 0) c = gc();
        int64_t x = 0; while (c >= '0' && c <= '9') { x = x * 10 + (c - '0'); c = gc(); }
        return x;
    }
} fin;

int main() {
    int64_t n = fin.read_i64(), m = fin.read_i64();
    std::vector<std::vector<int64_t>> g((size_t)n);
    for (int64_t i = 0; i < m; ++i) {
        int64_t u = fin.read_i64() - 1;
        int64_t v = fin.read_i64() - 1;
        g[(size_t)u].push_back(v);
        g[(size_t)v].push_back(u);
    }
    std::vector<uint8_t> seen((size_t)n, 0);
    auto dfs = [&](auto&& self, int64_t x) -> void {
        seen[(size_t)x] = 1;
        for (int64_t y : g[(size_t)x]) {
            if (!seen[(size_t)y]) self(self, y);
        }
    };
    int64_t ans = 0;
    for (int64_t i = 0; i < n; ++i) {
        if (!seen[(size_t)i]) { dfs(dfs, i); ans++; }
    }
    std::printf("%lld\n", (long long)ans);
    return 0;
}
"""


def measure(bin_path: Path, inp_path: Path, runs: int = 5):
    times = []
    out = ""
    for _ in range(runs):
        with open(inp_path, "rb") as fin:
            t0 = time.perf_counter()
            r = subprocess.run([str(bin_path)], stdin=fin, capture_output=True, check=True)
            times.append((time.perf_counter() - t0) * 1000.0)
            out = r.stdout.decode().strip()
            if out != "1":
                sys.exit(f"wrong output from {bin_path.name}: {out}")
    times.sort()
    median = times[len(times) // 2]

    rss_mb = None
    # wait4 returns the high-water mark for exactly this child. Running a
    # separate measurement keeps process accounting out of the timed loop.
    if hasattr(os, "wait4"):
        with open(inp_path, "rb") as fin, subprocess.Popen(
            [str(bin_path)], stdin=fin, stdout=subprocess.DEVNULL
        ) as child:
            _, status, usage = os.wait4(child.pid, 0)
            child.returncode = os.waitstatus_to_exitcode(status)
            if child.returncode:
                raise subprocess.CalledProcessError(child.returncode, child.args)
            unit = 1024 * 1024 if platform.system() == "Darwin" else 1024
            rss_mb = usage.ru_maxrss / unit
    return median, rss_mb, out


def main():
    if not SPRINT.exists():
        subprocess.run(["cargo", "build", "--release"], cwd=ROOT, check=True)

    cxx = os.environ.get("CXX") or shutil.which("clang++") or "g++"
    stack_flag = {
        "Darwin": ["-Wl,-stack_size,0x10000000"],
        "Windows": ["-Wl,--stack,268435456"],
    }.get(platform.system(), [])

    with tempfile.TemporaryDirectory() as td:
        tmp = Path(td)
        n = 200_000
        inp = tmp / "path200k.txt"
        with open(inp, "w") as f:
            f.write(f"{n} {n - 1}\n")
            for i in range(1, n):
                f.write(f"{i} {i + 1}\n")

        os_cpp = tmp / "cc_os.cpp"
        deep_cpp = tmp / "cc_deep.cpp"
        ref_cpp = tmp / "cc_ref.cpp"
        ref_cpp.write_text(CPP_REF)

        subprocess.run(
            [str(SPRINT), "emit", "--submission", str(ROOT / "examples/connected_components.sp"), "-o", str(os_cpp)],
            check=True,
        )
        subprocess.run(
            [str(SPRINT), "emit", "--submission", str(ROOT / "examples/connected_components_deep.sp"), "-o", str(deep_cpp)],
            check=True,
        )

        os_bin = tmp / "cc_os"
        deep_bin = tmp / "cc_deep"
        ref_bin = tmp / "cc_ref"

        subprocess.run([cxx, "-std=c++20", "-O3", *stack_flag, str(os_cpp), "-o", str(os_bin)], check=True)
        subprocess.run([cxx, "-std=c++20", "-O3", str(deep_cpp), "-o", str(deep_bin)], check=True)
        subprocess.run([cxx, "-std=c++20", "-O3", *stack_flag, str(ref_cpp), "-o", str(ref_bin)], check=True)

        print(f"200,000-vertex path connected-components benchmark (5 runs, {cxx} -O3):")
        for label, bp, cp in [
            ("Sprint [[int]] + OS stack", os_bin, os_cpp),
            ("Sprint [[int]] + @deep (default stack)", deep_bin, deep_cpp),
            ("Hand-written C++20 adj-list + OS stack", ref_bin, ref_cpp),
        ]:
            # On Linux the children inherit the driver's soft stack limit.
            # Restore it before measuring the heap-backed implementation.
            if platform.system() == "Linux" and bp != deep_bin:
                import resource
                original = resource.getrlimit(resource.RLIMIT_STACK)
                soft, hard = original
                limit = 256 * 1024 * 1024
                if hard != resource.RLIM_INFINITY:
                    limit = min(limit, hard)
                if soft != resource.RLIM_INFINITY and soft < limit:
                    resource.setrlimit(resource.RLIMIT_STACK, (limit, hard))
                try:
                    med, rss, out = measure(bp, inp)
                finally:
                    resource.setrlimit(resource.RLIMIT_STACK, original)
            else:
                med, rss, out = measure(bp, inp)
            memory = f"{rss:.2f} MiB" if rss is not None else "unavailable"
            kb = cp.stat().st_size / 1024.0
            print(f"  {label:40s} median={med:6.2f} ms  rss={memory}  cpp={kb:4.2f} KiB  out={out}")


if __name__ == "__main__":
    main()
