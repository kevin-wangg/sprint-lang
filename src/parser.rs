use crate::ast::*;
use crate::format::{FormatPart, FormatSpec};
use crate::lexer::{Token, TokenKind};
use crate::span::{CompileError, Span};

pub struct Parser {
    tokens: Vec<Token>,
    pos: usize,
    allow_struct_lit: bool,
}

pub fn parse(tokens: Vec<Token>) -> Result<Program, CompileError> {
    // A generic close may be followed by another close or by assignment.
    // Keep backtracking in try_parse_generic_args_raw position-only.
    let tokens = if tokens
        .iter()
        .any(|t| matches!(t.kind, TokenKind::Shr | TokenKind::GtEq))
    {
        let mut split = Vec::with_capacity(tokens.len());
        for t in tokens {
            if matches!(t.kind, TokenKind::Shr | TokenKind::GtEq) {
                let mid = t.span.start + 1;
                split.push(Token {
                    kind: TokenKind::Gt,
                    span: Span::new(t.span.start, mid),
                });
                let kind = if t.kind == TokenKind::Shr {
                    TokenKind::Gt
                } else {
                    TokenKind::Eq
                };
                split.push(Token {
                    kind,
                    span: Span::new(mid, t.span.end),
                });
            } else {
                split.push(t);
            }
        }
        split
    } else {
        tokens
    };
    let mut p = Parser {
        tokens,
        pos: 0,
        allow_struct_lit: true,
    };
    let mut stmts = Vec::new();
    p.skip_semis();
    while !p.at(&TokenKind::Eof) {
        let stmt = p.parse_stmt()?;
        if stmt_needs_semi(&stmt) {
            p.expect(&TokenKind::Semi, "expected ';' after statement")?;
        }
        stmts.push(stmt);
        p.skip_semis();
    }
    Ok(Program { stmts })
}

fn stmt_needs_semi(stmt: &Stmt) -> bool {
    !matches!(
        stmt.kind,
        StmtKind::StructDecl { .. }
            | StmtKind::FnDecl { .. }
            | StmtKind::If { .. }
            | StmtKind::ForRange { .. }
            | StmtKind::ForEach { .. }
            | StmtKind::While { .. }
            | StmtKind::UncheckedBlock { .. }
            | StmtKind::StressBlock { .. }
            | StmtKind::Expr(Expr {
                kind: ExprKind::If { .. },
                ..
            })
    )
}

impl Parser {
    fn peek(&self) -> &Token {
        &self.tokens[self.pos.min(self.tokens.len() - 1)]
    }

    fn peek_at(&self, offset: usize) -> &Token {
        &self.tokens[(self.pos + offset).min(self.tokens.len() - 1)]
    }

    fn at(&self, kind: &TokenKind) -> bool {
        &self.peek().kind == kind
    }

    fn bump(&mut self) -> Token {
        let tok = self.peek().clone();
        if self.pos + 1 < self.tokens.len() {
            self.pos += 1;
        }
        tok
    }

    fn skip_newlines(&mut self) {}

    fn skip_semis(&mut self) {
        while self.at(&TokenKind::Semi) {
            self.bump();
        }
    }

    fn expect(&mut self, expected: &TokenKind, msg: &str) -> Result<Token, CompileError> {
        if self.at(expected) {
            Ok(self.bump())
        } else {
            Err(CompileError::new(
                format!("{}, found {:?}", msg, self.peek().kind),
                self.peek().span,
            ))
        }
    }

    fn expect_ident(&mut self, msg: &str) -> Result<(String, Span), CompileError> {
        match &self.peek().kind {
            TokenKind::Ident(s) => {
                let s = s.clone();
                let span = self.bump().span;
                Ok((s, span))
            }
            _ => Err(CompileError::new(
                format!("{}, found {:?}", msg, self.peek().kind),
                self.peek().span,
            )),
        }
    }

    fn parse_expr_no_struct_lit(&mut self) -> Result<Expr, CompileError> {
        let prev = self.allow_struct_lit;
        self.allow_struct_lit = false;
        let res = self.parse_expr(0);
        self.allow_struct_lit = prev;
        res
    }

    fn parse_block(&mut self) -> Result<Vec<Stmt>, CompileError> {
        self.parse_block_with_tail(false)
    }

    fn parse_block_with_tail(&mut self, allow_tail: bool) -> Result<Vec<Stmt>, CompileError> {
        let prev = self.allow_struct_lit;
        self.allow_struct_lit = true;
        let res = (|| {
            self.expect(&TokenKind::LBrace, "expected '{'")?;
            self.skip_semis();
            let mut stmts = Vec::new();
            while !self.at(&TokenKind::RBrace) && !self.at(&TokenKind::Eof) {
                let mut stmt = self.parse_stmt()?;
                if stmt_needs_semi(&stmt) {
                    if allow_tail
                        && matches!(stmt.kind, StmtKind::Expr(_))
                        && self.at(&TokenKind::RBrace)
                    {
                        if let StmtKind::Expr(e) = stmt.kind {
                            stmt.kind = StmtKind::TailExpr(e);
                        }
                        stmts.push(stmt);
                        break;
                    }
                    self.expect(&TokenKind::Semi, "expected ';' after statement")?;
                }
                stmts.push(stmt);
                self.skip_semis();
            }
            self.expect(&TokenKind::RBrace, "expected '}'")?;
            Ok(stmts)
        })();
        self.allow_struct_lit = prev;
        res
    }

    fn parse_stmt(&mut self) -> Result<Stmt, CompileError> {
        let start = self.peek().span;
        match &self.peek().kind {
            TokenKind::At => self.parse_attributed_stmt(),
            TokenKind::Struct => self.parse_struct_decl(),
            TokenKind::Fn => self.parse_fn_decl(false, false, None, start),
            TokenKind::Stress => self.parse_stress(),
            TokenKind::Assert => self.parse_assert(),
            TokenKind::Val => self.parse_val_decl(),
            TokenKind::If => self.parse_if(),
            TokenKind::For => self.parse_for(),
            TokenKind::While => self.parse_while(),
            TokenKind::Return => {
                let tok = self.bump();
                if self.at(&TokenKind::Semi)
                    || self.at(&TokenKind::RBrace)
                    || self.at(&TokenKind::Eof)
                {
                    Ok(Stmt {
                        kind: StmtKind::Return(None),
                        span: tok.span,
                    })
                } else {
                    let expr = self.parse_expr(0)?;
                    let span = tok.span.merge(expr.span);
                    Ok(Stmt {
                        kind: StmtKind::Return(Some(expr)),
                        span,
                    })
                }
            }
            TokenKind::Break => {
                let tok = self.bump();
                Ok(Stmt {
                    kind: StmtKind::Break,
                    span: tok.span,
                })
            }
            TokenKind::Continue => {
                let tok = self.bump();
                Ok(Stmt {
                    kind: StmtKind::Continue,
                    span: tok.span,
                })
            }
            _ => self.parse_expr_or_assign_stmt(),
        }
    }

