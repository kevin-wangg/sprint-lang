//! Milestone 4 C++20 codegen: `stress` differential testing + shrinking,
//! `@memo` (dense flat array & hash-table caches), AoC parsing (`lines`, `blocks`,
//! `parse_int`, `trim`, `split`, `scan`), and `debug(...)`.

use std::fmt::Write;

use super::*;

impl Codegen {
    pub(super) fn emit_m4_headers(&mut self, f: &UsedFeatures) {
        if f.uses_stress || f.uses_debug {
            self.line("#include <sstream>");
        }
        if f.uses_stress {
            self.line("#include <cstddef>");
            self.line("#include <type_traits>");
        }
        if f.uses_stress || f.uses_aoc_parse {
            self.line("#include <utility>");
        }
    }

    pub(super) fn emit_m4_runtime(&mut self, f: &UsedFeatures) {
        if f.uses_debug {
            self.emit_debug_runtime(f.uses_char);
        }
        if f.uses_aoc_parse {
            self.emit_aoc_runtime(f.fast_in);
        }
        if f.uses_stress {
            self.emit_stress_runtime(f.contest.contains("hash"));
        }
    }

    fn emit_debug_runtime(&mut self, has_char: bool) {
        if has_char {
            self.out.push_str(
                r#"#ifndef SP_SUBMISSION
static inline void sp_dbg_val(std::ostringstream& os, uint32_t x) { os << '\'' << sp_char_string(x) << '\''; }
#endif
"#,
            );
        }
        self.out.push_str(
            r#"#ifndef SP_SUBMISSION
static inline void sp_dbg_val(std::ostringstream& os, int64_t x) { os << x; }
static inline void sp_dbg_val(std::ostringstream& os, uint64_t x) { os << x; }
static inline void sp_dbg_val(std::ostringstream& os, uint8_t x) { os << (x ? "true" : "false"); }
static inline void sp_dbg_val(std::ostringstream& os, bool b) { os << (b ? "true" : "false"); }
static inline void sp_dbg_val(std::ostringstream& os, double x) { os << x; }
static inline void sp_dbg_val(std::ostringstream& os, std::nullptr_t) { os << "null"; }
static inline void sp_dbg_val(std::ostringstream& os, const std::string& s) { os << '"' << s << '"'; }
static inline void sp_dbg_val(std::ostringstream& os, __int128 x) {
    if (x == 0) { os << '0'; return; }
    unsigned __int128 u = (unsigned __int128)x;
    if (x < 0) { os << '-'; u = 0 - u; }
    char t[44]; int n = 0;
    while (u) { t[n++] = (char)('0' + (int)(u % 10)); u /= 10; }
    while (n) os << t[--n];
}
template <class T> static inline void sp_dbg_val(std::ostringstream& os, const std::vector<T>& v) {
    os << '[';
    for (size_t i = 0; i < v.size(); ++i) { if (i) os << ", "; sp_dbg_val(os, v[i]); }
    os << ']';
}
template <class T> static inline void sp_dbg_val(std::ostringstream& os, const T* p) {
    if (!p) os << "null"; else os << (const void*)p;
}
#endif
"#,
        );
    }

