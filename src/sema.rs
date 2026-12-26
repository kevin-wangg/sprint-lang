mod contest;
mod ownership;
use ownership::Binding;
mod m4;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use crate::ast::*;
use crate::format::FormatPart;
use crate::span::{CompileError, Span};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Type {
    Int,
    U64,
    I128,
    Float,
    Bool,
    Char,
    Str,
    Void,
    Arena,
    Allocator,
    Null,
    Collection(String, Vec<Type>),
    Struct(String, Vec<Type>),
    Ptr(Box<Type>),
    Optional(Box<Type>),
    FixedArray(Box<Type>, usize),
    Array(Box<Type>),
    Tuple(Vec<Type>),
    Fn(Vec<Type>, Box<Type>),
}

impl Type {
    pub fn is_int(&self) -> bool {
        matches!(self, Type::Int | Type::U64 | Type::I128)
    }

    pub fn is_number(&self) -> bool {
        self.is_int() || *self == Type::Float
    }

    pub fn is_signed(&self) -> bool {
        matches!(self, Type::Int | Type::I128 | Type::Float)
    }

    pub fn is_print_container(&self) -> bool {
        matches!(self, Type::Array(_) | Type::FixedArray(_, _))
            || matches!(
                self,
                Type::Collection(name, _)
                    if matches!(name.as_str(), "HashMap" | "OrderedMap" | "HashSet" | "OrderedSet")
            )
    }

    fn is_printable_nested(&self) -> bool {
        match self {
            Type::Int
            | Type::U64
            | Type::I128
            | Type::Float
            | Type::Bool
            | Type::Char
            | Type::Str => true,
            Type::Array(inner) | Type::FixedArray(inner, _) => inner.is_printable_nested(),
            Type::Tuple(items) => items.iter().all(Type::is_printable_nested),
            Type::Collection(name, args) => match name.as_str() {
                "HashMap" | "OrderedMap" if args.len() == 2 => {
                    args[0].is_printable_nested() && args[1].is_printable_nested()
                }
                "HashSet" | "OrderedSet" if args.len() == 1 => args[0].is_printable_nested(),
                "Pos" | "bigint" | "ModInt" => true,
                _ if name.starts_with("mod<") => true,
                _ => false,
            },
            _ => false,
        }
    }

    pub fn is_ref_param(&self) -> bool {
        matches!(self, Type::Array(_) | Type::Str | Type::Arena)
            || matches!(self, Type::Collection(name, _) if name != "Pos" && !self.is_modular())
    }

    pub fn is_ptr_optional(&self) -> bool {
        matches!(self, Type::Optional(inner) if matches!(**inner, Type::Ptr(_)))
    }

    pub fn unwrap_optional(&self) -> Option<&Type> {
        match self {
            Type::Optional(inner) => Some(inner),
            _ => None,
        }
    }

    pub fn display(&self) -> String {
        match self {
            Type::Int => "int".into(),
            Type::U64 => "u64".into(),
            Type::I128 => "i128".into(),
            Type::Float => "float".into(),
            Type::Bool => "bool".into(),
            Type::Char => "char".into(),
            Type::Str => "str".into(),
            Type::Void => "void".into(),
            Type::Arena => "Arena".into(),
            Type::Allocator => "Allocator".into(),
            Type::Null => "null".into(),
            Type::Collection(name, args) | Type::Struct(name, args) if args.is_empty() => {
                name.clone()
            }
            Type::Collection(name, args) | Type::Struct(name, args) => format!(
                "{}<{}>",
                name,
                args.iter()
                    .map(Type::display)
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Type::Ptr(inner) => format!("*{}", inner.display()),
            Type::Optional(inner) => format!("{}?", inner.display()),
            Type::FixedArray(inner, n) => format!("[{}; {}]", inner.display(), n),
            Type::Array(inner) => format!("Vec<{}>", inner.display()),
            Type::Tuple(elems) => {
                let inner: Vec<String> = elems.iter().map(|t| t.display()).collect();
                format!("({})", inner.join(", "))
            }
            Type::Fn(params, ret) => {
                let ps: Vec<String> = params.iter().map(Type::display).collect();
                if **ret == Type::Void {
                    format!("fn({})", ps.join(", "))
                } else {
                    format!("fn({}) -> {}", ps.join(", "), ret.display())
                }
            }
        }
    }

    pub fn mangle_key(&self) -> String {
        match self {
            Type::Int => "i64".into(),
            Type::U64 => "u64".into(),
            Type::I128 => "i128".into(),
            Type::Float => "f64".into(),
            Type::Bool => "bool".into(),
            Type::Char => "char".into(),
            Type::Str => "str".into(),
            Type::Void => "void".into(),
            Type::Arena => "Arena".into(),
            Type::Allocator => "Alloc".into(),
            Type::Null => "null".into(),
            Type::Collection(name, _) if name.starts_with("mod<") => {
                format!("mod_{}", &name[4..name.len() - 1])
            }
            Type::Collection(name, args) | Type::Struct(name, args) => {
                if args.is_empty() {
                    name.clone()
                } else {
                    format!(
                        "{}__{}",
                        name,
                        args.iter()
                            .map(Type::mangle_key)
                            .collect::<Vec<_>>()
                            .join("_")
                    )
                }
            }
            Type::Ptr(inner) => format!("ptr_{}", inner.mangle_key()),
            Type::Optional(inner) => format!("opt_{}", inner.mangle_key()),
            Type::FixedArray(inner, n) => format!("arr{}_{}", n, inner.mangle_key()),
            Type::Array(inner) => format!("vec_{}", inner.mangle_key()),
            Type::Tuple(elems) => format!(
                "tup{}_{}_end",
                elems.len(),
                elems
                    .iter()
                    .map(Type::mangle_key)
                    .collect::<Vec<_>>()
                    .join("_")
            ),
            Type::Fn(params, ret) => format!(
                "fn{}_{}_ret_{}_end",
                params.len(),
                params
                    .iter()
                    .map(Type::mangle_key)
                    .collect::<Vec<_>>()
                    .join("_"),
                ret.mangle_key()
            ),
        }
    }
}

#[derive(Debug, Default, Clone)]
pub struct UsedFeatures {
    pub contest: std::collections::BTreeSet<&'static str>,
    pub fast_in: bool,
    pub fast_out: bool,
    pub io_i128: bool,
    pub io_float: bool,
    pub parse_float: bool,
    pub format: bool,
    pub format_float: bool,
    pub float_cast: bool,
    pub float_math: bool,
    pub io_str: bool,
    pub io_u64: bool,
    pub io_bool: bool,
    pub io_char: bool,
    pub chk_add_i64: bool,
    pub chk_sub_i64: bool,
    pub chk_mul_i64: bool,
    pub chk_div_i64: bool,
    pub chk_mod_i64: bool,
    pub chk_neg_i64: bool,
    pub chk_div_u64: bool,
    pub chk_mod_u64: bool,
    pub chk_add_i128: bool,
    pub chk_sub_i128: bool,
    pub chk_mul_i128: bool,
    pub chk_div_i128: bool,
    pub chk_mod_i128: bool,
    pub chk_neg_i128: bool,
    pub unchecked_idx: bool,
    pub chk_idx: bool,
    pub chk_size: bool,
    pub chk_idx_end: bool,
    pub chk_nonempty: bool,
    pub chk_unwrap: bool,
    pub uses_vec: bool,
    pub uses_fixed_array: bool,
    pub uses_optional: bool,
    pub uses_str: bool,
    pub uses_char: bool,
    pub uses_collection_print: bool,
    pub uses_tuple: bool,
    pub uses_minmax: bool,
    pub uses_abs: bool,
    pub uses_deep: bool,
    pub uses_arena: bool,
    pub uses_allocator: bool,
    pub uses_stress: bool,
    pub uses_assert: bool,
    pub uses_dense_memo: bool,
    pub chk_shift: bool,
    pub uses_aoc_parse: bool,
    pub uses_debug: bool,
    pub uses_fn: bool,
}

#[derive(Debug, Clone)]
pub struct TypedStruct {
    pub cpp_name: String,
    pub fields: Vec<(String, Type)>,
    pub drop_fn: Option<String>,
}

#[derive(Debug, Clone)]
pub struct TypedProgram {
    pub structs: Vec<TypedStruct>,
    pub functions: Vec<TypedFn>,
    pub main_stmts: Vec<TypedStmt>,
    pub features: UsedFeatures,
}

#[derive(Debug, Clone)]
pub enum TypedMemo {
    Hash,
    Dense(Vec<TypedExpr>),
}

#[derive(Debug, Clone)]
pub struct TypedFn {
    pub modes: Vec<Mode>,
    pub name: String,
    pub params: Vec<(String, Type)>,
    pub ret_type: Type,
    pub body: Vec<TypedStmt>,
    pub unchecked: bool,
    pub deep: bool,
    pub is_recursive: bool,
    pub memo: Option<TypedMemo>,
}

#[derive(Debug, Clone)]
pub enum TypedStmt {
    LocalFn(TypedFn),
    VarDecl {
        name: String,
        shadows: bool,
        ty: Type,
        init: TypedExpr,
    },
    TupleDecl {
        bindings: Vec<(String, Type, bool)>,
        init: TypedExpr,
    },
    Assign {
        target: TypedExpr,
        op: AssignOp,
        value: TypedExpr,
        unchecked: bool,
    },
    If {
        cond: TypedExpr,
        then_body: Vec<TypedStmt>,
        else_body: Option<Vec<TypedStmt>>,
    },
    ForRange {
        var: String,
        start: TypedExpr,
        end: TypedExpr,
        inclusive: bool,
        body: Vec<TypedStmt>,
    },
    ForEach {
        mode: Mode,
        var: String,
        elem_ty: Type,
        iter: TypedExpr,
        body: Vec<TypedStmt>,
    },
    While {
        cond: TypedExpr,
        body: Vec<TypedStmt>,
    },
    UncheckedBlock {
        body: Vec<TypedStmt>,
    },
    StressBlock {
        iterations: TypedExpr,
        body: Vec<TypedStmt>,
    },
    Assert {
        cond: TypedExpr,
        eq_pair: Option<(TypedExpr, TypedExpr)>,
        in_stress: bool,
    },
    Return(Option<TypedExpr>),
    Break,
    Continue,
    Expr(TypedExpr),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallTarget {
    Global,
    LocalNonRec,
    LocalRecOuter,
    LocalRecSelf,
    DeepSelf,
}

#[derive(Debug, Clone)]
pub struct TypedExpr {
    pub kind: TypedExprKind,
    pub ty: Type,
    pub unchecked: bool,
}

#[derive(Debug, Clone)]
pub enum TypedExprKind {
    LibraryCall {
        receiver: Option<Box<TypedExpr>>,
        name: String,
        args: Vec<TypedExpr>,
    },
    IntLit(i128),
    CharLit(char),
    BoolLit(bool),
    StrLit(String),
    FloatLit(String),
    Format(Vec<FormatPart<TypedExpr>>),
    NullLit,
    HeapAlloc,
    ArenaNew,
    Ident(String),
    StructLit {
        cpp_name: String,
        fields: Vec<(String, TypedExpr)>,
    },
    FieldAccess {
        receiver: Box<TypedExpr>,
        field: String,
        via_ptr: bool,
    },
    OptField {
        receiver: Box<TypedExpr>,
        field: String,
        via_ptr: bool,
        field_is_opt: bool,
    },
    Coalesce {
        lhs: Box<TypedExpr>,
        rhs: Box<TypedExpr>,
    },
    If {
        cond: Box<TypedExpr>,
        then_stmts: Vec<TypedStmt>,
        then_val: Box<TypedExpr>,
        else_stmts: Vec<TypedStmt>,
        else_val: Box<TypedExpr>,
    },
    Lambda {
        params: Vec<(String, Type)>,
        ret_type: Type,
        body: Vec<TypedStmt>,
    },
    Unwrap(Box<TypedExpr>),
    AddrOf(Box<TypedExpr>),
    Deref(Box<TypedExpr>),
    LiftOptional(Box<TypedExpr>),
    ArenaAllocOne {
        arena: Box<TypedExpr>,
        value: Box<TypedExpr>,
    },
    ArenaAllocArray {
        arena: Box<TypedExpr>,
        elem_ty: Type,
        count: Box<TypedExpr>,
    },
    ArenaReset {
        arena: Box<TypedExpr>,
    },
    ArenaToAllocator {
        arena: Box<TypedExpr>,
    },
    AllocOne {
        alloc: Box<TypedExpr>,
        value: Box<TypedExpr>,
    },
    AllocArray {
        alloc: Box<TypedExpr>,
        elem_ty: Type,
        count: Box<TypedExpr>,
    },
    AllocFree {
        alloc: Box<TypedExpr>,
        ptr: Box<TypedExpr>,
        count: Box<TypedExpr>,
    },
    Unary {
        op: UnaryOp,
        expr: Box<TypedExpr>,
    },
    Binary {
        op: BinaryOp,
        lhs: Box<TypedExpr>,
        rhs: Box<TypedExpr>,
    },
    Call {
        callee: String,
        target: CallTarget,
        args: Vec<TypedExpr>,
    },
    ReadScalar(Type),
    ReadTuple(Vec<Type>),
    ReadArray {
        elem_ty: Type,
        count: Box<TypedExpr>,
    },
    Print {
        args: Vec<TypedExpr>,
        newline: bool,
    },
    BuiltinMin(Box<TypedExpr>, Box<TypedExpr>),
    BuiltinMax(Box<TypedExpr>, Box<TypedExpr>),
    BuiltinAbs(Box<TypedExpr>),
    BuiltinChmin(Box<TypedExpr>, Box<TypedExpr>),
    BuiltinChmax(Box<TypedExpr>, Box<TypedExpr>),
    MethodCall {
        receiver: Box<TypedExpr>,
        method: MethodKind,
        args: Vec<TypedExpr>,
    },
    Index {
        target: Box<TypedExpr>,
        index: Box<TypedExpr>,
        from_end: bool,
    },
    ArrayLit(Vec<TypedExpr>),
    FixedArrayRepeat {
        value: Box<TypedExpr>,
        count: usize,
    },
    ArrayRepeat {
        value: Box<TypedExpr>,
        count: Box<TypedExpr>,
    },
    TupleLit(Vec<TypedExpr>),
    Cast {
        expr: Box<ExprTypeCast>,
        target_ty: Type,
    },
    RandomInt {
        lo: Box<TypedExpr>,
        hi: Box<TypedExpr>,
        inclusive: bool,
    },
    RandomArray {
        len: Box<TypedExpr>,
        lo: Box<TypedExpr>,
        hi: Box<TypedExpr>,
        inclusive: bool,
    },
    MemoClear(String),
    AocLines,
    AocBlocks,
    ParseInt(Box<TypedExpr>),
    StrTrim(Box<TypedExpr>),
    StrSplit {
        receiver: Box<TypedExpr>,
        delim: Option<Box<TypedExpr>>,
    },
    Scan {
        input: Box<TypedExpr>,
        literals: Vec<String>,
        fields: Vec<Type>,
    },
    DebugPrint(Vec<(String, TypedExpr)>),
}

#[derive(Debug, Clone)]
pub struct ExprTypeCast {
    pub expr: TypedExpr,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MethodKind {
    Len,
    Empty,
    Push,
    Pop,
    Last,
    Copy,
    StressCopy,
    CopyRange,
    CountPred,
    CountVal,
    Filter,
    Map,
    Min,
    Max,
}

#[derive(Debug, Clone)]
struct VarInfo {
    state: Binding,
    ty: Type,
    mutable: bool,
}

#[derive(Debug, Clone)]
struct FnSig {
    captures: ownership::Captures,
    modes: Vec<Mode>,
    params: Vec<Type>,
    ret: Type,
    is_local: bool,
    deep: bool,
    is_recursive: bool,
    is_memo: bool,
}

#[derive(Debug, Clone)]
struct StructDef {
    type_params: Vec<String>,
    fields: Vec<StructField>,
}

#[derive(Debug, Clone)]
struct FnTemplate {
    key: String, // e.g. "push" or "MyVec.new"
    owner_type: Option<String>,
    name: String,
    type_params: Vec<String>,
    params: Vec<Param>,
    ret_type: Option<TypeExpr>,
    body: Vec<Stmt>,
    unchecked: bool,
    deep: bool,
}

struct Analyzer {
    function_bases: Vec<usize>,
    capture_stack: Vec<ownership::Captures>,
    loop_entries: Vec<(usize, ownership::Moves)>,
    struct_defs: HashMap<String, Rc<StructDef>>,
    instantiated_structs: HashMap<(String, Vec<Type>), TypedStruct>,
    struct_order: Vec<(String, Vec<Type>)>,
    fn_templates: HashMap<String, Rc<FnTemplate>>,
    instantiated_fns: HashMap<(String, Vec<Type>), String>,
    generated_fns: Vec<TypedFn>,
    type_subst: HashMap<String, Type>,
    fn_scopes: Vec<HashMap<String, FnSig>>,
    scopes: Vec<HashMap<String, VarInfo>>,
    narrowed_non_null: Vec<HashSet<String>>,
    current_fn_stack: Vec<(String, Type, bool, bool)>,
    memo_deps: Vec<Vec<(String, HashSet<String>)>>, // per-block list of (memo_fn_name, captured_vars)
    memo_dirty: HashMap<String, String>,            // memo_fn_name -> mutated captured var name
    loop_depth: usize,
    stress_depth: usize,
    unchecked_depth: usize,
    instantiation_depth: usize,
    features: UsedFeatures,
}

pub fn analyze(prog: &Program) -> Result<TypedProgram, CompileError> {
    let mut a = Analyzer {
        function_bases: vec![],
        capture_stack: vec![],
        loop_entries: vec![],
        struct_defs: HashMap::new(),
        instantiated_structs: HashMap::new(),
        struct_order: Vec::new(),
        fn_templates: HashMap::new(),
        instantiated_fns: HashMap::new(),
        generated_fns: Vec::new(),
        type_subst: HashMap::new(),
        fn_scopes: vec![HashMap::new()],
        scopes: vec![HashMap::new()],
        narrowed_non_null: vec![HashSet::new()],
        current_fn_stack: Vec::new(),
        memo_deps: vec![Vec::new()],
        memo_dirty: HashMap::new(),
        loop_depth: 0,
        stress_depth: 0,
        unchecked_depth: 0,
        instantiation_depth: 0,
        features: UsedFeatures::default(),
    };

    // Pass 0: collect all struct declarations and generic/method function templates.
    for stmt in &prog.stmts {
        match &stmt.kind {
            StmtKind::StructDecl {
                name,
                type_params,
                fields,
            } => {
                if a.struct_defs.contains_key(name) {
                    return Err(CompileError::new(
                        format!("duplicate struct '{}'", name),
                        stmt.span,
                    ));
                }
                a.struct_defs.insert(
                    name.clone(),
                    Rc::new(StructDef {
                        type_params: type_params.clone(),
                        fields: fields.clone(),
                    }),
                );
            }
            StmtKind::FnDecl {
                owner_type,
                name,
                type_params,
                params,
                ret_type,
                body,
                unchecked,
                deep,
                memo,
            } if owner_type.is_some() || !type_params.is_empty() => {
                if memo.is_some() {
                    return Err(CompileError::new(
                        "@memo is not supported on generic functions or struct methods",
                        stmt.span,
                    ));
                }
                let key = match owner_type {
                    Some(ot) => format!("{}.{}", ot, name),
                    None => name.clone(),
                };
                if a.fn_templates.contains_key(&key) {
                    return Err(CompileError::new(
                        format!("duplicate function '{}'", key),
                        stmt.span,
                    ));
                }
                let mut seen = HashSet::new();
                for p in params {
                    if p.name != "_" && !seen.insert(&p.name) {
                        return Err(CompileError::new(
                            format!("duplicate parameter '{}'", p.name),
                            p.span,
                        ));
                    }
                }
                a.fn_templates.insert(
                    key.clone(),
                    Rc::new(FnTemplate {
                        key,
                        owner_type: owner_type.clone(),
                        name: name.clone(),
                        type_params: type_params.clone(),
                        params: params.clone(),
                        ret_type: ret_type.clone(),
                        body: body.clone(),
                        unchecked: *unchecked,
                        deep: *deep,
                    }),
                );
            }
            _ => {}
        }
    }

    // Determine which non-generic, non-method top-level `fn` declarations capture top-level variables.
    let mut top_level_vars = HashSet::new();
    let mut is_local_top_fn = vec![false; prog.stmts.len()];
    for (idx, stmt) in prog.stmts.iter().enumerate() {
        match &stmt.kind {
            StmtKind::StructDecl { .. } => {}
            StmtKind::FnDecl {
                owner_type,
                type_params,
                params,
                body,
                memo,
                ..
            } if owner_type.is_none() && type_params.is_empty() => {
                let mut bound: HashSet<String> = params.iter().map(|p| p.name.clone()).collect();
                if memo.is_some() || block_uses_any(body, &top_level_vars, &mut bound) {
                    is_local_top_fn[idx] = true;
                }
            }
            StmtKind::FnDecl { .. } => {}
            _ => collect_stmt_declared_vars(stmt, &mut top_level_vars),
        }
    }

    // Pass 1: register pure global non-generic functions so they can call each other freely.
    for (idx, stmt) in prog.stmts.iter().enumerate() {
        if !is_local_top_fn[idx]
            && let StmtKind::FnDecl {
                owner_type,
                name,
                type_params,
                params,
                ret_type,
                deep,
                body,
                ..
            } = &stmt.kind
        {
            if owner_type.is_some() || !type_params.is_empty() {
                continue;
            }
            if a.fn_scopes[0].contains_key(name) {
                return Err(CompileError::new(
                    format!("duplicate function '{}'", name),
                    stmt.span,
                ));
            }
            let mut param_tys = Vec::with_capacity(params.len());
            for p in params {
                let t = a.resolve_type(&p.ty)?;
                a.ensure_struct_instantiated(&t, p.span)?;
                a.record_type_features(&t);
                param_tys.push(t);
            }
            let ret = match ret_type {
                Some(rt) => {
                    let t = a.resolve_type(rt)?;
                    a.ensure_struct_instantiated(&t, rt.span)?;
                    a.record_type_features(&t);
                    t
                }
                None => Type::Void,
            };
            let is_recursive = block_calls_name(body, name);
            if *deep {
                a.features.uses_deep = true;
                a.features.uses_vec = true;
            }
            a.fn_scopes[0].insert(
                name.clone(),
                FnSig {
                    captures: HashMap::new(),
                    modes: params.iter().map(|p| p.mode).collect(),
                    params: param_tys,
                    ret,
                    is_local: false,
                    deep: *deep,
                    is_recursive,
                    is_memo: false,
                },
            );
        }
    }

    // Pass 2: typecheck global functions and top-level main statements.
    let mut functions = Vec::new();
    let mut main_stmts = Vec::new();

    for (idx, stmt) in prog.stmts.iter().enumerate() {
        match &stmt.kind {
            StmtKind::StructDecl { .. } => {}
            StmtKind::FnDecl {
                owner_type,
                type_params,
                ..
            } if owner_type.is_some() || !type_params.is_empty() => {}
            StmtKind::FnDecl {
                name,
                params,
                body,
                unchecked,
                deep,
                ..
            } if !is_local_top_fn[idx] => {
                let sig = a.fn_scopes[0][name].clone();
                let saved_scopes = std::mem::take(&mut a.scopes);
                let saved_narrow = std::mem::take(&mut a.narrowed_non_null);
                let saved_loop = a.loop_depth;
                a.loop_depth = 0;
                if *unchecked {
                    a.unchecked_depth += 1;
                }

                let mut fn_scope = HashMap::new();
                let mut typed_params = Vec::new();
                for (p, ty) in params.iter().zip(sig.params.iter()) {
                    if p.name != "_" {
                        if fn_scope.contains_key(&p.name) {
                            return Err(CompileError::new(
                                format!("duplicate parameter '{}'", p.name),
                                p.span,
                            ));
                        }
                        fn_scope.insert(p.name.clone(), VarInfo::parameter(ty, p.mode));
                    }
                    typed_params.push((p.name.clone(), ty.clone()));
                }
                a.scopes = vec![fn_scope];
                a.narrowed_non_null = vec![HashSet::new()];
                a.fn_scopes.push(HashMap::new());
                a.current_fn_stack
                    .push((name.clone(), sig.ret.clone(), false, *deep));
                let typed_body = a.check_function_body(body, &sig.ret, stmt.span)?;
                a.current_fn_stack.pop();
                a.fn_scopes.pop();

                if *unchecked {
                    a.unchecked_depth -= 1;
                }
                a.loop_depth = saved_loop;
                a.scopes = saved_scopes;
                a.narrowed_non_null = saved_narrow;

                functions.push(TypedFn {
                    name: name.clone(),
                    modes: params.iter().map(|p| p.mode).collect(),
                    params: typed_params,
                    ret_type: sig.ret,
                    body: typed_body,
                    unchecked: *unchecked,
                    deep: *deep,
                    is_recursive: sig.is_recursive,
                    memo: None,
                });
            }
            _ => {
                main_stmts.push(a.check_stmt(stmt)?);
            }
        }
    }

    // An otherwise declaration-only file may opt in to a named entry point.
    // An explicit top-level program retains control of when it calls main.
    if main_stmts
        .iter()
        .all(|s| matches!(s, TypedStmt::StressBlock { .. } | TypedStmt::LocalFn(_)))
        && let Some(entry) = prog.stmts.iter().find(|stmt| {
            matches!(&stmt.kind,
            StmtKind::FnDecl { owner_type: None, name, .. } if name == "main")
        })
    {
        let call = a.check_call("main", &[], &[], entry.span)?;
        if call.ty != Type::Void {
            return Err(CompileError::new(
                "the entry point must be fn main() with no return value",
                entry.span,
            ));
        }
        main_stmts.push(TypedStmt::Expr(call));
    }

    // Include all monomorphized generic functions & struct methods.
    functions.extend(a.generated_fns);

    // Build ordered list of concrete structs.
    let mut structs = Vec::with_capacity(a.struct_order.len());
    for key in &a.struct_order {
        if let Some(st) = a.instantiated_structs.get(key) {
            structs.push(st.clone());
        }
    }

    Ok(TypedProgram {
        structs,
        functions,
        main_stmts,
        features: a.features,
    })
}

fn collect_stmt_declared_vars(stmt: &Stmt, vars: &mut HashSet<String>) {
    match &stmt.kind {
        StmtKind::VarDecl { name, .. } => {
            vars.insert(name.clone());
        }
        StmtKind::TupleBind { names, .. } => {
            for n in names {
                vars.insert(n.clone());
            }
        }
        StmtKind::Assign {
            target,
            op: AssignOp::Assign,
            ..
        } => {
            if let ExprKind::Ident(n) = &target.kind {
                vars.insert(n.clone());
            }
        }
        _ => {}
    }
}

fn block_uses_any(stmts: &[Stmt], targets: &HashSet<String>, bound: &mut HashSet<String>) -> bool {
    if targets.is_empty() {
        return false;
    }
    let mut local_bound = bound.clone();
    for s in stmts {
        if stmt_uses_any(s, targets, &mut local_bound) {
            return true;
        }
    }
    false
}

fn stmt_uses_any(stmt: &Stmt, targets: &HashSet<String>, bound: &mut HashSet<String>) -> bool {
    match &stmt.kind {
        StmtKind::StructDecl { .. } => false,
        StmtKind::FnDecl { params, body, .. } => {
            let mut inner = bound.clone();
            for p in params {
                inner.insert(p.name.clone());
            }
            block_uses_any(body, targets, &mut inner)
        }
        StmtKind::VarDecl { name, init, .. } => {
            let u = expr_uses_any(init, targets, bound);
            bound.insert(name.clone());
            u
        }
        StmtKind::TupleBind { names, init, .. } => {
            let u = expr_uses_any(init, targets, bound);
            if u {
                return true;
            }
            for n in names {
                if !bound.contains(n) && targets.contains(n) {
                    return true;
                }
                bound.insert(n.clone());
            }
            false
        }
        StmtKind::Assign { target, op, value } => {
            if *op == AssignOp::Assign
                && let ExprKind::Ident(name) = &target.kind
            {
                if expr_uses_any(value, targets, bound) {
                    return true;
                }
                if !bound.contains(name) && targets.contains(name) {
                    return true;
                }
                bound.insert(name.clone());
                return false;
            }
            expr_uses_any(target, targets, bound) || expr_uses_any(value, targets, bound)
        }
        StmtKind::If {
            cond,
            then_body,
            else_body,
        } => {
            expr_uses_any(cond, targets, bound)
                || block_uses_any(then_body, targets, bound)
                || else_body
                    .as_ref()
                    .map(|eb| block_uses_any(eb, targets, bound))
                    .unwrap_or(false)
        }
        StmtKind::ForRange {
            var,
            start,
            end,
            body,
            ..
        } => {
            if expr_uses_any(start, targets, bound) || expr_uses_any(end, targets, bound) {
                return true;
            }
            let mut inner = bound.clone();
            inner.insert(var.clone());
            block_uses_any(body, targets, &mut inner)
        }
        StmtKind::ForEach {
            vars, iter, body, ..
        } => {
            if expr_uses_any(iter, targets, bound) {
                return true;
            }
            let mut inner = bound.clone();
            for v in vars {
                inner.insert(v.clone());
            }
            block_uses_any(body, targets, &mut inner)
        }
        StmtKind::While { cond, body } => {
            expr_uses_any(cond, targets, bound) || block_uses_any(body, targets, bound)
        }
        StmtKind::UncheckedBlock { body } | StmtKind::StressBlock { body, .. } => {
            block_uses_any(body, targets, bound)
        }
        StmtKind::Assert { cond } => expr_uses_any(cond, targets, bound),
        StmtKind::Return(e) => e
            .as_ref()
            .map(|ex| expr_uses_any(ex, targets, bound))
            .unwrap_or(false),
        StmtKind::Break | StmtKind::Continue => false,
        StmtKind::Expr(e) | StmtKind::TailExpr(e) => expr_uses_any(e, targets, bound),
    }
}

fn expr_uses_any(expr: &Expr, targets: &HashSet<String>, bound: &HashSet<String>) -> bool {
    match &expr.kind {
        ExprKind::Ident(name) => !bound.contains(name) && targets.contains(name),
        ExprKind::StructLit { fields, .. } => {
            fields.iter().any(|(_, e)| expr_uses_any(e, targets, bound))
        }
        ExprKind::Unary { expr, .. }
        | ExprKind::AddrOf(expr)
        | ExprKind::Deref(expr)
        | ExprKind::Unwrap(expr)
        | ExprKind::OptField { receiver: expr, .. }
        | ExprKind::Cast { expr, .. } => expr_uses_any(expr, targets, bound),
        ExprKind::Binary { lhs, rhs, .. }
        | ExprKind::Coalesce { lhs, rhs }
        | ExprKind::Range {
            start: lhs,
            end: rhs,
            ..
        } => expr_uses_any(lhs, targets, bound) || expr_uses_any(rhs, targets, bound),
        ExprKind::If {
            cond,
            then_body,
            else_body,
        } => {
            let mut tb = bound.clone();
            let mut eb = bound.clone();
            expr_uses_any(cond, targets, bound)
                || block_uses_any(then_body, targets, &mut tb)
                || block_uses_any(else_body, targets, &mut eb)
        }
        ExprKind::Lambda { params, body, .. } => {
            let mut lb = bound.clone();
            for p in params {
                if p.name != "_" {
                    lb.insert(p.name.clone());
                }
            }
            block_uses_any(body, targets, &mut lb)
        }
        ExprKind::Call { args, .. } => args.iter().any(|a| expr_uses_any(&a.value, targets, bound)),
        ExprKind::MethodCall { receiver, args, .. } => {
            expr_uses_any(receiver, targets, bound)
                || args.iter().any(|a| expr_uses_any(&a.value, targets, bound))
        }
        ExprKind::Index { target, index, .. } => {
            expr_uses_any(target, targets, bound) || expr_uses_any(index, targets, bound)
        }
        ExprKind::ArrayLit(es) | ExprKind::TupleLit(es) => {
            es.iter().any(|e| expr_uses_any(e, targets, bound))
        }
        ExprKind::ArrayRepeat { value, count } => {
            expr_uses_any(value, targets, bound) || expr_uses_any(count, targets, bound)
        }
        ExprKind::Format(parts) => parts
            .iter()
            .filter_map(FormatPart::value)
            .any(|e| expr_uses_any(e, targets, bound)),
        ExprKind::FloatLit(_)
        | ExprKind::IntLit(_)
        | ExprKind::BoolLit(_)
        | ExprKind::StrLit(_)
        | ExprKind::CharLit(_)
        | ExprKind::NullLit => false,
    }
}

fn block_calls_name(stmts: &[Stmt], name: &str) -> bool {
    stmts.iter().any(|s| stmt_calls_name(s, name))
}

fn stmt_calls_name(stmt: &Stmt, name: &str) -> bool {
    match &stmt.kind {
        StmtKind::StructDecl { .. } => false,
        StmtKind::FnDecl {
            name: inner_name,
            body,
            ..
        } => {
            if inner_name == name {
                false
            } else {
                block_calls_name(body, name)
            }
        }
        StmtKind::VarDecl { init, .. } | StmtKind::TupleBind { init, .. } => {
            expr_calls_name(init, name)
        }
        StmtKind::Assign { target, value, .. } => {
            expr_calls_name(target, name) || expr_calls_name(value, name)
        }
        StmtKind::If {
            cond,
            then_body,
            else_body,
        } => {
            expr_calls_name(cond, name)
                || block_calls_name(then_body, name)
                || else_body
                    .as_ref()
                    .map(|eb| block_calls_name(eb, name))
                    .unwrap_or(false)
        }
        StmtKind::ForRange {
            start, end, body, ..
        } => {
            expr_calls_name(start, name)
                || expr_calls_name(end, name)
                || block_calls_name(body, name)
        }
        StmtKind::ForEach { iter, body, .. } => {
            expr_calls_name(iter, name) || block_calls_name(body, name)
        }
        StmtKind::While { cond, body } => {
            expr_calls_name(cond, name) || block_calls_name(body, name)
        }
        StmtKind::UncheckedBlock { body } | StmtKind::StressBlock { body, .. } => {
            block_calls_name(body, name)
        }
        StmtKind::Assert { cond } => expr_calls_name(cond, name),
        StmtKind::Return(e) => e
            .as_ref()
            .map(|ex| expr_calls_name(ex, name))
            .unwrap_or(false),
        StmtKind::Break | StmtKind::Continue => false,
        StmtKind::Expr(e) | StmtKind::TailExpr(e) => expr_calls_name(e, name),
    }
}

fn expr_calls_name(expr: &Expr, name: &str) -> bool {
    match &expr.kind {
        ExprKind::Call { callee, args, .. } => {
            callee == name || args.iter().any(|a| expr_calls_name(&a.value, name))
        }
        ExprKind::Format(parts) => parts
            .iter()
            .filter_map(FormatPart::value)
            .any(|e| expr_calls_name(e, name)),
        ExprKind::StructLit { fields, .. } => fields.iter().any(|(_, e)| expr_calls_name(e, name)),
        ExprKind::Unary { expr, .. }
        | ExprKind::AddrOf(expr)
        | ExprKind::Deref(expr)
        | ExprKind::Unwrap(expr)
        | ExprKind::OptField { receiver: expr, .. }
        | ExprKind::Cast { expr, .. } => expr_calls_name(expr, name),
        ExprKind::Binary { lhs, rhs, .. }
        | ExprKind::Coalesce { lhs, rhs }
        | ExprKind::Range {
            start: lhs,
            end: rhs,
            ..
        } => expr_calls_name(lhs, name) || expr_calls_name(rhs, name),
        ExprKind::If {
            cond,
            then_body,
            else_body,
        } => {
            expr_calls_name(cond, name)
                || block_calls_name(then_body, name)
                || block_calls_name(else_body, name)
        }
        ExprKind::Lambda { body, .. } => block_calls_name(body, name),
        ExprKind::MethodCall { receiver, args, .. } => {
            expr_calls_name(receiver, name) || args.iter().any(|a| expr_calls_name(&a.value, name))
        }
        ExprKind::Index { target, index, .. } => {
            expr_calls_name(target, name) || expr_calls_name(index, name)
        }
        ExprKind::ArrayLit(es) | ExprKind::TupleLit(es) => {
            es.iter().any(|e| expr_calls_name(e, name))
        }
        ExprKind::ArrayRepeat { value, count } => {
            expr_calls_name(value, name) || expr_calls_name(count, name)
        }
        _ => false,
    }
}

// Only breaks targeting this loop can make a literal while true fall through.
fn breaks_current_loop(stmts: &[Stmt]) -> bool {
    stmts.iter().any(|s| match &s.kind {
        StmtKind::Break => true,
        StmtKind::UncheckedBlock { body } => breaks_current_loop(body),
        StmtKind::If {
            then_body,
            else_body,
            ..
        } => {
            breaks_current_loop(then_body) || else_body.as_deref().is_some_and(breaks_current_loop)
        }
        _ => false,
    })
}

fn block_always_exits(stmts: &[Stmt]) -> bool {
    for s in stmts {
        match &s.kind {
            StmtKind::Return(_) | StmtKind::Break | StmtKind::Continue => return true,
            StmtKind::While { cond, body }
                if matches!(cond.kind, ExprKind::BoolLit(true)) && !breaks_current_loop(body) =>
            {
                return true;
            }
            StmtKind::If {
                cond:
                    Expr {
                        kind: ExprKind::BoolLit(value),
                        ..
                    },
                then_body,
                else_body,
            } => {
                let taken = if *value {
                    then_body
                } else {
                    else_body.as_deref().unwrap_or_default()
                };
                if block_always_exits(taken) {
                    return true;
                }
            }
            StmtKind::If {
                then_body,
                else_body: Some(eb),
                ..
            } => {
                if block_always_exits(then_body) && block_always_exits(eb) {
                    return true;
                }
            }
            StmtKind::UncheckedBlock { body } if block_always_exits(body) => {
                return true;
            }
            _ => {}
        }
    }
    false
}

/// Checks if `cond` is `ident == null` or `null == ident` (returns `(ident, true)`)
/// or `ident != null` / `null != ident` (returns `(ident, false)`).
fn match_null_check(cond: &Expr) -> Option<(String, bool)> {
    if let ExprKind::Binary { op, lhs, rhs } = &cond.kind {
        let is_eq = match op {
            BinaryOp::Eq => true,
            BinaryOp::Ne => false,
            _ => return None,
        };
        match (&lhs.kind, &rhs.kind) {
            (ExprKind::Ident(n), ExprKind::NullLit) | (ExprKind::NullLit, ExprKind::Ident(n)) => {
                return Some((n.clone(), is_eq));
            }
            _ => {}
        }
    }
    None
}

fn extract_type_exprs(args: &[TypeArg], context: &str) -> Result<Vec<TypeExpr>, CompileError> {
    let mut out = Vec::with_capacity(args.len());
    for a in args {
        match a {
            TypeArg::Type(t) => out.push(t.clone()),
            TypeArg::ConstInt(_, span) => {
                return Err(CompileError::new(
                    format!("unexpected integer type argument in {}", context),
                    *span,
                ));
            }
        }
    }
    Ok(out)
}

impl Analyzer {
    fn is_unchecked(&self) -> bool {
        self.unchecked_depth > 0
    }

