//! `OpenUI` 1.0 built-in `@` functions (§3.4) and form validation rules (§5.4).

use alloc::{format, string::String, vec::Vec};
use core::cmp::Ordering;
use std::sync::LazyLock;

use regex::Regex;

use crate::lang::value::{js_parse_number, OpenUiValue};

static EMAIL_REGEX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[^\s@]+@[^\s@]+\.[^\s@]+$").expect("valid email regex"));

/// Returns `true` when `name` (without `@`) is an `OpenUI` 1.0 built-in function.
#[must_use]
pub fn is_builtin_function(name: &str) -> bool {
    matches!(
        name,
        "Count"
            | "First"
            | "Last"
            | "Sum"
            | "Avg"
            | "Min"
            | "Max"
            | "Filter"
            | "Sort"
            | "Round"
            | "Abs"
            | "Floor"
            | "Ceil"
            | "Each"
    )
}

/// Returns `true` when `name` (without `@`) is a built-in `OpenUI` action.
#[must_use]
pub fn is_builtin_action(name: &str) -> bool {
    matches!(name, "Set" | "Reset" | "Run" | "ToAssistant" | "OpenUrl")
}

/// Evaluates a non-`@Each` `OpenUI` 1.0 built-in function (§3.4).
#[must_use]
pub fn eval_builtin(name: &str, args: &[OpenUiValue]) -> OpenUiValue {
    match name {
        "Count" => match args.first() {
            Some(OpenUiValue::Array(items)) => OpenUiValue::Number(items.len() as f64),
            _ => OpenUiValue::Number(0.0),
        },
        "First" => match args.first() {
            Some(OpenUiValue::Array(items)) => items.first().cloned().unwrap_or(OpenUiValue::Null),
            _ => OpenUiValue::Null,
        },
        "Last" => match args.first() {
            Some(OpenUiValue::Array(items)) => items.last().cloned().unwrap_or(OpenUiValue::Null),
            _ => OpenUiValue::Null,
        },
        "Sum" => match args.first() {
            Some(OpenUiValue::Array(items)) => {
                let sum: f64 = items.iter().map(OpenUiValue::to_number).sum();
                OpenUiValue::Number(sum)
            }
            _ => OpenUiValue::Number(0.0),
        },
        "Avg" => match args.first() {
            Some(OpenUiValue::Array(items)) if !items.is_empty() => {
                let sum: f64 = items.iter().map(OpenUiValue::to_number).sum();
                OpenUiValue::Number(sum / (items.len() as f64))
            }
            _ => OpenUiValue::Number(0.0),
        },
        "Min" => match args.first() {
            Some(OpenUiValue::Array(items)) if !items.is_empty() => {
                let mut best = f64::INFINITY;
                for item in items {
                    let n = item.to_number();
                    if n < best {
                        best = n;
                    }
                }
                OpenUiValue::Number(best)
            }
            _ => OpenUiValue::Number(0.0),
        },
        "Max" => match args.first() {
            Some(OpenUiValue::Array(items)) if !items.is_empty() => {
                let mut best = f64::NEG_INFINITY;
                for item in items {
                    let n = item.to_number();
                    if n > best {
                        best = n;
                    }
                }
                OpenUiValue::Number(best)
            }
            _ => OpenUiValue::Number(0.0),
        },
        "Filter" => eval_filter(args),
        "Sort" => eval_sort(args),
        "Round" => {
            let val = args.first().unwrap_or(&OpenUiValue::Null);
            let decimals = args
                .get(1)
                .map_or(0, |d| (d.to_number().trunc() as i32).clamp(-20, 20));
            map_numeric_recursive(val, &|n| js_round_decimals(n, decimals))
        }
        "Abs" => {
            let val = args.first().unwrap_or(&OpenUiValue::Null);
            map_numeric_recursive(val, &f64::abs)
        }
        "Floor" => {
            let val = args.first().unwrap_or(&OpenUiValue::Null);
            map_numeric_recursive(val, &f64::floor)
        }
        "Ceil" => {
            let val = args.first().unwrap_or(&OpenUiValue::Null);
            map_numeric_recursive(val, &f64::ceil)
        }
        _ => OpenUiValue::Null,
    }
}

/// Reads a dot-separated field path (`"customer.name"`) from `value`. An empty
/// path returns `value` itself.
#[must_use]
pub fn get_field_path<'a>(value: &'a OpenUiValue, path: &str) -> OpenUiValue {
    if path.is_empty() {
        return value.clone();
    }
    let mut current: Option<&'a OpenUiValue> = Some(value);
    for segment in path.split('.') {
        current = match current {
            Some(OpenUiValue::Object(map)) => map.get(segment),
            Some(OpenUiValue::Array(items)) => {
                segment.parse::<usize>().ok().and_then(|idx| items.get(idx))
            }
            _ => None,
        };
    }
    current.cloned().unwrap_or(OpenUiValue::Null)
}

