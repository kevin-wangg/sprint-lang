//! Ownership of local collection bindings and scoped borrows.
use super::*;

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Binding {
    pub borrowed: bool,
    pub moved: bool,
    pub iterating: Option<Mode>,
}

impl VarInfo {
    pub(super) fn parameter(ty: &Type, mode: Mode) -> Self {
        let borrowed = ty.is_ref_param() && mode != Mode::Move;
        Self {
            ty: ty.clone(),
            mutable: !borrowed || mode == Mode::Mut,
            state: Binding {
                borrowed,
                ..Binding::default()
            },
        }
    }
}

fn root(expr: &Expr) -> Option<&str> {
    match &expr.kind {
        ExprKind::Ident(n) => Some(n),
        ExprKind::Index { target, .. } => root(target),
        ExprKind::MethodCall {
            receiver, method, ..
        } if method == "last" => root(receiver),
        ExprKind::MethodCall {
            receiver,
            has_parens: false,
            ..
        } => root(receiver),
        _ => None,
    }
}

pub(super) type Moves = HashSet<(usize, String)>;

impl Analyzer {
    fn binding_mut(&mut self, name: &str) -> Option<&mut VarInfo> {
        self.scopes.iter_mut().rev().find_map(|s| s.get_mut(name))
    }

    pub(super) fn moves(&self) -> Moves {
        self.scopes
            .iter()
            .enumerate()
            .flat_map(|(i, s)| {
                s.iter()
                    .filter(|(_, v)| v.state.moved)
                    .map(move |(n, _)| (i, n.clone()))
            })
            .collect()
    }

    pub(super) fn restore_moves(&mut self, moves: &Moves) {
        for scope in &mut self.scopes {
            for v in scope.values_mut() {
                v.state.moved = false;
            }
        }
        for (i, name) in moves {
            if let Some(v) = self.scopes[*i].get_mut(name) {
                v.state.moved = true;
            }
        }
    }

    pub(super) fn finish_loop(&mut self, before: Moves, span: Span) -> Result<(), CompileError> {
        if let Some((_, name)) = self.moves().difference(&before).next() {
            return Err(CompileError::new(
                format!(
                    "'{name}' could be moved again on the next iteration; use .copy() or reinitialize it"
                ),
                span,
            ));
        }
        self.restore_moves(&before);
        Ok(())
    }

    pub(super) fn reinitialize(&mut self, target: &Expr) {
        if let ExprKind::Ident(name) = &target.kind
            && let Some(v) = self.binding_mut(name)
        {
            v.state.moved = false;
        }
    }

    pub(super) fn take_owner(
        &mut self,
        value: TypedExpr,
        span: Span,
    ) -> Result<TypedExpr, CompileError> {
        if !value.ty.is_ref_param() {
            return Ok(value);
        }
        let TypedExprKind::Ident(name) = &value.kind else {
            if value.has_stable_storage() {
                return Err(CompileError::new(
                    "cannot move out of a borrowed element or field; use .copy()",
                    span,
                ));
            }
            return Ok(value);
        };
        let i = self
            .scopes
            .iter()
            .rposition(|s| s.contains_key(name))
            .unwrap();
        let v = self.scopes[i].get_mut(name).unwrap();
        if v.state.borrowed
            || v.state.iterating.is_some()
            || self.function_bases.last().is_some_and(|&base| i < base)
        {
            return Err(CompileError::new(
                format!("cannot move borrowed collection '{name}'; use .copy()"),
                span,
            ));
        }
        if v.state.moved {
            return Err(CompileError::new(
                format!("use of moved value '{name}'"),
                span,
            ));
        }
        v.state.moved = true;
        let ty = value.ty.clone();
        let unchecked = value.unchecked;
        Ok(TypedExpr {
            kind: TypedExprKind::Unary {
                op: UnaryOp::Move,
                expr: Box::new(value),
            },
            ty,
            unchecked,
        })
    }

    // A branch ending in break/continue does not reach the ordinary
    // branch merge. Check its outer bindings before discarding its state.
    pub(super) fn check_loop_exit(&self, span: Span) -> Result<(), CompileError> {
        let (base, entry) = self.loop_entries.last().unwrap();
        if let Some((_, name)) = self.moves().difference(entry).find(|(i, _)| i < base) {
            return Err(CompileError::new(
                format!(
                    "'{name}' was moved in this loop; reinitialize it before leaving the iteration"
                ),
                span,
            ));
        }
        Ok(())
    }

