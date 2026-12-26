//! Milestone 4 semantic analysis: `stress` differential testing, `@memo` with
//! effective-immutability analysis, AoC text parsing (`lines`, `blocks`, `scan`,
//! `parse_int`, `trim`, `split`), and `debug(...)`.

use std::collections::HashSet;

use super::*;

impl Analyzer {
    pub(super) fn mark_var_mutated(&mut self, expr: &Expr) {
        if let Some(name) = root_ident(expr) {
            self.record_capture(name, true);
        }
        if self.memo_deps.iter().all(Vec::is_empty) {
            return;
        }
        if let Some(root) = root_ident(expr) {
            for scope_deps in &self.memo_deps {
                for (memo_fn, captured) in scope_deps {
                    if captured.contains(root) {
                        self.memo_dirty
                            .entry(memo_fn.clone())
                            .or_insert_with(|| root.to_string());
                    }
                }
            }
        }
    }

    pub(super) fn check_memo_setup(
        &mut self,
        fn_name: &str,
        params: &[(String, Type)],
        ret_ty: &Type,
        memo_dims: &[Expr],
        body: &[Stmt],
        span: Span,
    ) -> Result<(TypedMemo, HashSet<String>), CompileError> {
        if *ret_ty == Type::Void {
            return Err(CompileError::new(
                format!("@memo function '{}' must return a non-void value", fn_name),
                span,
            ));
        }
        if params.is_empty() {
            return Err(CompileError::new(
                format!(
                    "@memo function '{}' must take at least one parameter",
                    fn_name
                ),
                span,
            ));
        }

        // Collect outer captured variables read or mutated inside the @memo body.
        let mut outer_vars = HashSet::new();
        for scope in &self.scopes {
            for k in scope.keys() {
                outer_vars.insert(k.clone());
            }
        }
        let mut bound: HashSet<String> = params.iter().map(|(n, _)| n.clone()).collect();
        let mut captured_reads = HashSet::new();
        let mut captured_writes = HashSet::new();
        collect_block_rw(
            body,
            &outer_vars,
            &mut bound,
            &mut captured_reads,
            &mut captured_writes,
        );
        if let Some(bad) = captured_writes.iter().next() {
            return Err(CompileError::new(
                format!(
                    "@memo function '{}' mutates captured variable '{}', which can make cached answers stale",
                    fn_name, bad
                ),
                span,
            ));
        }

        let typed_memo = if memo_dims.is_empty() {
            if let Some((name, ty)) = params.iter().find(|(_, ty)| !ty.is_hash_key()) {
                return Err(CompileError::new(
                    format!(
                        "@memo cannot hash parameter '{name}' of type {}",
                        ty.display()
                    ),
                    span,
                ));
            }
            self.features.contest.insert("hash");
            self.features.uses_tuple = true;
            if !ret_ty.has_library_default() {
                return Err(CompileError::new(
                    format!(
                        "dense @memo return type {} has no default value",
                        ret_ty.display()
                    ),
                    span,
                ));
            }
            self.features.uses_vec = true;
            TypedMemo::Hash
        } else {
            if memo_dims.len() != params.len() {
                return Err(CompileError::new(
                    format!(
                        "@memo dense storage on '{}' expects {} dimension(s) to match parameters, found {}",
                        fn_name,
                        params.len(),
                        memo_dims.len()
                    ),
                    span,
                ));
            }
            for (pname, pty) in params {
                if *pty != Type::Int {
                    return Err(CompileError::new(
                        format!(
                            "dense @memo parameter '{}' must have type int, found {}",
                            pname,
                            pty.display()
                        ),
                        span,
                    ));
                }
            }
            if !ret_ty.has_library_default() {
                return Err(CompileError::new(
                    format!(
                        "dense @memo return type {} has no default value",
                        ret_ty.display()
                    ),
                    span,
                ));
            }
            self.features.uses_vec = true;
            self.features.uses_dense_memo = true;
            let mut dims = Vec::with_capacity(memo_dims.len());
            for d in memo_dims {
                let td = self.check_expr(d, Some(&Type::Int))?;
                if td.ty != Type::Int {
                    return Err(CompileError::new(
                        format!("@memo dimension must be int, found {}", td.ty.display()),
                        d.span,
                    ));
                }
                dims.push(td);
            }
            TypedMemo::Dense(dims)
        };

        Ok((typed_memo, captured_reads))
    }