fn eval_filter(args: &[OpenUiValue]) -> OpenUiValue {
    let Some(OpenUiValue::Array(items)) = args.first() else {
        return OpenUiValue::Array(Vec::new());
    };
    let field = args
        .get(1)
        .map(OpenUiValue::to_display_string)
        .unwrap_or_default();
    let op = match args.get(2) {
        None | Some(OpenUiValue::Null) => String::from("=="),
        Some(v) => {
            let s = v.to_display_string();
            if s.is_empty() {
                String::from("==")
            } else {
                s
            }
        }
    };
    let target = args.get(3).unwrap_or(&OpenUiValue::Null);

    let filtered = items
        .iter()
        .filter(|item| {
            let lhs = get_field_path(item, &field);
            match op.as_str() {
                "==" => lhs.loose_eq(target),
                "!=" => !lhs.loose_eq(target),
                ">" => lhs.to_number() > target.to_number(),
                "<" => lhs.to_number() < target.to_number(),
                ">=" => lhs.to_number() >= target.to_number(),
                "<=" => lhs.to_number() <= target.to_number(),
                "contains" => lhs
                    .to_display_string()
                    .contains(&target.to_display_string()),
                _ => false,
            }
        })
        .cloned()
        .collect();
    OpenUiValue::Array(filtered)
}

fn eval_sort(args: &[OpenUiValue]) -> OpenUiValue {
    let Some(OpenUiValue::Array(items)) = args.first() else {
        return args.first().cloned().unwrap_or(OpenUiValue::Null);
    };
    let field = args
        .get(1)
        .map(OpenUiValue::to_display_string)
        .unwrap_or_default();
    let desc = args.get(2).and_then(OpenUiValue::as_str) == Some("desc");

    let mut sorted = items.clone();
    sorted.sort_by(|a, b| {
        let va = get_field_path(a, &field);
        let vb = get_field_path(b, &field);
        let ord = compare_sort_values(&va, &vb);
        if desc {
            ord.reverse()
        } else {
            ord
        }
    });
    OpenUiValue::Array(sorted)
}

fn parse_sort_number(v: &OpenUiValue) -> Option<f64> {
    match v {
        OpenUiValue::Number(n) if n.is_finite() => Some(*n),
        OpenUiValue::String(s) if !s.trim().is_empty() => js_parse_number(s),
        _ => None,
    }
}

fn compare_sort_values(a: &OpenUiValue, b: &OpenUiValue) -> Ordering {
    if let (Some(na), Some(nb)) = (parse_sort_number(a), parse_sort_number(b)) {
        return na.partial_cmp(&nb).unwrap_or(Ordering::Equal);
    }
    let sa = a.to_display_string();
    let sb = b.to_display_string();
    locale_compare(&sa, &sb)
}

/// Case- and diacritic-aware collation with lowercase-before-uppercase
/// tie-breaking approximating default ECMAScript `localeCompare` (`"a" < "b" < "B" < "é" < "Z"`).
fn locale_compare(a: &str, b: &str) -> Ordering {
    let mut ia = a.chars();
    let mut ib = b.chars();
    loop {
        match (ia.next(), ib.next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(ca), Some(cb)) => {
                let ba = base_latin_lower(ca);
                let bb = base_latin_lower(cb);
                match ba.cmp(&bb) {
                    Ordering::Equal => {
                        if ca != cb {
                            // Unaccented sorts before accented, lowercase before uppercase.
                            let a_plain = ca.is_ascii();
                            let b_plain = cb.is_ascii();
                            if a_plain != b_plain {
                                return if a_plain {
                                    Ordering::Less
                                } else {
                                    Ordering::Greater
                                };
                            }
                            let a_lower = ca.is_lowercase();
                            let b_lower = cb.is_lowercase();
                            if a_lower != b_lower {
                                return if a_lower {
                                    Ordering::Less
                                } else {
                                    Ordering::Greater
                                };
                            }
                            return ca.cmp(&cb);
                        }
                    }
                    other => return other,
                }
            }
        }
    }
}

fn base_latin_lower(c: char) -> char {
    match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'À' | 'Á' | 'Â' | 'Ã' | 'Ä' | 'Å' => 'a',
        'ç' | 'Ç' => 'c',
        'è' | 'é' | 'ê' | 'ë' | 'È' | 'É' | 'Ê' | 'Ë' => 'e',
        'ì' | 'í' | 'î' | 'ï' | 'Ì' | 'Í' | 'Î' | 'Ï' => 'i',
        'ñ' | 'Ñ' => 'n',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'Ò' | 'Ó' | 'Ô' | 'Õ' | 'Ö' | 'Ø' => 'o',
        'ù' | 'ú' | 'û' | 'ü' | 'Ù' | 'Ú' | 'Û' | 'Ü' => 'u',
        'ý' | 'ÿ' | 'Ý' | 'Ÿ' => 'y',
        other => other.to_lowercase().next().unwrap_or(other),
    }
}

fn js_round(n: f64) -> f64 {
    let r = (n + 0.5).floor();
    if r == 0.0 {
        0.0
    } else {
        r
    }
}

