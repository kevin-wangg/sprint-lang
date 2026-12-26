#!/usr/bin/env python3
"""Compile standalone C++20 submissions and verify every timed process against Python."""
import argparse
import math
import os
from pathlib import Path
import random
import shutil
import statistics
import subprocess
import tempfile
import time

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent


def array_sum(rng):
    numbers = [rng.randrange(-1000000, 1000001) for _ in range(1000000)]
    data = f"{len(numbers)}\n" + " ".join(map(str, numbers)) + "\n"
    return data.encode(), f"{sum(numbers)}\n".encode()


def t_primes(rng):
    limit = 1000000
    primes = bytearray([1]) * (limit + 1)
    primes[:2] = b"\0\0"
    for i in range(2, math.isqrt(limit) + 1):
        if primes[i]:
            primes[i*i::i] = bytes((limit - i*i)//i + 1)
    squares = {i*i for i, prime in enumerate(primes) if prime}
    values = [1, 4, 9, 16, 25, 999983**2, limit**2]
    while len(values) < 100000:
        root = rng.randint(1, limit)
        values.append(root**2 if rng.getrandbits(1) else rng.randint(1, limit**2))
    data = f"{len(values)}\n" + " ".join(map(str, values)) + "\n"
    return data.encode(), b"".join(b"YES\n" if v in squares else b"NO\n" for v in values)


def historian(rng):
    pairs = [(rng.randrange(10000, 100000), rng.randrange(10000, 100000))
             for _ in range(100000)]
    data = "".join(f"{x}   {y}\n" for x, y in pairs)
    left, right = map(sorted, zip(*pairs))
    distance = sum(abs(x-y) for x, y in zip(left, right))
    return data.encode(), f"{distance}\n".encode()


def compile_solution(work, source, sprint, cxx):
    name = source.stem + "-" + source.suffix[1:]
    binary = work / (name + (".exe" if os.name == "nt" else ""))
    start = time.perf_counter()
    if source.suffix == ".sp":
        cpp = work / (name + ".cpp")
        subprocess.run([sprint, "emit", source, "--submission", "-o", cpp], check=True)
    elif source.parent == HERE / "solutions":
        cpp = work / (name + ".cpp")
        scanner = (source.parent / "fast_input.hpp").read_text()
        cpp.write_text(source.read_text().replace('#include "fast_input.hpp"', scanner))
    else:
        cpp = source
    size = cpp.stat().st_size
    if size > 64000:
        raise ValueError(f"{source.name} generated {size} bytes, exceeding 64000")
    subprocess.run([cxx, "-std=c++20", "-O3", cpp, "-o", binary], check=True)
    return binary, size, (time.perf_counter() - start) * 1000


def benchmark(work, inputs, sources, args):
    data, expected = inputs
    stdin = work / "input.txt"
    stdin.write_bytes(data)
    compiled = [compile_solution(work, path, args.sprint, args.cxx) for path in sources]
    samples = [[] for _ in sources]
    for iteration in range(args.runs + 1):
        for i in range(len(sources)):
            index = (iteration + i) % len(sources)
            binary = compiled[index][0]
            with stdin.open("rb") as file:
                start = time.perf_counter()
                actual = subprocess.check_output([binary], stdin=file, timeout=30)
                elapsed = (time.perf_counter() - start) * 1000
            if actual.replace(b"\r\n", b"\n") != expected:
                raise ValueError(f"wrong output from {sources[index].name} on iteration {iteration}")
            if iteration:
                samples[index].append(elapsed)
    for path, (_, size, build), times in zip(sources, compiled, samples):
        print(f"{path.name:28} {size:7} {build:10.1f} {statistics.median(times):10.2f}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--sprint", type=Path, default=ROOT / "target/release/sprint")
    parser.add_argument("--cxx", default=os.environ.get("CXX") or shutil.which("clang++") or "g++")
    parser.add_argument("--runs", type=int, default=7)
    parser.add_argument("--seed", type=int, default=2024)
    args = parser.parse_args()
    if args.runs < 1:
        parser.error("--runs must be positive")
    if not args.sprint.is_file():
        parser.error("build Sprint first with cargo build --release")
    print(subprocess.check_output([args.cxx, "--version"], text=True).splitlines()[0])
    print(f"seed {args.seed}, {args.runs} timed runs after one warmup, C++20 -O3")
    print(f"{'source':28} {'bytes':>7} {'build ms':>10} {'median ms':>10}")
    rng = random.Random(args.seed)
    with tempfile.TemporaryDirectory(prefix="sprint-solutions-") as folder:
        work = Path(folder)
        benchmark(work, array_sum(rng), [
            HERE / "array_sum_ref.cpp",
            ROOT / "examples/array_sum.sp",
            ROOT / "examples/array_sum_unchecked.sp",
        ], args)
        for generate in [t_primes, historian]:
            base = HERE / "solutions" / generate.__name__
            benchmark(work, generate(rng), [base.with_suffix(".cpp"), base.with_suffix(".sp")], args)


if __name__ == "__main__":
    main()