    pub(super) fn check_stress_stmt(
        &mut self,
        iterations: &Expr,
        body: &[Stmt],
        span: Span,
    ) -> Result<TypedStmt, CompileError> {
        let titer = self.check_expr(iterations, Some(&Type::Int))?;
        if titer.ty != Type::Int {
            return Err(CompileError::new(
                format!(
                    "stress iteration count must be int, found {}",
                    titer.ty.display()
                ),
                iterations.span,
            ));
        }
        self.features.uses_stress = true;
        self.features.uses_vec = true;
        self.features.uses_str = true;
        self.stress_depth += 1;
        let saved_loop = self.loop_depth;
        let saved_fn_stack = std::mem::take(&mut self.current_fn_stack);
        self.loop_depth = 0;
        let tbody_res = self.check_block(body);
        self.loop_depth = saved_loop;
        self.current_fn_stack = saved_fn_stack;
        self.stress_depth -= 1;
        let tbody = tbody_res?;
        let _ = span;
        Ok(TypedStmt::StressBlock {
            iterations: titer,
            body: tbody,
        })
    }

    pub(super) fn check_assert_stmt(
        &mut self,
        cond: &Expr,
        span: Span,
    ) -> Result<TypedStmt, CompileError> {
        let eq_pair = if let ExprKind::Binary {
            op: BinaryOp::Eq,
            lhs,
            rhs,
        } = &cond.kind
        {
            if matches!(lhs.kind, ExprKind::NullLit) || matches!(rhs.kind, ExprKind::NullLit) {
                let (other, null_on_left) = if matches!(lhs.kind, ExprKind::NullLit) {
                    (rhs, true)
                } else {
                    (lhs, false)
                };
                let tother = if let ExprKind::Ident(n) = &other.kind {
                    if let Some(vi) = self.lookup_var(n).cloned() {
                        TypedExpr {
                            kind: TypedExprKind::Ident(n.clone()),
                            ty: vi.ty,
                            unchecked: self.is_unchecked(),
                        }
                    } else {
                        self.check_expr(other, None)?
                    }
                } else {
                    self.check_expr(other, None)?
                };
                if !matches!(tother.ty, Type::Optional(_) | Type::Null) {
                    return Err(CompileError::new(
                        format!(
                            "cannot compare non-optional {} with null",
                            tother.ty.display()
                        ),
                        span,
                    ));
                }
                let tnull = TypedExpr {
                    kind: TypedExprKind::NullLit,
                    ty: tother.ty.clone(),
                    unchecked: self.is_unchecked(),
                };
                Some(if null_on_left {
                    (tnull, tother)
                } else {
                    (tother, tnull)
                })
            } else {
                let (mut tl, mut tr) = if matches!(lhs.kind, ExprKind::IntLit(_))
                    && !matches!(rhs.kind, ExprKind::IntLit(_))
                {
                    let r = self.check_expr(rhs, None)?;
                    let l = self.check_expr(lhs, Some(&r.ty))?;
                    (l, r)
                } else {
                    let l = self.check_expr(lhs, None)?;
                    let r = self.check_expr(rhs, Some(&l.ty))?;
                    (l, r)
                };
                if self.stress_depth > 0 {
                    isolate_stress_inputs(&mut tl);
                    isolate_stress_inputs(&mut tr);
                }
                let (tl, tr) = if tl.ty == tr.ty {
                    (tl, tr)
                } else if Self::can_coerce(&tr.ty, &tl.ty) {
                    let target = tl.ty.clone();
                    let c = self
                        .coerce_expr(tr, &target)
                        .map_err(|m| CompileError::new(m, span))?;
                    (tl, c)
                } else if Self::can_coerce(&tl.ty, &tr.ty) {
                    let target = tr.ty.clone();
                    let c = self
                        .coerce_expr(tl, &target)
                        .map_err(|m| CompileError::new(m, span))?;
                    (c, tr)
                } else {
                    return Err(CompileError::new(
                        format!(
                            "assert equality type mismatch: {} vs {}",
                            tl.ty.display(),
                            tr.ty.display()
                        ),
                        span,
                    ));
                };
                Some((tl, tr))
            }
        } else {
            None
        };
        let tcond = if let Some((ref tl, ref tr)) = eq_pair {
            TypedExpr {
                kind: TypedExprKind::Binary {
                    op: BinaryOp::Eq,
                    lhs: Box::new(tl.clone()),
                    rhs: Box::new(tr.clone()),
                },
                ty: Type::Bool,
                unchecked: self.is_unchecked(),
            }
        } else {
            let c = self.check_expr(cond, Some(&Type::Bool))?;
            if c.ty != Type::Bool {
                return Err(CompileError::new(
                    format!("assert condition must be bool, found {}", c.ty.display()),
                    cond.span,
                ));
            }
            c
        };
        self.features.uses_assert = true;
        if self.stress_depth > 0 {
            self.features.uses_stress = true;
            self.features.uses_str = true;
        }
        Ok(TypedStmt::Assert {
            cond: tcond,
            eq_pair,
            in_stress: self.stress_depth > 0,
        })
    }