    fn parse_type_params(&mut self) -> Result<Vec<String>, CompileError> {
        if !self.at(&TokenKind::Lt) {
            return Ok(Vec::new());
        }
        self.bump();
        let mut params = Vec::new();
        while !self.at(&TokenKind::Gt) && !self.at(&TokenKind::Eof) {
            let (name, _) = self.expect_ident("expected type parameter name")?;
            params.push(name);
            if self.at(&TokenKind::Comma) {
                self.bump();
            } else {
                break;
            }
        }
        self.expect(&TokenKind::Gt, "expected '>' after type parameters")?;
        Ok(params)
    }

    fn parse_struct_decl(&mut self) -> Result<Stmt, CompileError> {
        let start = self.bump().span;
        let (name, _) = self.expect_ident("expected struct name")?;
        let type_params = self.parse_type_params()?;
        self.skip_newlines();
        self.expect(&TokenKind::LBrace, "expected '{' after struct name")?;
        self.skip_semis();
        let mut fields = Vec::new();
        while !self.at(&TokenKind::RBrace) && !self.at(&TokenKind::Eof) {
            let (fname, fspan) = self.expect_ident("expected field name")?;
            self.expect(&TokenKind::Colon, "expected ':' after field name")?;
            let fty = self.parse_type()?;
            let full = fspan.merge(fty.span);
            fields.push(StructField {
                name: fname,
                ty: fty,
                span: full,
            });
            if self.at(&TokenKind::Comma) {
                self.bump();
            }
            self.skip_semis();
        }
        let end = self.expect(&TokenKind::RBrace, "expected '}'")?;
        Ok(Stmt {
            kind: StmtKind::StructDecl {
                name,
                type_params,
                fields,
            },
            span: start.merge(end.span),
        })
    }

    fn parse_stress(&mut self) -> Result<Stmt, CompileError> {
        let start = self.bump().span;
        let iterations = self.parse_expr_no_struct_lit()?;
        self.skip_newlines();
        let body = self.parse_block()?;
        let end = self.tokens[self.pos.saturating_sub(1)].span;
        Ok(Stmt {
            kind: StmtKind::StressBlock { iterations, body },
            span: start.merge(end),
        })
    }

    fn parse_assert(&mut self) -> Result<Stmt, CompileError> {
        let start = self.bump().span;
        let cond = self.parse_expr(0)?;
        let span = start.merge(cond.span);
        Ok(Stmt {
            kind: StmtKind::Assert { cond },
            span,
        })
    }

    fn parse_attributed_stmt(&mut self) -> Result<Stmt, CompileError> {
        let start = self.peek().span;
        let mut unchecked = false;
        let mut deep = false;
        let mut memo: Option<Vec<Expr>> = None;
        while self.at(&TokenKind::At) {
            let at_tok = self.bump();
            let (attr, attr_span) = self.expect_ident("expected attribute name after '@'")?;
            match attr.as_str() {
                "unchecked" => unchecked = true,
                "deep" => deep = true,
                "memo" => {
                    let mut dims = Vec::new();
                    if self.at(&TokenKind::LParen) {
                        self.bump();
                        self.skip_newlines();
                        while !self.at(&TokenKind::RParen) && !self.at(&TokenKind::Eof) {
                            dims.push(self.parse_expr(0)?);
                            self.skip_newlines();
                            if self.at(&TokenKind::Comma) {
                                self.bump();
                                self.skip_newlines();
                            } else {
                                break;
                            }
                        }
                        self.expect(&TokenKind::RParen, "expected ')' after @memo dimensions")?;
                    }
                    memo = Some(dims);
                }
                _ => {
                    return Err(CompileError::new(
                        format!("unknown attribute '@{}'", attr),
                        at_tok.span.merge(attr_span),
                    ));
                }
            }
            self.skip_newlines();
        }
        if self.at(&TokenKind::Fn) {
            self.parse_fn_decl(unchecked, deep, memo, start)
        } else if unchecked && !deep && memo.is_none() && self.at(&TokenKind::LBrace) {
            let body = self.parse_block()?;
            let end = self.tokens[self.pos.saturating_sub(1)].span;
            Ok(Stmt {
                kind: StmtKind::UncheckedBlock { body },
                span: start.merge(end),
            })
        } else {
            Err(CompileError::new(
                "attributes must precede a 'fn' declaration (or '{ ... }' for '@unchecked')",
                self.peek().span,
            ))
        }
    }

    // Contextual modifiers leave existing identifiers such as move() usable.
    fn parse_mode(&mut self) -> Mode {
        let TokenKind::Ident(name) = &self.peek().kind else {
            return Mode::Read;
        };
        let mode = match name.as_str() {
            "mut" => Mode::Mut,
            "move" => Mode::Move,
            _ => return Mode::Read,
        };
        if !matches!(
            self.peek_at(1).kind,
            TokenKind::Ident(_) | TokenKind::LBracket | TokenKind::StrLit(_)
        ) {
            return Mode::Read;
        }
        self.bump();
        mode
    }

