// SPDX-License-Identifier: GPL-3.0-only
//! Build an anchored statement tree before printing structured methods.
// Reject ambiguous nesting without mutating the original representation.
use super::{
    JavaView,
    flow::Node::{self, *},
};
type Row = (usize, Node);
type Body<'a> = Vec<Stmt<'a>>;
struct Stmt<'a> {
    line: usize,
    kind: Kind<'a>,
}
enum Kind<'a> {
    Statement(&'a str),
    Return(&'a str),
    Scope {
        head: &'a str,
        body: Body<'a>,
        arms: Vec<(usize, &'a str, Body<'a>)>,
        end: usize,
        tail: &'a str,
    },
}
fn parse<'a>(rows: &'a [Row], i: &mut usize, depth: usize) -> Option<Body<'a>> {
    if depth > 96 {
        return None;
    }
    let mut out = vec![];
    while let Some((line, node)) = rows.get(*i) {
        let kind = match node {
            Skip => {
                *i += 1;
                continue;
            }
            Code(s) => match s.strip_prefix("return ").and_then(|x| x.strip_suffix(';')) {
                Some(v) => Kind::Return(v),
                None => Kind::Statement(s),
            },
            Open(head) => {
                *i += 1;
                let body = parse(rows, i, depth + 1)?;
                let mut arms = vec![];
                while let Some((line, n)) = rows.get(*i) {
                    let arm = match n {
                        Else => "else",
                        Handler(h) => h.as_str(),
                        _ => break,
                    };
                    *i += 1;
                    arms.push((*line, arm, parse(rows, i, depth + 1)?));
                }
                let (end, Close(tail)) = rows.get(*i)? else {
                    return None;
                };
                Kind::Scope {
                    head,
                    body,
                    arms,
                    end: *end,
                    tail,
                }
            }
            Else | Handler(_) | Close(_) => break,
            _ => return None,
        };
        out.push(Stmt { line: *line, kind });
        *i += 1;
    }
    Some(out)
}
fn condition(head: &str) -> Option<&str> {
    head.strip_prefix("if (")?.strip_suffix(')')
}
fn single_return<'a>(body: &[Stmt<'a>]) -> Option<&'a str> {
    if let [
        Stmt {
            kind: Kind::Return(v),
            ..
        },
    ] = body
    {
        Some(v)
    } else {
        None
    }
}
fn boolean(v: &str) -> Option<bool> {
    match v {
        "1" | "true" => Some(true),
        "0" | "false" => Some(false),
        _ => None,
    }
}
// Reduce only complete, terminating boolean decisions. Both the conditional
// operator and short-circuit operators evaluate exactly one selected path.
fn decision(body: &[Stmt<'_>], depth: usize) -> Option<String> {
    if depth > 8 {
        return None;
    }
    let (head, rest) = body.split_first()?;
    match &head.kind {
        Kind::Return(v) if rest.is_empty() => Some(boolean(v)?.to_string()),
        Kind::Scope {
            head,
            body,
            arms,
            tail: "",
            ..
        } => {
            let test = condition(head)?;
            let no = match arms.as_slice() {
                [] => rest,
                [(_, "else", other)] if rest.is_empty() => other,
                _ => return None,
            };
            let a = decision(body, depth + 1)?;
            let b = decision(no, depth + 1)?;
            let result = match (a.as_str(), b.as_str()) {
                ("true", "false") => format!("({test})"),
                ("false", "true") => format!("!({test})"),
                ("true", _) => format!("({test}) || ({b})"),
                ("false", _) => format!("!({test}) && ({b})"),
                (_, "false") => format!("({test}) && ({a})"),
                (_, "true") => format!("!({test}) || ({a})"),
                _ => format!("({test}) ? ({a}) : ({b})"),
            };
            (result.len() <= 240).then_some(result)
        }
        _ => None,
    }
}
fn print(view: &mut JavaView, body: &[Stmt<'_>], depth: usize, is_bool: bool) {
    if is_bool
        && matches!(body.first().map(|s| &s.kind), Some(Kind::Scope { .. }))
        && let Some(value) = decision(body, 0)
        && (value.contains(" || ") || value.contains(" && ") || value.contains(" ? "))
    {
        view.push(body[0].line, depth, &format!("return {value};"));
        return;
    }
    let mut iter = body.iter().peekable();
    while let Some(stmt) = iter.next() {
        match &stmt.kind {
            Kind::Statement(s) => view.push(stmt.line, depth, s),
            Kind::Return(v) => view.push(stmt.line, depth, &format!("return {v};")),
            Kind::Scope {
                head,
                body,
                arms,
                end,
                tail,
            } => {
                let mut title = (*head).to_owned();
                let mut inner = body.as_slice();
                if arms.is_empty() && tail.is_empty() {
                    // The inner predicate runs only when the outer predicate succeeds.
                    while let [
                        Stmt {
                            kind:
                                Kind::Scope {
                                    head: h,
                                    body: b,
                                    arms: a,
                                    tail: "",
                                    ..
                                },
                            ..
                        },
                    ] = inner
                    {
                        let (Some(x), Some(y)) = (condition(&title), condition(h)) else {
                            break;
                        };
                        if !a.is_empty() || x.len() + y.len() > 256 {
                            break;
                        }
                        title = format!("if (({x}) && ({y}))");
                        inner = b;
                    }
                }
                if is_bool
                    && tail.is_empty()
                    && let Some(test) = condition(&title)
                    && let Some(yes) = single_return(inner).and_then(boolean)
                {
                    let no = match arms.as_slice() {
                        [(_, "else", b)] => single_return(b).and_then(boolean),
                        [] => iter.peek().and_then(|s| {
                            if let Kind::Return(v) = s.kind {
                                boolean(v)
                            } else {
                                None
                            }
                        }),
                        _ => None,
                    };
                    if no == Some(!yes) {
                        let neg = if yes { "" } else { "!" };
                        view.push(stmt.line, depth, &format!("return {neg}({test});"));
                        if arms.is_empty() {
                            iter.next();
                        }
                        continue;
                    }
                }
                if tail.is_empty()
                    && let Some(test) = condition(&title)
                    && let Some(yes) = single_return(inner)
                    && super::expr::number(yes).is_some()
                    && !is_bool
                    && let Some(no) = match arms.as_slice() {
                        [(_, "else", b)] => single_return(b),
                        [] => iter.peek().and_then(|s| {
                            if let Kind::Return(v) = s.kind {
                                Some(v)
                            } else {
                                None
                            }
                        }),
                        _ => None,
                    }
                    && super::expr::number(no).is_some()
                    && test.len() < 180
                {
                    view.push(
                        stmt.line,
                        depth,
                        &format!("return ({test}) ? {yes} : {no};"),
                    );
                    if arms.is_empty() {
                        iter.next();
                    }
                    continue;
                }
                view.push(stmt.line, depth, &format!("{title} {{"));
                print(view, inner, depth + 1, is_bool);
                for (line, h, b) in arms {
                    view.push(*line, depth, &format!("}} {h} {{"));
                    print(view, b, depth + 1, is_bool);
                }
                view.push(*end, depth, &format!("}}{tail}"));
            }
        }
    }
}
pub(super) fn render(view: &mut JavaView, rows: &[Row], is_bool: bool) -> bool {
    if rows.len() > 4096 || !rows.iter().any(|(_, n)| matches!(n, Open(_))) {
        return false;
    }
    let mut i = 0;
    let Some(tree) = parse(rows, &mut i, 0) else {
        return false;
    };
    if i != rows.len() {
        return false;
    }
    print(view, &tree, 2, is_bool);
    true
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fold_nested_guards_and_keep_source_anchors() {
        let rows = vec![
            (3, Open("if (a())".into())),
            (4, Open("if (b())".into())),
            (5, Code("run();".into())),
            (6, Close(String::new())),
            (7, Close(String::new())),
        ];
        let mut v = JavaView::default();
        assert!(render(&mut v, &rows, false));
        assert_eq!(
            v.text.trim(),
            "if ((a()) && (b())) {\n            run();\n        }"
        );
        assert_eq!(v.smali_line(2), Some(5));
        let prev = v.clone();
        assert!(!render(&mut v, &rows[..4], false));
        assert_eq!(v, prev);
    }
    #[test]
    fn decision_preserves_short_circuit_and_call_order() {
        let rows = vec![
            (1, Open("if (first())".into())),
            (2, Code("return true;".into())),
            (3, Close(String::new())),
            (4, Open("if (second())".into())),
            (5, Code("return false;".into())),
            (6, Close(String::new())),
            (7, Open("if (third())".into())),
            (8, Code("return true;".into())),
            (9, Close(String::new())),
            (10, Code("return false;".into())),
        ];
        let mut v = JavaView::default();
        assert!(render(&mut v, &rows, true));
        assert_eq!(
            v.text.trim(),
            "return (first()) || (!(second()) && ((third())));"
        );
    }
    #[test]
    fn negate_only_boolean_returns() {
        let rows = vec![
            (1, Open("if (ready())".into())),
            (2, Code("return 0;".into())),
            (3, Close(String::new())),
            (4, Code("return 1;".into())),
        ];
        let mut v = JavaView::default();
        assert!(render(&mut v, &rows, true));
        assert_eq!(v.text.trim(), "return !(ready());");
        let mut integer = JavaView::default();
        assert!(render(&mut integer, &rows, false));
        assert_eq!(integer.text.trim(), "return (ready()) ? 0 : 1;");
    }
}
