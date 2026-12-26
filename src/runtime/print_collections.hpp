#include <algorithm>
#include <array>
#include <string>
#include <tuple>
#include <type_traits>
#include <utility>
#include <vector>

// Forward declarations let one recursive template handle values before any
// concrete container overload has to be instantiated.
template<class K, class V> struct SpHashMap;
template<class K> struct SpHashSet;
template<class K, class V> struct SpOrderedMap;
template<class K> struct SpOrderedSet;
template<uint32_t M> struct SpMod;
template<class Policy> struct SpResidue;
struct Spbigint;
struct SpPos;

template<class T> struct sp_repr_vector : std::false_type {};
template<class T, class A> struct sp_repr_vector<std::vector<T, A>> : std::true_type {};
template<class T> struct sp_repr_array : std::false_type {};
template<class T, size_t N> struct sp_repr_array<std::array<T, N>> : std::true_type {};
template<class T> struct sp_repr_tuple : std::false_type {};
template<class... T> struct sp_repr_tuple<std::tuple<T...>> : std::true_type {};

template<class T> struct sp_repr_hash_map { static constexpr bool value = false; };
template<class K, class V> struct sp_repr_hash_map<SpHashMap<K, V>> {
    static constexpr bool value = true;
    using key_type = K;
};
template<class T> struct sp_repr_hash_set { static constexpr bool value = false; };
template<class K> struct sp_repr_hash_set<SpHashSet<K>> {
    static constexpr bool value = true;
    using key_type = K;
};
template<class T> struct sp_repr_ordered_map { static constexpr bool value = false; };
template<class K, class V> struct sp_repr_ordered_map<SpOrderedMap<K, V>> : std::true_type {};
template<class T> struct sp_repr_ordered_set { static constexpr bool value = false; };
template<class K> struct sp_repr_ordered_set<SpOrderedSet<K>> : std::true_type {};
template<class T> struct sp_repr_residue : std::false_type {};
template<class P> struct sp_repr_residue<SpResidue<P>> : std::true_type {};

static inline std::string sp_repr_i128(__int128 x) {
    if (x == 0) return "0";
    unsigned __int128 u = static_cast<unsigned __int128>(x);
    bool negative = x < 0;
    if (negative) u = 0 - u;
    char buf[44];
    int n = 0;
    do { buf[n++] = char('0' + int(u % 10)); u /= 10; } while (u);
    std::string out;
    if (negative) out.push_back('-');
    while (n) out.push_back(buf[--n]);
    return out;
}

static inline void sp_repr_quoted_string(std::string& out, const std::string& s) {
    out.push_back('"');
    for (unsigned char c : s) {
        switch (c) {
            case '\\': out += "\\\\"; break;
            case '"': out += "\\\""; break;
            case '\n': out += "\\n"; break;
            case '\r': out += "\\r"; break;
            case '\t': out += "\\t"; break;
            default:
                if (c < 0x20 || c == 0x7f) {
                    static constexpr char hex[] = "0123456789abcdef";
                    out += "\\u00";
                    out.push_back(hex[c >> 4]);
                    out.push_back(hex[c & 15]);
                } else {
                    out.push_back(static_cast<char>(c));
                }
        }
    }
    out.push_back('"');
}

static inline void sp_repr_quoted_char(std::string& out, uint32_t c) {
    out.push_back('\'');
    if (c == '\'') out += "\\'";
    else if (c == '\\') out += "\\\\";
    else if (c == '\n') out += "\\n";
    else if (c == '\r') out += "\\r";
    else if (c == '\t') out += "\\t";
    else if (c < 0x20 || c == 0x7f) {
        out += "\\u{";
        out += std::to_string(c);
        out.push_back('}');
    } else {
        char bytes[4];
        size_t n;
        if (c < 0x80) {
            bytes[0] = static_cast<char>(c);
            n = 1;
        } else if (c < 0x800) {
            bytes[0] = static_cast<char>(0xc0 | (c >> 6));
            bytes[1] = static_cast<char>(0x80 | (c & 63));
            n = 2;
        } else if (c < 0x10000) {
            bytes[0] = static_cast<char>(0xe0 | (c >> 12));
            bytes[1] = static_cast<char>(0x80 | ((c >> 6) & 63));
            bytes[2] = static_cast<char>(0x80 | (c & 63));
            n = 3;
        } else {
            bytes[0] = static_cast<char>(0xf0 | (c >> 18));
            bytes[1] = static_cast<char>(0x80 | ((c >> 12) & 63));
            bytes[2] = static_cast<char>(0x80 | ((c >> 6) & 63));
            bytes[3] = static_cast<char>(0x80 | (c & 63));
            n = 4;
        }
        out.append(bytes, n);
    }
    out.push_back('\'');
}

