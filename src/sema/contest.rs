//! Type signatures and mutation rules for the contest library.
use super::*;
use Type::{Bool, Int, Void};

pub(super) fn arity(name: &str) -> Option<usize> {
    Some(match name {
        "bigint" | "ModInt" | "DSU" | "Fenwick" | "SegTree" | "Pos" | "BitSet" => 0,
        "mod" | "Pool" | "MinHeap" | "MaxHeap" | "Deque" | "HashSet" | "OrderedSet" => 1,
        "HashMap" | "OrderedMap" => 2,
        _ => return None,
    })
}

impl Analyzer {
    pub(super) fn collection_type(
        &self,
        name: &str,
        args: &[TypeArg],
        span: Span,
    ) -> Result<Type, CompileError> {
        let Some(n) = arity(name) else {
            return Err(CompileError::new(format!("unknown type '{name}'"), span));
        };
        if args.len() != n {
            return Err(CompileError::new(
                format!("{name} expects {n} type arguments"),
                span,
            ));
        }
        if name == "mod" {
            let TypeArg::ConstInt(m, _) = args[0] else {
                return Err(CompileError::new(
                    "mod requires a constant integer modulus",
                    span,
                ));
            };
            if !(2..=u32::MAX as i128).contains(&m) {
                return Err(CompileError::new("modulus must be in 2..=4294967295", span));
            }
            return Ok(Type::Collection(format!("mod<{m}>"), vec![]));
        }
        let mut params = Vec::new();
        for arg in args {
            let TypeArg::Type(a) = arg else {
                return Err(CompileError::new(
                    format!("{name} expects a type argument"),
                    arg.span(),
                ));
            };
            let ty = self.resolve_type(a)?;
            if ty == Void {
                return Err(CompileError::new(
                    "void is not a collection element type",
                    a.span,
                ));
            }
            params.push(ty);
        }
        if matches!(name, "MinHeap" | "MaxHeap" | "OrderedMap" | "OrderedSet")
            && !params[0].is_ordered_key()
        {
            return Err(CompileError::new(
                format!(
                    "{name} requires an ordered key, found {}",
                    params[0].display()
                ),
                span,
            ));
        }
        if matches!(name, "HashSet" | "HashMap") && !params[0].is_hash_key() {
            return Err(CompileError::new(
                format!("cannot hash type {}", params[0].display()),
                span,
            ));
        }
        if matches!(name, "HashMap" | "OrderedMap")
            && !matches!(params[1], Type::Ptr(_))
            && !params[1].has_library_default()
        {
            return Err(CompileError::new(
                format!("{} has no default map value", params[1].display()),
                span,
            ));
        }
        Ok(Type::Collection(name.into(), params))
    }

    pub(super) fn record_collection(&mut self, name: &str, params: &[Type]) {
        for ty in params {
            self.record_type_features(ty);
        }
        let group = match name {
            "MinHeap" | "MaxHeap" => "heap",
            "HashSet" | "HashMap" => "hash",
            "OrderedSet" | "OrderedMap" => "ordered",
            "Pos" => "grid",
            "Fenwick" => {
                self.features.chk_add_i64 = true;
                self.features.chk_sub_i64 = true;
                "fenwick"
            }
            "SegTree" => {
                self.features.chk_add_i64 = true;
                "segtree"
            }
            "bigint" => "bigint",
            "ModInt" => "mod",
            _ if name.starts_with("mod<") => "mod",
            "DSU" => "dsu",
            "Pool" => "pool",
            "BitSet" => "bitset",
            "Deque" => "deque",
            _ => unreachable!("unknown collection {name}"),
        };
        self.features.contest.insert(group);
    }

    fn library_args(
        &mut self,
        name: &str,
        args: &[&Expr],
        params: &[Type],
        span: Span,
    ) -> Result<Vec<TypedExpr>, CompileError> {
        if args.len() != params.len() {
            return Err(CompileError::new(
                format!(
                    "{name} expects {} arguments, found {}",
                    params.len(),
                    args.len()
                ),
                span,
            ));
        }
        args.iter()
            .zip(params)
            .map(|(arg, ty)| {
                let value = self.check_expr(arg, Some(ty))?;
                if &value.ty != ty {
                    return Err(CompileError::new(
                        format!(
                            "{name} expects {}, found {}",
                            ty.display(),
                            value.ty.display()
                        ),
                        arg.span,
                    ));
                }
                Ok(value)
            })
            .collect()
    }