    pub(super) fn check_modes(
        &mut self,
        args: &[CallArg],
        modes: &[Mode],
    ) -> Result<(), CompileError> {
        let mut used = HashMap::new();
        for (arg, &expected) in args.iter().zip(modes) {
            if arg.mode != expected {
                let hint = if expected == Mode::Read {
                    "no modifier"
                } else {
                    expected.prefix().trim()
                };
                return Err(CompileError::new(
                    format!("expected {hint} for this argument"),
                    arg.span,
                ));
            }
            if let Some(n) = root(&arg.value) {
                if let Some(prev) = used.insert(n, arg.mode)
                    && (prev != Mode::Read || arg.mode != Mode::Read)
                {
                    return Err(CompileError::new(
                        format!("conflicting borrows of '{n}' in one call"),
                        arg.span,
                    ));
                }
                if arg.mode == Mode::Mut {
                    self.ensure_assignable(&arg.value)?;
                    self.mark_var_mutated(&arg.value);
                }
            } else if arg.mode == Mode::Mut {
                return Err(CompileError::new(
                    "mut requires an assignable argument",
                    arg.span,
                ));
            }
        }
        // C++ can evaluate arguments in either order. A nested call must
        // not invalidate another argument before the callee runs.
        if args.len() > 1 && !used.is_empty() {
            let names = used.keys().map(|n| n.to_string()).collect();
            for arg in args {
                let mut reads = HashSet::new();
                let mut writes = HashSet::new();
                m4::collect_expr_rw(&arg.value, &names, &HashSet::new(), &mut reads, &mut writes);
                for (name, mode) in &used {
                    if root(&arg.value) != Some(*name)
                        && (writes.contains(*name)
                            || (*mode == Mode::Move && reads.contains(*name)))
                    {
                        return Err(CompileError::new(
                            format!("conflicting borrows of '{name}' in one call"),
                            arg.span,
                        ));
                    }
                }
            }
        }
        Ok(())
    }

    pub(super) fn pass_arg(
        &mut self,
        value: TypedExpr,
        mode: Mode,
        span: Span,
    ) -> Result<TypedExpr, CompileError> {
        if mode == Mode::Move {
            self.take_owner(value, span)
        } else {
            Ok(value)
        }
    }

    pub(super) fn lock_iter(&mut self, iter: &Expr, mode: Mode) -> Option<(String, Option<Mode>)> {
        if mode == Mode::Move {
            return None;
        }
        let name = root(iter)?;
        let v = self.binding_mut(name)?;
        Some((name.to_owned(), v.state.iterating.replace(mode)))
    }

    pub(super) fn unlock_iter(&mut self, lock: Option<(String, Option<Mode>)>) {
        if let Some((name, old)) = lock {
            self.binding_mut(&name).unwrap().state.iterating = old;
        }
    }
}

// Scope index and name identify the original binding even when a caller shadows it.
// A true entry means that the closure can write through the capture.
pub(super) type Captures = HashMap<(usize, String), bool>;

pub(super) fn source_name(expr: &TypedExpr) -> Option<&str> {
    match &expr.kind {
        TypedExprKind::Ident(name) => Some(name),
        TypedExprKind::Unary {
            op: UnaryOp::Move,
            expr,
        } => source_name(expr),
        _ => None,
    }
}

impl Analyzer {
    pub(super) fn record_capture(&mut self, name: &str, write: bool) {
        if self.capture_stack.is_empty() {
            return;
        }
        if let Some(i) = self.scopes.iter().rposition(|s| s.contains_key(name)) {
            self.track_capture(i, name, write);
        }
    }

    fn track_capture(&mut self, i: usize, name: &str, write: bool) {
        if self.function_bases.last().is_some_and(|&base| i < base)
            && let Some(captures) = self.capture_stack.last_mut()
        {
            *captures.entry((i, name.to_owned())).or_default() |= write;
        }
    }

    pub(super) fn check_captures(
        &mut self,
        captures: &Captures,
        args: &[CallArg],
        span: Span,
    ) -> Result<(), CompileError> {
        for ((i, name), &write) in captures {
            let state = self.scopes[*i][name].state;
            if state.moved {
                return Err(CompileError::new(
                    format!("call uses moved capture '{name}'"),
                    span,
                ));
            }
            if state.iterating == Some(Mode::Mut) || (write && state.iterating.is_some()) {
                return Err(CompileError::new(
                    format!("call conflicts with iteration over '{name}'"),
                    span,
                ));
            }
            if self.scopes[*i][name].ty.is_ref_param()
                && args.iter().any(|arg| {
                    (write || arg.mode != Mode::Read)
                        && root(&arg.value) == Some(name.as_str())
                        && self.scopes.iter().rposition(|s| s.contains_key(name)) == Some(*i)
                })
            {
                return Err(CompileError::new(
                    format!("argument conflicts with captured collection '{name}'"),
                    span,
                ));
            }
            self.track_capture(*i, name, write);
        }
        Ok(())
    }
}

// Indexing a temporary vector yields an owned element. A reference to
// that element cannot be saved in a suspended recursive call.
impl TypedExpr {
    pub(crate) fn has_stable_storage(&self) -> bool {
        match &self.kind {
            TypedExprKind::Ident(_) | TypedExprKind::Deref(_) => true,
            TypedExprKind::Index { target, .. } => {
                matches!(target.ty, Type::Ptr(_)) || target.has_stable_storage()
            }
            TypedExprKind::FieldAccess {
                receiver, via_ptr, ..
            } => *via_ptr || receiver.has_stable_storage(),
            TypedExprKind::MethodCall {
                receiver,
                method: MethodKind::Last,
                ..
            } => receiver.has_stable_storage(),
            _ => false,
        }
    }
}
