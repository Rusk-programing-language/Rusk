//! Type checking, and working out what each function gives back.
//!
//! Return kinds are inferred, so `to double with n as a number:` needs no
//! annotation: the `give back` says it. Recursion is handled by iterating to a
//! fixed point — start with "unknown", narrow each function until nothing
//! changes.
//!
//! This pass runs before codegen, so the backend can trust the program.

use crate::ast::*;
use std::collections::HashMap;
use std::rc::Rc;

#[derive(Debug, Clone, PartialEq)]
pub struct Sig {
    pub params: Vec<Ty>,
    /// One flag per parameter: `true` when it was written `as a view of ...`.
    pub borrowed: Vec<bool>,
    pub ret: Ty,
    /// When this name is a kind, its type parameters and fields.
    pub kind: Option<KindInfo>,
}

/// The most parameters a function or function value may take. Arguments are
/// passed through a stack block, so this is far above the old eight-register
/// limit while keeping every frame comfortably inside the architecture's
/// immediate-offset range.
pub const MAX_PARAMS: usize = 128;

#[derive(Clone)]
struct SigInfer {
    params: Vec<Ty>,
    ret: Option<Ty>,
    kind: Option<KindInfo>,
}

type Sigs = HashMap<String, SigInfer>;

#[derive(Clone)]
struct Scoped {
    ty: Option<Ty>,
    constant: bool,
    /// A top-level name. A function body may declare a local with the same
    /// name; the local shadows the global from there on.
    global: bool,
}

type Scope = HashMap<String, Scoped>;

pub fn check(program: &Program) -> Result<HashMap<String, Sig>, String> {
    // Collect top-level definitions first, so calls can appear before them.
    let mut defs: Vec<(&String, &Vec<Param>, &Vec<Stmt>, usize)> = Vec::new();
    let mut kinds: Vec<(&String, &Vec<String>, &Vec<Param>, usize)> = Vec::new();
    for stmt in &program.stmts {
        match stmt {
            Stmt::FuncDef {
                name,
                params,
                body,
                line,
            } => {
                if defs.iter().any(|(n, ..)| *n == name) || kinds.iter().any(|(n, ..)| *n == name) {
                    return Err(format!(
                        "line {line}: there's already something called '{name}'"
                    ));
                }
                defs.push((name, params, body, *line));
            }
            Stmt::KindDef {
                name,
                params,
                fields,
                line,
            } => {
                if defs.iter().any(|(n, ..)| *n == name) || kinds.iter().any(|(n, ..)| *n == name) {
                    return Err(format!(
                        "line {line}: there's already something called '{name}'"
                    ));
                }
                let mut seen_params = std::collections::HashSet::new();
                for param in params {
                    if !seen_params.insert(param.clone()) {
                        return Err(format!(
                            "line {line}: the kind '{name}' has two type parameters called '{param}'"
                        ));
                    }
                }
                let mut seen = std::collections::HashSet::new();
                for field in fields {
                    if !seen.insert(field.name.clone()) {
                        return Err(format!(
                            "line {line}: the kind '{name}' has two fields called '{}'",
                            field.name
                        ));
                    }
                    match &field.ty {
                        Ty::Int | Ty::Bool | Ty::Str => {}
                        Ty::Var(v) if seen_params.contains(v) => {}
                        Ty::Var(v) => {
                            return Err(format!(
                                "line {line}: field '{}' of '{name}' uses '{v}', which is not a type parameter of the kind",
                                field.name
                            ))
                        }
                        other => {
                            return Err(format!(
                                "line {line}: field '{}' of '{name}' is {other}; kinds hold numbers, text, truth values, or a type parameter",
                                field.name
                            ))
                        }
                    }
                }
                kinds.push((name, params, fields, *line));
            }
            _ => {}
        }
    }

    let mut rets: HashMap<String, Option<Ty>> = defs
        .iter()
        .map(|(name, ..)| ((*name).clone(), None))
        .collect();
    let mut saw_return: HashMap<String, bool> = defs
        .iter()
        .map(|(name, ..)| ((*name).clone(), false))
        .collect();

    // Fixed-point iteration: each pass may learn a return kind from a function
    // we could not type before. Globals are re-derived every pass with the
    // current signatures, because a top-level `let` can call a function.
    let mut sigs: Sigs = build_sigs(&defs, &rets);
    add_kinds(&mut sigs, &kinds);
    let passes = defs.len() + program.stmts.len() + 4;
    for _ in 0..passes {
        let mut changed = false;
        let global_scope = global_scope(&program.stmts, &sigs)?;
        for (name, params, body, _line) in &defs {
            let mut scope = global_scope.clone();
            for p in params.iter() {
                if has_type_var(&p.ty) {
                    return Err(format!(
                        "line {_line}: '{name}' uses a type parameter in a function; type parameters only work in kind declarations for now"
                    ));
                }
                scope.insert(
                    p.name.clone(),
                    Scoped {
                        ty: Some(p.ty.clone()),
                        constant: false,
                        global: false,
                    },
                );
            }
            let mut fresh: Option<Ty> = None;
            infer_stmts(body, &mut scope, &sigs, &mut fresh, true, 0)?;
            if fresh.is_some() {
                saw_return.insert((*name).clone(), true);
            }
            if fresh.is_some() && fresh != rets[*name] {
                rets.insert((*name).clone(), fresh);
                changed = true;
            }
        }
        if !changed {
            break;
        }
        sigs = build_sigs(&defs, &rets);
        add_kinds(&mut sigs, &kinds);
    }

    // Top-level statements, with their own scope; functions were checked above
    // with every global in view.
    let mut scope: Scope = HashMap::new();
    let mut stray: Option<Ty> = None;
    for stmt in &program.stmts {
        if matches!(stmt, Stmt::FuncDef { .. } | Stmt::KindDef { .. }) {
            continue;
        }
        infer_stmts(
            std::slice::from_ref(stmt),
            &mut scope,
            &sigs,
            &mut stray,
            false,
            0,
        )?;
    }

    let mut out = HashMap::new();
    for (name, params, _body, line) in &defs {
        let ret = match rets[*name].clone() {
            Some(t) => t,
            None if saw_return[*name] => {
                return Err(format!(
                    "line {line}: I can't work out what '{name}' gives back — its 'give back' depends only on calls I can't type"
                ))
            }
            None => Ty::Nothing,
        };
        out.insert(
            (*name).clone(),
            Sig {
                params: params.iter().map(|p| p.ty.clone()).collect(),
                borrowed: params.iter().map(|p| p.borrowed).collect(),
                ret,
                kind: None,
            },
        );
    }
    for (name, params, fields, _) in &kinds {
        out.insert(
            (*name).clone(),
            Sig {
                params: fields.iter().map(|f| f.ty.clone()).collect(),
                borrowed: vec![false; fields.len()],
                ret: Ty::Record(
                    (*name).clone(),
                    params.iter().map(|p| Ty::Var((*p).clone())).collect(),
                ),
                kind: Some(KindInfo {
                    params: (*params).clone(),
                    fields: (*fields).clone(),
                }),
            },
        );
    }
    Ok(out)
}

/// Add a constructor signature for every kind to an inference table.
fn add_kinds(sigs: &mut Sigs, kinds: &[(&String, &Vec<String>, &Vec<Param>, usize)]) {
    for (name, params, fields, _) in kinds {
        sigs.insert(
            (*name).clone(),
            SigInfer {
                params: fields.iter().map(|f| f.ty.clone()).collect(),
                ret: Some(Ty::Record(
                    (*name).clone(),
                    params.iter().map(|p| Ty::Var((*p).clone())).collect(),
                )),
                kind: Some(KindInfo {
                    params: (*params).clone(),
                    fields: (*fields).clone(),
                }),
            },
        );
    }
}