    pub(super) fn collection_call(
        &mut self,
        name: &str,
        types: &[TypeArg],
        args: &[&Expr],
        span: Span,
    ) -> Result<TypedExpr, CompileError> {
        let ty = self.collection_type(name, types, span)?;
        let args = if matches!(name, "SegTree" | "bigint") && args.len() == 1 {
            let x = self.check_expr(args[0], None)?;
            let other = if name == "SegTree" {
                Type::Array(Box::new(Int))
            } else {
                Type::Str
            };
            if x.ty != Int && x.ty != other {
                return Err(CompileError::new(
                    format!("{name} expects int or {}", other.display()),
                    span,
                ));
            }
            vec![x]
        } else {
            let inputs = match name {
                "DSU" | "Fenwick" | "BitSet" | "SegTree" | "mod" | "bigint" => vec![Int],
                "Pos" | "ModInt" => vec![Int, Int],
                _ => vec![],
            };
            self.library_args(name, args, &inputs, span)?
        };
        self.record_type_features(&ty);
        Ok(TypedExpr {
            kind: TypedExprKind::LibraryCall {
                receiver: None,
                name: String::new(),
                args,
            },
            ty,
            unchecked: self.is_unchecked(),
        })
    }

    pub(super) fn collection_method(
        &mut self,
        src: &Expr,
        recv: TypedExpr,
        method: &str,
        args: &[&Expr],
        has_parens: bool,
        span: Span,
    ) -> Result<TypedExpr, CompileError> {
        let Type::Collection(name, p) = &recv.ty else {
            unreachable!()
        };
        let is_field = matches!((name.as_str(), method), ("Pos", "r" | "c"));
        if is_field {
            if has_parens {
                return Err(CompileError::new(
                    format!("'{method}' is a field on {name}, not a method"),
                    span,
                ));
            }
        } else if !has_parens {
            return Err(CompileError::new(
                format!("method '{method}' must be called with parentheses: '.{method}()'"),
                span,
            ));
        }
        let (params, ty, mutates) = match (name.as_str(), method) {
            ("bigint", "str") => (vec![], Type::Str, false),
            (_, "pow") if recv.ty.is_modular() => (vec![Int], recv.ty.clone(), false),
            (_, "inv") if recv.ty.is_modular() => (vec![], recv.ty.clone(), false),
            (_, "value" | "mod") if recv.ty.is_modular() => (vec![], Int, false),
            ("Pool", "new") => (vec![p[0].clone()], Type::Ptr(Box::new(p[0].clone())), true),
            ("Pool", "free") => (vec![Type::Ptr(Box::new(p[0].clone()))], Void, true),
            ("Pool", "len") => (vec![], Int, false),
            ("Pool", "reset") => (vec![], Void, true),
            ("DSU", "find" | "size") => (vec![Int], Int, false),
            ("DSU", "same") => (vec![Int, Int], Bool, false),
            ("DSU", "unite") => (vec![Int, Int], Bool, true),
            ("DSU", "components") => (vec![], Int, false),
            ("Fenwick", "add") | ("SegTree", "set") => (vec![Int, Int], Void, true),
            ("Fenwick", "prefix") => (vec![Int], Int, false),
            ("Fenwick" | "SegTree", "sum") => (vec![Int, Int], Int, false),
            ("BitSet", "set") if args.len() == 2 => (vec![Int, Bool], Void, true),
            ("BitSet", "set" | "flip") => (vec![Int], Void, true),
            ("BitSet", "get") => (vec![Int], Bool, false),
            ("BitSet", "count" | "len") => (vec![], Int, false),
            ("Pos", "r" | "c") => (vec![], Int, false),
            ("MinHeap" | "MaxHeap", "push") | ("Deque", "push_front" | "push_back") => {
                (vec![p[0].clone()], Void, true)
            }
            ("MinHeap" | "MaxHeap", "pop") | ("Deque", "pop_front" | "pop_back") => {
                (vec![], p[0].clone(), true)
            }
            ("MinHeap" | "MaxHeap", "top")
            | ("Deque", "front" | "back")
            | ("OrderedSet", "first" | "last") => (vec![], p[0].clone(), false),
            ("OrderedMap" | "HashMap", "get") => {
                (vec![p[0].clone(), p[1].clone()], p[1].clone(), false)
            }
            ("OrderedSet" | "HashSet", "insert") => (vec![p[0].clone()], Bool, true),
            ("OrderedSet" | "HashSet" | "OrderedMap" | "HashMap", "remove" | "contains") => {
                (vec![p[0].clone()], Bool, method == "remove")
            }
            ("OrderedSet" | "HashSet" | "OrderedMap" | "HashMap", "clear") => (vec![], Void, true),
            (
                "OrderedSet" | "HashSet" | "OrderedMap" | "HashMap" | "MinHeap" | "MaxHeap"
                | "Deque",
                "len" | "empty",
            ) => (vec![], if method == "len" { Int } else { Bool }, false),
            (_, "copy") if name != "Pool" => (vec![], recv.ty.clone(), false),
            _ => {
                return Err(CompileError::new(
                    format!("unknown method '{method}' on {}", recv.ty.display()),
                    span,
                ));
            }
        };
        if mutates {
            self.ensure_assignable(src)?;
            self.mark_var_mutated(src);
        }
        let args = self.library_args(method, args, &params, span)?;
        self.record_type_features(&ty);
        Ok(TypedExpr {
            kind: TypedExprKind::LibraryCall {
                receiver: Some(Box::new(recv)),
                name: method.into(),
                args,
            },
            ty,
            unchecked: self.is_unchecked(),
        })
    }

