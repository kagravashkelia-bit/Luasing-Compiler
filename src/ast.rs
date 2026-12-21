use crate::diag::Span;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Type {
    Int,
    /// `real`: an IEEE-754 double-precision (64-bit) floating-point number.
    Real,
    Bool,
    Str,
    /// `bytes[N]`: N bytes on the stack.
    Array(usize),
    /// `integer[N]`: N 64-bit integers on the stack.
    IntArray(usize),
    Void,
}

impl Type {
    pub fn name(&self) -> String {
        match self {
            Type::Int => "integer".into(),
            Type::Real => "real".into(),
            Type::Bool => "boolean".into(),
            Type::Str => "text".into(),
            Type::Array(n) => format!("bytes of {n}"),
            Type::IntArray(n) => format!("integer array of {n}"),
            Type::Void => "nothing".into(),
        }
    }

    /// Any stack array type (bytes or integers).
    pub fn is_array(&self) -> bool {
        matches!(self, Type::Array(_) | Type::IntArray(_))
    }
}

#[derive(Clone, Debug)]
pub struct Program {
    pub functions: Vec<Function>,
}

#[derive(Clone, Debug)]
pub struct Function {
    pub name: String,
    pub params: Vec<Param>,
    pub ret: Type,
    pub body: Block,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct Param {
    pub name: String,
    pub ty: Type,
    /// `function f(mutable b as bytes of 16)` marks an array parameter the body may write to.
    pub mutable: bool,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct Block {
    pub statements: Vec<Stmt>,
    pub span: Span,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AssignOp {
    Set,
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
}

#[derive(Clone, Debug)]
pub enum Stmt {
    Let {
        name: String,
        ty: Option<Type>,
        mutable: bool,
        value: Expr,
        span: Span,
    },
    Assign {
        name: String,
        op: AssignOp,
        value: Expr,
        span: Span,
    },
    IndexAssign {
        name: String,
        index: Expr,
        op: AssignOp,
        value: Expr,
        span: Span,
    },
    /// Call used as a statement, or an assignment written as an expression
    /// (`a[0] = 1`, `x += 2`) whose result nobody consumes.
    Expr {
        expr: Expr,
        discard: bool,
        span: Span,
    },
    If {
        cond: Expr,
        then_block: Block,
        else_block: Option<Block>,
        span: Span,
    },
    While {
        cond: Expr,
        body: Block,
        span: Span,
    },
    Loop {
        body: Block,
        span: Span,
    },
    Break(Span),
    Continue(Span),
    Return {
        value: Option<Expr>,
        span: Span,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
    Eq,
    NotEq,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnOp {
    Neg,
    Not,
}

#[derive(Clone, Debug)]
pub enum Expr {
    Int(i64, Span),
    /// A real (f64) literal.
    Real(f64, Span),
    Bool(bool, Span),
    Str(String, Span),
    /// Text interpolation: each part is a text expression; the parts are
    /// concatenated left to right (a `"""..."""` literal with `{expr}`).
    Interp(Vec<Expr>, Span),
    Var(String, Span),
    ArrayLit(Vec<Expr>, Span),
    ArrayRepeat(Box<Expr>, usize, Span),
    Binary {
        op: BinOp,
        lhs: Box<Expr>,
        rhs: Box<Expr>,
        span: Span,
    },
    Unary {
        op: UnOp,
        expr: Box<Expr>,
        span: Span,
    },
    Call {
        name: String,
        args: Vec<Expr>,
        span: Span,
    },
    Index {
        name: String,
        index: Box<Expr>,
        span: Span,
    },
    Assign {
        name: String,
        op: AssignOp,
        value: Box<Expr>,
        span: Span,
    },
    IndexAssign {
        name: String,
        index: Box<Expr>,
        op: AssignOp,
        value: Box<Expr>,
        span: Span,
    },
}

impl Expr {
    pub fn span(&self) -> Span {
        match self {
            Expr::Int(_, s)
            | Expr::Real(_, s)
            | Expr::Bool(_, s)
            | Expr::Str(_, s)
            | Expr::Interp(_, s)
            | Expr::Var(_, s)
            | Expr::ArrayLit(_, s)
            | Expr::ArrayRepeat(_, _, s) => *s,
            Expr::Binary { span, .. }
            | Expr::Unary { span, .. }
            | Expr::Call { span, .. }
            | Expr::Index { span, .. }
            | Expr::Assign { span, .. }
            | Expr::IndexAssign { span, .. } => *span,
        }
    }
}
