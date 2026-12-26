use super::*;

impl Codegen {
    pub(super) fn emit_contest(&mut self, f: &UsedFeatures) {
        for &feature in &f.contest {
            self.out.push_str(match feature {
                "algorithms" => include_str!("../runtime/algorithms.hpp"),
                "bigint" => include_str!("../runtime/bigint.hpp"),
                "bits" => include_str!("../runtime/bits.hpp"),
                "isqrt" => include_str!("../runtime/isqrt.hpp"),
                "math" => include_str!("../runtime/math.hpp"),
                "strings" => include_str!("../runtime/strings.hpp"),
                "chars" => include_str!("../runtime/chars.hpp"),
                "search" => include_str!("../runtime/search.hpp"),
                "mod" => include_str!("../runtime/mod.hpp"),
                "pool" => include_str!("../runtime/pool.hpp"),
                "regex" => include_str!("../runtime/regex.hpp"),
                "dsu" => include_str!("../runtime/dsu.hpp"),
                "fenwick" => include_str!("../runtime/fenwick.hpp"),
                "segtree" => include_str!("../runtime/segtree.hpp"),
                "grid" => include_str!("../runtime/grid.hpp"),
                "hash" => include_str!("../runtime/hash.hpp"),
                "ordered" => include_str!("../runtime/ordered.hpp"),
                "heap" => include_str!("../runtime/heap.hpp"),
                "deque" => include_str!("../runtime/deque.hpp"),
                "bitset" => include_str!("../runtime/bitset.hpp"),
                _ => unreachable!("unknown library feature {feature}"),
            });
        }
    }

    pub(super) fn collection_cpp(&self, name: &str, params: &[Type]) -> String {
        if params.is_empty() {
            return format!("Sp{name}");
        }
        let args = params
            .iter()
            .map(|ty| self.cpp_type(ty))
            .collect::<Vec<_>>()
            .join(", ");
        format!("Sp{name}<{args}>")
    }

    pub(super) fn emit_library_call(
        &mut self,
        ty: &Type,
        receiver: Option<&TypedExpr>,
        name: &str,
        args: &[TypedExpr],
    ) -> String {
        let args = args
            .iter()
            .map(|a| self.emit_expr(a))
            .collect::<Vec<_>>()
            .join(", ");
        if let Some(r) = receiver {
            let obj = self.emit_expr(r);
            match name {
                "new" => format!("({obj}).create({args})"),
                "copy" => format!("{}({obj})", self.cpp_type(ty)),
                "r" | "c" | "rows" | "cols" => format!("({obj}).{name}"),
                _ => format!("({obj}).{name}({args})"),
            }
        } else if matches!(name, "sqrt" | "floor" | "ceil" | "round") {
            format!("std::{name}({args})")
        } else if name == "has_next" {
            "[]() { int c; do { c = sp_in.gc(); } while (c >= 0 && c <= ' '); if (c < 0) return false; sp_in.put_back(c); return true; }()".into()
        } else if name == "flush" {
            "(sp_out.flush(), std::fflush(stdout))".into()
        } else if name.is_empty() {
            format!("{}({args})", self.cpp_type(ty))
        } else {
            format!("sp_{name}({args})")
        }
    }
}
