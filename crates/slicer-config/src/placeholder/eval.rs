//! Evaluation of placeholder scripts, matching `expr` in `PlaceholderParser.cpp`.

use std::collections::BTreeMap;

use super::ast::{Body, Chunk, Expr, ExprKind, Legacy, OneOfPat, Rhs, Span, Stmt, VarRef};
use super::{Context, PlaceholderError, error_at};
use crate::float::format_double;
use crate::value::{self, Value};

/// Read-only configuration visible to a placeholder script.
pub trait ConfigView {
    /// Returns the option named `key`, if the configuration defines it.
    fn get(&self, key: &str) -> Option<&Value>;
}

impl ConfigView for BTreeMap<String, Value> {
    fn get(&self, key: &str) -> Option<&Value> {
        BTreeMap::get(self, key)
    }
}

#[derive(Clone)]
enum E {
    Bool(bool),
    Int(i32),
    Float(f64),
    Str(String),
}

struct Env<'a> {
    src: &'a str,
    config: &'a dyn ConfigView,
    ctx: &'a mut Context,
    locals: BTreeMap<String, Value>,
}

pub(crate) fn eval_script(
    src: &str,
    chunks: &[Chunk],
    config: &impl ConfigView,
    ctx: &mut Context,
) -> Result<String, PlaceholderError> {
    let mut env = Env {
        src,
        config,
        ctx,
        locals: BTreeMap::new(),
    };
    env.eval_chunks(chunks)
}

pub(crate) fn eval_boolean(
    src: &str,
    expr: &Expr,
    config: &impl ConfigView,
    ctx: &mut Context,
) -> Result<bool, PlaceholderError> {
    let mut env = Env {
        src,
        config,
        ctx,
        locals: BTreeMap::new(),
    };
    match env.eval(expr)? {
        E::Bool(value) => Ok(value),
        _ => Err(env.fail(expr.span, "Not a boolean expression")),
    }
}