    fn parse_fn_decl(
        &mut self,
        unchecked: bool,
        deep: bool,
        memo: Option<Vec<Expr>>,
        start: Span,
    ) -> Result<Stmt, CompileError> {
        self.expect(&TokenKind::Fn, "expected 'fn'")?;
        let (first, _) = self.expect_ident("expected function name")?;
        let (owner_type, name) = if self.at(&TokenKind::Dot) {
            self.bump();
            let (mname, _) = self.expect_ident("expected method name after '.'")?;
            (Some(first), mname)
        } else {
            (None, first)
        };
        let type_params = self.parse_type_params()?;
        self.expect(&TokenKind::LParen, "expected '('")?;
        self.skip_newlines();
        let mut params = Vec::new();
        while !self.at(&TokenKind::RParen) && !self.at(&TokenKind::Eof) {
            let mode = self.parse_mode();
            let (pname, pspan) = self.expect_ident("expected parameter name")?;
            self.expect(&TokenKind::Colon, "expected ':' after parameter name")?;
            let ty = self.parse_type()?;
            let full_span = pspan.merge(ty.span);
            params.push(Param {
                mode,
                name: pname,
                ty,
                span: full_span,
            });
            self.skip_newlines();
            if self.at(&TokenKind::Comma) {
                self.bump();
                self.skip_newlines();
            } else {
                break;
            }
        }
        self.expect(&TokenKind::RParen, "expected ')'")?;
        let ret_type = if self.at(&TokenKind::Arrow) {
            self.bump();
            Some(self.parse_type()?)
        } else {
            None
        };
        self.skip_newlines();
        let body = self.parse_block_with_tail(true)?;
        let end = self.tokens[self.pos.saturating_sub(1)].span;
        Ok(Stmt {
            kind: StmtKind::FnDecl {
                owner_type,
                name,
                type_params,
                params,
                ret_type,
                body,
                unchecked,
                deep,
                memo,
            },
            span: start.merge(end),
        })
    }

    fn parse_val_decl(&mut self) -> Result<Stmt, CompileError> {
        let start = self.bump().span;
        let (first, _) = self.expect_ident("expected variable name after 'val'")?;
        if self.at(&TokenKind::Comma) {
            let mut names = vec![first];
            while self.at(&TokenKind::Comma) {
                self.bump();
                let (next, _) = self.expect_ident("expected variable name in tuple binding")?;
                names.push(next);
            }
            self.expect(&TokenKind::Eq, "expected '='")?;
            let init = self.parse_expr(0)?;
            let span = start.merge(init.span);
            Ok(Stmt {
                kind: StmtKind::TupleBind {
                    names,
                    mutable: false,
                    init,
                },
                span,
            })
        } else {
            let ty = if self.at(&TokenKind::Colon) {
                self.bump();
                Some(self.parse_type()?)
            } else {
                None
            };
            self.expect(&TokenKind::Eq, "expected '='")?;
            let init = self.parse_expr(0)?;
            let span = start.merge(init.span);
            Ok(Stmt {
                kind: StmtKind::VarDecl {
                    name: first,
                    mutable: false,
                    ty,
                    init,
                },
                span,
            })
        }
    }

    fn parse_if(&mut self) -> Result<Stmt, CompileError> {
        let start = self.bump().span;
        let cond = self.parse_expr_no_struct_lit()?;
        self.skip_newlines();
        let then_body = self.parse_block()?;
        let mut end = self.tokens[self.pos.saturating_sub(1)].span;
        let else_body = if self.at(&TokenKind::Else) {
            self.bump();
            self.skip_newlines();
            if self.at(&TokenKind::If) {
                let elif = self.parse_if()?;
                end = elif.span;
                Some(vec![elif])
            } else {
                let body = self.parse_block()?;
                end = self.tokens[self.pos.saturating_sub(1)].span;
                Some(body)
            }
        } else {
            None
        };
        Ok(Stmt {
            kind: StmtKind::If {
                cond,
                then_body,
                else_body,
            },
            span: start.merge(end),
        })
    }

    fn parse_for(&mut self) -> Result<Stmt, CompileError> {
        let start = self.bump().span;
        let mut vars = Vec::new();
        if self.at(&TokenKind::LParen) {
            self.bump();
            while !self.at(&TokenKind::RParen) && !self.at(&TokenKind::Eof) {
                let (v, _) = self.expect_ident("expected loop variable in tuple pattern")?;
                vars.push(v);
                if self.at(&TokenKind::Comma) {
                    self.bump();
                } else {
                    break;
                }
            }
            self.expect(&TokenKind::RParen, "expected ')' after loop tuple pattern")?;
            if vars.is_empty() {
                return Err(CompileError::new(
                    "for loop pattern must bind at least one variable",
                    start,
                ));
            }
        } else {
            let (first, _) = self.expect_ident("expected loop variable after 'for'")?;
            vars.push(first);
            while self.at(&TokenKind::Comma) {
                self.bump();
                let (next, _) = self.expect_ident("expected loop variable after ','")?;
                vars.push(next);
            }
        }
        self.expect(&TokenKind::In, "expected 'in' after loop variable")?;
        let mode = self.parse_mode();
        let iter_expr = self.parse_expr_no_struct_lit()?;
        if mode != Mode::Read && matches!(iter_expr.kind, ExprKind::Range { .. }) {
            return Err(CompileError::new(
                "range loops do not take ownership modifiers",
                iter_expr.span,
            ));
        }
        self.skip_newlines();
        let body = self.parse_block()?;
        let end = self.tokens[self.pos.saturating_sub(1)].span;
        match iter_expr.kind {
            ExprKind::Range {
                start: s,
                end: e,
                inclusive,
            } => {
                if vars.len() != 1 {
                    return Err(CompileError::new(
                        "cannot destructure integer range in for loop",
                        start,
                    ));
                }
                Ok(Stmt {
                    kind: StmtKind::ForRange {
                        var: vars.pop().unwrap(),
                        start: *s,
                        end: *e,
                        inclusive,
                        body,
                    },
                    span: start.merge(end),
                })
            }
            _ => Ok(Stmt {
                kind: StmtKind::ForEach {
                    mode,
                    vars,
                    iter: iter_expr,
                    body,
                },
                span: start.merge(end),
            }),
        }
    }

    fn parse_while(&mut self) -> Result<Stmt, CompileError> {
        let start = self.bump().span;
        let cond = self.parse_expr_no_struct_lit()?;
        self.skip_newlines();
        let body = self.parse_block()?;
        let end = self.tokens[self.pos.saturating_sub(1)].span;
        Ok(Stmt {
            kind: StmtKind::While { cond, body },
            span: start.merge(end),
        })
    }

