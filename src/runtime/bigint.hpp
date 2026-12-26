#include <algorithm>
#include <compare>
#include <string>
#include <utility>

// Little-endian base 10^9 limbs. Zero has no limbs and always has positive sign.
struct Spbigint {
    static constexpr uint64_t base = 1000000000;
    std::vector<uint32_t> digits;
    bool neg = false;
    explicit Spbigint(int64_t n = 0) : neg(n < 0) {
        uint64_t mag = neg ? 0 - uint64_t(n) : uint64_t(n);
        while (mag) { digits.push_back(mag % base); mag /= base; }
    }
    explicit Spbigint(const std::string& text) {
        neg = !text.empty() && text[0] == '-';
        size_t first = neg || (!text.empty() && text[0] == '+');
        if (first == text.size()) sp_trap("invalid bigint");
        for (size_t end = text.size(); end > first;) {
            size_t start = end-first > 9 ? end-9 : first;
            uint32_t d = 0;
            for (size_t i = start; i < end; ++i) {
                if (text[i] < '0' || text[i] > '9') sp_trap("invalid bigint");
                d = 10*d + (text[i]-'0');
            }
            digits.push_back(d);
            end = start;
        }
        trim();
    }
    void trim() {
        while (!digits.empty() && !digits.back()) digits.pop_back();
        if (digits.empty()) neg = false;
    }
    std::string str() const {
        if (digits.empty()) return "0";
        std::string s;
        s.reserve(digits.size() * 9 + (neg ? 1 : 0));
        if (neg) s.push_back('-');
        s += std::to_string(digits.back());
        for (size_t i = digits.size()-1; i; --i) {
            auto part = std::to_string(digits[i-1]);
            s.append(9-part.size(), '0');
            s += part;
        }
        return s;
    }
    int cmp_mag(const Spbigint& b) const {
        if (digits.size() != b.digits.size()) return digits.size() < b.digits.size() ? -1 : 1;
        for (size_t i = digits.size(); i; --i)
            if (digits[i-1] != b.digits[i-1]) return digits[i-1] < b.digits[i-1] ? -1 : 1;
        return 0;
    }
    bool operator==(const Spbigint&) const = default;
    auto operator<=>(const Spbigint& b) const {
        int cmp = neg != b.neg ? (neg ? -1 : 1) : (neg ? -1 : 1) * cmp_mag(b);
        return cmp <=> 0;
    }
    Spbigint operator-() const {
        auto r = *this;
        if (!digits.empty()) r.neg = !neg;
        return r;
    }
    Spbigint operator+(const Spbigint& b) const {
        if (cmp_mag(b) < 0) return b + *this;
        auto r = *this;
        int64_t carry = 0;
        for (size_t i = 0; i < digits.size(); ++i) {
            int64_t d = digits[i] + carry;
            if (i < b.digits.size()) d += (neg == b.neg ? 1 : -1) * int64_t(b.digits[i]);
            carry = d < 0 ? -1 : d >= int64_t(base) ? 1 : 0;
            r.digits[i] = d - carry*int64_t(base);
        }
        if (carry) r.digits.push_back(1);
        r.trim();
        return r;
    }
    Spbigint operator-(const Spbigint& b) const { return *this + (-b); }
    Spbigint operator*(const Spbigint& b) const {
        Spbigint r;
        r.neg = neg != b.neg;
        r.digits.resize(digits.size()+b.digits.size());
        for (size_t i = 0; i < digits.size(); ++i) {
            uint64_t carry = 0;
            for (size_t j = 0; j < b.digits.size(); ++j) {
                uint64_t d = uint64_t(digits[i])*b.digits[j] + r.digits[i+j] + carry;
                r.digits[i+j] = d % base;
                carry = d / base;
            }
            r.digits[i+b.digits.size()] = carry;
        }
        r.trim();
        return r;
    }
    std::pair<Spbigint,Spbigint> divmod(Spbigint b) const {
        if (b.digits.empty()) sp_trap("bigint division by zero");
        Spbigint q, r;
        q.neg = neg != b.neg;
        b.neg = false;
        q.digits.resize(digits.size());
        if (b.digits.size() == 1) {
            uint64_t rem = 0;
            for (size_t i = digits.size(); i; --i) {
                rem = rem*base + digits[i-1];
                q.digits[i-1] = rem / b.digits[0];
                rem %= b.digits[0];
            }
            r = Spbigint(rem);
        } else {
            auto mul_u32 = [](const std::vector<uint32_t>& a, uint32_t m, std::vector<uint32_t>& out) {
                out.clear();
                if (!m || a.empty()) return;
                uint64_t carry = 0;
                for (uint32_t d : a) {
                    uint64_t v = uint64_t(d) * m + carry;
                    out.push_back(uint32_t(v % base));
                    carry = v / base;
                }
                if (carry) out.push_back(uint32_t(carry));
            };
            auto cmp_digits = [](const std::vector<uint32_t>& a, const std::vector<uint32_t>& b) {
                if (a.size() != b.size()) return a.size() < b.size() ? -1 : 1;
                for (size_t k = a.size(); k; --k)
                    if (a[k-1] != b[k-1]) return a[k-1] < b[k-1] ? -1 : 1;
                return 0;
            };
            r.digits.reserve(b.digits.size() + 2);
            std::vector<uint32_t> prod;
            prod.reserve(b.digits.size() + 1);
            for (size_t i = digits.size(); i; --i) {
                r.digits.insert(r.digits.begin(), digits[i-1]);
                r.trim();
                if (cmp_digits(r.digits, b.digits) < 0) continue;
                uint32_t lo = 1, hi = base;
                while (lo+1 < hi) {
                    uint32_t mid = lo + (hi - lo) / 2;
                    mul_u32(b.digits, mid, prod);
                    if (cmp_digits(prod, r.digits) <= 0) lo = mid;
                    else hi = mid;
                }
                q.digits[i-1] = lo;
                mul_u32(b.digits, lo, prod);
                int64_t borrow = 0;
                for (size_t j = 0; j < r.digits.size(); ++j) {
                    int64_t d = int64_t(r.digits[j]) - (j < prod.size() ? int64_t(prod[j]) : 0) - borrow;
                    if (d < 0) { d += int64_t(base); borrow = 1; }
                    else borrow = 0;
                    r.digits[j] = uint32_t(d);
                }
                r.trim();
            }
        }
        r.neg = neg;
        q.trim(); r.trim();
        return {q,r};
    }
    Spbigint operator/(const Spbigint& b) const { return divmod(b).first; }
    Spbigint operator%(const Spbigint& b) const { return divmod(b).second; }
    Spbigint& operator+=(const Spbigint& b) { return *this = *this + b; }
    Spbigint& operator-=(const Spbigint& b) { return *this = *this - b; }
    Spbigint& operator*=(const Spbigint& b) { return *this = *this * b; }
    Spbigint& operator/=(const Spbigint& b) { return *this = *this / b; }
    Spbigint& operator%=(const Spbigint& b) { return *this = *this % b; }
};
