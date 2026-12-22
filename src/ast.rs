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
    /// `pointer` (raw byte pointer) or `pointer[T]` (typed pointer).
    /// Pointers are 64-bit addresses; the element type gives dereference
    /// value semantics and pointer-arithmetic scaling.
    Ptr(Box<Type>),
    /// A single raw byte (0..255), used as the element type of `pointer`.
    /// User declarations spell it `pointer` / `pointer[bytes]`; reading a
    /// byte pointer yields `integer`.
    Byte,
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
            Type::Byte => "byte".into(),
            Type::Ptr(inner) => {
                if **inner == Type::Byte {
                    "pointer".into()
                } else {
                    format!("pointer[{}]", inner.name())
                }
            }
            Type::Void => "nothing".into(),
        }
    }

    /// Any stack array type (bytes or integers).
    pub fn is_array(&self) -> bool {
        matches!(self, Type::Array(_) | Type::IntArray(_))
    }

    /// Any pointer type, raw (`pointer`) or typed (`pointer[T]`).
    pub fn is_ptr(&self) -> bool {
        matches!(self, Type::Ptr(_))
    }

    /// Byte width of one element when this type is a pointer's target.
    /// Raw bytes and booleans are 1 byte; integer, real, text and pointer
    /// targets are 8 bytes.
    pub fn ptr_elem_size(&self) -> usize {
        match self {
            Type::Byte | Type::Bool => 1,
            _ => 8,
        }
    }

    /// The type produced by reading through a pointer to this type.
    /// `pointer` / `pointer[bytes]` yields `integer` bytes (0..255).
    pub fn ptr_value_type(&self) -> Type {
        match self {
            Type::Byte => Type::Int,
            other => other.clone(),
        }
    }

    /// Byte size of a value of this type in memory, used by `sizeof`.
    pub fn byte_size(&self) -> Option<usize> {
        match self {
            Type::Int | Type::Real | Type::Str | Type::Ptr(_) => Some(8),
            Type::Bool | Type::Byte => Some(1),
            Type::Array(n) => Some(*n),
            Type::IntArray(n) => n.checked_mul(8),
            Type::Void => None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Program {
    pub functions: Vec<Function>,
    /// Top-level `const NAME: type = literal` items, in source order. They are
    /// compile-time only: every use is folded to the literal, so they add no
    /// storage and no initialisation order.
    pub consts: Vec<ConstItem>,
}

/// A top-level `const NAME: type = literal`.
#[derive(Clone, Debug)]
pub struct ConstItem {
    pub name: String,
    pub ty: Type,
    pub value: ConstValue,
    pub span: Span,
}

/// The literal a `const` is bound to. Only these forms are allowed, so a
/// constant never depends on another constant or on run-time state.
#[derive(Clone, Debug)]
pub enum ConstValue {
    Integer(i64),
    Boolean(bool),
    Text(String),
    IntArray(Vec<i64>),
}

#[derive(Clone, Debug)]
pub struct Function {
    pub name: String,
    pub params: Vec<Param>,
    pub ret: Type,
    pub body: Block,
    pub span: Span,
    /// True for a standard-library helper injected by the parser. Unused
    /// prelude helpers are not emitted, so small programs stay small.
    pub from_prelude: bool,
}

#[derive(Clone, Debug)]
pub struct Param {
    pub name: String,
    pub ty: Type,
    /// `mut b: bytes[16]` marks an array parameter the body may write to; on a
    /// scalar type (`mut n: integer`) it is an out-parameter, passed as a
    /// pointer to the caller's slot.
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
    /// `match value` with `case` integer literal arms and an optional `else`.
    Match {
        value: Expr,
        arms: Vec<MatchArm>,
        else_block: Option<Block>,
        span: Span,
    },
    Break(Span),
    Continue(Span),
    Return {
        value: Option<Expr>,
        span: Span,
    },
    /// Store through a pointer: `*p = v`, `*p += v`.
    DerefAssign {
        pointer: Box<Expr>,
        op: AssignOp,
        value: Box<Expr>,
        span: Span,
    },
}

#[derive(Clone, Debug)]
pub struct MatchArm {
    /// Integer literals handled by this arm; any match selects the arm once.
    pub values: Vec<i64>,
    pub body: Block,
    pub span: Span,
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
    /// `null`: the null pointer.
    Null(Span),
    /// `*p`: read the value a pointer points to.
    Deref(Box<Expr>, Span),
    /// `&x` or `&a[i]`: address of an addressable value.
    AddrOf(Box<Expr>, Span),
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
            | Expr::Null(s)
            | Expr::Deref(_, s)
            | Expr::AddrOf(_, s)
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