    fn parse_expr_or_assign_stmt(&mut self) -> Result<Stmt, CompileError> {
        // Typed declaration: `ident : Type = expr`
        if matches!(self.peek().kind, TokenKind::Ident(_))
            && matches!(self.peek_at(1).kind, TokenKind::Colon)
        {
            let (name, start) = self.expect_ident("expected identifier")?;
            self.bump(); // :
            let ty = self.parse_type()?;
            self.expect(&TokenKind::Eq, "expected '=' after type annotation")?;
            let init = self.parse_expr(0)?;
            let span = start.merge(init.span);
            return Ok(Stmt {
                kind: StmtKind::VarDecl {
                    name,
                    mutable: true,
                    ty: Some(ty),
                    init,
                },
                span,
            });
        }

        // Tuple destructuring: `a, b = expr`
        if matches!(self.peek().kind, TokenKind::Ident(_))
            && matches!(self.peek_at(1).kind, TokenKind::Comma)
        {
            let saved = self.pos;
            let start = self.peek().span;
            let mut names = Vec::new();
            let mut ok = true;
            loop {
                if let TokenKind::Ident(s) = &self.peek().kind {
                    names.push(s.clone());
                    self.bump();
                } else {
                    ok = false;
                    break;
                }
                if self.at(&TokenKind::Comma) {
                    self.bump();
                } else {
                    break;
                }
            }
            if ok && self.at(&TokenKind::Eq) {
                self.bump();
                let init = self.parse_expr(0)?;
                let span = start.merge(init.span);
                return Ok(Stmt {
                    kind: StmtKind::TupleBind {
                        names,
                        mutable: true,
                        init,
                    },
                    span,
                });
            }
            self.pos = saved;
        }

        let expr = self.parse_expr(0)?;
        let assign_op = match self.peek().kind {
            TokenKind::Eq => Some(AssignOp::Assign),
            TokenKind::PlusEq => Some(AssignOp::AddAssign),
            TokenKind::MinusEq => Some(AssignOp::SubAssign),
            TokenKind::StarEq => Some(AssignOp::MulAssign),
            TokenKind::SlashEq => Some(AssignOp::DivAssign),
            TokenKind::PercentEq => Some(AssignOp::ModAssign),
            _ => None,
        };
        if let Some(op) = assign_op {
            self.bump();
            let value = self.parse_expr(0)?;
            let span = expr.span.merge(value.span);
            Ok(Stmt {
                kind: StmtKind::Assign {
                    target: expr,
                    op,
                    value,
                },
                span,
            })
        } else {
            let span = expr.span;
            Ok(Stmt {
                kind: StmtKind::Expr(expr),
                span,
            })
        }
    }

    fn parse_type_arg(&mut self) -> Result<TypeArg, CompileError> {
        if let TokenKind::IntLit(v) = self.peek().kind {
            let span = self.bump().span;
            let iv = i128::try_from(v)
                .map_err(|_| CompileError::new("integer type argument overflows i128", span))?;
            Ok(TypeArg::ConstInt(iv, span))
        } else {
            Ok(TypeArg::Type(self.parse_type()?))
        }
    }

    fn parse_type(&mut self) -> Result<TypeExpr, CompileError> {
        let start = self.peek().span;
        let mut base = match &self.peek().kind {
            TokenKind::Star => {
                self.bump();
                let inner = self.parse_type_no_opt()?;
                let span = start.merge(inner.span);
                TypeExpr {
                    kind: TypeExprKind::Ptr(Box::new(inner)),
                    span,
                }
            }
            _ => self.parse_type_atom()?,
        };
        // Postfix optional `?` (e.g., `*Node?`, `int?`)
        while self.at(&TokenKind::Question) {
            let q = self.bump();
            let span = base.span.merge(q.span);
            base = TypeExpr {
                kind: TypeExprKind::Optional(Box::new(base)),
                span,
            };
        }
        Ok(base)
    }

    fn parse_type_no_opt(&mut self) -> Result<TypeExpr, CompileError> {
        let start = self.peek().span;
        if self.at(&TokenKind::Star) {
            self.bump();
            let inner = self.parse_type_no_opt()?;
            let span = start.merge(inner.span);
            return Ok(TypeExpr {
                kind: TypeExprKind::Ptr(Box::new(inner)),
                span,
            });
        }
        self.parse_type_atom()
    }

