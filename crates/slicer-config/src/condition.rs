//! Compatibility condition expressions (`compatible_printers_condition`).

use crate::schema;

use crate::value::Value;

/// A scalar value inside a condition expression.
#[derive(Debug, Clone, PartialEq)]
enum Elem {
    Bool(bool),
    Number(f64),
    Text(String),
    Vector(Vec<Elem>),
    Nil,
}

impl From<&Value> for Elem {
    fn from(value: &Value) -> Self {
        match value {
            Value::Float(value) | Value::Percent(value) => value.map_or(Self::Nil, Self::Number),
            Value::Floats(values) => Self::Vector(
                values
                    .iter()
                    .map(|value| value.map_or(Self::Nil, Self::Number))
                    .collect(),
            ),
            Value::Int(value) => value.map_or(Self::Nil, |value| Self::Number(f64::from(value))),
            Value::Ints(values) => Self::Vector(
                values
                    .iter()
                    .map(|value| value.map_or(Self::Nil, |value| Self::Number(f64::from(value))))
                    .collect(),
            ),
            Value::String(value) | Value::Enum(value) | Value::Raw(value) => {
                Self::Text(value.clone())
            }
            Value::Strings(values) | Value::Enums(values) => {
                Self::Vector(values.iter().cloned().map(Self::Text).collect())
            }
            Value::Percents(values) => Self::Vector(
                values
                    .iter()
                    .map(|value| value.map_or(Self::Nil, Self::Number))
                    .collect(),
            ),
            Value::FloatOrPercent(value) => {
                value.map_or(Self::Nil, |value| Self::Number(value.value))
            }
            Value::FloatsOrPercents(values) => Self::Vector(
                values
                    .iter()
                    .map(|value| value.map_or(Self::Nil, |value| Self::Number(value.value)))
                    .collect(),
            ),
            Value::Point(point) => {
                Self::Vector(vec![Self::Number(point[0]), Self::Number(point[1])])
            }
            Value::Points(points) => Self::Vector(
                points
                    .iter()
                    .flat_map(|point| [Self::Number(point[0]), Self::Number(point[1])])
                    .collect(),
            ),
            Value::Point3(point) => {
                Self::Vector(point.iter().map(|value| Self::Number(*value)).collect())
            }
            Value::Bool(value) => Self::Bool(*value),
            Value::Bools(values) => Self::Vector(
                values
                    .iter()
                    .map(|value| value.map_or(Self::Nil, Self::Bool))
                    .collect(),
            ),
        }
    }
}

/// A parsed condition expression.
#[derive(Debug, Clone)]
enum Node {
    Bool(bool),
    Number(f64),
    Text(String),
    Regex(String),
    Var(String),
    Index(Box<Self>, Box<Self>),
    Not(Box<Self>),
    And(Box<Self>, Box<Self>),
    Or(Box<Self>, Box<Self>),
    Compare(Box<Self>, CompareOp, Box<Self>),
}

#[derive(Debug, Clone, Copy)]
enum CompareOp {
    Equal,
    NotEqual,
    Less,
    LessEqual,
    Greater,
    GreaterEqual,
    Match,
    NotMatch,
}

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Bool(bool),
    Number(f64),
    Text(String),
    Regex(String),
    Ident(String),
    LParen,
    RParen,
    LBracket,
    RBracket,
    Equal,
    NotEqual,
    Less,
    LessEqual,
    Greater,
    GreaterEqual,
    Match,
    NotMatch,
    And,
    Or,
    Not,
}