/// The names a function body can see from the top level: every `let` and
/// `constant` declared there. Their kinds are inferred in source order with
/// the signatures known so far, so a global that calls a function resolves on
/// a later pass.
fn global_scope(stmts: &[Stmt], sigs: &Sigs) -> Result<Scope, String> {
    let mut scope = Scope::new();
    for stmt in stmts {
        if matches!(stmt, Stmt::FuncDef { .. } | Stmt::KindDef { .. }) {
            continue;
        }
        match stmt {
            Stmt::Let { name, value, line } => {
                if scope.contains_key(name) {
                    return Err(at(
                        *line,
                        format!("'{name}' already exists — use 'set {name} to ...' to change it"),
                    ));
                }
                let ty = type_of(value, &scope, sigs).map_err(|m| at(*line, m))?;
                scope.insert(
                    name.clone(),
                    Scoped {
                        ty,
                        constant: false,
                        global: true,
                    },
                );
            }
            Stmt::Const { name, value, line } => {
                if scope.contains_key(name) {
                    return Err(at(*line, format!("'{name}' already exists")));
                }
                let ty = type_of(value, &scope, sigs).map_err(|m| at(*line, m))?;
                scope.insert(
                    name.clone(),
                    Scoped {
                        ty,
                        constant: true,
                        global: true,
                    },
                );
            }
            _ => {}
        }
    }
    Ok(scope)
}

fn build_sigs(
    defs: &[(&String, &Vec<Param>, &Vec<Stmt>, usize)],
    rets: &HashMap<String, Option<Ty>>,
) -> Sigs {
    defs.iter()
        .map(|(name, params, ..)| {
            (
                (*name).clone(),
                SigInfer {
                    params: params.iter().map(|p| p.ty.clone()).collect(),
                    ret: rets[*name].clone(),
                    kind: None,
                },
            )
        })
        .collect()
}

