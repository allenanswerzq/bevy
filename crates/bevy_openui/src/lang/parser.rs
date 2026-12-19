//! Declarative `pest`-generated `OpenUI` 1.0 parser (`openui.pest`), AST lowering,
//! and incremental [`OpenUiStreamParser`] (§1.4–§1.6, §2.1, §4).

use alloc::{boxed::Box, string::String, vec::Vec};

use indexmap::IndexMap;
use pest::{iterators::Pair, Parser as _};

use crate::lang::{
    ast::{BinaryOp, Expr, Statement, StatementKind, UnaryOp},
    preprocess::{auto_close, prepare_source, sanitize_unknown_chars, split_statement_sources},
};

mod grammar {
    use pest_derive::Parser;

    #[derive(Parser)]
    #[grammar = "lang/openui.pest"]
    pub(super) struct OpenUiGrammar;
}

use grammar::{OpenUiGrammar, Rule};

/// Output of parsing `OpenUI` Lang text into classified statements.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ParsedProgram {
    /// Statements in source order.
    pub statements: Vec<Statement>,
    /// Whether implicit closing was required for an unterminated string/bracket.
    pub incomplete: bool,
    /// Whether the prepared input was non-empty.
    pub has_input: bool,
}

/// Batch-parses raw `OpenUI` Lang source text (including optional framing,
/// markdown fences, and comments) into a [`ParsedProgram`].
#[must_use]
pub fn parse_program(input: &str) -> ParsedProgram {
    let prepared = prepare_source(input);
    if prepared.is_empty() {
        return ParsedProgram::default();
    }
    let (closed, incomplete) = auto_close(&prepared);
    let chunks = split_statement_sources(&closed);
    let mut statements = Vec::with_capacity(chunks.len());
    for raw in chunks {
        if let Some(stmt) = parse_single_statement(&raw) {
            statements.push(stmt);
        }
    }
    ParsedProgram {
        statements,
        incomplete,
        has_input: true,
    }
}

/// Parses one standalone statement string (`id = expr`) using the `pest` grammar.
#[must_use]
pub fn parse_single_statement(raw: &str) -> Option<Statement> {
    let clean = sanitize_unknown_chars(raw);
    let mut pairs = OpenUiGrammar::parse(Rule::statement, &clean).ok()?;
    let stmt_pair = pairs.next()?;
    let mut inner = stmt_pair.into_inner();
    let lhs = inner.next()?;
    let lhs_tok = lhs.into_inner().next()?;
    let is_state = lhs_tok.as_rule() == Rule::state_var;
    let id = String::from(lhs_tok.as_str());
    let expr_pair = inner.next()?;
    let expr = lower_expr(expr_pair);
    let kind = classify_statement(&expr, is_state);
    Some(Statement {
        id,
        kind,
        expr,
        raw: String::from(raw),
    })
}

fn classify_statement(expr: &Expr, is_state_lhs: bool) -> StatementKind {
    if let Expr::CompCall { name, .. } = expr {
        if name == "Query" {
            return StatementKind::Query;
        }
        if name == "Mutation" {
            return StatementKind::Mutation;
        }
    }
    if is_state_lhs {
        StatementKind::StateDecl
    } else {
        StatementKind::Value
    }
}

/// Incremental streaming parser for `OpenUI` Lang chunks (§4).
#[derive(Clone, Debug, Default)]
pub struct OpenUiStreamParser {
    buffer: String,
    last_prepared: String,
    completed_prefix_len: usize,
    finished: bool,
}

impl OpenUiStreamParser {
    /// Creates a fresh streaming parser.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends a streamed chunk and returns the latest [`ParsedProgram`].
    pub fn push(&mut self, chunk: &str) -> ParsedProgram {
        if self.finished {
            *self = Self::default();
        }
        self.buffer.push_str(chunk);
        self.parse_current(false)
    }

    /// Replaces the entire buffer and parses in streaming or finalized mode.
    pub fn set_source(&mut self, source: &str, is_streaming: bool) -> ParsedProgram {
        self.buffer.clear();
        self.buffer.push_str(source);
        self.finished = !is_streaming;
        self.parse_current(!is_streaming)
    }

    /// Finalizes the stream (§4.7), guaranteeing identical output to [`parse_program`].
    pub fn finish(&mut self) -> ParsedProgram {
        self.finished = true;
        self.parse_current(true)
    }

    /// Returns the raw buffered text received so far.
    #[must_use]
    pub fn buffer(&self) -> &str {
        &self.buffer
    }