#[allow(clippy::too_many_lines)]
fn tokenize(text: &str) -> Result<Vec<Token>, ConditionError> {
    let chars: Vec<char> = text.chars().collect();
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if ch.is_whitespace() {
            i += 1;
            continue;
        }
        match ch {
            '(' => {
                tokens.push(Token::LParen);
                i += 1;
            }
            ')' => {
                tokens.push(Token::RParen);
                i += 1;
            }
            '[' => {
                tokens.push(Token::LBracket);
                i += 1;
            }
            ']' => {
                tokens.push(Token::RBracket);
                i += 1;
            }
            '=' => {
                if chars.get(i + 1) == Some(&'=') {
                    tokens.push(Token::Equal);
                    i += 2;
                } else if chars.get(i + 1) == Some(&'~') {
                    tokens.push(Token::Match);
                    i += 2;
                    let (token, next) = regex_literal(&chars, i)?;
                    tokens.push(token);
                    i = next;
                } else {
                    return Err(ConditionError::Syntax("unexpected '='".to_owned()));
                }
            }
            '!' => {
                if chars.get(i + 1) == Some(&'=') {
                    tokens.push(Token::NotEqual);
                    i += 2;
                } else if chars.get(i + 1) == Some(&'~') {
                    tokens.push(Token::NotMatch);
                    i += 2;
                    let (token, next) = regex_literal(&chars, i)?;
                    tokens.push(token);
                    i = next;
                } else {
                    tokens.push(Token::Not);
                    i += 1;
                }
            }
            '<' => {
                if chars.get(i + 1) == Some(&'=') {
                    tokens.push(Token::LessEqual);
                    i += 2;
                } else {
                    tokens.push(Token::Less);
                    i += 1;
                }
            }
            '>' => {
                if chars.get(i + 1) == Some(&'=') {
                    tokens.push(Token::GreaterEqual);
                    i += 2;
                } else {
                    tokens.push(Token::Greater);
                    i += 1;
                }
            }
            '&' if chars.get(i + 1) == Some(&'&') => {
                tokens.push(Token::And);
                i += 2;
            }
            '|' if chars.get(i + 1) == Some(&'|') => {
                tokens.push(Token::Or);
                i += 2;
            }
            '"' => {
                let mut value = String::new();
                i += 1;
                while i < chars.len() && chars[i] != '"' {
                    if chars[i] == '\\' && i + 1 < chars.len() {
                        i += 1;
                        value.push(chars[i]);
                    } else {
                        value.push(chars[i]);
                    }
                    i += 1;
                }
                if i == chars.len() {
                    return Err(ConditionError::Syntax("unterminated string".to_owned()));
                }
                i += 1;
                tokens.push(Token::Text(value));
            }
            ch if ch.is_ascii_digit()
                || (ch == '.' && chars.get(i + 1).is_some_and(char::is_ascii_digit))
                || (matches!(ch, '+' | '-')
                    && chars
                        .get(i + 1)
                        .is_some_and(|next| next.is_ascii_digit() || *next == '.')) =>
            {
                let start = i;
                if matches!(ch, '+' | '-') {
                    i += 1;
                }
                while i < chars.len()
                    && (chars[i].is_ascii_digit()
                        || chars[i] == '.'
                        || chars[i] == 'e'
                        || chars[i] == 'E'
                        || chars[i] == '+'
                        || chars[i] == '-')
                {
                    if (chars[i] == '+' || chars[i] == '-')
                        && !matches!(chars.get(i - 1), Some('e' | 'E'))
                    {
                        break;
                    }
                    i += 1;
                }
                let number: f64 = chars[start..i]
                    .iter()
                    .collect::<String>()
                    .parse()
                    .map_err(|_| ConditionError::Syntax("bad number".to_owned()))?;
                tokens.push(Token::Number(number));
            }
            ch if ch.is_ascii_alphabetic() || ch == '_' => {
                let start = i;
                while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                    i += 1;
                }
                let word: String = chars[start..i].iter().collect();
                tokens.push(match word.as_str() {
                    "and" => Token::And,
                    "or" => Token::Or,
                    "not" => Token::Not,
                    "true" => Token::Bool(true),
                    "false" => Token::Bool(false),
                    _ => Token::Ident(word),
                });
            }
            ch => {
                return Err(ConditionError::Syntax(format!("unexpected {ch:?}")));
            }
        }
    }
    Ok(tokens)
}

fn regex_literal(chars: &[char], mut i: usize) -> Result<(Token, usize), ConditionError> {
    while chars.get(i).is_some_and(|ch| ch.is_whitespace()) {
        i += 1;
    }
    if chars.get(i) != Some(&'/') {
        return Err(ConditionError::Syntax("expected /regex/".to_owned()));
    }
    i += 1;
    let mut pattern = String::new();
    while i < chars.len() && chars[i] != '/' {
        if chars[i] == '\\' && i + 1 < chars.len() {
            i += 1;
            if chars[i] != '/' {
                pattern.push('\\');
            }
        }
        pattern.push(chars[i]);
        i += 1;
    }
    if i == chars.len() {
        return Err(ConditionError::Syntax("unterminated regex".to_owned()));
    }
    Ok((Token::Regex(pattern), i + 1))
}

struct Parser {
    tokens: Vec<Token>,
    position: usize,
}

