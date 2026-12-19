//! Incremental statement patching (`merge_patch`) and reachability garbage
//! collection per `OpenUI` 1.0 §7.

use alloc::{string::String, vec::Vec};

use bevy_platform::collections::HashSet;
use indexmap::IndexMap;

use crate::lang::{
    ast::{Expr, Statement, StatementKind},
    parser::parse_program,
};

/// Merges an incremental `OpenUI` Lang `patch` into `current` by statement name (§7).
///
/// - Existing names are replaced in place; new names are appended.
/// - Top-level `name = null` in `patch` deletes `name`.
/// - When a `root` statement exists after merging, unreachable value statements
///   (not reachable from `root` or any `Query`/`Mutation` args) are garbage
///   collected. State declarations are always kept.
#[must_use]
pub fn merge_patch(current: &str, patch: &str) -> String {
    let base = parse_program(current);
    let delta = parse_program(patch);

    let mut stmts: IndexMap<String, Statement> = IndexMap::new();
    for stmt in base.statements {
        stmts.insert(stmt.id.clone(), stmt);
    }

    for stmt in delta.statements {
        if matches!(stmt.expr, Expr::Null) {
            stmts.shift_remove(&stmt.id);
        } else {
            stmts.insert(stmt.id.clone(), stmt);
        }
    }

    if stmts.contains_key("root") {
        let mut reachable: HashSet<String> = HashSet::default();
        let mut queue: Vec<String> = vec![String::from("root")];

        // Queries, mutations, and state declarations are always roots of reachability (§2.3, §7).
        for (id, stmt) in &stmts {
            if matches!(
                stmt.kind,
                StatementKind::Query | StatementKind::Mutation | StatementKind::StateDecl
            ) {
                queue.push(id.clone());
            }
        }

        while let Some(name) = queue.pop() {
            if !reachable.insert(name.clone()) {
                continue;
            }
            if let Some(stmt) = stmts.get(&name) {
                let mut refs = Vec::new();
                stmt.expr.collect_refs(&mut refs);
                for r in refs {
                    if stmts.contains_key(&r) && !reachable.contains(&r) {
                        queue.push(r);
                    }
                }
            }
        }

        stmts.retain(|id, stmt| stmt.kind == StatementKind::StateDecl || reachable.contains(id));
    }

    stmts
        .values()
        .map(|s| s.raw.as_str())
        .collect::<Vec<_>>()
        .join("\n")
}