    fn parse_type_atom(&mut self) -> Result<TypeExpr, CompileError> {
        let start = self.peek().span;
        match &self.peek().kind {
            TokenKind::LBracket => {
                self.bump();
                let inner = self.parse_type()?;
                if self.at(&TokenKind::Semi) {
                    self.bump();
                    let len = match self.peek().kind {
                        TokenKind::IntLit(n) => {
                            let span = self.bump().span;
                            usize::try_from(n).map_err(|_| {
                                CompileError::new("fixed array length is too large", span)
                            })?
                        }
                        _ => {
                            return Err(CompileError::new(
                                "expected non-negative integer length in fixed array type [T; N]",
                                self.peek().span,
                            ));
                        }
                    };
                    let end =
                        self.expect(&TokenKind::RBracket, "expected ']' in fixed array type")?;
                    Ok(TypeExpr {
                        kind: TypeExprKind::FixedArray(Box::new(inner), len),
                        span: start.merge(end.span),
                    })
                } else {
                    let end = self.expect(&TokenKind::RBracket, "expected ']' in array type")?;
                    Ok(TypeExpr {
                        kind: TypeExprKind::Array(Box::new(inner)),
                        span: start.merge(end.span),
                    })
                }
            }
            TokenKind::LParen => {
                self.bump();
                let mut elems = Vec::new();
                while !self.at(&TokenKind::RParen) && !self.at(&TokenKind::Eof) {
                    elems.push(self.parse_type()?);
                    if self.at(&TokenKind::Comma) {
                        self.bump();
                    } else {
                        break;
                    }
                }
                let end = self.expect(&TokenKind::RParen, "expected ')' in tuple type")?;
                Ok(TypeExpr {
                    kind: TypeExprKind::Tuple(elems),
                    span: start.merge(end.span),
                })
            }
            TokenKind::Fn => {
                self.bump();
                self.expect(
                    &TokenKind::LParen,
                    "expected '(' after 'fn' in function type",
                )?;
                let mut params = Vec::new();
                while !self.at(&TokenKind::RParen) && !self.at(&TokenKind::Eof) {
                    params.push(self.parse_type()?);
                    if self.at(&TokenKind::Comma) {
                        self.bump();
                    } else {
                        break;
                    }
                }
                let rparen = self.expect(&TokenKind::RParen, "expected ')' in function type")?;
                let (ret, end) = if self.at(&TokenKind::Arrow) {
                    self.bump();
                    let r = self.parse_type()?;
                    let s = r.span;
                    (r, s)
                } else {
                    (
                        TypeExpr {
                            kind: TypeExprKind::Named("void".into()),
                            span: rparen.span,
                        },
                        rparen.span,
                    )
                };
                Ok(TypeExpr {
                    kind: TypeExprKind::Fn {
                        params,
                        ret: Box::new(ret),
                    },
                    span: start.merge(end),
                })
            }
            TokenKind::Ident(name) => {
                let name = name.clone();
                let tok = self.bump();
                if self.at(&TokenKind::Lt) {
                    self.bump();
                    let mut args = Vec::new();
                    while !self.at(&TokenKind::Gt) && !self.at(&TokenKind::Eof) {
                        args.push(self.parse_type_arg()?);
                        if self.at(&TokenKind::Comma) {
                            self.bump();
                        } else {
                            break;
                        }
                    }
                    let end =
                        self.expect(&TokenKind::Gt, "expected '>' after generic type arguments")?;
                    if name == "Vec"
                        && args.len() == 1
                        && matches!(args[0], TypeArg::Type(_))
                        && let TypeArg::Type(inner) = args.remove(0)
                    {
                        return Ok(TypeExpr {
                            kind: TypeExprKind::Array(Box::new(inner)),
                            span: tok.span.merge(end.span),
                        });
                    }
                    Ok(TypeExpr {
                        kind: TypeExprKind::Generic { name, args },
                        span: tok.span.merge(end.span),
                    })
                } else {
                    Ok(TypeExpr {
                        kind: TypeExprKind::Named(name),
                        span: tok.span,
                    })
                }
            }
            _ => Err(CompileError::new(
                format!("expected type, found {:?}", self.peek().kind),
                self.peek().span,
            )),
        }
    }

    fn parse_expr(&mut self, min_prec: u8) -> Result<Expr, CompileError> {
        let mut lhs = self.parse_prefix()?;

        loop {
            // `as Type` cast (high precedence, just below postfix)
            if self.at(&TokenKind::As) {
                let cast_prec = 12u8;
                if cast_prec < min_prec {
                    break;
                }
                self.bump();
                let ty = self.parse_type()?;
                let span = lhs.span.merge(ty.span);
                lhs = Expr {
                    kind: ExprKind::Cast {
                        expr: Box::new(lhs),
                        ty,
                    },
                    span,
                };
                continue;
            }

            // `lo..hi` / `lo..=hi` range expressions (for `for i in 0..n`, `random(1..20)`, `random_array(len, -100..100)`)
            if self.at(&TokenKind::DotDot) || self.at(&TokenKind::DotDotEq) {
                let range_prec = 1u8;
                if range_prec < min_prec {
                    break;
                }
                let inclusive = self.at(&TokenKind::DotDotEq);
                self.bump();
                self.skip_newlines();
                let rhs = self.parse_expr(range_prec + 1)?;
                let span = lhs.span.merge(rhs.span);
                lhs = Expr {
                    kind: ExprKind::Range {
                        start: Box::new(lhs),
                        end: Box::new(rhs),
                        inclusive,
                    },
                    span,
                };
                continue;
            }

            // `??` null-coalescing (lowest binary precedence = 1)
            if self.at(&TokenKind::QuestionQuestion) {
                let prec = 1u8;
                if prec < min_prec {
                    break;
                }
                self.bump();
                self.skip_newlines();
                // Right-associative: `a ?? b ?? c` == `a ?? (b ?? c)`
                let rhs = self.parse_expr(prec)?;
                let span = lhs.span.merge(rhs.span);
                lhs = Expr {
                    kind: ExprKind::Coalesce {
                        lhs: Box::new(lhs),
                        rhs: Box::new(rhs),
                    },
                    span,
                };
                continue;
            }

            let Some((op, prec)) = self.infix_op() else {
                break;
            };
            if prec < min_prec {
                break;
            }
            self.bump();
            if matches!(op, BinaryOp::Shr | BinaryOp::Ge) {
                self.bump();
            }
            self.skip_newlines();
            let rhs = self.parse_expr(prec + 1)?;
            let span = lhs.span.merge(rhs.span);
            lhs = Expr {
                kind: ExprKind::Binary {
                    op,
                    lhs: Box::new(lhs),
                    rhs: Box::new(rhs),
                },
                span,
            };
        }

        Ok(lhs)
    }

    fn infix_op(&self) -> Option<(BinaryOp, u8)> {
        match self.peek().kind {
            TokenKind::PipePipe => Some((BinaryOp::Or, 2)),
            TokenKind::AmpAmp => Some((BinaryOp::And, 3)),
            TokenKind::EqEq => Some((BinaryOp::Eq, 4)),
            TokenKind::BangEq => Some((BinaryOp::Ne, 4)),
            TokenKind::Lt => Some((BinaryOp::Lt, 5)),
            TokenKind::LtEq => Some((BinaryOp::Le, 5)),
            TokenKind::Gt if self.peek().span.end == self.peek_at(1).span.start => {
                match self.peek_at(1).kind {
                    TokenKind::Gt => Some((BinaryOp::Shr, 9)),
                    TokenKind::Eq => Some((BinaryOp::Ge, 5)),
                    _ => Some((BinaryOp::Gt, 5)),
                }
            }
            TokenKind::Gt => Some((BinaryOp::Gt, 5)),
            TokenKind::Pipe => Some((BinaryOp::BitOr, 6)),
            TokenKind::Caret => Some((BinaryOp::BitXor, 7)),
            TokenKind::Amp => Some((BinaryOp::BitAnd, 8)),
            TokenKind::Shl => Some((BinaryOp::Shl, 9)),
            TokenKind::Plus => Some((BinaryOp::Add, 10)),
            TokenKind::Minus => Some((BinaryOp::Sub, 10)),
            TokenKind::Star => Some((BinaryOp::Mul, 11)),
            TokenKind::Slash => Some((BinaryOp::Div, 11)),
            TokenKind::Percent => Some((BinaryOp::Mod, 11)),
            _ => None,
        }
    }