fn infer_stmts(
    stmts: &[Stmt],
    scope: &mut Scope,
    sigs: &Sigs,
    out: &mut Option<Ty>,
    allow_return: bool,
    loops: usize,
) -> Result<(), String> {
    for stmt in stmts {
        match stmt {
            Stmt::Say(e, line) => {
                let t = type_of(e, scope, sigs).map_err(|m| at(*line, m))?;
                if t == Some(Ty::Nothing) {
                    return Err(at(
                        *line,
                        "that function doesn't give anything back, so there's nothing to say"
                            .into(),
                    ));
                }
            }
            Stmt::Let { name, value, line } => {
                if scope.get(name).is_some_and(|old| !old.global) {
                    return Err(at(
                        *line,
                        format!("'{name}' already exists — use 'set {name} to ...' to change it"),
                    ));
                }
                let t = type_of(value, scope, sigs).map_err(|m| at(*line, m))?;
                scope.insert(
                    name.clone(),
                    Scoped {
                        ty: t,
                        constant: false,
                        global: false,
                    },
                );
            }
            Stmt::Const { name, value, line } => {
                if scope.get(name).is_some_and(|old| !old.global) {
                    return Err(at(*line, format!("'{name}' already exists")));
                }
                let t = type_of(value, scope, sigs).map_err(|m| at(*line, m))?;
                scope.insert(
                    name.clone(),
                    Scoped {
                        ty: t,
                        constant: true,
                        global: false,
                    },
                );
            }
            Stmt::Set { name, value, line } => {
                let old = scope
                    .get(name)
                    .cloned()
                    .ok_or_else(|| at(*line, format!("I don't know a thing called '{name}'")))?;
                if old.constant {
                    return Err(at(
                        *line,
                        format!("'{name}' is a constant — it can't be changed with 'set'"),
                    ));
                }
                let t = type_of(value, scope, sigs).map_err(|m| at(*line, m))?;
                if let (Some(a), Some(b)) = (&old.ty, &t) {
                    if a != b {
                        return Err(at(
                            *line,
                            format!("'{name}' holds {a}, but that's {b} — Rusk won't change a thing's kind"),
                        ));
                    }
                }
                scope.insert(
                    name.clone(),
                    Scoped {
                        ty: t.or(old.ty),
                        constant: false,
                        global: old.global,
                    },
                );
            }
            Stmt::SetItem {
                index,
                array,
                value,
                line,
            } => {
                let it = type_of(index, scope, sigs).map_err(|m| at(*line, m))?;
                if let Some(t) = it {
                    if t != Ty::Int {
                        return Err(at(
                            *line,
                            format!("the item number must be a number, but this is {t}"),
                        ));
                    }
                }
                let at_ = type_of(array, scope, sigs).map_err(|m| at(*line, m))?;
                let elem = match at_ {
                    Some(Ty::Array(elem)) => Some(elem),
                    Some(t) => {
                        return Err(at(
                            *line,
                            format!("'set item' needs a list, but this is {t}"),
                        ))
                    }
                    None => None,
                };
                let vt = type_of(value, scope, sigs).map_err(|m| at(*line, m))?;
                if let (Some(elem), Some(vt)) = (elem, vt) {
                    if vt != elem.ty() {
                        return Err(at(
                            *line,
                            format!("this list holds {}, but the new item is {vt}", elem.ty()),
                        ));
                    }
                }
            }
            Stmt::SetField {
                record,
                name,
                value,
                line,
            } => {
                let field =
                    record_field_type(record, name, scope, sigs).map_err(|m| at(*line, m))?;
                let vt = type_of(value, scope, sigs).map_err(|m| at(*line, m))?;
                if let (Some(field), Some(vt)) = (field, vt) {
                    if vt != field {
                        return Err(at(
                            *line,
                            format!("field '{name}' holds {field}, but the new value is {vt}"),
                        ));
                    }
                }
            }
            Stmt::AddTo { value, name, line } => {
                let old = scope
                    .get(name)
                    .cloned()
                    .ok_or_else(|| at(*line, format!("I don't know a thing called '{name}'")))?;
                if old.constant {
                    return Err(at(
                        *line,
                        format!("'{name}' is a constant — it can't be grown"),
                    ));
                }
                let elem = match old.ty {
                    Some(Ty::Array(elem)) => Some(elem),
                    Some(t) => {
                        return Err(at(
                            *line,
                            format!("'add' needs a list, but '{name}' holds {t}"),
                        ))
                    }
                    None => None,
                };
                let vt = type_of(value, scope, sigs).map_err(|m| at(*line, m))?;
                if let (Some(elem), Some(vt)) = (elem, vt) {
                    if vt != elem.ty() {
                        return Err(at(
                            *line,
                            format!("this list holds {}, but the new item is {vt}", elem.ty()),
                        ));
                    }
                }
            }
            Stmt::Remove { index, name, line } => {
                if let Some(index) = index {
                    let it = type_of(index, scope, sigs).map_err(|m| at(*line, m))?;
                    if let Some(t) = it {
                        if t != Ty::Int {
                            return Err(at(
                                *line,
                                format!("the item number must be a number, but this is {t}"),
                            ));
                        }
                    }
                }
                let old = scope
                    .get(name)
                    .cloned()
                    .ok_or_else(|| at(*line, format!("I don't know a thing called '{name}'")))?;
                if old.constant {
                    return Err(at(
                        *line,
                        format!("'{name}' is a constant — it can't be changed"),
                    ));
                }
                match old.ty {
                    Some(Ty::Array(_)) | None => {}
                    Some(t) => {
                        return Err(at(
                            *line,
                            format!("'remove' needs a list, but '{name}' holds {t}"),
                        ))
                    }
                }
            }
            Stmt::Expr(e, line) => {
                type_of(e, scope, sigs).map_err(|m| at(*line, m))?;
            }
            Stmt::Warn(e, line) => {
                let t = type_of(e, scope, sigs).map_err(|m| at(*line, m))?;
                if t == Some(Ty::Nothing) {
                    return Err(at(
                        *line,
                        "that function doesn't give anything back, so there's nothing to warn about"
                            .into(),
                    ));
                }
            }
            Stmt::Stop(e, line) => {
                let t = type_of(e, scope, sigs).map_err(|m| at(*line, m))?;
                if let Some(t) = t {
                    if t != Ty::Int {
                        return Err(at(
                            *line,
                            format!("'stop with' needs an exit code as a number, but this is {t}"),
                        ));
                    }
                }
            }
            Stmt::WriteOut { text, line } => {
                let t = type_of(text, scope, sigs).map_err(|m| at(*line, m))?;
                if let Some(t) = t {
                    if t != Ty::Str {
                        return Err(at(*line, format!("'write' needs text, but this is {t}")));
                    }
                }
            }
            Stmt::WriteFile { text, path, line } => {
                for (what, e) in [("text", text), ("path", path)] {
                    let t = type_of(e, scope, sigs).map_err(|m| at(*line, m))?;
                    if let Some(t) = t {
                        if t != Ty::Str {
                            return Err(at(
                                *line,
                                format!(
                                    "'write ... to file' needs {what} as text, but this is {t}"
                                ),
                            ));
                        }
                    }
                }
            }
            Stmt::MakeDirectory { path, line } => {
                infer_text_path(path, "make directory", scope, sigs, *line)?;
            }
            Stmt::RemoveFile { path, line } => {
                infer_text_path(path, "remove file", scope, sigs, *line)?;
            }
            Stmt::RemoveDirectory { path, line } => {
                infer_text_path(path, "remove directory", scope, sigs, *line)?;
            }
            Stmt::RenamePath { from, to, line } => {
                infer_text_path(from, "rename", scope, sigs, *line)?;
                infer_text_path(to, "rename", scope, sigs, *line)?;
            }
            Stmt::Send { text, socket, line } => {
                infer_text_path(text, "send", scope, sigs, *line)?;
                infer_number(socket, "send", "a connection number", scope, sigs, *line)?;
            }
            Stmt::Close { socket, line } => {
                infer_number(socket, "close", "a connection number", scope, sigs, *line)?;
            }
            Stmt::SetByte {
                address,
                value,
                line,
            } => {
                infer_number(address, "set byte", "an address", scope, sigs, *line)?;
                infer_number(value, "set byte", "a byte value", scope, sigs, *line)?;
            }
            Stmt::SetNumber {
                address,
                value,
                line,
            } => {
                infer_number(address, "set number", "an address", scope, sigs, *line)?;
                infer_number(value, "set number", "a number", scope, sigs, *line)?;
            }
            Stmt::FlushCode {
                address,
                count,
                line,
            } => {
                infer_number(address, "make code ready", "an address", scope, sigs, *line)?;
                infer_number(count, "make code ready", "a byte count", scope, sigs, *line)?;
            }
            Stmt::RawTerminal { .. } => {}
            Stmt::GuiShow(window, line) => {
                infer_number(
                    window,
                    "show simple window",
                    "a window number",
                    scope,
                    sigs,
                    *line,
                )?;
            }
            Stmt::GuiSetText {
                control,
                text,
                line,
            } => {
                infer_number(
                    control,
                    "set simple text",
                    "a control number",
                    scope,
                    sigs,
                    *line,
                )?;
                infer_text_path(text, "set simple text", scope, sigs, *line)?;
            }
            Stmt::GuiMessage(text, line) => {
                infer_text_path(text, "show simple message", scope, sigs, *line)?;
            }
            Stmt::GuiPump(_) | Stmt::GuiClose(_) => {}
            Stmt::If {
                cond,
                then,
                other,
                line,
            } => {
                let t = type_of(cond, scope, sigs).map_err(|m| at(*line, m))?;
                if let Some(t) = t {
                    if t != Ty::Bool {
                        return Err(at(
                            *line,
                            format!(
                                "'if' needs a condition that is true or false, but this is {t}"
                            ),
                        ));
                    }
                }
                infer_stmts(then, scope, sigs, out, allow_return, loops)?;
                infer_stmts(other, scope, sigs, out, allow_return, loops)?;
            }
            Stmt::Repeat { count, body, line } => {
                let t = type_of(count, scope, sigs).map_err(|m| at(*line, m))?;
                if let Some(t) = t {
                    if t != Ty::Int {
                        return Err(at(
                            *line,
                            format!("'repeat' needs a number, but the count is {t}"),
                        ));
                    }
                }
                infer_stmts(body, scope, sigs, out, allow_return, loops + 1)?;
            }
            Stmt::While { cond, body, line } => {
                let t = type_of(cond, scope, sigs).map_err(|m| at(*line, m))?;
                if let Some(t) = t {
                    if t != Ty::Bool {
                        return Err(at(
                            *line,
                            format!(
                                "'while' needs a condition that is true or false, but this is {t}"
                            ),
                        ));
                    }
                }
                infer_stmts(body, scope, sigs, out, allow_return, loops + 1)?;
            }
            Stmt::ForEach {
                name,
                from,
                to,
                body,
                line,
            } => {
                for (what, e) in [("start", from), ("end", to)] {
                    let t = type_of(e, scope, sigs).map_err(|m| at(*line, m))?;
                    if let Some(t) = t {
                        if t != Ty::Int {
                            return Err(at(
                                *line,
                                format!("the {what} of a 'for each' range must be a number, but this is {t}"),
                            ));
                        }
                    }
                }
                let previous = scope.insert(
                    name.clone(),
                    Scoped {
                        ty: Some(Ty::Int),
                        constant: false,
                        global: false,
                    },
                );
                infer_stmts(body, scope, sigs, out, allow_return, loops + 1)?;
                match previous {
                    Some(t) => {
                        scope.insert(name.clone(), t);
                    }
                    None => {
                        scope.remove(name);
                    }
                }
            }
            Stmt::ForEachIn {
                name,
                array,
                body,
                line,
            } => {
                let t = type_of(array, scope, sigs).map_err(|m| at(*line, m))?;
                let elem = match t {
                    Some(Ty::Array(elem)) => Some(elem),
                    Some(t) => {
                        return Err(at(
                            *line,
                            format!("'for each ... in' needs a list, but this is {t}"),
                        ))
                    }
                    None => None,
                };
                let previous = scope.insert(
                    name.clone(),
                    Scoped {
                        ty: elem.map(|e| e.ty()),
                        constant: false,
                        global: false,
                    },
                );
                infer_stmts(body, scope, sigs, out, allow_return, loops + 1)?;
                match previous {
                    Some(t) => {
                        scope.insert(name.clone(), t);
                    }
                    None => {
                        scope.remove(name);
                    }
                }
            }
            Stmt::GiveBack(e, line) => {
                if !allow_return {
                    return Err(at(
                        *line,
                        "'give back' only works inside a function".to_string(),
                    ));
                }
                let t = type_of(e, scope, sigs).map_err(|m| at(*line, m))?;
                if let Some(t) = t {
                    match out {
                        Some(old) if *old != t => {
                            return Err(at(
                                *line,
                                format!(
                                    "this function gives back {old} elsewhere, but here it's {t}"
                                ),
                            ))
                        }
                        _ => *out = Some(t),
                    }
                }
            }
            Stmt::Break(line) => {
                if loops == 0 {
                    return Err(at(*line, "'break' only works inside a loop".to_string()));
                }
            }
            Stmt::Continue(line) => {
                if loops == 0 {
                    return Err(at(*line, "'continue' only works inside a loop".to_string()));
                }
            }
            Stmt::FuncDef { line, .. } => {
                return Err(at(
                    *line,
                    "functions have to live at the top level, not inside a block".to_string(),
                ))
            }
            Stmt::KindDef { line, .. } => {
                return Err(at(
                    *line,
                    "kinds have to live at the top level, not inside a block".to_string(),
                ))
            }
            Stmt::Import { line, .. } => {
                return Err(at(
                    *line,
                    "this import wasn't resolved — imports only work at the top level".to_string(),
                ))
            }
            Stmt::Export { line, .. } => {
                return Err(at(
                    *line,
                    "this export wasn't resolved — exports only work at the top level".to_string(),
                ))
            }
        }
    }
    Ok(())
}

