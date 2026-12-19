//! Abstract syntax tree for parsed `OpenUI` Lang 1.0 statements and expressions.

use alloc::{boxed::Box, string::String, vec::Vec};

use indexmap::IndexMap;

/// Binary operator in an `OpenUI` expression (§1.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinaryOp {
    /// `||`
    Or,
    /// `&&`
    And,
    /// `==`
    Eq,
    /// `!=`
    NotEq,
    /// `>`
    Gt,
    /// `<`
    Lt,
    /// `>=`
    GtEq,
    /// `<=`
    LtEq,
    /// `+`
    Add,
    /// `-`
    Sub,
    /// `*`
    Mul,
    /// `/`
    Div,
    /// `%`
    Mod,
}

/// Unary prefix operator (§1.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnaryOp {
    /// `!`
    Not,
    /// `-`
    Neg,
}

/// Parsed `OpenUI` expression node.
#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    /// `null`
    Null,
    /// `true` / `false`
    Bool(bool),
    /// Numeric literal.
    Number(f64),
    /// String literal.
    String(String),
    /// Array literal `[a, b, ...]`.
    Array(Vec<Expr>),
    /// Object literal `{ k: v, ... }` preserving insertion order.
    Object(IndexMap<String, Expr>),
    /// Bare reference to another statement (`header`, `Count`, etc.).
    Ref(String),
    /// `$variable` state reference (including leading `$`).
    StateRef(String),
    /// Two-way binding assignment `$var = expr` inside an expression (§1.5).
    StateAssign {
        /// Target state variable including `$`.
        target: String,
        /// Value expression.
        value: Box<Expr>,
    },
    /// Component or reserved call (`Card(...)`, `Query(...)`, `Mutation(...)`, `Action(...)`).
    CompCall {
        /// Uppercase call head name.
        name: String,
        /// Positional argument expressions.
        args: Vec<Expr>,
    },
    /// `@FuncName(...)` built-in, custom function, or action call.
    FuncCall {
        /// Function/action name without `@`.
        name: String,
        /// Positional argument expressions.
        args: Vec<Expr>,
    },
    /// Postfix property access (`a.field`).
    Member {
        /// Receiver expression.
        object: Box<Expr>,
        /// Field name as string.
        field: String,
    },
    /// Postfix indexing (`a[index]`).
    Index {
        /// Receiver expression.
        object: Box<Expr>,
        /// Index expression.
        index: Box<Expr>,
    },
    /// Unary prefix operation (`!x`, `-x`).
    Unary {
        /// Operator.
        op: UnaryOp,
        /// Operand.
        operand: Box<Expr>,
    },
    /// Binary infix operation (`a + b`, `a == b`, etc.).
    Binary {
        /// Operator.
        op: BinaryOp,
        /// Left operand.
        left: Box<Expr>,
        /// Right operand.
        right: Box<Expr>,
    },
    /// Ternary conditional (`cond ? then_expr : else_expr`).
    Ternary {
        /// Condition expression.
        cond: Box<Expr>,
        /// Truthy branch.
        then_branch: Box<Expr>,
        /// Falsy branch.
        else_branch: Box<Expr>,
    },
}

impl Expr {
    /// Collects every bare statement [`Expr::Ref`] name referenced inside this AST.
    pub fn collect_refs(&self, out: &mut Vec<String>) {
        match self {
            Self::Ref(name) => out.push(name.clone()),
            Self::Array(items) => {
                for item in items {
                    item.collect_refs(out);
                }
            }
            Self::Object(map) => {
                for v in map.values() {
                    v.collect_refs(out);
                }
            }
            Self::StateAssign { value, .. } => value.collect_refs(out),
            Self::CompCall { args, .. } => {
                for arg in args {
                    arg.collect_refs(out);
                }
            }
            Self::FuncCall { name, args } => {
                // `@Each(list, "var", template)`: skip shadow var inside template.
                if name == "Each" && args.len() >= 3 {
                    args[0].collect_refs(out);
                    let bound = match &args[1] {
                        Self::String(s) => Some(s.as_str()),
                        _ => None,
                    };
                    let mut inner = Vec::new();
                    args[2].collect_refs(&mut inner);
                    for r in inner {
                        if bound != Some(r.as_str()) {
                            out.push(r);
                        }
                    }
                } else {
                    for arg in args {
                        arg.collect_refs(out);
                    }
                }
            }
            Self::Member { object, .. } => object.collect_refs(out),
            Self::Index { object, index } => {
                object.collect_refs(out);
                index.collect_refs(out);
            }
            Self::Unary { operand, .. } => operand.collect_refs(out),
            Self::Binary { left, right, .. } => {
                left.collect_refs(out);
                right.collect_refs(out);
            }
            Self::Ternary {
                cond,
                then_branch,
                else_branch,
            } => {
                cond.collect_refs(out);
                then_branch.collect_refs(out);
                else_branch.collect_refs(out);
            }
            Self::Null | Self::Bool(_) | Self::Number(_) | Self::String(_) | Self::StateRef(_) => {}
        }
    }

    /// Collects every `$state` variable referenced inside this AST.
    pub fn collect_state_refs(&self, out: &mut Vec<String>) {
        match self {
            Self::StateRef(name) => out.push(name.clone()),
            Self::StateAssign { target, value } => {
                out.push(target.clone());
                value.collect_state_refs(out);
            }
            Self::Array(items) => {
                for item in items {
                    item.collect_state_refs(out);
                }
            }
            Self::Object(map) => {
                for v in map.values() {
                    v.collect_state_refs(out);
                }
            }
            Self::CompCall { args, .. } | Self::FuncCall { args, .. } => {
                for arg in args {
                    arg.collect_state_refs(out);
                }
            }
            Self::Member { object, .. } => object.collect_state_refs(out),
            Self::Index { object, index } => {
                object.collect_state_refs(out);
                index.collect_state_refs(out);
            }
            Self::Unary { operand, .. } => operand.collect_state_refs(out),
            Self::Binary { left, right, .. } => {
                left.collect_state_refs(out);
                right.collect_state_refs(out);
            }
            Self::Ternary {
                cond,
                then_branch,
                else_branch,
            } => {
                cond.collect_state_refs(out);
                then_branch.collect_state_refs(out);
                else_branch.collect_state_refs(out);
            }
            Self::Null | Self::Bool(_) | Self::Number(_) | Self::String(_) | Self::Ref(_) => {}
        }
    }
}

/// Statement classification per `OpenUI` 1.0 §2.1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatementKind {
    /// `name = Query(...)`
    Query,
    /// `name = Mutation(...)`
    Mutation,
    /// `$var = default_expr`
    StateDecl,
    /// Any other `name = expr` binding.
    Value,
}

/// One parsed top-level statement (`id = expr`).
#[derive(Clone, Debug, PartialEq)]
pub struct Statement {
    /// Left-hand identifier (includes `$` for state declarations).
    pub id: String,
    /// Classified statement kind.
    pub kind: StatementKind,
    /// Right-hand expression AST.
    pub expr: Expr,
    /// Raw source text of the statement (preserved for incremental `merge_patch`).
    pub raw: String,
}