    fn parse_current(&mut self, finalize: bool) -> ParsedProgram {
        let prepared = prepare_source(&self.buffer);
        if prepared.is_empty() {
            self.last_prepared.clear();
            self.completed_prefix_len = 0;
            return ParsedProgram::default();
        }
        if finalize {
            let full = parse_program(&self.buffer);
            self.last_prepared = prepared;
            self.completed_prefix_len = self.last_prepared.len();
            return full;
        }
        if !prepared.starts_with(&self.last_prepared[..self.completed_prefix_len]) {
            self.completed_prefix_len = 0;
        }

        let raw_chunks = split_statement_sources(&prepared);
        let (completed_chunks, pending_chunk) = if raw_chunks.is_empty() {
            (&[][..], None)
        } else {
            (&raw_chunks[..raw_chunks.len() - 1], raw_chunks.last())
        };

        let mut statements = Vec::with_capacity(raw_chunks.len());
        let mut completed_ids: Vec<String> = Vec::new();
        for raw in completed_chunks {
            if let Some(stmt) = parse_single_statement(raw) {
                completed_ids.push(stmt.id.clone());
                statements.push(stmt);
            }
        }

        let mut incomplete = false;
        if let Some(pending) = pending_chunk {
            let (closed, was_incomplete) = auto_close(pending);
            incomplete = was_incomplete;
            if let Some(stmt) = parse_single_statement(&closed)
                && !(was_incomplete && completed_ids.iter().any(|id| id == &stmt.id))
            {
                statements.push(stmt);
            }
        }

        self.last_prepared = prepared;
        ParsedProgram {
            statements,
            incomplete,
            has_input: true,
        }
    }
}

// ── AST lowering from pest `Pair<Rule>` ─────────────────────────────────────

fn lower_expr(pair: Pair<'_, Rule>) -> Expr {
    match pair.as_rule() {
        Rule::ternary => {
            let mut it = pair.into_inner();
            let cond = lower_expr(it.next().unwrap());
            if let Some(then_p) = it.next() {
                let then_branch = lower_expr(then_p);
                let else_branch = it.next().map_or(Expr::Null, lower_expr);
                Expr::Ternary {
                    cond: Box::new(cond),
                    then_branch: Box::new(then_branch),
                    else_branch: Box::new(else_branch),
                }
            } else {
                cond
            }
        }
        Rule::or_expr
        | Rule::and_expr
        | Rule::eq_expr
        | Rule::cmp_expr
        | Rule::add_expr
        | Rule::mul_expr => {
            let mut it = pair.into_inner();
            let mut left = lower_expr(it.next().unwrap());
            while let Some(op_pair) = it.next() {
                let Some(rhs_pair) = it.next() else {
                    break;
                };
                let op = match op_pair.as_str() {
                    "||" | "|" => BinaryOp::Or,
                    "&&" | "&" => BinaryOp::And,
                    "==" => BinaryOp::Eq,
                    "!=" => BinaryOp::NotEq,
                    ">" => BinaryOp::Gt,
                    "<" => BinaryOp::Lt,
                    ">=" => BinaryOp::GtEq,
                    "<=" => BinaryOp::LtEq,
                    "+" => BinaryOp::Add,
                    "-" => BinaryOp::Sub,
                    "*" => BinaryOp::Mul,
                    "/" => BinaryOp::Div,
                    _ => BinaryOp::Mod,
                };
                left = Expr::Binary {
                    op,
                    left: Box::new(left),
                    right: Box::new(lower_expr(rhs_pair)),
                };
            }
            left
        }
        Rule::unary_expr => {
            let mut ops = Vec::new();
            let mut operand = Expr::Null;
            for child in pair.into_inner() {
                if child.as_rule() == Rule::unary_op {
                    ops.push(if child.as_str() == "!" {
                        UnaryOp::Not
                    } else {
                        UnaryOp::Neg
                    });
                } else {
                    operand = lower_expr(child);
                }
            }
            for op in ops.into_iter().rev() {
                operand = Expr::Unary {
                    op,
                    operand: Box::new(operand),
                };
            }
            operand
        }
        Rule::postfix => {
            let mut it = pair.into_inner();
            let mut expr = lower_expr(it.next().unwrap());
            for suffix in it {
                match suffix.as_rule() {
                    Rule::member_op => {
                        let key = suffix
                            .into_inner()
                            .next()
                            .map_or_else(|| String::from("?"), lower_key);
                        expr = Expr::Member {
                            object: Box::new(expr),
                            field: key,
                        };
                    }
                    Rule::index_op => {
                        let index = suffix.into_inner().next().map_or(Expr::Null, lower_expr);
                        expr = Expr::Index {
                            object: Box::new(expr),
                            index: Box::new(index),
                        };
                    }
                    _ => {}
                }
            }
            expr
        }
        Rule::paren_expr => pair.into_inner().next().map_or(Expr::Null, lower_expr),
        Rule::state_assign => {
            let mut it = pair.into_inner();
            let target = String::from(it.next().unwrap().as_str());
            let value = it.next().map_or(Expr::Null, lower_expr);
            Expr::StateAssign {
                target,
                value: Box::new(value),
            }
        }
        Rule::call => {
            let mut it = pair.into_inner();
            let head = it.next().unwrap();
            let args = it
                .next()
                .map(|a| a.into_inner().map(lower_expr).collect())
                .unwrap_or_default();
            match head.as_rule() {
                Rule::func_name => {
                    let name =
                        String::from(head.as_str().strip_prefix('@').unwrap_or(head.as_str()));
                    if name == "Action" {
                        Expr::CompCall { name, args }
                    } else {
                        Expr::FuncCall { name, args }
                    }
                }
                _ => Expr::CompCall {
                    name: String::from(head.as_str()),
                    args,
                },
            }
        }
        Rule::bare_func => {
            let raw = pair.as_str();
            Expr::FuncCall {
                name: String::from(raw.strip_prefix('@').unwrap_or(raw)),
                args: Vec::new(),
            }
        }
        Rule::array => {
            let items = pair
                .into_inner()
                .next()
                .map(|a| a.into_inner().map(lower_expr).collect())
                .unwrap_or_default();
            Expr::Array(items)
        }
        Rule::object => {
            let mut map = IndexMap::new();
            for entry in pair.into_inner() {
                let mut it = entry.into_inner();
                if let Some(k) = it.next() {
                    let key = lower_key(k);
                    let val = it.next().map_or(Expr::Null, lower_expr);
                    map.insert(key, val);
                }
            }
            Expr::Object(map)
        }
        Rule::bool_lit => Expr::Bool(pair.as_str() == "true"),
        Rule::number => Expr::Number(
            pair.as_str()
                .parse::<f64>()
                .ok()
                .filter(|n| n.is_finite())
                .unwrap_or(0.0),
        ),
        Rule::double_str => Expr::String(decode_double_quoted(pair.as_str())),
        Rule::single_str => Expr::String(decode_single_quoted(pair.as_str())),
        Rule::state_var => Expr::StateRef(String::from(pair.as_str())),
        Rule::type_ident | Rule::ident => Expr::Ref(String::from(pair.as_str())),
        _ => Expr::Null,
    }
}