    fn parse_prefix(&mut self) -> Result<Expr, CompileError> {
        let start = self.peek().span;
        if matches!(&self.peek().kind, TokenKind::Ident(n) if n == "move")
            && self.parse_mode() == Mode::Move
        {
            let expr = self.parse_prefix()?;
            return Ok(Expr {
                span: start.merge(expr.span),
                kind: ExprKind::Unary {
                    op: UnaryOp::Move,
                    expr: Box::new(expr),
                },
            });
        }
        match &self.peek().kind {
            TokenKind::Minus => {
                self.bump();
                let expr = self.parse_prefix()?;
                let span = start.merge(expr.span);
                Ok(Expr {
                    kind: ExprKind::Unary {
                        op: UnaryOp::Neg,
                        expr: Box::new(expr),
                    },
                    span,
                })
            }
            TokenKind::Bang => {
                self.bump();
                let expr = self.parse_prefix()?;
                let span = start.merge(expr.span);
                Ok(Expr {
                    kind: ExprKind::Unary {
                        op: UnaryOp::Not,
                        expr: Box::new(expr),
                    },
                    span,
                })
            }
            TokenKind::Tilde => {
                self.bump();
                let expr = self.parse_prefix()?;
                let span = start.merge(expr.span);
                Ok(Expr {
                    kind: ExprKind::Unary {
                        op: UnaryOp::BitNot,
                        expr: Box::new(expr),
                    },
                    span,
                })
            }
            TokenKind::Amp => {
                self.bump();
                let expr = self.parse_prefix()?;
                let span = start.merge(expr.span);
                Ok(Expr {
                    kind: ExprKind::AddrOf(Box::new(expr)),
                    span,
                })
            }
            TokenKind::Star => {
                self.bump();
                let expr = self.parse_prefix()?;
                let span = start.merge(expr.span);
                Ok(Expr {
                    kind: ExprKind::Deref(Box::new(expr)),
                    span,
                })
            }
            _ => self.parse_postfix(),
        }
    }

    fn parse_postfix(&mut self) -> Result<Expr, CompileError> {
        let mut expr = self.parse_primary()?;
        loop {
            if self.at(&TokenKind::LBracket) {
                self.bump();
                self.skip_newlines();
                let from_end = if self.at(&TokenKind::Caret) {
                    self.bump();
                    true
                } else {
                    false
                };
                let prev_allow = self.allow_struct_lit;
                self.allow_struct_lit = true;
                let index_res = self.parse_expr(0);
                self.allow_struct_lit = prev_allow;
                let index = index_res?;
                self.skip_newlines();
                let end = self.expect(&TokenKind::RBracket, "expected ']'")?;
                let span = expr.span.merge(end.span);
                expr = Expr {
                    kind: ExprKind::Index {
                        target: Box::new(expr),
                        index: Box::new(index),
                        from_end,
                    },
                    span,
                };
            } else if self.at(&TokenKind::Dot) {
                self.bump();
                let (method, mspan) =
                    self.expect_ident("expected method or field name after '.'")?;
                let type_args = if self.at(&TokenKind::Lt) {
                    self.try_parse_generic_args_before_lparen()
                        .unwrap_or_default()
                } else {
                    Vec::new()
                };
                if self.at(&TokenKind::LParen) {
                    let (args, end) = self.parse_arg_list()?;
                    let span = expr.span.merge(end);
                    expr = Expr {
                        kind: ExprKind::MethodCall {
                            receiver: Box::new(expr),
                            method,
                            type_args,
                            args,
                            has_parens: true,
                        },
                        span,
                    };
                } else {
                    let span = expr.span.merge(mspan);
                    expr = Expr {
                        kind: ExprKind::MethodCall {
                            receiver: Box::new(expr),
                            method,
                            type_args: Vec::new(),
                            args: Vec::new(),
                            has_parens: false,
                        },
                        span,
                    };
                }
            } else if self.at(&TokenKind::QuestionDot) {
                self.bump();
                let (field, fspan) = self.expect_ident("expected field name after '?.'")?;
                let span = expr.span.merge(fspan);
                expr = Expr {
                    kind: ExprKind::OptField {
                        receiver: Box::new(expr),
                        field,
                    },
                    span,
                };
            } else if self.at(&TokenKind::Bang) {
                let end = self.bump();
                let span = expr.span.merge(end.span);
                expr = Expr {
                    kind: ExprKind::Unwrap(Box::new(expr)),
                    span,
                };
            } else {
                break;
            }
        }
        Ok(expr)
    }

    fn looks_like_struct_lit_brace(&self) -> bool {
        if !self.allow_struct_lit || !self.at(&TokenKind::LBrace) {
            return false;
        }
        if matches!(self.peek_at(1).kind, TokenKind::RBrace) {
            return true;
        }
        matches!(self.peek_at(1).kind, TokenKind::Ident(_))
            && matches!(self.peek_at(2).kind, TokenKind::Colon)
    }

    fn parse_struct_lit(
        &mut self,
        name: String,
        type_args: Vec<TypeArg>,
        start: Span,
    ) -> Result<Expr, CompileError> {
        self.expect(&TokenKind::LBrace, "expected '{'")?;
        self.skip_newlines();
        let mut fields = Vec::new();
        while !self.at(&TokenKind::RBrace) && !self.at(&TokenKind::Eof) {
            let (fname, _) = self.expect_ident("expected field name in struct literal")?;
            self.expect(&TokenKind::Colon, "expected ':' after field name")?;
            let val = self.parse_expr(0)?;
            fields.push((fname, val));
            self.skip_newlines();
            if self.at(&TokenKind::Comma) {
                self.bump();
                self.skip_newlines();
            } else {
                break;
            }
        }
        let end = self.expect(&TokenKind::RBrace, "expected '}'")?;
        Ok(Expr {
            kind: ExprKind::StructLit {
                name,
                type_args,
                fields,
            },
            span: start.merge(end.span),
        })
    }

