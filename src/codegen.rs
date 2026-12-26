mod contest;
mod m4;
use std::collections::HashMap;
use std::fmt::Write;

use crate::ast::{AssignOp, BinaryOp, Mode, UnaryOp};
use crate::format::FormatPart;
use crate::sema::*;

pub fn emit_cpp(prog: &TypedProgram) -> String {
    let mut g = Codegen {
        out: String::with_capacity(4096),
        indent: 0,
        tmp_id: 0,
        deep_var_scopes: Vec::new(),
    };
    g.emit_program(prog);
    g.out
}

struct Codegen {
    out: String,
    indent: usize,
    tmp_id: usize,
    deep_var_scopes: Vec<HashMap<String, String>>,
}

struct DeepLowerer {
    fields: Vec<(String, String)>,
    cases: Vec<(usize, String)>,
    next_pc: usize,
    next_field: usize,
    ret_type: Type,
    modes: Vec<Mode>,
}

impl DeepLowerer {
    fn new(ret_type: Type, modes: Vec<Mode>) -> Self {
        Self {
            fields: Vec::new(),
            cases: Vec::new(),
            next_pc: 0,
            next_field: 0,
            ret_type,
            modes,
        }
    }

    fn alloc_pc(&mut self) -> usize {
        let id = self.next_pc;
        self.next_pc += 1;
        id
    }

    fn alloc_field(&mut self, cpp_ty: String, prefix: &str) -> String {
        let name = format!("{}{}", prefix, self.next_field);
        self.next_field += 1;
        self.fields.push((cpp_ty, name.clone()));
        name
    }
}

impl Codegen {
    fn next_tmp(&mut self) -> usize {
        let id = self.tmp_id;
        self.tmp_id += 1;
        id
    }

    fn line(&mut self, s: &str) {
        for _ in 0..self.indent {
            self.out.push_str("    ");
        }
        self.out.push_str(s);
        self.out.push('\n');
    }

    fn lookup_deep_var(&self, name: &str) -> Option<&str> {
        for scope in self.deep_var_scopes.iter().rev() {
            if let Some(mapped) = scope.get(name) {
                return Some(mapped.as_str());
            }
        }
        None
    }