    fn is_narrowed(&self, name: &str) -> bool {
        self.narrowed_non_null
            .iter()
            .rev()
            .any(|s| s.contains(name))
    }

    fn set_narrowed(&mut self, name: &str) {
        if let Some(top) = self.narrowed_non_null.last_mut() {
            top.insert(name.to_string());
        }
    }

    fn clear_narrowed(&mut self, name: &str) {
        for s in self.narrowed_non_null.iter_mut() {
            s.remove(name);
        }
    }

    fn record_type_features(&mut self, ty: &Type) {
        match ty {
            Type::Array(inner) => {
                self.features.uses_vec = true;
                self.record_type_features(inner);
            }
            Type::FixedArray(inner, _) => {
                self.features.uses_fixed_array = true;
                self.record_type_features(inner);
            }
            Type::Optional(inner) => {
                if !matches!(**inner, Type::Ptr(_)) {
                    self.features.uses_optional = true;
                }
                self.record_type_features(inner);
            }
            Type::Ptr(inner) => {
                self.record_type_features(inner);
            }
            Type::Str => {
                self.features.uses_str = true;
            }
            Type::Char => {
                self.features.uses_char = true;
            }
            Type::Arena => {
                self.features.uses_arena = true;
                self.features.uses_allocator = true;
                self.features.uses_vec = true;
            }
            Type::Allocator => {
                self.features.uses_allocator = true;
            }
            Type::Collection(name, params) => self.record_collection(name, params),
            Type::Struct(_, args) => {
                for a in args {
                    self.record_type_features(a);
                }
            }
            Type::Tuple(elems) => {
                self.features.uses_tuple = true;
                for e in elems {
                    self.record_type_features(e);
                }
            }
            Type::Fn(params, ret) => {
                self.features.uses_fn = true;
                for p in params {
                    self.record_type_features(p);
                }
                self.record_type_features(ret);
            }
            _ => {}
        }
    }

    fn resolve_type(&self, ty: &TypeExpr) -> Result<Type, CompileError> {
        match &ty.kind {
            TypeExprKind::Named(name) => {
                if let Some(subst) = self.type_subst.get(name) {
                    return Ok(subst.clone());
                }
                match name.as_str() {
                    "int" => Ok(Type::Int),
                    "u64" => Ok(Type::U64),
                    "i128" => Ok(Type::I128),
                    "float" => Ok(Type::Float),
                    "bool" => Ok(Type::Bool),
                    "char" => Ok(Type::Char),
                    "str" => Ok(Type::Str),
                    "void" => Ok(Type::Void),
                    "Arena" => Ok(Type::Arena),
                    "Allocator" => Ok(Type::Allocator),
                    _ if contest::arity(name).is_some() => self.collection_type(name, &[], ty.span),
                    _ if self.struct_defs.contains_key(name) => {
                        let def = &self.struct_defs[name];
                        if !def.type_params.is_empty() {
                            return Err(CompileError::new(
                                format!(
                                    "struct '{}' expects {} type argument(s)",
                                    name,
                                    def.type_params.len()
                                ),
                                ty.span,
                            ));
                        }
                        Ok(Type::Struct(name.clone(), Vec::new()))
                    }
                    _ => Err(CompileError::new(
                        format!("unknown type '{}'", name),
                        ty.span,
                    )),
                }
            }
            TypeExprKind::Generic { name, args } => {
                if contest::arity(name).is_some() {
                    return self.collection_type(name, args, ty.span);
                }
                if let Some(def) = self.struct_defs.get(name) {
                    if args.len() != def.type_params.len() {
                        return Err(CompileError::new(
                            format!(
                                "struct '{}' expects {} type argument(s), found {}",
                                name,
                                def.type_params.len(),
                                args.len()
                            ),
                            ty.span,
                        ));
                    }
                    let texprs = extract_type_exprs(args, name)?;
                    let mut concrete = Vec::with_capacity(texprs.len());
                    for te in &texprs {
                        concrete.push(self.resolve_type(te)?);
                    }
                    return Ok(Type::Struct(name.clone(), concrete));
                }
                Err(CompileError::new(
                    format!("unknown generic type '{}'", name),
                    ty.span,
                ))
            }
            TypeExprKind::Array(inner) => {
                let it = self.resolve_type(inner)?;
                if it == Type::Void {
                    return Err(CompileError::new(
                        "void is not a valid Vec element type",
                        inner.span,
                    ));
                }
                Ok(Type::Array(Box::new(it)))
            }
            TypeExprKind::FixedArray(inner, n) => {
                let it = self.resolve_type(inner)?;
                if it == Type::Void {
                    return Err(CompileError::new(
                        "void is not a valid fixed array element type",
                        inner.span,
                    ));
                }
                Ok(Type::FixedArray(Box::new(it), *n))
            }
            TypeExprKind::Ptr(inner) => {
                let it = self.resolve_type(inner)?;
                if it == Type::Void {
                    return Err(CompileError::new(
                        "pointer to void is not supported",
                        inner.span,
                    ));
                }
                Ok(Type::Ptr(Box::new(it)))
            }
            TypeExprKind::Optional(inner) => {
                let inner_ty = self.resolve_type(inner)?;
                if inner_ty == Type::Void {
                    return Err(CompileError::new("void? is not a valid type", inner.span));
                }
                if matches!(inner_ty, Type::Optional(_)) {
                    Ok(inner_ty)
                } else {
                    Ok(Type::Optional(Box::new(inner_ty)))
                }
            }
            TypeExprKind::Tuple(elems) => {
                let mut out = Vec::with_capacity(elems.len());
                for e in elems {
                    let et = self.resolve_type(e)?;
                    if et == Type::Void {
                        return Err(CompileError::new(
                            "void is not a valid tuple element type",
                            e.span,
                        ));
                    }
                    out.push(et);
                }
                Ok(Type::Tuple(out))
            }
            TypeExprKind::Fn { params, ret } => {
                let mut out = Vec::with_capacity(params.len());
                for p in params {
                    let pt = self.resolve_type(p)?;
                    if pt == Type::Void {
                        return Err(CompileError::new(
                            "void is not a valid function parameter type",
                            p.span,
                        ));
                    }
                    out.push(pt);
                }
                let rt = self.resolve_type(ret)?;
                Ok(Type::Fn(out, Box::new(rt)))
            }
        }
    }

