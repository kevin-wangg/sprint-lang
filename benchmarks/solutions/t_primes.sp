// Codeforces 230B. Exactly three divisors means a prime square.
limit = 1000000;
prime = [true; limit+1];
prime[0] = false;
prime[1] = false;
for i in 2..=isqrt(limit) {
    if prime[i] {
        j = i*i;
        while j <= limit {
            prime[j] = false;
            j += i;
        }
    }
}
n = read<int>();
for _ in 0..n {
    x = read<int>();
    r = isqrt(x);
    if r*r == x && prime[r] {
        println("YES");
    } else {
        println("NO");
    }
}