    fn emit_program(&mut self, prog: &TypedProgram) {
        let f = &prog.features;

        // 1. Minimal tree-shaken headers (never <bits/stdc++.h> or <iostream>).
        self.line("#include <cstdint>");
        let float_text = f.format_float
            || (f.uses_collection_print && f.io_float)
            || (f.fast_out && f.io_float);
        let parse_float = f.parse_float || (f.fast_in && f.io_float);
        let needs_trap = f.float_cast
            || parse_float
            || !f.contest.is_empty()
            || f.chk_add_i64
            || f.chk_sub_i64
            || f.chk_mul_i64
            || f.chk_div_i64
            || f.chk_mod_i64
            || f.chk_neg_i64
            || f.chk_div_u64
            || f.chk_mod_u64
            || f.chk_add_i128
            || f.chk_sub_i128
            || f.chk_mul_i128
            || f.chk_div_i128
            || f.chk_mod_i128
            || f.chk_neg_i128
            || f.chk_size
            || f.chk_idx
            || f.chk_idx_end
            || f.chk_nonempty
            || f.chk_shift
            || f.uses_dense_memo
            || f.chk_unwrap
            || f.uses_arena
            || f.uses_allocator
            || f.uses_stress
            || f.uses_assert
            || f.uses_char
            || f.io_char
            || f.uses_aoc_parse;
        if float_text {
            self.line("#include <charconv>");
        }
        if float_text || f.float_cast || f.float_math {
            self.line("#include <cmath>");
        }
        if f.format_float || f.fast_in || f.fast_out || needs_trap || f.uses_debug {
            self.line("#include <cstdio>");
        }
        if needs_trap || f.uses_vec || f.uses_arena || f.uses_allocator || f.uses_char {
            self.line("#include <cstdlib>");
        }
        if f.uses_vec
            || f.uses_deep
            || f.uses_arena
            || f.uses_stress
            || f.uses_aoc_parse
            || !f.contest.is_empty()
        {
            self.line("#include <vector>");
        }
        if f.uses_deep {
            self.line("#include <deque>");
        }
        if f.uses_fixed_array {
            self.line("#include <array>");
        }
        if f.uses_optional {
            self.line("#include <optional>");
        }
        if f.uses_str || f.uses_char || f.uses_stress || f.uses_aoc_parse || f.uses_debug {
            self.line("#include <string>");
        }
        if f.uses_tuple || f.contest.contains("hash") {
            self.line("#include <tuple>");
        }
        if f.uses_minmax || f.uses_dense_memo {
            self.line("#include <algorithm>");
        }
        if f.uses_fn {
            self.line("#include <functional>");
        }
        let has_drop = prog.structs.iter().any(|s| s.drop_fn.is_some());
        if f.uses_arena || f.uses_allocator || f.fast_out {
            self.line("#include <cstring>");
        }
        if f.uses_arena || f.uses_allocator {
            self.line("#include <new>");
        }
        let needs_element = f.unchecked_idx || f.chk_idx || f.chk_idx_end || f.chk_nonempty;
        if needs_element {
            self.line("#include <type_traits>");
        }
        if f.uses_arena
            || f.uses_allocator
            || has_drop
            || needs_element
            || f.uses_vec
            || f.uses_str
            || f.uses_tuple
            || !f.contest.is_empty()
        {
            self.line("#include <utility>");
        }
        self.emit_m4_headers(f);
        if f.fast_in {
            self.line("#if defined(__unix__) || defined(__APPLE__)");
            self.line("#include <cerrno>");
            self.line("#include <unistd.h>");
            self.line("#endif");
        }
        self.out.push('\n');

        // 2. Tree-shaken runtime helpers.
        if needs_trap {
            self.line("[[noreturn]] static inline void sp_trap(const char* m) { std::fputs(m, stderr); std::fputc('\\n', stderr); std::abort(); }");
        }
        if parse_float {
            self.out.push_str(include_str!("runtime/parse_float.hpp"));
        }
        if float_text {
            self.out.push_str(include_str!("runtime/float.hpp"));
        }
        if f.uses_char {
            self.line(r#"static inline uint32_t sp_char_checked(__int128 x) { if (x < 0 || x > 0x10ffff || (x >= 0xd800 && x <= 0xdfff)) [[unlikely]] sp_trap("invalid char code point"); return (uint32_t)x; }"#);
            self.line(r#"static inline std::string sp_char_string(uint32_t x) { x = sp_char_checked((__int128)x); char b[4]; size_t n; if (x < 0x80) { b[0] = (char)x; n = 1; } else if (x < 0x800) { b[0] = (char)(0xc0 | (x >> 6)); b[1] = (char)(0x80 | (x & 63)); n = 2; } else if (x < 0x10000) { b[0] = (char)(0xe0 | (x >> 12)); b[1] = (char)(0x80 | ((x >> 6) & 63)); b[2] = (char)(0x80 | (x & 63)); n = 3; } else { b[0] = (char)(0xf0 | (x >> 18)); b[1] = (char)(0x80 | ((x >> 12) & 63)); b[2] = (char)(0x80 | ((x >> 6) & 63)); b[3] = (char)(0x80 | (x & 63)); n = 4; } return std::string(b, n); }"#);
        }
        if f.format {
            self.out.push_str(include_str!("runtime/format.hpp"));
        }
        if f.format && f.uses_char {
            self.line("static inline void sp_fmt_char(std::string& out, uint32_t c, const SpFmt& spec) { spec.text(out, sp_char_string(c)); }");
        }
        if f.format_float {
            self.out.push_str(include_str!("runtime/format_float.hpp"));
        }
        if f.float_cast {
            self.line(r#"template<class T> static inline T sp_float_cast(double x, double lo, double hi) { x = std::trunc(x); if (!(x >= lo && x < hi)) [[unlikely]] sp_trap("float cast out of range"); return static_cast<T>(x); }"#);
        }
        if f.chk_shift {
            self.line("static inline int sp_shift(__int128 n, int width) { if (n < 0 || n >= width) [[unlikely]] sp_trap(\"shift count out of bounds\"); return (int)n; }");
        }
        if f.chk_add_i64 {
            self.line("static inline int64_t sp_add64(int64_t a, int64_t b) { int64_t r; if (__builtin_add_overflow(a, b, &r)) [[unlikely]] sp_trap(\"int overflow on +\"); return r; }");
        }
        if f.chk_sub_i64 {
            self.line("static inline int64_t sp_sub64(int64_t a, int64_t b) { int64_t r; if (__builtin_sub_overflow(a, b, &r)) [[unlikely]] sp_trap(\"int overflow on -\"); return r; }");
        }
        if f.chk_mul_i64 {
            self.line("static inline int64_t sp_mul64(int64_t a, int64_t b) { int64_t r; if (__builtin_mul_overflow(a, b, &r)) [[unlikely]] sp_trap(\"int overflow on *\"); return r; }");
        }
        if f.chk_div_i64 {
            self.line("static inline int64_t sp_div64(int64_t a, int64_t b) { if (b == 0 || (a == INT64_MIN && b == -1)) [[unlikely]] sp_trap(\"int division error\"); return a / b; }");
        }
        if f.chk_mod_i64 {
            self.line("static inline int64_t sp_mod64(int64_t a, int64_t b) { if (b == 0 || (a == INT64_MIN && b == -1)) [[unlikely]] sp_trap(\"int modulo error\"); return a % b; }");
        }
        if f.chk_neg_i64 {
            self.line("static inline int64_t sp_neg64(int64_t a) { if (a == INT64_MIN) [[unlikely]] sp_trap(\"int overflow on unary -\"); return -a; }");
        }
        if f.chk_div_u64 {
            self.line("static inline uint64_t sp_divu64(uint64_t a, uint64_t b) { if (b == 0) [[unlikely]] sp_trap(\"u64 division by zero\"); return a / b; }");
        }
        if f.chk_mod_u64 {
            self.line("static inline uint64_t sp_modu64(uint64_t a, uint64_t b) { if (b == 0) [[unlikely]] sp_trap(\"u64 modulo by zero\"); return a % b; }");
        }
        if f.chk_add_i128 {
            self.line("static inline __int128 sp_add128(__int128 a, __int128 b) { __int128 r; if (__builtin_add_overflow(a, b, &r)) [[unlikely]] sp_trap(\"i128 overflow on +\"); return r; }");
        }
        if f.chk_sub_i128 {
            self.line("static inline __int128 sp_sub128(__int128 a, __int128 b) { __int128 r; if (__builtin_sub_overflow(a, b, &r)) [[unlikely]] sp_trap(\"i128 overflow on -\"); return r; }");
        }
        if f.chk_mul_i128 {
            self.line("static inline __int128 sp_mul128(__int128 a, __int128 b) { __int128 r; if (__builtin_mul_overflow(a, b, &r)) [[unlikely]] sp_trap(\"i128 overflow on *\"); return r; }");
        }
        if f.chk_div_i128 {
            self.line("static inline __int128 sp_div128(__int128 a, __int128 b) { if (b == 0 || (a == (-(__int128)1 << 127) && b == -1)) [[unlikely]] sp_trap(\"i128 division error\"); return a / b; }");
        }
        if f.chk_mod_i128 {
            self.line("static inline __int128 sp_mod128(__int128 a, __int128 b) { if (b == 0 || (a == (-(__int128)1 << 127) && b == -1)) [[unlikely]] sp_trap(\"i128 modulo error\"); return a % b; }");
        }
        if f.chk_neg_i128 {
            self.line("static inline __int128 sp_neg128(__int128 a) { if (a == (-(__int128)1 << 127)) [[unlikely]] sp_trap(\"i128 overflow on unary -\"); return -a; }");
        }
        if f.chk_size {
            self.line(r#"static inline size_t sp_size(int64_t n) { if (n < 0) [[unlikely]] sp_trap("negative array length"); return (size_t)n; }"#);
        }
        if needs_element {
            // Preserve references into named containers, but move elements out
            // of temporaries so a range-for cannot outlive its backing storage.
            self.out.push_str(
                r#"template<class V> static inline decltype(auto) sp_element(V&& v, std::size_t i) {
    if constexpr (std::is_lvalue_reference_v<V>) return v[i];
    else return typename V::value_type(std::move(v[i]));
}
"#,
            );
        }
        if f.unchecked_idx {
            self.line("template<class V> static inline decltype(auto) sp_element_end(V&& v, std::size_t k) { return sp_element(std::forward<V>(v), v.size() - k); }");
        }
        if f.chk_idx {
            self.line(r#"template<class V> static inline decltype(auto) sp_at(V&& v, int64_t i) { if ((uint64_t)i >= v.size()) [[unlikely]] sp_trap("index out of bounds"); return sp_element(std::forward<V>(v), (size_t)i); }"#);
        }
        if f.chk_idx_end {
            self.line(r#"template<class V> static inline decltype(auto) sp_at_end(V&& v, int64_t k) { if (k < 1 || (uint64_t)k > v.size()) [[unlikely]] sp_trap("end-relative index out of bounds"); return sp_element(std::forward<V>(v), v.size() - (size_t)k); }"#);
        }
        if f.chk_nonempty {
            self.line(r#"template<class V> static inline auto sp_pop(V&& v) { if (v.empty()) [[unlikely]] sp_trap("pop on empty array"); auto x = std::move(v.back()); v.pop_back(); return x; }"#);
            self.line(r#"template<class V> static inline decltype(auto) sp_last(V&& v) { if (v.empty()) [[unlikely]] sp_trap("last on empty array"); return sp_element(std::forward<V>(v), v.size() - 1); }"#);
        }
        if f.chk_unwrap {
            self.line("template <class T> static inline T* sp_unwrap_ptr(T* p) { if (!p) [[unlikely]] sp_trap(\"unwrap on null pointer\"); return p; }");
            if f.uses_optional {
                self.line("template <class T> static inline T sp_unwrap_opt(const std::optional<T>& o) { if (!o.has_value()) [[unlikely]] sp_trap(\"unwrap on null\"); return *o; }");
            }
        }
        if f.chk_size {
            self.line("template <class F> static inline auto sp_repeat(size_t n, F&& fn) { using T = decltype(fn()); std::vector<T> v; v.reserve(n); for (size_t i = 0; i < n; ++i) v.push_back(fn()); return v; }");
        }
        if f.uses_fixed_array {
            self.line("template <class T, std::size_t N> static inline std::array<T, N> sp_fill_array(const T& v) { std::array<T, N> a; a.fill(v); return a; }");
        }
        if f.uses_arena || f.uses_allocator {
            self.emit_arena_allocator();
        }
        self.emit_contest(f);
        if f.uses_collection_print {
            self.out.push_str(include_str!("runtime/print_collections.hpp"));
        }
        if f.uses_stress {
            // The isolated temporary lives through the enclosing call.
            self.line("template<class T> static inline T& sp_stress_ref(T&& x) { return x; }");
        }
        if f.fast_in {
            self.emit_fast_in(f);
        }
        if f.fast_out {
            self.emit_fast_out(f);
        }
        self.emit_m4_runtime(f);
        self.out.push('\n');

        // 3. User struct forward declarations (enables self-referential `*Node?` and drop decls).
        for st in &prog.structs {
            self.line(&format!("struct {};", st.cpp_name));
            if let Some(ref df) = st.drop_fn {
                self.line(&format!(
                    "static void {}({}* self);",
                    mangle_ident(df),
                    st.cpp_name
                ));
            }
        }
        if !prog.structs.is_empty() {
            self.out.push('\n');
        }

        // 4. User struct definitions.
        let emit_hash_support = f.contest.contains("hash");
        for st in &prog.structs {
            self.emit_struct_def(st, emit_hash_support);
        }

        // 5. Forward declarations for user functions.
        for func in &prog.functions {
            let sig = self.fn_signature(func);
            self.line(&format!("{};", sig));
        }
        if !prog.functions.is_empty() {
            self.out.push('\n');
        }

        // 6. Function definitions.
        for func in &prog.functions {
            let sig = self.fn_signature(func);
            self.line(&format!("{} {{", sig));
            self.indent += 1;
            self.emit_function_body(func);
            self.indent -= 1;
            self.line("}\n");
        }

        // 7. Entry point (`main`).
        let has_stress = prog
            .main_stmts
            .iter()
            .any(|s| matches!(s, TypedStmt::StressBlock { .. }));
        let has_normal = prog
            .main_stmts
            .iter()
            .any(|s| !matches!(s, TypedStmt::StressBlock { .. }));

        self.line("int main() {");
        self.indent += 1;
        if has_stress && has_normal {
            self.line("#ifdef SP_STRESS");
            for stmt in &prog.main_stmts {
                if matches!(
                    stmt,
                    TypedStmt::StressBlock { .. }
                        | TypedStmt::LocalFn(_)
                        | TypedStmt::VarDecl { .. }
                        | TypedStmt::TupleDecl { .. }
                ) {
                    self.emit_stmt(stmt);
                }
            }
            self.line("#else");
            for stmt in &prog.main_stmts {
                if !matches!(stmt, TypedStmt::StressBlock { .. }) {
                    self.emit_stmt(stmt);
                }
            }
            self.line("#endif");
        } else {
            for stmt in &prog.main_stmts {
                self.emit_stmt(stmt);
            }
        }
        if f.fast_out {
            self.line("sp_out.flush();");
        }
        self.line("return 0;");
        self.indent -= 1;
        self.line("}");
    }

    fn emit_arena_allocator(&mut self) {
        self.out.push_str(include_str!("runtime/arena.hpp"));
    }

    fn emit_struct_def(&mut self, st: &TypedStruct, emit_hash_support: bool) {
        self.line(&format!("struct {} {{", st.cpp_name));
        self.indent += 1;
        for (fname, fty) in &st.fields {
            self.line(&format!(
                "{} {}{{}};",
                self.cpp_type(fty),
                mangle_ident(fname)
            ));
        }
        if let Some(ref df) = st.drop_fn {
            self.line("bool sp_owns = true;");
            self.line(&format!("{}() = default;", st.cpp_name));
            if !st.fields.is_empty() {
                let params: Vec<String> = st
                    .fields
                    .iter()
                    .enumerate()
                    .map(|(i, (_, ty))| format!("{} _a{}", self.cpp_type(ty), i))
                    .collect();
                let inits: Vec<String> = st
                    .fields
                    .iter()
                    .enumerate()
                    .map(|(i, (fname, _))| format!("{}(std::move(_a{}))", mangle_ident(fname), i))
                    .collect();
                self.line(&format!(
                    "{}({}) : {} {{}}",
                    st.cpp_name,
                    params.join(", "),
                    inits.join(", ")
                ));
            }
            self.line(&format!(
                "{}(const {}&) = delete;",
                st.cpp_name, st.cpp_name
            ));
            self.line(&format!(
                "{}& operator=(const {}&) = delete;",
                st.cpp_name, st.cpp_name
            ));
            // Move constructor: transfer fields and zero pointers/ints on moved-from object.
            self.line(&format!("{}({}&& o) noexcept {{", st.cpp_name, st.cpp_name));
            self.indent += 1;
            self.line("sp_owns = std::exchange(o.sp_owns, false);");
            for (fname, fty) in &st.fields {
                let f = mangle_ident(fname);
                self.line(&format!("{} = std::move(o.{});", f, f));
                if matches!(fty, Type::Ptr(_)) || fty.is_ptr_optional() {
                    self.line(&format!("o.{} = nullptr;", f));
                } else if fty.is_int() {
                    self.line(&format!("o.{} = 0;", f));
                }
            }
            self.indent -= 1;
            self.line("}");
            self.line(&format!(
                "{}& operator=({}&& o) noexcept {{",
                st.cpp_name, st.cpp_name
            ));
            self.indent += 1;
            self.line("if (this != &o) {");
            self.indent += 1;
            self.line(&format!("if (sp_owns) {}(this);", mangle_ident(df)));
            self.line("sp_owns = std::exchange(o.sp_owns, false);");
            for (fname, fty) in &st.fields {
                let f = mangle_ident(fname);
                self.line(&format!("{} = std::move(o.{});", f, f));
                if matches!(fty, Type::Ptr(_)) || fty.is_ptr_optional() {
                    self.line(&format!("o.{} = nullptr;", f));
                } else if fty.is_int() {
                    self.line(&format!("o.{} = 0;", f));
                }
            }
            self.indent -= 1;
            self.line("}");
            self.line("return *this;");
            self.indent -= 1;
            self.line("}");
            self.line(&format!(
                "~{}() {{ if (sp_owns) {}(this); }}",
                st.cpp_name,
                mangle_ident(df)
            ));
        }
        if emit_hash_support {
            let names: Vec<String> = st.fields.iter().map(|(f, _)| mangle_ident(f)).collect();
            self.line(&format!(
                "auto sp_hash_fields() const {{ return std::tie({}); }}",
                names.join(", ")
            ));
            self.line(&format!(
                "bool operator==(const {}&) const = default;",
                st.cpp_name
            ));
        }
        self.indent -= 1;
        self.line("};\n");
    }

    fn emit_fast_in(&mut self, f: &UsedFeatures) {
        // Unlike fread, read returns a short block when a pipe or terminal has
        // only part of a buffer available. Keep the rest for subsequent tokens.
        self.out.push_str(
            r#"struct SpIn {
#if defined(__unix__) || defined(__APPLE__)
    unsigned char buf[1 << 16];
    size_t pos = 0, len = 0;
    inline int gc() {
        if (pos == len) {
            ssize_t n;
            do { n = ::read(STDIN_FILENO, buf, sizeof buf); } while (n < 0 && errno == EINTR);
            pos = 0;
            len = n > 0 ? (size_t)n : 0;
            if (!len) return EOF;
        }
        return buf[pos++];
    }
    inline void put_back(int) { --pos; }
#else
    inline int gc() { return std::getc(stdin); }
    inline void put_back(int c) { std::ungetc(c, stdin); }
#endif
    inline int64_t read_i64() {
        int c = gc();
        while (c <= ' ' && c >= 0) c = gc();
        bool neg = false;
        if (c == '-') { neg = true; c = gc(); }
        uint64_t x = 0;
        while (c >= '0' && c <= '9') { x = x * 10 + (uint64_t)(c - '0'); c = gc(); }
        return neg ? (int64_t)(-x) : (int64_t)x;
    }
"#,
        );
        if f.io_u64 {
            self.out.push_str(
                r#"    inline uint64_t read_u64() {
        int c = gc();
        while (c <= ' ' && c >= 0) c = gc();
        uint64_t x = 0;
        while (c >= '0' && c <= '9') { x = x * 10 + (uint64_t)(c - '0'); c = gc(); }
        return x;
    }
"#,
            );
        }
        if f.io_i128 {
            self.out.push_str(
                r#"    inline __int128 read_i128() {
        int c = gc();
        while (c <= ' ' && c >= 0) c = gc();
        bool neg = false;
        if (c == '-') { neg = true; c = gc(); }
        unsigned __int128 x = 0;
        while (c >= '0' && c <= '9') { x = x * 10 + (unsigned __int128)(c - '0'); c = gc(); }
        return neg ? (__int128)(-x) : (__int128)x;
    }
"#,
            );
        }
        if f.io_bool {
            self.out
                .push_str("    inline bool read_bool() { return read_i64() != 0; }\n");
        }
        if f.io_char {
            self.out.push_str(
                r#"    inline uint32_t read_char() {
        int c = gc();
        while (c <= ' ' && c >= 0) c = gc();
        if (c < 0) [[unlikely]] sp_trap("unexpected end of input reading char");
        uint32_t x = (unsigned char)c;
        if (x >= 0x80) {
            if (x < 0xc2 || x > 0xf4) [[unlikely]] sp_trap("invalid UTF-8");
            int n = x < 0xe0 ? 1 : x < 0xf0 ? 2 : 3;
            x &= 0x3f >> n;
            for (int j = 0; j < n; ++j) {
                int c = gc();
                if (c < 0x80 || c > 0xbf) [[unlikely]] sp_trap("invalid UTF-8");
                x = (x << 6) | ((unsigned)c & 63);
            }
            if ((n == 1 && x < 0x80) || (n == 2 && x < 0x800) || (n == 3 && x < 0x10000)) [[unlikely]] sp_trap("invalid UTF-8");
        }
        return sp_char_checked((__int128)x);
    }
"#,
            );
        }
        if f.io_str || f.io_float {
            self.out.push_str(
                r#"    inline std::string read_str() {
        int c = gc();
        while (c <= ' ' && c >= 0) c = gc();
        std::string s;
        while (c > ' ') { s.push_back((char)c); c = gc(); }
        return s;
    }
"#,
            );
        }
        if f.io_float {
            self.line("    inline double read_float() { return sp_parse_float(read_str()); }");
        }
        self.out.push_str("} sp_in;\n");
    }

    fn emit_fast_out(&mut self, f: &UsedFeatures) {
        self.out.push_str(
            r#"struct SpOut {
    static constexpr size_t SZ = 1 << 16;
    char buf[SZ];
    size_t pos = 0;
    inline void flush() { if (pos) { std::fwrite(buf, 1, pos, stdout); pos = 0; } }
    inline void pc(char c) { if (pos == SZ) flush(); buf[pos++] = c; }
    inline void write_raw(const char* p, size_t n) {
        if (n <= SZ - pos) {
            std::memcpy(buf + pos, p, n);
            pos += n;
            return;
        }
        flush();
        if (n >= SZ) {
            std::fwrite(p, 1, n, stdout);
        } else {
            std::memcpy(buf, p, n);
            pos = n;
        }
    }
    inline void write_i64(int64_t x) {
        if (pos + 24 > SZ) flush();
        uint64_t u = (uint64_t)x;
        if (x < 0) { buf[pos++] = '-'; u = 0 - u; }
        char tmp[24]; int n = 0;
        do { tmp[n++] = (char)('0' + u % 10); u /= 10; } while (u);
        while (n) buf[pos++] = tmp[--n];
    }
"#,
        );
        if f.io_u64 {
            self.out.push_str(
                r#"    inline void write_u64(uint64_t u) {
        if (pos + 24 > SZ) flush();
        char tmp[24]; int n = 0;
        do { tmp[n++] = (char)('0' + u % 10); u /= 10; } while (u);
        while (n) buf[pos++] = tmp[--n];
    }
"#,
            );
        }
        if f.io_i128 {
            self.out.push_str(
                r#"    inline void write_i128(__int128 x) {
        if (pos + 44 > SZ) flush();
        unsigned __int128 u = (unsigned __int128)x;
        if (x < 0) { buf[pos++] = '-'; u = 0 - u; }
        char tmp[44]; int n = 0;
        do { tmp[n++] = (char)('0' + (int)(u % 10)); u /= 10; } while (u);
        while (n) buf[pos++] = tmp[--n];
    }
"#,
            );
        }
        if f.io_bool {
            self.out.push_str(
                "    inline void write_bool(bool b) { if (b) write_raw(\"true\", 4); else write_raw(\"false\", 5); }\n",
            );
        }
        if f.io_char {
            self.out.push_str(
                "    inline void write_char(uint32_t x) { std::string s = sp_char_string(x); write_raw(s.data(), s.size()); }\n",
            );
        }
        if f.io_str {
            self.out.push_str(
                "    inline void write_str(const std::string& s) { write_raw(s.data(), s.size()); }\n",
            );
        }
        if f.io_float {
            self.out.push_str(
                "    inline void write_float(double x) { char tmp[64]; write_raw(tmp, sp_float_to_buf(x, tmp, sizeof tmp)); }\n",
            );
        }
        self.out.push_str("} sp_out;\n");
    }

    fn parameter_type(&self, ty: &Type, mode: Mode) -> String {
        let t = self.cpp_type(ty);
        match mode {
            Mode::Read if ty.is_ref_param() => format!("const {t}&"),
            Mode::Mut => format!("{t}&"),
            _ => t,
        }
    }

    fn fn_signature(&self, func: &TypedFn) -> String {
        let mut s = String::new();
        let _ = write!(
            s,
            "static {} {}(",
            self.cpp_type(&func.ret_type),
            mangle_ident(&func.name)
        );
        for (i, (pname, pty)) in func.params.iter().enumerate() {
            if i > 0 {
                s.push_str(", ");
            }
            let arg_name = if func.deep {
                format!("sp_arg_{}", i)
            } else if pname == "_" {
                format!("sp_unused_{}", i)
            } else {
                mangle_ident(pname)
            };
            let _ = write!(
                s,
                "{} {}",
                self.parameter_type(pty, func.modes[i]),
                arg_name
            );
        }
        s.push(')');
        s
    }

    fn cpp_type(&self, ty: &Type) -> String {
        match ty {
            Type::Int => "int64_t".into(),
            Type::U64 => "uint64_t".into(),
            Type::I128 => "__int128".into(),
            Type::Float => "double".into(),
            // Match byte-backed array storage so mut bool can bind to an element.
            Type::Bool => "uint8_t".into(),
            Type::Char => "uint32_t".into(),
            Type::Str => "std::string".into(),
            Type::Void => "void".into(),
            Type::Arena => "SpArena".into(),
            Type::Allocator => "SpAllocator".into(),
            Type::Null => "std::nullptr_t".into(),
            Type::Collection(name, params) => self.collection_cpp(name, params),
            Type::Struct(..) => format!("SpType{}", ty.mangle_key()),
            Type::Ptr(inner) => format!("{}*", self.cpp_type(inner)),
            Type::Optional(inner) => {
                if matches!(**inner, Type::Ptr(_)) {
                    // Pointer optionals are zero-overhead raw pointers (`nullptr`).
                    self.cpp_type(inner)
                } else {
                    format!("std::optional<{}>", self.cpp_type(inner))
                }
            }
            Type::FixedArray(inner, n) => {
                if **inner == Type::Bool {
                    format!("std::array<uint8_t, {}>", n)
                } else {
                    format!("std::array<{}, {}>", self.cpp_type(inner), n)
                }
            }
            Type::Array(inner) => {
                if **inner == Type::Bool {
                    "std::vector<uint8_t>".into()
                } else {
                    format!("std::vector<{}>", self.cpp_type(inner))
                }
            }
            Type::Tuple(elems) => {
                let parts: Vec<String> = elems.iter().map(|t| self.cpp_type(t)).collect();
                format!("std::tuple<{}>", parts.join(", "))
            }
            Type::Fn(params, ret) => {
                let ps: Vec<String> = params
                    .iter()
                    .map(|p| self.parameter_type(p, Mode::Read))
                    .collect();
                format!("std::function<{}({})>", self.cpp_type(ret), ps.join(", "))
            }
        }
    }

    fn null_literal_for(&self, ty: &Type) -> String {
        if ty.is_ptr_optional() || matches!(ty, Type::Null) {
            "nullptr".into()
        } else {
            "std::nullopt".into()
        }
    }

    fn emit_local_fn(&mut self, func: &TypedFn) {
        if let Some(ref memo) = func.memo {
            self.emit_memo_local_fn(func, memo);
            return;
        }
        let mut params_s = String::new();
        let needs_self = func.is_recursive && !func.deep;
        if needs_self {
            params_s.push_str("auto&& sp_self");
        }
        for (i, (pname, pty)) in func.params.iter().enumerate() {
            if needs_self || i > 0 {
                params_s.push_str(", ");
            }
            let arg_name = if func.deep {
                format!("sp_arg_{}", i)
            } else if pname == "_" {
                format!("sp_unused_{}", i)
            } else {
                mangle_ident(pname)
            };
            let _ = write!(
                params_s,
                "{} {}",
                self.parameter_type(pty, func.modes[i]),
                arg_name
            );
        }
        self.line(&format!(
            "auto {} = [&]({}) -> {} {{",
            mangle_ident(&func.name),
            params_s,
            self.cpp_type(&func.ret_type)
        ));
        self.indent += 1;
        self.emit_function_body(func);
        self.indent -= 1;
        self.line("};");
    }

    fn emit_function_body(&mut self, func: &TypedFn) {
        if func.deep {
            self.emit_deep_fn_body(func);
            return;
        }
        // Sprint allows the body scope to shadow parameters. C++ requires
        // another block between the parameter list and such a declaration.
        let nested = func.body.iter().any(|stmt| {
            matches!(
                stmt,
                TypedStmt::VarDecl { shadows: true, .. } | TypedStmt::TupleDecl { .. }
            )
        });
        if nested {
            self.line("{");
            self.indent += 1;
        }
        for stmt in &func.body {
            self.emit_stmt(stmt);
        }
        if nested {
            self.indent -= 1;
            self.line("}");
        }
    }

    fn emit_deep_fn_body(&mut self, func: &TypedFn) {
        let mut dl = DeepLowerer::new(func.ret_type.clone(), func.modes.clone());
        let mut param_map = HashMap::new();
        for (i, (pname, pty)) in func.params.iter().enumerate() {
            let param_ty = self.parameter_type(pty, func.modes[i]);
            let access = if let Some(t) = param_ty.strip_suffix('&') {
                let fname = dl.alloc_field(format!("{t}*"), "_p");
                format!("(*_stk.back().{})", fname)
            } else {
                let fname = dl.alloc_field(self.cpp_type(pty), "_p");
                format!("_stk.back().{}", fname)
            };
            param_map.insert(pname.clone(), access);
        }

        let saved_scopes = std::mem::take(&mut self.deep_var_scopes);
        self.deep_var_scopes.push(param_map);

        let entry_pc = dl.alloc_pc();
        let mut cur_pc = entry_pc;
        let mut cur_code = String::new();

        self.lower_deep_stmts(&func.body, &mut dl, &mut cur_pc, &mut cur_code, None, None);
        cur_code.push_str("_stk.pop_back(); break;\n");
        dl.cases.push((cur_pc, cur_code));

        self.deep_var_scopes = saved_scopes;

        self.line("struct _F {");
        self.indent += 1;
        for (fty, fname) in &dl.fields {
            self.line(&format!("{} {}{{}};", fty, fname));
        }
        self.line("int _pc = 0;");
        self.indent -= 1;
        self.line("};");

        if func.ret_type != Type::Void {
            self.line(&format!("{} _ret{{}};", self.cpp_type(&func.ret_type)));
        }
        // Child frames can borrow parent fields. Appending must preserve addresses.
        self.line("std::deque<_F> _stk;");
        let mut init_args = Vec::with_capacity(func.params.len());
        for (i, (_, pty)) in func.params.iter().enumerate() {
            if func.modes[i] == Mode::Mut || (func.modes[i] == Mode::Read && pty.is_ref_param()) {
                init_args.push(format!("&sp_arg_{}", i));
            } else if func.modes[i] == Mode::Move {
                init_args.push(format!("std::move(sp_arg_{i})"));
            } else {
                init_args.push(format!("sp_arg_{}", i));
            }
        }
        self.line(&format!("_stk.push_back(_F{{{}}});", init_args.join(", ")));
        self.line("while (!_stk.empty()) {");
        self.indent += 1;
        self.line("switch (_stk.back()._pc) {");
        for (pc, body_code) in &dl.cases {
            self.line(&format!("case {}: {{", pc));
            self.indent += 1;
            for l in body_code.lines() {
                if !l.is_empty() {
                    self.line(l);
                }
            }
            self.indent -= 1;
            self.line("}");
        }
        self.line("}");
        self.indent -= 1;
        self.line("}");
        if func.ret_type != Type::Void {
            self.line("return _ret;");
        }
    }

    fn lower_deep_stmts(
        &mut self,
        stmts: &[TypedStmt],
        dl: &mut DeepLowerer,
        cur_pc: &mut usize,
        cur_code: &mut String,
        break_pc: Option<usize>,
        continue_pc: Option<usize>,
    ) {
        self.deep_var_scopes.push(HashMap::new());
        for stmt in stmts {
            self.lower_deep_stmt(stmt, dl, cur_pc, cur_code, break_pc, continue_pc);
        }
        self.deep_var_scopes.pop();
    }

    fn lower_deep_stmt(
        &mut self,
        stmt: &TypedStmt,
        dl: &mut DeepLowerer,
        cur_pc: &mut usize,
        cur_code: &mut String,
        break_pc: Option<usize>,
        continue_pc: Option<usize>,
    ) {
        match stmt {
            TypedStmt::VarDecl { name, ty, init, .. } => {
                let rewritten = self.extract_and_emit_deep_calls(init, dl, cur_pc, cur_code);
                let init_s = self.emit_expr(&rewritten);
                let field = dl.alloc_field(self.cpp_type(ty), "_v");
                let access = format!("_stk.back().{}", field);
                self.deep_var_scopes
                    .last_mut()
                    .unwrap()
                    .insert(name.clone(), access.clone());
                let _ = writeln!(cur_code, "{} = {};", access, init_s);
            }
            TypedStmt::TupleDecl { bindings, init } => {
                let rewritten = self.extract_and_emit_deep_calls(init, dl, cur_pc, cur_code);
                let init_s = self.emit_expr(&rewritten);
                let tmp = format!("sp_t{}", self.next_tmp());
                let _ = writeln!(cur_code, "auto {} = {};", tmp, init_s);
                for (i, (name, ty, is_new)) in bindings.iter().enumerate() {
                    if name == "_" {
                        continue;
                    }
                    if *is_new {
                        let field = dl.alloc_field(self.cpp_type(ty), "_v");
                        let access = format!("_stk.back().{}", field);
                        self.deep_var_scopes
                            .last_mut()
                            .unwrap()
                            .insert(name.clone(), access.clone());
                        let _ = writeln!(
                            cur_code,
                            "{} = std::get<{}>(std::move({}));",
                            access, i, tmp
                        );
                    } else {
                        let lhs = self
                            .lookup_deep_var(name)
                            .map(|s| s.to_string())
                            .unwrap_or_else(|| mangle_ident(name));
                        let _ =
                            writeln!(cur_code, "{} = std::get<{}>(std::move({}));", lhs, i, tmp);
                    }
                }
            }
            TypedStmt::Assign {
                target,
                op,
                value,
                unchecked,
            } => {
                let rw_val = self.extract_and_emit_deep_calls(value, dl, cur_pc, cur_code);
                let rw_tgt = self.extract_and_emit_deep_calls(target, dl, cur_pc, cur_code);
                let s = TypedStmt::Assign {
                    target: rw_tgt,
                    op: *op,
                    value: rw_val,
                    unchecked: *unchecked,
                };
                self.emit_stmt_into_string(&s, cur_code);
            }
            TypedStmt::Return(expr_opt) => {
                if let Some(e) = expr_opt {
                    let rw = self.extract_and_emit_deep_calls(e, dl, cur_pc, cur_code);
                    let v = self.emit_expr(&rw);
                    let _ = writeln!(cur_code, "_ret = {};", v);
                }
                cur_code.push_str("_stk.pop_back(); break;\n");
                let dead_pc = dl.alloc_pc();
                let finished = std::mem::take(cur_code);
                dl.cases.push((*cur_pc, finished));
                *cur_pc = dead_pc;
            }
            TypedStmt::Break => {
                if let Some(bpc) = break_pc {
                    let _ = writeln!(cur_code, "_stk.back()._pc = {}; break;", bpc);
                    let dead_pc = dl.alloc_pc();
                    let finished = std::mem::take(cur_code);
                    dl.cases.push((*cur_pc, finished));
                    *cur_pc = dead_pc;
                }
            }
            TypedStmt::Continue => {
                if let Some(cpc) = continue_pc {
                    let _ = writeln!(cur_code, "_stk.back()._pc = {}; break;", cpc);
                    let dead_pc = dl.alloc_pc();
                    let finished = std::mem::take(cur_code);
                    dl.cases.push((*cur_pc, finished));
                    *cur_pc = dead_pc;
                }
            }
            TypedStmt::If {
                cond,
                then_body,
                else_body,
            } => {
                let rw_cond = self.extract_and_emit_deep_calls(cond, dl, cur_pc, cur_code);
                let body_needs_sm = stmts_need_state_machine(then_body)
                    || else_body
                        .as_ref()
                        .map(|eb| stmts_need_state_machine(eb))
                        .unwrap_or(false);
                if !body_needs_sm {
                    let s = TypedStmt::If {
                        cond: rw_cond,
                        then_body: then_body.clone(),
                        else_body: else_body.clone(),
                    };
                    self.emit_stmt_into_string(&s, cur_code);
                    return;
                }
                let cond_s = self.emit_condition(&rw_cond);
                let then_pc = dl.alloc_pc();
                let after_pc = dl.alloc_pc();
                let else_pc = if else_body.is_some() {
                    dl.alloc_pc()
                } else {
                    after_pc
                };
                let _ = writeln!(
                    cur_code,
                    "if ({}) {{ _stk.back()._pc = {}; break; }} else {{ _stk.back()._pc = {}; break; }}",
                    cond_s, then_pc, else_pc
                );
                let finished = std::mem::take(cur_code);
                dl.cases.push((*cur_pc, finished));

                *cur_pc = then_pc;
                self.lower_deep_stmts(then_body, dl, cur_pc, cur_code, break_pc, continue_pc);
                let _ = writeln!(cur_code, "_stk.back()._pc = {}; break;", after_pc);
                let finished_then = std::mem::take(cur_code);
                dl.cases.push((*cur_pc, finished_then));

                if let Some(eb) = else_body {
                    *cur_pc = else_pc;
                    self.lower_deep_stmts(eb, dl, cur_pc, cur_code, break_pc, continue_pc);
                    let _ = writeln!(cur_code, "_stk.back()._pc = {}; break;", after_pc);
                    let finished_else = std::mem::take(cur_code);
                    dl.cases.push((*cur_pc, finished_else));
                }

                *cur_pc = after_pc;
            }
            TypedStmt::ForRange {
                var,
                start,
                end,
                inclusive,
                body,
            } => {
                let rw_start = self.extract_and_emit_deep_calls(start, dl, cur_pc, cur_code);
                let rw_end = self.extract_and_emit_deep_calls(end, dl, cur_pc, cur_code);
                if !stmts_need_state_machine(body) {
                    let s = TypedStmt::ForRange {
                        var: var.clone(),
                        start: rw_start,
                        end: rw_end,
                        inclusive: *inclusive,
                        body: body.clone(),
                    };
                    self.emit_stmt_into_string(&s, cur_code);
                    return;
                }
                let cty = self.cpp_type(&rw_start.ty);
                let f_var = dl.alloc_field(cty.clone(), "_ri");
                let f_end = dl.alloc_field(cty, "_re");
                let s_str = self.emit_expr(&rw_start);
                let e_str = self.emit_expr(&rw_end);
                let cond_pc = dl.alloc_pc();
                let step_pc = dl.alloc_pc();
                let exit_pc = dl.alloc_pc();
                let _ = writeln!(cur_code, "_stk.back().{} = {};", f_var, s_str);
                let _ = writeln!(cur_code, "_stk.back().{} = {};", f_end, e_str);
                let _ = writeln!(cur_code, "_stk.back()._pc = {}; break;", cond_pc);
                let finished = std::mem::take(cur_code);
                dl.cases.push((*cur_pc, finished));

                *cur_pc = cond_pc;
                let cmp = if *inclusive { "<=" } else { "<" };
                let _ = writeln!(
                    cur_code,
                    "if (!(_stk.back().{} {} _stk.back().{})) {{ _stk.back()._pc = {}; break; }}",
                    f_var, cmp, f_end, exit_pc
                );
                self.deep_var_scopes.push(HashMap::new());
                if var != "_" {
                    self.deep_var_scopes
                        .last_mut()
                        .unwrap()
                        .insert(var.clone(), format!("_stk.back().{}", f_var));
                }
                for st in body {
                    self.lower_deep_stmt(st, dl, cur_pc, cur_code, Some(exit_pc), Some(step_pc));
                }
                self.deep_var_scopes.pop();
                let _ = writeln!(cur_code, "_stk.back()._pc = {}; break;", step_pc);
                let finished_body = std::mem::take(cur_code);
                dl.cases.push((*cur_pc, finished_body));

                let mut step_code = String::new();
                if *inclusive {
                    let _ = writeln!(
                        step_code,
                        "if (_stk.back().{} == _stk.back().{}) {{ _stk.back()._pc = {}; break; }}",
                        f_var, f_end, exit_pc
                    );
                }
                let _ = writeln!(step_code, "++_stk.back().{};", f_var);
                let _ = writeln!(step_code, "_stk.back()._pc = {}; break;", cond_pc);
                dl.cases.push((step_pc, step_code));

                *cur_pc = exit_pc;
            }
            TypedStmt::ForEach {
                mode,
                var,
                elem_ty,
                iter,
                body,
            } => {
                let rw_iter = self.extract_and_emit_deep_calls(iter, dl, cur_pc, cur_code);
                if !stmts_need_state_machine(body) {
                    let s = TypedStmt::ForEach {
                        mode: *mode,
                        var: var.clone(),
                        elem_ty: elem_ty.clone(),
                        iter: rw_iter,
                        body: body.clone(),
                    };
                    self.emit_stmt_into_string(&s, cur_code);
                    return;
                }
                let f_idx = dl.alloc_field("size_t".into(), "_idx");

                let cond_pc = dl.alloc_pc();
                let exit_pc = dl.alloc_pc();

                let iter_s = self.emit_expr(&rw_iter);
                let (size_expr, elem_expr) = if rw_iter.ty == Type::Str {
                    let f_it = dl.alloc_field("std::vector<uint32_t>".into(), "_itch");
                    let _ = writeln!(cur_code, "_stk.back().{} = sp_chars({});", f_it, iter_s);
                    let raw = format!("_stk.back().{}[_stk.back().{} - 1]", f_it, f_idx);
                    (format!("_stk.back().{}.size()", f_it), raw)
                } else if rw_iter.has_stable_storage() {
                    let f_it = dl.alloc_field(
                        format!(
                            "{}{}*",
                            if *mode == Mode::Mut { "" } else { "const " },
                            self.cpp_type(&rw_iter.ty)
                        ),
                        "_itp",
                    );
                    let _ = writeln!(cur_code, "_stk.back().{} = &({});", f_it, iter_s);
                    let raw = format!("(*_stk.back().{})[_stk.back().{} - 1]", f_it, f_idx);
                    let cast = if rw_iter.ty == Type::Str {
                        format!("(int64_t)(unsigned char)({})", raw)
                    } else if *elem_ty == Type::Bool && *mode != Mode::Mut {
                        format!("({} != 0)", raw)
                    } else {
                        raw
                    };
                    (format!("_stk.back().{}->size()", f_it), cast)
                } else {
                    let f_it = dl.alloc_field(self.cpp_type(&rw_iter.ty), "_itv");
                    let _ = writeln!(cur_code, "_stk.back().{} = {};", f_it, iter_s);
                    let raw = format!("_stk.back().{}[_stk.back().{} - 1]", f_it, f_idx);
                    let cast = if rw_iter.ty == Type::Str {
                        format!("(int64_t)(unsigned char)({})", raw)
                    } else if *elem_ty == Type::Bool && *mode != Mode::Mut {
                        format!("({} != 0)", raw)
                    } else {
                        raw
                    };
                    (format!("_stk.back().{}.size()", f_it), cast)
                };

                let _ = writeln!(cur_code, "_stk.back().{} = 0;", f_idx);
                let _ = writeln!(cur_code, "_stk.back()._pc = {}; break;", cond_pc);
                let finished = std::mem::take(cur_code);
                dl.cases.push((*cur_pc, finished));

                *cur_pc = cond_pc;
                let _ = writeln!(
                    cur_code,
                    "if (!(_stk.back().{} < {})) {{ _stk.back()._pc = {}; break; }}",
                    f_idx, size_expr, exit_pc
                );
                // Resolve the current element through the frame after every
                // suspension. A recursive push can relocate the frame itself.
                let _ = writeln!(cur_code, "++_stk.back().{f_idx};");
                let access = if *mode == Mode::Move
                    || (elem_ty.is_number() && *mode != Mode::Mut)
                    || (*elem_ty == Type::Char && *mode != Mode::Mut)
                    || (*elem_ty == Type::Bool && *mode != Mode::Mut)
                {
                    let field = dl.alloc_field(self.cpp_type(elem_ty), "_fv");
                    let value = if *mode == Mode::Move {
                        format!("std::move({elem_expr})")
                    } else {
                        elem_expr
                    };
                    let _ = writeln!(cur_code, "_stk.back().{field} = {value};");
                    format!("_stk.back().{field}")
                } else {
                    elem_expr
                };
                self.deep_var_scopes.push(HashMap::new());
                if var != "_" {
                    self.deep_var_scopes
                        .last_mut()
                        .unwrap()
                        .insert(var.clone(), access);
                }
                for st in body {
                    self.lower_deep_stmt(st, dl, cur_pc, cur_code, Some(exit_pc), Some(cond_pc));
                }
                self.deep_var_scopes.pop();
                let _ = writeln!(cur_code, "_stk.back()._pc = {}; break;", cond_pc);
                let finished_body = std::mem::take(cur_code);
                dl.cases.push((*cur_pc, finished_body));

                *cur_pc = exit_pc;
            }
            TypedStmt::While { cond, body } => {
                if !expr_has_deep_call(cond) && !stmts_need_state_machine(body) {
                    self.emit_stmt_into_string(stmt, cur_code);
                    return;
                }
                let cond_pc = dl.alloc_pc();
                let exit_pc = dl.alloc_pc();
                let _ = writeln!(cur_code, "_stk.back()._pc = {}; break;", cond_pc);
                let finished = std::mem::take(cur_code);
                dl.cases.push((*cur_pc, finished));

                *cur_pc = cond_pc;
                let rw_cond = self.extract_and_emit_deep_calls(cond, dl, cur_pc, cur_code);
                let cond_s = self.emit_condition(&rw_cond);
                let _ = writeln!(
                    cur_code,
                    "if (!({})) {{ _stk.back()._pc = {}; break; }}",
                    cond_s, exit_pc
                );
                self.lower_deep_stmts(body, dl, cur_pc, cur_code, Some(exit_pc), Some(cond_pc));
                let _ = writeln!(cur_code, "_stk.back()._pc = {}; break;", cond_pc);
                let finished_body = std::mem::take(cur_code);
                dl.cases.push((*cur_pc, finished_body));

                *cur_pc = exit_pc;
            }
            TypedStmt::UncheckedBlock { body } => {
                self.lower_deep_stmts(body, dl, cur_pc, cur_code, break_pc, continue_pc);
            }
            TypedStmt::StressBlock { .. } | TypedStmt::Assert { .. } => {
                self.emit_stmt_into_string(stmt, cur_code);
            }
            TypedStmt::Expr(e) => {
                if let TypedExprKind::Call {
                    target: CallTarget::DeepSelf,
                    args,
                    ..
                } = &e.kind
                {
                    let mut rw_args = Vec::with_capacity(args.len());
                    for a in args {
                        rw_args.push(self.extract_and_emit_deep_calls(a, dl, cur_pc, cur_code));
                    }
                    self.emit_deep_push_frame(&rw_args, None, dl, cur_pc, cur_code);
                    return;
                }
                let rw = self.extract_and_emit_deep_calls(e, dl, cur_pc, cur_code);
                let s = TypedStmt::Expr(rw);
                self.emit_stmt_into_string(&s, cur_code);
            }
            TypedStmt::LocalFn(_) => {
                self.emit_stmt_into_string(stmt, cur_code);
            }
        }
    }

    fn emit_deep_push_frame(
        &mut self,
        args: &[TypedExpr],
        store_result_field: Option<&str>,
        dl: &mut DeepLowerer,
        cur_pc: &mut usize,
        cur_code: &mut String,
    ) {
        let resume_pc = dl.alloc_pc();
        let mut arg_tmps = Vec::with_capacity(args.len());
        for (i, a) in args.iter().enumerate() {
            let tmp = format!("_da{}_{}", self.next_tmp(), i);
            let expr_s = self.emit_expr(a);
            if dl.modes[i] == Mode::Mut || (dl.modes[i] == Mode::Read && a.ty.is_ref_param()) {
                if dl.modes[i] == Mode::Read && !a.has_stable_storage() {
                    let field = dl.alloc_field(self.cpp_type(&a.ty), "_owned_arg");
                    let _ = writeln!(
                        cur_code,
                        "_stk.back().{field} = {expr_s}; auto* {tmp} = &_stk.back().{field};"
                    );
                } else {
                    let _ = writeln!(cur_code, "auto* {} = &({});", tmp, expr_s);
                }
            } else {
                let _ = writeln!(cur_code, "auto {} = {};", tmp, expr_s);
            }
            arg_tmps.push(if dl.modes[i] == Mode::Move {
                format!("std::move({tmp})")
            } else {
                tmp
            });
        }
        let _ = writeln!(cur_code, "_stk.back()._pc = {};", resume_pc);
        let _ = writeln!(cur_code, "_stk.push_back(_F{{{}}});", arg_tmps.join(", "));
        cur_code.push_str("break;\n");

        let finished = std::mem::take(cur_code);
        dl.cases.push((*cur_pc, finished));
        *cur_pc = resume_pc;
        if let Some(rf) = store_result_field {
            let _ = writeln!(cur_code, "_stk.back().{} = _ret;", rf);
        }
    }

    fn extract_and_emit_deep_calls(
        &mut self,
        expr: &TypedExpr,
        dl: &mut DeepLowerer,
        cur_pc: &mut usize,
        cur_code: &mut String,
    ) -> TypedExpr {
        if !expr_has_deep_call(expr) {
            return expr.clone();
        }
        match &expr.kind {
            TypedExprKind::LibraryCall {
                receiver,
                name,
                args,
            } => {
                let receiver = receiver
                    .as_ref()
                    .map(|r| Box::new(self.extract_and_emit_deep_calls(r, dl, cur_pc, cur_code)));
                let args = args
                    .iter()
                    .map(|a| self.extract_and_emit_deep_calls(a, dl, cur_pc, cur_code))
                    .collect();
                TypedExpr {
                    kind: TypedExprKind::LibraryCall {
                        receiver,
                        name: name.clone(),
                        args,
                    },
                    ty: expr.ty.clone(),
                    unchecked: expr.unchecked,
                }
            }
            TypedExprKind::Call {
                target: CallTarget::DeepSelf,
                args,
                ..
            } => {
                let mut rw_args = Vec::with_capacity(args.len());
                for a in args {
                    rw_args.push(self.extract_and_emit_deep_calls(a, dl, cur_pc, cur_code));
                }
                if dl.ret_type == Type::Void {
                    self.emit_deep_push_frame(&rw_args, None, dl, cur_pc, cur_code);
                    TypedExpr {
                        kind: TypedExprKind::IntLit(0),
                        ty: Type::Void,
                        unchecked: expr.unchecked,
                    }
                } else {
                    let rf = dl.alloc_field(self.cpp_type(&dl.ret_type), "_cr");
                    self.emit_deep_push_frame(&rw_args, Some(&rf), dl, cur_pc, cur_code);
                    let synthetic = format!("__sp_frame_field_{}", rf);
                    self.deep_var_scopes
                        .last_mut()
                        .unwrap()
                        .insert(synthetic.clone(), format!("_stk.back().{}", rf));
                    TypedExpr {
                        kind: TypedExprKind::Ident(synthetic),
                        ty: expr.ty.clone(),
                        unchecked: expr.unchecked,
                    }
                }
            }
            TypedExprKind::Unary { op, expr: inner } => TypedExpr {
                kind: TypedExprKind::Unary {
                    op: *op,
                    expr: Box::new(self.extract_and_emit_deep_calls(inner, dl, cur_pc, cur_code)),
                },
                ty: expr.ty.clone(),
                unchecked: expr.unchecked,
            },
            TypedExprKind::Binary { op, lhs, rhs } => {
                let l = self.extract_and_emit_deep_calls(lhs, dl, cur_pc, cur_code);
                let r = self.extract_and_emit_deep_calls(rhs, dl, cur_pc, cur_code);
                TypedExpr {
                    kind: TypedExprKind::Binary {
                        op: *op,
                        lhs: Box::new(l),
                        rhs: Box::new(r),
                    },
                    ty: expr.ty.clone(),
                    unchecked: expr.unchecked,
                }
            }
            TypedExprKind::Call {
                callee,
                target,
                args,
            } => {
                let rw_args = args
                    .iter()
                    .map(|a| self.extract_and_emit_deep_calls(a, dl, cur_pc, cur_code))
                    .collect();
                TypedExpr {
                    kind: TypedExprKind::Call {
                        callee: callee.clone(),
                        target: *target,
                        args: rw_args,
                    },
                    ty: expr.ty.clone(),
                    unchecked: expr.unchecked,
                }
            }
            TypedExprKind::BuiltinMin(a, b) => {
                let ra = self.extract_and_emit_deep_calls(a, dl, cur_pc, cur_code);
                let rb = self.extract_and_emit_deep_calls(b, dl, cur_pc, cur_code);
                TypedExpr {
                    kind: TypedExprKind::BuiltinMin(Box::new(ra), Box::new(rb)),
                    ty: expr.ty.clone(),
                    unchecked: expr.unchecked,
                }
            }
            TypedExprKind::BuiltinMax(a, b) => {
                let ra = self.extract_and_emit_deep_calls(a, dl, cur_pc, cur_code);
                let rb = self.extract_and_emit_deep_calls(b, dl, cur_pc, cur_code);
                TypedExpr {
                    kind: TypedExprKind::BuiltinMax(Box::new(ra), Box::new(rb)),
                    ty: expr.ty.clone(),
                    unchecked: expr.unchecked,
                }
            }
            TypedExprKind::BuiltinAbs(a) => {
                let ra = self.extract_and_emit_deep_calls(a, dl, cur_pc, cur_code);
                TypedExpr {
                    kind: TypedExprKind::BuiltinAbs(Box::new(ra)),
                    ty: expr.ty.clone(),
                    unchecked: expr.unchecked,
                }
            }
            TypedExprKind::BuiltinChmin(a, b) => {
                let ra = self.extract_and_emit_deep_calls(a, dl, cur_pc, cur_code);
                let rb = self.extract_and_emit_deep_calls(b, dl, cur_pc, cur_code);
                TypedExpr {
                    kind: TypedExprKind::BuiltinChmin(Box::new(ra), Box::new(rb)),
                    ty: expr.ty.clone(),
                    unchecked: expr.unchecked,
                }
            }
            TypedExprKind::BuiltinChmax(a, b) => {
                let ra = self.extract_and_emit_deep_calls(a, dl, cur_pc, cur_code);
                let rb = self.extract_and_emit_deep_calls(b, dl, cur_pc, cur_code);
                TypedExpr {
                    kind: TypedExprKind::BuiltinChmax(Box::new(ra), Box::new(rb)),
                    ty: expr.ty.clone(),
                    unchecked: expr.unchecked,
                }
            }
            TypedExprKind::Format(parts) => {
                let mut parts = parts.clone();
                for part in &mut parts {
                    if let FormatPart::Field { value, .. } = part {
                        *value = self.extract_and_emit_deep_calls(value, dl, cur_pc, cur_code);
                    }
                }
                TypedExpr {
                    kind: TypedExprKind::Format(parts),
                    ty: Type::Str,
                    unchecked: expr.unchecked,
                }
            }
            TypedExprKind::Print { args, newline } => {
                let rw = args
                    .iter()
                    .map(|a| self.extract_and_emit_deep_calls(a, dl, cur_pc, cur_code))
                    .collect();
                TypedExpr {
                    kind: TypedExprKind::Print {
                        args: rw,
                        newline: *newline,
                    },
                    ty: expr.ty.clone(),
                    unchecked: expr.unchecked,
                }
            }
            TypedExprKind::Index {
                target,
                index,
                from_end,
            } => {
                let rt = self.extract_and_emit_deep_calls(target, dl, cur_pc, cur_code);
                let ri = self.extract_and_emit_deep_calls(index, dl, cur_pc, cur_code);
                TypedExpr {
                    kind: TypedExprKind::Index {
                        target: Box::new(rt),
                        index: Box::new(ri),
                        from_end: *from_end,
                    },
                    ty: expr.ty.clone(),
                    unchecked: expr.unchecked,
                }
            }
            TypedExprKind::MethodCall {
                receiver,
                method,
                args,
            } => {
                let rr = self.extract_and_emit_deep_calls(receiver, dl, cur_pc, cur_code);
                let rw_args = args
                    .iter()
                    .map(|a| self.extract_and_emit_deep_calls(a, dl, cur_pc, cur_code))
                    .collect();
                TypedExpr {
                    kind: TypedExprKind::MethodCall {
                        receiver: Box::new(rr),
                        method: *method,
                        args: rw_args,
                    },
                    ty: expr.ty.clone(),
                    unchecked: expr.unchecked,
                }
            }
            TypedExprKind::StructLit { cpp_name, fields } => {
                let rw_fields = fields
                    .iter()
                    .map(|(n, e)| {
                        (
                            n.clone(),
                            self.extract_and_emit_deep_calls(e, dl, cur_pc, cur_code),
                        )
                    })
                    .collect();
                TypedExpr {
                    kind: TypedExprKind::StructLit {
                        cpp_name: cpp_name.clone(),
                        fields: rw_fields,
                    },
                    ty: expr.ty.clone(),
                    unchecked: expr.unchecked,
                }
            }
            TypedExprKind::ArenaAllocOne { arena, value } => {
                let ra = self.extract_and_emit_deep_calls(arena, dl, cur_pc, cur_code);
                let rv = self.extract_and_emit_deep_calls(value, dl, cur_pc, cur_code);
                TypedExpr {
                    kind: TypedExprKind::ArenaAllocOne {
                        arena: Box::new(ra),
                        value: Box::new(rv),
                    },
                    ty: expr.ty.clone(),
                    unchecked: expr.unchecked,
                }
            }
            TypedExprKind::LiftOptional(inner) => TypedExpr {
                kind: TypedExprKind::LiftOptional(Box::new(
                    self.extract_and_emit_deep_calls(inner, dl, cur_pc, cur_code),
                )),
                ty: expr.ty.clone(),
                unchecked: expr.unchecked,
            },
            TypedExprKind::Cast {
                expr: inner,
                target_ty,
            } => {
                let ri = self.extract_and_emit_deep_calls(&inner.expr, dl, cur_pc, cur_code);
                TypedExpr {
                    kind: TypedExprKind::Cast {
                        expr: Box::new(ExprTypeCast { expr: ri }),
                        target_ty: target_ty.clone(),
                    },
                    ty: expr.ty.clone(),
                    unchecked: expr.unchecked,
                }
            }
            _ => expr.clone(),
        }
    }

    fn emit_stmt_into_string(&mut self, stmt: &TypedStmt, buf: &mut String) {
        let saved_out = std::mem::take(&mut self.out);
        let saved_indent = self.indent;
        self.indent = 0;
        self.emit_stmt(stmt);
        let emitted = std::mem::replace(&mut self.out, saved_out);
        self.indent = saved_indent;
        buf.push_str(&emitted);
    }

    fn emit_stmt(&mut self, stmt: &TypedStmt) {
        match stmt {
            TypedStmt::LocalFn(func) => self.emit_local_fn(func),
            TypedStmt::VarDecl {
                name,
                ty,
                init,
                shadows,
            } => {
                let mut init_s = self.emit_expr(init);
                if *shadows {
                    // A C++ declaration hides the outer name even in its own initializer.
                    let tmp = format!("sp_init{}", self.next_tmp());
                    let t = self.cpp_type(ty);
                    self.line(&format!("{t} {tmp} = {init_s};"));
                    init_s = format!("static_cast<{t}&&>({tmp})");
                }
                self.line(&format!(
                    "{} {} = {};",
                    self.cpp_type(ty),
                    mangle_ident(name),
                    init_s
                ));
            }
            TypedStmt::TupleDecl { bindings, init } => {
                let tmp = format!("sp_t{}", self.next_tmp());
                let init_s = self.emit_expr(init);
                self.line(&format!("auto {} = {};", tmp, init_s));
                for (i, (name, ty, is_new)) in bindings.iter().enumerate() {
                    if name == "_" {
                        continue;
                    }
                    if *is_new {
                        self.line(&format!(
                            "{} {} = std::get<{}>(std::move({}));",
                            self.cpp_type(ty),
                            mangle_ident(name),
                            i,
                            tmp
                        ));
                    } else {
                        self.line(&format!(
                            "{} = std::get<{}>(std::move({}));",
                            self.resolve_ident(name),
                            i,
                            tmp
                        ));
                    }
                }
            }
            TypedStmt::Assign {
                target,
                op,
                value,
                unchecked,
            } => {
                let lhs_s = self.emit_lvalue(target);
                let rhs_s = self.emit_expr(value);
                if *op == AssignOp::Assign {
                    self.line(&format!("{} = {};", lhs_s, rhs_s));
                } else if *unchecked
                    || (target.ty == Type::U64
                        && matches!(
                            op,
                            AssignOp::AddAssign | AssignOp::SubAssign | AssignOp::MulAssign
                        ))
                {
                    let op_s = match op {
                        AssignOp::AddAssign => "+=",
                        AssignOp::SubAssign => "-=",
                        AssignOp::MulAssign => "*=",
                        AssignOp::DivAssign => "/=",
                        AssignOp::ModAssign => "%=",
                        AssignOp::Assign => unreachable!(),
                    };
                    self.line(&format!("{} {} {};", lhs_s, op_s, rhs_s));
                } else {
                    let bin_op = match op {
                        AssignOp::AddAssign => BinaryOp::Add,
                        AssignOp::SubAssign => BinaryOp::Sub,
                        AssignOp::MulAssign => BinaryOp::Mul,
                        AssignOp::DivAssign => BinaryOp::Div,
                        AssignOp::ModAssign => BinaryOp::Mod,
                        AssignOp::Assign => unreachable!(),
                    };
                    if !matches!(target.kind, TypedExprKind::Ident(_)) {
                        let rhs = format!("sp_rhs{}", self.next_tmp());
                        let r = format!("sp_r{}", self.next_tmp());
                        self.line(&format!("auto {rhs} = {rhs_s};"));
                        self.line(&format!("auto& {} = {};", r, lhs_s));
                        let expr_s =
                            self.emit_checked_bin(bin_op, &target.ty, &target.ty, &r, &rhs);
                        self.line(&format!("{} = {};", r, expr_s));
                    } else {
                        let expr_s =
                            self.emit_checked_bin(bin_op, &target.ty, &target.ty, &lhs_s, &rhs_s);
                        self.line(&format!("{} = {};", lhs_s, expr_s));
                    }
                }
            }
            TypedStmt::If {
                cond,
                then_body,
                else_body,
            } => {
                let c = self.emit_condition(cond);
                self.line(&format!("if ({}) {{", c));
                self.indent += 1;
                for s in then_body {
                    self.emit_stmt(s);
                }
                self.indent -= 1;
                if let Some(eb) = else_body {
                    self.line("} else {");
                    self.indent += 1;
                    for s in eb {
                        self.emit_stmt(s);
                    }
                    self.indent -= 1;
                }
                self.line("}");
            }
            TypedStmt::ForRange {
                var,
                start,
                end,
                inclusive,
                body,
            } => {
                let s = self.emit_expr(start);
                let e = self.emit_expr(end);
                let end_var = format!("sp_e{}", self.next_tmp());
                let cty = self.cpp_type(&start.ty);
                let v = mangle_ident(var);
                let cursor = format!("sp_i{}", self.next_tmp());
                if *inclusive {
                    // Increment in the for-step so continue cannot bypass it. Adding
                    // zero after the last iteration avoids overflow at the type limit.
                    let more = format!("sp_more{}", self.next_tmp());
                    self.line(&format!(
                        "for ({cty} {cursor} = {s}, {end_var} = {e}, {more} = {cursor} <= {end_var}; {more}; {more} = {cursor} != {end_var}, {cursor} += {more}) {{"
                    ));
                } else {
                    self.line(&format!(
                        "for ({cty} {cursor} = {s}, {end_var} = {e}; {cursor} < {end_var}; ++{cursor}) {{"
                    ));
                }
                self.indent += 1;
                if var != "_" {
                    self.line(&format!("{cty} {v} = {cursor};"));
                }
                for st in body {
                    self.emit_stmt(st);
                }
                self.indent -= 1;
                self.line("}");
            }
            TypedStmt::ForEach {
                mode,
                var,
                elem_ty,
                iter,
                body,
            } => {
                let it = self.emit_expr(iter);
                if iter.ty == Type::Str {
                    let raw = format!("sp_c{}", self.next_tmp());
                    self.line(&format!("for (uint32_t {} : sp_chars({})) {{", raw, it));
                    self.indent += 1;
                    if var != "_" {
                        self.line(&format!("uint32_t {} = {};", mangle_ident(var), raw));
                    }
                } else if *elem_ty == Type::Bool && *mode != Mode::Mut {
                    let raw = format!("sp_b{}", self.next_tmp());
                    self.line(&format!("for (uint8_t {} : {}) {{", raw, it));
                    self.indent += 1;
                    if var != "_" {
                        self.line(&format!("uint8_t {} = ({} != 0);", mangle_ident(var), raw));
                    }
                } else {
                    let name = if var == "_" {
                        format!("sp_unused{}", self.next_tmp())
                    } else {
                        mangle_ident(var)
                    };
                    match mode {
                        Mode::Read => self.line(&format!("for (const auto& {name} : {it}) {{")),
                        Mode::Mut => self.line(&format!("for (auto& {name} : {it}) {{")),
                        Mode::Move => {
                            let id = self.next_tmp();
                            self.line(&format!("for (auto sp_owned{id} = {it}; auto& sp_item{id} : sp_owned{id}) {{"));
                            if var != "_" {
                                self.line(&format!("    auto {name} = std::move(sp_item{id});"));
                            }
                        }
                    }
                    self.indent += 1;
                }
                for st in body {
                    self.emit_stmt(st);
                }
                self.indent -= 1;
                self.line("}");
            }
            TypedStmt::While { cond, body } => {
                let c = self.emit_condition(cond);
                self.line(&format!("while ({}) {{", c));
                self.indent += 1;
                for st in body {
                    self.emit_stmt(st);
                }
                self.indent -= 1;
                self.line("}");
            }
            TypedStmt::UncheckedBlock { body } => {
                self.line("{");
                self.indent += 1;
                for st in body {
                    self.emit_stmt(st);
                }
                self.indent -= 1;
                self.line("}");
            }
            TypedStmt::StressBlock { iterations, body } => {
                self.emit_stress_stmt(iterations, body);
            }
            TypedStmt::Assert {
                cond,
                eq_pair,
                in_stress,
            } => {
                self.emit_assert_stmt(cond, eq_pair.as_ref(), *in_stress);
            }
            TypedStmt::Return(expr) => match expr {
                Some(e) => {
                    let v = self.emit_expr(e);
                    self.line(&format!("return {};", v));
                }
                None => self.line("return;"),
            },
            TypedStmt::Break => self.line("break;"),
            TypedStmt::Continue => self.line("continue;"),
            TypedStmt::Expr(e) => {
                if let TypedExprKind::Print { args, newline } = &e.kind {
                    self.emit_print_stmt(args, *newline);
                } else if let TypedExprKind::DebugPrint(items) = &e.kind {
                    self.emit_debug_stmt(items);
                } else if let TypedExprKind::BuiltinChmin(a, b) = &e.kind {
                    let lhs = self.emit_lvalue(a);
                    let rhs = self.emit_expr(b);
                    let r = format!("sp_r{}", self.next_tmp());
                    let tmp = format!("sp_v{}", self.next_tmp());
                    self.line(&format!(
                        "{{ auto& {} = {}; auto {} = {}; if ({} < {}) {} = {}; }}",
                        r, lhs, tmp, rhs, tmp, r, r, tmp
                    ));
                } else if let TypedExprKind::BuiltinChmax(a, b) = &e.kind {
                    let lhs = self.emit_lvalue(a);
                    let rhs = self.emit_expr(b);
                    let r = format!("sp_r{}", self.next_tmp());
                    let tmp = format!("sp_v{}", self.next_tmp());
                    self.line(&format!(
                        "{{ auto& {} = {}; auto {} = {}; if ({} > {}) {} = {}; }}",
                        r, lhs, tmp, rhs, tmp, r, r, tmp
                    ));
                } else {
                    let s = self.emit_expr(e);
                    self.line(&format!("{};", s));
                }
            }
        }
    }

    fn emit_format(&mut self, parts: &[FormatPart<TypedExpr>]) -> String {
        // Separate statements guarantee exactly one evaluation in source order.
        let mut s = String::from("[&]() { std::string sp_s; ");
        for part in parts {
            match part {
                FormatPart::Text(text) => {
                    let _ = write!(s, "sp_s.append({}, {}); ", cpp_str_lit(text), text.len());
                }
                FormatPart::Field { value, spec } => {
                    let v = self.emit_expr(value);
                    let fmt = format!(
                        "SpFmt{{{},{},{},{},{},{},{},{}}}",
                        spec.fill,
                        spec.align,
                        spec.sign,
                        spec.kind,
                        spec.grouping,
                        spec.alternate,
                        spec.width,
                        spec.precision.map_or(-1, i64::from)
                    );
                    match &value.ty {
                        Type::Float => write!(s, "sp_fmt_float(sp_s, {v}, {fmt}); "),
                        Type::Str => write!(s, "{fmt}.text(sp_s, {v}); "),
                        Type::Char => write!(s, "sp_fmt_char(sp_s, {v}, {fmt}); "),
                        Type::Bool => write!(s, r#"{fmt}.text(sp_s, ({v}) ? "true" : "false"); "#),
                        ty if ty.is_print_container() => {
                            write!(s, "{fmt}.text(sp_s, sp_repr({v})); ")
                        }
                        _ => write!(s, "{fmt}.integer(sp_s, {v}); "),
                    }
                    .unwrap();
                }
            }
        }
        s.push_str("return sp_s; }()");
        s
    }

    fn emit_print_stmt(&mut self, args: &[TypedExpr], newline: bool) {
        for (i, arg) in args.iter().enumerate() {
            if i > 0 {
                self.line("sp_out.pc(' ');");
            }
            if let TypedExprKind::StrLit(s) = &arg.kind {
                self.line(&format!(
                    "sp_out.write_raw({}, (size_t){});",
                    cpp_str_lit(s),
                    s.len()
                ));
                continue;
            }
            let val = self.emit_expr(arg);
            if arg.ty.is_print_container() {
                self.line(&format!("sp_out.write_str(sp_repr({}));", val));
                continue;
            }
            let fn_name = match arg.ty {
                Type::Int => "write_i64",
                Type::U64 => "write_u64",
                Type::I128 => "write_i128",
                Type::Float => "write_float",
                Type::Bool => "write_bool",
                Type::Char => "write_char",
                Type::Str => "write_str",
                _ => unreachable!(),
            };
            self.line(&format!("sp_out.{}({});", fn_name, val));
        }
        if newline {
            self.line("sp_out.pc('\\n');");
        }
    }

    fn resolve_ident(&self, name: &str) -> String {
        if let Some(mapped) = self.lookup_deep_var(name) {
            mapped.to_string()
        } else {
            mangle_ident(name)
        }
    }

    fn emit_lvalue(&mut self, expr: &TypedExpr) -> String {
        match &expr.kind {
            TypedExprKind::Ident(name) => self.resolve_ident(name),
            TypedExprKind::FieldAccess {
                receiver,
                field,
                via_ptr,
            } => {
                let r = self.emit_expr(receiver);
                let op = if *via_ptr { "->" } else { "." };
                format!("({}){}{}", r, op, mangle_ident(field))
            }
            TypedExprKind::Deref(inner) => format!("(*({}))", self.emit_expr(inner)),
            TypedExprKind::Index {
                target,
                index,
                from_end,
            } => {
                let t = self.emit_expr(target);
                let idx = self.emit_expr(index);
                if matches!(target.ty, Type::Collection(..)) {
                    return format!("({})[{}]", t, idx);
                }
                if matches!(target.ty, Type::Ptr(_)) {
                    return format!("({})[(size_t)({})]", t, idx);
                }
                emit_index(&t, &idx, *from_end, expr.unchecked)
            }
            _ => self.emit_expr(expr),
        }
    }

    fn emit_checked_bin(
        &self,
        op: BinaryOp,
        lhs_ty: &Type,
        rhs_ty: &Type,
        l: &str,
        r: &str,
    ) -> String {
        match (lhs_ty, rhs_ty, op) {
            (Type::Char, Type::Char, BinaryOp::Sub) => {
                format!("((int64_t)({}) - (int64_t)({}))", l, r)
            }
            (Type::Char, Type::Int, BinaryOp::Add | BinaryOp::Sub)
            | (Type::Int, Type::Char, BinaryOp::Add) => {
                format!(
                    "sp_char_checked((__int128)({}) {} (__int128)({}))",
                    l,
                    raw_binop(op),
                    r
                )
            }
            (Type::Int, Type::Int, BinaryOp::Add) => format!("sp_add64({}, {})", l, r),
            (Type::Int, Type::Int, BinaryOp::Sub) => format!("sp_sub64({}, {})", l, r),
            (Type::Int, Type::Int, BinaryOp::Mul) => format!("sp_mul64({}, {})", l, r),
            (Type::Int, Type::Int, BinaryOp::Div) => format!("sp_div64({}, {})", l, r),
            (Type::Int, Type::Int, BinaryOp::Mod) => format!("sp_mod64({}, {})", l, r),
            (Type::U64, Type::U64, BinaryOp::Div) => format!("sp_divu64({}, {})", l, r),
            (Type::U64, Type::U64, BinaryOp::Mod) => format!("sp_modu64({}, {})", l, r),
            (Type::I128, Type::I128, BinaryOp::Add) => format!("sp_add128({}, {})", l, r),
            (Type::I128, Type::I128, BinaryOp::Sub) => format!("sp_sub128({}, {})", l, r),
            (Type::I128, Type::I128, BinaryOp::Mul) => format!("sp_mul128({}, {})", l, r),
            (Type::I128, Type::I128, BinaryOp::Div) => format!("sp_div128({}, {})", l, r),
            (Type::I128, Type::I128, BinaryOp::Mod) => format!("sp_mod128({}, {})", l, r),
            _ => format!("({} {} {})", l, raw_binop(op), r),
        }
    }

    fn emit_read_call(&self, ty: &Type) -> &'static str {
        match ty {
            Type::Int => "sp_in.read_i64()",
            Type::U64 => "sp_in.read_u64()",
            Type::I128 => "sp_in.read_i128()",
            Type::Float => "sp_in.read_float()",
            Type::Bool => "sp_in.read_bool()",
            Type::Char => "sp_in.read_char()",
            Type::Str => "sp_in.read_str()",
            _ => unreachable!(),
        }
    }

    fn emit_condition(&mut self, cond: &TypedExpr) -> String {
        // The surrounding if/while supplies parentheses. A second pair around
        // equality triggers Clang's -Wparentheses-equality diagnostic.
        if let TypedExprKind::Binary {
            op: BinaryOp::Eq,
            lhs,
            rhs,
        } = &cond.kind
        {
            format!("{} == {}", self.emit_expr(lhs), self.emit_expr(rhs))
        } else {
            self.emit_expr(cond)
        }
    }

    fn emit_expr(&mut self, expr: &TypedExpr) -> String {
        match &expr.kind {
            TypedExprKind::LibraryCall {
                receiver,
                name,
                args,
            } => self.emit_library_call(&expr.ty, receiver.as_deref(), name, args),
            TypedExprKind::IntLit(v) => match expr.ty {
                Type::Int => {
                    if *v == i64::MIN as i128 {
                        "INT64_MIN".into()
                    } else {
                        format!("INT64_C({})", v)
                    }
                }
                Type::U64 => format!("UINT64_C({})", v),
                Type::I128 => emit_i128_lit(*v),
                _ => format!("INT64_C({})", v),
            },
            TypedExprKind::CharLit(c) => format!("UINT32_C({})", *c as u32),
            TypedExprKind::BoolLit(b) => if *b { "true" } else { "false" }.into(),
            TypedExprKind::FloatLit(value) => value.clone(),
            TypedExprKind::Format(parts) => self.emit_format(parts),
            TypedExprKind::StrLit(s) => {
                format!("std::string({}, (size_t){})", cpp_str_lit(s), s.len())
            }
            TypedExprKind::NullLit => self.null_literal_for(&expr.ty),
            TypedExprKind::HeapAlloc => "SpAllocator{nullptr}".into(),
            TypedExprKind::ArenaNew => "SpArena::create()".into(),
            TypedExprKind::Ident(name) => self.resolve_ident(name),
            TypedExprKind::StructLit { cpp_name, fields } => {
                let vals: Vec<String> = fields.iter().map(|(_, e)| self.emit_expr(e)).collect();
                format!("{}{{{}}}", cpp_name, vals.join(", "))
            }
            TypedExprKind::FieldAccess {
                receiver,
                field,
                via_ptr,
            } => {
                let r = self.emit_expr(receiver);
                let op = if *via_ptr { "->" } else { "." };
                format!("({}){}{}", r, op, mangle_ident(field))
            }
            TypedExprKind::OptField {
                receiver,
                field,
                via_ptr,
                field_is_opt,
            } => {
                let r = self.emit_expr(receiver);
                let ret_cpp = self.cpp_type(&expr.ty);
                let null_val = self.null_literal_for(&expr.ty);
                let f = mangle_ident(field);
                let _ = field_is_opt;
                if receiver.ty.is_ptr_optional() {
                    format!(
                        "[&]() -> {} {{ auto _p = {}; if (!_p) return {}; return _p->{}; }}()",
                        ret_cpp, r, null_val, f
                    )
                } else {
                    let access = if *via_ptr {
                        format!("(*_o)->{}", f)
                    } else {
                        format!("_o->{}", f)
                    };
                    format!(
                        "[&]() -> {} {{ auto _o = {}; if (!_o.has_value()) return {}; return {}; }}()",
                        ret_cpp, r, null_val, access
                    )
                }
            }
            TypedExprKind::If {
                cond,
                then_stmts,
                then_val,
                else_stmts,
                else_val,
            } => {
                let c = self.emit_expr(cond);
                if then_stmts.is_empty() && else_stmts.is_empty() {
                    let tv = self.emit_expr(then_val);
                    let ev = self.emit_expr(else_val);
                    format!("(({c}) ? ({tv}) : ({ev}))")
                } else {
                    let ret_cpp = self.cpp_type(&expr.ty);
                    let outer = std::mem::take(&mut self.out);
                    self.line(&format!("if ({c}) {{"));
                    self.indent += 1;
                    for s in then_stmts {
                        self.emit_stmt(s);
                    }
                    let tv = self.emit_expr(then_val);
                    self.line(&format!("return {tv};"));
                    self.indent -= 1;
                    self.line("} else {");
                    self.indent += 1;
                    for s in else_stmts {
                        self.emit_stmt(s);
                    }
                    let ev = self.emit_expr(else_val);
                    self.line(&format!("return {ev};"));
                    self.indent -= 1;
                    self.line("}");
                    let body = std::mem::replace(&mut self.out, outer);
                    format!("[&]() -> {ret_cpp} {{ {body} }}()")
                }
            }
            TypedExprKind::Lambda {
                params,
                ret_type,
                body,
            } => {
                let mut params_s = String::new();
                for (i, (pname, pty)) in params.iter().enumerate() {
                    if i > 0 {
                        params_s.push_str(", ");
                    }
                    let arg_name = if pname == "_" {
                        format!("sp_unused_{}", i)
                    } else {
                        mangle_ident(pname)
                    };
                    let _ = write!(
                        params_s,
                        "{} {}",
                        self.parameter_type(pty, Mode::Read),
                        arg_name
                    );
                }
                let ret_cpp = self.cpp_type(ret_type);
                let outer = std::mem::take(&mut self.out);
                let saved_indent = self.indent;
                self.indent = 0;
                for st in body {
                    self.emit_stmt(st);
                }
                self.indent = saved_indent;
                let body_s = std::mem::replace(&mut self.out, outer);
                format!("[&]({params_s}) -> {ret_cpp} {{ {body_s} }}")
            }
            TypedExprKind::Coalesce { lhs, rhs } => {
                let l = self.emit_expr(lhs);
                let r = self.emit_expr(rhs);
                if lhs.ty.is_ptr_optional() {
                    format!("[&]() {{ auto _p = {}; return _p ? _p : ({}); }}()", l, r)
                } else if matches!(expr.ty, Type::Optional(_)) {
                    format!(
                        "[&]() {{ auto _o = {}; return _o.has_value() ? _o : ({}); }}()",
                        l, r
                    )
                } else {
                    format!(
                        "[&]() {{ auto _o = {}; return _o.has_value() ? *_o : ({}); }}()",
                        l, r
                    )
                }
            }
            TypedExprKind::Unwrap(inner) => {
                let s = self.emit_expr(inner);
                if inner.ty.is_ptr_optional() {
                    if expr.unchecked || inner.unchecked {
                        s
                    } else {
                        format!("sp_unwrap_ptr({})", s)
                    }
                } else if expr.unchecked || inner.unchecked {
                    format!("(*({}))", s)
                } else {
                    format!("sp_unwrap_opt({})", s)
                }
            }
            TypedExprKind::AddrOf(inner) => format!("(&({}))", self.emit_lvalue(inner)),
            TypedExprKind::Deref(inner) => format!("(*({}))", self.emit_expr(inner)),
            TypedExprKind::LiftOptional(inner) => {
                let s = self.emit_expr(inner);
                if expr.ty.is_ptr_optional() {
                    s
                } else {
                    format!("{}({})", self.cpp_type(&expr.ty), s)
                }
            }
            TypedExprKind::ArenaAllocOne { arena, value } => {
                let a = self.emit_expr(arena);
                let v = self.emit_expr(value);
                format!("({}).alloc_one<{}>({})", a, self.cpp_type(&value.ty), v)
            }
            TypedExprKind::ArenaAllocArray {
                arena,
                elem_ty,
                count,
            } => {
                let a = self.emit_expr(arena);
                let c = self.emit_expr(count);
                format!("({}).alloc_array<{}>({})", a, self.cpp_type(elem_ty), c)
            }
            TypedExprKind::ArenaReset { arena } => format!("({}).reset()", self.emit_expr(arena)),
            TypedExprKind::ArenaToAllocator { arena } => {
                format!("({}).allocator()", self.emit_expr(arena))
            }
            TypedExprKind::AllocOne { alloc, value } => {
                let a = self.emit_expr(alloc);
                let v = self.emit_expr(value);
                format!("({}).alloc_one<{}>({})", a, self.cpp_type(&value.ty), v)
            }
            TypedExprKind::AllocArray {
                alloc,
                elem_ty,
                count,
            } => {
                let a = self.emit_expr(alloc);
                let c = self.emit_expr(count);
                format!("({}).alloc_array<{}>({})", a, self.cpp_type(elem_ty), c)
            }
            TypedExprKind::AllocFree { alloc, ptr, count } => {
                let a = self.emit_expr(alloc);
                let p = self.emit_expr(ptr);
                let c = self.emit_expr(count);
                format!("({}).free_array({}, {})", a, p, c)
            }
            TypedExprKind::Unary { op, expr: inner } => {
                let s = self.emit_expr(inner);
                match op {
                    UnaryOp::Move => format!("std::move({s})"),
                    UnaryOp::Neg => {
                        if expr.unchecked {
                            format!("(-({}))", s)
                        } else {
                            match expr.ty {
                                Type::Int => format!("sp_neg64({})", s),
                                Type::I128 => format!("sp_neg128({})", s),
                                _ => format!("(-({}))", s),
                            }
                        }
                    }
                    UnaryOp::Not => format!("(!({}))", s),
                    UnaryOp::BitNot => format!("(~({}))", s),
                }
            }
            TypedExprKind::Binary { op, lhs, rhs } => {
                let l = self.emit_expr(lhs);
                let r = self.emit_expr(rhs);
                if !expr.unchecked && matches!(op, BinaryOp::Shl | BinaryOp::Shr) {
                    let width = if lhs.ty == Type::I128 { 128 } else { 64 };
                    return format!("({l} {} sp_shift({r}, {width}))", raw_binop(*op));
                }
                let char_arithmetic = matches!(
                    (&lhs.ty, &rhs.ty, *op),
                    (Type::Char, Type::Char, BinaryOp::Sub)
                        | (Type::Char, Type::Int, BinaryOp::Add | BinaryOp::Sub)
                        | (Type::Int, Type::Char, BinaryOp::Add)
                );
                let checked_integer = !expr.unchecked
                    && matches!(
                        op,
                        BinaryOp::Add
                            | BinaryOp::Sub
                            | BinaryOp::Mul
                            | BinaryOp::Div
                            | BinaryOp::Mod
                    );
                if char_arithmetic || checked_integer {
                    self.emit_checked_bin(*op, &lhs.ty, &rhs.ty, &l, &r)
                } else {
                    format!("({} {} {})", l, raw_binop(*op), r)
                }
            }
            TypedExprKind::Call {
                callee,
                target,
                args,
            } => {
                let mut parts: Vec<String> = Vec::with_capacity(args.len() + 1);
                match target {
                    CallTarget::LocalRecSelf => parts.push("sp_self".into()),
                    CallTarget::LocalRecOuter => parts.push(mangle_ident(callee)),
                    CallTarget::Global | CallTarget::LocalNonRec | CallTarget::DeepSelf => {}
                }
                parts.extend(args.iter().map(|a| self.emit_expr(a)));
                let fn_expr = match target {
                    CallTarget::LocalRecSelf => "sp_self".into(),
                    _ => mangle_ident(callee),
                };
                format!("{}({})", fn_expr, parts.join(", "))
            }
            TypedExprKind::ReadScalar(ty) => self.emit_read_call(ty).into(),
            TypedExprKind::ReadTuple(tys) => {
                let mut body = String::from("[&]() { ");
                let mut names = Vec::with_capacity(tys.len());
                for (i, t) in tys.iter().enumerate() {
                    let n = format!("v{}", i);
                    let _ = write!(body, "auto {} = {}; ", n, self.emit_read_call(t));
                    names.push(n);
                }
                let _ = write!(body, "return std::make_tuple({}); }}()", names.join(", "));
                body
            }
            TypedExprKind::ReadArray { elem_ty, count } => {
                let cnt = self.emit_expr(count);
                let vec_ty = self.cpp_type(&Type::Array(Box::new(elem_ty.clone())));
                let rd = self.emit_read_call(elem_ty);
                let cast = if *elem_ty == Type::Bool {
                    "(uint8_t)"
                } else {
                    ""
                };
                format!(
                    "[&]() {{ size_t _n = sp_size({}); {} _v; _v.reserve(_n); for (size_t _i = 0; _i < _n; ++_i) _v.push_back({}{}); return _v; }}()",
                    cnt, vec_ty, cast, rd
                )
            }
            TypedExprKind::Print { args, newline } => {
                let outer = std::mem::take(&mut self.out);
                self.emit_print_stmt(args, *newline);
                let body = std::mem::replace(&mut self.out, outer);
                format!("[&]() {{ {body} }}()")
            }
            TypedExprKind::BuiltinMin(a, b) => {
                format!("std::min({}, {})", self.emit_expr(a), self.emit_expr(b))
            }
            TypedExprKind::BuiltinMax(a, b) => {
                format!("std::max({}, {})", self.emit_expr(a), self.emit_expr(b))
            }
            TypedExprKind::BuiltinAbs(a) => {
                let v = self.emit_expr(a);
                if expr.ty == Type::Float {
                    return format!("std::fabs({v})");
                }
                let neg = if expr.unchecked {
                    "-_x".to_string()
                } else if expr.ty == Type::I128 {
                    "sp_neg128(_x)".to_string()
                } else {
                    "sp_neg64(_x)".to_string()
                };
                format!(
                    "[&]() {{ auto _x = {}; return _x < 0 ? {} : _x; }}()",
                    v, neg
                )
            }
            TypedExprKind::BuiltinChmin(a, b) => {
                let lhs = self.emit_lvalue(a);
                let rhs = self.emit_expr(b);
                format!(
                    "[&]() -> bool {{ auto _v = {}; auto& _r = {}; if (_v < _r) {{ _r = _v; return true; }} return false; }}()",
                    rhs, lhs
                )
            }
            TypedExprKind::BuiltinChmax(a, b) => {
                let lhs = self.emit_lvalue(a);
                let rhs = self.emit_expr(b);
                format!(
                    "[&]() -> bool {{ auto _v = {}; auto& _r = {}; if (_v > _r) {{ _r = _v; return true; }} return false; }}()",
                    rhs, lhs
                )
            }
            TypedExprKind::MethodCall {
                receiver,
                method,
                args,
            } => {
                let r = self.emit_expr(receiver);
                match method {
                    MethodKind::Len => format!("(int64_t)({}).size()", r),
                    MethodKind::Empty => format!("({}).empty()", r),
                    MethodKind::Push => {
                        let v = self.emit_expr(&args[0]);
                        format!("({}).push_back({})", r, v)
                    }
                    MethodKind::Pop => {
                        let base = if expr.unchecked {
                            format!(
                                "[&]() {{ auto&& _v = {r}; auto _x = std::move(_v.back()); _v.pop_back(); return _x; }}()"
                            )
                        } else {
                            format!("sp_pop({})", r)
                        };
                        if expr.ty == Type::Bool {
                            format!("({} != 0)", base)
                        } else {
                            base
                        }
                    }
                    MethodKind::Last => {
                        let base = if expr.unchecked {
                            format!("sp_element_end({r}, 1)")
                        } else {
                            format!("sp_last({})", r)
                        };
                        if expr.ty == Type::Bool {
                            format!("({} != 0)", base)
                        } else {
                            base
                        }
                    }
                    MethodKind::StressCopy => {
                        format!("sp_stress_ref({}({}))", self.cpp_type(&expr.ty), r)
                    }
                    MethodKind::Copy => format!("{}({})", self.cpp_type(&expr.ty), r),
                    MethodKind::CopyRange => {
                        let l = self.emit_expr(&args[0]);
                        let hi = self.emit_expr(&args[1]);
                        let vec_ty = self.cpp_type(&expr.ty);
                        let guard = if expr.unchecked {
                            ""
                        } else {
                            r#"if (_l < 0 || _r < _l || (uint64_t)_r > _v.size()) [[unlikely]] sp_trap("copy range out of bounds"); "#
                        };
                        format!(
                            "[&]() {{ auto&& _v = {r}; int64_t _l = {l}, _r = {hi}; {guard}return {vec_ty}(_v.begin() + (size_t)_l, _v.begin() + (size_t)_r); }}()"
                        )
                    }
                    MethodKind::CountPred => {
                        let pred = self.emit_expr(&args[0]);
                        let elem = if matches!(&receiver.ty, Type::Array(i) | Type::FixedArray(i, _) if **i == Type::Bool)
                        {
                            "(_el != 0)"
                        } else {
                            "_el"
                        };
                        format!(
                            "[&]() -> int64_t {{ auto&& _v = {r}; auto _p = {pred}; int64_t _c = 0; for (const auto& _el : _v) if (_p({elem})) ++_c; return _c; }}()"
                        )
                    }
                    MethodKind::CountVal => {
                        let val = self.emit_expr(&args[0]);
                        let elem = if matches!(&receiver.ty, Type::Array(i) | Type::FixedArray(i, _) if **i == Type::Bool)
                        {
                            "(_el != 0)"
                        } else {
                            "_el"
                        };
                        format!(
                            "[&]() -> int64_t {{ auto&& _v = {r}; auto _target = {val}; int64_t _c = 0; for (const auto& _el : _v) if ({elem} == _target) ++_c; return _c; }}()"
                        )
                    }
                    MethodKind::Filter => {
                        let pred = self.emit_expr(&args[0]);
                        let vec_ty = self.cpp_type(&expr.ty);
                        let elem = if matches!(&receiver.ty, Type::Array(i) | Type::FixedArray(i, _) if **i == Type::Bool)
                        {
                            "(_el != 0)"
                        } else {
                            "_el"
                        };
                        format!(
                            "[&]() {{ auto&& _v = {r}; auto _p = {pred}; {vec_ty} _out; for (const auto& _el : _v) if (_p({elem})) _out.push_back(_el); return _out; }}()"
                        )
                    }
                    MethodKind::Map => {
                        let func = self.emit_expr(&args[0]);
                        let vec_ty = self.cpp_type(&expr.ty);
                        let elem = if matches!(&receiver.ty, Type::Array(i) | Type::FixedArray(i, _) if **i == Type::Bool)
                        {
                            "(_el != 0)"
                        } else {
                            "_el"
                        };
                        let cast = if matches!(&expr.ty, Type::Array(i) if **i == Type::Bool) {
                            "(uint8_t)"
                        } else {
                            ""
                        };
                        format!(
                            "[&]() {{ auto&& _v = {r}; auto _f = {func}; {vec_ty} _out; _out.reserve(_v.size()); for (const auto& _el : _v) _out.push_back({cast}_f({elem})); return _out; }}()"
                        )
                    }
                    MethodKind::Min | MethodKind::Max => {
                        let op = if *method == MethodKind::Min { "<" } else { ">" };
                        let name = if *method == MethodKind::Min { "min" } else { "max" };
                        let guard = if expr.unchecked {
                            String::new()
                        } else {
                            format!(
                                "if (_v.empty()) [[unlikely]] sp_trap(\"{name} on empty array\"); "
                            )
                        };
                        let ret = if expr.ty == Type::Bool {
                            "(_best != 0)"
                        } else {
                            "_best"
                        };
                        format!(
                            "[&]() {{ auto&& _v = {r}; {guard}auto _best = _v[0]; for (size_t _i = 1; _i < _v.size(); ++_i) if (_v[_i] {op} _best) _best = _v[_i]; return {ret}; }}()"
                        )
                    }
                }
            }
            TypedExprKind::Index {
                target,
                index,
                from_end,
            } => {
                let t = self.emit_expr(target);
                let idx = self.emit_expr(index);
                if matches!(target.ty, Type::Collection(..)) && matches!(expr.ty, Type::Ptr(_)) {
                    return format!("({t}).read_existing({idx})");
                }
                if matches!(target.ty, Type::Collection(..)) {
                    return format!("({})[{}]", t, idx);
                }
                if matches!(target.ty, Type::Ptr(_)) {
                    return format!("({})[(size_t)({})]", t, idx);
                }
                let raw = emit_index(&t, &idx, *from_end, expr.unchecked);
                if target.ty == Type::Str {
                    format!("(uint32_t)(unsigned char)({})", raw)
                } else {
                    raw
                }
            }
            TypedExprKind::ArrayLit(elems) => {
                let parts: Vec<String> = elems
                    .iter()
                    .map(|e| {
                        let s = self.emit_expr(e);
                        if e.ty == Type::Bool {
                            format!("(uint8_t)({})", s)
                        } else {
                            s
                        }
                    })
                    .collect();
                format!("{}{{{}}}", self.cpp_type(&expr.ty), parts.join(", "))
            }
            TypedExprKind::FixedArrayRepeat { value, count } => {
                let val = self.emit_expr(value);
                let inner_cpp = if value.ty == Type::Bool {
                    "uint8_t".into()
                } else {
                    self.cpp_type(&value.ty)
                };
                let cast = if value.ty == Type::Bool {
                    "(uint8_t)"
                } else {
                    ""
                };
                format!("sp_fill_array<{}, {}>({}{})", inner_cpp, count, cast, val)
            }
            TypedExprKind::ArrayRepeat { value, count } => {
                let cnt = self.emit_expr(count);
                let val = self.emit_expr(value);
                if matches!(
                    value.ty,
                    Type::Int
                        | Type::U64
                        | Type::I128
                        | Type::Float
                        | Type::Bool
                        | Type::Char
                        | Type::Ptr(_)
                ) || value.ty.is_ptr_optional()
                {
                    let cast = if value.ty == Type::Bool {
                        "(uint8_t)"
                    } else {
                        ""
                    };
                    format!(
                        "{}(sp_size({}), {}{})",
                        self.cpp_type(&expr.ty),
                        cnt,
                        cast,
                        val
                    )
                } else {
                    format!("sp_repeat(sp_size({}), [&]() {{ return {}; }})", cnt, val)
                }
            }
            TypedExprKind::TupleLit(elems) => {
                let parts: Vec<String> = elems.iter().map(|e| self.emit_expr(e)).collect();
                format!("std::make_tuple({})", parts.join(", "))
            }
            TypedExprKind::Cast {
                expr: inner,
                target_ty,
            } => {
                let v = self.emit_expr(&inner.expr);
                let t = self.cpp_type(target_ty);
                if *target_ty == Type::Char {
                    format!("sp_char_checked((__int128)({}))", v)
                } else if !expr.unchecked && inner.expr.ty == Type::Float && target_ty.is_int() {
                    let limits = match target_ty {
                        Type::Int => "-0x1p63, 0x1p63",
                        Type::U64 => "0.0, 0x1p64",
                        Type::I128 => "-0x1p127, 0x1p127",
                        _ => unreachable!(),
                    };
                    format!("sp_float_cast<{t}>({v}, {limits})")
                } else {
                    format!("static_cast<{t}>({v})")
                }
            }
            TypedExprKind::RandomInt { lo, hi, inclusive } => {
                let l = self.emit_expr(lo);
                let h = self.emit_expr(hi);
                if *inclusive {
                    format!("sp_gen.next_int({}, {})", l, h)
                } else {
                    format!(
                        "[&]() {{ int64_t _l = {}, _h = {}; if (_h <= _l) sp_trap(\"empty random range\"); return sp_gen.next_int(_l, _h - INT64_C(1)); }}()",
                        l, h
                    )
                }
            }
            TypedExprKind::RandomArray {
                len,
                lo,
                hi,
                inclusive,
            } => {
                let n = self.emit_expr(len);
                let l = self.emit_expr(lo);
                let h = self.emit_expr(hi);
                if *inclusive {
                    format!("sp_gen.next_array({}, {}, {})", n, l, h)
                } else {
                    format!(
                        "[&]() {{ int64_t _n = {}, _l = {}, _h = {}; if (_h <= _l) sp_trap(\"empty random range\"); return sp_gen.next_array(_n, _l, _h - INT64_C(1)); }}()",
                        n, l, h
                    )
                }
            }
            TypedExprKind::MemoClear(name) => format!("sp_mclr_{}()", mangle_ident(name)),
            TypedExprKind::AocLines => "sp_read_lines()".into(),
            TypedExprKind::AocBlocks => "sp_read_blocks()".into(),
            TypedExprKind::ParseInt(s) => format!("sp_parse_i64({})", self.emit_expr(s)),
            TypedExprKind::StrTrim(s) => format!("sp_trim({})", self.emit_expr(s)),
            TypedExprKind::StrSplit { receiver, delim } => {
                let r = self.emit_expr(receiver);
                match delim {
                    Some(d) => format!("sp_split_delim({}, {})", r, self.emit_expr(d)),
                    None => format!("sp_split_ws({})", r),
                }
            }
            TypedExprKind::Scan {
                input,
                literals,
                fields,
            } => self.emit_scan_expr(input, literals, fields, &expr.ty),
            TypedExprKind::DebugPrint(_) => "((void)0)".into(),
        }
    }
}

fn stmts_need_state_machine(stmts: &[TypedStmt]) -> bool {
    stmts.iter().any(stmt_needs_state_machine)
}

fn stmt_needs_state_machine(stmt: &TypedStmt) -> bool {
    match stmt {
        TypedStmt::Return(_) | TypedStmt::Break | TypedStmt::Continue => true,
        TypedStmt::VarDecl { init, .. } | TypedStmt::TupleDecl { init, .. } => {
            expr_has_deep_call(init)
        }
        TypedStmt::Assign { target, value, .. } => {
            expr_has_deep_call(target) || expr_has_deep_call(value)
        }
        TypedStmt::If {
            cond,
            then_body,
            else_body,
        } => {
            expr_has_deep_call(cond)
                || stmts_need_state_machine(then_body)
                || else_body
                    .as_ref()
                    .map(|eb| stmts_need_state_machine(eb))
                    .unwrap_or(false)
        }
        TypedStmt::ForRange {
            start, end, body, ..
        } => expr_has_deep_call(start) || expr_has_deep_call(end) || stmts_need_state_machine(body),
        TypedStmt::ForEach { iter, body, .. } => {
            expr_has_deep_call(iter) || stmts_need_state_machine(body)
        }
        TypedStmt::While { cond, body } => {
            expr_has_deep_call(cond) || stmts_need_state_machine(body)
        }
        TypedStmt::UncheckedBlock { body } | TypedStmt::StressBlock { body, .. } => {
            stmts_need_state_machine(body)
        }
        TypedStmt::Assert { cond, .. } => expr_has_deep_call(cond),
        TypedStmt::Expr(e) => expr_has_deep_call(e),
        TypedStmt::LocalFn(_) => false,
    }
}

fn expr_has_deep_call(expr: &TypedExpr) -> bool {
    match &expr.kind {
        TypedExprKind::LibraryCall { receiver, args, .. } => {
            receiver.as_deref().is_some_and(expr_has_deep_call)
                || args.iter().any(expr_has_deep_call)
        }
        TypedExprKind::Call {
            target: CallTarget::DeepSelf,
            ..
        } => true,
        TypedExprKind::Format(parts) => parts
            .iter()
            .filter_map(FormatPart::value)
            .any(expr_has_deep_call),
        TypedExprKind::Call { args, .. } | TypedExprKind::Print { args, .. } => {
            args.iter().any(expr_has_deep_call)
        }
        TypedExprKind::Unary { expr, .. }
        | TypedExprKind::BuiltinAbs(expr)
        | TypedExprKind::AddrOf(expr)
        | TypedExprKind::Deref(expr)
        | TypedExprKind::Unwrap(expr)
        | TypedExprKind::LiftOptional(expr)
        | TypedExprKind::FieldAccess { receiver: expr, .. }
        | TypedExprKind::OptField { receiver: expr, .. }
        | TypedExprKind::ArenaReset { arena: expr }
        | TypedExprKind::ArenaToAllocator { arena: expr } => expr_has_deep_call(expr),
        TypedExprKind::Cast { expr, .. } => expr_has_deep_call(&expr.expr),
        TypedExprKind::If {
            cond,
            then_stmts,
            then_val,
            else_stmts,
            else_val,
        } => {
            expr_has_deep_call(cond)
                || stmts_need_state_machine(then_stmts)
                || expr_has_deep_call(then_val)
                || stmts_need_state_machine(else_stmts)
                || expr_has_deep_call(else_val)
        }
        TypedExprKind::Binary { lhs, rhs, .. }
        | TypedExprKind::Coalesce { lhs, rhs }
        | TypedExprKind::BuiltinMin(lhs, rhs)
        | TypedExprKind::BuiltinMax(lhs, rhs)
        | TypedExprKind::BuiltinChmin(lhs, rhs)
        | TypedExprKind::BuiltinChmax(lhs, rhs)
        | TypedExprKind::ArenaAllocOne {
            arena: lhs,
            value: rhs,
        }
        | TypedExprKind::ArenaAllocArray {
            arena: lhs,
            count: rhs,
            ..
        }
        | TypedExprKind::AllocOne {
            alloc: lhs,
            value: rhs,
        }
        | TypedExprKind::AllocArray {
            alloc: lhs,
            count: rhs,
            ..
        } => expr_has_deep_call(lhs) || expr_has_deep_call(rhs),
        TypedExprKind::AllocFree { alloc, ptr, count } => {
            expr_has_deep_call(alloc) || expr_has_deep_call(ptr) || expr_has_deep_call(count)
        }
        TypedExprKind::StructLit { fields, .. } => {
            fields.iter().any(|(_, e)| expr_has_deep_call(e))
        }
        TypedExprKind::MethodCall { receiver, args, .. } => {
            expr_has_deep_call(receiver) || args.iter().any(expr_has_deep_call)
        }
        TypedExprKind::Index { target, index, .. } => {
            expr_has_deep_call(target) || expr_has_deep_call(index)
        }
        TypedExprKind::ArrayLit(es) | TypedExprKind::TupleLit(es) => {
            es.iter().any(expr_has_deep_call)
        }
        TypedExprKind::FixedArrayRepeat { value, .. } => expr_has_deep_call(value),
        TypedExprKind::ArrayRepeat { value, count } => {
            expr_has_deep_call(value) || expr_has_deep_call(count)
        }
        TypedExprKind::ReadArray { count, .. } => expr_has_deep_call(count),
        _ => false,
    }
}

fn emit_index(target: &str, index: &str, from_end: bool, unchecked: bool) -> String {
    let helper = match (unchecked, from_end) {
        (false, false) => "sp_at",
        (false, true) => "sp_at_end",
        (true, false) => "sp_element",
        (true, true) => "sp_element_end",
    };
    format!("{helper}({target}, {index})")
}

fn raw_binop(op: BinaryOp) -> &'static str {
    match op {
        BinaryOp::Add => "+",
        BinaryOp::Sub => "-",
        BinaryOp::Mul => "*",
        BinaryOp::Div => "/",
        BinaryOp::Mod => "%",
        BinaryOp::Eq => "==",
        BinaryOp::Ne => "!=",
        BinaryOp::Lt => "<",
        BinaryOp::Le => "<=",
        BinaryOp::Gt => ">",
        BinaryOp::Ge => ">=",
        BinaryOp::And => "&&",
        BinaryOp::Or => "||",
        BinaryOp::BitAnd => "&",
        BinaryOp::BitOr => "|",
        BinaryOp::BitXor => "^",
        BinaryOp::Shl => "<<",
        BinaryOp::Shr => ">>",
    }
}