    pub(super) fn check_m4_call(
        &mut self,
        callee: &str,
        pos_args: &[&Expr],
        span: Span,
    ) -> Result<Option<TypedExpr>, CompileError> {
        let unchecked = self.is_unchecked();
        match callee {
            "random" => {
                if self.stress_depth == 0 {
                    return Err(CompileError::new(
                        "random(...) is only allowed inside a 'stress' block",
                        span,
                    ));
                }
                if pos_args.len() != 1 {
                    return Err(CompileError::new(
                        "random(lo..hi) expects 1 range argument",
                        span,
                    ));
                }
                let ExprKind::Range {
                    start,
                    end,
                    inclusive,
                } = &pos_args[0].kind
                else {
                    return Err(CompileError::new(
                        "random(...) expects a range like 1..20 or 1..=20",
                        pos_args[0].span,
                    ));
                };
                let lo = self.check_expr(start, Some(&Type::Int))?;
                let hi = self.check_expr(end, Some(&Type::Int))?;
                if lo.ty != Type::Int || hi.ty != Type::Int {
                    return Err(CompileError::new("random range bounds must be int", span));
                }
                self.features.uses_stress = true;
                Ok(Some(TypedExpr {
                    kind: TypedExprKind::RandomInt {
                        lo: Box::new(lo),
                        hi: Box::new(hi),
                        inclusive: *inclusive,
                    },
                    ty: Type::Int,
                    unchecked,
                }))
            }
            "random_array" => {
                if self.stress_depth == 0 {
                    return Err(CompileError::new(
                        "random_array(...) is only allowed inside a 'stress' block",
                        span,
                    ));
                }
                if pos_args.len() != 2 {
                    return Err(CompileError::new(
                        "random_array(len, lo..hi) expects 2 arguments",
                        span,
                    ));
                }
                let len = self.check_expr(pos_args[0], Some(&Type::Int))?;
                if len.ty != Type::Int {
                    return Err(CompileError::new(
                        "random_array length must be int",
                        pos_args[0].span,
                    ));
                }
                let ExprKind::Range {
                    start,
                    end,
                    inclusive,
                } = &pos_args[1].kind
                else {
                    return Err(CompileError::new(
                        "random_array second argument must be a range like -100..100",
                        pos_args[1].span,
                    ));
                };
                let lo = self.check_expr(start, Some(&Type::Int))?;
                let hi = self.check_expr(end, Some(&Type::Int))?;
                if lo.ty != Type::Int || hi.ty != Type::Int {
                    return Err(CompileError::new(
                        "random_array range bounds must be int",
                        pos_args[1].span,
                    ));
                }
                self.features.uses_stress = true;
                self.features.uses_vec = true;
                Ok(Some(TypedExpr {
                    kind: TypedExprKind::RandomArray {
                        len: Box::new(len),
                        lo: Box::new(lo),
                        hi: Box::new(hi),
                        inclusive: *inclusive,
                    },
                    ty: Type::Array(Box::new(Type::Int)),
                    unchecked,
                }))
            }
            "lines" => {
                if !pos_args.is_empty() {
                    return Err(CompileError::new("lines() takes no arguments", span));
                }
                self.features.uses_aoc_parse = true;
                self.features.uses_vec = true;
                self.features.uses_str = true;
                Ok(Some(TypedExpr {
                    kind: TypedExprKind::AocLines,
                    ty: Type::Array(Box::new(Type::Str)),
                    unchecked,
                }))
            }
            "blocks" => {
                if !pos_args.is_empty() {
                    return Err(CompileError::new("blocks() takes no arguments", span));
                }
                self.features.uses_aoc_parse = true;
                self.features.uses_vec = true;
                self.features.uses_str = true;
                Ok(Some(TypedExpr {
                    kind: TypedExprKind::AocBlocks,
                    ty: Type::Array(Box::new(Type::Array(Box::new(Type::Str)))),
                    unchecked,
                }))
            }
            "parse_int" => {
                if pos_args.len() != 1 {
                    return Err(CompileError::new("parse_int(s) expects 1 argument", span));
                }
                let s = self.check_expr(pos_args[0], Some(&Type::Str))?;
                if s.ty != Type::Str {
                    return Err(CompileError::new(
                        format!("parse_int expects str, found {}", s.ty.display()),
                        pos_args[0].span,
                    ));
                }
                self.features.uses_aoc_parse = true;
                self.features.uses_str = true;
                Ok(Some(TypedExpr {
                    kind: TypedExprKind::ParseInt(Box::new(s)),
                    ty: Type::Int,
                    unchecked,
                }))
            }
            "scan" => {
                if pos_args.len() != 2 {
                    return Err(CompileError::new(
                        "scan(input, pattern) expects 2 arguments",
                        span,
                    ));
                }
                let input = self.check_expr(pos_args[0], Some(&Type::Str))?;
                if input.ty != Type::Str {
                    return Err(CompileError::new(
                        format!("scan input must be str, found {}", input.ty.display()),
                        pos_args[0].span,
                    ));
                }
                let ExprKind::StrLit(pat) = &pos_args[1].kind else {
                    return Err(CompileError::new(
                        "scan pattern must be a string literal like \"X+{int}, Y+{int}\"",
                        pos_args[1].span,
                    ));
                };
                let (literals, fields) = parse_scan_pattern(pat, pos_args[1].span)?;
                self.features.parse_float |= fields.contains(&Type::Float);
                self.features.uses_aoc_parse = true;
                self.features.uses_str = true;
                let ty = if fields.len() == 1 {
                    fields[0].clone()
                } else {
                    self.features.uses_tuple = true;
                    Type::Tuple(fields.clone())
                };
                self.record_type_features(&ty);
                Ok(Some(TypedExpr {
                    kind: TypedExprKind::Scan {
                        input: Box::new(input),
                        literals,
                        fields,
                    },
                    ty,
                    unchecked,
                }))
            }
            "debug" => {
                self.features.uses_debug = true;
                let mut items = Vec::with_capacity(pos_args.len());
                for arg in pos_args {
                    let ta = self.check_expr(arg, None)?;
                    let label = expr_debug_label(arg);
                    items.push((label, ta));
                }
                Ok(Some(TypedExpr {
                    kind: TypedExprKind::DebugPrint(items),
                    ty: Type::Void,
                    unchecked,
                }))
            }
            _ => Ok(None),
        }
    }