    fn ensure_struct_instantiated(&mut self, ty: &Type, span: Span) -> Result<(), CompileError> {
        if self.instantiation_depth > 64 {
            return Err(CompileError::new(
                "generic instantiation depth limit exceeded (recursive generic type?)",
                span,
            ));
        }
        match ty {
            Type::Struct(name, args) => {
                let key = (name.clone(), args.clone());
                if self.instantiated_structs.contains_key(&key) {
                    return Ok(());
                }
                let Some(def) = self.struct_defs.get(name).cloned() else {
                    return Err(CompileError::new(
                        format!("unknown struct '{}'", name),
                        span,
                    ));
                };
                let cpp_name = format!("SpType{}", ty.mangle_key());
                // Insert placeholder before resolving field types to handle self-referential `*Node?`.
                self.instantiated_structs.insert(
                    key.clone(),
                    TypedStruct {
                        cpp_name: cpp_name.clone(),
                        fields: Vec::new(),
                        drop_fn: None,
                    },
                );

                self.instantiation_depth += 1;
                let res = (|| {
                    let saved_subst = std::mem::take(&mut self.type_subst);
                    for (tp, concrete) in def.type_params.iter().zip(args.iter()) {
                        self.type_subst.insert(tp.clone(), concrete.clone());
                    }

                    let mut resolved_fields = Vec::with_capacity(def.fields.len());
                    for f in &def.fields {
                        let fty = self.resolve_type(&f.ty)?;
                        self.record_type_features(&fty);
                        resolved_fields.push((f.name.clone(), fty));
                    }
                    self.type_subst = saved_subst;

                    // Instantiate BY-VALUE nested struct fields BEFORE pushing `key` so C++ sees
                    // their definitions first; defer pointer/optional-pointer targets until AFTER
                    // pushing `key` so `struct A { p: *B }; struct B { a: A }` emits B after A.
                    let mut deferred = Vec::new();
                    for (_, fty) in &resolved_fields {
                        match fty {
                            Type::Ptr(inner) => deferred.push(inner.clone()),
                            Type::Optional(inner) if matches!(**inner, Type::Ptr(_)) => {
                                deferred.push(inner.clone());
                            }
                            _ => self.ensure_struct_instantiated(fty, span)?,
                        }
                    }

                    // Populate fields BEFORE instantiating `drop` so `drop` sees all struct fields!
                    self.instantiated_structs.insert(
                        key.clone(),
                        TypedStruct {
                            cpp_name: cpp_name.clone(),
                            fields: resolved_fields,
                            drop_fn: None,
                        },
                    );

                    // Check for a `drop` destructor method (`fn StructName.drop(...)`).
                    let drop_key = format!("{}.drop", name);
                    let drop_fn = if self.fn_templates.contains_key(&drop_key) {
                        let drop_cpp = self.instantiate_fn_template(&drop_key, args, span)?;
                        if let Some(df) = self.generated_fns.iter().find(|f| f.name == drop_cpp) {
                            let expected_self = Type::Ptr(Box::new(ty.clone()));
                            if df.params.len() != 1
                                || df.params[0].1 != expected_self
                                || df.ret_type != Type::Void
                            {
                                return Err(CompileError::new(
                                    format!(
                                        "{}.drop must have signature (self: *{}) -> void",
                                        name,
                                        ty.display()
                                    ),
                                    span,
                                ));
                            }
                        }
                        Some(drop_cpp)
                    } else {
                        None
                    };

                    if let Some(st) = self.instantiated_structs.get_mut(&key) {
                        st.drop_fn = drop_fn;
                    }
                    self.struct_order.push(key);
                    for d in deferred {
                        self.ensure_struct_instantiated(&d, span)?;
                    }
                    Ok(())
                })();
                self.instantiation_depth -= 1;
                res
            }
            Type::Ptr(inner)
            | Type::Optional(inner)
            | Type::Array(inner)
            | Type::FixedArray(inner, _) => self.ensure_struct_instantiated(inner, span),
            Type::Tuple(elems) | Type::Collection(_, elems) => {
                for e in elems {
                    self.ensure_struct_instantiated(e, span)?;
                }
                Ok(())
            }
            Type::Fn(params, ret) => {
                for p in params {
                    self.ensure_struct_instantiated(p, span)?;
                }
                self.ensure_struct_instantiated(ret, span)
            }
            _ => Ok(()),
        }
    }

    fn instantiate_fn_template(
        &mut self,
        key: &str,
        concrete_args: &[Type],
        span: Span,
    ) -> Result<String, CompileError> {
        let inst_key = (key.to_string(), concrete_args.to_vec());
        if let Some(existing) = self.instantiated_fns.get(&inst_key) {
            return Ok(existing.clone());
        }
        let Some(tmpl) = self.fn_templates.get(key).cloned() else {
            return Err(CompileError::new(
                format!("unknown generic function '{}'", key),
                span,
            ));
        };
        if concrete_args.len() != tmpl.type_params.len() {
            return Err(CompileError::new(
                format!(
                    "function '{}' expects {} type argument(s), found {}",
                    key,
                    tmpl.type_params.len(),
                    concrete_args.len()
                ),
                span,
            ));
        }

        let base_mangled = match &tmpl.owner_type {
            Some(ot) => format!("{}__{}", ot, tmpl.name),
            None => tmpl.name.clone(),
        };
        let cpp_name = if concrete_args.is_empty() {
            base_mangled
        } else {
            format!(
                "{}__{}",
                base_mangled,
                concrete_args
                    .iter()
                    .map(Type::mangle_key)
                    .collect::<Vec<_>>()
                    .join("_")
            )
        };
        self.instantiated_fns.insert(inst_key, cpp_name.clone());

        if self.instantiation_depth > 64 {
            return Err(CompileError::new(
                "generic instantiation depth limit exceeded (polymorphic recursion?)",
                span,
            ));
        }
        self.instantiation_depth += 1;
        let res = (|| {
            let saved_subst = std::mem::take(&mut self.type_subst);
            for (tp, cty) in tmpl.type_params.iter().zip(concrete_args.iter()) {
                self.type_subst.insert(tp.clone(), cty.clone());
            }

            let mut typed_params = Vec::with_capacity(tmpl.params.len());
            let mut fn_scope = HashMap::new();
            for p in &tmpl.params {
                let pty = self.resolve_type(&p.ty)?;
                self.ensure_struct_instantiated(&pty, p.span)?;
                self.record_type_features(&pty);
                if p.name != "_" {
                    fn_scope.insert(p.name.clone(), VarInfo::parameter(&pty, p.mode));
                }
                typed_params.push((p.name.clone(), pty));
            }
            let ret_ty = match &tmpl.ret_type {
                Some(rt) => {
                    let t = self.resolve_type(rt)?;
                    self.ensure_struct_instantiated(&t, rt.span)?;
                    self.record_type_features(&t);
                    t
                }
                None => Type::Void,
            };

            let saved_scopes = std::mem::take(&mut self.scopes);
            let saved_narrow = std::mem::take(&mut self.narrowed_non_null);
            let saved_loop = self.loop_depth;
            self.loop_depth = 0;
            if tmpl.unchecked {
                self.unchecked_depth += 1;
            }
            self.scopes = vec![fn_scope];
            self.narrowed_non_null = vec![HashSet::new()];
            self.fn_scopes.push(HashMap::new());
            self.current_fn_stack
                .push((cpp_name.clone(), ret_ty.clone(), false, tmpl.deep));
            let typed_body_res = self.check_function_body(
                &tmpl.body,
                &ret_ty,
                tmpl.ret_type.as_ref().map_or(span, |t| t.span),
            );
            self.current_fn_stack.pop();
            self.fn_scopes.pop();
            if tmpl.unchecked {
                self.unchecked_depth -= 1;
            }
            self.loop_depth = saved_loop;
            self.scopes = saved_scopes;
            self.narrowed_non_null = saved_narrow;
            self.type_subst = saved_subst;
            let typed_body = typed_body_res?;

            if tmpl.deep {
                self.features.uses_deep = true;
                self.features.uses_vec = true;
            }
            let is_recursive = block_calls_name(&tmpl.body, &tmpl.name);
            self.generated_fns.push(TypedFn {
                name: cpp_name.clone(),
                modes: tmpl.params.iter().map(|p| p.mode).collect(),
                params: typed_params,
                ret_type: ret_ty,
                body: typed_body,
                unchecked: tmpl.unchecked,
                deep: tmpl.deep,
                is_recursive,
                memo: None,
            });
            Ok(cpp_name)
        })();
        self.instantiation_depth -= 1;
        res
    }

    fn unify_type_expr(
        &self,
        pat: &TypeExpr,
        actual: &Type,
        type_params: &[String],
        inferred: &mut HashMap<String, Type>,
    ) {
        match (&pat.kind, actual) {
            (TypeExprKind::Named(n), _) if type_params.contains(n) => {
                inferred.entry(n.clone()).or_insert_with(|| actual.clone());
            }
            (TypeExprKind::Ptr(p), Type::Ptr(a))
            | (TypeExprKind::Optional(p), Type::Optional(a))
            | (TypeExprKind::Array(p), Type::Array(a))
            | (TypeExprKind::FixedArray(p, _), Type::FixedArray(a, _)) => {
                self.unify_type_expr(p, a, type_params, inferred);
            }
            (TypeExprKind::Generic { name: pn, args: pa }, Type::Struct(an, aa))
            | (TypeExprKind::Generic { name: pn, args: pa }, Type::Collection(an, aa))
                if pn == an && pa.len() == aa.len() =>
            {
                for (p, a) in pa.iter().zip(aa.iter()) {
                    if let TypeArg::Type(pt) = p {
                        self.unify_type_expr(pt, a, type_params, inferred);
                    }
                }
            }
            (TypeExprKind::Tuple(ps), Type::Tuple(as_)) if ps.len() == as_.len() => {
                for (p, a) in ps.iter().zip(as_.iter()) {
                    self.unify_type_expr(p, a, type_params, inferred);
                }
            }
            (TypeExprKind::Fn { params: ps, ret: pr }, Type::Fn(as_, ar))
                if ps.len() == as_.len() =>
            {
                for (p, a) in ps.iter().zip(as_.iter()) {
                    self.unify_type_expr(p, a, type_params, inferred);
                }
                self.unify_type_expr(pr, ar, type_params, inferred);
            }
            _ => {}
        }
    }

    fn to_float(expr: TypedExpr) -> TypedExpr {
        let unchecked = expr.unchecked;
        TypedExpr {
            kind: TypedExprKind::Cast {
                expr: Box::new(ExprTypeCast { expr }),
                target_ty: Type::Float,
            },
            ty: Type::Float,
            unchecked,
        }
    }

    fn promote_pair(a: TypedExpr, b: TypedExpr) -> (TypedExpr, TypedExpr) {
        if a.ty == Type::Float && b.ty.is_int() {
            (a, Self::to_float(b))
        } else if b.ty == Type::Float && a.ty.is_int() {
            (Self::to_float(a), b)
        } else {
            (a, b)
        }
    }

    pub(super) fn can_coerce(from: &Type, to: &Type) -> bool {
        from == to
            || (*to == Type::Float && from.is_int())
            || matches!(to, Type::Optional(inner) if *from == Type::Null || from == inner.as_ref())
    }

    fn coerce_expr(&self, expr: TypedExpr, expected: &Type) -> Result<TypedExpr, String> {
        if &expr.ty == expected {
            return Ok(expr);
        }
        if *expected == Type::Float && expr.ty.is_int() {
            return Ok(Self::to_float(expr));
        }
        // Implicit lift `T -> T?` and `null -> T?`
        if let Type::Optional(inner) = expected {
            if expr.ty == Type::Null {
                return Ok(TypedExpr {
                    kind: TypedExprKind::NullLit,
                    ty: expected.clone(),
                    unchecked: expr.unchecked,
                });
            }
            if &expr.ty == inner.as_ref() {
                return Ok(TypedExpr {
                    kind: TypedExprKind::LiftOptional(Box::new(expr)),
                    ty: expected.clone(),
                    unchecked: false,
                });
            }
        }
        Err(format!(
            "type mismatch: expected {}, found {}",
            expected.display(),
            expr.ty.display()
        ))
    }

    fn lookup_var(&self, name: &str) -> Option<&VarInfo> {
        for scope in self.scopes.iter().rev() {
            if let Some(v) = scope.get(name) {
                return Some(v);
            }
        }
        None
    }

    fn lookup_fn(&self, name: &str) -> Option<&FnSig> {
        for scope in self.fn_scopes.iter().rev() {
            if let Some(f) = scope.get(name) {
                return Some(f);
            }
        }
        None
    }

    fn check_function_body(
        &mut self,
        stmts: &[Stmt],
        ret: &Type,
        span: Span,
    ) -> Result<Vec<TypedStmt>, CompileError> {
        self.function_bases.push(self.scopes.len() - 1);
        let res = (|| {
            if let Some((last, init)) = stmts.split_last()
                && let StmtKind::TailExpr(tail) = &last.kind
            {
                self.scopes.push(HashMap::new());
                self.fn_scopes.push(HashMap::new());
                self.narrowed_non_null.push(HashSet::new());
                self.memo_deps.push(Vec::new());
                let block_res = (|| {
                    let mut out = Vec::with_capacity(stmts.len());
                    for s in init {
                        out.push(self.check_stmt(s)?);
                    }
                    if *ret == Type::Void {
                        let typed = self.check_expr(tail, None)?;
                        if typed.ty != Type::Void {
                            return Err(CompileError::new(
                                format!(
                                    "mismatched return type: expected void, found {} (add ';' to discard)",
                                    typed.ty.display()
                                ),
                                tail.span,
                            ));
                        }
                        out.push(TypedStmt::Expr(typed));
                    } else {
                        let typed = self.check_expr(tail, Some(ret))?;
                        let coerced = self
                            .coerce_expr(typed, ret)
                            .map_err(|m| CompileError::new(m, tail.span))?;
                        out.push(TypedStmt::Return(Some(
                            self.take_owner(coerced, tail.span)?,
                        )));
                    }
                    Ok(out)
                })();
                self.memo_deps.pop();
                self.narrowed_non_null.pop();
                self.fn_scopes.pop();
                self.scopes.pop();
                return block_res;
            }
            let body = self.check_block(stmts)?;
            if *ret != Type::Void && !block_always_exits(stmts) {
                return Err(CompileError::new(
                    format!(
                        "function can finish without returning a value of type {}",
                        ret.display()
                    ),
                    span,
                ));
            }
            Ok(body)
        })();
        self.function_bases.pop();
        res
    }

    fn check_block(&mut self, stmts: &[Stmt]) -> Result<Vec<TypedStmt>, CompileError> {
        self.scopes.push(HashMap::new());
        self.fn_scopes.push(HashMap::new());
        self.narrowed_non_null.push(HashSet::new());
        self.memo_deps.push(Vec::new());
        let mut out = Vec::with_capacity(stmts.len());
        for s in stmts {
            out.push(self.check_stmt(s)?);
        }
        self.memo_deps.pop();
        self.narrowed_non_null.pop();
        self.fn_scopes.pop();
        self.scopes.pop();
        Ok(out)
    }

