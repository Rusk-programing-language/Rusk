//! Ownership checking: one owner for every heap value.
//!
//! Rusk has no null and no pointers, but text and lists do live on a heap. To
//! keep that safe before the program ever runs, every text value and every list
//! has exactly one owner:
//!
//! * `let y be x` **moves** an owned value from `x` to `y`. Using `x` after
//!   that is a compile error.
//! * Passing an owned value to a function, putting it in a list, assigning it
//!   with `set`, and giving it back all move it in the same way.
//! * `copy of x` makes a fresh value and leaves `x` alone.
//! * Numbers and truth values are plain machine words, so they are copied
//!   freely and never move.
//! * A constant is read-only and cannot be moved; copy it instead.
//!
//! The checker is flow-sensitive inside a function. A value moved on every
//! path that can reach a line has been moved; a move in only one arm of an
//! `if` is treated as a move after the `if`, which is conservative but safe.
//! `give back` ends a path, so a move followed by a return does not poison the
//! path that falls through.
//!
//! This is deliberately a *single-owner* system rather than a borrow checker.
//! Since Rusk has no threads and no shared mutable references, two names can
//! never race over one value; adding threads later cannot break that invariant
//! without adding a sharing feature first. The checker also complements the
//! runtime checks for bounds, division by zero, heap exhaustion, and deep
//! recursion.

use crate::ast::*;
use crate::types::Sig;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Alive,
    Moved,
}

#[derive(Clone)]
struct Slot {
    ty: Ty,
    state: State,
    constant: bool,
    /// A view (or a closure's captured name): readable and shared, but never
    /// moved or changed.
    borrowed: bool,
    /// A top-level name seen from inside a function. A function may read and
    /// change one, but never move it: the top level keeps owning it.
    global: bool,
}

impl Slot {
    fn owned(ty: &Ty) -> bool {
        matches!(ty, Ty::Str | Ty::Array(_))
    }
}

type Scope = HashMap<String, Slot>;

/// Check every move and copy in a parsed program.
pub fn check(program: &Program, sigs: &HashMap<String, Sig>) -> Result<(), String> {
    let mut checker = Checker { sigs };

    // Walk the top level first: it declares the globals that function bodies
    // may read and change.
    let mut top = Scope::new();
    checker.block(&program.stmts, &mut top)?;

    // Function bodies have their own names. Globals stay owned by the top
    // level, so a function can read or change one but never move it.
    for stmt in &program.stmts {
        if let Stmt::FuncDef { params, body, .. } = stmt {
            let mut scope = Scope::new();
            for (name, slot) in &top {
                scope.insert(
                    name.clone(),
                    Slot {
                        ty: slot.ty.clone(),
                        state: State::Alive,
                        constant: slot.constant,
                        borrowed: false,
                        global: true,
                    },
                );
            }
            for p in params {
                scope.insert(
                    p.name.clone(),
                    Slot {
                        ty: p.ty.clone(),
                        state: State::Alive,
                        constant: false,
                        borrowed: p.borrowed,
                        global: false,
                    },
                );
            }
            checker.block(body, &mut scope)?;
        }
    }
    Ok(())
}

struct Checker<'a> {
    sigs: &'a HashMap<String, Sig>,
}

impl<'a> Checker<'a> {
    /// Analyze a sequence.
    fn block(&mut self, stmts: &[Stmt], scope: &mut Scope) -> Result<Outcome, String> {
        let mut breaks = None;
        let mut continues = None;
        for stmt in stmts {
            let out = self.stmt(stmt, scope)?;
            breaks = join_opt(breaks, out.breaks);
            continues = join_opt(continues, out.continues);
            if !out.falls {
                return Ok(Outcome {
                    falls: false,
                    breaks,
                    continues,
                });
            }
        }
        Ok(Outcome {
            falls: true,
            breaks,
            continues,
        })
    }