    pub(super) fn check_m4_str_method(
        &mut self,
        trecv: TypedExpr,
        method: &str,
        pos_args: &[&Expr],
        span: Span,
    ) -> Result<Option<TypedExpr>, CompileError> {
        let unchecked = self.is_unchecked();
        match method {
            "trim" => {
                if !pos_args.is_empty() {
                    return Err(CompileError::new("trim() takes no arguments", span));
                }
                self.features.uses_aoc_parse = true;
                self.features.uses_str = true;
                Ok(Some(TypedExpr {
                    kind: TypedExprKind::StrTrim(Box::new(trecv)),
                    ty: Type::Str,
                    unchecked,
                }))
            }
            "split" => {
                self.features.uses_aoc_parse = true;
                self.features.uses_vec = true;
                self.features.uses_str = true;
                if pos_args.is_empty() {
                    Ok(Some(TypedExpr {
                        kind: TypedExprKind::StrSplit {
                            receiver: Box::new(trecv),
                            delim: None,
                        },
                        ty: Type::Array(Box::new(Type::Str)),
                        unchecked,
                    }))
                } else if pos_args.len() == 1 {
                    let d = self.check_expr(pos_args[0], Some(&Type::Str))?;
                    if d.ty != Type::Str {
                        return Err(CompileError::new(
                            format!("split delimiter must be str, found {}", d.ty.display()),
                            pos_args[0].span,
                        ));
                    }
                    Ok(Some(TypedExpr {
                        kind: TypedExprKind::StrSplit {
                            receiver: Box::new(trecv),
                            delim: Some(Box::new(d)),
                        },
                        ty: Type::Array(Box::new(Type::Str)),
                        unchecked,
                    }))
                } else {
                    Err(CompileError::new(
                        "split() expects 0 or 1 delimiter argument",
                        span,
                    ))
                }
            }
            _ => Ok(None),
        }
    }
}