fn infer_text_path(
    e: &Expr,
    what: &str,
    scope: &Scope,
    sigs: &Sigs,
    line: usize,
) -> Result<(), String> {
    let t = type_of(e, scope, sigs).map_err(|m| at(line, m))?;
    if let Some(t) = t {
        if t != Ty::Str {
            return Err(at(
                line,
                format!("'{what}' needs a path as text, but this is {t}"),
            ));
        }
    }
    Ok(())
}

fn infer_number(
    e: &Expr,
    what: &str,
    expected: &str,
    scope: &Scope,
    sigs: &Sigs,
    line: usize,
) -> Result<(), String> {
    let t = type_of(e, scope, sigs).map_err(|m| at(line, m))?;
    if let Some(t) = t {
        if t != Ty::Int {
            return Err(at(
                line,
                format!("'{what}' needs {expected}, but this is {t}"),
            ));
        }
    }
    Ok(())
}

/// The kind of one field of a record expression, checking that the record has
/// that field. `None` means the record's kind is not known yet.
fn record_field_type(
    record: &Expr,
    name: &str,
    scope: &Scope,
    sigs: &Sigs,
) -> Result<Option<Ty>, String> {
    let t = type_of(record, scope, sigs)?;
    let (kind, args) = match t {
        Some(Ty::Record(kind, args)) => (kind, args),
        Some(other) => return Err(format!("'field' needs a record, but this is {other}")),
        None => return Ok(None),
    };
    let Some(sig) = sigs.get(&kind) else {
        return Err(format!("I don't know a kind called '{kind}'"));
    };
    let Some(info) = &sig.kind else {
        return Err(format!("'{kind}' is not a kind"));
    };
    if args.len() != info.params.len() {
        return Err(format!(
            "'{kind}' needs {} type argument{}, but got {}",
            info.params.len(),
            if info.params.len() == 1 { "" } else { "s" },
            args.len()
        ));
    }
    let subst: HashMap<String, Ty> = info.params.iter().cloned().zip(args).collect();
    for field in &info.fields {
        if field.name == name {
            return Ok(Some(substitute(&field.ty, &subst)));
        }
    }
    Err(format!("'{kind}' has no field called '{name}'"))
}

/// True when a kind still contains an unfilled type parameter.
pub fn has_type_var(ty: &Ty) -> bool {
    match ty {
        Ty::Var(_) => true,
        Ty::Record(_, args) => args.iter().any(has_type_var),
        _ => false,
    }
}

/// Fill type parameters in with the types a call worked out.
pub fn substitute(ty: &Ty, subst: &HashMap<String, Ty>) -> Ty {
    match ty {
        Ty::Var(name) => subst.get(name).cloned().unwrap_or_else(|| ty.clone()),
        Ty::Record(name, args) => Ty::Record(
            name.clone(),
            args.iter().map(|arg| substitute(arg, subst)).collect(),
        ),
        other => other.clone(),
    }
}

/// Match an expected kind (which may contain type parameters) against the
/// kind an argument actually has, extending `subst`.
pub fn unify(expected: &Ty, actual: &Ty, subst: &mut HashMap<String, Ty>) -> Result<(), String> {
    match expected {
        Ty::Var(name) => match subst.get(name).cloned() {
            Some(bound) => unify(&bound, actual, subst)
                .map_err(|_| format!("'{name}' can't be both {bound} and {actual}")),
            None => {
                subst.insert(name.clone(), actual.clone());
                Ok(())
            }
        },
        Ty::Record(name, args) => match actual {
            Ty::Record(other, actual_args) if name == other && args.len() == actual_args.len() => {
                for (want, got) in args.iter().zip(actual_args) {
                    unify(want, got, subst)?;
                }
                Ok(())
            }
            _ => Err(format!("this needs {expected}, but got {actual}")),
        },
        _ => {
            if expected == actual {
                Ok(())
            } else {
                Err(format!("this needs {expected}, but got {actual}"))
            }
        }
    }
}