    fn stmt(&mut self, stmt: &Stmt, scope: &mut Scope) -> Result<Outcome, String> {
        match stmt {
            Stmt::Say(e, line) => {
                Self::line_at(*line, self.expr(e, scope, Use::Read))?;
            }
            Stmt::Let { name, value, line } => {
                let ty = self.ty_of(value, scope)?;
                let borrowed = matches!(value, Expr::View(_));
                let use_ = if borrowed { Use::Borrow } else { Use::Move };
                Self::line_at(*line, self.expr(value, scope, use_))?;
                scope.insert(
                    name.clone(),
                    Slot {
                        ty: ty.unwrap_or(Ty::Nothing),
                        state: State::Alive,
                        constant: false,
                        borrowed,
                        global: false,
                    },
                );
            }
            Stmt::Const { name, value, line } => {
                let ty = self.ty_of(value, scope)?;
                let borrowed = matches!(value, Expr::View(_));
                let use_ = if borrowed { Use::Borrow } else { Use::Move };
                Self::line_at(*line, self.expr(value, scope, use_))?;
                scope.insert(
                    name.clone(),
                    Slot {
                        ty: ty.unwrap_or(Ty::Nothing),
                        state: State::Alive,
                        constant: true,
                        borrowed,
                        global: false,
                    },
                );
            }
            Stmt::Set { name, value, line } => {
                let Some(old) = scope.get(name).cloned() else {
                    return Err(at(*line, format!("I don't know a thing called '{name}'")));
                };
                if old.constant {
                    return Err(at(
                        *line,
                        format!("'{name}' is a constant — it can't be changed with 'set'"),
                    ));
                }
                if old.borrowed {
                    return Err(at(
                        *line,
                        format!("'{name}' is a view — it shares its value read-only and can't be changed"),
                    ));
                }
                Self::line_at(*line, self.expr(value, scope, Use::Move))?;
                // The old value is released and the name owns the new one.
                scope.get_mut(name).unwrap().state = State::Alive;
            }
            Stmt::SetItem {
                index,
                array,
                value,
                line,
            } => {
                Self::line_at(*line, self.expr(index, scope, Use::Read))?;
                Self::line_at(*line, self.expr(array, scope, Use::Mutate))?;
                Self::line_at(*line, self.expr(value, scope, Use::Move))?;
            }
            Stmt::AddTo { value, name, line } => {
                Self::line_at(*line, self.expr(value, scope, Use::Move))?;
                Self::line_at(
                    *line,
                    self.expr(&Expr::Var(name.clone()), scope, Use::Mutate),
                )?;
            }
            Stmt::Remove { index, name, line } => {
                if let Some(index) = index {
                    Self::line_at(*line, self.expr(index, scope, Use::Read))?;
                }
                Self::line_at(
                    *line,
                    self.expr(&Expr::Var(name.clone()), scope, Use::Mutate),
                )?;
            }
            Stmt::Warn(e, line) => {
                Self::line_at(*line, self.expr(e, scope, Use::Read))?;
            }
            Stmt::Stop(e, line) => {
                Self::line_at(*line, self.expr(e, scope, Use::Read))?;
                return Ok(Outcome::returns());
            }
            Stmt::WriteFile { text, path, line } => {
                Self::line_at(*line, self.expr(text, scope, Use::Read))?;
                Self::line_at(*line, self.expr(path, scope, Use::Read))?;
            }
            Stmt::WriteOut { text, line } => {
                Self::line_at(*line, self.expr(text, scope, Use::Read))?;
            }
            Stmt::MakeDirectory { path, line }
            | Stmt::RemoveFile { path, line }
            | Stmt::RemoveDirectory { path, line } => {
                Self::line_at(*line, self.expr(path, scope, Use::Read))?;
            }
            Stmt::RenamePath { from, to, line } => {
                Self::line_at(*line, self.expr(from, scope, Use::Read))?;
                Self::line_at(*line, self.expr(to, scope, Use::Read))?;
            }
            Stmt::Send { text, socket, line } => {
                Self::line_at(*line, self.expr(text, scope, Use::Read))?;
                Self::line_at(*line, self.expr(socket, scope, Use::Read))?;
            }
            Stmt::Close { socket, line } => {
                Self::line_at(*line, self.expr(socket, scope, Use::Read))?;
            }
            Stmt::SetByte {
                address,
                value,
                line,
            }
            | Stmt::SetNumber {
                address,
                value,
                line,
            } => {
                Self::line_at(*line, self.expr(address, scope, Use::Read))?;
                Self::line_at(*line, self.expr(value, scope, Use::Read))?;
            }
            Stmt::SetField {
                record,
                value,
                line,
                ..
            } => {
                Self::line_at(*line, self.expr(record, scope, Use::Mutate))?;
                Self::line_at(*line, self.expr(value, scope, Use::Move))?;
            }
            Stmt::FlushCode {
                address,
                count,
                line,
            } => {
                Self::line_at(*line, self.expr(address, scope, Use::Read))?;
                Self::line_at(*line, self.expr(count, scope, Use::Read))?;
            }
            Stmt::RawTerminal { .. } => {}
            Stmt::GuiShow(window, line) => {
                Self::line_at(*line, self.expr(window, scope, Use::Read))?;
            }
            Stmt::GuiSetText {
                control,
                text,
                line,
            } => {
                Self::line_at(*line, self.expr(control, scope, Use::Read))?;
                Self::line_at(*line, self.expr(text, scope, Use::Read))?;
            }
            Stmt::GuiMessage(text, line) => {
                Self::line_at(*line, self.expr(text, scope, Use::Read))?;
            }
            Stmt::GuiPump(_) | Stmt::GuiClose(_) => {}
            Stmt::If {
                cond,
                then,
                other,
                line,
            } => {
                Self::line_at(*line, self.expr(cond, scope, Use::Read))?;
                let mut then_scope = scope.clone();
                let then_out = self.block(then, &mut then_scope)?;
                let mut other_scope = scope.clone();
                let other_out = self.block(other, &mut other_scope)?;
                *scope = merge(
                    scope,
                    &[(then_scope, then_out.falls), (other_scope, other_out.falls)],
                );
                return Ok(Outcome {
                    falls: then_out.falls || other_out.falls,
                    breaks: join_opt(then_out.breaks, other_out.breaks),
                    continues: join_opt(then_out.continues, other_out.continues),
                });
            }
            Stmt::Repeat { count, body, line } => {
                Self::line_at(*line, self.expr(count, scope, Use::Read))?;
                self.loop_body(body, scope)?;
            }
            Stmt::While { cond, body, line } => {
                Self::line_at(*line, self.expr(cond, scope, Use::Read))?;
                self.loop_body(body, scope)?;
            }
            Stmt::ForEach {
                name,
                from,
                to,
                body,
                line,
            } => {
                Self::line_at(*line, self.expr(from, scope, Use::Read))?;
                Self::line_at(*line, self.expr(to, scope, Use::Read))?;
                let previous = scope.insert(
                    name.clone(),
                    Slot {
                        ty: Ty::Int,
                        state: State::Alive,
                        constant: false,
                        borrowed: false,
                        global: false,
                    },
                );
                let result = self.loop_body(body, scope);
                restore(scope, name, previous);
                result?;
            }
            Stmt::ForEachIn {
                name,
                array,
                body,
                line,
            } => {
                let item_ty = self.ty_of(array, scope)?;
                Self::line_at(*line, self.expr(array, scope, Use::Read))?;
                let item_ty = match item_ty {
                    Some(Ty::Array(elem)) => elem.ty(),
                    _ => Ty::Nothing,
                };
                let previous = scope.insert(
                    name.clone(),
                    Slot {
                        ty: item_ty,
                        state: State::Alive,
                        constant: false,
                        borrowed: false,
                        global: false,
                    },
                );
                let result = self.loop_body(body, scope);
                restore(scope, name, previous);
                result?;
            }
            Stmt::FuncDef { .. } | Stmt::KindDef { .. } => {}
            Stmt::Import { line, .. } => {
                return Err(at(
                    *line,
                    "this import wasn't resolved — imports only work at the top level".to_string(),
                ));
            }
            Stmt::Export { line, .. } => {
                return Err(at(
                    *line,
                    "this export wasn't resolved — exports only work at the top level".to_string(),
                ));
            }
            Stmt::GiveBack(e, line) => {
                Self::line_at(*line, self.expr(e, scope, Use::Move))?;
                return Ok(Outcome::returns());
            }
            Stmt::Break(_) => {
                return Ok(Outcome {
                    falls: false,
                    breaks: Some(scope.clone()),
                    continues: None,
                });
            }
            Stmt::Continue(_) => {
                return Ok(Outcome {
                    falls: false,
                    breaks: None,
                    continues: Some(scope.clone()),
                });
            }
            Stmt::Expr(e, line) => Self::line_at(*line, self.expr(e, scope, Use::Read))?,
        }
        Ok(Outcome::falls())
    }

