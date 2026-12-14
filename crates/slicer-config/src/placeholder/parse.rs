//! Recursive-descent parser for the 2.9.7 placeholder grammar.

use super::ast::{Body, Chunk, Expr, ExprKind, Legacy, OneOfPat, Rhs, Span, Stmt, VarRef};
use super::{PlaceholderError, error_at};

const KEYWORDS: &[&str] = &[
    "and",
    "digits",
    "zdigits",
    "empty",
    "if",
    "int",
    "is_nil",
    "local",
    "else",
    "elsif",
    "endif",
    "false",
    "global",
    "interpolate_table",
    "min",
    "max",
    "random",
    "repeat",
    "round",
    "not",
    "one_of",
    "or",
    "size",
    "true",
];

/// Deepest expression tree or parser nesting a script may use.
///
/// The parser, the evaluator and `Drop` all recurse once per level, so an
/// unbounded depth could overflow the stack and abort the process. Real
/// templates stay far below this.
const MAX_DEPTH: usize = 128;

const TOO_DEEP: &str = "Expression is nested too deeply.";

struct Parser<'a> {
    src: &'a str,
    bytes: &'a [u8],
    i: usize,
    /// Active nested `parse_cond` / `parse_unary` / `parse_if` calls.
    nesting: usize,
}

pub(crate) fn parse_script(src: &str) -> Result<Vec<Chunk>, PlaceholderError> {
    let mut parser = Parser::new(src);
    let chunks = parser.parse_text_block()?;
    parser.skip()?;
    if !parser.eof() {
        return Err(parser.err("Unknown syntax error"));
    }
    Ok(chunks)
}

pub(crate) fn parse_boolean(src: &str) -> Result<Expr, PlaceholderError> {
    let mut parser = Parser::new(src);
    parser.skip()?;
    let expr = parser.parse_cond()?;
    parser.skip()?;
    if !parser.eof() {
        return Err(parser.err("Unknown syntax error"));
    }
    Ok(expr)
}

impl<'a> Parser<'a> {
    fn new(src: &'a str) -> Self {
        Self {
            src,
            bytes: src.as_bytes(),
            i: 0,
            nesting: 0,
        }
    }