fn lower_key(pair: Pair<'_, Rule>) -> String {
    let inner = if pair.as_rule() == Rule::key_token {
        match pair.into_inner().next() {
            Some(tok) => tok,
            None => return String::from("?"),
        }
    } else {
        pair
    };
    match inner.as_rule() {
        Rule::double_str => decode_double_quoted(inner.as_str()),
        Rule::single_str => decode_single_quoted(inner.as_str()),
        Rule::state_var => String::from(inner.as_str().strip_prefix('$').unwrap_or(inner.as_str())),
        Rule::key_number | Rule::type_ident | Rule::ident | Rule::bool_lit | Rule::null_lit => {
            String::from(inner.as_str())
        }
        _ => String::from("?"),
    }
}

fn decode_double_quoted(raw: &str) -> String {
    let inner = raw
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(raw);
    let chars: Vec<char> = inner.chars().collect();
    let mut out = String::with_capacity(inner.len());
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '\\' && i + 1 < chars.len() {
            match chars[i + 1] {
                'n' => {
                    out.push('\n');
                    i += 2;
                }
                't' => {
                    out.push('\t');
                    i += 2;
                }
                'r' => {
                    out.push('\r');
                    i += 2;
                }
                '"' => {
                    out.push('"');
                    i += 2;
                }
                '\\' => {
                    out.push('\\');
                    i += 2;
                }
                '/' => {
                    out.push('/');
                    i += 2;
                }
                'b' => {
                    out.push('\u{0008}');
                    i += 2;
                }
                'f' => {
                    out.push('\u{000C}');
                    i += 2;
                }
                'u' if i + 5 < chars.len() => {
                    let hex: String = chars[i + 2..i + 6].iter().collect();
                    if let Ok(code) = u32::from_str_radix(&hex, 16)
                        && let Some(ch) = char::from_u32(code)
                    {
                        out.push(ch);
                        i += 6;
                    } else {
                        out.push('u');
                        i += 2;
                    }
                }
                other => {
                    out.push(other);
                    i += 2;
                }
            }
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

fn decode_single_quoted(raw: &str) -> String {
    let inner = raw
        .strip_prefix('\'')
        .and_then(|s| s.strip_suffix('\''))
        .unwrap_or(raw);
    let chars: Vec<char> = inner.chars().collect();
    let mut out = String::with_capacity(inner.len());
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '\\' && i + 1 < chars.len() {
            match chars[i + 1] {
                '\'' => out.push('\''),
                '\\' => out.push('\\'),
                'n' => out.push('\n'),
                't' => out.push('\t'),
                other => out.push(other),
            }
            i += 2;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}
