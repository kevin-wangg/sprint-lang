use crate::format::FormatPart;
use crate::span::Span;

#[derive(Debug, Clone)]
pub struct Program {
    pub stmts: Vec<Stmt>,
}

#[derive(Debug, Clone)]
pub enum TypeArg {
    Type(TypeExpr),
    ConstInt(i128, Span),
}

impl TypeArg {
    pub fn span(&self) -> Span {
        match self {
            TypeArg::Type(t) => t.span,
            TypeArg::ConstInt(_, s) => *s,
        }
    }
}

#[derive(Debug, Clone)]
pub struct TypeExpr {
    pub kind: TypeExprKind,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub enum TypeExprKind {
    Named(String),
    Generic { name: String, args: Vec<TypeArg> },
    Array(Box<TypeExpr>),
    FixedArray(Box<TypeExpr>, usize),
    Tuple(Vec<TypeExpr>),
    Ptr(Box<TypeExpr>),
    Optional(Box<TypeExpr>),
    Fn {
        params: Vec<TypeExpr>,
        ret: Box<TypeExpr>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    #[default]
    Read,
    Mut,
    Move,
}

impl Mode {
    pub fn prefix(self) -> &'static str {
        match self {
            Self::Read => "",
            Self::Mut => "mut ",
            Self::Move => "move ",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Param {
    pub mode: Mode,
    pub name: String,
    pub ty: TypeExpr,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct LambdaParam {
    pub name: String,
    pub ty: Option<TypeExpr>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct CallArg {
    pub mode: Mode,
    pub name: Option<String>,
    pub value: Expr,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct StructField {
    pub name: String,
    pub ty: TypeExpr,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct Stmt {
    pub kind: StmtKind,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub enum StmtKind {
    StructDecl {
        name: String,
        type_params: Vec<String>,
        fields: Vec<StructField>,
    },
    FnDecl {
        owner_type: Option<String>,
        name: String,
        type_params: Vec<String>,
        params: Vec<Param>,
        ret_type: Option<TypeExpr>,
        body: Vec<Stmt>,
        unchecked: bool,
        deep: bool,
        memo: Option<Vec<Expr>>, // None = not memoized, Some(vec![]) = hash @memo, Some(dims) = dense @memo(d1, ...)
    },
    StressBlock {
        iterations: Expr,
        body: Vec<Stmt>,
    },
    Assert {
        cond: Expr,
    },
    VarDecl {
        name: String,
        mutable: bool,
        ty: Option<TypeExpr>,
        init: Expr,
    },
    TupleBind {
        names: Vec<String>,
        mutable: bool,
        init: Expr,
    },
    Assign {
        target: Expr,
        op: AssignOp,
        value: Expr,
    },
    If {
        cond: Expr,
        then_body: Vec<Stmt>,
        else_body: Option<Vec<Stmt>>,
    },
    ForRange {
        var: String,
        start: Expr,
        end: Expr,
        inclusive: bool,
        body: Vec<Stmt>,
    },
    ForEach {
        mode: Mode,
        vars: Vec<String>,
        iter: Expr,
        body: Vec<Stmt>,
    },
    While {
        cond: Expr,
        body: Vec<Stmt>,
    },
    UncheckedBlock {
        body: Vec<Stmt>,
    },
    Return(Option<Expr>),
    Break,
    Continue,
    Expr(Expr),
    TailExpr(Expr),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssignOp {
    Assign,
    AddAssign,
    SubAssign,
    MulAssign,
    DivAssign,
    ModAssign,
}

#[derive(Debug, Clone)]
pub struct Expr {
    pub kind: ExprKind,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub enum ExprKind {
    IntLit(u128),
    FloatLit(String),
    Format(Vec<FormatPart<Expr>>),
    BoolLit(bool),
    StrLit(String),
    CharLit(char),
    NullLit,
    Ident(String),
    StructLit {
        name: String,
        type_args: Vec<TypeArg>,
        fields: Vec<(String, Expr)>,
    },
    Unary {
        op: UnaryOp,
        expr: Box<Expr>,
    },
    AddrOf(Box<Expr>),
    Deref(Box<Expr>),
    Unwrap(Box<Expr>),
    Binary {
        op: BinaryOp,
        lhs: Box<Expr>,
        rhs: Box<Expr>,
    },
    Coalesce {
        lhs: Box<Expr>,
        rhs: Box<Expr>,
    },
    If {
        cond: Box<Expr>,
        then_body: Vec<Stmt>,
        else_body: Vec<Stmt>,
    },
    Lambda {
        params: Vec<LambdaParam>,
        ret_type: Option<TypeExpr>,
        body: Vec<Stmt>,
    },
    Call {
        callee: String,
        type_args: Vec<TypeArg>,
        args: Vec<CallArg>,
    },
    MethodCall {
        receiver: Box<Expr>,
        method: String,
        type_args: Vec<TypeArg>,
        args: Vec<CallArg>,
        has_parens: bool,
    },
    OptField {
        receiver: Box<Expr>,
        field: String,
    },
    Index {
        target: Box<Expr>,
        index: Box<Expr>,
        from_end: bool,
    },
    ArrayLit(Vec<Expr>),
    ArrayRepeat {
        value: Box<Expr>,
        count: Box<Expr>,
    },
    TupleLit(Vec<Expr>),
    Range {
        start: Box<Expr>,
        end: Box<Expr>,
        inclusive: bool,
    },
    Cast {
        expr: Box<Expr>,
        ty: TypeExpr,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnaryOp {
    Move,
    Neg,
    Not,
    BitNot,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
}