fn parse_scan_pattern(pat: &str, span: Span) -> Result<(Vec<String>, Vec<Type>), CompileError> {
    let mut literals = Vec::new();
    let mut fields = Vec::new();
    let bytes = pat.as_bytes();
    let mut i = 0;
    let mut cur_lit = String::new();
    while i < bytes.len() {
        if bytes[i] == b'{' {
            let start = i + 1;
            let Some(rel_end) = pat[start..].find('}') else {
                return Err(CompileError::new("unclosed '{' in scan pattern", span));
            };
            let ty_name = &pat[start..start + rel_end];
            let ty = match ty_name {
                "int" => Type::Int,
                "u64" => Type::U64,
                "i128" => Type::I128,
                "float" => Type::Float,
                "str" => Type::Str,
                other => {
                    return Err(CompileError::new(
                        format!(
                            "unsupported scan placeholder '{{{}}}' (supported: int, u64, i128, float, str)",
                            other
                        ),
                        span,
                    ));
                }
            };
            literals.push(std::mem::take(&mut cur_lit));
            fields.push(ty);
            i = start + rel_end + 1;
        } else {
            let ch = pat[i..].chars().next().unwrap();
            cur_lit.push(ch);
            i += ch.len_utf8();
        }
    }
    literals.push(cur_lit);
    if fields.is_empty() {
        return Err(CompileError::new(
            "scan pattern must contain at least one placeholder like {int} or {str}",
            span,
        ));
    }
    Ok((literals, fields))
}

fn expr_debug_label(expr: &Expr) -> String {
    match &expr.kind {
        ExprKind::Ident(n) => n.clone(),
        ExprKind::Index { target, index, .. } => {
            format!("{}[{}]", expr_debug_label(target), expr_debug_label(index))
        }
        ExprKind::MethodCall {
            receiver,
            method,
            has_parens: false,
            ..
        } => format!("{}.{}", expr_debug_label(receiver), method),
        ExprKind::IntLit(v) => v.to_string(),
        ExprKind::StrLit(s) => format!("\"{}\"", s),
        _ => "expr".into(),
    }
}

fn root_ident(expr: &Expr) -> Option<&str> {
    match &expr.kind {
        ExprKind::Ident(n) => Some(n.as_str()),
        ExprKind::Index { target, .. } => root_ident(target),
        ExprKind::MethodCall { receiver, .. } => root_ident(receiver),
        ExprKind::Deref(inner) | ExprKind::Unwrap(inner) => root_ident(inner),
        _ => None,
    }
}

fn collect_block_rw(
    stmts: &[Stmt],
    outer: &HashSet<String>,
    bound: &mut HashSet<String>,
    reads: &mut HashSet<String>,
    writes: &mut HashSet<String>,
) {
    let mut local_bound = bound.clone();
    for s in stmts {
        collect_stmt_rw(s, outer, &mut local_bound, reads, writes);
    }
}