impl Parser {
    fn parse(tokens: Vec<Token>) -> Result<Node, ConditionError> {
        let mut parser = Self {
            tokens,
            position: 0,
        };
        let node = parser.parse_or()?;
        if parser.position != parser.tokens.len() {
            return Err(ConditionError::Syntax("trailing tokens".to_owned()));
        }
        Ok(node)
    }

    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.position)
    }

    fn eat(&mut self, token: &Token) -> bool {
        if self.peek() == Some(token) {
            self.position += 1;
            true
        } else {
            false
        }
    }

    fn parse_or(&mut self) -> Result<Node, ConditionError> {
        let mut left = self.parse_and()?;
        while self.eat(&Token::Or) {
            let right = self.parse_and()?;
            left = Node::Or(Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn parse_and(&mut self) -> Result<Node, ConditionError> {
        let mut left = self.parse_not()?;
        while self.eat(&Token::And) {
            let right = self.parse_not()?;
            left = Node::And(Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn parse_not(&mut self) -> Result<Node, ConditionError> {
        if self.eat(&Token::Not) {
            let node = self.parse_not()?;
            Ok(Node::Not(Box::new(node)))
        } else {
            self.parse_comparison()
        }
    }

    fn parse_comparison(&mut self) -> Result<Node, ConditionError> {
        let left = self.parse_primary()?;
        let op = match self.peek() {
            Some(Token::Equal) => CompareOp::Equal,
            Some(Token::NotEqual) => CompareOp::NotEqual,
            Some(Token::Less) => CompareOp::Less,
            Some(Token::LessEqual) => CompareOp::LessEqual,
            Some(Token::Greater) => CompareOp::Greater,
            Some(Token::GreaterEqual) => CompareOp::GreaterEqual,
            Some(Token::Match) => CompareOp::Match,
            Some(Token::NotMatch) => CompareOp::NotMatch,
            _ => return Ok(left),
        };
        self.position += 1;
        let right = self.parse_primary()?;
        Ok(Node::Compare(Box::new(left), op, Box::new(right)))
    }

    fn parse_primary(&mut self) -> Result<Node, ConditionError> {
        let token = self
            .peek()
            .cloned()
            .ok_or_else(|| ConditionError::Syntax("unexpected end".to_owned()))?;
        self.position += 1;
        let mut node = match token {
            Token::Bool(value) => Node::Bool(value),
            Token::Number(value) => Node::Number(value),
            Token::Text(value) => Node::Text(value),
            Token::Regex(value) => Node::Regex(value),
            Token::Ident(name) => Node::Var(name),
            Token::LParen => {
                let node = self.parse_or()?;
                if !self.eat(&Token::RParen) {
                    return Err(ConditionError::Syntax("expected ')'".to_owned()));
                }
                return Ok(node);
            }
            token => {
                return Err(ConditionError::Syntax(format!("unexpected {token:?}")));
            }
        };
        if self.eat(&Token::LBracket) {
            let index = self.parse_or()?;
            if !self.eat(&Token::RBracket) {
                return Err(ConditionError::Syntax("expected ']'".to_owned()));
            }
            node = Node::Index(Box::new(node), Box::new(index));
        }
        Ok(node)
    }
}

/// Evaluates a boolean condition expression.
///
/// # Errors
///
/// Returns [`ConditionError`] for syntax errors, unknown options and type
/// mismatches.
pub fn evaluate(
    text: &str,
    lookup: &dyn Fn(&str) -> Option<Value>,
) -> Result<bool, ConditionError> {
    let node = Parser::parse(tokenize(text)?)?;
    eval_bool(&node, lookup)
}

/// Evaluates a condition against a flat preset configuration.
///
/// Values are parsed with the 2.9.7 option schema. Unknown keys are strings.
///
/// # Errors
///
/// Returns [`ConditionError`] for syntax errors, unknown options and type
/// mismatches.
pub fn evaluate_config(
    text: &str,
    values: &std::collections::BTreeMap<String, String>,
) -> Result<bool, ConditionError> {
    evaluate(text, &|key| {
        if key == "num_extruders" {
            let raw = values.get("nozzle_diameter")?;
            let def = schema().get("nozzle_diameter")?;
            let Value::Floats(nozzles) = crate::value::parse(def, raw).ok()? else {
                return None;
            };
            return i32::try_from(nozzles.len())
                .ok()
                .map(|count| Value::Int(Some(count)));
        }
        let raw = values.get(key)?;
        if let Some(def) = schema().get(key) {
            crate::value::parse(def, raw).ok()
        } else {
            Some(Value::String(raw.clone()))
        }
    })
}

fn eval_bool(node: &Node, lookup: &dyn Fn(&str) -> Option<Value>) -> Result<bool, ConditionError> {
    match node {
        Node::Bool(value) => Ok(*value),
        Node::Not(operand) => Ok(!eval_bool(operand, lookup)?),
        Node::And(left, right) => Ok(eval_bool(left, lookup)? && eval_bool(right, lookup)?),
        Node::Or(left, right) => Ok(eval_bool(left, lookup)? || eval_bool(right, lookup)?),
        Node::Compare(left, op, right) => {
            let left = eval_scalar(left, lookup)?;
            let right = eval_scalar(right, lookup)?;
            compare(&left, *op, &right)
        }
        Node::Var(name) => match lookup(name) {
            Some(Value::Bool(value)) => Ok(value),
            Some(_) => Err(ConditionError::Type(format!("{name:?} is not boolean"))),
            None => Err(ConditionError::UnknownOption(name.clone())),
        },
        _ => match eval_scalar(node, lookup)? {
            Elem::Bool(value) => Ok(value),
            Elem::Number(value) => Ok(value != 0.0),
            _ => Err(ConditionError::Type("expression is not boolean".to_owned())),
        },
    }
}

fn eval_scalar(
    node: &Node,
    lookup: &dyn Fn(&str) -> Option<Value>,
) -> Result<Elem, ConditionError> {
    match node {
        Node::Bool(value) => Ok(Elem::Bool(*value)),
        Node::Number(value) => Ok(Elem::Number(*value)),
        Node::Text(value) | Node::Regex(value) => Ok(Elem::Text(value.clone())),
        Node::Var(name) => match lookup(name) {
            Some(value) => Ok(Elem::from(&value)),
            None => Err(ConditionError::UnknownOption(name.clone())),
        },
        Node::Index(value, index) => {
            let Elem::Vector(items) = eval_scalar(value, lookup)? else {
                return Err(ConditionError::Type("index of a scalar".to_owned()));
            };
            let Elem::Number(index) = eval_scalar(index, lookup)? else {
                return Err(ConditionError::Type("non-numeric index".to_owned()));
            };
            if index < 0.0 || index.fract() != 0.0 {
                return Err(ConditionError::Type("index out of range".to_owned()));
            }
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let index = index as usize;
            // `vector_element_to_expr` reads element zero for an out-of-range
            // index.
            items
                .get(index)
                .or_else(|| items.first())
                .cloned()
                .ok_or_else(|| ConditionError::Type("index of an empty vector".to_owned()))
        }
        _ => Err(ConditionError::Type("not a scalar".to_owned())),
    }
}

fn compare(left: &Elem, op: CompareOp, right: &Elem) -> Result<bool, ConditionError> {
    match op {
        CompareOp::Match | CompareOp::NotMatch => {
            let Elem::Text(value) = left else {
                return Err(ConditionError::Type("regex of a non-string".to_owned()));
            };
            let Elem::Text(pattern) = right else {
                return Err(ConditionError::Type(
                    "regex pattern is not a string".to_owned(),
                ));
            };
            // `boost::regex_match` anchors both ends and its `.` matches a newline.
            let regex = regex::Regex::new(&format!(r"(?s:\A(?:{pattern})\z)"))
                .or_else(|_| {
                    // A trailing `(?x)` comment swallows the closing groups; a
                    // newline ends the comment and extended mode ignores it.
                    regex::Regex::new(&format!("(?s:\\A(?:{pattern}\n)\\z)"))
                })
                .map_err(|error| ConditionError::Syntax(error.to_string()))?;
            let matched = regex.is_match(value);
            Ok(if matches!(op, CompareOp::Match) {
                matched
            } else {
                !matched
            })
        }
        _ => {
            let result = match (left, right) {
                (Elem::Number(left), Elem::Number(right)) => left.partial_cmp(right),
                (Elem::Text(left), Elem::Text(right)) => Some(left.cmp(right)),
                (Elem::Bool(left), Elem::Bool(right)) => Some(left.cmp(right)),
                _ => return Err(ConditionError::Type("incomparable values".to_owned())),
            };
            let Some(order) = result else {
                return Ok(false);
            };
            Ok(match op {
                CompareOp::Equal => order.is_eq(),
                CompareOp::NotEqual => !order.is_eq(),
                CompareOp::Less => order.is_lt(),
                CompareOp::LessEqual => order.is_le(),
                CompareOp::Greater => order.is_gt(),
                CompareOp::GreaterEqual => order.is_ge(),
                CompareOp::Match | CompareOp::NotMatch => unreachable!(),
            })
        }
    }
}

/// Why a condition could not be evaluated.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ConditionError {
    #[error("syntax: {0}")]
    Syntax(String),
    #[error("unknown option {0:?}")]
    UnknownOption(String),
    #[error("type: {0}")]
    Type(String),
}