impl Env<'_> {
    /// Unescapes a string literal when its branch runs.
    fn string_literal(&self, raw: &str, span: Span) -> Result<E, PlaceholderError> {
        let mut out = String::new();
        let mut chars = raw.char_indices();
        while let Some((index, ch)) = chars.next() {
            if ch != '\\' {
                out.push(ch);
                continue;
            }
            match chars.next() {
                Some((_, 'n')) => out.push('\n'),
                Some((_, 'r')) => out.push('\r'),
                Some((_, '"')) => out.push('"'),
                Some((_, '\\')) => out.push('\\'),
                _ => {
                    return Err(self.fail(
                        Span::new(span.start + 1 + index, span.start + 2 + index),
                        "Invalid escape sequence",
                    ));
                }
            }
        }
        Ok(E::Str(out))
    }

    fn fail(&self, span: Span, message: &str) -> PlaceholderError {
        error_at(self.src, span.start, message)
    }

    fn eval_chunks(&mut self, chunks: &[Chunk]) -> Result<String, PlaceholderError> {
        let mut out = String::new();
        for chunk in chunks {
            match chunk {
                Chunk::Text(text) => out.push_str(text),
                Chunk::Legacy(legacy) => out.push_str(&self.eval_legacy(legacy)?),
                Chunk::Code(stmts) => out.push_str(&self.eval_stmts(stmts)?),
            }
        }
        Ok(out)
    }

    fn eval_stmts(&mut self, stmts: &[Stmt]) -> Result<String, PlaceholderError> {
        let mut out = String::new();
        for stmt in stmts {
            if let Some(text) = self.eval_stmt(stmt)? {
                out.push_str(&text);
            }
        }
        Ok(out)
    }

    fn eval_stmt(&mut self, stmt: &Stmt) -> Result<Option<String>, PlaceholderError> {
        match stmt {
            Stmt::Expr(expr) => Ok(Some(self.eval(expr)?.to_text())),
            Stmt::Assign { var, rhs } => {
                self.assign(var, rhs)?;
                Ok(None)
            }
            Stmt::Let {
                global,
                name,
                span,
                rhs,
            } => {
                self.bind(*global, name, *span, rhs)?;
                Ok(None)
            }
            Stmt::If { arms, else_body } => Ok(Some(self.eval_if(arms, else_body.as_ref())?)),
        }
    }

    fn eval_body(&mut self, body: &Body) -> Result<String, PlaceholderError> {
        match body {
            Body::Chunks(chunks) => self.eval_chunks(chunks),
            Body::Stmts(stmts) => self.eval_stmts(stmts),
        }
    }

    fn eval_if(
        &mut self,
        arms: &[(Expr, Body)],
        else_body: Option<&Body>,
    ) -> Result<String, PlaceholderError> {
        let mut taken = false;
        let mut out = String::new();
        for (cond, body) in arms {
            let cond_true = self.eval_bool(cond)?;
            if cond_true && !taken {
                out = self.eval_body(body)?;
                taken = true;
            }
        }
        if !taken && let Some(body) = else_body {
            out = self.eval_body(body)?;
        }
        Ok(out)
    }

    fn eval(&mut self, expr: &Expr) -> Result<E, PlaceholderError> {
        match &expr.kind {
            ExprKind::Int(value) => Ok(E::Int(*value)),
            ExprKind::Float(value) => Ok(E::Float(*value)),
            ExprKind::Bool(value) => Ok(E::Bool(*value)),
            ExprKind::Str(value) => self.string_literal(value, expr.span),
            ExprKind::Var(var) => self.read_var(var),
            ExprKind::Neg(inner) => match self.eval(inner)? {
                E::Int(value) => Ok(E::Int(value.wrapping_neg())),
                E::Float(value) => Ok(E::Float(-value)),
                _ => Err(self.fail(expr.span, "Cannot apply unary minus operator.")),
            },
            ExprKind::Plus(inner) => self.eval(inner),
            ExprKind::Not(inner) => match self.eval(inner)? {
                E::Bool(value) => Ok(E::Bool(!value)),
                _ => Err(self.fail(expr.span, "Cannot apply a not operator.")),
            },
            ExprKind::Add(left, right) => self.add(expr.span, left, right),
            ExprKind::Sub(left, right) => self.arith(expr.span, left, right, Arith::Sub),
            ExprKind::Mul(left, right) => self.arith(expr.span, left, right, Arith::Mul),
            ExprKind::Div(left, right) => self.arith(expr.span, left, right, Arith::Div),
            ExprKind::Rem(left, right) => self.arith(expr.span, left, right, Arith::Rem),
            ExprKind::Eq(left, right) => self.compare(left, right, Cmp::Eq),
            ExprKind::Ne(left, right) => self.compare(left, right, Cmp::Ne),
            ExprKind::Lt(left, right) => self.compare(left, right, Cmp::Lt),
            ExprKind::Gt(left, right) => self.compare(left, right, Cmp::Gt),
            ExprKind::Le(left, right) => self.compare(left, right, Cmp::Le),
            ExprKind::Ge(left, right) => self.compare(left, right, Cmp::Ge),
            ExprKind::Match(left, pattern) => self.regex(left, pattern, true),
            ExprKind::NotMatch(left, pattern) => self.regex(left, pattern, false),
            ExprKind::And(left, right) => self.logic(left, right, false),
            ExprKind::Or(left, right) => self.logic(left, right, true),
            ExprKind::Ternary {
                cond,
                then_branch,
                else_branch,
            } => {
                if self.eval_bool(cond)? {
                    self.eval(then_branch)
                } else {
                    self.eval(else_branch)
                }
            }
            ExprKind::Min(left, right) => self.min_max(left, right, true),
            ExprKind::Max(left, right) => self.min_max(left, right, false),
            ExprKind::Random(left, right) => {
                let _ = (left, right);
                Err(self.fail(
                    expr.span,
                    "Random number generator not available in this context.",
                ))
            }
            ExprKind::Digits {
                value,
                width,
                decimals,
                zeros,
            } => self.digits(value, width, decimals.as_deref(), *zeros),
            ExprKind::IntCast(inner) => match self.eval(inner)? {
                E::Int(value) => Ok(E::Int(value)),
                E::Float(value) => Ok(E::Int(trunc_i32(value))),
                _ => Err(self.fail(expr.span, "Cannot convert to integer.")),
            },
            ExprKind::Round(inner) => match self.eval(inner)? {
                E::Int(value) => Ok(E::Int(value)),
                E::Float(value) => Ok(E::Int(trunc_i32(value.round()))),
                _ => Err(self.fail(expr.span, "Cannot round a non-numeric value.")),
            },
            ExprKind::IsNil(var) => self.is_nil(var),
            ExprKind::OneOf { value, patterns } => self.one_of(value, patterns),
            ExprKind::Empty(var) => self.vector_empty(var),
            ExprKind::Size(var) => self.vector_size(var),
            ExprKind::Interpolate { x, points } => self.interpolate(expr.span, x, points),
        }
    }

    fn eval_bool(&mut self, expr: &Expr) -> Result<bool, PlaceholderError> {
        match self.eval(expr)? {
            E::Bool(value) => Ok(value),
            _ => Err(self.fail(expr.span, "Not a boolean expression")),
        }
    }

    fn add(&mut self, span: Span, left: &Expr, right: &Expr) -> Result<E, PlaceholderError> {
        let lhs = self.eval(left)?;
        let rhs = self.eval(right)?;
        if let E::Str(text) = lhs {
            return Ok(E::Str(text + &rhs.to_text()));
        }
        if let E::Str(text) = &rhs {
            return Ok(E::Str(lhs.to_text() + text));
        }
        self.numeric_op(
            span,
            &lhs,
            &rhs,
            Arith::Add,
            "Cannot add non-numeric types.",
        )
    }

    fn arith(
        &mut self,
        span: Span,
        left: &Expr,
        right: &Expr,
        op: Arith,
    ) -> Result<E, PlaceholderError> {
        let lhs = self.eval(left)?;
        let rhs = self.eval(right)?;
        let message = match op {
            Arith::Sub => "Cannot subtract non-numeric types.",
            Arith::Mul => "Cannot multiply with non-numeric type.",
            Arith::Div | Arith::Rem => "Cannot divide a non-numeric type.",
            Arith::Add => "Cannot add non-numeric types.",
        };
        self.numeric_op(span, &lhs, &rhs, op, message)
    }

    fn numeric_op(
        &self,
        span: Span,
        lhs: &E,
        rhs: &E,
        op: Arith,
        message: &str,
    ) -> Result<E, PlaceholderError> {
        if !lhs.is_numeric() || !rhs.is_numeric() {
            return Err(self.fail(span, message));
        }
        if matches!(op, Arith::Div | Arith::Rem) && rhs.is_zero() {
            return Err(self.fail(span, "Division by zero"));
        }
        if lhs.is_float() || rhs.is_float() {
            let left = lhs.as_f64();
            let right = rhs.as_f64();
            let value = match op {
                Arith::Add => left + right,
                Arith::Sub => left - right,
                Arith::Mul => left * right,
                Arith::Div => left / right,
                Arith::Rem => left % right,
            };
            Ok(E::Float(value))
        } else {
            let left = lhs.as_i32();
            let right = rhs.as_i32();
            let value = match op {
                Arith::Add => left.wrapping_add(right),
                Arith::Sub => left.wrapping_sub(right),
                Arith::Mul => left.wrapping_mul(right),
                Arith::Div => left.wrapping_div(right),
                Arith::Rem => left.wrapping_rem(right),
            };
            Ok(E::Int(value))
        }
    }

    fn compare(&mut self, left: &Expr, right: &Expr, op: Cmp) -> Result<E, PlaceholderError> {
        let lhs = self.eval(left)?;
        let rhs = self.eval(right)?;
        let value = if lhs.is_numeric() && rhs.is_numeric() {
            let floats = lhs.is_float() || rhs.is_float();
            match op {
                Cmp::Eq | Cmp::Ne => {
                    let equal = if floats {
                        (lhs.as_f64() - rhs.as_f64()).abs() < 1e-8
                    } else {
                        lhs.as_i32() == rhs.as_i32()
                    };
                    if op == Cmp::Ne { !equal } else { equal }
                }
                Cmp::Lt => {
                    if floats {
                        lhs.as_f64() < rhs.as_f64()
                    } else {
                        lhs.as_i32() < rhs.as_i32()
                    }
                }
                Cmp::Gt => {
                    if floats {
                        lhs.as_f64() > rhs.as_f64()
                    } else {
                        lhs.as_i32() > rhs.as_i32()
                    }
                }
                Cmp::Le => {
                    if floats {
                        lhs.as_f64() <= rhs.as_f64()
                    } else {
                        lhs.as_i32() <= rhs.as_i32()
                    }
                }
                Cmp::Ge => {
                    if floats {
                        lhs.as_f64() >= rhs.as_f64()
                    } else {
                        lhs.as_i32() >= rhs.as_i32()
                    }
                }
            }
        } else if let (E::Bool(left_bool), E::Bool(right_bool)) = (&lhs, &rhs) {
            if !matches!(op, Cmp::Eq | Cmp::Ne) {
                return Err(self.fail(left.span, "Cannot compare the types."));
            }
            let equal = left_bool == right_bool;
            if op == Cmp::Ne { !equal } else { equal }
        } else if matches!(lhs, E::Str(_)) || matches!(rhs, E::Str(_)) {
            let ordering = lhs.to_text().cmp(&rhs.to_text());
            match op {
                Cmp::Eq => ordering.is_eq(),
                Cmp::Ne => ordering.is_ne(),
                Cmp::Lt => ordering.is_lt(),
                Cmp::Gt => ordering.is_gt(),
                Cmp::Le => ordering.is_le(),
                Cmp::Ge => ordering.is_ge(),
            }
        } else {
            return Err(self.fail(left.span, "Cannot compare the types."));
        };
        Ok(E::Bool(value))
    }

    fn logic(&mut self, left: &Expr, right: &Expr, or: bool) -> Result<E, PlaceholderError> {
        let lhs = self.eval(left)?;
        let rhs = self.eval(right)?;
        match (lhs, rhs) {
            (E::Bool(left), E::Bool(right)) => {
                Ok(E::Bool(if or { left || right } else { left && right }))
            }
            _ => Err(self.fail(
                left.span,
                "Cannot apply logical operation to non-boolean operators.",
            )),
        }
    }

    fn regex(&mut self, left: &Expr, pattern: &str, matched: bool) -> Result<E, PlaceholderError> {
        let E::Str(text) = self.eval(left)? else {
            return Err(self.fail(
                left.span,
                "Left hand side of a regex match must be a string.",
            ));
        };
        let hit = regex_match(&text, pattern).map_err(|message| self.fail(left.span, &message))?;
        Ok(E::Bool(if matched { hit } else { !hit }))
    }

    fn min_max(&mut self, left: &Expr, right: &Expr, min: bool) -> Result<E, PlaceholderError> {
        let lhs = self.eval(left)?;
        let rhs = self.eval(right)?;
        if !lhs.is_numeric() || !rhs.is_numeric() {
            return Err(self.fail(left.span, "Not a numeric type."));
        }
        if lhs.is_float() || rhs.is_float() {
            let left = lhs.as_f64();
            let right = rhs.as_f64();
            Ok(E::Float(if min {
                left.min(right)
            } else {
                left.max(right)
            }))
        } else {
            let left = lhs.as_i32();
            let right = rhs.as_i32();
            Ok(E::Int(if min {
                left.min(right)
            } else {
                left.max(right)
            }))
        }
    }

    fn digits(
        &mut self,
        value: &Expr,
        width: &Expr,
        decimals: Option<&Expr>,
        zeros: bool,
    ) -> Result<E, PlaceholderError> {
        let number = self.eval(value)?;
        if !number.is_numeric() {
            return Err(self.fail(value.span, "Not a numeric type."));
        }
        let E::Int(width) = self.eval(width)? else {
            return Err(self.fail(width.span, "digits: second parameter must be integer"));
        };
        let decimals = if let Some(decimals) = decimals {
            let E::Int(decimals) = self.eval(decimals)? else {
                return Err(self.fail(decimals.span, "digits: third parameter must be integer"));
            };
            Some(decimals)
        } else {
            None
        };
        let width = width.clamp(0, 64);
        let body = if let Some(decimals) = decimals {
            format_fixed(
                number.as_f64(),
                usize::try_from(decimals.clamp(0, 64)).unwrap_or(0),
            )
        } else {
            trunc_i32(number.as_f64().round()).to_string()
        };
        Ok(E::Str(pad(
            &body,
            usize::try_from(width).unwrap_or(0),
            zeros,
        )))
    }

    fn one_of(&mut self, value: &Expr, patterns: &[OneOfPat]) -> Result<E, PlaceholderError> {
        let subject = self.eval(value)?;
        let mut found = false;
        for pattern in patterns {
            let hit = match pattern {
                OneOfPat::Text(expr) => {
                    let text = self.eval(expr)?;
                    if found {
                        false
                    } else {
                        let E::Str(subject) = &subject else {
                            return Err(self.fail(
                                value.span,
                                "one_of(): First parameter (the string to match against) has to be a string value",
                            ));
                        };
                        let E::Str(text) = text else {
                            return Err(
                                self.fail(value.span, "one_of(): Pattern has to be a string value")
                            );
                        };
                        subject == &text
                    }
                }
                OneOfPat::RegexExpr(expr) => {
                    let text = self.eval(expr)?;
                    if found {
                        false
                    } else {
                        self.one_of_regex(value.span, &subject, &text.to_text())?
                    }
                }
                OneOfPat::RegexLit(pattern, span) => {
                    if found {
                        false
                    } else {
                        self.one_of_regex(*span, &subject, pattern)?
                    }
                }
            };
            found |= hit;
        }
        Ok(E::Bool(found))
    }

    fn one_of_regex(
        &self,
        span: Span,
        subject: &E,
        pattern: &str,
    ) -> Result<bool, PlaceholderError> {
        let E::Str(subject) = subject else {
            return Err(self.fail(
                span,
                "one_of(): First parameter (the string to match against) has to be a string value",
            ));
        };
        regex_match(subject, pattern)
            .map_err(|_| self.fail(span, "Regular expression compilation failed"))
    }

    #[allow(clippy::float_cmp, clippy::manual_midpoint)]
    fn interpolate(
        &mut self,
        span: Span,
        x: &Expr,
        points: &[(Expr, Expr)],
    ) -> Result<E, PlaceholderError> {
        let x = self.eval(x)?;
        if !x.is_numeric() {
            return Err(self.fail(span, "Interpolation value must be a number."));
        }
        let x = x.as_f64();
        let mut table = Vec::new();
        for (px, py) in points {
            let pxv = self.eval(px)?;
            let pyv = self.eval(py)?;
            if !pxv.is_numeric() {
                return Err(self.fail(px.span, "X value of a table point must be a number."));
            }
            if !pyv.is_numeric() {
                return Err(self.fail(py.span, "Y value of a table point must be a number."));
            }
            table.push((pxv.as_f64(), pyv.as_f64(), px.span));
        }
        if table.is_empty() {
            return Err(self.fail(span, "Interpolation value is outside the table range"));
        }
        let mut evaluated = None;
        for index in 1..table.len() {
            let (x0, y0, span0) = table[index - 1];
            let (x1, y1, span1) = table[index];
            if x0 > x1 {
                return Err(self.fail(
                    span0.cover(span1),
                    "X coordinates of the table must be increasing",
                ));
            }
            if evaluated.is_none() && x >= x0 && x <= x1 {
                let y = if x == x0 {
                    y0
                } else if x == x1 {
                    y1
                } else if (x0 - x1).abs() < 1e-4 {
                    0.5 * (y0 + y1)
                } else {
                    let t = (x - x0) / (x1 - x0);
                    (1.0 - t) * y0 + t * y1
                };
                evaluated = Some(y);
            }
        }
        if let Some(y) = evaluated {
            return Ok(E::Float(y));
        }
        let (x0, y0, _) = table[0];
        let (x1, y1, _) = table[table.len() - 1];
        if x > x0 - 1e-4 && x < x0 {
            Ok(E::Float(y0))
        } else if x > x1 && x < x1 + 1e-4 {
            Ok(E::Float(y1))
        } else {
            Err(self.fail(span, "Interpolation value is outside the table range"))
        }
    }

    fn read_var(&mut self, var: &VarRef) -> Result<E, PlaceholderError> {
        let value = self.lookup_clone(&var.name, var.span)?;
        if is_vector(&value) {
            let index = self.index_of(var, false)?;
            return vector_element(&value, index).map_err(|message| self.fail(var.span, &message));
        }
        if var.index.is_some() {
            return Err(self.fail(var.span, "Cannot index a scalar variable"));
        }
        scalar_to_expr(&value, &var.name, var.span).map_err(|message| self.fail(var.span, &message))
    }

    fn is_nil(&mut self, var: &VarRef) -> Result<E, PlaceholderError> {
        let value = self.lookup_clone(&var.name, var.span)?;
        if is_vector(&value) {
            let index = self.index_of(var, false)?;
            let len = vector_len(&value);
            if len == 0 {
                return Err(self.fail(var.span, "Indexing an empty vector variable"));
            }
            let index = if index >= len { 0 } else { index };
            Ok(E::Bool(vector_is_nil(&value, index)))
        } else {
            if var.index.is_some() {
                return Err(self.fail(var.span, "Cannot index a scalar variable"));
            }
            Ok(E::Bool(scalar_is_nil(&value)))
        }
    }

    fn vector_empty(&mut self, var: &VarRef) -> Result<E, PlaceholderError> {
        if var.index.is_some() {
            return Err(self.fail(var.span, "parameter of empty() is not a vector variable"));
        }
        let value = self.lookup_clone(&var.name, var.span)?;
        if !is_vector(&value) {
            return Err(self.fail(var.span, "parameter of empty() is not a vector variable"));
        }
        Ok(E::Bool(vector_len(&value) == 0))
    }

    fn vector_size(&mut self, var: &VarRef) -> Result<E, PlaceholderError> {
        if var.index.is_some() {
            return Err(self.fail(var.span, "parameter of size() is not a vector variable"));
        }
        let value = self.lookup_clone(&var.name, var.span)?;
        if !is_vector(&value) {
            return Err(self.fail(var.span, "parameter of size() is not a vector variable"));
        }
        Ok(E::Int(
            i32::try_from(vector_len(&value)).unwrap_or(i32::MAX),
        ))
    }

    fn validate_destination(
        &mut self,
        current: &Value,
        var: &VarRef,
    ) -> Result<(), PlaceholderError> {
        if var.index.is_none() {
            return Ok(());
        }
        if !is_vector(current) {
            return Err(self.fail(var.span, "Cannot index a scalar variable"));
        }
        let _ = self.index_of(var, true)?;
        Ok(())
    }

    fn index_of(&mut self, var: &VarRef, _write: bool) -> Result<usize, PlaceholderError> {
        let Some(index) = &var.index else {
            return Err(self.fail(
                var.span,
                "Referencing a vector variable when scalar is expected",
            ));
        };
        let E::Int(index) = self.eval(index)? else {
            return Err(self.fail(
                index.span,
                "Non-integer index is not allowed to address a vector variable.",
            ));
        };
        if index < 0 {
            return Err(self.fail(
                var.span,
                "Referencing a vector variable with a negative index",
            ));
        }
        Ok(usize::try_from(index).unwrap_or(0))
    }

    fn lookup_clone(&self, name: &str, span: Span) -> Result<Value, PlaceholderError> {
        if let Some(value) = self.config.get(name) {
            return Ok(value.clone());
        }
        if let Some(value) = self.ctx.outputs.get(name) {
            return Ok(value.clone());
        }
        if let Some(globals) = &self.ctx.globals
            && let Some(value) = globals.get(name)
        {
            return Ok(value.clone());
        }
        if let Some(value) = self.locals.get(name) {
            return Ok(value.clone());
        }
        Err(self.fail(span, "Not a variable name"))
    }

    fn place(&self, name: &str) -> Place {
        if self.config.get(name).is_some() {
            Place::Config
        } else if self.ctx.outputs.contains_key(name) {
            Place::Output
        } else if self
            .ctx
            .globals
            .as_ref()
            .is_some_and(|globals| globals.contains_key(name))
        {
            Place::Global
        } else if self.locals.contains_key(name) {
            Place::Local
        } else {
            Place::Missing
        }
    }

    fn assign(&mut self, var: &VarRef, rhs: &Rhs) -> Result<(), PlaceholderError> {
        if !matches!(
            self.place(&var.name),
            Place::Output | Place::Global | Place::Local
        ) {
            if self.place(&var.name) == Place::Missing {
                return Err(self.fail(var.span, "Not a variable name"));
            }
            return Err(self.fail(var.span, "Cannot modify a read-only variable"));
        }
        let current = self.lookup_clone(&var.name, var.span)?;
        // The destination, including a negative index, is resolved before the
        // right-hand side is chosen. `out[-1] = (9)` and `out[-1] = repeat(...)`
        // therefore fail even though those handlers replace a whole vector.
        self.validate_destination(&current, var)?;
        let updated = self.apply_rhs(&current, var, rhs, false)?;
        self.store(&var.name, updated);
        Ok(())
    }

    fn bind(
        &mut self,
        global: bool,
        name: &str,
        span: Span,
        rhs: &Rhs,
    ) -> Result<(), PlaceholderError> {
        if self.config.get(name).is_some() {
            return Err(self.fail(
                span,
                "Symbol is already defined in read-only system dictionary",
            ));
        }
        if self.ctx.outputs.contains_key(name) {
            return Err(self.fail(span, "Symbol is already defined as system output variable"));
        }
        if global {
            if self.ctx.globals.is_none() {
                return Err(self.fail(span, "Global variables are not available in this context"));
            }
            if self.locals.contains_key(name) {
                return Err(self.fail(span, "Variable name already defined in local scope"));
            }
        } else if self
            .ctx
            .globals
            .as_ref()
            .is_some_and(|globals| globals.contains_key(name))
        {
            return Err(self.fail(span, "Variable name already defined in global scope"));
        }
        let existing = if global {
            self.ctx
                .globals
                .as_ref()
                .and_then(|globals| globals.get(name))
                .cloned()
        } else {
            self.locals.get(name).cloned()
        };
        let value = if let Some(existing) = existing {
            self.apply_rhs(
                &existing,
                &VarRef {
                    span,
                    name: name.to_owned(),
                    index: None,
                },
                rhs,
                true,
            )?
        } else {
            self.create_rhs(span, rhs)?
        };
        if global {
            if let Some(globals) = &mut self.ctx.globals {
                globals.insert(name.to_owned(), value);
            }
        } else {
            self.locals.insert(name.to_owned(), value);
        }
        Ok(())
    }

    fn store(&mut self, name: &str, value: Value) {
        if self.ctx.outputs.contains_key(name) {
            self.ctx.outputs.insert(name.to_owned(), value);
        } else if self
            .ctx
            .globals
            .as_ref()
            .is_some_and(|globals| globals.contains_key(name))
        {
            if let Some(globals) = &mut self.ctx.globals {
                globals.insert(name.to_owned(), value);
            }
        } else {
            self.locals.insert(name.to_owned(), value);
        }
    }

    fn apply_rhs(
        &mut self,
        current: &Value,
        var: &VarRef,
        rhs: &Rhs,
        rebind: bool,
    ) -> Result<Value, PlaceholderError> {
        match rhs {
            Rhs::List(items) => self.assign_list(current, var.span, items),
            Rhs::Repeat { count, value } => {
                if !is_vector(current) {
                    return Err(self.fail(
                        value.span,
                        "Cannot assign a vector value to a scalar variable.",
                    ));
                }
                let (element, count) = self.repeat_value(count, value)?;
                assign_repeat(current, &element, count)
                    .map_err(|message| self.fail(var.span, message))
            }
            Rhs::Expr(expr) => {
                if let ExprKind::Var(src) = &expr.kind
                    && src.index.is_none()
                {
                    let copied = self.lookup_clone(&src.name, src.span)?;
                    if is_vector(&copied) {
                        // A whole-vector copy is only legal for an unindexed destination.
                        if var.index.is_some() || (!is_vector(current) && !rebind) {
                            return Err(self.fail(
                                var.span,
                                "Referencing a vector variable when scalar is expected",
                            ));
                        }
                        return copy_vector(current, &copied, rebind)
                            .map_err(|message| self.fail(var.span, message));
                    }
                    if is_vector(current) && var.index.is_none() {
                        return Err(self.fail(var.span, "Cannot assign scalar to a vector"));
                    }
                }
                let value = self.eval(expr)?;
                if var.index.is_some() || !is_vector(current) {
                    let mut updated = current.clone();
                    self.write_scalar(&mut updated, var, &value)?;
                    Ok(updated)
                } else {
                    Err(self.fail(
                        var.span,
                        "Referencing an output vector variable when scalar is expected",
                    ))
                }
            }
        }
    }

    fn create_rhs(&mut self, span: Span, rhs: &Rhs) -> Result<Value, PlaceholderError> {
        match rhs {
            Rhs::Expr(expr) => {
                if let ExprKind::Var(src) = &expr.kind
                    && src.index.is_none()
                {
                    let copied = self.lookup_clone(&src.name, src.span)?;
                    if is_vector(&copied) {
                        return clone_vector(&copied)
                            .map_err(|message| self.fail(src.span, message));
                    }
                }
                Ok(scalar_value(&self.eval(expr)?))
            }
            Rhs::Repeat { count, value } => {
                let (element, count) = self.repeat_value(count, value)?;
                Ok(filled_value(&element, count))
            }
            Rhs::List(items) => self.new_list(span, items),
        }
    }

    fn assign_list(
        &mut self,
        current: &Value,
        span: Span,
        items: &[Expr],
    ) -> Result<Value, PlaceholderError> {
        if !is_vector(current) {
            if items.len() == 1 {
                let value = self.eval(&items[0])?;
                let mut updated = current.clone();
                write_scalar_value(&mut updated, &value)
                    .map_err(|message| self.fail(span, message))?;
                return Ok(updated);
            }
            return Err(self.fail(span, "Cannot assign a vector value to a scalar variable."));
        }
        let mut values = Vec::new();
        for item in items {
            values.push(self.eval(item)?);
        }
        fill_vector(current, &values).map_err(|message| self.fail(span, message))
    }

    fn new_list(&mut self, span: Span, items: &[Expr]) -> Result<Value, PlaceholderError> {
        if items.is_empty() {
            return Err(self.fail(
                span,
                "Cannot create vector variable from an empty initializer list, because its type cannot be deduced.",
            ));
        }
        let mut values = Vec::new();
        for item in items {
            values.push(self.eval(item)?);
        }
        deduce_vector(&values).map_err(|message| self.fail(span, message))
    }

    fn repeat_value(&mut self, count: &Expr, value: &Expr) -> Result<(E, usize), PlaceholderError> {
        let count_expr = count;
        let E::Int(count) = self.eval(count_expr)? else {
            return Err(self.fail(
                count_expr.span,
                "Expected number of elements to fill a vector with.",
            ));
        };
        if count < 0 {
            return Err(self.fail(count_expr.span, "Negative number of elements specified."));
        }
        let element = self.eval(value)?;
        let count = usize::try_from(count).unwrap_or(0);
        // The destination may store each element as text, so bound by the
        // largest representation: a `String` header plus its bytes.
        let per_element = std::mem::size_of::<String>() + element.to_text().len();
        if count.saturating_mul(per_element) > REPEAT_SIZE_LIMIT {
            return Err(self.fail(count_expr.span, "Too many elements to fill a vector with."));
        }
        Ok((element, count))
    }

    fn write_scalar(
        &mut self,
        slot: &mut Value,
        var: &VarRef,
        value: &E,
    ) -> Result<(), PlaceholderError> {
        if is_vector(slot) {
            let index = self.index_of(var, true)?;
            let len = vector_len(slot);
            if len == 0 {
                return Err(self.fail(var.span, "Indexing an empty vector variable"));
            }
            if index >= len {
                return Err(self.fail(var.span, "Index out of range"));
            }
            write_element(slot, index, value).map_err(|message| self.fail(var.span, message))?;
            Ok(())
        } else {
            if var.index.is_some() {
                return Err(self.fail(var.span, "Cannot index a scalar variable"));
            }
            write_scalar_value(slot, value).map_err(|message| self.fail(var.span, message))
        }
    }

    fn eval_legacy(&mut self, legacy: &Legacy) -> Result<String, PlaceholderError> {
        match legacy {
            Legacy::Key(key, span) => self.legacy_key(key, *span),
            Legacy::Indexed { key, index, span } => self.legacy_indexed(key, index, *span),
        }
    }

    fn legacy_key(&self, key: &str, span: Span) -> Result<String, PlaceholderError> {
        if let Some(value) = self.lookup_config(key) {
            return legacy_serialize(&value, self.ctx.extruder_id)
                .map_err(|message| self.fail(span, message));
        }
        if let Some((name, index)) = split_legacy_index(key)
            && let Some(value) = self.lookup_config(name)
        {
            if !is_vector(&value) {
                return Err(self.fail(span, "Trying to index a scalar variable"));
            }
            return legacy_element(&value, index).map_err(|message| self.fail(span, message));
        }
        Err(self.fail(span, "Variable does not exist"))
    }

    fn legacy_indexed(
        &self,
        key: &str,
        index_name: &str,
        span: Span,
    ) -> Result<String, PlaceholderError> {
        let (name, value) = if let Some(value) = self.lookup_config(key) {
            (key, value)
        } else if let Some(stripped) = key.strip_suffix('_') {
            let Some(value) = self.lookup_config(stripped) else {
                return Err(self.fail(span, "Variable does not exist"));
            };
            (stripped, value)
        } else {
            return Err(self.fail(span, "Variable does not exist"));
        };
        if !is_vector(&value) {
            return Err(self.fail(span, "Trying to index a scalar variable"));
        }
        let Some(index_value) = self.lookup_config(index_name) else {
            return Err(self.fail(span, "Variable does not exist"));
        };
        let Value::Int(Some(index)) = index_value else {
            return Err(self.fail(span, "Indexing variable has to be integer"));
        };
        if index < 0 {
            return Err(self.fail(span, "Negative vector index"));
        }
        let _ = name;
        legacy_element(&value, usize::try_from(index).unwrap_or(0))
            .map_err(|message| self.fail(span, message))
    }

    fn lookup_config(&self, key: &str) -> Option<Value> {
        // Legacy expansion resolves only the read-only configuration, not locals.
        self.config.get(key).cloned()
    }
}