template<class T>
static inline void sp_repr_append(std::string& out, const T& x) {
    using U = std::remove_cv_t<T>;
    if constexpr (std::is_same_v<U, bool>) {
        out += x ? "true" : "false";
    } else if constexpr (std::is_same_v<U, int64_t> || std::is_same_v<U, uint64_t>) {
        out += std::to_string(x);
    } else if constexpr (std::is_same_v<U, uint8_t>) {
        out += x ? "true" : "false";
    } else if constexpr (std::is_same_v<U, uint32_t>) {
        sp_repr_quoted_char(out, x);
    } else if constexpr (std::is_same_v<U, double>) {
        out += sp_float_text(x);
    } else if constexpr (std::is_same_v<U, __int128>) {
        out += sp_repr_i128(x);
    } else if constexpr (std::is_same_v<U, std::string>) {
        sp_repr_quoted_string(out, x);
    } else if constexpr (std::is_same_v<U, std::nullptr_t>) {
        out += "null";
    } else if constexpr (std::is_same_v<U, Spbigint>) {
        out += x.str();
    } else if constexpr (sp_repr_residue<U>::value) {
        out += std::to_string(x.value());
    } else if constexpr (std::is_same_v<U, SpPos>) {
        out.push_back('(');
        out += std::to_string(x.r);
        out += ", ";
        out += std::to_string(x.c);
        out.push_back(')');
    } else if constexpr (sp_repr_vector<U>::value || sp_repr_array<U>::value) {
        out.push_back('[');
        bool first = true;
        for (const auto& item : x) {
            if (!first) out += ", ";
            first = false;
            sp_repr_append(out, item);
        }
        out.push_back(']');
    } else if constexpr (sp_repr_tuple<U>::value) {
        out.push_back('(');
        std::apply([&](const auto&... items) {
            [[maybe_unused]] std::string sep;
            ((out += sep, sp_repr_append(out, items), sep = ", "), ...);
        }, x);
        out.push_back(')');
    } else if constexpr (sp_repr_ordered_map<U>::value) {
        out.push_back('{');
        bool first = true;
        for (const auto& item : x) {
            if (!first) out += ", ";
            first = false;
            sp_repr_append(out, item.first);
            out += ": ";
            sp_repr_append(out, item.second);
        }
        out.push_back('}');
    } else if constexpr (sp_repr_ordered_set<U>::value) {
        out.push_back('{');
        bool first = true;
        for (const auto& item : x.items) {
            if (!first) out += ", ";
            first = false;
            sp_repr_append(out, item);
        }
        out.push_back('}');
    } else if constexpr (sp_repr_hash_map<U>::value) {
        using K = typename sp_repr_hash_map<U>::key_type;
        struct Entry { const K* key; std::string key_repr; std::string value_repr; };
        std::vector<Entry> entries;
        entries.reserve(x.used);
        for (const auto& slot : x.slots) {
            if (!slot) continue;
            std::string key, value;
            sp_repr_append(key, slot->first);
            sp_repr_append(value, slot->second);
            entries.push_back(Entry{&slot->first, std::move(key), std::move(value)});
        }
        if constexpr (sp_repr_residue<K>::value) {
            std::sort(entries.begin(), entries.end(), [](const Entry& a, const Entry& b) {
                return a.key->value() < b.key->value();
            });
        } else if constexpr (requires(const K& a, const K& b) { a < b; }) {
            std::sort(entries.begin(), entries.end(), [](const Entry& a, const Entry& b) {
                return *a.key < *b.key;
            });
        } else {
            std::sort(entries.begin(), entries.end(), [](const Entry& a, const Entry& b) {
                return a.key_repr < b.key_repr;
            });
        }
        out.push_back('{');
        for (size_t i = 0; i < entries.size(); ++i) {
            if (i) out += ", ";
            out += entries[i].key_repr;
            out += ": ";
            out += entries[i].value_repr;
        }
        out.push_back('}');
    } else if constexpr (sp_repr_hash_set<U>::value) {
        using K = typename sp_repr_hash_set<U>::key_type;
        struct Entry { const K* key; std::string key_repr; };
        std::vector<Entry> entries;
        entries.reserve(x.used);
        for (const auto& slot : x.slots) {
            if (!slot) continue;
            std::string key;
            sp_repr_append(key, slot->first);
            entries.push_back(Entry{&slot->first, std::move(key)});
        }
        if constexpr (sp_repr_residue<K>::value) {
            std::sort(entries.begin(), entries.end(), [](const Entry& a, const Entry& b) {
                return a.key->value() < b.key->value();
            });
        } else if constexpr (requires(const K& a, const K& b) { a < b; }) {
            std::sort(entries.begin(), entries.end(), [](const Entry& a, const Entry& b) {
                return *a.key < *b.key;
            });
        } else {
            std::sort(entries.begin(), entries.end(), [](const Entry& a, const Entry& b) {
                return a.key_repr < b.key_repr;
            });
        }
        out.push_back('{');
        for (size_t i = 0; i < entries.size(); ++i) {
            if (i) out += ", ";
            out += entries[i].key_repr;
        }
        out.push_back('}');
    } else {
        static_assert(!sizeof(U), "Sprint value cannot be printed");
    }
}

template<class T>
static inline std::string sp_repr(const T& x) {
    std::string out;
    sp_repr_append(out, x);
    return out;
}