fn collect_stmt_rw(
    stmt: &Stmt,
    outer: &HashSet<String>,
    bound: &mut HashSet<String>,
    reads: &mut HashSet<String>,
    writes: &mut HashSet<String>,
) {
    match &stmt.kind {
        StmtKind::VarDecl { name, init, .. } => {
            collect_expr_rw(init, outer, bound, reads, writes);
            bound.insert(name.clone());
        }
        StmtKind::TupleBind { names, init, .. } => {
            collect_expr_rw(init, outer, bound, reads, writes);
            for n in names {
                if !bound.contains(n) && outer.contains(n) {
                    writes.insert(n.clone());
                } else {
                    bound.insert(n.clone());
                }
            }
        }
        StmtKind::Assign { target, op, value } => {
            collect_expr_rw(value, outer, bound, reads, writes);
            if *op == AssignOp::Assign
                && let ExprKind::Ident(n) = &target.kind
            {
                if !bound.contains(n) && outer.contains(n) {
                    writes.insert(n.clone());
                } else {
                    bound.insert(n.clone());
                }
                return;
            }
            if let Some(root) = root_ident(target)
                && !bound.contains(root)
                && outer.contains(root)
            {
                writes.insert(root.to_string());
            }
            collect_expr_rw(target, outer, bound, reads, writes);
        }
        StmtKind::If {
            cond,
            then_body,
            else_body,
        } => {
            collect_expr_rw(cond, outer, bound, reads, writes);
            collect_block_rw(then_body, outer, bound, reads, writes);
            if let Some(eb) = else_body {
                collect_block_rw(eb, outer, bound, reads, writes);
            }
        }
        StmtKind::ForRange {
            var,
            start,
            end,
            body,
            ..
        } => {
            collect_expr_rw(start, outer, bound, reads, writes);
            collect_expr_rw(end, outer, bound, reads, writes);
            let mut inner = bound.clone();
            inner.insert(var.clone());
            collect_block_rw(body, outer, &mut inner, reads, writes);
        }
        StmtKind::ForEach {
            vars,
            iter,
            body,
            mode,
        } => {
            collect_expr_rw(iter, outer, bound, reads, writes);
            if *mode != Mode::Read
                && let Some(n) = root_ident(iter)
                && outer.contains(n)
                && !bound.contains(n)
            {
                writes.insert(n.to_owned());
            }
            let mut inner = bound.clone();
            for v in vars {
                inner.insert(v.clone());
            }
            collect_block_rw(body, outer, &mut inner, reads, writes);
        }
        StmtKind::While { cond, body } => {
            collect_expr_rw(cond, outer, bound, reads, writes);
            collect_block_rw(body, outer, bound, reads, writes);
        }
        StmtKind::UncheckedBlock { body } | StmtKind::StressBlock { body, .. } => {
            collect_block_rw(body, outer, bound, reads, writes);
        }
        StmtKind::Assert { cond } => collect_expr_rw(cond, outer, bound, reads, writes),
        StmtKind::Return(e) => {
            if let Some(ex) = e {
                collect_expr_rw(ex, outer, bound, reads, writes);
            }
        }
        StmtKind::Expr(e) | StmtKind::TailExpr(e) => collect_expr_rw(e, outer, bound, reads, writes),
        StmtKind::FnDecl { params, body, .. } => {
            let mut inner = bound.clone();
            for p in params {
                inner.insert(p.name.clone());
            }
            collect_block_rw(body, outer, &mut inner, reads, writes);
        }
        StmtKind::Break | StmtKind::Continue | StmtKind::StructDecl { .. } => {}
    }
}