#[derive(Clone, Copy)]
enum Arith {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Cmp {
    Eq,
    Ne,
    Lt,
    Gt,
    Le,
    Ge,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    Config,
    Output,
    Global,
    Local,
    Missing,
}

impl E {
    fn is_numeric(&self) -> bool {
        matches!(self, Self::Int(_) | Self::Float(_))
    }

    fn is_float(&self) -> bool {
        matches!(self, Self::Float(_))
    }

    fn is_zero(&self) -> bool {
        match self {
            Self::Int(value) => *value == 0,
            Self::Float(value) => *value == 0.0,
            _ => false,
        }
    }

    fn as_i32(&self) -> i32 {
        match self {
            Self::Int(value) => *value,
            Self::Float(value) => trunc_i32(*value),
            Self::Bool(value) => i32::from(*value),
            Self::Str(_) => 0,
        }
    }

    fn as_f64(&self) -> f64 {
        match self {
            Self::Float(value) => *value,
            Self::Int(value) => f64::from(*value),
            Self::Bool(value) => f64::from(u8::from(*value)),
            Self::Str(_) => 0.0,
        }
    }

    fn to_text(&self) -> String {
        match self {
            Self::Bool(value) => if *value { "true" } else { "false" }.to_owned(),
            Self::Int(value) => value.to_string(),
            Self::Float(value) => format_double(*value).unwrap_or_else(|| value.to_string()),
            Self::Str(value) => value.clone(),
        }
    }
}

fn trunc_i32(value: f64) -> i32 {
    if !value.is_finite() {
        return 0;
    }
    if value >= f64::from(i32::MAX) {
        i32::MAX
    } else if value <= f64::from(i32::MIN) {
        i32::MIN
    } else {
        #[allow(clippy::cast_possible_truncation)]
        {
            value as i32
        }
    }
}

fn scalar_value(value: &E) -> Value {
    match value {
        E::Bool(value) => Value::Bool(*value),
        E::Int(value) => Value::Int(Some(*value)),
        E::Float(value) => Value::Float(Some(*value)),
        E::Str(value) => Value::String(value.clone()),
    }
}

fn is_vector(value: &Value) -> bool {
    matches!(
        value,
        Value::Floats(_)
            | Value::Ints(_)
            | Value::Strings(_)
            | Value::Percents(_)
            | Value::FloatsOrPercents(_)
            | Value::Points(_)
            | Value::Bools(_)
            | Value::Enums(_)
    )
}

fn vector_len(value: &Value) -> usize {
    match value {
        Value::Floats(values) | Value::Percents(values) => values.len(),
        Value::Ints(values) => values.len(),
        Value::Strings(values) | Value::Enums(values) => values.len(),
        Value::Bools(values) => values.len(),
        Value::FloatsOrPercents(values) => values.len(),
        Value::Points(values) => values.len(),
        _ => 0,
    }
}

fn scalar_is_nil(value: &Value) -> bool {
    matches!(
        value,
        Value::Float(None) | Value::Int(None) | Value::Percent(None) | Value::FloatOrPercent(None)
    )
}

fn vector_is_nil(value: &Value, index: usize) -> bool {
    match value {
        Value::Floats(values) | Value::Percents(values) => {
            values.get(index).is_none_or(Option::is_none)
        }
        Value::Ints(values) => values.get(index).is_none_or(Option::is_none),
        Value::Bools(values) => values.get(index).is_none_or(Option::is_none),
        Value::FloatsOrPercents(values) => values.get(index).is_none_or(Option::is_none),
        _ => false,
    }
}

fn serialized_text(value: &Value) -> Result<String, String> {
    value::serialize(value).map_err(|error| error.to_string())
}

fn scalar_to_expr(value: &Value, key: &str, _span: Span) -> Result<E, String> {
    match value {
        Value::Float(Some(value)) | Value::Percent(Some(value)) => Ok(E::Float(*value)),
        Value::Float(None)
        | Value::Int(None)
        | Value::Percent(None)
        | Value::FloatOrPercent(None) => {
            Err("Trying to reference an undefined (nil) optional variable".to_owned())
        }
        Value::Int(Some(value)) => Ok(E::Int(*value)),
        Value::String(value) | Value::Enum(value) => Ok(E::Str(value.clone())),
        Value::Bool(value) => Ok(E::Bool(*value)),
        Value::Point(point) => serialized_text(&Value::Point(*point)).map(E::Str),
        Value::Point3(point) => serialized_text(&Value::Point3(*point)).map(E::Str),
        Value::FloatOrPercent(Some(value)) => {
            // A nonzero absolute extrusion width is the width. Zero and percent
            // values need `Flow::extrusion_width` / `ratio_over`, which this
            // crate does not have.
            if key.ends_with("extrusion_width") && (value.value == 0.0 || value.percent) {
                return Err(
                    "FloatOrPercent variable failed to resolve the \"ratio_over\" dependencies"
                        .to_owned(),
                );
            }
            if value.percent {
                Err(
                    "FloatOrPercent variable failed to resolve the \"ratio_over\" dependencies"
                        .to_owned(),
                )
            } else {
                Ok(E::Float(value.value))
            }
        }
        _ => Err("Unsupported scalar variable type".to_owned()),
    }
}

fn vector_element(value: &Value, index: usize) -> Result<E, String> {
    let len = vector_len(value);
    if len == 0 {
        return Err("Indexing an empty vector variable".to_owned());
    }
    let index = if index >= len { 0 } else { index };
    if vector_is_nil(value, index) {
        return Err(
            "Trying to reference an undefined (nil) element of vector of optional values"
                .to_owned(),
        );
    }
    match value {
        Value::Floats(values) | Value::Percents(values) => {
            Ok(E::Float(values[index].unwrap_or(0.0)))
        }
        Value::Ints(values) => Ok(E::Int(values[index].unwrap_or(0))),
        Value::Strings(values) | Value::Enums(values) => Ok(E::Str(values[index].clone())),
        Value::Bools(values) => Ok(E::Bool(values[index].unwrap_or(false))),
        Value::Points(values) => serialized_text(&Value::Point(values[index])).map(E::Str),
        _ => Err("Unsupported vector variable type".to_owned()),
    }
}

fn legacy_serialize(value: &Value, extruder: usize) -> Result<String, &'static str> {
    if is_vector(value) {
        legacy_element(value, extruder)
    } else if scalar_is_nil(value) {
        Err("Trying to reference an undefined (nil) optional variable")
    } else {
        value::serialize(value).map_err(|_| "Unsupported scalar variable type")
    }
}