fn type_of(e: &Expr, scope: &Scope, sigs: &Sigs) -> Result<Option<Ty>, String> {
    match e {
        Expr::Int(_) => Ok(Some(Ty::Int)),
        Expr::Float(_) => Ok(Some(Ty::Float)),
        Expr::Str(_) => Ok(Some(Ty::Str)),
        Expr::Bool(_) => Ok(Some(Ty::Bool)),
        Expr::Var(name) => {
            if let Some(t) = scope.get(name) {
                return Ok(t.ty.clone());
            }
            if let Some(sig) = sigs.get(name) {
                if sig.kind.is_some() {
                    return Err(format!(
                        "'{name}' is a kind — make one with '{name} with ...'"
                    ));
                }
                if !sig.params.is_empty() {
                    return Err(format!(
                        "'{name}' needs {} thing{} — call it with 'with ...'",
                        sig.params.len(),
                        if sig.params.len() == 1 { "" } else { "s" }
                    ));
                }
                return Ok(sig.ret.clone());
            }
            Err(format!(
                "I don't know a thing called '{name}' — declare it with 'let {name} be ...' first"
            ))
        }
        Expr::Call(name, args) => {
            let Some(sig) = sigs.get(name) else {
                // A function value kept in a variable can be called the
                // ordinary way too: `f with 1` means `call f with 1`.
                if let Some(Scoped {
                    ty: Some(Ty::Func(ft)),
                    ..
                }) = scope.get(name)
                {
                    return type_dynamic_call(name, ft.as_ref(), args, scope, sigs);
                }
                return Err(format!("I don't know a function called '{name}'"));
            };
            if args.len() != sig.params.len() {
                return Err(format!(
                    "'{name}' takes {} thing{}, but got {}",
                    sig.params.len(),
                    if sig.params.len() == 1 { "" } else { "s" },
                    args.len()
                ));
            }
            if let Some(info) = &sig.kind {
                // A kind's constructor fills in its type parameters from the
                // argument kinds.
                let mut subst: HashMap<String, Ty> = HashMap::new();
                for (i, arg) in args.iter().enumerate() {
                    let got = type_of(arg, scope, sigs)?;
                    if let Some(got) = got {
                        unify(&sig.params[i], &got, &mut subst)
                            .map_err(|m| format!("argument {} of '{name}': {m}", i + 1))?;
                    }
                }
                let mut type_args = Vec::new();
                for param in &info.params {
                    match subst.get(param) {
                        Some(found) => type_args.push(found.clone()),
                        None => {
                            return Err(format!(
                                "I can't work out what '{param}' is from these arguments; use one of them in a field"
                            ))
                        }
                    }
                }
                return Ok(Some(Ty::Record(name.clone(), type_args)));
            }
            for (i, arg) in args.iter().enumerate() {
                let got = type_of(arg, scope, sigs)?;
                if let Some(got) = got {
                    if got != sig.params[i] {
                        return Err(format!(
                            "argument {} of '{name}' should be {}, but this is {got}",
                            i + 1,
                            sig.params[i]
                        ));
                    }
                }
            }
            Ok(sig.ret.clone())
        }
        Expr::CallValue { func, args } => {
            let ft = match type_of(func, scope, sigs)? {
                Some(Ty::Func(ft)) => ft,
                Some(Ty::Nothing) => {
                    return Err("there's nothing here to call — that gives nothing back".to_string())
                }
                Some(t) => {
                    return Err(format!("'call' needs a function value, but this is {t}"));
                }
                None => return Ok(None),
            };
            type_dynamic_call("this function value", &ft, args, scope, sigs)
        }
        Expr::FuncRef(name) => {
            let Some(sig) = sigs.get(name) else {
                return Err(format!("I don't know a function called '{name}'"));
            };
            if sig.kind.is_some() {
                return Err(format!("'{name}' is a kind, not a function"));
            }
            if sig.params.len() > MAX_PARAMS {
                return Err(format!(
                    "a function can't take more than {MAX_PARAMS} things"
                ));
            }
            let Some(ret) = sig.ret.clone() else {
                return Ok(None);
            };
            if ret == Ty::Nothing {
                return Err(format!(
                    "'{name}' gives nothing back, so it can't be used as a function value"
                ));
            }
            Ok(Some(Ty::Func(Rc::new(FuncTy {
                params: sig.params.clone(),
                ret,
            }))))
        }
        Expr::Lambda { params, body } => {
            if params.len() > MAX_PARAMS {
                return Err(format!(
                    "a function value can't take more than {MAX_PARAMS} things"
                ));
            }
            let mut inner = scope.clone();
            for param in params {
                inner.insert(
                    param.name.clone(),
                    Scoped {
                        ty: Some(param.ty.clone()),
                        constant: false,
                        global: false,
                    },
                );
            }
            let mut out = None;
            infer_stmts(body, &mut inner, sigs, &mut out, true, 0)?;
            let ret = match out {
                Some(t) => t,
                None if has_give_back(body) => return Ok(None),
                None => Ty::Nothing,
            };
            let params = params.iter().map(|p| p.ty.clone()).collect();
            Ok(Some(Ty::Func(Rc::new(FuncTy { params, ret }))))
        }
        Expr::View(inner) => match type_of(inner, scope, sigs)? {
            Some(Ty::Nothing) => Err("there's nothing to view".to_string()),
            other => Ok(other),
        },
        Expr::Length(inner) => {
            let t = type_of(inner, scope, sigs)?;
            match t {
                None => Ok(None),
                Some(Ty::Str) | Some(Ty::Array(_)) => Ok(Some(Ty::Int)),
                Some(t) => Err(format!(
                    "'length of' counts the letters in text or the items in a list, but this is {t}"
                )),
            }
        }
        Expr::Letter(index, text) => {
            let it = type_of(index, scope, sigs)?;
            let tt = type_of(text, scope, sigs)?;
            if let Some(t) = &it {
                if *t != Ty::Int {
                    return Err(format!(
                        "the letter number must be a number, but this is {t}"
                    ));
                }
            }
            if let Some(t) = &tt {
                if *t != Ty::Str {
                    return Err(format!("'letter ... of' needs text, but this is {t}"));
                }
            }
            if it.is_none() || tt.is_none() {
                return Ok(None);
            }
            Ok(Some(Ty::Str))
        }
        Expr::Part { text, from, to } => {
            let tt = type_of(text, scope, sigs)?;
            if let Some(t) = &tt {
                if *t != Ty::Str {
                    return Err(format!("'part ... of' needs text, but this is {t}"));
                }
            }
            let mut unknown = tt.is_none();
            for (what, e) in [("start", from), ("end", to)] {
                let t = type_of(e, scope, sigs)?;
                if let Some(t) = t {
                    if t != Ty::Int {
                        return Err(format!(
                            "the {what} of a 'part ... of' must be a number, but this is {t}"
                        ));
                    }
                } else {
                    unknown = true;
                }
            }
            if unknown {
                return Ok(None);
            }
            Ok(Some(Ty::Str))
        }
        Expr::Array(items) => {
            if items.is_empty() {
                return Err(
                    "an empty list needs a kind — write 'an empty list of numbers', 'an empty list of text', or 'an empty list of truth values'"
                        .to_string(),
                );
            }
            let mut elem: Option<Elem> = None;
            let mut unknown = false;
            for item in items {
                match type_of(item, scope, sigs)? {
                    None => unknown = true,
                    Some(Ty::Nothing) => {
                        return Err("nothing can go in a list".to_string());
                    }
                    Some(t) => {
                        let Some(this) = Elem::from_ty(&t) else {
                            return Err(format!(
                                "a list holds numbers, text, or truth values, and {t} isn't supported yet"
                            ));
                        };
                        if let Some(old) = &elem {
                            if *old != this {
                                return Err(format!(
                                    "this list mixes {} and {} — a list holds one kind of thing",
                                    old.ty(),
                                    this.ty()
                                ));
                            }
                        }
                        elem = Some(this);
                    }
                }
            }
            if unknown {
                return Ok(None);
            }
            Ok(elem.map(Ty::Array))
        }
        Expr::EmptyArray(elem) => Ok(Some(Ty::Array(elem.clone()))),
        Expr::Copy(inner) => {
            let t = type_of(inner, scope, sigs)?;
            match t {
                Some(Ty::Nothing) => {
                    Err("there's nothing to copy — that function gives nothing back".to_string())
                }
                other => Ok(other),
            }
        }
        Expr::Field { record, name } => record_field_type(record, name, scope, sigs),
        Expr::ToDecimal(inner) => {
            let t = type_of(inner, scope, sigs)?;
            match t {
                Some(Ty::Int) | Some(Ty::Float) => Ok(Some(Ty::Float)),
                Some(t) => Err(format!("'decimal of' needs a number, but this is {t}")),
                None => Ok(None),
            }
        }
        Expr::ToWhole(inner) | Expr::ToRounded(inner) => {
            let t = type_of(inner, scope, sigs)?;
            match t {
                Some(Ty::Int) | Some(Ty::Float) => Ok(Some(Ty::Int)),
                Some(t) => Err(format!("'whole of' needs a number, but this is {t}")),
                None => Ok(None),
            }
        }
        Expr::Argument(index) => {
            let t = type_of(index, scope, sigs)?;
            if let Some(t) = t {
                if t != Ty::Int {
                    return Err(format!(
                        "the argument number must be a number, but this is {t}"
                    ));
                }
            }
            Ok(Some(Ty::Str))
        }
        Expr::ArgCount => Ok(Some(Ty::Int)),
        Expr::Environment(name) => {
            let t = type_of(name, scope, sigs)?;
            if let Some(t) = t {
                if t != Ty::Str {
                    return Err(format!(
                        "'environment' needs a variable name as text, but this is {t}"
                    ));
                }
            }
            Ok(Some(Ty::Str))
        }
        Expr::ReadLine | Expr::ReadAll => Ok(Some(Ty::Str)),
        Expr::ReadFile(path) => {
            let t = type_of(path, scope, sigs)?;
            if let Some(t) = t {
                if t != Ty::Str {
                    return Err(format!("'read file' needs a path as text, but this is {t}"));
                }
            }
            Ok(Some(Ty::Str))
        }
        Expr::ListDirectory(path) => {
            let t = type_of(path, scope, sigs)?;
            if let Some(t) = t {
                if t != Ty::Str {
                    return Err(format!(
                        "'list directory' needs a path as text, but this is {t}"
                    ));
                }
            }
            Ok(Some(Ty::Array(Elem::STR)))
        }
        Expr::FileExists(path) => {
            let t = type_of(path, scope, sigs)?;
            if let Some(t) = t {
                if t != Ty::Str {
                    return Err(format!(
                        "'file exists' needs a path as text, but this is {t}"
                    ));
                }
            }
            Ok(Some(Ty::Bool))
        }
        Expr::AllArguments => Ok(Some(Ty::Array(Elem::STR))),
        Expr::RunCommand(command) => {
            let t = type_of(command, scope, sigs)?;
            if let Some(t) = t {
                if t != Ty::Str {
                    return Err(format!(
                        "'run command' needs the command as text, but this is {t}"
                    ));
                }
            }
            Ok(Some(Ty::Int))
        }
        Expr::Connect { host, port } => {
            let t = type_of(host, scope, sigs)?;
            if let Some(t) = t {
                if t != Ty::Str {
                    return Err(format!("'connect' needs a host as text, but this is {t}"));
                }
            }
            let t = type_of(port, scope, sigs)?;
            if let Some(t) = t {
                if t != Ty::Int {
                    return Err(format!(
                        "'connect' needs a port as a number, but this is {t}"
                    ));
                }
            }
            Ok(Some(Ty::Int))
        }
        Expr::Listen(port) => {
            let t = type_of(port, scope, sigs)?;
            if let Some(t) = t {
                if t != Ty::Int {
                    return Err(format!(
                        "'listen' needs a port as a number, but this is {t}"
                    ));
                }
            }
            Ok(Some(Ty::Int))
        }
        Expr::Accept(listener) => {
            let t = type_of(listener, scope, sigs)?;
            if let Some(t) = t {
                if t != Ty::Int {
                    return Err(format!(
                        "'accept' needs a listener as a number, but this is {t}"
                    ));
                }
            }
            Ok(Some(Ty::Int))
        }
        Expr::ReadFrom { socket, .. } => {
            let t = type_of(socket, scope, sigs)?;
            if let Some(t) = t {
                if t != Ty::Int {
                    return Err(format!(
                        "'read ... from' needs a connection as a number, but this is {t}"
                    ));
                }
            }
            Ok(Some(Ty::Str))
        }
        Expr::WaitFor { socket, millis } => {
            let t = type_of(socket, scope, sigs)?;
            if let Some(t) = t {
                if t != Ty::Int {
                    return Err(format!(
                        "'wait for' needs a descriptor as a number, but this is {t}"
                    ));
                }
            }
            let t = type_of(millis, scope, sigs)?;
            if let Some(t) = t {
                if t != Ty::Int {
                    return Err(format!(
                        "'wait for' needs the timeout as a number, but this is {t}"
                    ));
                }
            }
            Ok(Some(Ty::Int))
        }
        Expr::WaitAny {
            descriptors,
            millis,
        } => {
            let t = type_of(descriptors, scope, sigs)?;
            if let Some(t) = t {
                if t != Ty::Array(Elem::INT) {
                    return Err(format!(
                        "'wait for one of' needs a list of numbers, but this is {t}"
                    ));
                }
            }
            let t = type_of(millis, scope, sigs)?;
            if let Some(t) = t {
                if t != Ty::Int {
                    return Err(format!(
                        "'wait for one of' needs the timeout as a number, but this is {t}"
                    ));
                }
            }
            Ok(Some(Ty::Int))
        }
        Expr::ReadUpTo { socket, count } => {
            let t = type_of(socket, scope, sigs)?;
            if let Some(t) = t {
                if t != Ty::Int {
                    return Err(format!(
                        "'read up to' needs a connection as a number, but this is {t}"
                    ));
                }
            }
            let t = type_of(count, scope, sigs)?;
            if let Some(t) = t {
                if t != Ty::Int {
                    return Err(format!(
                        "'read up to' needs a byte count as a number, but this is {t}"
                    ));
                }
            }
            Ok(Some(Ty::Str))
        }
        Expr::MapCode(count) => {
            let t = type_of(count, scope, sigs)?;
            if let Some(t) = t {
                if t != Ty::Int {
                    return Err(format!(
                        "'reserve' needs a size as a number, but this is {t}"
                    ));
                }
            }
            Ok(Some(Ty::Int))
        }
        Expr::ByteAt(address) => {
            let t = type_of(address, scope, sigs)?;
            if let Some(t) = t {
                if t != Ty::Int {
                    return Err(format!(
                        "'byte at' needs an address as a number, but this is {t}"
                    ));
                }
            }
            Ok(Some(Ty::Int))
        }
        Expr::ByteValue(text) => {
            let t = type_of(text, scope, sigs)?;
            if let Some(t) = t {
                if t != Ty::Str {
                    return Err(format!("'byte value of' needs text, but this is {t}"));
                }
            }
            Ok(Some(Ty::Int))
        }
        Expr::NumberAt(address) => {
            let t = type_of(address, scope, sigs)?;
            if let Some(t) = t {
                if t != Ty::Int {
                    return Err(format!(
                        "'number at' needs an address as a number, but this is {t}"
                    ));
                }
            }
            Ok(Some(Ty::Int))
        }
        Expr::CallForeign { address, args } => {
            let t = type_of(address, scope, sigs)?;
            if let Some(t) = t {
                if t != Ty::Int {
                    return Err(format!(
                        "'call foreign' needs an address as a number, but this is {t}"
                    ));
                }
            }
            for arg in args {
                let t = type_of(arg, scope, sigs)?;
                if let Some(t) = t {
                    if t != Ty::Int {
                        return Err(format!("'call foreign' passes numbers, but this is {t}"));
                    }
                }
            }
            Ok(Some(Ty::Int))
        }
        Expr::ReadKey => Ok(Some(Ty::Str)),
        Expr::GuiWindow {
            title,
            width,
            height,
        } => {
            infer_text_path(title, "make simple window", scope, sigs, 0)?;
            infer_number(width, "make simple window", "a width", scope, sigs, 0)?;
            infer_number(height, "make simple window", "a height", scope, sigs, 0)?;
            Ok(Some(Ty::Int))
        }
        Expr::GuiControl {
            window,
            text,
            x,
            y,
            width,
            height,
            ..
        } => {
            infer_number(
                window,
                "add simple control",
                "a window number",
                scope,
                sigs,
                0,
            )?;
            infer_text_path(text, "add simple control", scope, sigs, 0)?;
            infer_number(x, "add simple control", "an x position", scope, sigs, 0)?;
            infer_number(y, "add simple control", "a y position", scope, sigs, 0)?;
            infer_number(width, "add simple control", "a width", scope, sigs, 0)?;
            infer_number(height, "add simple control", "a height", scope, sigs, 0)?;
            Ok(Some(Ty::Int))
        }
        Expr::GuiNextEvent => Ok(Some(Ty::Str)),
        Expr::GuiEventControl => Ok(Some(Ty::Int)),
        Expr::GuiControlText(control) => {
            infer_number(control, "simple text", "a control number", scope, sigs, 0)?;
            Ok(Some(Ty::Str))
        }
        Expr::GuiConfirm(text) => {
            infer_text_path(text, "simple confirm", scope, sigs, 0)?;
            Ok(Some(Ty::Bool))
        }
        Expr::Item(index, array) => {
            let it = type_of(index, scope, sigs)?;
            if let Some(t) = it {
                if t != Ty::Int {
                    return Err(format!("the item number must be a number, but this is {t}"));
                }
            }
            let at = type_of(array, scope, sigs)?;
            match at {
                None => Ok(None),
                Some(Ty::Array(elem)) => Ok(Some(elem.ty())),
                Some(t) => Err(format!("'item ... of' needs a list, but this is {t}")),
            }
        }
        Expr::Unary(op, inner) => {
            let t = type_of(inner, scope, sigs)?;
            match (op, t) {
                (_, None) => Ok(None),
                (UnOp::Neg, Some(Ty::Int)) => Ok(Some(Ty::Int)),
                (UnOp::Neg, Some(Ty::Float)) => Ok(Some(Ty::Float)),
                (UnOp::Neg, Some(t)) => Err(format!("'-' flips a number, but this is {t}")),
                (UnOp::Not, Some(Ty::Bool)) => Ok(Some(Ty::Bool)),
                (UnOp::Not, Some(t)) => Err(format!(
                    "'not' flips something true or false, but this is {t}"
                )),
            }
        }
        Expr::Binary(op, left, right) => {
            let lt = type_of(left, scope, sigs)?;
            let rt = type_of(right, scope, sigs)?;
            let (Some(lt), Some(rt)) = (lt, rt) else {
                return Ok(None);
            };
            if matches!(lt, Ty::Array(_)) || matches!(rt, Ty::Array(_)) {
                return Err(
                    "lists don't compare yet — compare their items one at a time".to_string(),
                );
            }
            if matches!(lt, Ty::Func(_)) || matches!(rt, Ty::Func(_)) {
                return Err(
                    "function values don't compare — call one with 'call ... with ...'".to_string(),
                );
            }
            if matches!(lt, Ty::Record(..)) || matches!(rt, Ty::Record(..)) {
                return Err("records don't compare yet".to_string());
            }
            match op {
                BinOp::Add => {
                    if lt == Ty::Int && rt == Ty::Int {
                        Ok(Some(Ty::Int))
                    } else if lt == Ty::Float && rt == Ty::Float {
                        Ok(Some(Ty::Float))
                    } else if lt == Ty::Str && rt == Ty::Str {
                        Ok(Some(Ty::Str))
                    } else if matches!((&lt, &rt), (Ty::Int, Ty::Float) | (Ty::Float, Ty::Int)) {
                        Err(
                            "'+' can't mix whole and decimal numbers yet — write 'decimal of ...' first"
                                .to_string(),
                        )
                    } else {
                        Err(format!(
                            "'+' adds numbers or joins text, but this has {lt} and {rt}"
                        ))
                    }
                }
                BinOp::Sub | BinOp::Mul | BinOp::Div => {
                    if lt == Ty::Int && rt == Ty::Int {
                        return Ok(Some(Ty::Int));
                    }
                    if lt == Ty::Float && rt == Ty::Float {
                        return Ok(Some(Ty::Float));
                    }
                    if matches!((&lt, &rt), (Ty::Int, Ty::Float) | (Ty::Float, Ty::Int)) {
                        return Err(format!(
                            "'{}' can't mix whole and decimal numbers yet — write 'decimal of ...' first",
                            op_word(*op)
                        ));
                    }
                    Err(format!(
                        "'{}' works on numbers, but this has {lt} and {rt}",
                        op_word(*op)
                    ))
                }
                BinOp::And | BinOp::Or => {
                    if lt != Ty::Bool || rt != Ty::Bool {
                        return Err(format!(
                            "'{}' joins truth values, but this has {lt} and {rt}",
                            op_word(*op)
                        ));
                    }
                    Ok(Some(Ty::Bool))
                }
                _ => {
                    if lt != rt {
                        return Err(format!("'{}' can't compare {lt} with {rt}", op_word(*op)));
                    }
                    Ok(Some(Ty::Bool))
                }
            }
        }
    }
}

