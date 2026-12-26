#include <string>
static std::vector<uint32_t> sp_chars(const std::string& s) {
    std::vector<uint32_t> result;
    result.reserve(s.size());
    for (size_t i = 0; i < s.size();) {
        uint32_t x = (unsigned char)s[i++];
        if (x >= 128) {
            if (x < 0xc2 || x > 0xf4) sp_trap("invalid UTF-8");
            int n = x < 0xe0 ? 1 : x < 0xf0 ? 2 : 3;
            x &= 0x3f >> n;
            for (int j = 0; j < n; ++j) {
                if (i == s.size() || (s[i] & 0xc0) != 0x80) sp_trap("invalid UTF-8");
                x = (x << 6) | (s[i++] & 63);
            }
            if ((n == 2 && x < 0x800) || (n == 3 && x < 0x10000) ||
                (x >= 0xd800 && x <= 0xdfff) || x > 0x10ffff) sp_trap("invalid UTF-8");
        }
        result.push_back(x);
    }
    return result;
}