fn legacy_element(value: &Value, index: usize) -> Result<String, &'static str> {
    let len = vector_len(value);
    if len == 0 {
        return Err("Indexing an empty vector variable");
    }
    let index = if index >= len { 0 } else { index };
    if vector_is_nil(value, index) {
        return Err("Trying to reference an undefined (nil) element of vector of optional values");
    }
    match value {
        Value::Ints(values) => Ok(values[index].unwrap_or(0).to_string()),
        Value::Floats(values) => {
            format_double(values[index].unwrap_or(0.0)).ok_or("Unsupported vector variable type")
        }
        Value::Percents(values) => {
            let number = values[index].unwrap_or(0.0);
            let text = format_double(number).ok_or("Unsupported vector variable type")?;
            Ok(format!("{text}%"))
        }
        Value::Strings(values) | Value::Enums(values) => Ok(values[index].clone()),
        Value::Bools(values) => Ok(if values[index].unwrap_or(false) {
            "1"
        } else {
            "0"
        }
        .to_owned()),
        Value::FloatsOrPercents(values) => value::serialize(&Value::FloatOrPercent(values[index]))
            .map_err(|_| "Unsupported vector variable type"),
        Value::Points(values) => value::serialize(&Value::Point(values[index]))
            .map_err(|_| "Unsupported vector variable type"),
        _ => Err("Unsupported vector variable type"),
    }
}

