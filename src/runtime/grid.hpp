#include <tuple>
struct SpPos {
    int64_t r, c;
    bool operator==(const SpPos&) const = default;
    auto sp_hash_fields() const { return std::tie(r, c); }
};
