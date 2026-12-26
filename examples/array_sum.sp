// Milestone 1 benchmark: read n and an array of n 64-bit ints, print their sum.
n = read<int>();
a = read<int>(n);

fn sum_checked(v: [int]) -> int {
    ans = 0;
    for i in 0..v.len() {
        ans += v[i];
    }
    return ans;
}

println(sum_checked(a));