/// Type a call through a function value. The full signature is known, so both
/// the number of arguments and their kinds are checked.
fn type_dynamic_call(
    name: &str,
    ft: &FuncTy,
    args: &[Expr],
    scope: &Scope,
    sigs: &Sigs,
) -> Result<Option<Ty>, String> {
    if args.len() != ft.arity() {
        return Err(format!(
            "{name} takes {} thing{}, but got {}",
            ft.arity(),
            if ft.arity() == 1 { "" } else { "s" },
            args.len()
        ));
    }
    for (i, arg) in args.iter().enumerate() {
        if let Some(t) = type_of(arg, scope, sigs)? {
            if t == Ty::Nothing {
                return Err(
                    "a function that gives nothing back can't be passed as a thing".to_string(),
                );
            }
            if t != ft.params[i] {
                return Err(format!(
                    "argument {} of {name} should be {}, but this is {t}",
                    i + 1,
                    ft.params[i]
                ));
            }
        }
    }
    Ok(Some(ft.ret.clone()))
}

/// Does a closure body return from its own level? Nested function definitions
/// and nested closures return to themselves, not to this body.
fn has_give_back(stmts: &[Stmt]) -> bool {
    stmts.iter().any(|stmt| match stmt {
        Stmt::GiveBack(..) => true,
        Stmt::If { then, other, .. } => has_give_back(then) || has_give_back(other),
        Stmt::Repeat { body, .. }
        | Stmt::While { body, .. }
        | Stmt::ForEach { body, .. }
        | Stmt::ForEachIn { body, .. } => has_give_back(body),
        _ => false,
    })
}