    /// Analyze a loop body once and merge every way it can leave into the
    /// enclosing scope. A `break` or `continue` ends one path but its moves
    /// still happened, so those paths have to join the state after the loop.
    fn loop_body(&mut self, body: &[Stmt], scope: &mut Scope) -> Result<(), String> {
        let base = scope.clone();
        let mut body_scope = base.clone();
        let out = self.block(body, &mut body_scope)?;
        let mut arms: Vec<(Scope, bool)> = vec![(base.clone(), true)];
        if out.falls {
            arms.push((body_scope, true));
        }
        if let Some(exit) = out.breaks {
            arms.push((exit, true));
        }
        if let Some(exit) = out.continues {
            arms.push((exit, true));
        }
        *scope = merge(&base, &arms);
        Ok(())
    }
    fn expr(&mut self, e: &Expr, scope: &mut Scope, use_: Use) -> Result<(), String> {
        match e {
            Expr::Int(_) | Expr::Float(_) | Expr::Str(_) | Expr::Bool(_) | Expr::EmptyArray(_) => {}
            Expr::Var(name) => {
                let Some(slot) = scope.get_mut(name) else {
                    // A bare name can also be a zero-argument call.
                    if self.sigs.get(name).is_some_and(|sig| sig.params.is_empty()) {
                        return Ok(());
                    }
                    return Err(format!(
                        "I don't know a thing called '{name}' — declare it with 'let {name} be ...' first"
                    ));
                };
                if slot.global && use_ == Use::Move && Slot::owned(&slot.ty) {
                    return Err(format!(
                        "'{name}' is a top-level name — use 'copy of {name}' to make an owned value"
                    ));
                }
                if slot.borrowed {
                    match use_ {
                        Use::Move => {
                            return Err(format!(
                                "'{name}' is a view — it's shared read-only; use 'copy of {name}' to make an owned value"
                            ))
                        }
                        Use::Mutate => {
                            return Err(format!(
                                "'{name}' is a view — it shares its value read-only and can't be changed"
                            ))
                        }
                        Use::Read | Use::Borrow => {}
                    }
                }
                if !Slot::owned(&slot.ty) {
                    return Ok(());
                }
                if slot.state == State::Moved {
                    return Err(format!(
                        "'{name}' was moved already — 'copy of {name}' keeps the original"
                    ));
                }
                if use_ == Use::Move {
                    if slot.constant {
                        return Err(format!(
                            "'{name}' is a constant — use 'copy of {name}' to make a copy"
                        ));
                    }
                    slot.state = State::Moved;
                }
            }
            Expr::Copy(inner) => self.expr(inner, scope, Use::Read)?,
            Expr::Field { record, .. } => self.expr(record, scope, Use::Read)?,
            Expr::Argument(index) => self.expr(index, scope, Use::Read)?,
            Expr::ArgCount => {}
            Expr::Environment(name) => self.expr(name, scope, Use::Read)?,
            Expr::ReadLine | Expr::ReadAll | Expr::ReadKey => {}
            Expr::ReadFile(path) => self.expr(path, scope, Use::Read)?,
            Expr::ListDirectory(path) | Expr::FileExists(path) | Expr::RunCommand(path) => {
                self.expr(path, scope, Use::Read)?
            }
            Expr::Connect { host, port } => {
                self.expr(host, scope, Use::Read)?;
                self.expr(port, scope, Use::Read)?;
            }
            Expr::Listen(port) | Expr::Accept(port) => self.expr(port, scope, Use::Read)?,
            Expr::ReadFrom { socket, .. } => self.expr(socket, scope, Use::Read)?,
            Expr::WaitFor { socket, millis } => {
                self.expr(socket, scope, Use::Read)?;
                self.expr(millis, scope, Use::Read)?;
            }
            Expr::ReadUpTo { socket, count } => {
                self.expr(socket, scope, Use::Read)?;
                self.expr(count, scope, Use::Read)?;
            }
            Expr::WaitAny {
                descriptors,
                millis,
            } => {
                self.expr(descriptors, scope, Use::Read)?;
                self.expr(millis, scope, Use::Read)?;
            }
            Expr::MapCode(count) => self.expr(count, scope, Use::Read)?,
            Expr::ByteAt(address) => self.expr(address, scope, Use::Read)?,
            Expr::ByteValue(text) => self.expr(text, scope, Use::Read)?,
            Expr::NumberAt(address) => self.expr(address, scope, Use::Read)?,
            Expr::ToDecimal(inner) | Expr::ToWhole(inner) | Expr::ToRounded(inner) => {
                self.expr(inner, scope, Use::Read)?
            }
            Expr::CallForeign { address, args } => {
                self.expr(address, scope, Use::Read)?;
                for arg in args {
                    self.expr(arg, scope, Use::Read)?;
                }
            }
            Expr::AllArguments => {}
            Expr::GuiWindow {
                title,
                width,
                height,
            } => {
                self.expr(title, scope, Use::Read)?;
                self.expr(width, scope, Use::Read)?;
                self.expr(height, scope, Use::Read)?;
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
                self.expr(window, scope, Use::Read)?;
                self.expr(text, scope, Use::Read)?;
                self.expr(x, scope, Use::Read)?;
                self.expr(y, scope, Use::Read)?;
                self.expr(width, scope, Use::Read)?;
                self.expr(height, scope, Use::Read)?;
            }
            Expr::GuiNextEvent | Expr::GuiEventControl => {}
            Expr::GuiControlText(control) => self.expr(control, scope, Use::Read)?,
            Expr::GuiConfirm(text) => self.expr(text, scope, Use::Read)?,
            Expr::Call(name, args) => {
                // A borrowed parameter is a read-only view of its argument, so
                // passing an owned value to it does not move the value.
                let param_borrowed = self.sigs.get(name).map(|sig| &sig.borrowed);
                for (i, arg) in args.iter().enumerate() {
                    let arg_use = match param_borrowed {
                        Some(borrowed) if borrowed.get(i).cloned().unwrap_or(false) => Use::Read,
                        Some(_) => Use::Move,
                        // A dynamic call has no parameter metadata; its
                        // arguments are read rather than moved.
                        None => Use::Read,
                    };
                    self.expr(arg, scope, arg_use)?;
                }
            }
            Expr::CallValue { func, args } => {
                self.expr(func, scope, Use::Read)?;
                for arg in args {
                    self.expr(arg, scope, Use::Read)?;
                }
            }
            Expr::FuncRef(_) => {}
            Expr::Lambda { params, body } => {
                // Captures are shared read-only values, so the body can read
                // them but cannot move or change them.
                let free = lambda_free_names(params, body);
                let mut inner = Scope::new();
                for param in params {
                    inner.insert(
                        param.name.clone(),
                        Slot {
                            ty: param.ty.clone(),
                            state: State::Alive,
                            constant: false,
                            borrowed: param.borrowed,
                            global: false,
                        },
                    );
                }
                for name in free {
                    if let Some(slot) = scope.get(&name) {
                        inner.insert(
                            name,
                            Slot {
                                ty: slot.ty.clone(),
                                state: State::Alive,
                                constant: true,
                                borrowed: true,
                                global: false,
                            },
                        );
                    }
                }
                let _ = self.block(body, &mut inner)?;
            }
            Expr::View(inner) => {
                if matches!(use_, Use::Move | Use::Mutate) {
                    return Err(
                        "a view is shared read-only and can't be moved — use 'copy of' to make an owned value"
                            .to_string(),
                    );
                }
                self.expr(inner, scope, Use::Read)?;
            }
            Expr::Length(inner) | Expr::Unary(_, inner) => {
                self.expr(inner, scope, Use::Read)?;
            }
            Expr::Letter(a, b) => {
                self.expr(a, scope, Use::Read)?;
                self.expr(b, scope, Use::Read)?;
            }
            Expr::Item(a, b) => {
                self.expr(a, scope, Use::Read)?;
                // `set item ... of a view` must report the view, so mutation
                // flows into the list expression; every other read does not.
                let array_use = if use_ == Use::Mutate {
                    Use::Mutate
                } else {
                    Use::Read
                };
                self.expr(b, scope, array_use)?;
            }
            Expr::Part { text, from, to } => {
                self.expr(text, scope, Use::Read)?;
                self.expr(from, scope, Use::Read)?;
                self.expr(to, scope, Use::Read)?;
            }
            Expr::Array(items) => {
                // The new list takes ownership of its text items.
                for item in items {
                    self.expr(item, scope, Use::Move)?;
                }
            }
            Expr::Binary(_, left, right) => {
                self.expr(left, scope, Use::Read)?;
                self.expr(right, scope, Use::Read)?;
            }
        }
        Ok(())
    }