    fn emit_aoc_runtime(&mut self, has_fast_in: bool) {
        let next_char = if has_fast_in {
            "sp_in.gc()"
        } else {
            "std::fgetc(stdin)"
        };
        let _ = write!(
            self.out,
            r#"static inline std::vector<std::string> sp_read_lines() {{
    std::vector<std::string> res;
    std::string cur;
    int c;
    while ((c = {next_char}) >= 0) {{
        if (c == '\n') {{
            if (!cur.empty() && cur.back() == '\r') cur.pop_back();
            res.push_back(std::move(cur));
            cur.clear();
        }} else {{
            cur.push_back((char)c);
        }}
    }}
    if (!cur.empty()) {{
        if (cur.back() == '\r') cur.pop_back();
        res.push_back(std::move(cur));
    }}
    return res;
}}
"#
        );
        self.out.push_str(
            r#"static inline std::vector<std::vector<std::string>> sp_read_blocks() {
    auto ls = sp_read_lines();
    std::vector<std::vector<std::string>> res;
    std::vector<std::string> cur;
    for (auto& l : ls) {
        if (l.empty()) {
            if (!cur.empty()) { res.push_back(std::move(cur)); cur.clear(); }
        } else {
            cur.push_back(std::move(l));
        }
    }
    if (!cur.empty()) res.push_back(std::move(cur));
    return res;
}
static inline std::string sp_trim(const std::string& s) {
    size_t l = 0, r = s.size();
    while (l < r && (unsigned char)s[l] <= ' ') ++l;
    while (r > l && (unsigned char)s[r - 1] <= ' ') --r;
    return s.substr(l, r - l);
}
static inline std::vector<std::string> sp_split_ws(const std::string& s) {
    std::vector<std::string> res;
    size_t i = 0, n = s.size();
    while (i < n) {
        while (i < n && (unsigned char)s[i] <= ' ') ++i;
        size_t j = i;
        while (j < n && (unsigned char)s[j] > ' ') ++j;
        if (j > i) res.push_back(s.substr(i, j - i));
        i = j;
    }
    return res;
}
static inline std::vector<std::string> sp_split_delim(const std::string& s, const std::string& d) {
    std::vector<std::string> res;
    if (d.empty()) { res.push_back(s); return res; }
    size_t pos = 0;
    while (true) {
        size_t f = s.find(d, pos);
        if (f == std::string::npos) { res.push_back(s.substr(pos)); break; }
        res.push_back(s.substr(pos, f - pos));
        pos = f + d.size();
    }
    return res;
}
static inline int64_t sp_parse_i64(const std::string& s) {
    size_t i = 0, n = s.size();
    while (i < n && (unsigned char)s[i] <= ' ') ++i;
    bool neg = false;
    if (i < n && (s[i] == '-' || s[i] == '+')) { neg = (s[i] == '-'); ++i; }
    if (i >= n || s[i] < '0' || s[i] > '9') sp_trap("parse_int: invalid integer");
    uint64_t x = 0;
    while (i < n && s[i] >= '0' && s[i] <= '9') { x = x * 10 + (uint64_t)(s[i] - '0'); ++i; }
    return neg ? (int64_t)(0 - x) : (int64_t)x;
}
static inline int64_t sp_scan_i64(const std::string& s, size_t& p) {
    bool neg = false;
    if (p < s.size() && (s[p] == '-' || s[p] == '+')) { neg = (s[p] == '-'); ++p; }
    if (p >= s.size() || s[p] < '0' || s[p] > '9') sp_trap("scan: expected int");
    uint64_t x = 0;
    while (p < s.size() && s[p] >= '0' && s[p] <= '9') { x = x * 10 + (uint64_t)(s[p] - '0'); ++p; }
    return neg ? (int64_t)(0 - x) : (int64_t)x;
}
static inline uint64_t sp_scan_u64(const std::string& s, size_t& p) {
    if (p >= s.size() || s[p] < '0' || s[p] > '9') sp_trap("scan: expected u64");
    uint64_t x = 0;
    while (p < s.size() && s[p] >= '0' && s[p] <= '9') { x = x * 10 + (uint64_t)(s[p] - '0'); ++p; }
    return x;
}
static inline __int128 sp_scan_i128(const std::string& s, size_t& p) {
    bool neg = false;
    if (p < s.size() && (s[p] == '-' || s[p] == '+')) { neg = (s[p] == '-'); ++p; }
    if (p >= s.size() || s[p] < '0' || s[p] > '9') sp_trap("scan: expected i128");
    unsigned __int128 x = 0;
    while (p < s.size() && s[p] >= '0' && s[p] <= '9') { x = x * 10 + (unsigned __int128)(s[p] - '0'); ++p; }
    return neg ? (__int128)(0 - x) : (__int128)x;
}
static inline std::string sp_scan_str(const std::string& s, size_t& p, const char* stop) {
    if (*stop == '\0') { std::string r = s.substr(p); p = s.size(); return r; }
    size_t f = s.find(stop, p);
    if (f == std::string::npos) sp_trap("scan: delimiter not found");
    std::string r = s.substr(p, f - p);
    p = f;
    return r;
}
static inline void sp_scan_lit(const std::string& s, size_t& p, const char* lit, size_t len) {
    if (p + len > s.size() || s.compare(p, len, lit, len) != 0) sp_trap("scan: literal mismatch");
    p += len;
}
"#,
        );
    }

    fn emit_stress_runtime(&mut self, has_hash: bool) {
        self.out.push_str(
            r#"#ifndef SP_SUBMISSION
struct SpAssertFail {
    std::string msg;
};
template <class T> static inline std::string sp_fmt_val(const T& x) {
    std::ostringstream os;
    if constexpr (std::is_same_v<T, bool> || std::is_same_v<T, uint8_t>) { os << (x ? "true" : "false"); }
    else if constexpr (std::is_same_v<T, std::string>) { os << '"' << x << '"'; }
    else if constexpr (std::is_same_v<T, __int128>) {
        if (x == 0) os << '0';
        else {
            unsigned __int128 u = (unsigned __int128)x;
            if (x < 0) { os << '-'; u = 0 - u; }
            char t[44]; int n = 0;
            while (u) { t[n++] = (char)('0' + (int)(u % 10)); u /= 10; }
            while (n) os << t[--n];
        }
    } else if constexpr (requires { x.begin(); x.end(); x.size(); }) {
        os << '[';
        bool first = true;
        for (const auto& e : x) { if (!first) os << ", "; first = false; os << sp_fmt_val(e); }
        os << ']';
    } else {
        os << x;
    }
    return os.str();
}
struct SpChoice {
    bool is_array = false;
    int64_t lo = 0, hi = 0;
    int64_t scalar = 0;
    size_t min_len = 0;
    int64_t len_link = -1; // index of preceding scalar choice that supplied this array's length, if any
    std::vector<int64_t> arr;
};
struct SpGen {
    uint64_t state = 0;
    bool replay = false;
    size_t cursor = 0;
    std::vector<SpChoice> tape;
    static inline uint64_t splitmix(uint64_t& s) {
        uint64_t z = (s += 0x9e3779b97f4a7c15ULL);
        z = (z ^ (z >> 30)) * 0xbf58476d1ce4e5b9ULL;
        z = (z ^ (z >> 27)) * 0x94d049bb133111ebULL;
        return z ^ (z >> 31);
    }
    void start_iter(uint64_t seed) {
        state = seed;
        replay = false;
        cursor = 0;
        tape.clear();
"#,
        );
        if has_hash {
            self.out.push_str("        sp_hash_seed = seed;\n");
        }
        self.out.push_str(
            r#"    }
    void start_replay(uint64_t seed, const std::vector<SpChoice>& t) {
        state = seed;
        replay = true;
        cursor = 0;
        tape = t;
"#,
        );
        if has_hash {
            self.out.push_str("        sp_hash_seed = seed;\n");
        }
        self.out.push_str(
            r#"    }
    inline int64_t draw_range(int64_t lo, int64_t hi) {
        if (lo > hi) sp_trap("empty random range");
        uint64_t span = (uint64_t)hi - (uint64_t)lo + 1ULL;
        uint64_t r = span == 0 ? splitmix(state) : (splitmix(state) % span);
        return (int64_t)((uint64_t)lo + r);
    }
    int64_t next_int(int64_t lo, int64_t hi) {
        if (lo > hi) sp_trap("empty random range");
        if (replay && cursor < tape.size() && !tape[cursor].is_array) {
            int64_t v = tape[cursor++].scalar;
            if (v < lo) v = lo;
            if (v > hi) v = hi;
            return v;
        }
        int64_t v = draw_range(lo, hi);
        if (!replay) tape.push_back(SpChoice{false, lo, hi, v, 0, -1, {}});
        return v;
    }
    std::vector<int64_t> next_array(int64_t n, int64_t lo, int64_t hi) {
        if (lo > hi) sp_trap("empty random range");
        if (replay && cursor < tape.size() && tape[cursor].is_array) {
            auto a = tape[cursor++].arr;
            if (n < 0) n = 0;
            if (a.size() > (size_t)n) a.resize((size_t)n);
            for (auto& e : a) {
                if (e < lo) e = lo;
                if (e > hi) e = hi;
            }
            return a;
        }
        if (n < 0) n = 0;
        std::vector<int64_t> a((size_t)n);
        for (int64_t i = 0; i < n; ++i) a[(size_t)i] = draw_range(lo, hi);
        if (!replay) {
            size_t min_l = (size_t)n;
            int64_t link = -1;
            if (!tape.empty() && !tape.back().is_array && tape.back().scalar == n && tape.back().lo <= n) {
                min_l = tape.back().lo > 0 ? (size_t)tape.back().lo : 0;
                link = (int64_t)tape.size() - 1;
            }
            tape.push_back(SpChoice{true, lo, hi, 0, min_l, link, a});
        }
        return a;
    }
} sp_gen;

template <class Body>
static void sp_run_stress(int64_t iters, Body&& body) {
#ifdef SP_SEED
    uint64_t base_seed = (uint64_t)(SP_SEED);
#else
    uint64_t base_seed = 0x517cc1b727220a95ULL;
#endif
    for (int64_t it = 0; it < iters; ++it) {
        uint64_t seed = base_seed + (uint64_t)it;
        sp_gen.start_iter(seed);
        try {
            body();
        } catch (const SpAssertFail& initial_fail) {
            std::vector<SpChoice> best = sp_gen.tape;
            std::string best_msg = initial_fail.msg;
            auto fails_with = [&](const std::vector<SpChoice>& cand, std::string& out_msg) -> bool {
                sp_gen.start_replay(seed, cand);
                try { body(); return false; }
                catch (const SpAssertFail& f) { out_msg = f.msg; return true; }
            };
            auto target_zero = [](int64_t lo, int64_t hi) -> int64_t {
                if (lo <= 0 && 0 <= hi) return 0;
                return (lo > 0) ? lo : hi;
            };
            auto shrink_val = [&](auto get_set, int64_t cur, int64_t lo, int64_t hi) {
                int64_t tgt = target_zero(lo, hi);
                if (cur == tgt) return;
                std::string m;
                if (get_set(tgt, m)) { best_msg = m; return; }
                int64_t good = tgt, bad = cur;
                for (int step = 0; step < 64; ++step) {
                    int64_t mid = good + (bad - good) / 2;
                    if (mid == good || mid == bad) break;
                    if (get_set(mid, m)) { bad = mid; best_msg = m; }
                    else { good = mid; }
                }
            };
            // Multi-pass shrinking: array length reduction (respecting min_len), then element/scalar minimization.
            for (int pass = 0; pass < 3; ++pass) {
                for (size_t ci = 0; ci < best.size(); ++ci) {
                    if (best[ci].is_array) {
                        size_t min_l = best[ci].min_len;
                        auto sync_len = [&](std::vector<SpChoice>& cand) {
                            if (cand[ci].len_link >= 0) {
                                cand[(size_t)cand[ci].len_link].scalar = (int64_t)cand[ci].arr.size();
                            }
                        };
                        for (size_t chunk = best[ci].arr.size() / 2; chunk >= 1; chunk /= 2) {
                            size_t pos = 0;
                            while (pos + chunk <= best[ci].arr.size() && best[ci].arr.size() >= min_l + chunk) {
                                auto cand = best;
                                cand[ci].arr.erase(cand[ci].arr.begin() + (ptrdiff_t)pos, cand[ci].arr.begin() + (ptrdiff_t)(pos + chunk));
                                sync_len(cand);
                                std::string m;
                                if (fails_with(cand, m)) { best = std::move(cand); best_msg = m; }
                                else { pos += chunk; }
                            }
                        }
                        if (min_l == 0 && !best[ci].arr.empty()) {
                            auto cand = best; cand[ci].arr.clear(); sync_len(cand);
                            std::string m;
                            if (fails_with(cand, m)) { best = std::move(cand); best_msg = m; }
                        }
                        // Shrink each element toward 0.
                        for (size_t ei = 0; ei < best[ci].arr.size(); ++ei) {
                            int64_t cur = best[ci].arr[ei];
                            shrink_val([&](int64_t v, std::string& m) {
                                auto cand = best; cand[ci].arr[ei] = v;
                                if (fails_with(cand, m)) { best = std::move(cand); return true; }
                                return false;
                            }, cur, best[ci].lo, best[ci].hi);
                        }
                    } else {
                        // Skip scalars linked to an array's length (already shrunk with the array).
                        bool is_linked = (ci + 1 < best.size() && best[ci + 1].is_array && best[ci + 1].len_link == (int64_t)ci);
                        if (is_linked) continue;
                        int64_t cur = best[ci].scalar;
                        shrink_val([&](int64_t v, std::string& m) {
                            auto cand = best; cand[ci].scalar = v;
                            if (fails_with(cand, m)) { best = std::move(cand); return true; }
                            return false;
                        }, cur, best[ci].lo, best[ci].hi);
                    }
                }
            }
            std::fprintf(stderr, "[stress] failure on iter %lld (seed=%llu)\n", (long long)it, (unsigned long long)seed);
            for (size_t ci = 0; ci < best.size(); ++ci) {
                if (best[ci].is_array) {
                    std::fprintf(stderr, "  input[%zu] = %s\n", ci, sp_fmt_val(best[ci].arr).c_str());
                } else {
                    std::fprintf(stderr, "  input[%zu] = %lld\n", ci, (long long)best[ci].scalar);
                }
            }
            std::fprintf(stderr, "  %s\n", best_msg.c_str());
            std::exit(1);
        }
    }
}
#endif
"#,
        );
    }

    pub(super) fn emit_memo_local_fn(&mut self, func: &TypedFn, memo: &TypedMemo) {
        let fname = mangle_ident(&func.name);
        let ret_cpp = self.cpp_type(&func.ret_type);
        let cache_name = format!("sp_memo_{}", fname);
        let vis_name = format!("sp_mvis_{}", fname);
        let clear_name = format!("sp_mclr_{}", fname);

        match memo {
            TypedMemo::Dense(dims) => {
                let mut dim_vars = Vec::with_capacity(dims.len());
                for (i, d) in dims.iter().enumerate() {
                    let dv = format!("sp_md{}_{}", i, fname);
                    let ds = self.emit_expr(d);
                    self.line(&format!("int64_t {} = {};", dv, ds));
                    dim_vars.push(dv);
                }
                let total_expr = format!("sp_total_{fname}");
                self.line(&format!("size_t {total_expr} = 1;"));
                for dv in &dim_vars {
                    self.line(&format!("if ({dv} < 0 || ({dv} && {total_expr} > PTRDIFF_MAX / sizeof({ret_cpp}) / (size_t){dv})) sp_trap(\"invalid @memo dimensions\");"));
                    self.line(&format!("{total_expr} *= (size_t){dv};"));
                }
                self.line(&format!(
                    "std::vector<{}> {}({});",
                    ret_cpp, cache_name, total_expr
                ));
                self.line(&format!(
                    "std::vector<uint8_t> {}({}, 0);",
                    vis_name, total_expr
                ));
                self.line(&format!(
                    "auto {} = [&]() {{ std::fill({}.begin(), {}.end(), (uint8_t)0); }};",
                    clear_name, vis_name, vis_name
                ));

                let mut params_s = String::from("auto&& sp_self");
                let mut arg_names = Vec::with_capacity(func.params.len());
                for (i, (pname, pty)) in func.params.iter().enumerate() {
                    let m = if pname == "_" {
                        format!("sp_unused_{}", i)
                    } else {
                        mangle_ident(pname)
                    };
                    let _ = write!(params_s, ", {} {}", self.cpp_type(pty), m);
                    arg_names.push(m);
                }
                self.line(&format!(
                    "auto {} = [&]({}) -> {} {{",
                    fname, params_s, ret_cpp
                ));
                self.indent += 1;
                // Compute flat index with bounds check.
                let mut idx_expr = String::from("0ULL");
                for (p, dv) in arg_names.iter().zip(dim_vars.iter()) {
                    if !func.unchecked {
                        self.line(&format!(
                            "if ((uint64_t){} >= (uint64_t){}) [[unlikely]] sp_trap(\"@memo index out of bounds\");",
                            p, dv
                        ));
                    }
                    idx_expr = format!("(({}) * (size_t){} + (size_t){})", idx_expr, dv, p);
                }
                self.line(&format!("size_t sp_mi = {};", idx_expr));
                self.line(&format!(
                    "if ({}[sp_mi]) return {}[sp_mi];",
                    vis_name, cache_name
                ));
                self.line(&format!("{} sp_mres = [&]() -> {} {{", ret_cpp, ret_cpp));
                self.indent += 1;
                for st in &func.body {
                    self.emit_stmt(st);
                }
                self.indent -= 1;
                self.line("}();");
                self.line(&format!("{}[sp_mi] = 1;", vis_name));
                self.line(&format!(
                    "return {}[sp_mi] = std::move(sp_mres);",
                    cache_name
                ));
                self.indent -= 1;
                self.line("};");
            }
            TypedMemo::Hash => {
                let key_types: Vec<String> = func
                    .params
                    .iter()
                    .map(|(_, ty)| self.cpp_type(ty))
                    .collect();
                let key_cpp = format!("std::tuple<{}>", key_types.join(", "));
                self.line(&format!(
                    "SpHashMap<{}, {}> {};",
                    key_cpp, ret_cpp, cache_name
                ));
                self.line(&format!(
                    "auto {} = [&]() {{ {}.clear(); }};",
                    clear_name, cache_name
                ));

                let mut params_s = String::from("auto&& sp_self");
                let mut arg_names = Vec::with_capacity(func.params.len());
                for (i, (pname, pty)) in func.params.iter().enumerate() {
                    let m = if pname == "_" {
                        format!("sp_unused_{}", i)
                    } else {
                        mangle_ident(pname)
                    };
                    let _ = write!(params_s, ", {} {}", self.cpp_type(pty), m);
                    arg_names.push(m);
                }
                self.line(&format!(
                    "auto {} = [&]({}) -> {} {{",
                    fname, params_s, ret_cpp
                ));
                self.indent += 1;
                self.line(&format!(
                    "auto sp_mk = std::make_tuple({});",
                    arg_names.join(", ")
                ));
                self.line(&format!(
                    "if (auto* sp_hit = {}.find_value(sp_mk)) return *sp_hit;",
                    cache_name
                ));
                self.line(&format!("{} sp_mres = [&]() -> {} {{", ret_cpp, ret_cpp));
                self.indent += 1;
                for st in &func.body {
                    self.emit_stmt(st);
                }
                self.indent -= 1;
                self.line("}();");
                self.line(&format!(
                    "return {}.get_or_insert(std::move(sp_mk), [&] {{ return std::move(sp_mres); }});",
                    cache_name
                ));
                self.indent -= 1;
                self.line("};");
            }
        }
    }

    pub(super) fn emit_stress_stmt(&mut self, iterations: &TypedExpr, body: &[TypedStmt]) {
        let iters = self.emit_expr(iterations);
        self.line("#ifndef SP_SUBMISSION");
        self.line(&format!("sp_run_stress({}, [&]() {{", iters));
        self.indent += 1;
        for st in body {
            self.emit_stmt(st);
        }
        self.indent -= 1;
        self.line("});");
        self.line("#endif");
    }

    pub(super) fn emit_assert_stmt(
        &mut self,
        cond: &TypedExpr,
        eq_pair: Option<&(TypedExpr, TypedExpr)>,
        in_stress: bool,
    ) {
        if in_stress {
            if let Some((lhs, rhs)) = eq_pair {
                let l = self.emit_expr(lhs);
                let r = self.emit_expr(rhs);
                self.line(&format!(
                    "{{ auto _al = {}; auto _ar = {}; if (!(_al == _ar)) throw SpAssertFail{{\"assert failed:\\n    lhs = \" + sp_fmt_val(_al) + \"\\n    rhs = \" + sp_fmt_val(_ar)}}; }}",
                    l, r
                ));
            } else {
                let c = self.emit_expr(cond);
                self.line(&format!(
                    "if (!({})) throw SpAssertFail{{\"assert condition failed\"}};",
                    c
                ));
            }
        } else if let Some((lhs, rhs)) = eq_pair {
            let l = self.emit_expr(lhs);
            let r = self.emit_expr(rhs);
            self.line(&format!(
                "{{ auto _al = {}; auto _ar = {}; if (!(_al == _ar)) [[unlikely]] sp_trap(\"assertion failed\"); }}",
                l, r
            ));
        } else {
            let c = self.emit_expr(cond);
            self.line(&format!(
                "if (!({})) [[unlikely]] sp_trap(\"assertion failed\");",
                c
            ));
        }
    }

    pub(super) fn emit_scan_expr(
        &mut self,
        input: &TypedExpr,
        literals: &[String],
        fields: &[Type],
        ret_ty: &Type,
    ) -> String {
        let inp = self.emit_expr(input);
        let mut s = format!(
            "[&]() -> {} {{ const std::string& _s = {}; size_t _p = 0; ",
            self.cpp_type(ret_ty),
            inp
        );
        let mut names = Vec::with_capacity(fields.len());
        for (i, fty) in fields.iter().enumerate() {
            if !literals[i].is_empty() {
                let _ = write!(
                    s,
                    "sp_scan_lit(_s, _p, {}, {}); ",
                    cpp_str_lit(&literals[i]),
                    literals[i].len()
                );
            }
            let vn = format!("_v{}", i);
            match fty {
                Type::Int => {
                    let _ = write!(s, "int64_t {} = sp_scan_i64(_s, _p); ", vn);
                }
                Type::U64 => {
                    let _ = write!(s, "uint64_t {} = sp_scan_u64(_s, _p); ", vn);
                }
                Type::I128 => {
                    let _ = write!(s, "__int128 {} = sp_scan_i128(_s, _p); ", vn);
                }
                Type::Float => {
                    let _ = write!(s, "double {} = sp_scan_float(_s, _p); ", vn);
                }
                Type::Str => {
                    let stop = &literals[i + 1];
                    let _ = write!(
                        s,
                        "std::string {} = sp_scan_str(_s, _p, {}); ",
                        vn,
                        cpp_str_lit(stop)
                    );
                }
                _ => unreachable!(),
            }
            names.push(vn);
        }
        let last_lit = &literals[fields.len()];
        if !last_lit.is_empty() {
            let _ = write!(
                s,
                "sp_scan_lit(_s, _p, {}, {}); ",
                cpp_str_lit(last_lit),
                last_lit.len()
            );
        }
        if names.len() == 1 {
            let _ = write!(s, "return {}; }}()", names[0]);
        } else {
            let _ = write!(s, "return std::make_tuple({}); }}()", names.join(", "));
        }
        s
    }

    pub(super) fn emit_debug_stmt(&mut self, items: &[(String, TypedExpr)]) {
        self.line("#ifndef SP_SUBMISSION");
        self.line("{");
        self.indent += 1;
        self.line("std::ostringstream _dos; _dos << \"[debug] \";");
        for (i, (label, expr)) in items.iter().enumerate() {
            if i > 0 {
                self.line("_dos << \", \";");
            }
            let val = self.emit_expr(expr);
            self.line(&format!(
                "_dos << {} << \" = \"; sp_dbg_val(_dos, {});",
                cpp_str_lit(label),
                val
            ));
        }
        self.line("_dos << '\\n'; std::fputs(_dos.str().c_str(), stderr);");
        self.indent -= 1;
        self.line("}");
        self.line("#endif");
    }
}