    fn parse_format(&mut self) -> Result<Expr, CompileError> {
        let start = self.bump().span;
        let mut parts = Vec::new();
        loop {
            let tok = self.bump();
            match tok.kind {
                TokenKind::FormatEnd => {
                    return Ok(Expr {
                        kind: ExprKind::Format(parts),
                        span: start.merge(tok.span),
                    });
                }
                TokenKind::FormatText(text) => parts.push(FormatPart::Text(text)),
                TokenKind::FieldStart => {
                    self.skip_newlines();
                    if matches!(self.peek().kind, TokenKind::FieldEnd { .. }) {
                        return Err(CompileError::new(
                            "empty f-string field",
                            tok.span.merge(self.peek().span),
                        ));
                    }
                    let saved = self.allow_struct_lit;
                    self.allow_struct_lit = true;
                    let value = self.parse_expr(0)?;
                    self.allow_struct_lit = saved;
                    self.skip_newlines();
                    let end = self.bump();
                    let TokenKind::FieldEnd { spec, debug } = end.kind else {
                        return Err(CompileError::new(
                            "expected '}' or a format specifier after expression",
                            end.span,
                        ));
                    };
                    if let Some(label) = debug {
                        parts.push(FormatPart::Text(label));
                    }
                    parts.push(FormatPart::Field {
                        value,
                        spec: FormatSpec::parse(&spec, end.span)?,
                    });
                }
                _ => {
                    return Err(CompileError::new(
                        "expected f-string text or field",
                        tok.span,
                    ));
                }
            }
        }
    }

    fn parse_if_expr(&mut self) -> Result<Expr, CompileError> {
        let start = self.bump().span;
        let cond = self.parse_expr_no_struct_lit()?;
        let then_body = self.parse_block_with_tail(true)?;
        self.expect(&TokenKind::Else, "if expression requires an 'else' branch")?;
        let (else_body, end) = if self.at(&TokenKind::If) {
            let nested = self.parse_if_expr()?;
            let e = nested.span;
            (
                vec![Stmt {
                    kind: StmtKind::TailExpr(nested),
                    span: e,
                }],
                e,
            )
        } else {
            let body = self.parse_block_with_tail(true)?;
            let e = self.tokens[self.pos.saturating_sub(1)].span;
            (body, e)
        };
        Ok(Expr {
            kind: ExprKind::If {
                cond: Box::new(cond),
                then_body,
                else_body,
            },
            span: start.merge(end),
        })
    }

    fn parse_lambda(&mut self) -> Result<Expr, CompileError> {
        let start = self.peek().span;
        let mut params = Vec::new();
        if self.at(&TokenKind::PipePipe) {
            self.bump();
        } else {
            self.expect(&TokenKind::Pipe, "expected '|'")?;
            self.skip_newlines();
            while !self.at(&TokenKind::Pipe) && !self.at(&TokenKind::Eof) {
                let (name, pspan) = self.expect_ident("expected lambda parameter name")?;
                let (ty, end) = if self.at(&TokenKind::Colon) {
                    self.bump();
                    let t = self.parse_type()?;
                    let s = t.span;
                    (Some(t), s)
                } else {
                    (None, pspan)
                };
                params.push(LambdaParam {
                    name,
                    ty,
                    span: pspan.merge(end),
                });
                self.skip_newlines();
                if self.at(&TokenKind::Comma) {
                    self.bump();
                    self.skip_newlines();
                } else {
                    break;
                }
            }
            self.expect(&TokenKind::Pipe, "expected '|' after lambda parameters")?;
        }
        let ret_type = if self.at(&TokenKind::Arrow) {
            self.bump();
            Some(self.parse_type()?)
        } else {
            None
        };
        self.skip_newlines();
        let (body, end) = if self.at(&TokenKind::LBrace) {
            let stmts = self.parse_block_with_tail(true)?;
            let e = self.tokens[self.pos.saturating_sub(1)].span;
            (stmts, e)
        } else {
            let expr = self.parse_expr(0)?;
            let e = expr.span;
            (
                vec![Stmt {
                    kind: StmtKind::TailExpr(expr),
                    span: e,
                }],
                e,
            )
        };
        Ok(Expr {
            kind: ExprKind::Lambda {
                params,
                ret_type,
                body,
            },
            span: start.merge(end),
        })
    }