/// Type one expression against already-known variable kinds and signatures.
///
/// The ownership pass runs after `check`, so it knows every name's kind but
/// still needs to ask the same rules about a value. This is a thin public
/// wrapper around the ordinary checker.
pub fn type_of_with(
    e: &Expr,
    vars: &HashMap<String, Ty>,
    sigs: &HashMap<String, Sig>,
) -> Result<Option<Ty>, String> {
    let scope: Scope = vars
        .iter()
        .map(|(name, ty)| {
            (
                name.clone(),
                Scoped {
                    ty: Some(ty.clone()),
                    constant: false,
                    global: false,
                },
            )
        })
        .collect();
    let inferred: Sigs = sigs
        .iter()
        .map(|(name, sig)| {
            (
                name.clone(),
                SigInfer {
                    params: sig.params.clone(),
                    ret: Some(sig.ret.clone()),
                    kind: sig.kind.clone(),
                },
            )
        })
        .collect();
    type_of(e, &scope, &inferred)
}

fn op_word(op: BinOp) -> &'static str {
    match op {
        BinOp::Add => "+",
        BinOp::Sub => "-",
        BinOp::Mul => "*",
        BinOp::Div => "/",
        BinOp::Eq => "is",
        BinOp::NotEq => "is not",
        BinOp::Lt => "is less than",
        BinOp::LtEq => "is at most",
        BinOp::Gt => "is more than",
        BinOp::GtEq => "is at least",
        BinOp::And => "and",
        BinOp::Or => "or",
    }
}