fn js_round_decimals(n: f64, decimals: i32) -> f64 {
    if decimals == 0 {
        return js_round(n);
    }
    let factor = 10_f64.powi(decimals);
    if !factor.is_finite() || factor == 0.0 {
        return js_round(n);
    }
    let scaled = js_round(n * factor) / factor;
    if scaled == 0.0 {
        0.0
    } else {
        scaled
    }
}

fn map_numeric_recursive(val: &OpenUiValue, op: &impl Fn(f64) -> f64) -> OpenUiValue {
    match val {
        OpenUiValue::Array(items) => OpenUiValue::Array(
            items
                .iter()
                .map(|item| map_numeric_recursive(item, op))
                .collect(),
        ),
        other => {
            let r = op(other.to_number());
            OpenUiValue::Number(if r == 0.0 { 0.0 } else { r })
        }
    }
}

/// Evaluates `OpenUI` 1.0 form field validation rules (§5.4) against `value`.
///
/// Returns `None` when valid or `Some(error_message)` for the first failing rule.
#[must_use]
pub fn validate_field(value: &OpenUiValue, rules: &OpenUiValue) -> Option<String> {
    let OpenUiValue::Object(map) = rules else {
        return None;
    };

    if map.get("required").is_some_and(OpenUiValue::is_truthy) && value.is_empty_for_validation() {
        return Some(String::from("This field is required"));
    }

    // Every rule except `required` skips empty values (§5.4).
    if value.is_empty_for_validation() {
        return None;
    }

    for (rule, param) in map {
        match rule.as_str() {
            "email" if param.is_truthy() => {
                let s = value.to_display_string();
                if !EMAIL_REGEX.is_match(&s) {
                    return Some(String::from("Must be a valid email address"));
                }
            }
            "url" if param.is_truthy() => {
                let s = value.to_display_string();
                let valid = parse_absolute_url(&s);
                if !valid {
                    return Some(String::from("Must be a valid URL"));
                }
            }
            "numeric" if param.is_truthy() => {
                let ok = match value {
                    OpenUiValue::Number(n) => n.is_finite(),
                    OpenUiValue::String(s) => js_parse_float_prefix(s).is_some(),
                    _ => false,
                };
                if !ok {
                    return Some(String::from("Must be a number"));
                }
            }
            "minLength" => {
                let min = param.to_number() as usize;
                let len = match value {
                    OpenUiValue::String(s) => s.chars().count(),
                    OpenUiValue::Array(a) => a.len(),
                    _ => value.to_display_string().chars().count(),
                };
                if len < min {
                    return Some(format!("Must be at least {min} characters"));
                }
            }
            "maxLength" => {
                let max = param.to_number() as usize;
                let len = match value {
                    OpenUiValue::String(s) => s.chars().count(),
                    OpenUiValue::Array(a) => a.len(),
                    _ => value.to_display_string().chars().count(),
                };
                if len > max {
                    return Some(format!("Must be at most {max} characters"));
                }
            }
            "min" => {
                let min = param.to_number();
                if value.to_number() < min {
                    return Some(format!("Must be at least {min}"));
                }
            }
            "max" => {
                let max = param.to_number();
                if value.to_number() > max {
                    return Some(format!("Must be at most {max}"));
                }
            }
            "pattern" => {
                if let Some(pat) = param.as_str() {
                    let s = value.to_display_string();
                    let matched = Regex::new(pat).is_ok_and(|re| re.is_match(&s));
                    if !matched {
                        return Some(format!("Must match pattern {pat}"));
                    }
                }
            }
            _ => {}
        }
    }
    None
}

fn parse_absolute_url(s: &str) -> bool {
    let trimmed = s.trim();
    let Some((scheme, rest)) = trimmed.split_once("://") else {
        return false;
    };
    if scheme.is_empty()
        || !scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
        || !scheme
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic())
    {
        return false;
    }
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    !host.is_empty() && !host.contains(char::is_whitespace)
}

/// ECMAScript `parseFloat` leading numeric prefix check used by `numeric` rule (§5.4).
fn js_parse_float_prefix(raw: &str) -> Option<f64> {
    let s = raw.trim_start();
    if s.is_empty() {
        return None;
    }
    let bytes = s.as_bytes();
    let mut i = 0;
    if matches!(bytes.get(i), Some(b'+' | b'-')) {
        i += 1;
    }
    let mut saw_digit = false;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        saw_digit = true;
        i += 1;
    }
    if bytes.get(i) == Some(&b'.') {
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            saw_digit = true;
            i += 1;
        }
    }
    if !saw_digit {
        return None;
    }
    if matches!(bytes.get(i), Some(b'e' | b'E')) {
        let exp_start = i;
        i += 1;
        if matches!(bytes.get(i), Some(b'+' | b'-')) {
            i += 1;
        }
        let mut exp_digits = false;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            exp_digits = true;
            i += 1;
        }
        if !exp_digits {
            i = exp_start;
        }
    }
    s[..i].parse::<f64>().ok().filter(|n| n.is_finite())
}
