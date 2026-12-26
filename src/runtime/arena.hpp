#include <type_traits>
#include <vector>
#if defined(__SANITIZE_ADDRESS__)
#define SP_ASAN 1
#elif defined(__has_feature)
#if __has_feature(address_sanitizer)
#define SP_ASAN 1
#endif
#endif
#ifdef SP_ASAN
#include <sanitizer/asan_interface.h>
#define SP_POISON(p, n) __asan_poison_memory_region((p), (n))
#define SP_UNPOISON(p, n) __asan_unpoison_memory_region((p), (n))
#else
#define SP_POISON(p, n) ((void)0)
#define SP_UNPOISON(p, n) ((void)0)
#endif
struct SpArena;
struct SpAllocator {
    SpArena* arena = nullptr;
    template<class T> T* alloc_one(T val) const;
    template<class T> T* alloc_array(int64_t n) const;
    template<class T> void free_array(T* p, int64_t) const {
        if (!arena) delete[] p;
    }
};
struct SpArena {
    static constexpr size_t DEFAULT_SLAB = 1 << 20;
    struct Slab {
        uint8_t* data;
        size_t capacity;
#if defined(SP_ASAN) || (!defined(NDEBUG) && !defined(SP_SUBMISSION))
        size_t used = 0;
#endif
    };
    struct Cleanup {
        void* data;
        size_t count;
        void (*destroy)(void*, size_t);
    };
    std::vector<Slab> slabs;
    std::vector<Cleanup> cleanups;
    size_t cur = 0, off = 0;
    SpArena() = default;
    SpArena(const SpArena&) = delete;
    SpArena& operator=(const SpArena&) = delete;
    SpArena(SpArena&& o) noexcept : cur(o.cur), off(o.off) {
        slabs.swap(o.slabs);
        cleanups.swap(o.cleanups);
        o.cur = o.off = 0;
    }
    SpArena& operator=(SpArena&& o) noexcept {
        if (this != &o) {
            destroy_objects();
            for (auto& s : slabs) {
                SP_UNPOISON(s.data, s.capacity);
                ::operator delete(s.data, std::align_val_t{64});
            }
            slabs.clear();
            slabs.swap(o.slabs);
            cleanups.swap(o.cleanups);
            cur = o.cur;
            off = o.off;
            o.cur = o.off = 0;
        }
        return *this;
    }
    ~SpArena() {
        destroy_objects();
        for (auto& s : slabs) {
            SP_UNPOISON(s.data, s.capacity);
            ::operator delete(s.data, std::align_val_t{64});
        }
    }
    static SpArena create() { return SpArena{}; }
    SpAllocator allocator() { return SpAllocator{this}; }
    void* alloc_bytes(size_t bytes, size_t align) {
        if (align < 8) align = 8;
        if (bytes == 0) bytes = 1;
        while (true) {
            if (cur == slabs.size()) {
                size_t cap = bytes > DEFAULT_SLAB ? bytes : DEFAULT_SLAB;
                auto* mem = static_cast<uint8_t*>(::operator new(cap, std::align_val_t{64}));
                SP_POISON(mem, cap);
                slabs.push_back({mem, cap});
            }
            auto& s = slabs[cur];
            size_t aligned = (off + align - 1) & ~(align - 1);
            if (aligned <= s.capacity && bytes <= s.capacity - aligned) {
                off = aligned + bytes;
#if defined(SP_ASAN) || (!defined(NDEBUG) && !defined(SP_SUBMISSION))
                s.used = off;
#endif
                SP_UNPOISON(s.data + aligned, bytes);
                return s.data + aligned;
            }
            ++cur;
            off = 0;
        }
    }
    // Plain nodes leave no cleanup entries. Objects owning memory drop in reverse order.
    template<class T> void track(T* p, size_t n) {
        if constexpr (!std::is_trivially_destructible_v<T>) {
            if (n) cleanups.push_back({p, n, [](void* data, size_t count) {
                auto* a = static_cast<T*>(data);
                while (count) a[--count].~T();
            }});
        }
    }
    template<class T> T* alloc_one(T val) {
        auto* p = new (alloc_bytes(sizeof(T), alignof(T))) T(std::move(val));
        track(p, 1);
        return p;
    }
    template<class T> T* alloc_array(int64_t n) {
        if (n < 0) sp_trap("negative arena array allocation");
        if ((uint64_t)n > PTRDIFF_MAX / sizeof(T)) sp_trap("arena allocation too large");
        T* p = new (alloc_bytes(size_t(n)*sizeof(T), alignof(T))) T[size_t(n)]{};
        track(p, n);
        return p;
    }
    void destroy_objects() {
        while (!cleanups.empty()) {
            auto entry = cleanups.back();
            cleanups.pop_back();
            entry.destroy(entry.data, entry.count);
        }
    }
    void reset() {
        destroy_objects();
#if defined(SP_ASAN) || (!defined(NDEBUG) && !defined(SP_SUBMISSION))
        for (size_t i = 0; i <= cur && i < slabs.size(); ++i) {
            auto& s = slabs[i];
            if (!s.used) continue;
#ifndef SP_ASAN
            std::memset(s.data, 0xDD, s.used);
#endif
            SP_POISON(s.data, s.used);
            s.used = 0;
        }
#endif
        cur = off = 0;
    }
};
template<class T> T* SpAllocator::alloc_one(T val) const {
    if (arena) return arena->alloc_one<T>(std::move(val));
    return new T(std::move(val));
}
template<class T> T* SpAllocator::alloc_array(int64_t n) const {
    if (n < 0) sp_trap("negative array allocation");
    if ((uint64_t)n > PTRDIFF_MAX / sizeof(T)) sp_trap("array allocation too large");
    if (arena) return arena->alloc_array<T>(n);
    return new T[size_t(n)]{};
}