fn at(line: usize, msg: String) -> String {
    format!("line {line}: {msg}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::lex;
    use crate::parser::parse;

    fn check_src(src: &str) -> Result<HashMap<String, Sig>, String> {
        let prog = parse(lex(src).unwrap())?;
        check(&prog)
    }

    #[test]
    fn infers_a_numeric_return() {
        let sigs = check_src("to double with n as a number:\n    give back n * 2\n").unwrap();
        assert_eq!(sigs["double"].ret, Ty::Int);
        assert_eq!(sigs["double"].params, vec![Ty::Int]);
    }

    #[test]
    fn functions_without_give_back_return_nothing() {
        let sigs = check_src("to greet with who as text:\n    say who\n").unwrap();
        assert_eq!(sigs["greet"].ret, Ty::Nothing);
    }

    #[test]
    fn recursion_is_typed_through_the_base_case() {
        let src = "\
to fact with n as a number:
    if n is at most 1:
        give back 1
    give back n * fact with n - 1
";
        let sigs = check_src(src).unwrap();
        assert_eq!(sigs["fact"].ret, Ty::Int);
    }

    #[test]
    fn arity_is_checked() {
        let src = "\
to add with a as a number and b as a number:
    give back a + b
say add with 1
";
        let err = check_src(src).unwrap_err();
        assert!(err.contains("takes 2 things"), "{err}");
    }

    #[test]
    fn argument_kinds_are_checked() {
        let src = "\
to double with n as a number:
    give back n * 2
say double with \"hi\"
";
        let err = check_src(src).unwrap_err();
        assert!(err.contains("should be a number"), "{err}");
    }

    #[test]
    fn give_back_at_top_level_is_an_error() {
        let err = check_src("give back 1\n").unwrap_err();
        assert!(err.contains("inside a function"), "{err}");
    }

    #[test]
    fn inconsistent_returns_are_an_error() {
        let src = "\
to confused with n as a number:
    if n is more than 0:
        give back 1
    give back \"no\"
";
        let err = check_src(src).unwrap_err();
        assert!(err.contains("gives back"), "{err}");
    }

    #[test]
    fn text_can_be_joined_and_compared() {
        let src = "\
let hello be \"hel\" + \"lo\"
let yes be hello is \"hello\"
say yes
";
        check_src(src).unwrap();
    }

    #[test]
    fn text_cannot_be_added_to_numbers() {
        let err = check_src("say \"a\" + 1\n").unwrap_err();
        assert!(err.contains("adds numbers or joins text"), "{err}");
    }

    #[test]
    fn while_needs_a_truth_value() {
        let err = check_src("while 1:\n    say \"x\"\n").unwrap_err();
        assert!(err.contains("'while' needs a condition"), "{err}");
    }

    #[test]
    fn for_each_needs_numbers_and_scopes_its_name() {
        let src = "\
for each n from 1 to 3:
    say n
say n
";
        let err = check_src(src).unwrap_err();
        assert!(err.contains("don't know a thing called 'n'"), "{err}");

        let err = check_src("for each n from \"a\" to 3:\n    say n\n").unwrap_err();
        assert!(err.contains("start of a 'for each' range"), "{err}");
    }

    #[test]
    fn text_operations_have_the_right_kinds() {
        let src = "\
let n be length of \"hello\"
let c be letter 1 of \"hello\"
let middle be part 2 to 4 of \"hello\"
say c + middle
";
        check_src(src).unwrap();

        let err = check_src("say length of 5\n").unwrap_err();
        assert!(err.contains("counts the letters in text"), "{err}");

        let err = check_src("say letter \"a\" of \"abc\"\n").unwrap_err();
        assert!(err.contains("letter number must be a number"), "{err}");

        let err = check_src("say part 1 to 2 of 5\n").unwrap_err();
        assert!(err.contains("'part ... of' needs text"), "{err}");
    }

    #[test]
    fn a_constant_cannot_be_changed() {
        let err = check_src("constant pi be 3\nset pi to 4\n").unwrap_err();
        assert!(err.contains("constant"), "{err}");
    }

    #[test]
    fn lists_are_homogeneous() {
        check_src("let xs be [1, 2, 3]\n").unwrap();

        let err = check_src("let xs be [1, \"two\"]\n").unwrap_err();
        assert!(err.contains("mixes"), "{err}");

        let err = check_src("let xs be [[1], [\"two\"]]\n").unwrap_err();
        assert!(err.contains("mixes"), "{err}");

        let err = check_src("let xs be []\n").unwrap_err();
        assert!(err.contains("empty list needs a kind"), "{err}");

        check_src("let xs be an empty list of truth values\n").unwrap();
    }

    #[test]
    fn lists_can_nest() {
        check_src("let xs be [[1, 2], [3], an empty list of numbers]\n").unwrap();
        check_src("let xs be [[[1]], [[2, 3]]]\n").unwrap();
        check_src("let xs be an empty list of lists of text\n").unwrap();
        check_src("let xs be an empty list of lists of lists of numbers\n").unwrap();
        check_src("let xs be [true, [false]]\n").unwrap_err();

        check_src(
            "\
to rows with xs as a list of lists of numbers:
    give back xs
let ys be rows with [[1, 2], [3]]
say length of ys
",
        )
        .unwrap();
    }

    #[test]
    fn items_have_the_list_kind() {
        let src = "\
let xs be [\"a\", \"b\"]
let s be item 1 of xs
say s + \"!\"
";
        check_src(src).unwrap();

        let err = check_src("let xs be [1, 2]\nset item 1 of xs to \"one\"\n").unwrap_err();
        assert!(err.contains("list holds a number"), "{err}");

        let err = check_src("say item 1 of 5\n").unwrap_err();
        assert!(err.contains("needs a list"), "{err}");
    }

    #[test]
    fn remove_needs_a_changeable_list_and_a_number_index() {
        check_src("let xs be [1, 2, 3]\nremove last from xs\nremove item 2 from xs\n").unwrap();
        check_src("let xs be an empty list of text\nremove last from xs\n").unwrap();

        let err = check_src("let x be 1\nremove last from x\n").unwrap_err();
        assert!(err.contains("'remove' needs a list"), "{err}");

        let err = check_src("let xs be [1]\nremove item \"one\" from xs\n").unwrap_err();
        assert!(err.contains("item number must be a number"), "{err}");

        let err = check_src("constant xs be [1]\nremove last from xs\n").unwrap_err();
        assert!(err.contains("constant"), "{err}");

        let err = check_src("remove last from xs\n").unwrap_err();
        assert!(err.contains("don't know a thing called 'xs'"), "{err}");
    }

    #[test]
    fn for_each_in_scopes_its_name_and_uses_the_item_kind() {
        let src = "\
let xs be [1, 2]
for each x in xs:
    say x * 2
say x
";
        let err = check_src(src).unwrap_err();
        assert!(err.contains("don't know a thing called 'x'"), "{err}");

        let err = check_src("for each x in 5:\n    say x\n").unwrap_err();
        assert!(err.contains("needs a list"), "{err}");
    }

    #[test]
    fn lists_can_be_parameters_and_returns() {
        let src = "\
to first_text with xs as a list of text:
    give back item 1 of xs

say first_text with [\"a\", \"b\"]
";
        check_src(src).unwrap();
    }

    #[test]
    fn borrowed_parameters_are_recorded_in_the_signature() {
        let sigs = check_src(
            "to total with xs as a view of a list of numbers:\n    give back item 1 of xs\n",
        )
        .unwrap();
        assert_eq!(sigs["total"].borrowed, vec![true]);
        assert_eq!(sigs["total"].params, vec![Ty::Array(Elem::INT)]);
    }

    #[test]
    fn function_values_and_indirect_calls_type_check() {
        let src = "\
to double with n as a number:
    give back n * 2

let f be the function double
say call f with 21
say f with 4

let add_one be a function with n as a number:
    give back n + 1

say call add_one with 41
";
        check_src(src).unwrap();
    }

    #[test]
    fn dynamic_calls_check_their_arity() {
        let src = "\
to double with n as a number:
    give back n * 2

let f be the function double
say call f
";
        let err = check_src(src).unwrap_err();
        assert!(err.contains("takes 1 thing"), "{err}");
    }

    #[test]
    fn function_values_can_be_listed_printed_and_copied() {
        let base = "\
to double with n as a number:
    give back n * 2
let f be the function double
";

        check_src(&format!("{base}let fs be [f]\n")).unwrap();
        check_src(&format!("{base}say f\n")).unwrap();
        check_src(&format!("{base}let g be copy of f\n")).unwrap();

        let err = check_src(&format!("{base}say f is f\n")).unwrap_err();
        assert!(err.contains("don't compare"), "{err}");
    }

    #[test]
    fn functions_can_give_back_functions() {
        let src = "\
to double with n as a number:
    give back n * 2

to get:
    let f be the function double
    give back f
";
        let sigs = check_src(src).unwrap();
        assert_eq!(
            sigs["get"].ret.to_string(),
            "a function taking a number giving back a number"
        );
    }

    #[test]
    fn function_parameters_are_checked() {
        let src = "\
to double with n as a number:
    give back n * 2

to apply with f as a function taking a number giving back a number and n as a number:
    give back call f with n

say apply with the function double and 2
";
        check_src(src).unwrap();

        let bad = "\
to double with n as a number:
    give back n * 2

to apply with f as a function taking text giving back a number and n as a number:
    give back call f with n
";
        let err = check_src(bad).unwrap_err();
        assert!(err.contains("should be text"), "{err}");
    }

    #[test]
    fn dynamic_calls_check_argument_kinds() {
        let src = "\
to double with n as a number:
    give back n * 2
let f be the function double
say call f with \"x\"
";
        let err = check_src(src).unwrap_err();
        assert!(err.contains("should be a number"), "{err}");
    }
}
