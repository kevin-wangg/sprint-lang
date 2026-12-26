#!/usr/bin/env python3
"""Time array-sum edits with and without precompiled headers, checking every build."""
import argparse
import os
from pathlib import Path
import statistics
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parents[1]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--runs", type=int, default=7, help="edits per configuration")
    parser.add_argument("--sprint", type=Path, default=ROOT / "target/release/sprint")
    args = parser.parse_args()
    if args.runs < 1:
        parser.error("--runs must be positive")
    compiler = args.sprint.resolve()
    if not compiler.is_file():
        parser.error(f"missing {compiler}, build with cargo build --release first")

    src = (ROOT / "examples/array_sum.sp").read_text()
    if src.count("ans = 0") != 1:
        raise ValueError("expected a single initial sum in examples/array_sum.sp")

    with tempfile.TemporaryDirectory(prefix="sprint-rebuild-") as work:
        source = Path(work) / "solution.sp"
        binary = Path(work) / ("sum.exe" if os.name == "nt" else "sum")
        env = dict(os.environ, SPRINT_CACHE_DIR=str(Path(work) / "cache"))

        def measure(edit, cache, expected_status=None):
            source.write_text(src.replace("ans = 0", f"ans = {edit}"))
            cmd = [compiler, "build", source, "-o", binary, "--stats"]
            if cache:
                cmd.append("--pch")
            start = time.perf_counter()
            result = subprocess.run(cmd, env=env, capture_output=True, text=True)
            elapsed = (time.perf_counter() - start) * 1000
            if result.returncode or "warning:" in result.stderr:
                raise RuntimeError(result.stderr)
            if expected_status and expected_status not in result.stderr:
                raise RuntimeError(f"expected {expected_status!r}, got {result.stderr!r}")
            out = subprocess.check_output([binary], input=b"4\n2 3 -8 12\n")
            if out.strip() != str(9 + edit).encode():
                raise RuntimeError(f"unexpected output {out!r} on edit {edit}")
            return elapsed, result.stderr

        _, info = measure(0, False)
        print(info.strip())
        cold, _ = measure(1, True, "pch: building")
        print(f"First build with --pch {cold:.1f} ms")
        samples = {False: [], True: []}
        for i in range(args.runs):
            for j, cached in enumerate([False, True] if i % 2 else [True, False]):
                duration, _ = measure(2 + 2*i + j, cached, "pch: hit" if cached else None)
                samples[cached].append(duration)
        for cached, values in samples.items():
            label = "Warm --pch" if cached else "No --pch"
            print(f"{label} median {statistics.median(values):.1f} ms "
                  f"(range {min(values):.1f}–{max(values):.1f} ms, n={len(values)})")


if __name__ == "__main__":
    main()
