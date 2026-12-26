#include <cmath>
#include "fast_input.hpp"
#include <vector>

int main() {
    Input input;
    constexpr int limit = 1000000;
    std::vector<unsigned char> prime(limit + 1, true);
    prime[0] = prime[1] = false;
    for (int i = 2; i*i <= limit; ++i)
        if (prime[i])
            for (int j = i*i; j <= limit; j += i)
                prime[j] = false;

    long long n;
    if (!input.read(n)) return 1;
    while (n--) {
        long long x;
        if (!input.read(x)) return 1;
        long long r = std::sqrt(x);
        std::puts(r*r == x && prime[r] ? "YES" : "NO");
    }
}