fn split_legacy_index(key: &str) -> Option<(&str, usize)> {
    let (name, suffix) = key.rsplit_once('_')?;
    let index = suffix.parse::<usize>().ok()?;
    Some((name, index))
}

fn write_scalar_value(slot: &mut Value, value: &E) -> Result<(), &'static str> {
    match slot {
        Value::Float(slot) | Value::Percent(slot) => {
            if !value.is_numeric() {
                return Err("Right side is not a numeric expression");
            }
            *slot = Some(value.as_f64());
        }
        Value::Int(slot) => {
            if !value.is_numeric() {
                return Err("Right side is not a numeric expression");
            }
            *slot = Some(value.as_i32());
        }
        Value::String(slot) => *slot = value.to_text(),
        Value::Bool(slot) => {
            let E::Bool(value) = value else {
                return Err("Right side is not a boolean expression");
            };
            *slot = *value;
        }
        _ => return Err("Unsupported output scalar variable type"),
    }
    Ok(())
}

fn write_element(slot: &mut Value, index: usize, value: &E) -> Result<(), &'static str> {
    match slot {
        Value::Floats(values) | Value::Percents(values) => {
            if !value.is_numeric() {
                return Err("Right side is not a numeric expression");
            }
            values[index] = Some(value.as_f64());
        }
        Value::Ints(values) => {
            if !value.is_numeric() {
                return Err("Right side is not a numeric expression");
            }
            values[index] = Some(value.as_i32());
        }
        Value::Strings(values) => values[index] = value.to_text(),
        Value::Bools(values) => {
            let E::Bool(value) = value else {
                return Err("Right side is not a boolean expression");
            };
            values[index] = Some(*value);
        }
        _ => return Err("Unsupported output vector variable type"),
    }
    Ok(())
}