    fn eof(&self) -> bool {
        self.i >= self.bytes.len()
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.i).copied()
    }

    fn err(&self, message: &str) -> PlaceholderError {
        error_at(self.src, self.i, message)
    }

    fn err_at(&self, at: usize, message: &str) -> PlaceholderError {
        error_at(self.src, at, message)
    }

    fn skip(&mut self) -> Result<(), PlaceholderError> {
        while let Some(byte) = self.peek() {
            if byte == b' ' || byte == b'\t' || byte == b'\n' || byte == b'\r' {
                self.i += 1;
                continue;
            }
            if byte >= 0x80 {
                return Err(self.err(
                    "Non-ASCII7 characters are only allowed inside text blocks and string literals, not inside code blocks.",
                ));
            }
            break;
        }
        Ok(())
    }

    fn eat(&mut self, byte: u8) -> bool {
        if self.peek() == Some(byte) {
            self.i += 1;
            true
        } else {
            false
        }
    }

    fn expect(&mut self, byte: u8, what: &str) -> Result<(), PlaceholderError> {
        self.skip()?;
        if self.eat(byte) {
            Ok(())
        } else {
            Err(self.err(what))
        }
    }

    fn starts_ident(byte: u8) -> bool {
        byte.is_ascii_alphabetic() || byte == b'_'
    }

    fn ident_char(byte: u8) -> bool {
        byte.is_ascii_alphanumeric() || byte == b'_'
    }

    fn peek_keyword(&self, kw: &str) -> bool {
        let end = self.i + kw.len();
        if end > self.bytes.len() || &self.bytes[self.i..end] != kw.as_bytes() {
            return false;
        }
        self.bytes
            .get(end)
            .is_none_or(|byte| !Self::ident_char(*byte))
    }

    fn eat_keyword(&mut self, kw: &str) -> bool {
        if self.peek_keyword(kw) {
            self.i += kw.len();
            true
        } else {
            false
        }
    }

    fn peek_stop(&self, stops: &[&str]) -> bool {
        stops.iter().any(|kw| self.peek_keyword(kw))
    }

    fn is_keyword(name: &str) -> bool {
        KEYWORDS.contains(&name)
    }

    fn parse_text_block(&mut self) -> Result<Vec<Chunk>, PlaceholderError> {
        let mut out = Vec::new();
        loop {
            if self.eof() {
                break;
            }
            match self.peek() {
                Some(b'{') => {
                    let mark = self.i;
                    self.i += 1;
                    self.skip()?;
                    if self.eat(b'}') {
                        // `{` `}` is an empty macro (`a{}b` -> `ab`). `{else}` still
                        // fails this check so it can close a conditional text block.
                        continue;
                    }
                    self.i = mark;
                    if !self.can_start_macro()? {
                        break;
                    }
                    self.i = mark + 1;
                    let stmts = self.parse_stmt_list(&[])?;
                    self.skip()?;
                    if !self.eat(b'}') {
                        return Err(self.err("Invalid macro."));
                    }
                    out.push(Chunk::Code(stmts));
                }
                Some(b'[') => out.push(self.parse_legacy()?),
                Some(_) => out.push(Chunk::Text(self.parse_raw_text())),
                None => break,
            }
        }
        Ok(out)
    }

    /// `{` opens a macro only when the next token can start a statement.
    ///
    /// `endif` / `else` / `elsif` do not, so `{endif}` stays available as the
    /// closer of an `if` text block.
    fn can_start_macro(&mut self) -> Result<bool, PlaceholderError> {
        let mark = self.i;
        self.i += 1;
        self.skip()?;
        let ok = match self.peek() {
            Some(b';' | b'(' | b'"' | b'+' | b'-' | b'!' | b'.') => true,
            Some(byte) if byte.is_ascii_digit() => true,
            Some(byte) if Self::starts_ident(byte) => {
                let word = self.peek_word();
                !matches!(
                    word.as_deref(),
                    Some("else" | "elsif" | "endif" | "and" | "or")
                )
            }
            _ => false,
        };
        self.i = mark;
        Ok(ok)
    }

    fn peek_word(&self) -> Option<String> {
        let start = self.i;
        if !self.peek().is_some_and(Self::starts_ident) {
            return None;
        }
        let mut end = start + 1;
        while self
            .bytes
            .get(end)
            .is_some_and(|byte| Self::ident_char(*byte))
        {
            end += 1;
        }
        Some(self.src[start..end].to_owned())
    }

    fn parse_raw_text(&mut self) -> String {
        let start = self.i;
        while let Some(byte) = self.peek() {
            if byte == b'{' || byte == b'[' {
                break;
            }
            self.i += 1;
        }
        self.src[start..self.i].to_owned()
    }

    fn parse_legacy(&mut self) -> Result<Chunk, PlaceholderError> {
        let start = self.i;
        self.i += 1;
        self.skip()?;
        let key = self.expect_ident("Expecting a legacy variable expansion format")?;
        self.skip()?;
        if self.eat(b']') {
            return Ok(Chunk::Legacy(Legacy::Key(key, Span::new(start, self.i))));
        }
        self.expect(b'[', "Expecting a legacy variable expansion format")?;
        self.skip()?;
        let index = self.expect_ident("Expecting an identifier.")?;
        self.skip()?;
        self.expect(b']', "Expecting a legacy variable expansion format")?;
        self.skip()?;
        self.expect(b']', "Expecting a legacy variable expansion format")?;
        Ok(Chunk::Legacy(Legacy::Indexed {
            key,
            index,
            span: Span::new(start, self.i),
        }))
    }

    fn expect_ident(&mut self, what: &str) -> Result<String, PlaceholderError> {
        self.skip()?;
        let Some(name) = self.raw_ident() else {
            return Err(self.err(what));
        };
        if Self::is_keyword(&name) {
            return Err(self.err(what));
        }
        Ok(name)
    }

    fn raw_ident(&mut self) -> Option<String> {
        let byte = self.peek()?;
        if !Self::starts_ident(byte) {
            return None;
        }
        let start = self.i;
        self.i += 1;
        while self.peek().is_some_and(Self::ident_char) {
            self.i += 1;
        }
        Some(self.src[start..self.i].to_owned())
    }

    fn parse_stmt_list(&mut self, stops: &[&str]) -> Result<Vec<Stmt>, PlaceholderError> {
        let mut out = Vec::new();
        loop {
            self.skip()?;
            if self.eof() || self.peek() == Some(b'}') || self.peek_stop(stops) {
                break;
            }
            if self.peek() == Some(b';') {
                while self.eat(b';') {}
                continue;
            }
            if self.eat_keyword("if") {
                out.push(self.parse_if()?);
                continue;
            }
            let stmt = self.parse_statement()?;
            self.skip()?;
            if self.peek() == Some(b';') {
                while self.eat(b';') {}
            } else if self.eof() || self.peek() == Some(b'}') || self.peek_stop(stops) {
                // A statement may end at `}`, `endif`, `else`, or `elsif`.
            } else {
                return Err(self.err("Expecting a semicolon."));
            }
            out.push(stmt);
        }
        Ok(out)
    }

    fn parse_statement(&mut self) -> Result<Stmt, PlaceholderError> {
        self.skip()?;
        if self.eat_keyword("local") {
            return self.parse_let(false);
        }
        if self.eat_keyword("global") {
            return self.parse_let(true);
        }
        let mark = self.i;
        if let Some(var) = self.try_var()? {
            self.skip()?;
            if self.eat(b'=') {
                let rhs = self.parse_rhs()?;
                return Ok(Stmt::Assign { var, rhs });
            }
            self.i = mark;
        }
        Ok(Stmt::Expr(self.parse_cond()?))
    }

    fn parse_let(&mut self, global: bool) -> Result<Stmt, PlaceholderError> {
        let start = self.i;
        let name = self.expect_ident("Expecting an identifier.")?;
        let span = Span::new(start, self.i);
        self.expect(b'=', "Expecting an expression.")?;
        let rhs = self.parse_rhs()?;
        Ok(Stmt::Let {
            global,
            name,
            span,
            rhs,
        })
    }

    fn parse_rhs(&mut self) -> Result<Rhs, PlaceholderError> {
        self.skip()?;
        if self.peek() == Some(b'(') {
            return Ok(Rhs::List(self.parse_list()?));
        }
        if self.eat_keyword("repeat") {
            self.expect(b'(', "Expecting an expression.")?;
            let count = self.parse_add()?;
            self.expect(b',', "Expecting an expression.")?;
            let value = self.parse_cond()?;
            self.expect(b')', "Expecting a closing brace or an optional parameter.")?;
            return Ok(Rhs::Repeat { count, value });
        }
        Ok(Rhs::Expr(self.parse_cond()?))
    }

    fn parse_list(&mut self) -> Result<Vec<Expr>, PlaceholderError> {
        self.expect(b'(', "Expecting an expression.")?;
        self.skip()?;
        if self.eat(b')') {
            return Ok(Vec::new());
        }
        let mut items = vec![self.parse_cond()?];
        loop {
            self.skip()?;
            if !self.eat(b',') {
                break;
            }
            items.push(self.parse_cond()?);
        }
        self.expect(b')', "Expecting an expression.")?;
        Ok(items)
    }

    fn parse_if(&mut self) -> Result<Stmt, PlaceholderError> {
        self.nested(Self::parse_if_inner)
    }

    fn parse_if_inner(&mut self) -> Result<Stmt, PlaceholderError> {
        let mut arms = Vec::new();
        let cond = self.parse_cond()?;
        arms.push((cond, self.parse_if_body(&["elsif", "else", "endif"])?));
        loop {
            self.skip()?;
            if !self.eat_keyword("elsif") {
                break;
            }
            let cond = self.parse_cond()?;
            arms.push((cond, self.parse_if_body(&["elsif", "else", "endif"])?));
        }
        self.skip()?;
        let else_body = if self.eat_keyword("else") {
            Some(self.parse_else_body()?)
        } else {
            None
        };
        self.skip()?;
        if !self.eat_keyword("endif") {
            return Err(self.err("Not an {if}{else}{endif} macro."));
        }
        Ok(Stmt::If { arms, else_body })
    }

    fn parse_if_body(&mut self, stops: &[&str]) -> Result<Body, PlaceholderError> {
        self.skip()?;
        if self.eat(b'}') {
            let chunks = self.parse_text_block()?;
            if !self.eat(b'{') {
                return Err(self.err("Not an {if}{else}{endif} macro."));
            }
            return Ok(Body::Chunks(chunks));
        }
        if self.eat_keyword("then") {
            return Ok(Body::Stmts(self.parse_stmt_list(stops)?));
        }
        Err(self.err("Not an {if}{else}{endif} macro."))
    }

    fn parse_else_body(&mut self) -> Result<Body, PlaceholderError> {
        self.skip()?;
        if self.eat(b'}') {
            let chunks = self.parse_text_block()?;
            if !self.eat(b'{') {
                return Err(self.err("Not an {if}{else}{endif} macro."));
            }
            return Ok(Body::Chunks(chunks));
        }
        Ok(Body::Stmts(self.parse_stmt_list(&["endif"])?))
    }

    fn try_var(&mut self) -> Result<Option<VarRef>, PlaceholderError> {
        self.skip()?;
        let start = self.i;
        let Some(name) = self.raw_ident() else {
            return Ok(None);
        };
        if Self::is_keyword(&name) {
            self.i = start;
            return Ok(None);
        }
        self.finish_var(name, start).map(Some)
    }

    fn finish_var(&mut self, name: String, start: usize) -> Result<VarRef, PlaceholderError> {
        self.skip()?;
        let index = if self.eat(b'[') {
            let index = self.parse_add()?;
            self.expect(b']', "Expecting an expression.")?;
            Some(Box::new(index))
        } else {
            None
        };
        Ok(VarRef {
            span: Span::new(start, self.i),
            name,
            index,
        })
    }

    fn expr(&self, start: usize, kind: ExprKind) -> Result<Expr, PlaceholderError> {
        let depth = Expr::depth_of(&kind);
        if depth > MAX_DEPTH {
            return Err(self.err_at(start, TOO_DEEP));
        }
        Ok(Expr {
            span: Span::new(start, self.i),
            kind,
            depth,
        })
    }

    /// Runs `f` one nesting level deeper, failing past [`MAX_DEPTH`].
    fn nested<T>(
        &mut self,
        f: impl FnOnce(&mut Self) -> Result<T, PlaceholderError>,
    ) -> Result<T, PlaceholderError> {
        if self.nesting >= MAX_DEPTH {
            return Err(self.err(TOO_DEEP));
        }
        self.nesting += 1;
        let result = f(self);
        self.nesting -= 1;
        result
    }

    fn parse_cond(&mut self) -> Result<Expr, PlaceholderError> {
        self.nested(Self::parse_cond_inner)
    }

    fn parse_cond_inner(&mut self) -> Result<Expr, PlaceholderError> {
        let start = self.i;
        let mut expr = self.parse_or()?;
        self.skip()?;
        if self.eat(b'?') {
            let then_branch = self.parse_cond()?;
            self.expect(b':', "Expecting a conditional expression.")?;
            let else_branch = self.parse_cond()?;
            expr = self.expr(
                start,
                ExprKind::Ternary {
                    cond: Box::new(expr),
                    then_branch: Box::new(then_branch),
                    else_branch: Box::new(else_branch),
                },
            )?;
        }
        Ok(expr)
    }

    fn parse_or(&mut self) -> Result<Expr, PlaceholderError> {
        let start = self.i;
        let mut expr = self.parse_and()?;
        loop {
            self.skip()?;
            if self.eat_keyword("or") || self.eat_op("||") {
                let rhs = self.parse_and()?;
                expr = self.expr(start, ExprKind::Or(Box::new(expr), Box::new(rhs)))?;
            } else {
                break;
            }
        }
        Ok(expr)
    }

    fn parse_and(&mut self) -> Result<Expr, PlaceholderError> {
        let start = self.i;
        let mut expr = self.parse_eq()?;
        loop {
            self.skip()?;
            if self.eat_keyword("and") || self.eat_op("&&") {
                let rhs = self.parse_eq()?;
                expr = self.expr(start, ExprKind::And(Box::new(expr), Box::new(rhs)))?;
            } else {
                break;
            }
        }
        Ok(expr)
    }

    fn eat_op(&mut self, op: &str) -> bool {
        let end = self.i + op.len();
        if end <= self.bytes.len() && &self.bytes[self.i..end] == op.as_bytes() {
            self.i = end;
            true
        } else {
            false
        }
    }

    fn parse_eq(&mut self) -> Result<Expr, PlaceholderError> {
        let start = self.i;
        let mut expr = self.parse_rel()?;
        loop {
            self.skip()?;
            let kind = if self.eat_op("==") {
                let rhs = self.parse_rel()?;
                ExprKind::Eq(Box::new(expr), Box::new(rhs))
            } else if self.eat_op("!=") || self.eat_op("<>") {
                let rhs = self.parse_rel()?;
                ExprKind::Ne(Box::new(expr), Box::new(rhs))
            } else if self.eat_op("=~") {
                let pattern = self.parse_regex()?;
                ExprKind::Match(Box::new(expr), pattern)
            } else if self.eat_op("!~") {
                let pattern = self.parse_regex()?;
                ExprKind::NotMatch(Box::new(expr), pattern)
            } else {
                break;
            };
            expr = self.expr(start, kind)?;
        }
        Ok(expr)
    }

    fn parse_rel(&mut self) -> Result<Expr, PlaceholderError> {
        let start = self.i;
        let mut expr = self.parse_add()?;
        loop {
            self.skip()?;
            let kind = if self.eat_op("<=") {
                let rhs = self.parse_add()?;
                ExprKind::Le(Box::new(expr), Box::new(rhs))
            } else if self.eat_op(">=") {
                let rhs = self.parse_add()?;
                ExprKind::Ge(Box::new(expr), Box::new(rhs))
            } else if self.peek() == Some(b'<') && self.bytes.get(self.i + 1) != Some(&b'>') {
                self.i += 1;
                let rhs = self.parse_add()?;
                ExprKind::Lt(Box::new(expr), Box::new(rhs))
            } else if self.eat(b'>') {
                let rhs = self.parse_add()?;
                ExprKind::Gt(Box::new(expr), Box::new(rhs))
            } else {
                break;
            };
            expr = self.expr(start, kind)?;
        }
        Ok(expr)
    }

    fn parse_add(&mut self) -> Result<Expr, PlaceholderError> {
        let start = self.i;
        let mut expr = self.parse_mul()?;
        loop {
            self.skip()?;
            if self.eat(b'+') {
                let rhs = self.parse_mul()?;
                expr = self.expr(start, ExprKind::Add(Box::new(expr), Box::new(rhs)))?;
            } else if self.eat(b'-') {
                let rhs = self.parse_mul()?;
                expr = self.expr(start, ExprKind::Sub(Box::new(expr), Box::new(rhs)))?;
            } else {
                break;
            }
        }
        Ok(expr)
    }

    fn parse_mul(&mut self) -> Result<Expr, PlaceholderError> {
        let start = self.i;
        let mut expr = self.parse_unary()?;
        loop {
            self.skip()?;
            if self.eat(b'*') {
                let rhs = self.parse_unary()?;
                expr = self.expr(start, ExprKind::Mul(Box::new(expr), Box::new(rhs)))?;
            } else if self.eat(b'/') {
                let rhs = self.parse_unary()?;
                expr = self.expr(start, ExprKind::Div(Box::new(expr), Box::new(rhs)))?;
            } else if self.eat(b'%') {
                let rhs = self.parse_unary()?;
                expr = self.expr(start, ExprKind::Rem(Box::new(expr), Box::new(rhs)))?;
            } else {
                break;
            }
        }
        Ok(expr)
    }

    fn parse_unary(&mut self) -> Result<Expr, PlaceholderError> {
        self.nested(Self::parse_unary_inner)
    }

    fn parse_unary_inner(&mut self) -> Result<Expr, PlaceholderError> {
        self.skip()?;
        let start = self.i;
        if let Some(var) = self.try_var()? {
            return self.expr(start, ExprKind::Var(var));
        }
        if self.eat(b'(') {
            let inner = self.parse_cond()?;
            self.expect(b')', "Expecting an expression.")?;
            return self.expr(start, inner.kind);
        }
        if self.eat(b'-') {
            let inner = self.parse_unary()?;
            return self.expr(start, ExprKind::Neg(Box::new(inner)));
        }
        if self.eat(b'+') {
            let inner = self.parse_unary()?;
            return self.expr(start, ExprKind::Plus(Box::new(inner)));
        }
        if self.eat(b'!') || self.eat_keyword("not") {
            let inner = self.parse_unary()?;
            return self.expr(start, ExprKind::Not(Box::new(inner)));
        }
        if self.eat_keyword("min") {
            let (left, right) = self.parse_two_args()?;
            return self.expr(start, ExprKind::Min(Box::new(left), Box::new(right)));
        }
        if self.eat_keyword("max") {
            let (left, right) = self.parse_two_args()?;
            return self.expr(start, ExprKind::Max(Box::new(left), Box::new(right)));
        }
        if self.eat_keyword("random") {
            let (left, right) = self.parse_two_args()?;
            return self.expr(start, ExprKind::Random(Box::new(left), Box::new(right)));
        }
        if self.eat_keyword("digits") {
            return self.parse_digits(start, false);
        }
        if self.eat_keyword("zdigits") {
            return self.parse_digits(start, true);
        }
        if self.eat_keyword("int") {
            let inner = self.parse_one_arg()?;
            return self.expr(start, ExprKind::IntCast(Box::new(inner)));
        }
        if self.eat_keyword("round") {
            let inner = self.parse_one_arg()?;
            return self.expr(start, ExprKind::Round(Box::new(inner)));
        }
        if self.eat_keyword("is_nil") {
            let var = self.parse_var_arg("is_nil")?;
            return self.expr(start, ExprKind::IsNil(var));
        }
        if self.eat_keyword("empty") {
            let var = self.parse_var_arg("empty")?;
            return self.expr(start, ExprKind::Empty(var));
        }
        if self.eat_keyword("size") {
            let var = self.parse_var_arg("size")?;
            return self.expr(start, ExprKind::Size(var));
        }
        if self.eat_keyword("one_of") {
            return self.parse_one_of(start);
        }
        if self.eat_keyword("interpolate_table") {
            return self.parse_interpolate(start);
        }
        if self.peek() == Some(b'"') {
            let text = self.parse_string()?;
            return self.expr(start, ExprKind::Str(text, start + 1));
        }
        if self.eat_keyword("true") {
            return self.expr(start, ExprKind::Bool(true));
        }
        if self.eat_keyword("false") {
            return self.expr(start, ExprKind::Bool(false));
        }
        if let Some(kind) = self.parse_number()? {
            return self.expr(start, kind);
        }
        Err(self.err("Expecting an expression."))
    }

    fn parse_two_args(&mut self) -> Result<(Expr, Expr), PlaceholderError> {
        self.expect(b'(', "Expecting an expression.")?;
        let left = self.parse_cond()?;
        self.expect(b',', "Expecting an expression.")?;
        let right = self.parse_cond()?;
        self.expect(b')', "Expecting an expression.")?;
        Ok((left, right))
    }

    fn parse_one_arg(&mut self) -> Result<Expr, PlaceholderError> {
        self.expect(b'(', "Expecting an expression.")?;
        let inner = self.parse_cond()?;
        self.expect(b')', "Expecting an expression.")?;
        Ok(inner)
    }

    fn parse_var_arg(&mut self, what: &str) -> Result<VarRef, PlaceholderError> {
        self.expect(b'(', "Expecting a variable reference.")?;
        self.skip()?;
        let start = self.i;
        let name = self.expect_ident("Expecting a variable reference.")?;
        let var = self.finish_var(name, start)?;
        self.expect(b')', &format!("Expecting a variable reference for {what}."))?;
        Ok(var)
    }

    fn parse_digits(&mut self, start: usize, zeros: bool) -> Result<Expr, PlaceholderError> {
        self.expect(b'(', "Expecting an expression.")?;
        let value = self.parse_cond()?;
        self.expect(b',', "Expecting an expression.")?;
        let width = self.parse_cond()?;
        self.skip()?;
        let decimals = if self.eat(b',') {
            Some(Box::new(self.parse_cond()?))
        } else {
            None
        };
        self.expect(b')', "Expecting a closing brace or an optional parameter.")?;
        self.expr(
            start,
            ExprKind::Digits {
                value: Box::new(value),
                width: Box::new(width),
                decimals,
                zeros,
            },
        )
    }

    fn parse_one_of(&mut self, start: usize) -> Result<Expr, PlaceholderError> {
        self.expect(b'(', "Expecting an expression.")?;
        let value = self.parse_unary()?;
        let mut patterns = Vec::new();
        self.skip()?;
        if self.eat(b',') {
            loop {
                self.skip()?;
                if self.peek() == Some(b')') {
                    break;
                }
                if self.peek() == Some(b'/') {
                    let lit_start = self.i;
                    let pattern = self.parse_regex()?;
                    patterns.push(OneOfPat::RegexLit(pattern, Span::new(lit_start, self.i)));
                } else if self.eat(b'~') {
                    patterns.push(OneOfPat::RegexExpr(self.parse_unary()?));
                } else {
                    patterns.push(OneOfPat::Text(self.parse_unary()?));
                }
                self.skip()?;
                if !self.eat(b',') && self.peek() != Some(b')') && self.peek() != Some(b'/') {
                    // A comma between patterns is optional, matching the Qi `>> -lit(',')` loop.
                    if self.peek().is_some_and(|byte| byte != b')') {
                        // Keep looping; the next pattern parser will fail if this was junk.
                    }
                }
                if self.peek() == Some(b')') {
                    break;
                }
                if self.eof() {
                    break;
                }
            }
        }
        self.expect(
            b')',
            "Expecting a list of string patterns (simple text or rexep)",
        )?;
        self.expr(
            start,
            ExprKind::OneOf {
                value: Box::new(value),
                patterns,
            },
        )
    }

    fn parse_interpolate(&mut self, start: usize) -> Result<Expr, PlaceholderError> {
        self.expect(b'(', "Expecting an expression.")?;
        let x = self.parse_unary()?;
        self.expect(b',', "Expecting an expression.")?;
        let mut points = Vec::new();
        loop {
            self.skip()?;
            if self.peek() != Some(b'(') {
                break;
            }
            self.i += 1;
            let px = self.parse_unary()?;
            self.expect(b',', "Expecting an expression.")?;
            let py = self.parse_unary()?;
            self.expect(b')', "Expecting an expression.")?;
            points.push((px, py));
            self.skip()?;
            let _ = self.eat(b',');
        }
        self.expect(b')', "Expecting an expression.")?;
        self.expr(
            start,
            ExprKind::Interpolate {
                x: Box::new(x),
                points,
            },
        )
    }

    fn parse_regex(&mut self) -> Result<String, PlaceholderError> {
        self.skip()?;
        if !self.eat(b'/') {
            return Err(self.err("Expecting a regular expression."));
        }
        let start = self.i;
        while let Some(byte) = self.peek() {
            if byte == b'\\' {
                self.i += 1;
                if self.eof() {
                    return Err(self.err("Expecting a regular expression."));
                }
                self.i += 1;
                continue;
            }
            if byte == b'/' {
                let pattern = self.src[start..self.i].to_owned();
                self.i += 1;
                return Ok(pattern);
            }
            if byte >= 0x80 {
                self.i += utf8_len(byte);
            } else {
                self.i += 1;
            }
        }
        Err(self.err("Expecting a regular expression."))
    }

    /// Scans a string literal, keeping the raw bytes between the quotes.
    ///
    /// Escape validation happens at evaluation, so an invalid escape in a
    /// skipped branch does not fail the whole script, matching
    /// `FactorActions::string_`.
    fn parse_string(&mut self) -> Result<String, PlaceholderError> {
        self.i += 1;
        let start = self.i;
        while let Some(byte) = self.peek() {
            if byte == b'"' {
                let raw = self.src[start..self.i].to_owned();
                self.i += 1;
                return Ok(raw);
            }
            if byte == b'\\' {
                self.i += 1;
                let Some(escaped) = self.peek() else {
                    return Err(self.err_at(self.i - 1, "Invalid escape sequence"));
                };
                // Skip one whole character; its validity is checked at evaluation.
                let end = self.i + utf8_len(escaped);
                if end > self.bytes.len() {
                    return Err(self.err("Invalid utf8 sequence"));
                }
                self.i = end;
                continue;
            }
            if byte >= 0x80 {
                let len = utf8_len(byte);
                let end = self.i + len;
                if end > self.bytes.len() {
                    return Err(self.err("Invalid utf8 sequence"));
                }
                self.i = end;
            } else {
                self.i += 1;
            }
        }
        Err(self.err("Expecting an expression."))
    }

    fn parse_number(&mut self) -> Result<Option<ExprKind>, PlaceholderError> {
        let byte = self.peek();
        if !byte.is_some_and(|byte| byte.is_ascii_digit() || byte == b'.') {
            return Ok(None);
        }
        let start = self.i;
        let mut saw_digit = false;
        let mut saw_dot = false;
        let mut saw_exp = false;
        if self.peek() == Some(b'.') {
            saw_dot = true;
            self.i += 1;
        }
        while self.peek().is_some_and(|byte| byte.is_ascii_digit()) {
            saw_digit = true;
            self.i += 1;
        }
        if !saw_dot && self.peek() == Some(b'.') {
            saw_dot = true;
            self.i += 1;
            while self.peek().is_some_and(|byte| byte.is_ascii_digit()) {
                saw_digit = true;
                self.i += 1;
            }
        }
        if self.peek().is_some_and(|byte| byte == b'e' || byte == b'E') {
            let mark = self.i;
            self.i += 1;
            if self.peek().is_some_and(|byte| byte == b'+' || byte == b'-') {
                self.i += 1;
            }
            let exp_digits = self.i;
            while self.peek().is_some_and(|byte| byte.is_ascii_digit()) {
                self.i += 1;
            }
            if self.i == exp_digits {
                self.i = mark;
            } else {
                saw_exp = true;
            }
        }
        if !saw_digit {
            self.i = start;
            return Ok(None);
        }
        let text = &self.src[start..self.i];
        if saw_dot || saw_exp {
            let normalized = if text.ends_with('.') {
                format!("{text}0")
            } else {
                text.to_owned()
            };
            let value = normalized
                .parse::<f64>()
                .map_err(|_| self.err_at(start, "Expecting an expression."))?;
            Ok(Some(ExprKind::Float(value)))
        } else {
            let value = text
                .parse::<i32>()
                .map_err(|_| self.err_at(start, "Expecting an expression."))?;
            Ok(Some(ExprKind::Int(value)))
        }
    }
}

fn utf8_len(byte: u8) -> usize {
    if byte & 0x80 == 0 {
        1
    } else if byte & 0xE0 == 0xC0 {
        2
    } else if byte & 0xF0 == 0xE0 {
        3
    } else {
        4
    }
}
