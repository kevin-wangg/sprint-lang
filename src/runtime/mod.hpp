#include <tuple>
template<uint32_t M> struct SpMod {
    static_assert(M >= 2);
    static constexpr uint32_t modulus = M;
    static uint32_t reduce(uint64_t product) { return product % M; }
};
struct SpDynamicMod {
    uint32_t modulus;
    uint64_t reciprocal;
    explicit SpDynamicMod(int64_t m) {
        if (m < 2 || m > UINT32_MAX) sp_trap("invalid ModInt modulus");
        modulus = m;
        reciprocal = UINT64_MAX / modulus + 1;
    }
    uint32_t reduce(uint64_t product) const {
        // Barrett reduction. The approximate quotient is exact or one too high.
        uint64_t q = ((unsigned __int128)product * reciprocal) >> 64;
        uint64_t multiple = q * modulus;
        return product - multiple + (product < multiple ? modulus : 0);
    }
};
template<class Policy> struct SpResidue : private Policy {
    uint32_t x;
    using Policy::modulus;
    explicit SpResidue(int64_t value = 0) requires requires { Policy{}; }
        : Policy() { init(value); }
    SpResidue(int64_t value, int64_t m) : Policy(m) { init(value); }
    void init(int64_t a) {
        a %= modulus;
        x = a < 0 ? a + modulus : a;
    }
    int64_t value() const { return x; }
    int64_t mod() const { return modulus; }
    auto sp_hash_fields() const { return std::make_tuple(x, modulus); }
    bool operator==(const SpResidue& b) const { return x == b.x && modulus == b.modulus; }
    void check(const SpResidue& b) const {
        if (modulus != b.modulus) sp_trap("mismatched moduli");
    }
    SpResidue operator+(const SpResidue& b) const {
        check(b);
        auto r = *this;
        uint64_t y = uint64_t(x) + b.x;
        r.x = y >= modulus ? y - modulus : y;
        return r;
    }
    SpResidue operator-(const SpResidue& b) const {
        check(b);
        auto r = *this;
        r.x = x - b.x + (x < b.x ? modulus : 0);
        return r;
    }
    SpResidue operator*(const SpResidue& b) const {
        check(b);
        auto r = *this;
        r.x = this->reduce(uint64_t(x)*b.x);
        return r;
    }
    SpResidue pow(int64_t e) const {
        if (e < 0) sp_trap("negative modular exponent");
        auto a = *this, r = *this;
        r.x = 1;
        for (; e; e >>= 1) {
            if (e & 1) r = r*a;
            if (e > 1) a = a*a;
        }
        return r;
    }
    SpResidue inv() const {
        int64_t a = x, b = modulus, u = 1, v = 0;
        while (b) {
            int64_t q = a / b;
            int64_t rem = a % b;
            a = b; b = rem;
            int64_t next = u - q*v;
            u = v; v = next;
        }
        if (a != 1) sp_trap("modular inverse does not exist");
        auto r = *this;
        r.init(u);
        return r;
    }
    SpResidue operator/(const SpResidue& b) const { return *this * b.inv(); }
    SpResidue& operator+=(const SpResidue& b) { return *this = *this + b; }
    SpResidue& operator-=(const SpResidue& b) { return *this = *this - b; }
    SpResidue& operator*=(const SpResidue& b) { return *this = *this * b; }
    SpResidue& operator/=(const SpResidue& b) { return *this = *this / b; }
};
using SpModInt = SpResidue<SpDynamicMod>;
template<uint32_t M> using Spmod = SpResidue<SpMod<M>>;