    pub(super) fn collection_index(
        &mut self,
        recv: TypedExpr,
        index: &Expr,
        from_end: bool,
        span: Span,
    ) -> Result<TypedExpr, CompileError> {
        let Type::Collection(name, p) = &recv.ty else {
            unreachable!()
        };
        let (key, ty) = match name.as_str() {
            "HashMap" | "OrderedMap" => (p[0].clone(), p[1].clone()),
            _ => return Err(CompileError::new(format!("cannot index into {name}"), span)),
        };
        if from_end {
            return Err(CompileError::new(
                format!("{name} does not support end-relative indexing"),
                span,
            ));
        }
        let mut args = self.library_args(name, &[index], &[key], span)?;
        Ok(TypedExpr {
            kind: TypedExprKind::Index {
                target: Box::new(recv),
                index: Box::new(args.remove(0)),
                from_end: false,
            },
            ty,
            unchecked: self.is_unchecked(),
        })
    }
}

impl Type {
    pub(super) fn is_ordered_key(&self) -> bool {
        match self {
            Type::Tuple(fields) => fields.iter().all(Type::is_ordered_key),
            _ => {
                self.is_number()
                    || self.is_bigint()
                    || matches!(self, Bool | Type::Char | Type::Str)
            }
        }
    }

    pub(super) fn is_hash_key(&self) -> bool {
        match self {
            Type::Tuple(fields) => fields.iter().all(Type::is_hash_key),
            Type::Struct(..) | Type::Ptr(_) | Type::Bool | Type::Char | Type::Str => true,
            Type::Collection(name, _) if name == "Pos" => true,
            _ => self.is_int() || self.is_modular(),
        }
    }

    pub(super) fn has_library_default(&self) -> bool {
        match self {
            Type::Collection(n, _) => !matches!(
                n.as_str(),
                "ModInt" | "DSU" | "Fenwick" | "SegTree" | "BitSet"
            ),
            Type::Tuple(fields) => fields.iter().all(Type::has_library_default),
            Type::FixedArray(inner, _) => inner.has_library_default(),
            Type::Ptr(_) | Type::Arena | Type::Allocator | Type::Void => false,
            _ => true,
        }
    }

    pub(super) fn is_modular(&self) -> bool {
        matches!(self, Type::Collection(n, _) if n == "ModInt" || n.starts_with("mod<"))
    }

    pub(super) fn is_bigint(&self) -> bool {
        matches!(self, Type::Collection(n, _) if n == "bigint")
    }

    pub(super) fn supports_arithmetic(&self, op: BinaryOp) -> bool {
        self.is_int()
            || match op {
                BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div => {
                    *self == Type::Float || self.is_modular() || self.is_bigint()
                }
                BinaryOp::Mod => self.is_bigint(),
                _ => false,
            }
    }
}