pub(super) fn collect_expr_rw(
    expr: &Expr,
    outer: &HashSet<String>,
    bound: &HashSet<String>,
    reads: &mut HashSet<String>,
    writes: &mut HashSet<String>,
) {
    match &expr.kind {
        ExprKind::Ident(n) => {
            if !bound.contains(n) && outer.contains(n) {
                reads.insert(n.clone());
            }
        }
        ExprKind::AddrOf(inner) => {
            if let Some(r) = root_ident(inner)
                && !bound.contains(r)
                && outer.contains(r)
            {
                writes.insert(r.to_string());
            }
            collect_expr_rw(inner, outer, bound, reads, writes);
        }
        ExprKind::Call { callee, args, .. } => {
            if matches!(callee.as_str(), "chmin" | "chmax" | "sort" | "reverse")
                && let Some(first) = args.first()
                && let Some(r) = root_ident(&first.value)
                && !bound.contains(r)
                && outer.contains(r)
            {
                writes.insert(r.to_string());
            }
            for a in args {
                if a.mode != Mode::Read
                    && let Some(n) = root_ident(&a.value)
                    && outer.contains(n)
                    && !bound.contains(n)
                {
                    writes.insert(n.to_owned());
                }
                collect_expr_rw(&a.value, outer, bound, reads, writes);
            }
        }
        ExprKind::MethodCall {
            receiver,
            method,
            args,
            ..
        } => {
            if matches!(
                method.as_str(),
                "push"
                    | "pop"
                    | "sort"
                    | "push_front"
                    | "push_back"
                    | "pop_front"
                    | "pop_back"
                    | "insert"
                    | "remove"
                    | "clear"
                    | "set"
                    | "add"
                    | "unite"
                    | "flip"
                    | "reset"
                    | "new"
                    | "free"
            ) && let Some(r) = root_ident(receiver)
                && !bound.contains(r)
                && outer.contains(r)
            {
                writes.insert(r.to_string());
            }
            collect_expr_rw(receiver, outer, bound, reads, writes);
            for a in args {
                if a.mode != Mode::Read
                    && let Some(n) = root_ident(&a.value)
                    && outer.contains(n)
                    && !bound.contains(n)
                {
                    writes.insert(n.to_owned());
                }
                collect_expr_rw(&a.value, outer, bound, reads, writes);
            }
        }
        ExprKind::Unary { expr, .. }
        | ExprKind::Deref(expr)
        | ExprKind::Unwrap(expr)
        | ExprKind::OptField { receiver: expr, .. }
        | ExprKind::Cast { expr, .. } => collect_expr_rw(expr, outer, bound, reads, writes),
        ExprKind::Binary { lhs, rhs, .. }
        | ExprKind::Coalesce { lhs, rhs }
        | ExprKind::Range {
            start: lhs,
            end: rhs,
            ..
        } => {
            collect_expr_rw(lhs, outer, bound, reads, writes);
            collect_expr_rw(rhs, outer, bound, reads, writes);
        }
        ExprKind::If {
            cond,
            then_body,
            else_body,
        } => {
            collect_expr_rw(cond, outer, bound, reads, writes);
            let mut tb = bound.clone();
            let mut eb = bound.clone();
            collect_block_rw(then_body, outer, &mut tb, reads, writes);
            collect_block_rw(else_body, outer, &mut eb, reads, writes);
        }
        ExprKind::Lambda { params, body, .. } => {
            let mut lb = bound.clone();
            for p in params {
                if p.name != "_" {
                    lb.insert(p.name.clone());
                }
            }
            collect_block_rw(body, outer, &mut lb, reads, writes);
        }
        ExprKind::Index { target, index, .. } => {
            collect_expr_rw(target, outer, bound, reads, writes);
            collect_expr_rw(index, outer, bound, reads, writes);
        }
        ExprKind::Format(parts) => {
            for e in parts.iter().filter_map(|p| p.value()) {
                collect_expr_rw(e, outer, bound, reads, writes);
            }
        }
        ExprKind::ArrayLit(es) | ExprKind::TupleLit(es) => {
            for e in es {
                collect_expr_rw(e, outer, bound, reads, writes);
            }
        }
        ExprKind::ArrayRepeat { value, count } => {
            collect_expr_rw(value, outer, bound, reads, writes);
            collect_expr_rw(count, outer, bound, reads, writes);
        }
        ExprKind::StructLit { fields, .. } => {
            for (_, e) in fields {
                collect_expr_rw(e, outer, bound, reads, writes);
            }
        }
        _ => {}
    }
}

// Differential assertions must not let a mutating contestant function change
// the input seen by the reference implementation or subsequent assertions.
fn isolate_stress_inputs(expr: &mut TypedExpr) {
    let TypedExprKind::Call { args, .. } = &mut expr.kind else {
        return;
    };
    for arg in args {
        if !arg.ty.is_ref_param()
            || matches!(arg.ty, Type::Arena)
            || matches!(&arg.ty, Type::Collection(name, _) if name == "Pool")
        {
            continue;
        }
        if matches!(
            arg.kind,
            TypedExprKind::Ident(_)
                | TypedExprKind::Index { .. }
                | TypedExprKind::FieldAccess { .. }
                | TypedExprKind::Deref(_)
        ) {
            arg.kind = TypedExprKind::MethodCall {
                receiver: Box::new(arg.clone()),
                method: MethodKind::StressCopy,
                args: Vec::new(),
            };
        }
    }
}
