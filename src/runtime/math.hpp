#include <numeric>
static inline int64_t sp_narrow(__int128 x) {
    if (x < INT64_MIN || x > INT64_MAX) sp_trap("int overflow in math operation");
    return (int64_t)x;
}
static inline uint64_t sp_mag(int64_t x) { return x < 0 ? 0-uint64_t(x) : uint64_t(x); }
static inline int64_t sp_gcd(int64_t x, int64_t y) {
    return sp_narrow(std::gcd(sp_mag(x), sp_mag(y)));
}
static inline int64_t sp_lcm(int64_t x, int64_t y) {
    if (!x || !y) return 0;
    auto a = sp_mag(x), b = sp_mag(y);
    return sp_narrow((__int128)(a / std::gcd(a,b)) * b);
}
static inline int64_t sp_floor_div(int64_t a, int64_t b) {
    if (!b) sp_trap("floor_div by zero");
    auto q = (__int128)a / b;
    return sp_narrow(q - (((a < 0) != (b < 0)) && (__int128)a % b != 0));
}
static inline int64_t sp_ceil_div(int64_t a, int64_t b) {
    if (!b) sp_trap("ceil_div by zero");
    auto q = (__int128)a / b;
    return sp_narrow(q + (((a < 0) == (b < 0)) && (__int128)a % b != 0));
}
static inline int64_t sp_pow(int64_t a, int64_t e) {
    if (e < 0) sp_trap("negative integer exponent");
    int64_t r = 1;
    for (; e; e >>= 1) {
        if (e & 1) r = sp_narrow((__int128)r * a);
        if (e > 1) a = sp_narrow((__int128)a * a);
    }
    return r;
}
static inline int64_t sp_pow_mod(int64_t a, int64_t e, int64_t m) {
    if (m <= 0 || e < 0) sp_trap("invalid pow_mod arguments");
    a %= m;
    if (a < 0) a += m;
    int64_t r = 1 % m;
    for (; e; e >>= 1) {
        if (e & 1) r = (__int128)r * a % m;
        if (e > 1) a = (__int128)a * a % m;
    }
    return r;
}
