#include <chrono>
#include <functional>
#include <tuple>
#include <optional>
#include <type_traits>
#include <utility>

// A full-width avalanche before masking keeps structured integer keys spread out.
static inline uint64_t sp_mix(uint64_t x) {
    x = (x ^ (x >> 30)) * 0xbf58476d1ce4e5b9ULL;
    x = (x ^ (x >> 27)) * 0x94d049bb133111ebULL;
    return x ^ (x >> 31);
}
static uint64_t sp_hash_seed = std::chrono::steady_clock::now().time_since_epoch().count();
template<class T> uint64_t sp_hash(const T& x, uint64_t seed) {
    if constexpr (requires { x.sp_hash_fields(); }) {
        return sp_hash(x.sp_hash_fields(), seed);
    } else if constexpr (requires { std::tuple_size<T>::value; }) {
        uint64_t h = seed;
        std::apply([&](const auto&... a) { ((h = sp_mix(h ^ sp_hash(a, seed))), ...); }, x);
        return h;
    } else if constexpr (requires { x.has_value(); *x; }) {
        return x ? sp_mix(sp_hash(*x, seed)) : sp_mix(seed);
    } else if constexpr (requires { x.begin(); x.end(); } && !requires { std::hash<T>{}(x); }) {
        uint64_t h = seed;
        for (const auto& e : x) h = sp_mix(h ^ sp_hash(e, seed));
        return h;
    } else if constexpr (std::is_same_v<T, __int128>) {
        return sp_mix(seed + uint64_t(x)) ^ sp_mix(uint64_t(x >> 64));
    } else {
        return sp_mix(seed + std::hash<T>{}(x));
    }
}
template<class K, class V> struct SpHashMap {
    using Slot = std::optional<std::pair<K,V>>;
    std::vector<Slot> slots;
    // Stress iterations can reseed future tables while an outer table is still alive.
    uint64_t seed = sp_hash_seed;
    size_t used = 0;
    int64_t len() const { return used; }
    bool empty() const { return used == 0; }
    void clear() { slots.clear(); used = 0; }
    size_t locate(const K& k) const {
        size_t mask = slots.size() - 1;
        size_t i = sp_hash(k, seed) & mask;
        while (slots[i] && slots[i]->first != k) i = (i+1) & mask;
        return i;
    }
    bool contains(const K& k) const { return used && slots[locate(k)].has_value(); }
    const V& operator[](const K& k) const {
        static const V missing{};
        const V* value = find_value(k);
        return value ? *value : missing;
    }
    const V& read_existing(const K& k) const {
        if (!used) sp_trap("missing map key");
        const auto& slot = slots[locate(k)];
        if (!slot) sp_trap("missing map key");
        return slot->second;
    }
    V get(const K& k, const V& fallback) const {
        if (!used) return fallback;
        const auto& slot = slots[locate(k)];
        return slot ? slot->second : fallback;
    }
    const V* find_value(const K& k) const {
        if (!used) return nullptr;
        const auto& slot = slots[locate(k)];
        return slot ? &slot->second : nullptr;
    }
    void rehash(size_t new_cap) {
        auto old = std::move(slots);
        slots.assign(new_cap, std::nullopt);
        const size_t mask = new_cap - 1;
        for (auto& slot : old) {
            if (slot) {
                size_t i = sp_hash(slot->first, seed) & mask;
                while (slots[i]) i = (i + 1) & mask;
                slots[i] = std::move(slot);
            }
        }
    }
    V& operator[](const K& k) {
        return get_or_insert(k, [] { return V{}; });
    }
    V& operator[](K&& k) {
        return get_or_insert(std::move(k), [] { return V{}; });
    }
    template<class KK, class F> V& get_or_insert(KK&& k, F init) {
        if (slots.empty()) slots.resize(8);
        else if ((used + 1) * 10 > slots.size() * 7) rehash(slots.size() * 2);
        size_t i = locate(k);
        if (!slots[i]) {
            slots[i].emplace(std::forward<KK>(k), init());
            ++used;
        }
        return slots[i]->second;
    }
    bool remove(const K& k) {
        if (!used) return false;
        size_t hole = locate(k);
        if (!slots[hole]) return false;
        // Shift displaced entries back across the hole, including wraparound.
        const size_t mask = slots.size()-1;
        for (size_t i = (hole+1)&mask; slots[i]; i = (i+1)&mask) {
            size_t home = sp_hash(slots[i]->first, seed) & mask;
            if (((hole-home)&mask) < ((i-home)&mask)) {
                slots[hole] = std::move(slots[i]);
                hole = i;
            }
        }
        slots[hole].reset();
        --used;
        return true;
    }
};
template<class K> struct SpHashSet : SpHashMap<K,bool> {
    bool insert(const K& k) {
        bool& b = (*this)[k];
        return !std::exchange(b, true);
    }
};
