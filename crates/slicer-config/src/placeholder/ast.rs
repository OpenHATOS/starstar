//! Abstract syntax of a `PrusaSlicer` 2.9.7 placeholder script.

/// Byte span into the source text.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Span {
    pub start: usize,
    pub end: usize,
}

impl Span {
    pub(crate) const fn new(start: usize, end: usize) -> Self {
        Self { start, end }
    }

    pub(crate) fn cover(self, other: Self) -> Self {
        Self {
            start: self.start.min(other.start),
            end: self.end.max(other.end),
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Expr {
    pub span: Span,
    pub kind: ExprKind,
    /// Height of this expression tree: 1 for a leaf.
    pub depth: usize,
}

impl Expr {
    /// Height of a tree with `kind` at its root, from its children's heights.
    pub(crate) fn depth_of(kind: &ExprKind) -> usize {
        fn var(var: &VarRef) -> usize {
            var.index.as_ref().map_or(0, |index| index.depth)
        }
        let children = match kind {
            ExprKind::Int(_) | ExprKind::Float(_) | ExprKind::Bool(_) | ExprKind::Str(..) => 0,
            ExprKind::Var(v) | ExprKind::IsNil(v) | ExprKind::Empty(v) | ExprKind::Size(v) => {
                var(v)
            }
            ExprKind::Neg(e)
            | ExprKind::Plus(e)
            | ExprKind::Not(e)
            | ExprKind::IntCast(e)
            | ExprKind::Round(e)
            | ExprKind::Match(e, _)
            | ExprKind::NotMatch(e, _) => e.depth,
            ExprKind::Add(a, b)
            | ExprKind::Sub(a, b)
            | ExprKind::Mul(a, b)
            | ExprKind::Div(a, b)
            | ExprKind::Rem(a, b)
            | ExprKind::Eq(a, b)
            | ExprKind::Ne(a, b)
            | ExprKind::Lt(a, b)
            | ExprKind::Gt(a, b)
            | ExprKind::Le(a, b)
            | ExprKind::Ge(a, b)
            | ExprKind::And(a, b)
            | ExprKind::Or(a, b)
            | ExprKind::Min(a, b)
            | ExprKind::Max(a, b)
            | ExprKind::Random(a, b) => a.depth.max(b.depth),
            ExprKind::Ternary {
                cond,
                then_branch,
                else_branch,
            } => cond.depth.max(then_branch.depth).max(else_branch.depth),
            ExprKind::Digits {
                value,
                width,
                decimals,
                ..
            } => value
                .depth
                .max(width.depth)
                .max(decimals.as_ref().map_or(0, |d| d.depth)),
            ExprKind::OneOf { value, patterns } => patterns
                .iter()
                .map(|pattern| match pattern {
                    OneOfPat::Text(e) | OneOfPat::RegexExpr(e) => e.depth,
                    OneOfPat::RegexLit(..) => 0,
                })
                .fold(value.depth, usize::max),
            ExprKind::Interpolate { x, points } => points
                .iter()
                .map(|(px, py)| px.depth.max(py.depth))
                .fold(x.depth, usize::max),
        };
        children + 1
    }
}

#[derive(Debug, Clone)]
pub(crate) enum ExprKind {
    Int(i32),
    Float(f64),
    Bool(bool),
    /// Raw (still escaped) text and the byte offset of its first character.
    Str(String, usize),
    Var(VarRef),
    Neg(Box<Expr>),
    Plus(Box<Expr>),
    Not(Box<Expr>),
    Add(Box<Expr>, Box<Expr>),
    Sub(Box<Expr>, Box<Expr>),
    Mul(Box<Expr>, Box<Expr>),
    Div(Box<Expr>, Box<Expr>),
    Rem(Box<Expr>, Box<Expr>),
    Eq(Box<Expr>, Box<Expr>),
    Ne(Box<Expr>, Box<Expr>),
    Lt(Box<Expr>, Box<Expr>),
    Gt(Box<Expr>, Box<Expr>),
    Le(Box<Expr>, Box<Expr>),
    Ge(Box<Expr>, Box<Expr>),
    Match(Box<Expr>, String),
    NotMatch(Box<Expr>, String),
    And(Box<Expr>, Box<Expr>),
    Or(Box<Expr>, Box<Expr>),
    Ternary {
        cond: Box<Expr>,
        then_branch: Box<Expr>,
        else_branch: Box<Expr>,
    },
    Min(Box<Expr>, Box<Expr>),
    Max(Box<Expr>, Box<Expr>),
    Random(Box<Expr>, Box<Expr>),
    Digits {
        value: Box<Expr>,
        width: Box<Expr>,
        decimals: Option<Box<Expr>>,
        zeros: bool,
    },
    IntCast(Box<Expr>),
    Round(Box<Expr>),
    IsNil(VarRef),
    OneOf {
        value: Box<Expr>,
        patterns: Vec<OneOfPat>,
    },
    Empty(VarRef),
    Size(VarRef),
    Interpolate {
        x: Box<Expr>,
        points: Vec<(Expr, Expr)>,
    },
}

#[derive(Debug, Clone)]
pub(crate) enum OneOfPat {
    Text(Expr),
    RegexExpr(Expr),
    RegexLit(String, Span),
}

#[derive(Debug, Clone)]
pub(crate) struct VarRef {
    pub span: Span,
    pub name: String,
    pub index: Option<Box<Expr>>,
}

#[derive(Debug, Clone)]
pub(crate) enum Chunk {
    Text(String),
    Legacy(Legacy),
    Code(Vec<Stmt>),
}

#[derive(Debug, Clone)]
pub(crate) enum Legacy {
    Key(String, Span),
    Indexed {
        key: String,
        index: String,
        span: Span,
    },
}

#[derive(Debug, Clone)]
pub(crate) enum Stmt {
    Expr(Expr),
    Assign {
        var: VarRef,
        rhs: Rhs,
    },
    Let {
        global: bool,
        name: String,
        span: Span,
        rhs: Rhs,
    },
    If {
        arms: Vec<(Expr, Body)>,
        else_body: Option<Body>,
    },
}

#[derive(Debug, Clone)]
pub(crate) enum Body {
    Chunks(Vec<Chunk>),
    Stmts(Vec<Stmt>),
}

#[derive(Debug, Clone)]
pub(crate) enum Rhs {
    List(Vec<Expr>),
    Repeat { count: Expr, value: Expr },
    Expr(Expr),
}
