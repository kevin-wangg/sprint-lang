// Same array-sum benchmark with @unchecked on the inner summation loop for SIMD auto-vectorization.
n = read<int>();
a = read<int>(n);

@unchecked
fn sum_fast(v: [int]) -> int {
    ans = 0;
    for i in 0..v.len() {
        ans += v[i];
    }
    return ans;
}

println(sum_fast(a));