    fn check_stmt(&mut self, stmt: &Stmt) -> Result<TypedStmt, CompileError> {
        match &stmt.kind {
            StmtKind::StructDecl { .. } => Err(CompileError::new(
                "struct declarations must be at top level",
                stmt.span,
            )),
            StmtKind::StressBlock { iterations, body } => {
                self.check_stress_stmt(iterations, body, stmt.span)
            }
            StmtKind::Assert { cond } => self.check_assert_stmt(cond, stmt.span),
            StmtKind::FnDecl {
                owner_type,
                name,
                type_params,
                params,
                ret_type,
                body,
                unchecked,
                deep,
                memo,
            } => {
                if owner_type.is_some() || !type_params.is_empty() {
                    return Err(CompileError::new(
                        "generic functions and methods must be declared at top level",
                        stmt.span,
                    ));
                }
                let mut param_tys = Vec::with_capacity(params.len());
                let mut typed_params = Vec::with_capacity(params.len());
                for p in params {
                    let t = self.resolve_type(&p.ty)?;
                    self.ensure_struct_instantiated(&t, p.span)?;
                    self.record_type_features(&t);
                    param_tys.push(t.clone());
                    typed_params.push((p.name.clone(), t));
                }
                let ret = match ret_type {
                    Some(rt) => {
                        let t = self.resolve_type(rt)?;
                        self.ensure_struct_instantiated(&t, rt.span)?;
                        self.record_type_features(&t);
                        t
                    }
                    None => Type::Void,
                };
                let (typed_memo, memo_captured) = match memo {
                    Some(dims) => {
                        if *deep {
                            return Err(CompileError::new(
                                "@deep and @memo cannot be combined on the same function",
                                stmt.span,
                            ));
                        }
                        let (tm, cap) = self.check_memo_setup(
                            name,
                            &typed_params,
                            &ret,
                            dims,
                            body,
                            stmt.span,
                        )?;
                        (Some(tm), Some(cap))
                    }
                    None => (None, None),
                };
                let is_memo = typed_memo.is_some();
                let is_recursive = is_memo || block_calls_name(body, name);
                if *deep {
                    self.features.uses_deep = true;
                    self.features.uses_vec = true;
                }
                let cur_fn_scope = self.fn_scopes.last_mut().unwrap();
                if cur_fn_scope.contains_key(name) {
                    return Err(CompileError::new(
                        format!("duplicate local function '{}'", name),
                        stmt.span,
                    ));
                }
                cur_fn_scope.insert(
                    name.clone(),
                    FnSig {
                        captures: HashMap::new(),
                        modes: params.iter().map(|p| p.mode).collect(),
                        params: param_tys,
                        ret: ret.clone(),
                        is_local: true,
                        deep: *deep,
                        is_recursive,
                        is_memo,
                    },
                );
                if let Some(cap) = memo_captured
                    && let Some(deps) = self.memo_deps.last_mut()
                {
                    deps.push((name.clone(), cap));
                }

                let mut param_scope = HashMap::new();
                for (p, (pname, pty)) in params.iter().zip(&typed_params) {
                    if pname != "_" {
                        if param_scope.contains_key(pname) {
                            return Err(CompileError::new(
                                format!("duplicate parameter '{}'", pname),
                                stmt.span,
                            ));
                        }
                        param_scope.insert(pname.clone(), VarInfo::parameter(pty, p.mode));
                    }
                }
                self.scopes.push(param_scope);
                self.fn_scopes.push(HashMap::new());
                // Do not inherit enclosing null-narrowing into nested functions: parameters can
                // shadow outer names and outer optionals may be set back to `null` before calls.
                let saved_narrow = std::mem::take(&mut self.narrowed_non_null);
                self.narrowed_non_null = vec![HashSet::new()];
                let saved_loop = self.loop_depth;
                self.loop_depth = 0;
                if *unchecked {
                    self.unchecked_depth += 1;
                }
                self.current_fn_stack
                    .push((name.clone(), ret.clone(), true, *deep));
                let before_body = self.moves();
                self.capture_stack.push(HashMap::new());
                let typed_body_res = self.check_function_body(body, &ret, stmt.span);
                let captures = self.capture_stack.pop().unwrap();
                self.restore_moves(&before_body);
                self.current_fn_stack.pop();
                if *unchecked {
                    self.unchecked_depth -= 1;
                }
                self.loop_depth = saved_loop;
                self.narrowed_non_null = saved_narrow;
                self.fn_scopes.pop();
                self.scopes.pop();
                let typed_body = typed_body_res?;
                self.fn_scopes
                    .last_mut()
                    .unwrap()
                    .get_mut(name)
                    .unwrap()
                    .captures = captures;

                Ok(TypedStmt::LocalFn(TypedFn {
                    name: name.clone(),
                    modes: params.iter().map(|p| p.mode).collect(),
                    params: typed_params,
                    ret_type: ret,
                    body: typed_body,
                    unchecked: *unchecked,
                    deep: *deep,
                    is_recursive,
                    memo: typed_memo,
                }))
            }
            StmtKind::VarDecl {
                name,
                mutable,
                ty,
                init,
            } => {
                let expected = match ty {
                    Some(t) => {
                        let resolved = self.resolve_type(t)?;
                        self.ensure_struct_instantiated(&resolved, t.span)?;
                        Some(resolved)
                    }
                    None => None,
                };
                let typed_init = self.check_expr(init, expected.as_ref())?;
                let (var_ty, typed_init) = if let Some(exp) = expected {
                    let coerced = self
                        .coerce_expr(typed_init, &exp)
                        .map_err(|m| CompileError::new(m, init.span))?;
                    (exp, coerced)
                } else {
                    if typed_init.ty == Type::Null {
                        return Err(CompileError::new(
                            "cannot infer type of 'null'; add a type annotation like `x: *Node? = null`",
                            init.span,
                        ));
                    }
                    (typed_init.ty.clone(), typed_init)
                };
                if var_ty == Type::Void {
                    return Err(CompileError::new(
                        "cannot bind a value of type void",
                        stmt.span,
                    ));
                }
                let typed_init = self.take_owner(typed_init, init.span)?;
                self.record_type_features(&var_ty);
                if name == "_" {
                    return Ok(TypedStmt::Expr(typed_init));
                }
                let shadows = self.lookup_var(name).is_some();
                if shadows {
                    self.clear_narrowed(name);
                }
                let current = self.scopes.last_mut().unwrap();
                if current.contains_key(name) {
                    return Err(CompileError::new(
                        format!("variable '{}' is already declared in this scope", name),
                        stmt.span,
                    ));
                }
                current.insert(
                    name.clone(),
                    VarInfo {
                        state: Binding::default(),
                        ty: var_ty.clone(),
                        mutable: *mutable,
                    },
                );
                Ok(TypedStmt::VarDecl {
                    shadows,
                    name: name.clone(),
                    ty: var_ty,
                    init: typed_init,
                })
            }
            StmtKind::TupleBind {
                names,
                mutable,
                init,
            } => {
                let typed_init = self.check_expr(init, None)?;
                let elem_tys = match &typed_init.ty {
                    Type::Tuple(ts) => ts.clone(),
                    other => {
                        return Err(CompileError::new(
                            format!("cannot unpack non-tuple type {}", other.display()),
                            init.span,
                        ));
                    }
                };
                if elem_tys.len() != names.len() {
                    return Err(CompileError::new(
                        format!(
                            "tuple unpack count mismatch: {} targets, {} tuple elements",
                            names.len(),
                            elem_tys.len()
                        ),
                        stmt.span,
                    ));
                }
                let mut bindings = Vec::with_capacity(names.len());
                for (name, ty) in names.iter().zip(elem_tys) {
                    self.record_type_features(&ty);
                    if name == "_" {
                        bindings.push(("_".to_string(), ty, false));
                        continue;
                    }
                    if !*mutable {
                        let cur = self.scopes.last_mut().unwrap();
                        if cur.contains_key(name) {
                            return Err(CompileError::new(
                                format!("variable '{}' already declared in this scope", name),
                                stmt.span,
                            ));
                        }
                        cur.insert(
                            name.clone(),
                            VarInfo {
                                state: Binding::default(),
                                ty: ty.clone(),
                                mutable: false,
                            },
                        );
                        bindings.push((name.clone(), ty, true));
                    } else if let Some(existing) = self.lookup_var(name).cloned() {
                        if !existing.mutable {
                            return Err(CompileError::new(
                                format!("cannot assign to immutable variable '{}'", name),
                                stmt.span,
                            ));
                        }
                        if existing.ty != ty {
                            return Err(CompileError::new(
                                format!(
                                    "cannot assign {} to '{}' of type {}",
                                    ty.display(),
                                    name,
                                    existing.ty.display()
                                ),
                                stmt.span,
                            ));
                        }
                        let place = Expr {
                            kind: ExprKind::Ident(name.clone()),
                            span: stmt.span,
                        };
                        self.ensure_assignable(&place)?;
                        self.mark_var_mutated(&place);
                        self.reinitialize(&place);
                        self.clear_narrowed(name);
                        bindings.push((name.clone(), ty, false));
                    } else {
                        self.scopes.last_mut().unwrap().insert(
                            name.clone(),
                            VarInfo {
                                state: Binding::default(),
                                ty: ty.clone(),
                                mutable: true,
                            },
                        );
                        bindings.push((name.clone(), ty, true));
                    }
                }
                Ok(TypedStmt::TupleDecl {
                    bindings,
                    init: typed_init,
                })
            }
            StmtKind::Assign { target, op, value } => {
                if let ExprKind::Ident(name) = &target.kind
                    && name == "_"
                {
                    if *op != AssignOp::Assign {
                        return Err(CompileError::new(
                            "cannot use compound assignment on discard wildcard '_'",
                            stmt.span,
                        ));
                    }
                    let typed_val = self.check_expr(value, None)?;
                    return Ok(TypedStmt::Expr(typed_val));
                }
                if *op == AssignOp::Assign
                    && let ExprKind::Ident(name) = &target.kind
                    && self.lookup_var(name).is_none()
                {
                    let typed_val = self.check_expr(value, None)?;
                    if typed_val.ty == Type::Void {
                        return Err(CompileError::new(
                            "cannot bind a value of type void",
                            stmt.span,
                        ));
                    }
                    if typed_val.ty == Type::Null {
                        return Err(CompileError::new(
                            "cannot infer type of 'null'; add a type annotation like `x: *Node? = null`",
                            value.span,
                        ));
                    }
                    let typed_val = self.take_owner(typed_val, value.span)?;
                    self.record_type_features(&typed_val.ty);
                    self.scopes.last_mut().unwrap().insert(
                        name.clone(),
                        VarInfo {
                            state: Binding::default(),
                            ty: typed_val.ty.clone(),
                            mutable: true,
                        },
                    );
                    return Ok(TypedStmt::VarDecl {
                        shadows: false,
                        name: name.clone(),
                        ty: typed_val.ty.clone(),
                        init: typed_val,
                    });
                }

                self.ensure_assignable(target)?;
                self.mark_var_mutated(target);
                // When assigning to a narrowed local variable, use its declared (possibly Optional) type!
                let (typed_target, declared_target_ty) = if let ExprKind::Ident(name) = &target.kind
                {
                    let decl_ty = self.lookup_var(name).unwrap().ty.clone();
                    let t = TypedExpr {
                        kind: TypedExprKind::Ident(name.clone()),
                        ty: decl_ty.clone(),
                        unchecked: self.is_unchecked(),
                    };
                    (t, decl_ty)
                } else {
                    let t = self.check_expr(target, None)?;
                    let ty = t.ty.clone();
                    (t, ty)
                };

                let typed_val = self.check_expr(value, Some(&declared_target_ty))?;
                let typed_val = self
                    .coerce_expr(typed_val, &declared_target_ty)
                    .map_err(|m| CompileError::new(m, value.span))?;

                let typed_val = if *op == AssignOp::Assign {
                    if declared_target_ty.is_ref_param()
                        && matches!(&target.kind, ExprKind::Ident(a) if ownership::source_name(&typed_val)==Some(a.as_str()))
                    {
                        return Err(CompileError::new(
                            "cannot move a collection into itself",
                            value.span,
                        ));
                    }
                    let owned = self.take_owner(typed_val, value.span)?;
                    self.reinitialize(target);
                    owned
                } else {
                    typed_val
                };
                if let ExprKind::Ident(name) = &target.kind
                    && matches!(declared_target_ty, Type::Optional(_))
                {
                    if matches!(typed_val.kind, TypedExprKind::LiftOptional(_)) {
                        self.set_narrowed(name);
                    } else {
                        self.clear_narrowed(name);
                    }
                }

                if *op != AssignOp::Assign {
                    if !(declared_target_ty.is_int()
                        || declared_target_ty == Type::Float && *op != AssignOp::ModAssign
                        || declared_target_ty.is_bigint()
                        || declared_target_ty.is_modular() && *op != AssignOp::ModAssign)
                    {
                        return Err(CompileError::new(
                            format!(
                                "compound assignment requires integer type, found {}",
                                declared_target_ty.display()
                            ),
                            stmt.span,
                        ));
                    }
                    let bin_op = match op {
                        AssignOp::AddAssign => BinaryOp::Add,
                        AssignOp::SubAssign => BinaryOp::Sub,
                        AssignOp::MulAssign => BinaryOp::Mul,
                        AssignOp::DivAssign => BinaryOp::Div,
                        AssignOp::ModAssign => BinaryOp::Mod,
                        AssignOp::Assign => unreachable!(),
                    };
                    self.record_arith_feature(bin_op, &declared_target_ty);
                }
                Ok(TypedStmt::Assign {
                    target: typed_target,
                    op: *op,
                    value: typed_val,
                    unchecked: self.is_unchecked(),
                })
            }
            StmtKind::If {
                cond,
                then_body,
                else_body,
            } => {
                let typed_cond = self.check_expr(cond, Some(&Type::Bool))?;
                if typed_cond.ty != Type::Bool {
                    return Err(CompileError::new(
                        format!(
                            "if condition must be bool, found {}",
                            typed_cond.ty.display()
                        ),
                        cond.span,
                    ));
                }
                let null_chk = match_null_check(cond);
                let before = self.moves();
                let typed_then = {
                    self.narrowed_non_null.push(HashSet::new());
                    if let Some((ref v, false)) = null_chk
                        && matches!(self.lookup_var(v).map(|vi| &vi.ty), Some(Type::Optional(_)))
                    {
                        self.set_narrowed(v);
                    }
                    let res = self.check_block(then_body)?;
                    self.narrowed_non_null.pop();
                    res
                };
                let then_moves = self.moves();
                self.restore_moves(&before);
                let typed_else = match else_body {
                    Some(eb) => {
                        self.narrowed_non_null.push(HashSet::new());
                        if let Some((ref v, true)) = null_chk
                            && matches!(
                                self.lookup_var(v).map(|vi| &vi.ty),
                                Some(Type::Optional(_))
                            )
                        {
                            self.set_narrowed(v);
                        }
                        let res = self.check_block(eb)?;
                        self.narrowed_non_null.pop();
                        Some(res)
                    }
                    None => None,
                };
                let mut after = self.moves();
                if else_body.as_deref().is_some_and(block_always_exits) {
                    after.clear();
                }
                if !block_always_exits(then_body) {
                    after.extend(then_moves);
                }
                self.restore_moves(&after);
                // Early-exit narrowing: `if x == null { return ... }` narrows `x` in rest of block!
                if else_body.is_none()
                    && block_always_exits(then_body)
                    && let Some((ref v, true)) = null_chk
                    && matches!(self.lookup_var(v).map(|vi| &vi.ty), Some(Type::Optional(_)))
                {
                    self.set_narrowed(v);
                }
                Ok(TypedStmt::If {
                    cond: typed_cond,
                    then_body: typed_then,
                    else_body: typed_else,
                })
            }
            StmtKind::ForRange {
                var,
                start,
                end,
                inclusive,
                body,
            } => {
                let typed_start = self.check_expr(start, Some(&Type::Int))?;
                let typed_end = self.check_expr(end, Some(&typed_start.ty))?;
                if !typed_start.ty.is_int() || typed_start.ty != typed_end.ty {
                    return Err(CompileError::new(
                        format!(
                            "for-range bounds must have matching integer types, found {} and {}",
                            typed_start.ty.display(),
                            typed_end.ty.display()
                        ),
                        stmt.span,
                    ));
                }
                self.scopes.push(HashMap::new());
                self.fn_scopes.push(HashMap::new());
                self.narrowed_non_null.push(HashSet::new());
                if var != "_" {
                    self.scopes.last_mut().unwrap().insert(
                        var.clone(),
                        VarInfo {
                            state: Binding::default(),
                            ty: typed_start.ty.clone(),
                            mutable: false,
                        },
                    );
                }
                self.loop_entries
                    .push((self.scopes.len() - 1, self.moves()));
                self.loop_depth += 1;
                let mut typed_body = Vec::with_capacity(body.len());
                for s in body {
                    typed_body.push(self.check_stmt(s)?);
                }
                self.loop_depth -= 1;
                self.narrowed_non_null.pop();
                self.fn_scopes.pop();
                self.scopes.pop();
                let (_, loop_moves) = self.loop_entries.pop().unwrap();
                self.finish_loop(loop_moves, stmt.span)?;
                Ok(TypedStmt::ForRange {
                    var: var.clone(),
                    start: typed_start,
                    end: typed_end,
                    inclusive: *inclusive,
                    body: typed_body,
                })
            }
            StmtKind::ForEach {
                vars,
                iter,
                body,
                mode,
            } => {
                let typed_iter = self.check_expr(iter, None)?;
                if *mode == Mode::Mut {
                    if typed_iter.ty == Type::Str {
                        return Err(CompileError::new(
                            "strings do not support mutable iteration",
                            iter.span,
                        ));
                    }
                    if vars.len() > 1 {
                        return Err(CompileError::new(
                            "mutable iteration does not support tuple destructuring",
                            stmt.span,
                        ));
                    }
                    self.ensure_assignable(iter)?;
                    self.mark_var_mutated(iter);
                }
                let typed_iter = self.pass_arg(typed_iter, *mode, iter.span)?;
                let lock = self.lock_iter(iter, *mode);
                let elem_ty = match &typed_iter.ty {
                    Type::Array(inner) | Type::FixedArray(inner, _) => (**inner).clone(),
                    Type::Str => {
                        self.features.contest.insert("chars");
                        Type::Char
                    }
                    other => {
                        return Err(CompileError::new(
                            format!("cannot iterate over type {}", other.display()),
                            iter.span,
                        ));
                    }
                };
                self.scopes.push(HashMap::new());
                self.fn_scopes.push(HashMap::new());
                self.narrowed_non_null.push(HashSet::new());

                let (loop_var, preamble) = if vars.len() == 1 {
                    let var = &vars[0];
                    if var != "_" {
                        self.scopes.last_mut().unwrap().insert(
                            var.clone(),
                            VarInfo {
                                state: Binding {
                                    borrowed: *mode != Mode::Move && elem_ty.is_ref_param(),
                                    ..Binding::default()
                                },
                                ty: elem_ty.clone(),
                                mutable: *mode != Mode::Read,
                            },
                        );
                    }
                    (var.clone(), None)
                } else {
                    let Type::Tuple(ref elem_tys) = elem_ty else {
                        return Err(CompileError::new(
                            format!(
                                "cannot destructure non-tuple element type {} in for loop",
                                elem_ty.display()
                            ),
                            stmt.span,
                        ));
                    };
                    if elem_tys.len() != vars.len() {
                        return Err(CompileError::new(
                            format!(
                                "for loop tuple pattern has {} bindings, but element tuple has {} fields",
                                vars.len(),
                                elem_tys.len()
                            ),
                            stmt.span,
                        ));
                    }
                    let mut bindings = Vec::with_capacity(vars.len());
                    let cur = self.scopes.last_mut().unwrap();
                    for (name, ty) in vars.iter().zip(elem_tys.iter()) {
                        if name == "_" {
                            bindings.push(("_".to_string(), ty.clone(), false));
                            continue;
                        }
                        if cur.contains_key(name) {
                            return Err(CompileError::new(
                                format!("duplicate variable '{}' in for loop pattern", name),
                                stmt.span,
                            ));
                        }
                        cur.insert(
                            name.clone(),
                            VarInfo {
                                state: Binding::default(),
                                ty: ty.clone(),
                                mutable: false,
                            },
                        );
                        bindings.push((name.clone(), ty.clone(), true));
                    }
                    let synth = format!("__sp_for_tup_{}", self.scopes.len());
                    let decl = TypedStmt::TupleDecl {
                        bindings,
                        init: TypedExpr {
                            kind: TypedExprKind::Ident(synth.clone()),
                            ty: elem_ty.clone(),
                            unchecked: self.is_unchecked(),
                        },
                    };
                    (synth, Some(decl))
                };

                self.loop_entries
                    .push((self.scopes.len() - 1, self.moves()));
                self.loop_depth += 1;
                let mut typed_body = Vec::with_capacity(body.len() + usize::from(preamble.is_some()));
                if let Some(decl) = preamble {
                    typed_body.push(decl);
                }
                for s in body {
                    typed_body.push(self.check_stmt(s)?);
                }
                self.loop_depth -= 1;
                self.narrowed_non_null.pop();
                self.fn_scopes.pop();
                self.scopes.pop();
                self.unlock_iter(lock);
                let (_, loop_moves) = self.loop_entries.pop().unwrap();
                self.finish_loop(loop_moves, stmt.span)?;
                Ok(TypedStmt::ForEach {
                    mode: *mode,
                    var: loop_var,
                    elem_ty,
                    iter: typed_iter,
                    body: typed_body,
                })
            }
            StmtKind::While { cond, body } => {
                let before_cond = self.moves();
                let typed_cond = self.check_expr(cond, Some(&Type::Bool))?;
                self.finish_loop(before_cond, cond.span)?;
                if typed_cond.ty != Type::Bool {
                    return Err(CompileError::new(
                        format!(
                            "while condition must be bool, found {}",
                            typed_cond.ty.display()
                        ),
                        cond.span,
                    ));
                }
                let null_chk = match_null_check(cond);
                self.loop_entries.push((self.scopes.len(), self.moves()));
                self.loop_depth += 1;
                self.narrowed_non_null.push(HashSet::new());
                if let Some((ref v, false)) = null_chk
                    && matches!(self.lookup_var(v).map(|vi| &vi.ty), Some(Type::Optional(_)))
                {
                    self.set_narrowed(v);
                }
                let typed_body = self.check_block(body)?;
                self.narrowed_non_null.pop();
                self.loop_depth -= 1;
                let (_, loop_moves) = self.loop_entries.pop().unwrap();
                self.finish_loop(loop_moves, stmt.span)?;
                Ok(TypedStmt::While {
                    cond: typed_cond,
                    body: typed_body,
                })
            }
            StmtKind::UncheckedBlock { body } => {
                self.unchecked_depth += 1;
                let typed_body = self.check_block(body)?;
                self.unchecked_depth -= 1;
                Ok(TypedStmt::UncheckedBlock { body: typed_body })
            }
            StmtKind::Return(expr) => {
                let expected = self
                    .current_fn_stack
                    .last()
                    .map(|(_, ret, _, _)| ret.clone())
                    .ok_or_else(|| {
                        CompileError::new("'return' is only valid inside a function", stmt.span)
                    })?;
                match expr {
                    Some(e) => {
                        let typed = self.check_expr(e, Some(&expected))?;
                        let coerced = self
                            .coerce_expr(typed, &expected)
                            .map_err(|m| CompileError::new(m, e.span))?;
                        Ok(TypedStmt::Return(Some(self.take_owner(coerced, e.span)?)))
                    }
                    None => {
                        if expected != Type::Void {
                            return Err(CompileError::new(
                                format!("expected return value of type {}", expected.display()),
                                stmt.span,
                            ));
                        }
                        Ok(TypedStmt::Return(None))
                    }
                }
            }
            StmtKind::Break => {
                if self.loop_depth == 0 {
                    return Err(CompileError::new("'break' outside of loop", stmt.span));
                }
                self.check_loop_exit(stmt.span)?;
                Ok(TypedStmt::Break)
            }
            StmtKind::Continue => {
                if self.loop_depth == 0 {
                    return Err(CompileError::new("'continue' outside of loop", stmt.span));
                }
                self.check_loop_exit(stmt.span)?;
                Ok(TypedStmt::Continue)
            }
            StmtKind::Expr(e) | StmtKind::TailExpr(e) => {
                Ok(TypedStmt::Expr(self.check_expr(e, None)?))
            }
        }
    }

    fn ensure_assignable(&self, target: &Expr) -> Result<(), CompileError> {
        match &target.kind {
            ExprKind::Ident(name) => {
                let Some(v) = self.lookup_var(name) else {
                    return Err(CompileError::new(
                        format!("undefined variable '{}'", name),
                        target.span,
                    ));
                };
                if v.state.iterating.is_some() {
                    return Err(CompileError::new(
                        format!("cannot modify '{name}' while iterating over it"),
                        target.span,
                    ));
                }
                if !v.mutable {
                    return Err(CompileError::new(
                        format!("cannot assign to immutable variable '{}'", name),
                        target.span,
                    ));
                }
                Ok(())
            }
            ExprKind::Index { target: inner, .. } => {
                // Reject byte assignment into `str` (emits rvalue code point).
                if let ExprKind::Ident(n) = &inner.kind
                    && matches!(self.lookup_var(n).map(|v| &v.ty), Some(Type::Str))
                {
                    return Err(CompileError::new(
                        "cannot assign to a byte of immutable string 'str'",
                        target.span,
                    ));
                }
                // Pointer indexing `v.data![i] = x` is assignable even if `v.data!` is an rvalue pointer!
                if matches!(inner.kind, ExprKind::Unwrap(_) | ExprKind::Deref(_)) {
                    return Ok(());
                }
                self.ensure_assignable(inner)
            }
            ExprKind::MethodCall {
                receiver,
                has_parens: false,
                ..
            } => {
                // Field access via pointer (`a.next = b`) is always assignable even if `a` is an rvalue pointer.
                if let ExprKind::Ident(n) = &receiver.kind
                    && let Some(v) = self.lookup_var(n)
                    && (matches!(v.ty, Type::Ptr(_))
                        || (self.is_narrowed(n) && v.ty.is_ptr_optional()))
                {
                    return Ok(());
                }
                if matches!(
                    receiver.kind,
                    ExprKind::Unwrap(_) | ExprKind::Index { .. } | ExprKind::MethodCall { .. }
                ) {
                    return Ok(());
                }
                self.ensure_assignable(receiver)
            }
            ExprKind::Deref(_) => Ok(()),
            _ => Err(CompileError::new(
                "expression is not assignable",
                target.span,
            )),
        }
    }

    fn record_arith_feature(&mut self, op: BinaryOp, ty: &Type) {
        if self.is_unchecked() {
            return;
        }
        match (ty, op) {
            (Type::Int, BinaryOp::Add) => self.features.chk_add_i64 = true,
            (Type::Int, BinaryOp::Sub) => self.features.chk_sub_i64 = true,
            (Type::Int, BinaryOp::Mul) => self.features.chk_mul_i64 = true,
            (Type::Int, BinaryOp::Div) => self.features.chk_div_i64 = true,
            (Type::Int, BinaryOp::Mod) => self.features.chk_mod_i64 = true,
            (Type::U64, BinaryOp::Div) => self.features.chk_div_u64 = true,
            (Type::U64, BinaryOp::Mod) => self.features.chk_mod_u64 = true,
            (Type::I128, BinaryOp::Add) => self.features.chk_add_i128 = true,
            (Type::I128, BinaryOp::Sub) => self.features.chk_sub_i128 = true,
            (Type::I128, BinaryOp::Mul) => self.features.chk_mul_i128 = true,
            (Type::I128, BinaryOp::Div) => self.features.chk_div_i128 = true,
            (Type::I128, BinaryOp::Mod) => self.features.chk_mod_i128 = true,
            _ => {}
        }
    }

    fn record_io_type(&mut self, ty: &Type) {
        match ty {
            Type::I128 => self.features.io_i128 = true,
            Type::Float => {
                self.features.io_float = true;
                self.features.uses_str = true;
            }
            Type::Str => {
                self.features.io_str = true;
                self.features.uses_str = true;
            }
            Type::U64 => self.features.io_u64 = true,
            Type::Bool => self.features.io_bool = true,
            Type::Char => self.features.io_char = true,
            Type::Tuple(elems) => {
                self.features.uses_tuple = true;
                for e in elems {
                    self.record_io_type(e);
                }
            }
            Type::Array(inner) => {
                self.features.uses_vec = true;
                self.record_io_type(inner);
            }
            Type::FixedArray(inner, _) => self.record_io_type(inner),
            Type::Collection(name, args)
                if matches!(
                    name.as_str(),
                    "HashMap" | "OrderedMap" | "HashSet" | "OrderedSet"
                ) =>
            {
                for arg in args {
                    self.record_io_type(arg);
                }
            }
            _ => {}
        }
    }