    fn ty_of(&self, e: &Expr, scope: &Scope) -> Result<Option<Ty>, String> {
        let vars: HashMap<String, Ty> = scope
            .iter()
            .map(|(name, slot)| (name.clone(), slot.ty.clone()))
            .collect();
        crate::types::type_of_with(e, &vars, self.sigs)
    }

    fn line_at(line: usize, result: Result<(), String>) -> Result<(), String> {
        result.map_err(|e| at(line, e))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Use {
    Read,
    Move,
    /// Bind a shared view: read the value, but do not move it.
    Borrow,
    /// Change the value in place; a view may not be changed.
    Mutate,
}

/// How a statement or block can leave. `breaks` and `continues` hold the state
/// at each such point so a loop can merge the moves that happened there.
struct Outcome {
    falls: bool,
    breaks: Option<Scope>,
    continues: Option<Scope>,
}

impl Outcome {
    fn falls() -> Self {
        Outcome {
            falls: true,
            breaks: None,
            continues: None,
        }
    }

    fn returns() -> Self {
        Outcome {
            falls: false,
            breaks: None,
            continues: None,
        }
    }
}

fn join_opt(a: Option<Scope>, b: Option<Scope>) -> Option<Scope> {
    match (a, b) {
        (None, other) | (other, None) => other,
        (Some(a), Some(b)) => Some(merge(&a, &[(a.clone(), true), (b, true)])),
    }
}

fn restore(scope: &mut Scope, name: &str, previous: Option<Slot>) {
    match previous {
        Some(slot) => {
            scope.insert(name.to_string(), slot);
        }
        None => {
            scope.remove(name);
        }
    }
}

/// Join the states of the arms that can fall through. A name that only exists
/// in one arm is considered moved: after the `if` it is not safe to use.
fn merge(base: &Scope, arms: &[(Scope, bool)]) -> Scope {
    let falling: Vec<&Scope> = arms
        .iter()
        .filter(|(_, falls)| *falls)
        .map(|(scope, _)| scope)
        .collect();
    if falling.is_empty() {
        return base.clone();
    }

    let mut out = base.clone();
    for (name, old) in base {
        let moved = falling.iter().any(|arm| match arm.get(name) {
            Some(slot) => slot.state == State::Moved || slot.ty != old.ty,
            None => true,
        });
        if moved {
            out.get_mut(name).unwrap().state = State::Moved;
        }
    }

    let mut new_names: HashSet<&String> = HashSet::new();
    for arm in &falling {
        for name in arm.keys() {
            if !base.contains_key(name) {
                new_names.insert(name);
            }
        }
    }
    for name in new_names {
        let first = falling
            .iter()
            .find_map(|arm| arm.get(name))
            .cloned()
            .expect("a new name comes from a falling arm");
        let everywhere_alive = falling.len() == arms.len()
            && falling.iter().all(|arm| {
                matches!(
                    arm.get(name),
                    Some(slot) if slot.state == State::Alive && slot.ty == first.ty
                )
            });
        out.insert(
            name.clone(),
            Slot {
                state: if everywhere_alive {
                    State::Alive
                } else {
                    State::Moved
                },
                ..first
            },
        );
    }
    out
}

fn at(line: usize, msg: String) -> String {
    format!("line {line}: {msg}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::lex;
    use crate::parser::parse;

    fn check_src(src: &str) -> Result<(), String> {
        let program = parse(lex(src).unwrap()).unwrap();
        let sigs = crate::types::check(&program)?;
        check(&program, &sigs)
    }

    fn err(src: &str) -> String {
        check_src(src).expect_err("this program should be rejected")
    }

    #[test]
    fn moving_text_then_using_it_is_an_error() {
        let message = err("\
let a be \"hi\"
let b be a
say a
");
        assert!(message.contains("moved already"), "{message}");
    }

    #[test]
    fn copy_of_keeps_the_source_alive() {
        check_src(
            "\
let a be \"hi\"
let b be copy of a
say a
say b
",
        )
        .unwrap();
    }

    #[test]
    fn copy_of_a_list_keeps_the_source_alive() {
        check_src(
            "\
let xs be [\"a\", \"b\"]
let ys be copy of xs
say xs
say ys
",
        )
        .unwrap();
    }

    #[test]
    fn numbers_and_truth_values_copy_freely() {
        check_src(
            "\
let n be 1
let flag be true
let m be n
let other be flag
say n
say flag
",
        )
        .unwrap();
    }

    #[test]
    fn passing_text_to_a_function_moves_it() {
        let message = err("\
to shout with s as text:
    say s

let a be \"hi\"
shout with a
say a
");
        assert!(message.contains("moved already"), "{message}");
    }

    #[test]
    fn putting_text_in_a_list_moves_it() {
        let message = err("\
let a be \"hi\"
let xs be [a]
say a
");
        assert!(message.contains("moved already"), "{message}");
    }

    #[test]
    fn setting_an_item_takes_ownership() {
        let message = err("\
let a be \"hi\"
let xs be [\"x\"]
set item 1 of xs to a
say a
");
        assert!(message.contains("moved already"), "{message}");
    }

    #[test]
    fn a_move_inside_a_function_is_local_to_it() {
        let message = err("\
to consume with s as text:
    let t be s
    say s
");
        assert!(message.contains("moved already"), "{message}");
    }

    #[test]
    fn a_move_in_one_branch_poisons_the_name_after_it() {
        let message = err("\
let a be \"hi\"
if true:
    let b be a
say a
");
        assert!(message.contains("moved already"), "{message}");
    }

    #[test]
    fn a_returning_branch_does_not_poison_the_other_path() {
        check_src(
            "\
to pick with s as text and flag as a truth value:
    if flag:
        give back s
    say s
",
        )
        .unwrap();
    }

    #[test]
    fn a_move_inside_a_loop_poisons_the_name_after_it() {
        let message = err("\
let a be \"hi\"
repeat 2 times:
    let b be a
say a
");
        assert!(message.contains("moved already"), "{message}");
    }

    #[test]
    fn a_constant_cannot_be_moved() {
        let message = err("\
constant greeting be \"hi\"
let a be greeting
");
        assert!(message.contains("constant"), "{message}");
    }

    #[test]
    fn a_constant_can_be_copied() {
        check_src(
            "\
constant greeting be \"hi\"
let a be copy of greeting
say greeting
say a
",
        )
        .unwrap();
    }

    #[test]
    fn assigning_a_fresh_value_revives_a_moved_name() {
        check_src(
            "\
let a be \"hi\"
let b be a
set a to \"there\"
say a
",
        )
        .unwrap();
    }

    #[test]
    fn iterating_a_list_does_not_consume_it() {
        check_src(
            "\
let xs be [\"a\", \"b\"]
for each word in xs:
    say word
say xs
",
        )
        .unwrap();
    }

    #[test]
    fn removing_from_a_list_does_not_move_the_list_or_the_index() {
        check_src(
            "\
let xs be [\"a\", \"b\", \"c\"]
let n be 2
remove item n from xs
remove last from xs
say xs
say n
",
        )
        .unwrap();
    }

    #[test]
    fn a_zero_argument_call_is_not_a_missing_variable() {
        check_src(
            "\
to answer:
    give back 42

say answer
",
        )
        .unwrap();
    }

    #[test]
    fn a_break_before_a_move_leaves_the_value_alive() {
        check_src(
            "\
let a be \"hi\"
repeat 2 times:
    break
    let b be a
say a
",
        )
        .unwrap();
    }

    #[test]
    fn a_move_before_a_break_poisons_the_name_after_the_loop() {
        let message = err("\
let a be \"hi\"
repeat 2 times:
    let b be a
    break
say a
");
        assert!(message.contains("moved already"), "{message}");
    }

    #[test]
    fn a_move_before_a_continue_poisons_the_name_after_the_loop() {
        let message = err("\
let a be \"hi\"
repeat 2 times:
    let b be a
    continue
say a
");
        assert!(message.contains("moved already"), "{message}");
    }

    #[test]
    fn a_break_inside_one_branch_still_poisons_the_name() {
        let message = err("\
let a be \"hi\"
repeat 2 times:
    if true:
        let b be a
        break
say a
");
        assert!(message.contains("moved already"), "{message}");
    }

    #[test]
    fn passing_a_list_to_a_view_parameter_keeps_the_owner_alive() {
        check_src(
            "\
to total with xs as a view of a list of numbers:
    let sum be 0
    for each x in xs:
        set sum to sum + x
    give back sum

let xs be [1, 2, 3]
say total with xs
say xs
",
        )
        .unwrap();
    }

    #[test]
    fn views_cannot_be_changed_or_moved() {
        let message = err("\
let xs be [1, 2]
let shared be a view of xs
add 3 to shared
");
        assert!(message.contains("view"), "{message}");

        let message = err("\
let text be \"hi\"
let shared be a view of text
let owned be shared
");
        assert!(message.contains("view"), "{message}");
    }

    #[test]
    fn closures_may_read_their_captures() {
        check_src(
            "\
let base be 10
let add_base be a function with n as a number:
    give back n + base

say call add_base with 1
say base
",
        )
        .unwrap();
    }

    #[test]
    fn closures_cannot_change_their_captures() {
        let message = err("\
let xs be [1]
let add_one be a function with n as a number:
    add 2 to xs
    give back n

say call add_one with 1
");
        assert!(message.contains("view"), "{message}");
    }
}