fn assign_repeat(current: &Value, element: &E, count: usize) -> Result<Value, &'static str> {
    match current {
        Value::Ints(_) => {
            if !element.is_numeric() {
                return Err("Right side is not a numeric expression");
            }
            Ok(Value::Ints(vec![Some(element.as_i32()); count]))
        }
        Value::Floats(_) | Value::Percents(_) => {
            if !element.is_numeric() {
                return Err("Right side is not a numeric expression");
            }
            let values = vec![Some(element.as_f64()); count];
            if matches!(current, Value::Percents(_)) {
                Ok(Value::Percents(values))
            } else {
                Ok(Value::Floats(values))
            }
        }
        Value::Strings(_) => Ok(Value::Strings(vec![element.to_text(); count])),
        Value::Bools(_) => {
            let E::Bool(value) = element else {
                return Err("Right side is not a boolean expression");
            };
            Ok(Value::Bools(vec![Some(*value); count]))
        }
        _ => Err("Unsupported output vector variable type"),
    }
}

fn filled_value(element: &E, count: usize) -> Value {
    match element {
        E::Bool(value) => Value::Bools(vec![Some(*value); count]),
        E::Int(value) => Value::Ints(vec![Some(*value); count]),
        E::Float(value) => Value::Floats(vec![Some(*value); count]),
        E::Str(value) => Value::Strings(vec![value.clone(); count]),
    }
}