    fn check_if_expr_branch(
        &mut self,
        stmts: &[Stmt],
        null_chk: Option<&(String, bool)>,
        is_else: bool,
        expected: Option<&Type>,
    ) -> Result<(Vec<TypedStmt>, TypedExpr), CompileError> {
        let Some((last, init)) = stmts.split_last() else {
            return Err(CompileError::new(
                "if expression branch cannot be empty; it must end with an expression",
                Span::new(0, 0),
            ));
        };
        let StmtKind::TailExpr(tail) = &last.kind else {
            return Err(CompileError::new(
                "if expression branch must end with a value expression (omit ';')",
                last.span,
            ));
        };
        self.scopes.push(HashMap::new());
        self.fn_scopes.push(HashMap::new());
        self.narrowed_non_null.push(HashSet::new());
        self.memo_deps.push(Vec::new());
        if let Some((v, is_eq)) = null_chk
            && *is_eq == is_else
            && matches!(self.lookup_var(v).map(|vi| &vi.ty), Some(Type::Optional(_)))
        {
            self.set_narrowed(v);
        }
        let res = (|| {
            let mut typed_init = Vec::with_capacity(init.len());
            for s in init {
                typed_init.push(self.check_stmt(s)?);
            }
            let typed_tail = self.check_expr(tail, expected)?;
            let typed_tail = self.take_owner(typed_tail, tail.span)?;
            Ok((typed_init, typed_tail))
        })();
        self.memo_deps.pop();
        self.narrowed_non_null.pop();
        self.fn_scopes.pop();
        self.scopes.pop();
        res
    }

    fn check_expr(
        &mut self,
        expr: &Expr,
        expected: Option<&Type>,
    ) -> Result<TypedExpr, CompileError> {
        let unchecked = self.is_unchecked();
        match &expr.kind {
            ExprKind::IntLit(magnitude) => {
                let v = i128::try_from(*magnitude)
                    .map_err(|_| CompileError::new("integer literal overflows i128", expr.span))?;
                let exp_unwrapped = expected.and_then(|e| e.unwrap_optional()).or(expected);
                let ty = match exp_unwrapped {
                    Some(Type::U64) => {
                        if v > u64::MAX as i128 {
                            return Err(CompileError::new(
                                format!("integer literal {} out of range for u64", v),
                                expr.span,
                            ));
                        }
                        Type::U64
                    }
                    Some(Type::I128) => Type::I128,
                    _ => {
                        if v > i64::MAX as i128 {
                            Type::I128
                        } else {
                            Type::Int
                        }
                    }
                };
                Ok(TypedExpr {
                    kind: TypedExprKind::IntLit(v),
                    ty,
                    unchecked,
                })
            }
            ExprKind::BoolLit(b) => Ok(TypedExpr {
                kind: TypedExprKind::BoolLit(*b),
                ty: Type::Bool,
                unchecked,
            }),
            ExprKind::FloatLit(s) => Ok(TypedExpr {
                kind: TypedExprKind::FloatLit(s.clone()),
                ty: Type::Float,
                unchecked,
            }),
            ExprKind::Format(parts) => {
                self.features.uses_str = true;
                let mut typed = Vec::with_capacity(parts.len());
                for part in parts {
                    typed.push(match part {
                        FormatPart::Text(s) => FormatPart::Text(s.clone()),
                        FormatPart::Field { value, spec } => {
                            let mut v = self.printable(value)?;
                            spec.validate(&v.ty)?;
                            if v.ty.is_int() && b"fFeEgG%".contains(&spec.kind) {
                                v = Self::to_float(v);
                            }
                            self.features.format = true;
                            self.features.format_float |= v.ty == Type::Float;
                            FormatPart::Field {
                                value: v,
                                spec: spec.clone(),
                            }
                        }
                    });
                }
                Ok(TypedExpr {
                    kind: TypedExprKind::Format(typed),
                    ty: Type::Str,
                    unchecked,
                })
            }
            ExprKind::StrLit(s) => {
                self.features.uses_str = true;
                Ok(TypedExpr {
                    kind: TypedExprKind::StrLit(s.clone()),
                    ty: Type::Str,
                    unchecked,
                })
            }
            ExprKind::CharLit(c) => {
                self.features.uses_char = true;
                Ok(TypedExpr {
                    kind: TypedExprKind::CharLit(*c),
                    ty: Type::Char,
                    unchecked,
                })
            }
            ExprKind::NullLit => {
                if let Some(exp @ Type::Optional(_)) = expected {
                    self.record_type_features(exp);
                    Ok(TypedExpr {
                        kind: TypedExprKind::NullLit,
                        ty: exp.clone(),
                        unchecked,
                    })
                } else {
                    Ok(TypedExpr {
                        kind: TypedExprKind::NullLit,
                        ty: Type::Null,
                        unchecked,
                    })
                }
            }
            ExprKind::Ident(name) => {
                if name == "_" {
                    return Err(CompileError::new(
                        "cannot read from discard wildcard '_'",
                        expr.span,
                    ));
                }
                if name == "Heap" && self.lookup_var("Heap").is_none() {
                    self.features.uses_allocator = true;
                    return Ok(TypedExpr {
                        kind: TypedExprKind::HeapAlloc,
                        ty: Type::Allocator,
                        unchecked,
                    });
                }
                if self.lookup_var(name).is_none()
                    && let Some(sig) = self.lookup_fn(name).cloned()
                {
                    if sig.is_local && sig.is_recursive && !sig.deep {
                        return Err(CompileError::new(
                            format!(
                                "recursive local function '{}' cannot be passed as a value; wrap it in a lambda",
                                name
                            ),
                            expr.span,
                        ));
                    }
                    if sig.modes.iter().any(|m| *m != Mode::Read) {
                        return Err(CompileError::new(
                            format!(
                                "function '{}' with mut/move parameters cannot be passed as a value",
                                name
                            ),
                            expr.span,
                        ));
                    }
                    let fn_ty = Type::Fn(sig.params, Box::new(sig.ret));
                    self.record_type_features(&fn_ty);
                    return Ok(TypedExpr {
                        kind: TypedExprKind::Ident(name.clone()),
                        ty: fn_ty,
                        unchecked,
                    });
                }
                let Some(info) = self.lookup_var(name).cloned() else {
                    return Err(CompileError::new(
                        format!("undefined variable '{}'", name),
                        expr.span,
                    ));
                };
                self.record_capture(name, false);
                if info.state.moved {
                    return Err(CompileError::new(
                        format!("use of moved value '{name}'"),
                        expr.span,
                    ));
                }
                if info.state.iterating == Some(Mode::Mut) {
                    return Err(CompileError::new(
                        format!("'{name}' is exclusively borrowed by the loop"),
                        expr.span,
                    ));
                }
                // Apply flow-sensitive narrowing for `Optional(T)` locals proven non-null!
                if self.is_narrowed(name)
                    && let Type::Optional(inner) = info.ty
                {
                    return Ok(TypedExpr {
                        kind: TypedExprKind::Unwrap(Box::new(TypedExpr {
                            kind: TypedExprKind::Ident(name.clone()),
                            ty: Type::Optional(inner.clone()),
                            unchecked: true, // proven non-null by narrowing!
                        })),
                        ty: *inner,
                        unchecked,
                    });
                }
                Ok(TypedExpr {
                    kind: TypedExprKind::Ident(name.clone()),
                    ty: info.ty,
                    unchecked,
                })
            }
            ExprKind::StructLit {
                name,
                type_args,
                fields,
            } => {
                let Some(def) = self.struct_defs.get(name).cloned() else {
                    return Err(CompileError::new(
                        format!("unknown struct '{}'", name),
                        expr.span,
                    ));
                };
                let concrete_args = if !type_args.is_empty() {
                    if type_args.len() != def.type_params.len() {
                        return Err(CompileError::new(
                            format!(
                                "struct '{}' expects {} type argument(s), found {}",
                                name,
                                def.type_params.len(),
                                type_args.len()
                            ),
                            expr.span,
                        ));
                    }
                    let texprs = extract_type_exprs(type_args, name)?;
                    let mut out = Vec::with_capacity(texprs.len());
                    for te in &texprs {
                        out.push(self.resolve_type(te)?);
                    }
                    out
                } else if def.type_params.is_empty() {
                    Vec::new()
                } else if let Some(Type::Struct(en, ea)) =
                    expected.and_then(|e| e.unwrap_optional()).or(expected)
                {
                    if en == name && ea.len() == def.type_params.len() {
                        ea.clone()
                    } else {
                        return Err(CompileError::new(
                            format!("cannot infer type arguments for struct '{}'", name),
                            expr.span,
                        ));
                    }
                } else {
                    // Try inferring from field expressions against struct definition!
                    let mut inferred = HashMap::new();
                    for (fname, fexpr) in fields {
                        if let Some(fd) = def.fields.iter().find(|f| &f.name == fname)
                            && let Ok(te) = self.check_expr(fexpr, None)
                        {
                            self.unify_type_expr(&fd.ty, &te.ty, &def.type_params, &mut inferred);
                        }
                    }
                    let mut out = Vec::with_capacity(def.type_params.len());
                    for tp in &def.type_params {
                        let Some(ct) = inferred.get(tp) else {
                            return Err(CompileError::new(
                                format!(
                                    "cannot infer type argument '{}' for struct '{}'",
                                    tp, name
                                ),
                                expr.span,
                            ));
                        };
                        out.push(ct.clone());
                    }
                    out
                };

                let st_ty = Type::Struct(name.clone(), concrete_args.clone());
                self.ensure_struct_instantiated(&st_ty, expr.span)?;
                self.record_type_features(&st_ty);
                let typed_st = self.instantiated_structs[&(name.clone(), concrete_args)].clone();

                let mut provided: HashMap<&str, &Expr> = HashMap::new();
                for (fname, fexpr) in fields {
                    if provided.insert(fname.as_str(), fexpr).is_some() {
                        return Err(CompileError::new(
                            format!("duplicate field '{}' in struct '{}'", fname, name),
                            fexpr.span,
                        ));
                    }
                }
                for (fname, _) in fields {
                    if !typed_st.fields.iter().any(|(df, _)| df == fname) {
                        return Err(CompileError::new(
                            format!("struct '{}' has no field '{}'", name, fname),
                            expr.span,
                        ));
                    }
                }

                let mut typed_fields = Vec::with_capacity(typed_st.fields.len());
                for (fname, fty) in &typed_st.fields {
                    let Some(fexpr) = provided.get(fname.as_str()) else {
                        return Err(CompileError::new(
                            format!("missing field '{}' in struct '{}'", fname, name),
                            expr.span,
                        ));
                    };
                    let val = self.check_expr(fexpr, Some(fty))?;
                    let coerced = self
                        .coerce_expr(val, fty)
                        .map_err(|m| CompileError::new(m, fexpr.span))?;
                    typed_fields.push((fname.clone(), self.take_owner(coerced, fexpr.span)?));
                }

                Ok(TypedExpr {
                    kind: TypedExprKind::StructLit {
                        cpp_name: typed_st.cpp_name,
                        fields: typed_fields,
                    },
                    ty: st_ty,
                    unchecked,
                })
            }
            ExprKind::AddrOf(inner) => {
                self.ensure_assignable(inner)?;
                let tinner = if let ExprKind::Ident(n) = &inner.kind {
                    if let Some(vi) = self.lookup_var(n).cloned() {
                        // Taking `&x` may mutate `x` (e.g. set an optional back to `null`),
                        // so clear narrowing and expose the declared type!
                        self.clear_narrowed(n);
                        TypedExpr {
                            kind: TypedExprKind::Ident(n.clone()),
                            ty: vi.ty,
                            unchecked,
                        }
                    } else {
                        self.check_expr(inner, None)?
                    }
                } else {
                    self.check_expr(inner, None)?
                };
                let ty = Type::Ptr(Box::new(tinner.ty.clone()));
                Ok(TypedExpr {
                    kind: TypedExprKind::AddrOf(Box::new(tinner)),
                    ty,
                    unchecked,
                })
            }
            ExprKind::Deref(inner) => {
                let tinner = self.check_expr(inner, None)?;
                let Type::Ptr(elem) = tinner.ty.clone() else {
                    return Err(CompileError::new(
                        format!(
                            "cannot dereference non-pointer type {}",
                            tinner.ty.display()
                        ),
                        expr.span,
                    ));
                };
                Ok(TypedExpr {
                    kind: TypedExprKind::Deref(Box::new(tinner)),
                    ty: *elem,
                    unchecked,
                })
            }
            ExprKind::Unwrap(inner) => {
                let tinner = self.check_expr(inner, None)?;
                let Type::Optional(elem) = tinner.ty.clone() else {
                    return Err(CompileError::new(
                        format!(
                            "postfix '!' requires optional type T?, found {}",
                            tinner.ty.display()
                        ),
                        expr.span,
                    ));
                };
                if !unchecked {
                    self.features.chk_unwrap = true;
                }
                Ok(TypedExpr {
                    kind: TypedExprKind::Unwrap(Box::new(tinner)),
                    ty: *elem,
                    unchecked,
                })
            }
            ExprKind::OptField { receiver, field } => {
                let trecv = self.check_expr(receiver, None)?;
                let inner = match &trecv.ty {
                    Type::Optional(i) => i.as_ref(),
                    other => {
                        return Err(CompileError::new(
                            format!("'?.' requires optional receiver, found {}", other.display()),
                            receiver.span,
                        ));
                    }
                };
                let (st_name, st_args, via_ptr) = match inner {
                    Type::Ptr(p) => match p.as_ref() {
                        Type::Struct(n, a) => (n.clone(), a.clone(), true),
                        other => {
                            return Err(CompileError::new(
                                format!("cannot access field '{}' on {}", field, other.display()),
                                expr.span,
                            ));
                        }
                    },
                    Type::Struct(n, a) => (n.clone(), a.clone(), false),
                    other => {
                        return Err(CompileError::new(
                            format!("cannot access field '{}' on {}", field, other.display()),
                            expr.span,
                        ));
                    }
                };
                let st_ty = Type::Struct(st_name.clone(), st_args.clone());
                self.ensure_struct_instantiated(&st_ty, expr.span)?;
                let st = &self.instantiated_structs[&(st_name.clone(), st_args)];
                let Some((_, fty)) = st.fields.iter().find(|(fnm, _)| fnm == field) else {
                    return Err(CompileError::new(
                        format!("struct '{}' has no field '{}'", st_name, field),
                        expr.span,
                    ));
                };
                let fty = fty.clone();
                let (res_ty, field_is_opt) = if matches!(fty, Type::Optional(_)) {
                    (fty, true)
                } else {
                    (Type::Optional(Box::new(fty)), false)
                };
                self.record_type_features(&res_ty);
                Ok(TypedExpr {
                    kind: TypedExprKind::OptField {
                        receiver: Box::new(trecv),
                        field: field.clone(),
                        via_ptr,
                        field_is_opt,
                    },
                    ty: res_ty,
                    unchecked,
                })
            }
            ExprKind::If {
                cond,
                then_body,
                else_body,
            } => {
                let typed_cond = self.check_expr(cond, Some(&Type::Bool))?;
                if typed_cond.ty != Type::Bool {
                    return Err(CompileError::new(
                        format!(
                            "if condition must be bool, found {}",
                            typed_cond.ty.display()
                        ),
                        cond.span,
                    ));
                }
                let null_chk = match_null_check(cond);
                let before = self.moves();
                let (then_stmts, then_val) =
                    self.check_if_expr_branch(then_body, null_chk.as_ref(), false, expected)?;
                let then_moves = self.moves();
                self.restore_moves(&before);
                let else_hint = expected.or(if matches!(then_val.ty, Type::Null) {
                    None
                } else {
                    Some(&then_val.ty)
                });
                let (else_stmts, else_val) =
                    self.check_if_expr_branch(else_body, null_chk.as_ref(), true, else_hint)?;

                let mut after = self.moves();
                after.extend(then_moves);
                self.restore_moves(&after);
                let (then_val, else_val) = Self::promote_pair(then_val, else_val);
                let (ty, then_val, else_val) = if then_val.ty == else_val.ty {
                    if then_val.ty == Type::Null {
                        return Err(CompileError::new(
                            "cannot infer type of 'if' expression when both branches are 'null'",
                            expr.span,
                        ));
                    }
                    (then_val.ty.clone(), then_val, else_val)
                } else if Self::can_coerce(&else_val.ty, &then_val.ty) {
                    let target = then_val.ty.clone();
                    let c = self
                        .coerce_expr(else_val, &target)
                        .map_err(|m| CompileError::new(m, expr.span))?;
                    (target, then_val, c)
                } else if Self::can_coerce(&then_val.ty, &else_val.ty) {
                    let target = else_val.ty.clone();
                    let c = self
                        .coerce_expr(then_val, &target)
                        .map_err(|m| CompileError::new(m, expr.span))?;
                    (target, c, else_val)
                } else if matches!(then_val.ty, Type::Null) && else_val.ty != Type::Void {
                    let opt = Type::Optional(Box::new(else_val.ty.clone()));
                    self.record_type_features(&opt);
                    let tl = self
                        .coerce_expr(then_val, &opt)
                        .map_err(|m| CompileError::new(m, expr.span))?;
                    let tr = self
                        .coerce_expr(else_val, &opt)
                        .map_err(|m| CompileError::new(m, expr.span))?;
                    (opt, tl, tr)
                } else if matches!(else_val.ty, Type::Null) && then_val.ty != Type::Void {
                    let opt = Type::Optional(Box::new(then_val.ty.clone()));
                    self.record_type_features(&opt);
                    let tl = self
                        .coerce_expr(then_val, &opt)
                        .map_err(|m| CompileError::new(m, expr.span))?;
                    let tr = self
                        .coerce_expr(else_val, &opt)
                        .map_err(|m| CompileError::new(m, expr.span))?;
                    (opt, tl, tr)
                } else {
                    return Err(CompileError::new(
                        format!(
                            "if expression branches have incompatible types: {} and {}",
                            then_val.ty.display(),
                            else_val.ty.display()
                        ),
                        expr.span,
                    ));
                };
                Ok(TypedExpr {
                    kind: TypedExprKind::If {
                        cond: Box::new(typed_cond),
                        then_stmts,
                        then_val: Box::new(then_val),
                        else_stmts,
                        else_val: Box::new(else_val),
                    },
                    ty,
                    unchecked,
                })
            }
            ExprKind::Lambda {
                params,
                ret_type,
                body,
            } => {
                let (p_hints, r_hint) =
                    match expected.and_then(|e| e.unwrap_optional()).or(expected) {
                        Some(Type::Fn(ep, er)) => (Some(ep.as_slice()), Some(er.as_ref())),
                        _ => (None, None),
                    };
                self.check_lambda(params, ret_type.as_ref(), body, p_hints, r_hint, expr.span)
            }
            ExprKind::Coalesce { lhs, rhs } => {
                let tlhs = self.check_expr(lhs, None)?;
                let Type::Optional(inner) = tlhs.ty.clone() else {
                    return Err(CompileError::new(
                        format!(
                            "'??' left operand must be optional T?, found {}",
                            tlhs.ty.display()
                        ),
                        lhs.span,
                    ));
                };
                let trhs = self.check_expr(rhs, Some(inner.as_ref()))?;
                if trhs.ty == *inner {
                    Ok(TypedExpr {
                        kind: TypedExprKind::Coalesce {
                            lhs: Box::new(tlhs),
                            rhs: Box::new(trhs),
                        },
                        ty: *inner,
                        unchecked,
                    })
                } else if trhs.ty == Type::Optional(inner.clone()) || trhs.ty == Type::Null {
                    let opt_ty = Type::Optional(inner);
                    let trhs = self
                        .coerce_expr(trhs, &opt_ty)
                        .map_err(|m| CompileError::new(m, rhs.span))?;
                    Ok(TypedExpr {
                        kind: TypedExprKind::Coalesce {
                            lhs: Box::new(tlhs),
                            rhs: Box::new(trhs),
                        },
                        ty: opt_ty,
                        unchecked,
                    })
                } else {
                    Err(CompileError::new(
                        format!(
                            "'??' fallback mismatch: expected {} or {}, found {}",
                            inner.display(),
                            Type::Optional(inner).display(),
                            trhs.ty.display()
                        ),
                        rhs.span,
                    ))
                }
            }
            ExprKind::Unary { op, expr: inner } => {
                if *op == UnaryOp::Neg
                    && let ExprKind::IntLit(v) = inner.kind
                {
                    let neg = if v == 1u128 << 127 {
                        i128::MIN
                    } else {
                        -i128::try_from(v).map_err(|_| {
                            CompileError::new("integer literal overflows i128", expr.span)
                        })?
                    };
                    let exp_unwrapped = expected.and_then(|e| e.unwrap_optional()).or(expected);
                    let ty = match exp_unwrapped {
                        Some(Type::I128) => Type::I128,
                        _ if neg >= i64::MIN as i128 && neg <= i64::MAX as i128 => Type::Int,
                        _ => Type::I128,
                    };
                    return Ok(TypedExpr {
                        kind: TypedExprKind::IntLit(neg),
                        ty,
                        unchecked,
                    });
                }
                let typed = self.check_expr(inner, expected)?;
                match op {
                    UnaryOp::Move => self.take_owner(typed, inner.span),
                    UnaryOp::Neg => {
                        if !typed.ty.is_signed() {
                            return Err(CompileError::new(
                                format!("cannot negate type {}", typed.ty.display()),
                                expr.span,
                            ));
                        }
                        if !unchecked {
                            match typed.ty {
                                Type::Int => self.features.chk_neg_i64 = true,
                                Type::I128 => self.features.chk_neg_i128 = true,
                                _ => {}
                            }
                        }
                        let ty = typed.ty.clone();
                        Ok(TypedExpr {
                            kind: TypedExprKind::Unary {
                                op: *op,
                                expr: Box::new(typed),
                            },
                            ty,
                            unchecked,
                        })
                    }
                    UnaryOp::Not => {
                        if typed.ty != Type::Bool {
                            return Err(CompileError::new(
                                format!("'!' requires bool, found {}", typed.ty.display()),
                                expr.span,
                            ));
                        }
                        Ok(TypedExpr {
                            kind: TypedExprKind::Unary {
                                op: *op,
                                expr: Box::new(typed),
                            },
                            ty: Type::Bool,
                            unchecked,
                        })
                    }
                    UnaryOp::BitNot => {
                        if !typed.ty.is_int() {
                            return Err(CompileError::new(
                                format!("'~' requires integer, found {}", typed.ty.display()),
                                expr.span,
                            ));
                        }
                        let ty = typed.ty.clone();
                        Ok(TypedExpr {
                            kind: TypedExprKind::Unary {
                                op: *op,
                                expr: Box::new(typed),
                            },
                            ty,
                            unchecked,
                        })
                    }
                }
            }
            ExprKind::Binary { op, lhs, rhs } => {
                // Allow `x == null` and `x != null` with optional narrowing for `&&`.
                if matches!(op, BinaryOp::And) {
                    let tlhs = self.check_expr(lhs, Some(&Type::Bool))?;
                    self.narrowed_non_null.push(HashSet::new());
                    if let Some((ref v, false)) = match_null_check(lhs)
                        && matches!(self.lookup_var(v).map(|vi| &vi.ty), Some(Type::Optional(_)))
                    {
                        self.set_narrowed(v);
                    }
                    let trhs = self.check_expr(rhs, Some(&Type::Bool))?;
                    self.narrowed_non_null.pop();
                    if tlhs.ty != Type::Bool || trhs.ty != Type::Bool {
                        return Err(CompileError::new(
                            format!(
                                "logical operator requires bool operands, found {} and {}",
                                tlhs.ty.display(),
                                trhs.ty.display()
                            ),
                            expr.span,
                        ));
                    }
                    return Ok(TypedExpr {
                        kind: TypedExprKind::Binary {
                            op: *op,
                            lhs: Box::new(tlhs),
                            rhs: Box::new(trhs),
                        },
                        ty: Type::Bool,
                        unchecked,
                    });
                }

                if matches!(op, BinaryOp::Eq | BinaryOp::Ne)
                    && (matches!(lhs.kind, ExprKind::NullLit)
                        || matches!(rhs.kind, ExprKind::NullLit))
                {
                    let (other, null_on_left) = if matches!(lhs.kind, ExprKind::NullLit) {
                        (rhs, true)
                    } else {
                        (lhs, false)
                    };
                    // Evaluate without narrowing so `x == null` inspects the optional itself.
                    let tother = if let ExprKind::Ident(n) = &other.kind {
                        if let Some(vi) = self.lookup_var(n).cloned() {
                            TypedExpr {
                                kind: TypedExprKind::Ident(n.clone()),
                                ty: vi.ty,
                                unchecked,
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
                            expr.span,
                        ));
                    }
                    let tnull = TypedExpr {
                        kind: TypedExprKind::NullLit,
                        ty: tother.ty.clone(),
                        unchecked,
                    };
                    let (tl, tr) = if null_on_left {
                        (tnull, tother)
                    } else {
                        (tother, tnull)
                    };
                    return Ok(TypedExpr {
                        kind: TypedExprKind::Binary {
                            op: *op,
                            lhs: Box::new(tl),
                            rhs: Box::new(tr),
                        },
                        ty: Type::Bool,
                        unchecked,
                    });
                }

                let (tlhs, trhs) = if !matches!(op, BinaryOp::Shl | BinaryOp::Shr)
                    && matches!(lhs.kind, ExprKind::IntLit(_))
                    && !matches!(rhs.kind, ExprKind::IntLit(_))
                {
                    let r = self.check_expr(rhs, expected)?;
                    let l = self.check_expr(lhs, Some(&r.ty))?;
                    (l, r)
                } else {
                    let l = self.check_expr(lhs, expected)?;
                    let r_exp = if matches!(op, BinaryOp::Shl | BinaryOp::Shr) {
                        Some(&Type::Int)
                    } else {
                        Some(&l.ty)
                    };
                    let r = self.check_expr(rhs, r_exp)?;
                    (l, r)
                };

                let (tlhs, trhs) = Self::promote_pair(tlhs, trhs);
                match op {
                    BinaryOp::And | BinaryOp::Or => {
                        if tlhs.ty != Type::Bool || trhs.ty != Type::Bool {
                            return Err(CompileError::new(
                                format!(
                                    "logical operator requires bool operands, found {} and {}",
                                    tlhs.ty.display(),
                                    trhs.ty.display()
                                ),
                                expr.span,
                            ));
                        }
                        Ok(TypedExpr {
                            kind: TypedExprKind::Binary {
                                op: *op,
                                lhs: Box::new(tlhs),
                                rhs: Box::new(trhs),
                            },
                            ty: Type::Bool,
                            unchecked,
                        })
                    }
                    BinaryOp::Eq | BinaryOp::Ne => {
                        if tlhs.ty == Type::Void || trhs.ty == Type::Void {
                            return Err(CompileError::new("cannot compare void values", expr.span));
                        }
                        let (tl, tr) = if tlhs.ty == trhs.ty {
                            (tlhs, trhs)
                        } else if Self::can_coerce(&trhs.ty, &tlhs.ty) {
                            let target = tlhs.ty.clone();
                            let c = self
                                .coerce_expr(trhs, &target)
                                .map_err(|m| CompileError::new(m, expr.span))?;
                            (tlhs, c)
                        } else if Self::can_coerce(&tlhs.ty, &trhs.ty) {
                            let target = trhs.ty.clone();
                            let c = self
                                .coerce_expr(tlhs, &target)
                                .map_err(|m| CompileError::new(m, expr.span))?;
                            (c, trhs)
                        } else {
                            return Err(CompileError::new(
                                format!(
                                    "cannot compare {} and {}",
                                    tlhs.ty.display(),
                                    trhs.ty.display()
                                ),
                                expr.span,
                            ));
                        };
                        Ok(TypedExpr {
                            kind: TypedExprKind::Binary {
                                op: *op,
                                lhs: Box::new(tl),
                                rhs: Box::new(tr),
                            },
                            ty: Type::Bool,
                            unchecked,
                        })
                    }
                    BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge => {
                        if tlhs.ty != trhs.ty
                            || !(tlhs.ty.is_number()
                                || tlhs.ty.is_bigint()
                                || tlhs.ty == Type::Str
                                || tlhs.ty == Type::Char)
                        {
                            return Err(CompileError::new(
                                format!(
                                    "cannot order {} and {}",
                                    tlhs.ty.display(),
                                    trhs.ty.display()
                                ),
                                expr.span,
                            ));
                        }
                        Ok(TypedExpr {
                            kind: TypedExprKind::Binary {
                                op: *op,
                                lhs: Box::new(tlhs),
                                rhs: Box::new(trhs),
                            },
                            ty: Type::Bool,
                            unchecked,
                        })
                    }
                    BinaryOp::Shl | BinaryOp::Shr => {
                        if !tlhs.ty.is_int() || !trhs.ty.is_int() {
                            return Err(CompileError::new(
                                format!(
                                    "shift requires integers, found {} and {}",
                                    tlhs.ty.display(),
                                    trhs.ty.display()
                                ),
                                expr.span,
                            ));
                        }
                        self.features.chk_shift |= !unchecked;
                        let ty = tlhs.ty.clone();
                        Ok(TypedExpr {
                            kind: TypedExprKind::Binary {
                                op: *op,
                                lhs: Box::new(tlhs),
                                rhs: Box::new(trhs),
                            },
                            ty,
                            unchecked,
                        })
                    }
                    BinaryOp::Add
                    | BinaryOp::Sub
                    | BinaryOp::Mul
                    | BinaryOp::Div
                    | BinaryOp::Mod
                    | BinaryOp::BitAnd
                    | BinaryOp::BitOr
                    | BinaryOp::BitXor => {
                        let char_result = match (*op, &tlhs.ty, &trhs.ty) {
                            (BinaryOp::Sub, Type::Char, Type::Char) => Some(Type::Int),
                            (BinaryOp::Add, Type::Char, Type::Int)
                            | (BinaryOp::Sub, Type::Char, Type::Int)
                            | (BinaryOp::Add, Type::Int, Type::Char) => Some(Type::Char),
                            _ => None,
                        };
                        if let Some(ty) = char_result {
                            return Ok(TypedExpr {
                                kind: TypedExprKind::Binary {
                                    op: *op,
                                    lhs: Box::new(tlhs),
                                    rhs: Box::new(trhs),
                                },
                                ty,
                                unchecked,
                            });
                        }
                        if !tlhs.ty.supports_arithmetic(*op) || tlhs.ty != trhs.ty {
                            return Err(CompileError::new(
                                format!(
                                    "operator {:?} is not defined for {} and {}",
                                    op,
                                    tlhs.ty.display(),
                                    trhs.ty.display()
                                ),
                                expr.span,
                            ));
                        }
                        self.record_arith_feature(*op, &tlhs.ty);
                        let ty = tlhs.ty.clone();
                        Ok(TypedExpr {
                            kind: TypedExprKind::Binary {
                                op: *op,
                                lhs: Box::new(tlhs),
                                rhs: Box::new(trhs),
                            },
                            ty,
                            unchecked,
                        })
                    }
                }
            }
            ExprKind::Call {
                callee,
                type_args,
                args,
            } => self.check_call(callee, type_args, args, expr.span),
            ExprKind::MethodCall {
                receiver,
                method,
                type_args,
                args,
                has_parens,
            } => self.check_method_call(receiver, method, type_args, args, *has_parens, expr.span),
            ExprKind::Index {
                target,
                index,
                from_end,
            } => {
                let ttarget = self.check_expr(target, None)?;
                if matches!(ttarget.ty, Type::Collection(..)) {
                    return self.collection_index(ttarget, index, *from_end, expr.span);
                }
                let tidx = self.check_expr(index, Some(&Type::Int))?;
                if tidx.ty != Type::Int {
                    return Err(CompileError::new(
                        format!("index must be int, found {}", tidx.ty.display()),
                        index.span,
                    ));
                }
                let elem_ty = match &ttarget.ty {
                    Type::Array(inner) | Type::FixedArray(inner, _) => (**inner).clone(),
                    Type::Ptr(inner) => {
                        if *from_end {
                            return Err(CompileError::new(
                                "raw pointer does not support end-relative indexing",
                                expr.span,
                            ));
                        }
                        (**inner).clone()
                    }
                    Type::Str => {
                        self.features.uses_char = true;
                        Type::Char
                    }
                    other => {
                        return Err(CompileError::new(
                            format!("cannot index into type {}", other.display()),
                            target.span,
                        ));
                    }
                };
                if !matches!(ttarget.ty, Type::Ptr(_)) {
                    if unchecked {
                        self.features.unchecked_idx = true;
                    } else if *from_end {
                        self.features.chk_idx_end = true;
                    } else {
                        self.features.chk_idx = true;
                    }
                }
                Ok(TypedExpr {
                    kind: TypedExprKind::Index {
                        target: Box::new(ttarget),
                        index: Box::new(tidx),
                        from_end: *from_end,
                    },
                    ty: elem_ty,
                    unchecked,
                })
            }
            ExprKind::ArrayLit(elems) => {
                let fixed = if let Some(Type::FixedArray(_, n)) = expected {
                    if elems.len() != *n {
                        return Err(CompileError::new(
                            format!(
                                "fixed array length mismatch: expected {n}, found {}",
                                elems.len()
                            ),
                            expr.span,
                        ));
                    }
                    self.features.uses_fixed_array = true;
                    Some(*n)
                } else {
                    self.features.uses_vec = true;
                    None
                };
                let array_ty = |elem| match fixed {
                    Some(n) => Type::FixedArray(Box::new(elem), n),
                    None => Type::Array(Box::new(elem)),
                };
                let elem_expected = match expected {
                    Some(Type::Array(inner) | Type::FixedArray(inner, _)) => Some(inner.as_ref()),
                    _ => None,
                };
                if elems.is_empty() {
                    let elem_ty = elem_expected.cloned().ok_or_else(|| {
                        CompileError::new(
                            "cannot infer element type of empty array literal '[]'; add a type annotation",
                            expr.span,
                        )
                    })?;
                    return Ok(TypedExpr {
                        kind: TypedExprKind::ArrayLit(Vec::new()),
                        ty: array_ty(elem_ty),
                        unchecked,
                    });
                }
                let mut typed = Vec::with_capacity(elems.len());
                let first = self.check_expr(&elems[0], elem_expected)?;
                let mut elem_ty = elem_expected.cloned().unwrap_or_else(|| first.ty.clone());
                let first = self
                    .coerce_expr(first, &elem_ty)
                    .map_err(|m| CompileError::new(m, elems[0].span))?;
                typed.push(self.take_owner(first, elems[0].span)?);
                for e in &elems[1..] {
                    let te = self.check_expr(e, Some(&elem_ty))?;
                    if elem_expected.is_none() && elem_ty.is_int() && te.ty == Type::Float {
                        elem_ty = Type::Float;
                        typed = typed.into_iter().map(Self::to_float).collect();
                    }
                    let te = self
                        .coerce_expr(te, &elem_ty)
                        .map_err(|m| CompileError::new(m, e.span))?;
                    typed.push(self.take_owner(te, e.span)?);
                }
                Ok(TypedExpr {
                    kind: TypedExprKind::ArrayLit(typed),
                    ty: array_ty(elem_ty),
                    unchecked,
                })
            }
            ExprKind::ArrayRepeat { value, count } => {
                if let Some(Type::FixedArray(inner, n)) = expected {
                    self.features.uses_fixed_array = true;
                    let ExprKind::IntLit(c) = count.kind else {
                        return Err(CompileError::new(
                            "fixed array repeat count must be an integer literal",
                            count.span,
                        ));
                    };
                    if c != *n as u128 {
                        return Err(CompileError::new(
                            format!("fixed array length mismatch: expected {}, found {}", n, c),
                            count.span,
                        ));
                    }
                    let tval = self.check_expr(value, Some(inner.as_ref()))?;
                    let tval = self
                        .coerce_expr(tval, inner.as_ref())
                        .map_err(|m| CompileError::new(m, value.span))?;
                    return Ok(TypedExpr {
                        kind: TypedExprKind::FixedArrayRepeat {
                            value: Box::new(tval),
                            count: *n,
                        },
                        ty: Type::FixedArray(inner.clone(), *n),
                        unchecked,
                    });
                }
                self.features.uses_vec = true;
                let elem_expected = match expected {
                    Some(Type::Array(inner)) => Some(inner.as_ref()),
                    _ => None,
                };
                let tval = self.check_expr(value, elem_expected)?;
                let elem_ty = elem_expected.cloned().unwrap_or_else(|| tval.ty.clone());
                let tval = self
                    .coerce_expr(tval, &elem_ty)
                    .map_err(|m| CompileError::new(m, value.span))?;
                let tcnt = self.check_expr(count, Some(&Type::Int))?;
                if tcnt.ty != Type::Int {
                    return Err(CompileError::new(
                        format!(
                            "array repeat count must be int, found {}",
                            tcnt.ty.display()
                        ),
                        count.span,
                    ));
                }
                self.features.chk_size = true;
                Ok(TypedExpr {
                    kind: TypedExprKind::ArrayRepeat {
                        value: Box::new(tval),
                        count: Box::new(tcnt),
                    },
                    ty: Type::Array(Box::new(elem_ty)),
                    unchecked,
                })
            }
            ExprKind::TupleLit(elems) => {
                self.features.uses_tuple = true;
                let mut typed = Vec::with_capacity(elems.len());
                let mut tys = Vec::with_capacity(elems.len());
                for (i, e) in elems.iter().enumerate() {
                    let exp = match expected {
                        Some(Type::Tuple(ts)) => ts.get(i),
                        _ => None,
                    };
                    let te = self.check_expr(e, exp)?;
                    let te = if let Some(ex) = exp {
                        self.coerce_expr(te, ex)
                            .map_err(|m| CompileError::new(m, e.span))?
                    } else {
                        te
                    };
                    tys.push(te.ty.clone());
                    typed.push(self.take_owner(te, e.span)?);
                }
                Ok(TypedExpr {
                    kind: TypedExprKind::TupleLit(typed),
                    ty: Type::Tuple(tys),
                    unchecked,
                })
            }
            ExprKind::Range { .. } => Err(CompileError::new(
                "range expression 'a..b' can only be used in 'for', 'random', or 'random_array'",
                expr.span,
            )),
            ExprKind::Cast { expr: inner, ty } => {
                let target_ty = self.resolve_type(ty)?;
                self.ensure_struct_instantiated(&target_ty, ty.span)?;
                self.record_type_features(&target_ty);
                let tinner = self.check_expr(inner, Some(&target_ty))?;
                if tinner.ty == target_ty {
                    return Ok(tinner);
                }
                if tinner.ty == Type::Null && matches!(target_ty, Type::Optional(_)) {
                    return Ok(TypedExpr {
                        kind: TypedExprKind::NullLit,
                        ty: target_ty,
                        unchecked,
                    });
                }
                self.features.float_cast |=
                    tinner.ty == Type::Float && target_ty.is_int() && !unchecked;
                let ok = (tinner.ty.is_number() && target_ty.is_number())
                    || (tinner.ty == Type::Bool && target_ty.is_int())
                    || (tinner.ty == Type::Char && target_ty.is_int())
                    || (tinner.ty.is_int() && target_ty == Type::Char);
                if !ok {
                    return Err(CompileError::new(
                        format!(
                            "invalid cast from {} to {}",
                            tinner.ty.display(),
                            target_ty.display()
                        ),
                        expr.span,
                    ));
                }
                Ok(TypedExpr {
                    kind: TypedExprKind::Cast {
                        expr: Box::new(ExprTypeCast { expr: tinner }),
                        target_ty: target_ty.clone(),
                    },
                    ty: target_ty,
                    unchecked,
                })
            }
        }
    }