impl Analyzer {
    pub(super) fn contest_builtin(
        &mut self,
        name: &str,
        args: &[&Expr],
        span: Span,
    ) -> Result<Option<TypedExpr>, CompileError> {
        let array = || Type::Array(Box::new(Int));
        let (group, args, ty) = match name {
            "sqrt" | "floor" | "ceil" | "round" | "parse_float" => {
                let [input] = args else {
                    return Err(CompileError::new(
                        format!("{name} expects one argument"),
                        span,
                    ));
                };
                let param = if name == "parse_float" {
                    self.features.parse_float = true;
                    self.features.uses_str = true;
                    Type::Str
                } else {
                    self.features.float_math = true;
                    Type::Float
                };
                let value = self.check_expr(input, Some(&param))?;
                let value = self
                    .coerce_expr(value, &param)
                    .map_err(|m| CompileError::new(m, input.span))?;
                return Ok(Some(TypedExpr {
                    kind: TypedExprKind::LibraryCall {
                        receiver: None,
                        name: name.into(),
                        args: vec![value],
                    },
                    ty: Type::Float,
                    unchecked: self.is_unchecked(),
                }));
            }
            "has_next" | "flush" => {
                let args = self.library_args(name, args, &[], span)?;
                let ty = if name == "has_next" {
                    self.features.fast_in = true;
                    Bool
                } else {
                    self.features.fast_out = true;
                    Void
                };
                return Ok(Some(TypedExpr {
                    kind: TypedExprKind::LibraryCall {
                        receiver: None,
                        name: name.into(),
                        args,
                    },
                    ty,
                    unchecked: self.is_unchecked(),
                }));
            }
            "isqrt" => ("isqrt", self.library_args(name, args, &[Int], span)?, Int),
            "sort" | "reverse" | "lower_bound" | "upper_bound" => {
                let mutable = matches!(name, "sort" | "reverse");
                if args.len() != if mutable { 1 } else { 2 } {
                    return Err(CompileError::new(
                        format!("wrong argument count for {name}"),
                        span,
                    ));
                }
                let v = self.check_expr(args[0], None)?;
                let Type::Array(t) = &v.ty else {
                    return Err(CompileError::new(format!("{name} requires an array"), span));
                };
                if name != "reverse" && !t.is_ordered_key() {
                    return Err(CompileError::new(
                        format!("cannot order elements of type {}", t.display()),
                        span,
                    ));
                }
                if mutable {
                    self.ensure_assignable(args[0])?;
                    self.mark_var_mutated(args[0]);
                    ("algorithms", vec![v], Void)
                } else {
                    let mut params = self.library_args(
                        name,
                        &args[1..],
                        std::slice::from_ref(t.as_ref()),
                        span,
                    )?;
                    params.insert(0, v);
                    ("algorithms", params, Int)
                }
            }
            "gcd" | "lcm" | "floor_div" | "ceil_div" | "pow" => (
                "math",
                self.library_args(name, args, &[Int, Int], span)?,
                Int,
            ),
            "pow_mod" => (
                "math",
                self.library_args(name, args, &[Int, Int, Int], span)?,
                Int,
            ),
            "popcount" | "clz" | "ctz" => {
                if args.len() != 1 {
                    return Err(CompileError::new(
                        format!("{name} expects one argument"),
                        span,
                    ));
                }
                let x = self.check_expr(args[0], None)?;
                if !matches!(x.ty, Int | Type::U64) {
                    return Err(CompileError::new(
                        format!("{name} expects int or u64"),
                        span,
                    ));
                }
                ("bits", vec![x], Int)
            }
            "regex_match" | "regex_find_all" => {
                let args = self.library_args(name, args, &[Type::Str, Type::Str], span)?;
                let result = if name == "regex_match" {
                    Bool
                } else {
                    Type::Array(Box::new(Type::Str))
                };
                ("regex", args, result)
            }
            "kmp" => (
                "strings",
                self.library_args(name, args, &[Type::Str, Type::Str], span)?,
                array(),
            ),
            "prefix_function" | "z_function" => (
                "strings",
                self.library_args(name, args, &[Type::Str], span)?,
                array(),
            ),
            "chars" => (
                "chars",
                self.library_args(name, args, &[Type::Str], span)?,
                Type::Array(Box::new(Type::Char)),
            ),
            "first_true" | "last_true" => {
                let [l, r, pred] = args else {
                    return Err(CompileError::new(
                        format!("{name} expects (start, end, predicate)"),
                        span,
                    ));
                };
                let mut params = self.library_args(name, &[l, r], &[Int, Int], span)?;
                let expected_pred = Type::Fn(vec![Int], Box::new(Bool));
                let tpred = self.check_expr(pred, Some(&expected_pred))?;
                if tpred.ty != expected_pred {
                    return Err(CompileError::new(
                        format!(
                            "expected a predicate fn(int) -> bool, found {}",
                            tpred.ty.display()
                        ),
                        pred.span,
                    ));
                }
                params.push(tpred);
                ("search", params, Int)
            }
            _ => return Ok(None),
        };
        self.features.contest.insert(group);
        self.record_type_features(&ty);
        Ok(Some(TypedExpr {
            kind: TypedExprKind::LibraryCall {
                receiver: None,
                name: name.into(),
                args,
            },
            ty,
            unchecked: self.is_unchecked(),
        }))
    }
}