fn fill_vector(current: &Value, items: &[E]) -> Result<Value, &'static str> {
    match current {
        Value::Floats(_) | Value::Percents(_) => {
            let mut values = Vec::new();
            for item in items {
                if !item.is_numeric() {
                    return Err("Right side is not a numeric expression");
                }
                values.push(Some(item.as_f64()));
            }
            if matches!(current, Value::Percents(_)) {
                Ok(Value::Percents(values))
            } else {
                Ok(Value::Floats(values))
            }
        }
        Value::Ints(_) => {
            let mut values = Vec::new();
            for item in items {
                if !item.is_numeric() {
                    return Err("Right side is not a numeric expression");
                }
                values.push(Some(item.as_i32()));
            }
            Ok(Value::Ints(values))
        }
        Value::Strings(_) => Ok(Value::Strings(items.iter().map(E::to_text).collect())),
        Value::Bools(_) => {
            let mut values = Vec::new();
            for item in items {
                let E::Bool(value) = item else {
                    return Err("Right side is not a boolean expression");
                };
                values.push(Some(*value));
            }
            Ok(Value::Bools(values))
        }
        _ => Err("Unsupported output vector variable type"),
    }
}

fn deduce_vector(items: &[E]) -> Result<Value, &'static str> {
    let mut strings = 0;
    let mut bools = 0;
    let mut ints = 0;
    let mut floats = 0;
    for item in items {
        match item {
            E::Str(_) => strings += 1,
            E::Bool(_) => bools += 1,
            E::Int(_) => ints += 1,
            E::Float(_) => floats += 1,
        }
    }
    if strings > 0 {
        return Ok(Value::Strings(items.iter().map(E::to_text).collect()));
    }
    if bools > 0 {
        if floats + ints > 0 {
            return Err("Right side is not valid: Mixing numeric and boolean types.");
        }
        let mut values = Vec::new();
        for item in items {
            let E::Bool(value) = item else {
                return Err("Right side is not a boolean expression");
            };
            values.push(Some(*value));
        }
        return Ok(Value::Bools(values));
    }
    if floats == 0 {
        Ok(Value::Ints(
            items.iter().map(|item| Some(item.as_i32())).collect(),
        ))
    } else {
        Ok(Value::Floats(
            items.iter().map(|item| Some(item.as_f64())).collect(),
        ))
    }
}