    fn require_positional<'a>(
        args: &'a [CallArg],
        fn_name: &str,
    ) -> Result<Vec<&'a Expr>, CompileError> {
        let mut out = Vec::with_capacity(args.len());
        for a in args {
            if let Some(n) = &a.name {
                return Err(CompileError::new(
                    format!("unexpected named argument '{}' in '{}'", n, fn_name),
                    a.span,
                ));
            }
            out.push(&a.value);
        }
        Ok(out)
    }

    fn printable(&mut self, arg: &Expr) -> Result<TypedExpr, CompileError> {
        let unchecked = self.is_unchecked();
        let mut ta = self.check_expr(arg, None)?;
        // Print residues and arbitrary-precision integers through the scalar writers.
        if ta.ty.is_modular() || ta.ty.is_bigint() {
            let (name, ty) = if ta.ty.is_modular() {
                ("value", Type::Int)
            } else {
                ("str", Type::Str)
            };
            ta = TypedExpr {
                kind: TypedExprKind::LibraryCall {
                    receiver: Some(Box::new(ta)),
                    name: name.into(),
                    args: vec![],
                },
                ty,
                unchecked,
            };
        }
        if ta.ty.is_print_container() {
            if !ta.ty.is_printable_nested() {
                return Err(CompileError::new(
                    format!(
                        "cannot print value of type {}; its elements include an unsupported value type",
                        ta.ty.display()
                    ),
                    arg.span,
                ));
            }
            self.features.uses_collection_print = true;
            self.features.io_str = true;
            self.record_type_features(&ta.ty);
            self.record_io_type(&ta.ty);
            return Ok(ta);
        }
        if !matches!(
            ta.ty,
            Type::Int
                | Type::U64
                | Type::I128
                | Type::Float
                | Type::Bool
                | Type::Char
                | Type::Str
        ) {
            return Err(CompileError::new(
                format!("cannot print value of type {}", ta.ty.display()),
                arg.span,
            ));
        }
        Ok(ta)
    }