    fn parse_primary(&mut self) -> Result<Expr, CompileError> {
        let tok = self.peek().clone();
        match tok.kind {
            TokenKind::IntLit(v) => {
                self.bump();
                Ok(Expr {
                    kind: ExprKind::IntLit(v),
                    span: tok.span,
                })
            }
            TokenKind::True => {
                self.bump();
                Ok(Expr {
                    kind: ExprKind::BoolLit(true),
                    span: tok.span,
                })
            }
            TokenKind::False => {
                self.bump();
                Ok(Expr {
                    kind: ExprKind::BoolLit(false),
                    span: tok.span,
                })
            }
            TokenKind::Null => {
                self.bump();
                Ok(Expr {
                    kind: ExprKind::NullLit,
                    span: tok.span,
                })
            }
            TokenKind::FormatStart => self.parse_format(),
            TokenKind::If => self.parse_if_expr(),
            TokenKind::Pipe | TokenKind::PipePipe => self.parse_lambda(),
            TokenKind::FloatLit(s) => {
                self.bump();
                Ok(Expr {
                    kind: ExprKind::FloatLit(s),
                    span: tok.span,
                })
            }
            TokenKind::StrLit(s) => {
                self.bump();
                Ok(Expr {
                    kind: ExprKind::StrLit(s),
                    span: tok.span,
                })
            }
            TokenKind::CharLit(c) => {
                self.bump();
                Ok(Expr {
                    kind: ExprKind::CharLit(c),
                    span: tok.span,
                })
            }
            TokenKind::Ident(name) => {
                self.bump();
                // Disambiguate `ident<T1, T2>(...)` or `ident<T1, T2> { ... }` vs `ident < expr`
                if self.at(&TokenKind::Lt) {
                    let saved = self.pos;
                    if let Some(type_args) = self.try_parse_generic_args_raw() {
                        if self.at(&TokenKind::LParen) {
                            let (args, end) = self.parse_arg_list()?;
                            return Ok(Expr {
                                kind: ExprKind::Call {
                                    callee: name,
                                    type_args,
                                    args,
                                },
                                span: tok.span.merge(end),
                            });
                        }
                        if self.looks_like_struct_lit_brace() {
                            return self.parse_struct_lit(name, type_args, tok.span);
                        }
                        self.pos = saved;
                    }
                }
                if self.looks_like_struct_lit_brace() {
                    return self.parse_struct_lit(name, Vec::new(), tok.span);
                }
                if self.at(&TokenKind::LParen) {
                    let (args, end) = self.parse_arg_list()?;
                    Ok(Expr {
                        kind: ExprKind::Call {
                            callee: name,
                            type_args: Vec::new(),
                            args,
                        },
                        span: tok.span.merge(end),
                    })
                } else {
                    Ok(Expr {
                        kind: ExprKind::Ident(name),
                        span: tok.span,
                    })
                }
            }
            TokenKind::LParen => {
                self.bump();
                self.skip_newlines();
                let prev_allow = self.allow_struct_lit;
                self.allow_struct_lit = true;
                let res = (|| {
                    let first = self.parse_expr(0)?;
                    self.skip_newlines();
                    if self.at(&TokenKind::Comma) {
                        let mut elems = vec![first];
                        while self.at(&TokenKind::Comma) {
                            self.bump();
                            self.skip_newlines();
                            if self.at(&TokenKind::RParen) {
                                break;
                            }
                            elems.push(self.parse_expr(0)?);
                            self.skip_newlines();
                        }
                        let end = self.expect(&TokenKind::RParen, "expected ')'")?;
                        Ok(Expr {
                            kind: ExprKind::TupleLit(elems),
                            span: tok.span.merge(end.span),
                        })
                    } else {
                        let end = self.expect(&TokenKind::RParen, "expected ')'")?;
                        Ok(Expr {
                            kind: first.kind,
                            span: tok.span.merge(end.span),
                        })
                    }
                })();
                self.allow_struct_lit = prev_allow;
                res
            }
            TokenKind::LBracket => {
                self.bump();
                self.skip_newlines();
                if self.at(&TokenKind::RBracket) {
                    let end = self.bump();
                    return Ok(Expr {
                        kind: ExprKind::ArrayLit(Vec::new()),
                        span: tok.span.merge(end.span),
                    });
                }
                let prev_allow = self.allow_struct_lit;
                self.allow_struct_lit = true;
                let res = (|| {
                    let first = self.parse_expr(0)?;
                    self.skip_newlines();
                    if self.at(&TokenKind::Semi) {
                        self.bump();
                        self.skip_newlines();
                        let count = self.parse_expr(0)?;
                        self.skip_newlines();
                        let end = self.expect(&TokenKind::RBracket, "expected ']'")?;
                        Ok(Expr {
                            kind: ExprKind::ArrayRepeat {
                                value: Box::new(first),
                                count: Box::new(count),
                            },
                            span: tok.span.merge(end.span),
                        })
                    } else {
                        let mut elems = vec![first];
                        while self.at(&TokenKind::Comma) {
                            self.bump();
                            self.skip_newlines();
                            if self.at(&TokenKind::RBracket) {
                                break;
                            }
                            elems.push(self.parse_expr(0)?);
                            self.skip_newlines();
                        }
                        let end = self.expect(&TokenKind::RBracket, "expected ']'")?;
                        Ok(Expr {
                            kind: ExprKind::ArrayLit(elems),
                            span: tok.span.merge(end.span),
                        })
                    }
                })();
                self.allow_struct_lit = prev_allow;
                res
            }
            _ => Err(CompileError::new(
                format!("expected expression, found {:?}", tok.kind),
                tok.span,
            )),
        }
    }

    fn try_parse_generic_args_raw(&mut self) -> Option<Vec<TypeArg>> {
        let saved = self.pos;
        if !self.at(&TokenKind::Lt) {
            return None;
        }
        self.bump();
        let mut args = Vec::new();
        loop {
            match self.parse_type_arg() {
                Ok(a) => args.push(a),
                Err(_) => {
                    self.pos = saved;
                    return None;
                }
            }
            if self.at(&TokenKind::Comma) {
                self.bump();
            } else {
                break;
            }
        }
        if self.at(&TokenKind::Gt) {
            self.bump();
            Some(args)
        } else {
            self.pos = saved;
            None
        }
    }

    fn try_parse_generic_args_before_lparen(&mut self) -> Option<Vec<TypeArg>> {
        let saved = self.pos;
        let args = self.try_parse_generic_args_raw()?;
        if self.at(&TokenKind::LParen) {
            Some(args)
        } else {
            self.pos = saved;
            None
        }
    }

    fn parse_arg_list(&mut self) -> Result<(Vec<CallArg>, Span), CompileError> {
        let prev_allow = self.allow_struct_lit;
        self.allow_struct_lit = true;
        let res = (|| {
            self.expect(&TokenKind::LParen, "expected '('")?;
            self.skip_newlines();
            let mut args = Vec::new();
            while !self.at(&TokenKind::RParen) && !self.at(&TokenKind::Eof) {
                if matches!(self.peek().kind, TokenKind::Ident(_))
                    && matches!(self.peek_at(1).kind, TokenKind::Eq)
                {
                    let (name, nspan) = self.expect_ident("expected argument name")?;
                    self.bump(); // =
                    let value = self.parse_expr(0)?;
                    let span = nspan.merge(value.span);
                    args.push(CallArg {
                        mode: Mode::Read,
                        name: Some(name),
                        value,
                        span,
                    });
                } else {
                    let mode = self.parse_mode();
                    let value = self.parse_expr(0)?;
                    let span = value.span;
                    args.push(CallArg {
                        mode,
                        name: None,
                        value,
                        span,
                    });
                }
                self.skip_newlines();
                if self.at(&TokenKind::Comma) {
                    self.bump();
                    self.skip_newlines();
                } else {
                    break;
                }
            }
            let end = self.expect(&TokenKind::RParen, "expected ')'")?;
            Ok((args, end.span))
        })();
        self.allow_struct_lit = prev_allow;
        res
    }
}
