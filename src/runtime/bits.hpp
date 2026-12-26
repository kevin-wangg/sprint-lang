#include <bit>
static inline int64_t sp_popcount(uint64_t x) { return std::popcount(x); }
static inline int64_t sp_clz(uint64_t x) { return std::countl_zero(x); }
static inline int64_t sp_ctz(uint64_t x) { return std::countr_zero(x); }