    fn check_call(
        &mut self,
        callee: &str,
        type_args: &[TypeArg],
        args: &[CallArg],
        span: Span,
    ) -> Result<TypedExpr, CompileError> {
        let unchecked = self.is_unchecked();
        let pos_args = Self::require_positional(args, callee)?;
        if self.lookup_fn(callee).is_none()
            && !self.fn_templates.contains_key(callee)
            && args.iter().any(|arg| arg.mode != Mode::Read)
        {
            return Err(CompileError::new(
                "unexpected argument modifier on builtin",
                span,
            ));
        }
        if type_args.is_empty()
            && self.lookup_fn(callee).is_none()
            && !self.fn_templates.contains_key(callee)
        {
            if let Some(call) = self.check_m4_call(callee, &pos_args, span)? {
                return Ok(call);
            }
            if let Some(call) = self.contest_builtin(callee, &pos_args, span)? {
                return Ok(call);
            }
        }
        if contest::arity(callee).is_some() || callee == "Vec" {
            return Err(CompileError::new(
                format!("use '{callee}.new(...)' to construct {callee}"),
                span,
            ));
        }
        match callee {
            "read" => {
                self.features.fast_in = true;
                if type_args.is_empty() {
                    return Err(CompileError::new(
                        "read requires at least one type argument, e.g. read<int>()",
                        span,
                    ));
                }
                let texprs = extract_type_exprs(type_args, "read")?;
                let mut resolved = Vec::with_capacity(texprs.len());
                for ta in &texprs {
                    let t = self.resolve_type(ta)?;
                    if !matches!(
                        t,
                        Type::Int
                            | Type::U64
                            | Type::I128
                            | Type::Float
                            | Type::Bool
                            | Type::Char
                            | Type::Str
                    ) {
                        return Err(CompileError::new(
                            format!("cannot read type {}", t.display()),
                            ta.span,
                        ));
                    }
                    self.record_io_type(&t);
                    if t == Type::Char {
                        self.features.uses_char = true;
                    }
                    resolved.push(t);
                }
                if pos_args.is_empty() {
                    if resolved.len() == 1 {
                        let t = resolved.remove(0);
                        Ok(TypedExpr {
                            kind: TypedExprKind::ReadScalar(t.clone()),
                            ty: t,
                            unchecked,
                        })
                    } else {
                        self.features.uses_tuple = true;
                        let ty = Type::Tuple(resolved.clone());
                        Ok(TypedExpr {
                            kind: TypedExprKind::ReadTuple(resolved),
                            ty,
                            unchecked,
                        })
                    }
                } else if pos_args.len() == 1 && resolved.len() == 1 {
                    let count = self.check_expr(pos_args[0], Some(&Type::Int))?;
                    if count.ty != Type::Int {
                        return Err(CompileError::new(
                            format!("read<T>(n) count must be int, found {}", count.ty.display()),
                            pos_args[0].span,
                        ));
                    }
                    self.features.uses_vec = true;
                    let elem_ty = resolved.remove(0);
                    self.features.chk_size = true;
                    Ok(TypedExpr {
                        kind: TypedExprKind::ReadArray {
                            elem_ty: elem_ty.clone(),
                            count: Box::new(count),
                        },
                        ty: Type::Array(Box::new(elem_ty)),
                        unchecked,
                    })
                } else {
                    Err(CompileError::new(
                        "invalid arguments to read<...>(...): expected 0 args or 1 count arg with 1 type",
                        span,
                    ))
                }
            }
            "print" | "println" => {
                self.features.fast_out = true;
                let mut targs = Vec::with_capacity(pos_args.len());
                for arg in pos_args {
                    let ta = self.printable(arg)?;
                    self.record_io_type(&ta.ty);
                    targs.push(ta);
                }
                Ok(TypedExpr {
                    kind: TypedExprKind::Print {
                        args: targs,
                        newline: callee == "println",
                    },
                    ty: Type::Void,
                    unchecked,
                })
            }
            "min" | "max" => {
                if pos_args.len() != 2 {
                    return Err(CompileError::new(
                        format!("{} expects 2 arguments, found {}", callee, pos_args.len()),
                        span,
                    ));
                }
                let a = self.check_expr(pos_args[0], None)?;
                let b = self.check_expr(pos_args[1], Some(&a.ty))?;
                let (a, b) = Self::promote_pair(a, b);
                if !a.ty.is_number() || a.ty != b.ty {
                    return Err(CompileError::new(
                        format!(
                            "{} expects matching numeric types, found {} and {}",
                            callee,
                            a.ty.display(),
                            b.ty.display()
                        ),
                        span,
                    ));
                }
                self.features.uses_minmax = true;
                let ty = a.ty.clone();
                let kind = if callee == "min" {
                    TypedExprKind::BuiltinMin(Box::new(a), Box::new(b))
                } else {
                    TypedExprKind::BuiltinMax(Box::new(a), Box::new(b))
                };
                Ok(TypedExpr {
                    kind,
                    ty,
                    unchecked,
                })
            }
            "abs" => {
                if pos_args.len() != 1 {
                    return Err(CompileError::new(
                        format!("abs expects 1 argument, found {}", pos_args.len()),
                        span,
                    ));
                }
                let a = self.check_expr(pos_args[0], None)?;
                self.features.float_math |= a.ty == Type::Float;
                if !a.ty.is_signed() {
                    return Err(CompileError::new(
                        format!("abs expects a signed number, found {}", a.ty.display()),
                        span,
                    ));
                }
                if !unchecked {
                    match a.ty {
                        Type::Int => self.features.chk_neg_i64 = true,
                        Type::I128 => self.features.chk_neg_i128 = true,
                        _ => {}
                    }
                }
                self.features.uses_abs = true;
                let ty = a.ty.clone();
                Ok(TypedExpr {
                    kind: TypedExprKind::BuiltinAbs(Box::new(a)),
                    ty,
                    unchecked,
                })
            }
            "chmin" | "chmax" => {
                if pos_args.len() != 2 {
                    return Err(CompileError::new(
                        format!("{} expects 2 arguments, found {}", callee, pos_args.len()),
                        span,
                    ));
                }
                self.ensure_assignable(pos_args[0])?;
                self.mark_var_mutated(pos_args[0]);
                let a = self.check_expr(pos_args[0], None)?;
                let b = self.check_expr(pos_args[1], Some(&a.ty))?;
                let b = self
                    .coerce_expr(b, &a.ty)
                    .map_err(|m| CompileError::new(m, span))?;
                if !a.ty.is_number() || a.ty != b.ty {
                    return Err(CompileError::new(
                        format!(
                            "{} expects matching numeric types, found {} and {}",
                            callee,
                            a.ty.display(),
                            b.ty.display()
                        ),
                        span,
                    ));
                }
                let kind = if callee == "chmin" {
                    TypedExprKind::BuiltinChmin(Box::new(a), Box::new(b))
                } else {
                    TypedExprKind::BuiltinChmax(Box::new(a), Box::new(b))
                };
                Ok(TypedExpr {
                    kind,
                    ty: Type::Bool,
                    unchecked,
                })
            }
            _ => {
                // Check generic function template first!
                if let Some(tmpl) = self.fn_templates.get(callee).cloned() {
                    return self.check_template_call(&tmpl, type_args, args, None, span);
                }

                if !type_args.is_empty() {
                    return Err(CompileError::new(
                        format!("function '{}' is not generic", callee),
                        span,
                    ));
                }
                let Some(sig) = self.lookup_fn(callee).cloned() else {
                    if let Some(var) = self.lookup_var(callee).cloned()
                        && let Type::Fn(fparams, fret) = var.ty
                    {
                        if pos_args.len() != fparams.len() {
                            return Err(CompileError::new(
                                format!(
                                    "function '{}' expects {} arguments, found {}",
                                    callee,
                                    fparams.len(),
                                    pos_args.len()
                                ),
                                span,
                            ));
                        }
                        let mut targs = Vec::with_capacity(pos_args.len());
                        for (arg, pty) in pos_args.iter().zip(fparams.iter()) {
                            let ta = self.check_expr(arg, Some(pty))?;
                            let ta = self
                                .coerce_expr(ta, pty)
                                .map_err(|m| CompileError::new(m, arg.span))?;
                            targs.push(ta);
                        }
                        return Ok(TypedExpr {
                            kind: TypedExprKind::Call {
                                callee: callee.to_string(),
                                target: CallTarget::LocalNonRec,
                                args: targs,
                            },
                            ty: *fret,
                            unchecked,
                        });
                    }
                    return Err(CompileError::new(
                        format!("unknown function '{}'", callee),
                        span,
                    ));
                };
                if sig.is_memo
                    && let Some(mutated_var) = self.memo_dirty.get(callee)
                {
                    return Err(CompileError::new(
                        format!(
                            "@memo function '{}' depends on captured variable '{}' which was mutated after declaration (call {}.clear() first or avoid mutating '{}')",
                            callee, mutated_var, callee, mutated_var
                        ),
                        span,
                    ));
                }
                if pos_args.len() != sig.params.len() {
                    return Err(CompileError::new(
                        format!(
                            "function '{}' expects {} arguments, found {}",
                            callee,
                            sig.params.len(),
                            pos_args.len()
                        ),
                        span,
                    ));
                }
                self.check_captures(&sig.captures, args, span)?;
                self.check_modes(args, &sig.modes)?;
                let mut targs = Vec::with_capacity(pos_args.len());
                for (arg, pty) in pos_args.iter().zip(sig.params.iter()) {
                    let ta = self.check_expr(arg, Some(pty))?;
                    if sig.modes[targs.len()] == Mode::Mut && &ta.ty != pty {
                        return Err(CompileError::new(
                            "mutable argument must match the parameter type exactly",
                            arg.span,
                        ));
                    }
                    let ta = self
                        .coerce_expr(ta, pty)
                        .map_err(|m| CompileError::new(m, arg.span))?;
                    targs.push(self.pass_arg(ta, sig.modes[targs.len()], arg.span)?);
                }

                let is_self = self
                    .current_fn_stack
                    .last()
                    .map(|(cur_name, _, _, _)| cur_name == callee)
                    .unwrap_or(false);

                let target = if is_self && sig.deep {
                    CallTarget::DeepSelf
                } else if !sig.is_local {
                    CallTarget::Global
                } else if !sig.is_recursive || sig.deep {
                    CallTarget::LocalNonRec
                } else if is_self {
                    CallTarget::LocalRecSelf
                } else {
                    CallTarget::LocalRecOuter
                };

                Ok(TypedExpr {
                    kind: TypedExprKind::Call {
                        callee: callee.to_string(),
                        target,
                        args: targs,
                    },
                    ty: sig.ret,
                    unchecked,
                })
            }
        }
    }

    fn check_template_call(
        &mut self,
        tmpl: &FnTemplate,
        explicit_type_args: &[TypeArg],
        args: &[CallArg],
        self_arg: Option<TypedExpr>,
        span: Span,
    ) -> Result<TypedExpr, CompileError> {
        let pos_args = Self::require_positional(args, &tmpl.key)?;
        let modes: Vec<_> = tmpl
            .params
            .iter()
            .skip(usize::from(self_arg.is_some()))
            .map(|p| p.mode)
            .collect();
        self.check_modes(args, &modes)?;
        let total_args = pos_args.len() + if self_arg.is_some() { 1 } else { 0 };
        if total_args != tmpl.params.len() {
            return Err(CompileError::new(
                format!(
                    "function '{}' expects {} arguments, found {}",
                    tmpl.key,
                    tmpl.params.len(),
                    total_args
                ),
                span,
            ));
        }

        // Determine concrete type arguments (either explicit or inferred from argument types).
        let mut inferred_args: Vec<Option<TypedExpr>> = Vec::new();
        let concrete_type_args = if !explicit_type_args.is_empty() {
            if explicit_type_args.len() != tmpl.type_params.len() {
                return Err(CompileError::new(
                    format!(
                        "function '{}' expects {} type argument(s), found {}",
                        tmpl.key,
                        tmpl.type_params.len(),
                        explicit_type_args.len()
                    ),
                    span,
                ));
            }
            let texprs = extract_type_exprs(explicit_type_args, &tmpl.key)?;
            let mut out = Vec::with_capacity(texprs.len());
            for te in &texprs {
                out.push(self.resolve_type(te)?);
            }
            out
        } else if tmpl.type_params.is_empty() {
            Vec::new()
        } else {
            let mut inferred = HashMap::new();
            let mut p_idx = 0;
            if let Some(ref sa) = self_arg {
                self.unify_type_expr(&tmpl.params[0].ty, &sa.ty, &tmpl.type_params, &mut inferred);
                p_idx = 1;
            }
            inferred_args.reserve(pos_args.len());
            for (arg, param) in pos_args.iter().zip(tmpl.params[p_idx..].iter()) {
                if let Ok(ta) = self.check_expr(arg, None) {
                    self.unify_type_expr(&param.ty, &ta.ty, &tmpl.type_params, &mut inferred);
                    inferred_args.push(Some(ta));
                } else {
                    inferred_args.push(None);
                }
            }
            let mut out = Vec::with_capacity(tmpl.type_params.len());
            for tp in &tmpl.type_params {
                let Some(ct) = inferred.get(tp) else {
                    return Err(CompileError::new(
                        format!(
                            "cannot infer type argument '{}' in call to '{}'",
                            tp, tmpl.key
                        ),
                        span,
                    ));
                };
                out.push(ct.clone());
            }
            out
        };

        let cpp_name = self.instantiate_fn_template(&tmpl.key, &concrete_type_args, span)?;

        // Resolve expected parameter & return types under the instantiated substitution.
        let saved_subst = std::mem::take(&mut self.type_subst);
        for (tp, ct) in tmpl.type_params.iter().zip(concrete_type_args.iter()) {
            self.type_subst.insert(tp.clone(), ct.clone());
        }
        let mut expected_params = Vec::with_capacity(tmpl.params.len());
        for p in &tmpl.params {
            expected_params.push(self.resolve_type(&p.ty)?);
        }
        let ret_ty = match &tmpl.ret_type {
            Some(rt) => self.resolve_type(rt)?,
            None => Type::Void,
        };
        self.type_subst = saved_subst;

        let mut typed_args = Vec::with_capacity(total_args);
        let mut p_idx = 0;
        if let Some(sa) = self_arg {
            let coerced = self
                .coerce_expr(sa, &expected_params[0])
                .map_err(|m| CompileError::new(m, span))?;
            typed_args.push(coerced);
            p_idx = 1;
        }
        let mut cached_iter = inferred_args.into_iter();
        for (arg, exp) in pos_args.iter().zip(expected_params[p_idx..].iter()) {
            let ta = match cached_iter.next().flatten() {
                Some(ta) if Self::can_coerce(&ta.ty, exp) => ta,
                _ => self.check_expr(arg, Some(exp))?,
            };
            if tmpl.params[typed_args.len()].mode == Mode::Mut && &ta.ty != exp {
                return Err(CompileError::new(
                    "mutable argument must match the parameter type exactly",
                    arg.span,
                ));
            }
            let coerced = self
                .coerce_expr(ta, exp)
                .map_err(|m| CompileError::new(m, arg.span))?;
            typed_args.push(self.pass_arg(
                coerced,
                tmpl.params[typed_args.len()].mode,
                arg.span,
            )?);
        }

        let is_self = self
            .current_fn_stack
            .last()
            .map(|(cur_name, _, _, _)| cur_name == &cpp_name)
            .unwrap_or(false);
        let target = if is_self && tmpl.deep {
            CallTarget::DeepSelf
        } else {
            CallTarget::Global
        };

        Ok(TypedExpr {
            kind: TypedExprKind::Call {
                callee: cpp_name,
                target,
                args: typed_args,
            },
            ty: ret_ty,
            unchecked: self.is_unchecked(),
        })
    }

