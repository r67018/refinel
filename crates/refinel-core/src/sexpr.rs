use crate::span::{LineCol, Span, span_to_line_col};
use thiserror::Error;

#[derive(Debug, Clone, PartialEq)]
pub struct SExpr {
    pub kind: SExprKind,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum SExprKind {
    List(Vec<SExpr>),
    Vector(Vec<SExpr>),
    Symbol(String),
    Keyword(String),
    Str(String),
    Int(i64),
    Float(f64),
    Bool(bool),
}

impl SExpr {
    pub fn as_list(&self) -> Option<&[SExpr]> {
        match &self.kind {
            SExprKind::List(items) => Some(items),
            _ => None,
        }
    }

    pub fn as_vector(&self) -> Option<&[SExpr]> {
        match &self.kind {
            SExprKind::Vector(items) => Some(items),
            _ => None,
        }
    }

    pub fn as_symbol(&self) -> Option<&str> {
        match &self.kind {
            SExprKind::Symbol(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_keyword(&self) -> Option<&str> {
        match &self.kind {
            SExprKind::Keyword(k) => Some(k),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match &self.kind {
            SExprKind::Str(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self.kind {
            SExprKind::Int(i) => Some(i as f64),
            SExprKind::Float(f) => Some(f),
            _ => None,
        }
    }
}

#[derive(Debug, Error, Clone, PartialEq, Eq)]
#[error("{message} at {loc:?}")]
pub struct SExprParseError {
    pub message: String,
    pub span: Span,
    pub loc: LineCol,
}

impl SExprParseError {
    fn new(source: &str, message: impl Into<String>, span: Span) -> Self {
        let loc = span_to_line_col(source, span.start);
        Self {
            message: message.into(),
            span,
            loc,
        }
    }
}

#[derive(Debug, Clone)]
enum TokenKind {
    LParen,
    RParen,
    LBracket,
    RBracket,
    Str(String),
    Keyword(String),
    Symbol(String),
    Int(i64),
    Float(f64),
    Bool(bool),
}

#[derive(Debug, Clone)]
struct Token {
    kind: TokenKind,
    span: Span,
}

pub fn parse_sexpr(source: &str) -> Result<SExpr, SExprParseError> {
    let mut exprs = parse_sexprs(source)?;
    if exprs.is_empty() {
        return Err(SExprParseError::new(
            source,
            "empty input: expected an S-expression",
            Span::new(0, 0),
        ));
    }
    if exprs.len() > 1 {
        return Err(SExprParseError::new(
            source,
            "unexpected trailing S-expression",
            exprs[1].span,
        ));
    }
    Ok(exprs.remove(0))
}

pub fn parse_sexprs(source: &str) -> Result<Vec<SExpr>, SExprParseError> {
    let tokens = tokenize(source)?;
    let mut pos = 0;
    let mut out = Vec::new();
    while pos < tokens.len() {
        out.push(parse_one(source, &tokens, &mut pos)?);
    }
    Ok(out)
}

fn parse_one(source: &str, tokens: &[Token], pos: &mut usize) -> Result<SExpr, SExprParseError> {
    let tok = tokens.get(*pos).ok_or_else(|| {
        SExprParseError::new(
            source,
            "unexpected end of input",
            Span::new(source.len(), source.len()),
        )
    })?;
    *pos += 1;

    match &tok.kind {
        TokenKind::LParen => {
            let start = tok.span.start;
            let mut items = Vec::new();
            loop {
                let next = tokens.get(*pos).ok_or_else(|| {
                    SExprParseError::new(
                        source,
                        "unclosed '('; add a matching ')' before the end of the source",
                        Span::new(start, source.len()),
                    )
                })?;
                if matches!(next.kind, TokenKind::RParen) {
                    let end = next.span.end;
                    *pos += 1;
                    return Ok(SExpr {
                        kind: SExprKind::List(items),
                        span: Span::new(start, end),
                    });
                }
                if matches!(next.kind, TokenKind::RBracket) {
                    return Err(SExprParseError::new(
                        source,
                        "unexpected ']' inside '(' list",
                        next.span,
                    ));
                }
                items.push(parse_one(source, tokens, pos)?);
            }
        }
        TokenKind::LBracket => {
            let start = tok.span.start;
            let mut items = Vec::new();
            loop {
                let next = tokens.get(*pos).ok_or_else(|| {
                    SExprParseError::new(
                        source,
                        "unclosed '['; add a matching ']' before the end of the source",
                        Span::new(start, source.len()),
                    )
                })?;
                if matches!(next.kind, TokenKind::RBracket) {
                    let end = next.span.end;
                    *pos += 1;
                    return Ok(SExpr {
                        kind: SExprKind::Vector(items),
                        span: Span::new(start, end),
                    });
                }
                if matches!(next.kind, TokenKind::RParen) {
                    return Err(SExprParseError::new(
                        source,
                        "unexpected ')' inside '[' vector",
                        next.span,
                    ));
                }
                items.push(parse_one(source, tokens, pos)?);
            }
        }
        TokenKind::RParen => Err(SExprParseError::new(source, "unexpected ')'", tok.span)),
        TokenKind::RBracket => Err(SExprParseError::new(source, "unexpected ']'", tok.span)),
        TokenKind::Str(s) => Ok(SExpr {
            kind: SExprKind::Str(s.clone()),
            span: tok.span,
        }),
        TokenKind::Keyword(k) => Ok(SExpr {
            kind: SExprKind::Keyword(k.clone()),
            span: tok.span,
        }),
        TokenKind::Symbol(s) => Ok(SExpr {
            kind: SExprKind::Symbol(s.clone()),
            span: tok.span,
        }),
        TokenKind::Int(i) => Ok(SExpr {
            kind: SExprKind::Int(*i),
            span: tok.span,
        }),
        TokenKind::Float(f) => Ok(SExpr {
            kind: SExprKind::Float(*f),
            span: tok.span,
        }),
        TokenKind::Bool(b) => Ok(SExpr {
            kind: SExprKind::Bool(*b),
            span: tok.span,
        }),
    }
}

fn tokenize(source: &str) -> Result<Vec<Token>, SExprParseError> {
    let bytes = source.as_bytes();
    let mut i = 0;
    let mut tokens = Vec::new();

    while i < bytes.len() {
        let ch = source[i..].chars().next().unwrap();
        if ch.is_whitespace() || ch == ',' {
            i += ch.len_utf8();
            continue;
        }
        if ch == ';' {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        match ch {
            '(' => {
                tokens.push(Token {
                    kind: TokenKind::LParen,
                    span: Span::new(i, i + 1),
                });
                i += 1;
            }
            ')' => {
                tokens.push(Token {
                    kind: TokenKind::RParen,
                    span: Span::new(i, i + 1),
                });
                i += 1;
            }
            '[' => {
                tokens.push(Token {
                    kind: TokenKind::LBracket,
                    span: Span::new(i, i + 1),
                });
                i += 1;
            }
            ']' => {
                tokens.push(Token {
                    kind: TokenKind::RBracket,
                    span: Span::new(i, i + 1),
                });
                i += 1;
            }
            '"' => {
                let start = i;
                i += 1;
                let mut val = String::new();
                let mut closed = false;
                while i < bytes.len() {
                    let c = source[i..].chars().next().unwrap();
                    i += c.len_utf8();
                    if c == '"' {
                        closed = true;
                        break;
                    }
                    if c == '\\' {
                        if i >= bytes.len() {
                            return Err(SExprParseError::new(
                                source,
                                "unterminated escape sequence in string",
                                Span::new(start, i),
                            ));
                        }
                        let esc = source[i..].chars().next().unwrap();
                        i += esc.len_utf8();
                        match esc {
                            '"' => val.push('"'),
                            '\\' => val.push('\\'),
                            'n' => val.push('\n'),
                            'r' => val.push('\r'),
                            't' => val.push('\t'),
                            other => {
                                return Err(SExprParseError::new(
                                    source,
                                    format!("unsupported escape '\\{other}'"),
                                    Span::new(i - esc.len_utf8() - 1, i),
                                ));
                            }
                        }
                    } else {
                        val.push(c);
                    }
                }
                if !closed {
                    return Err(SExprParseError::new(
                        source,
                        "unterminated string literal",
                        Span::new(start, i),
                    ));
                }
                tokens.push(Token {
                    kind: TokenKind::Str(val),
                    span: Span::new(start, i),
                });
            }
            ':' => {
                let start = i;
                i += 1;
                let kw_start = i;
                while i < bytes.len() {
                    let c = source[i..].chars().next().unwrap();
                    if is_delimiter(c) {
                        break;
                    }
                    i += c.len_utf8();
                }
                if i == kw_start {
                    return Err(SExprParseError::new(
                        source,
                        "empty keyword ':'",
                        Span::new(start, i),
                    ));
                }
                tokens.push(Token {
                    kind: TokenKind::Keyword(source[kw_start..i].to_string()),
                    span: Span::new(start, i),
                });
            }
            _ => {
                let start = i;
                while i < bytes.len() {
                    let c = source[i..].chars().next().unwrap();
                    if is_delimiter(c) {
                        break;
                    }
                    i += c.len_utf8();
                }
                let raw = &source[start..i];
                let kind = classify_atom(raw);
                tokens.push(Token {
                    kind,
                    span: Span::new(start, i),
                });
            }
        }
    }

    Ok(tokens)
}

fn is_delimiter(c: char) -> bool {
    c.is_whitespace() || matches!(c, '(' | ')' | '[' | ']' | '"' | ';' | ',')
}

fn classify_atom(raw: &str) -> TokenKind {
    match raw {
        "true" => TokenKind::Bool(true),
        "false" => TokenKind::Bool(false),
        _ => {
            if let Ok(i) = raw.parse::<i64>() {
                TokenKind::Int(i)
            } else if raw.contains('.')
                && let Ok(f) = raw.parse::<f64>()
            {
                TokenKind::Float(f)
            } else {
                TokenKind::Symbol(raw.to_string())
            }
        }
    }
}

pub fn escape_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

pub fn format_number(value: f64) -> String {
    if !value.is_finite() || value == 0.0 {
        return "0".to_string();
    }
    if value.fract() == 0.0 && value.abs() < 9_223_372_036_854_775_000.0 {
        return format!("{}", value as i64);
    }
    let mut s = format!("{value:.4}");
    while s.contains('.') && s.ends_with('0') {
        s.pop();
    }
    if s.ends_with('.') {
        s.pop();
    }
    if s == "-0" {
        s = "0".to_string();
    }
    s
}