fn clone_vector(value: &Value) -> Result<Value, &'static str> {
    if vector_all_nil(value) {
        return Err(
            "Some elements of the right hand side vector variable of optional values are undefined (nil)",
        );
    }
    match value {
        Value::Floats(_) | Value::Ints(_) | Value::Strings(_) | Value::Bools(_) => {
            Ok(value.clone())
        }
        Value::Percents(values) => Ok(Value::Floats(values.clone())),
        _ => Err("Duplicating this type of vector variable is not supported"),
    }
}

fn copy_vector(current: &Value, rhs: &Value, rebind: bool) -> Result<Value, &'static str> {
    if rebind && !is_vector(current) {
        return Err("Cannot assign a scalar value to a vector variable.");
    }
    if vector_all_nil(rhs) {
        return Err(
            "Some elements of the right hand side vector variable of optional values are undefined (nil)",
        );
    }
    if std::mem::discriminant(current) != std::mem::discriminant(rhs) {
        return match current {
            Value::Floats(_) => {
                Err("Left hand side is a float vector, while the right hand side is not.")
            }
            Value::Ints(_) => {
                Err("Left hand side is an int vector, while the right hand side is not.")
            }
            Value::Strings(_) => {
                Err("Left hand side is a string vector, while the right hand side is not.")
            }
            Value::Bools(_) => {
                Err("Left hand side is a bool vector, while the right hand side is not.")
            }
            _ => Err("Left hand side / right hand side vectors are not compatible."),
        };
    }
    Ok(rhs.clone())
}

fn vector_all_nil(value: &Value) -> bool {
    match value {
        Value::Floats(values) | Value::Percents(values) => {
            !values.is_empty() && values.iter().all(Option::is_none)
        }
        Value::Ints(values) => !values.is_empty() && values.iter().all(Option::is_none),
        Value::Bools(values) => !values.is_empty() && values.iter().all(Option::is_none),
        Value::FloatsOrPercents(values) => !values.is_empty() && values.iter().all(Option::is_none),
        _ => false,
    }
}

fn pad(body: &str, width: usize, zeros: bool) -> String {
    if body.len() >= width {
        return body.to_owned();
    }
    let pad_len = width - body.len();
    if !zeros {
        return format!("{}{body}", " ".repeat(pad_len));
    }
    if let Some(rest) = body.strip_prefix('-') {
        format!("-{}{rest}", "0".repeat(pad_len))
    } else {
        format!("{}{body}", "0".repeat(pad_len))
    }
}

fn format_fixed(value: f64, decimals: usize) -> String {
    if !value.is_finite() {
        return value.to_string();
    }
    // Fixed precision of the original value, including magnitudes where a
    // shortened scientific mantissa would drop digits such as `.375`.
    format!("{value:.decimals$}")
}

/// Backtracking and compiled-automaton bounds for placeholder regexes.
const REGEX_BACKTRACK_LIMIT: usize = 1_000_000;
const REGEX_SIZE_LIMIT: usize = 1 << 20;
/// Most bytes of element storage one `repeat(count, value)` may allocate.
const REPEAT_SIZE_LIMIT: usize = 64 << 20;

fn regex_match(text: &str, pattern: &str) -> Result<bool, String> {
    let regex = compile_regex(&format!(r"(?s:\A(?:{pattern})\z)")).or_else(|_| {
        // A trailing `(?x)` comment swallows the closing groups; a newline ends it.
        compile_regex(&format!("(?s:\\A(?:{pattern}\n)\\z)"))
    })?;
    regex
        .is_match(text)
        .map_err(|error| format!("Regular expression compilation failed: {error}"))
}

fn compile_regex(pattern: &str) -> Result<fancy_regex::Regex, String> {
    fancy_regex::RegexBuilder::new(pattern)
        .backtrack_limit(REGEX_BACKTRACK_LIMIT)
        .delegate_size_limit(REGEX_SIZE_LIMIT)
        .delegate_dfa_size_limit(REGEX_SIZE_LIMIT)
        .build()
        .map_err(|error| format!("Regular expression compilation failed: {error}"))
}