    fn check_method_call(
        &mut self,
        receiver: &Expr,
        method: &str,
        type_args: &[TypeArg],
        args: &[CallArg],
        has_parens: bool,
        span: Span,
    ) -> Result<TypedExpr, CompileError> {
        let unchecked = self.is_unchecked();

        // Memo cache clear: `dp.clear()` on a `@memo` function name!
        if let ExprKind::Ident(fn_name) = &receiver.kind
            && method == "clear"
            && args.is_empty()
            && type_args.is_empty()
            && let Some(sig) = self.lookup_fn(fn_name).cloned()
            && sig.is_memo
        {
            if !has_parens {
                return Err(CompileError::new(
                    "method 'clear' must be called with parentheses: '.clear()'",
                    span,
                ));
            }
            self.memo_dirty.remove(fn_name);
            return Ok(TypedExpr {
                kind: TypedExprKind::MemoClear(fn_name.clone()),
                ty: Type::Void,
                unchecked,
            });
        }

        // Static constructors on type names: `Arena.new`, `MyVec.new<int>(...)`
        if let ExprKind::Ident(type_name) = &receiver.kind
            && self.lookup_var(type_name).is_none()
        {
            if type_name == "Arena" {
                if method == "new" && args.is_empty() && type_args.is_empty() {
                    if !has_parens {
                        return Err(CompileError::new(
                            "method 'new' must be called with parentheses: 'Arena.new()'",
                            span,
                        ));
                    }
                    self.features.uses_arena = true;
                    self.features.uses_allocator = true;
                    self.features.uses_vec = true;
                    return Ok(TypedExpr {
                        kind: TypedExprKind::ArenaNew,
                        ty: Type::Arena,
                        unchecked,
                    });
                }
                return Err(CompileError::new(
                    format!("unknown static method 'Arena.{}'", method),
                    span,
                ));
            }
            if type_name == "Vec" {
                if method != "new" {
                    return Err(CompileError::new(
                        format!("unknown static method 'Vec.{method}'"),
                        span,
                    ));
                }
                if !has_parens {
                    return Err(CompileError::new(
                        "method 'new' must be called with parentheses: 'Vec.new<T>()'",
                        span,
                    ));
                }
                if args.iter().any(|arg| arg.mode != Mode::Read) {
                    return Err(CompileError::new(
                        "unexpected argument modifier on builtin",
                        span,
                    ));
                }
                let pos_args = Self::require_positional(args, "Vec.new")?;
                self.features.uses_vec = true;
                if type_args.len() != 1 {
                    return Err(CompileError::new(
                        "Vec.new expects 1 type argument, e.g. Vec.new<int>()",
                        span,
                    ));
                }
                let texprs = extract_type_exprs(type_args, "Vec")?;
                let elem_ty = self.resolve_type(&texprs[0])?;
                if elem_ty == Type::Void {
                    return Err(CompileError::new(
                        "void is not a Vec element type",
                        texprs[0].span,
                    ));
                }
                self.ensure_struct_instantiated(&elem_ty, texprs[0].span)?;
                self.record_type_features(&elem_ty);
                return if pos_args.is_empty() {
                    Ok(TypedExpr {
                        kind: TypedExprKind::ArrayLit(Vec::new()),
                        ty: Type::Array(Box::new(elem_ty)),
                        unchecked,
                    })
                } else if pos_args.len() == 2 {
                    let val = self.check_expr(pos_args[0], Some(&elem_ty))?;
                    let val = self
                        .coerce_expr(val, &elem_ty)
                        .map_err(|m| CompileError::new(m, pos_args[0].span))?;
                    let cnt = self.check_expr(pos_args[1], Some(&Type::Int))?;
                    if cnt.ty != Type::Int {
                        return Err(CompileError::new(
                            format!("Vec count must be int, found {}", cnt.ty.display()),
                            pos_args[1].span,
                        ));
                    }
                    self.features.chk_size = true;
                    Ok(TypedExpr {
                        kind: TypedExprKind::ArrayRepeat {
                            value: Box::new(val),
                            count: Box::new(cnt),
                        },
                        ty: Type::Array(Box::new(elem_ty)),
                        unchecked,
                    })
                } else {
                    Err(CompileError::new(
                        "Vec.new<T>(...) expects 0 arguments or (fill, count)",
                        span,
                    ))
                };
            }
            if contest::arity(type_name).is_some() {
                if method != "new" {
                    return Err(CompileError::new(
                        format!("unknown static method '{type_name}.{method}'"),
                        span,
                    ));
                }
                if !has_parens {
                    return Err(CompileError::new(
                        format!("method 'new' must be called with parentheses: '{type_name}.new()'"),
                        span,
                    ));
                }
                if args.iter().any(|arg| arg.mode != Mode::Read) {
                    return Err(CompileError::new(
                        "unexpected argument modifier on builtin",
                        span,
                    ));
                }
                let pos_args = Self::require_positional(args, method)?;
                return self.collection_call(type_name, type_args, &pos_args, span);
            }
            let static_key = format!("{}.{}", type_name, method);
            if let Some(tmpl) = self.fn_templates.get(&static_key).cloned() {
                if !has_parens {
                    return Err(CompileError::new(
                        format!("method '{}' must be called with parentheses", method),
                        span,
                    ));
                }

                return self.check_template_call(&tmpl, type_args, args, None, span);
            }
        }

        let pos_args = Self::require_positional(args, method)?;
        let trecv = self.check_expr(receiver, None)?;

        // Arena methods: `arena.new(val)`, `arena.array<T>(n)`, `arena.reset()`, `arena.allocator()`
        if trecv.ty == Type::Arena {
            if !has_parens {
                return Err(CompileError::new(
                    format!("method '{}' must be called with parentheses", method),
                    span,
                ));
            }
            return self.check_arena_method(trecv, method, type_args, &pos_args, span);
        }
        // Allocator methods: `alloc.new(val)`, `alloc.array<T>(n)`, `alloc.free(ptr, count)`
        if trecv.ty == Type::Allocator {
            if !has_parens {
                return Err(CompileError::new(
                    format!("method '{}' must be called with parentheses", method),
                    span,
                ));
            }
            return self.check_allocator_method(trecv, method, type_args, &pos_args, span);
        }

        // Struct / *Struct field access (with `.` auto-deref on pointers!) and struct methods.
        let struct_info = match &trecv.ty {
            Type::Struct(n, a) => Some((n.clone(), a.clone(), false)),
            Type::Ptr(inner) => match inner.as_ref() {
                Type::Struct(n, a) => Some((n.clone(), a.clone(), true)),
                _ => None,
            },
            _ => None,
        };
        if let Some((st_name, st_args, via_ptr)) = struct_info {
            let st_ty = Type::Struct(st_name.clone(), st_args.clone());
            self.ensure_struct_instantiated(&st_ty, span)?;
            if !has_parens {
                let st = &self.instantiated_structs[&(st_name.clone(), st_args.clone())];
                if let Some((_, fty)) = st.fields.iter().find(|(fnm, _)| fnm == method) {
                    return Ok(TypedExpr {
                        kind: TypedExprKind::FieldAccess {
                            receiver: Box::new(trecv),
                            field: method.to_string(),
                            via_ptr,
                        },
                        ty: fty.clone(),
                        unchecked,
                    });
                }
            }
            // Receiver method call `v.push(x)` -> `fn StructName.push(self: *StructName<T>, x: T)`
            let method_key = format!("{}.{}", st_name, method);
            if let Some(tmpl) = self.fn_templates.get(&method_key).cloned() {
                if !has_parens {
                    return Err(CompileError::new(
                        format!(
                            "method '{}' must be called with parentheses: '.{}()'",
                            method, method
                        ),
                        span,
                    ));
                }
                let self_expr = if via_ptr {
                    trecv
                } else {
                    self.ensure_assignable(receiver)?;
                    let ptr_ty = Type::Ptr(Box::new(trecv.ty.clone()));
                    TypedExpr {
                        kind: TypedExprKind::AddrOf(Box::new(trecv)),
                        ty: ptr_ty,
                        unchecked,
                    }
                };
                return self.check_template_call(&tmpl, type_args, args, Some(self_expr), span);
            }
            return Err(CompileError::new(
                format!("struct '{}' has no field or method '{}'", st_name, method),
                span,
            ));
        }

        if !type_args.is_empty() {
            return Err(CompileError::new(
                format!("method '{}' does not take type arguments", method),
                span,
            ));
        }
        if args.iter().any(|arg| {
            arg.mode != Mode::Read
                && !(method == "push"
                    && matches!(trecv.ty, Type::Array(_))
                    && arg.mode == Mode::Move)
        }) {
            return Err(CompileError::new(
                "unexpected argument modifier on builtin method",
                span,
            ));
        }
        let method = if method == "clone" { "copy" } else { method };
        if matches!(trecv.ty, Type::Collection(..)) {
            return self.collection_method(receiver, trecv, method, &pos_args, has_parens, span);
        }
        if !has_parens {
            return Err(CompileError::new(
                format!(
                    "method '{}' must be called with parentheses: '.{}()'",
                    method, method
                ),
                span,
            ));
        }
        if trecv.ty == Type::Str && method == "chars" && pos_args.is_empty() {
            return self
                .contest_builtin("chars", &[receiver], span)
                .map(Option::unwrap);
        }
        if trecv.ty == Type::Str && matches!(method, "trim" | "split") {
            return Ok(self
                .check_m4_str_method(trecv, method, &pos_args, span)?
                .unwrap());
        }
        match (&trecv.ty, method) {
            (Type::Array(_), "len") | (Type::FixedArray(_, _), "len") | (Type::Str, "len") => {
                if !pos_args.is_empty() {
                    return Err(CompileError::new("len() takes no arguments", span));
                }
                Ok(TypedExpr {
                    kind: TypedExprKind::MethodCall {
                        receiver: Box::new(trecv),
                        method: MethodKind::Len,
                        args: Vec::new(),
                    },
                    ty: Type::Int,
                    unchecked,
                })
            }
            (Type::Array(_) | Type::FixedArray(_, _) | Type::Str, "empty") => {
                if !pos_args.is_empty() {
                    return Err(CompileError::new("empty() takes no arguments", span));
                }
                Ok(TypedExpr {
                    kind: TypedExprKind::MethodCall {
                        receiver: Box::new(trecv),
                        method: MethodKind::Empty,
                        args: Vec::new(),
                    },
                    ty: Type::Bool,
                    unchecked,
                })
            }
            (Type::Array(inner), "push") => {
                self.ensure_assignable(receiver)?;
                self.mark_var_mutated(receiver);
                let inner = (**inner).clone();
                if pos_args.len() != 1 {
                    return Err(CompileError::new("push() expects 1 argument", span));
                }
                let val = self.check_expr(pos_args[0], Some(&inner))?;
                let val = self.take_owner(val, pos_args[0].span)?;
                let val = self
                    .coerce_expr(val, &inner)
                    .map_err(|m| CompileError::new(m, pos_args[0].span))?;
                Ok(TypedExpr {
                    kind: TypedExprKind::MethodCall {
                        receiver: Box::new(trecv),
                        method: MethodKind::Push,
                        args: vec![val],
                    },
                    ty: Type::Void,
                    unchecked,
                })
            }
            (Type::Array(inner), "pop") => {
                // Popping a newly produced array consumes its own storage.
                // Only receivers backed by existing bindings need mutation checks.
                if !matches!(
                    trecv.kind,
                    TypedExprKind::ArrayLit(_)
                        | TypedExprKind::ArrayRepeat { .. }
                        | TypedExprKind::ReadArray { .. }
                        | TypedExprKind::Call { .. }
                        | TypedExprKind::MethodCall {
                            method: MethodKind::Copy | MethodKind::CopyRange | MethodKind::Pop,
                            ..
                        }
                ) {
                    self.ensure_assignable(receiver)?;
                    self.mark_var_mutated(receiver);
                }
                let inner = (**inner).clone();
                if !pos_args.is_empty() {
                    return Err(CompileError::new("pop() takes no arguments", span));
                }
                if !unchecked {
                    self.features.chk_nonempty = true;
                }
                Ok(TypedExpr {
                    kind: TypedExprKind::MethodCall {
                        receiver: Box::new(trecv),
                        method: MethodKind::Pop,
                        args: Vec::new(),
                    },
                    ty: inner,
                    unchecked,
                })
            }
            (Type::Array(inner) | Type::FixedArray(inner, _), "count") => {
                if pos_args.len() != 1 {
                    return Err(CompileError::new(
                        format!("count() expects 1 argument, found {}", pos_args.len()),
                        span,
                    ));
                }
                let inner = (**inner).clone();
                let pred_ty = Type::Fn(vec![inner.clone()], Box::new(Type::Bool));
                if matches!(pos_args[0].kind, ExprKind::Lambda { .. }) {
                    let pred = self.check_expr(pos_args[0], Some(&pred_ty))?;
                    if pred.ty != pred_ty {
                        return Err(CompileError::new(
                            format!(
                                "count() predicate must have type {}, found {}",
                                pred_ty.display(),
                                pred.ty.display()
                            ),
                            pos_args[0].span,
                        ));
                    }
                    return Ok(TypedExpr {
                        kind: TypedExprKind::MethodCall {
                            receiver: Box::new(trecv),
                            method: MethodKind::CountPred,
                            args: vec![pred],
                        },
                        ty: Type::Int,
                        unchecked,
                    });
                }
                let arg = self.check_expr(pos_args[0], Some(&inner))?;
                if arg.ty == pred_ty {
                    Ok(TypedExpr {
                        kind: TypedExprKind::MethodCall {
                            receiver: Box::new(trecv),
                            method: MethodKind::CountPred,
                            args: vec![arg],
                        },
                        ty: Type::Int,
                        unchecked,
                    })
                } else {
                    let coerced = self
                        .coerce_expr(arg, &inner)
                        .map_err(|m| CompileError::new(m, pos_args[0].span))?;
                    Ok(TypedExpr {
                        kind: TypedExprKind::MethodCall {
                            receiver: Box::new(trecv),
                            method: MethodKind::CountVal,
                            args: vec![coerced],
                        },
                        ty: Type::Int,
                        unchecked,
                    })
                }
            }
            (Type::Array(inner) | Type::FixedArray(inner, _), "filter") => {
                if pos_args.len() != 1 {
                    return Err(CompileError::new(
                        format!("filter() expects 1 argument, found {}", pos_args.len()),
                        span,
                    ));
                }
                let inner = (**inner).clone();
                let pred_ty = Type::Fn(vec![inner.clone()], Box::new(Type::Bool));
                let pred = self.check_expr(pos_args[0], Some(&pred_ty))?;
                if pred.ty != pred_ty {
                    return Err(CompileError::new(
                        format!(
                            "filter() predicate must have type {}, found {}",
                            pred_ty.display(),
                            pred.ty.display()
                        ),
                        pos_args[0].span,
                    ));
                }
                self.features.uses_vec = true;
                Ok(TypedExpr {
                    kind: TypedExprKind::MethodCall {
                        receiver: Box::new(trecv),
                        method: MethodKind::Filter,
                        args: vec![pred],
                    },
                    ty: Type::Array(Box::new(inner)),
                    unchecked,
                })
            }
            (Type::Array(inner) | Type::FixedArray(inner, _), "map") => {
                if pos_args.len() != 1 {
                    return Err(CompileError::new(
                        format!("map() expects 1 argument, found {}", pos_args.len()),
                        span,
                    ));
                }
                let inner = (**inner).clone();
                let func = if let ExprKind::Lambda {
                    params,
                    ret_type,
                    body,
                } = &pos_args[0].kind
                {
                    self.check_lambda(
                        params,
                        ret_type.as_ref(),
                        body,
                        Some(std::slice::from_ref(&inner)),
                        None,
                        pos_args[0].span,
                    )?
                } else {
                    self.check_expr(pos_args[0], None)?
                };
                let Type::Fn(fparams, fret) = func.ty.clone() else {
                    return Err(CompileError::new(
                        format!(
                            "map() expects a function fn({}) -> U, found {}",
                            inner.display(),
                            func.ty.display()
                        ),
                        pos_args[0].span,
                    ));
                };
                if fparams.len() != 1 || fparams[0] != inner {
                    return Err(CompileError::new(
                        format!(
                            "map() function parameter must be {}, found {}",
                            inner.display(),
                            func.ty.display()
                        ),
                        pos_args[0].span,
                    ));
                }
                if *fret == Type::Void {
                    return Err(CompileError::new(
                        "map() function must return a non-void value",
                        pos_args[0].span,
                    ));
                }
                let out_ty = Type::Array(fret);
                self.record_type_features(&out_ty);
                Ok(TypedExpr {
                    kind: TypedExprKind::MethodCall {
                        receiver: Box::new(trecv),
                        method: MethodKind::Map,
                        args: vec![func],
                    },
                    ty: out_ty,
                    unchecked,
                })
            }
            (Type::Array(inner) | Type::FixedArray(inner, _), "min" | "max") => {
                if !pos_args.is_empty() {
                    return Err(CompileError::new(
                        format!("{method}() takes no arguments"),
                        span,
                    ));
                }
                let inner = (**inner).clone();
                if !inner.is_ordered_key() {
                    return Err(CompileError::new(
                        format!("cannot order elements of type {}", inner.display()),
                        span,
                    ));
                }
                if !unchecked {
                    self.features.chk_nonempty = true;
                }
                Ok(TypedExpr {
                    kind: TypedExprKind::MethodCall {
                        receiver: Box::new(trecv),
                        method: if method == "min" {
                            MethodKind::Min
                        } else {
                            MethodKind::Max
                        },
                        args: Vec::new(),
                    },
                    ty: inner,
                    unchecked,
                })
            }
            (Type::Array(inner) | Type::FixedArray(inner, _), "sort") => {
                self.ensure_assignable(receiver)?;
                self.mark_var_mutated(receiver);
                let inner = (**inner).clone();
                if pos_args.is_empty() {
                    if !inner.is_ordered_key() {
                        return Err(CompileError::new(
                            format!("cannot order elements of type {}", inner.display()),
                            span,
                        ));
                    }
                    self.features.contest.insert("algorithms");
                    Ok(TypedExpr {
                        kind: TypedExprKind::LibraryCall {
                            receiver: None,
                            name: "sort".into(),
                            args: vec![trecv],
                        },
                        ty: Type::Void,
                        unchecked,
                    })
                } else if pos_args.len() == 1 {
                    let expected_cmp =
                        Type::Fn(vec![inner.clone(), inner], Box::new(Type::Bool));
                    let cmp = self.check_expr(pos_args[0], Some(&expected_cmp))?;
                    if cmp.ty != expected_cmp {
                        return Err(CompileError::new(
                            format!(
                                "sort comparator must have type {}, found {}",
                                expected_cmp.display(),
                                cmp.ty.display()
                            ),
                            pos_args[0].span,
                        ));
                    }
                    self.features.contest.insert("algorithms");
                    Ok(TypedExpr {
                        kind: TypedExprKind::LibraryCall {
                            receiver: None,
                            name: "sort".into(),
                            args: vec![trecv, cmp],
                        },
                        ty: Type::Void,
                        unchecked,
                    })
                } else {
                    Err(CompileError::new(
                        format!("sort() expects 0 or 1 argument, found {}", pos_args.len()),
                        span,
                    ))
                }
            }
            (Type::Array(inner) | Type::FixedArray(inner, _), "last") => {
                let inner = (**inner).clone();
                if !pos_args.is_empty() {
                    return Err(CompileError::new("last takes no arguments", span));
                }
                if unchecked {
                    self.features.unchecked_idx = true;
                } else {
                    self.features.chk_nonempty = true;
                }
                Ok(TypedExpr {
                    kind: TypedExprKind::MethodCall {
                        receiver: Box::new(trecv),
                        method: MethodKind::Last,
                        args: Vec::new(),
                    },
                    ty: inner,
                    unchecked,
                })
            }
            (Type::Array(_) | Type::Str, "copy") => {
                let ty = trecv.ty.clone();
                if pos_args.is_empty() {
                    Ok(TypedExpr {
                        kind: TypedExprKind::MethodCall {
                            receiver: Box::new(trecv),
                            method: MethodKind::Copy,
                            args: Vec::new(),
                        },
                        ty,
                        unchecked,
                    })
                } else if pos_args.len() == 2 {
                    let l = self.check_expr(pos_args[0], Some(&Type::Int))?;
                    let r = self.check_expr(pos_args[1], Some(&Type::Int))?;
                    if l.ty != Type::Int || r.ty != Type::Int {
                        return Err(CompileError::new("copy(l, r) bounds must be int", span));
                    }
                    if !unchecked {
                        self.features.chk_idx = true;
                    }
                    Ok(TypedExpr {
                        kind: TypedExprKind::MethodCall {
                            receiver: Box::new(trecv),
                            method: MethodKind::CopyRange,
                            args: vec![l, r],
                        },
                        ty,
                        unchecked,
                    })
                } else {
                    Err(CompileError::new("copy() expects 0 or 2 arguments", span))
                }
            }
            _ => Err(CompileError::new(
                format!("unknown method '{}' on type {}", method, trecv.ty.display()),
                span,
            )),
        }
    }

    fn check_lambda(
        &mut self,
        params: &[LambdaParam],
        ret_type: Option<&TypeExpr>,
        body: &[Stmt],
        param_hints: Option<&[Type]>,
        ret_hint: Option<&Type>,
        span: Span,
    ) -> Result<TypedExpr, CompileError> {
        let unchecked = self.is_unchecked();
        if let Some(ep) = param_hints
            && ep.len() != params.len()
        {
            return Err(CompileError::new(
                format!(
                    "lambda expects {} parameter(s), found {}",
                    ep.len(),
                    params.len()
                ),
                span,
            ));
        }
        let mut typed_params = Vec::with_capacity(params.len());
        let mut param_tys = Vec::with_capacity(params.len());
        let mut param_scope = HashMap::new();
        for (i, p) in params.iter().enumerate() {
            let pty = if let Some(te) = &p.ty {
                let t = self.resolve_type(te)?;
                self.ensure_struct_instantiated(&t, te.span)?;
                t
            } else if let Some(ep) = param_hints {
                ep[i].clone()
            } else {
                return Err(CompileError::new(
                    format!(
                        "cannot infer type for lambda parameter '{}'; add a type annotation like `{}: int`",
                        p.name, p.name
                    ),
                    p.span,
                ));
            };
            if pty == Type::Void {
                return Err(CompileError::new(
                    "lambda parameter cannot have type void",
                    p.span,
                ));
            }
            self.record_type_features(&pty);
            if p.name != "_" {
                if param_scope.contains_key(&p.name) {
                    return Err(CompileError::new(
                        format!("duplicate lambda parameter '{}'", p.name),
                        p.span,
                    ));
                }
                param_scope.insert(p.name.clone(), VarInfo::parameter(&pty, Mode::Read));
            }
            param_tys.push(pty.clone());
            typed_params.push((p.name.clone(), pty));
        }
        let explicit_ret = match ret_type {
            Some(rt) => {
                let t = self.resolve_type(rt)?;
                self.ensure_struct_instantiated(&t, rt.span)?;
                self.record_type_features(&t);
                Some(t)
            }
            None => ret_hint.cloned(),
        };

        self.scopes.push(param_scope);
        self.fn_scopes.push(HashMap::new());
        let saved_narrow = std::mem::take(&mut self.narrowed_non_null);
        self.narrowed_non_null = vec![HashSet::new()];
        let saved_loop = self.loop_depth;
        self.loop_depth = 0;

        let body_res: Result<(Type, Vec<TypedStmt>), CompileError> = (|| {
            if let Some((last, init_stmts)) = body.split_last()
                && let StmtKind::TailExpr(tail_expr) = &last.kind
            {
                let r_hint = explicit_ret.clone();
                self.current_fn_stack.push((
                    "<lambda>".into(),
                    r_hint.clone().unwrap_or(Type::Void),
                    true,
                    false,
                ));
                self.function_bases.push(self.scopes.len() - 1);
                let mut typed_body = Vec::with_capacity(body.len());
                let res = (|| {
                    for s in init_stmts {
                        typed_body.push(self.check_stmt(s)?);
                    }
                    let tail = self.check_expr(tail_expr, r_hint.as_ref())?;
                    let final_ret = if let Some(exp_r) = r_hint {
                        if exp_r == Type::Void {
                            typed_body.push(TypedStmt::Expr(tail));
                        } else {
                            let coerced = self
                                .coerce_expr(tail, &exp_r)
                                .map_err(|m| CompileError::new(m, tail_expr.span))?;
                            typed_body.push(TypedStmt::Return(Some(coerced)));
                        }
                        exp_r
                    } else if tail.ty == Type::Void {
                        typed_body.push(TypedStmt::Expr(tail));
                        Type::Void
                    } else {
                        let rty = tail.ty.clone();
                        typed_body.push(TypedStmt::Return(Some(tail)));
                        rty
                    };
                    Ok((final_ret, typed_body))
                })();
                self.function_bases.pop();
                self.current_fn_stack.pop();
                res
            } else {
                let final_ret = explicit_ret.unwrap_or(Type::Void);
                self.current_fn_stack
                    .push(("<lambda>".into(), final_ret.clone(), true, false));
                let typed_body_res = self.check_function_body(body, &final_ret, span);
                self.current_fn_stack.pop();
                Ok((final_ret, typed_body_res?))
            }
        })();

        self.loop_depth = saved_loop;
        self.narrowed_non_null = saved_narrow;
        self.fn_scopes.pop();
        self.scopes.pop();

        let (final_ret, typed_body) = body_res?;
        let fn_ty = Type::Fn(param_tys, Box::new(final_ret.clone()));
        self.record_type_features(&fn_ty);
        Ok(TypedExpr {
            kind: TypedExprKind::Lambda {
                params: typed_params,
                ret_type: final_ret,
                body: typed_body,
            },
            ty: fn_ty,
            unchecked,
        })
    }

    fn check_arena_method(
        &mut self,
        arena: TypedExpr,
        method: &str,
        type_args: &[TypeArg],
        args: &[&Expr],
        span: Span,
    ) -> Result<TypedExpr, CompileError> {
        let unchecked = self.is_unchecked();
        self.features.uses_arena = true;
        self.features.uses_allocator = true;
        match method {
            "new" => {
                if args.len() != 1 || !type_args.is_empty() {
                    return Err(CompileError::new(
                        "arena.new(value) expects 1 value argument",
                        span,
                    ));
                }
                let val = self.check_expr(args[0], None)?;
                let ty = Type::Ptr(Box::new(val.ty.clone()));
                Ok(TypedExpr {
                    kind: TypedExprKind::ArenaAllocOne {
                        arena: Box::new(arena),
                        value: Box::new(val),
                    },
                    ty,
                    unchecked,
                })
            }
            "array" => {
                if type_args.len() != 1 || args.len() != 1 {
                    return Err(CompileError::new(
                        "arena.array<T>(n) expects 1 type argument and 1 count argument",
                        span,
                    ));
                }
                let texprs = extract_type_exprs(type_args, "arena.array")?;
                let elem_ty = self.resolve_type(&texprs[0])?;
                self.ensure_struct_instantiated(&elem_ty, texprs[0].span)?;
                self.record_type_features(&elem_ty);
                let cnt = self.check_expr(args[0], Some(&Type::Int))?;
                if cnt.ty != Type::Int {
                    return Err(CompileError::new(
                        "arena.array count must be int",
                        args[0].span,
                    ));
                }
                Ok(TypedExpr {
                    kind: TypedExprKind::ArenaAllocArray {
                        arena: Box::new(arena),
                        elem_ty: elem_ty.clone(),
                        count: Box::new(cnt),
                    },
                    ty: Type::Ptr(Box::new(elem_ty)),
                    unchecked,
                })
            }
            "reset" => {
                if !args.is_empty() || !type_args.is_empty() {
                    return Err(CompileError::new("arena.reset() takes no arguments", span));
                }
                Ok(TypedExpr {
                    kind: TypedExprKind::ArenaReset {
                        arena: Box::new(arena),
                    },
                    ty: Type::Void,
                    unchecked,
                })
            }
            "allocator" => {
                if !args.is_empty() || !type_args.is_empty() {
                    return Err(CompileError::new(
                        "arena.allocator() takes no arguments",
                        span,
                    ));
                }
                Ok(TypedExpr {
                    kind: TypedExprKind::ArenaToAllocator {
                        arena: Box::new(arena),
                    },
                    ty: Type::Allocator,
                    unchecked,
                })
            }
            _ => Err(CompileError::new(
                format!("unknown method '{}' on Arena", method),
                span,
            )),
        }
    }

    fn check_allocator_method(
        &mut self,
        alloc: TypedExpr,
        method: &str,
        type_args: &[TypeArg],
        args: &[&Expr],
        span: Span,
    ) -> Result<TypedExpr, CompileError> {
        let unchecked = self.is_unchecked();
        self.features.uses_allocator = true;
        match method {
            "new" => {
                if args.len() != 1 || !type_args.is_empty() {
                    return Err(CompileError::new(
                        "alloc.new(value) expects 1 value argument",
                        span,
                    ));
                }
                let val = self.check_expr(args[0], None)?;
                let ty = Type::Ptr(Box::new(val.ty.clone()));
                Ok(TypedExpr {
                    kind: TypedExprKind::AllocOne {
                        alloc: Box::new(alloc),
                        value: Box::new(val),
                    },
                    ty,
                    unchecked,
                })
            }
            "array" => {
                if type_args.len() != 1 || args.len() != 1 {
                    return Err(CompileError::new(
                        "alloc.array<T>(n) expects 1 type argument and 1 count argument",
                        span,
                    ));
                }
                let texprs = extract_type_exprs(type_args, "alloc.array")?;
                let elem_ty = self.resolve_type(&texprs[0])?;
                self.ensure_struct_instantiated(&elem_ty, texprs[0].span)?;
                self.record_type_features(&elem_ty);
                let cnt = self.check_expr(args[0], Some(&Type::Int))?;
                if cnt.ty != Type::Int {
                    return Err(CompileError::new(
                        "alloc.array count must be int",
                        args[0].span,
                    ));
                }
                Ok(TypedExpr {
                    kind: TypedExprKind::AllocArray {
                        alloc: Box::new(alloc),
                        elem_ty: elem_ty.clone(),
                        count: Box::new(cnt),
                    },
                    ty: Type::Ptr(Box::new(elem_ty)),
                    unchecked,
                })
            }
            "free" => {
                if args.len() != 2 || !type_args.is_empty() {
                    return Err(CompileError::new(
                        "alloc.free(ptr, count) expects 2 arguments",
                        span,
                    ));
                }
                let ptr = self.check_expr(args[0], None)?;
                if !matches!(ptr.ty, Type::Ptr(_)) {
                    return Err(CompileError::new(
                        format!(
                            "alloc.free expects a pointer *T, found {}",
                            ptr.ty.display()
                        ),
                        args[0].span,
                    ));
                }
                let cnt = self.check_expr(args[1], Some(&Type::Int))?;
                if cnt.ty != Type::Int {
                    return Err(CompileError::new(
                        "alloc.free count must be int",
                        args[1].span,
                    ));
                }
                Ok(TypedExpr {
                    kind: TypedExprKind::AllocFree {
                        alloc: Box::new(alloc),
                        ptr: Box::new(ptr),
                        count: Box::new(cnt),
                    },
                    ty: Type::Void,
                    unchecked,
                })
            }
            _ => Err(CompileError::new(
                format!("unknown method '{}' on Allocator", method),
                span,
            )),
        }
    }
}