fn emit_i128_lit(v: i128) -> String {
    if v == i128::MIN {
        return "((__int128)((unsigned __int128)1 << 127))".into();
    }
    if v >= i64::MIN as i128 && v <= i64::MAX as i128 {
        if v == i64::MIN as i128 {
            "(__int128)INT64_MIN".into()
        } else {
            format!("(__int128)(INT64_C({}))", v)
        }
    } else if v < 0 {
        let pos = v.unsigned_abs();
        let hi = (pos >> 64) as u64;
        let lo = pos as u64;
        format!(
            "(-(((__int128)UINT64_C({}) << 64) | (__int128)UINT64_C({})))",
            hi, lo
        )
    } else {
        let u = v as u128;
        let hi = (u >> 64) as u64;
        let lo = u as u64;
        format!(
            "(((__int128)UINT64_C({}) << 64) | (__int128)UINT64_C({}))",
            hi, lo
        )
    }
}

fn cpp_str_lit(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for b in s.bytes() {
        match b {
            b'"' => out.push_str("\\\""),
            b'\\' => out.push_str("\\\\"),
            b'\n' => out.push_str("\\n"),
            b'\t' => out.push_str("\\t"),
            b'\r' => out.push_str("\\r"),
            0 => out.push_str("\\000"),
            0x20..=0x7e => out.push(b as char),
            _ => {
                let _ = write!(out, "\\{:03o}", b);
            }
        }
    }
    out.push('"');
    out
}

// A uniform prefix keeps source names distinct from C++ keywords, system
// macros and runtime temporaries without collisions between e.g. class and u_class.
fn mangle_ident(name: &str) -> String {
    format!("u_{name}")
}
