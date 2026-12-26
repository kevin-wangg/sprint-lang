#include <cmath>
static int64_t sp_isqrt(int64_t n) {
    if (n < 0) sp_trap("isqrt of negative integer");
    int64_t r = std::sqrt((double)n);
    // Correct floating-point rounding immediately next to a perfect square.
    if ((__int128)r*r > n) --r;
    else if ((__int128)(r+1)*(r+1) <= n) ++r;
    return r;
}
