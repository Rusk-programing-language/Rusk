//! Recursive-descent parser for the English surface syntax.
//!
//! Grammar (v1.0):
//!
//! ```text
//! program    := (import_stmt | stmt)*
//! import_stmt:= "import" (TEXT | NAME) ("as" NAME)?
//!             | "from" (TEXT | NAME) "import" NAME ("as" NAME)? ("," NAME ("as" NAME)?)*
//!              NEWLINE
//! stmt       := say_stmt | let_stmt | const_stmt | set_stmt | add_stmt
//!             | remove_stmt | if_stmt | repeat_stmt | while_stmt
//!             | for_each_stmt | func_def | give_back | break_stmt
//!             | continue_stmt | warn_stmt | stop_stmt | write_stmt
//!             | expr_stmt
//! add_stmt   := "add" expr "to" NAME NEWLINE
//! remove_stmt:= "remove" "last" "from" NAME NEWLINE
//!             | "remove" "item" expr "from" NAME NEWLINE
//! warn_stmt  := "warn" expr NEWLINE
//! stop_stmt  := "stop" "with" expr NEWLINE
//! write_stmt := "write" expr "to" "file" expr NEWLINE
//! say_stmt   := "say" expr NEWLINE
//! let_stmt   := ("let" | "variable") NAME "be" (expr | func_value) NEWLINE
//! const_stmt := "constant" NAME "be" (expr | func_value) NEWLINE
//! set_stmt   := "set" NAME "to" expr NEWLINE
//!             | "set" "item" expr "of" primary "to" expr NEWLINE
//! if_stmt    := "if" expr ":" block ("otherwise" ("if" expr ":" block | ":" block))?
//! repeat_stmt:= "repeat" expr "times" ":" block
//! while_stmt := "while" expr ":" block
//! for_each   := "for" "each" NAME ("from" expr "to" expr | "in" expr) ":" block
//! func_def   := "to" NAME ("with" param ("and" param)*)? ":" block
//! func_value := ("a"|"an")? "function" ("with" param ("and" param)*)? ":" block
//! param      := NAME "as" ("a"|"an")? ("view" "of")? TYPE
//! give_back  := "give" "back" expr NEWLINE
//! block      := NEWLINE INDENT stmt* DEDENT
//! expr       := or_expr
//! or_expr    := and_expr ("or" and_expr)*
//! and_expr   := comparison ("and" comparison)*
//! comparison := sum (("=" | "!=" | "<" | "<=" | ">" | ">=") sum
//!             | "is" ("not" | "more than" | "less than" | "equal to"
//!                     | "at least" | "at most")? sum)?
//! sum        := term (("+" | "-") term)*
//! term       := unary (("*" | "/") unary)*
//! unary      := ("-" | "not") unary | primary
//! primary    := INT | TEXT | "true" | "false" | NAME ("with" expr ("and" expr)*)?
//!             | ("a")? "view" "of" primary
//!             | "the" "function" NAME
//!             | "call" call_target ("with" expr ("and" expr)*)?
//!             | "length" "of" primary
//!             | "letter" expr "of" primary
//!             | "part" expr "to" expr "of" primary
//!             | "item" expr "of" primary
//!             | "copy" "of" primary
//!             | "argument" (primary | "count")
//!             | "number" "of" "arguments"
//!             | "environment" primary
//!             | "read" ("line" | "all" "input" | "file" primary)
//!             | "[" (expr ("," expr)*)? "]"
//!             | ("an")? "empty" "list" "of" TYPE
//!             | "(" expr ")"
//! call_target:= NAME | "(" expr ")" | "the" "function" NAME
//! TYPE       := "a number" | "text" | "a truth value"
//!             | "a list of" ("numbers" | "text" | "truth values")
//!
//! A bare NAME is a variable, or a zero-argument call if no such variable
//! exists. `with` always introduces arguments, which keeps calls unambiguous.
//! `length`, `letter`, `part`, `item`, and `empty` are contextual: they only act
//! as words when the sentence around them fits, so they can still be names.
//! ```

use crate::ast::{Base, BinOp, Elem, Expr, FuncTy, GuiControlKind, Param, Program, Stmt, Ty, UnOp};
use crate::lexer::{Tok, Token};

pub struct Parser {
    toks: Vec<Token>,
    pos: usize,
}

pub fn parse(toks: Vec<Token>) -> Result<Program, String> {
    let mut p = Parser { toks, pos: 0 };
    let mut stmts = Vec::new();
    loop {
        while p.peek() == &Tok::Newline {
            p.bump();
        }
        if p.peek() == &Tok::Eof {
            break;
        }
        if p.is_word("import") || p.is_word("from") {
            stmts.push(p.import_stmt()?);
        } else if p.is_word("export") {
            stmts.push(p.export_stmt()?);
        } else {
            stmts.push(p.stmt()?);
        }
    }
    Ok(Program { stmts })
}

impl Parser {
    fn peek(&self) -> &Tok {
        &self.toks[self.pos].tok
    }

    fn line(&self) -> usize {
        self.toks[self.pos].line
    }

    fn bump(&mut self) -> Tok {
        let t = self.toks[self.pos].tok.clone();
        if self.pos + 1 < self.toks.len() {
            self.pos += 1;
        }
        t
    }

    fn is_word(&self, w: &str) -> bool {
        matches!(self.peek(), Tok::Ident(s) if s == w)
    }

    /// Look `n` tokens ahead, clamped to the end of the stream.
    fn peek_at(&self, n: usize) -> &Tok {
        let at = (self.pos + n).min(self.toks.len() - 1);
        &self.toks[at].tok
    }

    /// Does the token after `letter` begin the index expression?
    ///
    /// This keeps a variable called `letter` usable: `say letter` and
    /// `say letter + 1` still mean the variable, because neither is followed by
    /// something that could be an index.
    fn starts_index(&self) -> bool {
        match self.peek_at(1) {
            Tok::Int(_) | Tok::Float(_) | Tok::Str(_) | Tok::LParen | Tok::Minus => true,
            Tok::Ident(w) => !matches!(
                w.as_str(),
                "is" | "and" | "to" | "from" | "of" | "otherwise"
            ),
            _ => false,
        }
    }

    fn eat_word(&mut self, w: &str) -> bool {
        if self.is_word(w) {
            self.bump();
            true
        } else {
            false
        }
    }

    fn need_word(&mut self, w: &str, after: &str) -> Result<(), String> {
        if self.eat_word(w) {
            Ok(())
        } else {
            Err(format!(
                "line {}: {after} I expected '{w}', but found {}",
                self.line(),
                self.peek().describe()
            ))
        }
    }

    fn need(&mut self, want: Tok, after: &str) -> Result<(), String> {
        if self.peek() == &want {
            self.bump();
            Ok(())
        } else {
            Err(format!(
                "line {}: {after} I expected {}, but found {}",
                self.line(),
                want.describe(),
                self.peek().describe()
            ))
        }
    }

    fn end_of_line(&mut self) -> Result<(), String> {
        // A trailing `!` is optional, the way a bold English sentence ends.
        // Rusk has no `!` operator, so it is free to carry this meaning.
        if self.peek() == &Tok::Bang {
            self.bump();
        }
        match self.peek() {
            Tok::Newline => {
                self.bump();
                Ok(())
            }
            // A body can end right after its last statement; the enclosing
            // block consumes the dedent.
            Tok::Eof | Tok::Dedent => Ok(()),
            other => Err(format!(
                "line {}: I expected the end of the line here, but found {}",
                self.line(),
                other.describe()
            )),
        }
    }

    /// The word that starts a named function definition, if this statement is
    /// one. `function`, `func`, `fun`, and `fn` fall through to the anonymous
    /// form when they are followed by `with` or a colon.
    fn function_definition_word(&self) -> Option<&'static str> {
        for word in ["to", "define"] {
            if self.is_word(word) {
                return Some(word);
            }
        }
        for word in ["function", "func", "fun", "fn"] {
            if self.is_word(word) {
                return match self.peek_at(1) {
                    Tok::Ident(next) if next != "with" => Some(word),
                    _ => None,
                };
            }
        }
        None
    }

    /// The word that starts a mutable declaration, if this statement is one.
    fn variable_word(&self) -> Option<&'static str> {
        ["let", "var", "variable"]
            .into_iter()
            .find(|&word| self.is_word(word))
    }

    /// The word that starts a constant declaration, if this statement is one.
    fn constant_word(&self) -> Option<&'static str> {
        ["constant", "const"]
            .into_iter()
            .find(|&word| self.is_word(word))
    }

    fn import_stmt(&mut self) -> Result<Stmt, String> {
        let line = self.line();
        let from = self.is_word("from");
        self.bump(); // "import" or "from"

        let path = match self.peek().clone() {
            Tok::Str(s) => {
                self.bump();
                s
            }
            Tok::Ident(s) => {
                self.bump();
                s
            }
            other => {
                return Err(format!(
                    "line {}: after 'import' I expected a file name in quotes, but found {}",
                    self.line(),
                    other.describe()
                ))
            }
        };

        if from {
            self.need_word("import", "after the file name in 'from',")?;
            let mut names = Vec::new();
            loop {
                let name = self.name("after 'from ... import'")?;
                let alias = if self.eat_word("as") {
                    Some(self.name("after 'as'")?)
                } else {
                    None
                };
                names.push((name, alias));
                if self.peek() != &Tok::Comma {
                    break;
                }
                self.bump();
            }
            self.end_of_line()?;
            return Ok(Stmt::Import {
                path,
                alias: None,
                names,
                line,
            });
        }

        let alias = if self.eat_word("as") {
            Some(self.name("after 'as'")?)
        } else {
            None
        };
        self.end_of_line()?;
        Ok(Stmt::Import {
            path,
            alias,
            names: Vec::new(),
            line,
        })
    }

    fn export_stmt(&mut self) -> Result<Stmt, String> {
        let line = self.line();
        self.bump(); // "export"

        if let Tok::Str(path) = self.peek().clone() {
            self.bump();
            let alias = if self.eat_word("as") {
                Some(self.name("after 'as'")?)
            } else {
                None
            };
            self.end_of_line()?;
            return Ok(Stmt::Export {
                path: Some(path),
                alias,
                names: Vec::new(),
                line,
            });
        }

        match self.peek().clone() {
            Tok::Ident(_) => {
                let mut names = Vec::new();
                loop {
                    let name = self.name("after 'export'")?;
                    let alias = if self.eat_word("as") {
                        Some(self.name("after 'as'")?)
                    } else {
                        None
                    };
                    names.push((name, alias));
                    if self.peek() != &Tok::Comma {
                        break;
                    }
                    self.bump();
                }
                if self.eat_word("from") {
                    let path = match self.peek().clone() {
                        Tok::Str(s) => {
                            self.bump();
                            s
                        }
                        Tok::Ident(s) => {
                            self.bump();
                            s
                        }
                        other => {
                            return Err(format!(
                            "line {}: after 'export ... from' I expected a file name, but found {}",
                            self.line(),
                            other.describe()
                        ))
                        }
                    };
                    self.end_of_line()?;
                    return Ok(Stmt::Export {
                        path: Some(path),
                        alias: None,
                        names,
                        line,
                    });
                }
                self.end_of_line()?;
                Ok(Stmt::Export {
                    path: None,
                    alias: None,
                    names,
                    line,
                })
            }
            other => Err(format!(
                "line {}: after 'export' I expected a file name in quotes or a name, but found {}",
                self.line(),
                other.describe()
            )),
        }
    }

    /// The rest of `make simple window titled ... wide ... high ...`.
    fn gui_window_tail(&mut self) -> Result<Expr, String> {
        self.need_word("titled", "after 'make simple window',")?;
        let title = self.expr(false)?;
        self.need_word("wide", "after the window title,")?;
        let width = self.expr(false)?;
        self.need_word("high", "after the window width,")?;
        let height = self.expr(false)?;
        Ok(Expr::GuiWindow {
            title: Box::new(title),
            width: Box::new(width),
            height: Box::new(height),
        })
    }

    /// The rest of `add simple button to WINDOW labelled TEXT at X and Y sized W and H`.
    fn gui_control_tail(&mut self, kind: GuiControlKind) -> Result<Expr, String> {
        self.need_word("to", "after the simple control kind,")?;
        let window = self.expr(false)?;
        self.need_word("labelled", "after the window in 'add simple',")?;
        let text = self.expr(false)?;
        self.need_word("at", "after the control text,")?;
        let x = self.expr(false)?;
        self.need_word("and", "after the control's x position,")?;
        let y = self.expr(false)?;
        self.need_word("sized", "after the control's y position,")?;
        let width = self.expr(false)?;
        self.need_word("and", "after the control width,")?;
        let height = self.expr(false)?;
        Ok(Expr::GuiControl {
            window: Box::new(window),
            kind,
            text: Box::new(text),
            x: Box::new(x),
            y: Box::new(y),
            width: Box::new(width),
            height: Box::new(height),
        })
    }

    fn stmt(&mut self) -> Result<Stmt, String> {
        let line = self.line();

        if self.is_word("import") || self.is_word("from") || self.is_word("export") {
            return Err(format!(
                "line {}: imports and exports only work at the top level, not inside a block",
                self.line()
            ));
        }

        if let Some(word) = self.function_definition_word() {
            self.bump();
            let name = self.name(&format!("after '{word}'"))?;
            let params = if self.eat_word("with") {
                self.param_list()?
            } else {
                Vec::new()
            };
            self.need(Tok::Colon, "after the function header,")?;
            let body = self.block("this function")?;
            return Ok(Stmt::FuncDef {
                name,
                params,
                body,
                line,
            });
        }

        if self.is_word("kind") {
            self.bump();
            let name = self.name("after 'kind'")?;
            let mut params = Vec::new();
            if self.eat_word("of") {
                loop {
                    params.push(self.name("after 'of' in a kind declaration")?);
                    if !self.eat_word("and") {
                        break;
                    }
                }
            }
            self.need(Tok::Colon, "after the kind name,")?;
            let fields = self.kind_fields()?;
            return Ok(Stmt::KindDef {
                name,
                params,
                fields,
                line,
            });
        }

        if self.is_word("give") {
            self.bump();
            self.need_word("back", "after 'give',")?;
            let value = self.expr(true)?;
            self.end_of_line()?;
            return Ok(Stmt::GiveBack(value, line));
        }

        if self.is_word("return") {
            self.bump();
            let value = self.expr(true)?;
            self.end_of_line()?;
            return Ok(Stmt::GiveBack(value, line));
        }

        if self.is_word("say") {
            self.bump();
            let value = self.expr(true)?;
            self.end_of_line()?;
            return Ok(Stmt::Say(value, line));
        }

        if self.is_word("warn") {
            self.bump();
            let value = self.expr(true)?;
            self.end_of_line()?;
            return Ok(Stmt::Warn(value, line));
        }

        if self.is_word("stop") {
            self.bump();
            self.need_word("with", "after 'stop',")?;
            let code = self.expr(true)?;
            self.end_of_line()?;
            return Ok(Stmt::Stop(code, line));
        }

        if self.is_word("show") {
            self.bump();
            self.need_word("simple", "after 'show',")?;
            if self.eat_word("window") {
                let window = self.expr(false)?;
                self.end_of_line()?;
                return Ok(Stmt::GuiShow(window, line));
            }
            self.need_word("message", "after 'show simple',")?;
            let text = self.expr(true)?;
            self.end_of_line()?;
            return Ok(Stmt::GuiMessage(text, line));
        }

        if self.is_word("pump") {
            self.bump();
            self.need_word("simple", "after 'pump',")?;
            self.need_word("events", "after 'pump simple',")?;
            self.end_of_line()?;
            return Ok(Stmt::GuiPump(line));
        }

        if self.is_word("write") {
            self.bump();
            let text = self.expr(true)?;
            self.need_word("to", "after the text in 'write',")?;
            if self.eat_word("screen") {
                self.end_of_line()?;
                return Ok(Stmt::WriteOut { text, line });
            }
            self.need_word("file", "after 'write ... to',")?;
            let path = self.expr(true)?;
            self.end_of_line()?;
            return Ok(Stmt::WriteFile { text, path, line });
        }

        if self.is_word("make") {
            self.bump();
            if self.eat_word("simple") {
                self.need_word("window", "after 'make simple',")?;
                let value = self.gui_window_tail()?;
                self.end_of_line()?;
                return Ok(Stmt::Expr(value, line));
            }
            if self.eat_word("code") {
                self.need_word("ready", "after 'make code',")?;
                self.need_word("at", "after 'make code ready',")?;
                let address = self.expr(false)?;
                self.need_word("for", "after the address in 'make code ready',")?;
                let count = self.expr(true)?;
                self.eat_word("bytes");
                self.end_of_line()?;
                return Ok(Stmt::FlushCode {
                    address,
                    count,
                    line,
                });
            }
            self.need_word("directory", "after 'make',")?;
            let path = self.expr(true)?;
            self.end_of_line()?;
            return Ok(Stmt::MakeDirectory { path, line });
        }

        if self.is_word("rename") {
            self.bump();
            let from = self.expr(true)?;
            self.need_word("to", "after the old path in 'rename',")?;
            let to = self.expr(true)?;
            self.end_of_line()?;
            return Ok(Stmt::RenamePath { from, to, line });
        }

        if self.is_word("send") {
            self.bump();
            let text = self.expr(true)?;
            self.need_word("to", "after the text in 'send',")?;
            let socket = self.primary()?;
            self.end_of_line()?;
            return Ok(Stmt::Send { text, socket, line });
        }

        if self.is_word("close") {
            self.bump();
            if self.eat_word("simple") {
                self.need_word("window", "after 'close simple',")?;
                self.end_of_line()?;
                return Ok(Stmt::GuiClose(line));
            }
            let socket = self.primary()?;
            self.end_of_line()?;
            return Ok(Stmt::Close { socket, line });
        }

        if self.is_word("turn") {
            self.bump();
            let on = if self.eat_word("on") {
                true
            } else if self.eat_word("off") {
                false
            } else {
                return Err(format!(
                    "line {}: after 'turn' I expected 'on' or 'off', but found {}",
                    self.line(),
                    self.peek().describe()
                ));
            };
            self.need_word("raw", "after 'turn on' or 'turn off',")?;
            self.need_word("terminal", "after 'raw',")?;
            self.end_of_line()?;
            return Ok(Stmt::RawTerminal { on, line });
        }

        if self.is_word("break") {
            self.bump();
            self.end_of_line()?;
            return Ok(Stmt::Break(line));
        }

        if self.is_word("continue") {
            self.bump();
            self.end_of_line()?;
            return Ok(Stmt::Continue(line));
        }

        if self.is_word("add") {
            self.bump();
            if self.eat_word("simple") {
                let kind = match self.peek().clone() {
                    Tok::Ident(word) if word == "button" => {
                        self.bump();
                        GuiControlKind::Button
                    }
                    Tok::Ident(word) if word == "label" => {
                        self.bump();
                        GuiControlKind::Label
                    }
                    Tok::Ident(word) if word == "field" => {
                        self.bump();
                        GuiControlKind::Field
                    }
                    other => {
                        return Err(format!(
                            "line {}: after 'add simple' I expected 'button', 'label', or 'field', but found {}",
                            self.line(),
                            other.describe()
                        ))
                    }
                };
                let value = self.gui_control_tail(kind)?;
                self.end_of_line()?;
                return Ok(Stmt::Expr(value, line));
            }
            let value = self.expr(true)?;
            self.need_word("to", "after the value in 'add',")?;
            let name = self.qualified_name("after 'add ... to'")?;
            self.end_of_line()?;
            return Ok(Stmt::AddTo { value, name, line });
        }

        if self.is_word("remove") {
            self.bump();
            if self.eat_word("file") {
                let path = self.expr(true)?;
                self.end_of_line()?;
                return Ok(Stmt::RemoveFile { path, line });
            }
            if self.eat_word("directory") {
                let path = self.expr(true)?;
                self.end_of_line()?;
                return Ok(Stmt::RemoveDirectory { path, line });
            }
            let index = if self.eat_word("last") {
                None
            } else if self.eat_word("item") {
                Some(self.expr(true)?)
            } else {
                return Err(format!(
                    "line {}: after 'remove' I expected 'last' or 'item N', but found {}",
                    self.line(),
                    self.peek().describe()
                ));
            };
            self.need_word("from", "after 'remove last' or the item number,")?;
            let name = self.qualified_name("after 'remove ... from'")?;
            self.end_of_line()?;
            return Ok(Stmt::Remove { index, name, line });
        }

        if let Some(word) = self.variable_word() {
            self.bump();
            let name = self.name(&format!("after '{word}'"))?;
            self.need_word("be", &format!("after '{word} {name}',"))?;
            let value = if self.is_lambda_start() {
                self.lambda_expr()?
            } else {
                self.expr(true)?
            };
            if !matches!(value, Expr::Lambda { .. }) {
                self.end_of_line()?;
            }
            return Ok(Stmt::Let { name, value, line });
        }

        if let Some(word) = self.constant_word() {
            self.bump();
            let name = self.name(&format!("after '{word}'"))?;
            self.need_word("be", &format!("after '{word} {name}',"))?;
            let value = if self.is_lambda_start() {
                self.lambda_expr()?
            } else {
                self.expr(true)?
            };
            if !matches!(value, Expr::Lambda { .. }) {
                self.end_of_line()?;
            }
            return Ok(Stmt::Const { name, value, line });
        }

        if self.is_word("set") {
            self.bump();
            if self.eat_word("simple") {
                self.need_word("text", "after 'set simple',")?;
                self.need_word("of", "after 'set simple text',")?;
                let control = self.expr(false)?;
                self.need_word("to", "after the control in 'set simple text',")?;
                let text = self.expr(true)?;
                self.end_of_line()?;
                return Ok(Stmt::GuiSetText {
                    control,
                    text,
                    line,
                });
            }
            if self.is_word("field")
                && matches!(self.peek_at(1), Tok::Ident(_))
                && matches!(self.peek_at(2), Tok::Ident(s) if s == "of")
            {
                self.bump(); // "field"
                let name = self.name("after 'set field'")?;
                self.bump(); // "of"
                let record = self.primary()?;
                self.need_word("to", "after the record in 'set field',")?;
                let value = self.expr(true)?;
                self.end_of_line()?;
                return Ok(Stmt::SetField {
                    record,
                    name,
                    value,
                    line,
                });
            }
            if self.eat_word("byte") {
                self.need_word("at", "after 'set byte',")?;
                let address = self.expr(false)?;
                self.need_word("to", "after the address in 'set byte',")?;
                let value = self.expr(true)?;
                self.end_of_line()?;
                return Ok(Stmt::SetByte {
                    address,
                    value,
                    line,
                });
            }
            if self.is_word("number") && matches!(self.peek_at(1), Tok::Ident(s) if s == "at") {
                self.bump(); // "number"
                self.bump(); // "at"
                let address = self.expr(false)?;
                self.need_word("to", "after the address in 'set number',")?;
                let value = self.expr(true)?;
                self.end_of_line()?;
                return Ok(Stmt::SetNumber {
                    address,
                    value,
                    line,
                });
            }
            if self.is_word("item") && self.starts_index() {
                self.bump(); // "item"
                let index = self.expr(true)?;
                self.need_word("of", "after the item number,")?;
                let array = self.primary()?;
                self.need_word("to", "after the list in 'set item',")?;
                let value = self.expr(true)?;
                self.end_of_line()?;
                return Ok(Stmt::SetItem {
                    index,
                    array,
                    value,
                    line,
                });
            }
            let name = self.qualified_name("after 'set'")?;
            self.need_word("to", &format!("after 'set {name}',"))?;
            let value = self.expr(true)?;
            self.end_of_line()?;
            return Ok(Stmt::Set { name, value, line });
        }

        if self.is_word("if") || self.is_word("unless") {
            let unless = self.is_word("unless");
            self.bump();
            let cond = self.expr(true)?;
            let cond = if unless {
                Expr::Unary(UnOp::Not, Box::new(cond))
            } else {
                cond
            };
            self.need(Tok::Colon, "after the condition,")?;
            let then = self.block("this condition")?;
            let other = if self.eat_word("otherwise") || self.eat_word("else") {
                // `otherwise if ...:` and `else if ...:` read like the English
                // they are, and are simply an `if` living in the else branch.
                if self.is_word("if") || self.is_word("unless") {
                    vec![self.stmt()?]
                } else {
                    self.need(Tok::Colon, "after 'otherwise' or 'else',")?;
                    self.block("this otherwise")?
                }
            } else {
                Vec::new()
            };
            return Ok(Stmt::If {
                cond,
                then,
                other,
                line,
            });
        }

        if self.is_word("repeat") {
            self.bump();
            let count = self.expr(true)?;
            self.need_word("times", "after the repeat count,")?;
            self.need(Tok::Colon, "after 'times',")?;
            let body = self.block("this 'repeat'")?;
            return Ok(Stmt::Repeat { count, body, line });
        }

        if self.is_word("while") || self.is_word("until") {
            let until = self.is_word("until");
            self.bump();
            let cond = self.expr(true)?;
            let cond = if until {
                Expr::Unary(UnOp::Not, Box::new(cond))
            } else {
                cond
            };
            self.need(Tok::Colon, "after the loop condition,")?;
            let body = self.block("this loop")?;
            return Ok(Stmt::While { cond, body, line });
        }

        if self.is_word("for") {
            self.bump();
            self.need_word("each", "after 'for',")?;
            let name = self.name("after 'for each'")?;
            if self.eat_word("in") {
                let array = self.expr(true)?;
                self.need(Tok::Colon, "after the list in 'for each',")?;
                let body = self.block("this 'for each'")?;
                return Ok(Stmt::ForEachIn {
                    name,
                    array,
                    body,
                    line,
                });
            }
            self.need_word("from", &format!("after 'for each {name}',"))?;
            let from = self.expr(true)?;
            self.need_word("to", "after the start of the range,")?;
            let to = self.expr(true)?;
            self.need(Tok::Colon, "after the end of the range,")?;
            let body = self.block("this 'for each'")?;
            return Ok(Stmt::ForEach {
                name,
                from,
                to,
                body,
                line,
            });
        }

        let value = self.expr(true)?;
        self.end_of_line()?;
        Ok(Stmt::Expr(value, line))
    }

    fn type_name(&mut self, after: &str) -> Result<Ty, String> {
        match self.peek().clone() {
            Tok::Ident(word) => {
                if word == "list" {
                    self.bump();
                    self.need_word("of", "after 'list',")?;
                    let elem = self.elem_name("after 'list of',")?;
                    return Ok(Ty::Array(elem));
                }
                if word == "function" {
                    self.bump();
                    let ft = self.func_type_tail(after)?;
                    return Ok(Ty::Func(std::rc::Rc::new(ft)));
                }
                if word == "record" {
                    self.bump();
                    let name = self.name("after 'record'")?;
                    let mut args = Vec::new();
                    if self.eat_word("of") {
                        loop {
                            if !self.eat_word("a") {
                                self.eat_word("an");
                            }
                            args.push(self.type_name("in a record's type arguments,")?);
                            if self.peek() != &Tok::Comma {
                                break;
                            }
                            self.bump();
                        }
                    }
                    return Ok(Ty::Record(name, args));
                }
                if word == "truth" {
                    self.bump();
                    if !self.eat_word("value") {
                        self.eat_word("values");
                    }
                    return Ok(Ty::Bool);
                }
                if word == "decimal" {
                    self.bump();
                    if !self.eat_word("number") {
                        self.eat_word("numbers");
                    }
                    return Ok(Ty::Float);
                }
                let ty = match word.as_str() {
                    "number" | "numbers" => Ty::Int,
                    "text" => Ty::Str,
                    "boolean" | "booleans" => Ty::Bool,
                    _ => {
                        // An unknown word is a kind's type parameter, such as
                        // `A` in `kind Pair of A and B:`.
                        self.bump();
                        return Ok(Ty::Var(word));
                    }
                };
                self.bump();
                Ok(ty)
            }
            other => Err(format!(
                "line {}: {after} I expected a kind of value ('a number', 'text', 'a truth value', 'a list of ...', or 'a function taking ... giving back ...'), but found {}",
                self.line(),
                other.describe()
            )),
        }
    }

    /// The rest of a function kind, after the word `function`:
    /// `taking TYPE, TYPE giving back TYPE`, or `giving back TYPE`.
    fn func_type_tail(&mut self, after: &str) -> Result<FuncTy, String> {
        let mut params = Vec::new();
        if self.eat_word("taking") {
            loop {
                if !self.eat_word("a") {
                    self.eat_word("an");
                }
                let param = self.type_name("in a function kind,")?;
                params.push(param);
                if self.peek() != &Tok::Comma {
                    break;
                }
                self.bump();
            }
        }
        self.need_word("giving", after)?;
        self.need_word("back", after)?;
        if !self.eat_word("a") {
            self.eat_word("an");
        }
        let ret = self.type_name("after 'giving back',")?;
        Ok(FuncTy { params, ret })
    }

    /// The plural item phrase after "of", such as `numbers`, `text`,
    /// `truth values`, or `lists of numbers`.
    fn elem_name(&mut self, after: &str) -> Result<Elem, String> {
        match self.peek().clone() {
            Tok::Ident(word) => {
                if word == "list" || word == "lists" {
                    self.bump();
                    self.need_word("of", "after 'lists',")?;
                    let inner = self.elem_name("after 'lists of',")?;
                    return Ok(inner.nested());
                }
                if word == "function" || word == "functions" {
                    self.bump();
                    // The item phrase names functions in the plural, but the
                    // kind itself still starts with `taking` or `giving back`.
                    let ft = self.func_type_tail(after)?;
                    return Ok(Elem::function(std::rc::Rc::new(ft)));
                }
                let base = match word.as_str() {
                    "number" | "numbers" => Base::Int,
                    "text" => Base::Str,
                    "truth" => {
                        self.bump();
                        if !self.eat_word("value") {
                            self.eat_word("values");
                        }
                        return Ok(Elem::BOOL);
                    }
                    "boolean" | "booleans" => Base::Bool,
                    _ => {
                        return Err(format!(
                            "line {}: {after} I expected 'numbers', 'text', 'truth values', or 'lists of ...', but found '{word}'",
                            self.line()
                        ))
                    }
                };
                self.bump();
                Ok(Elem::new(base, 0))
            }
            other => Err(format!(
                "line {}: {after} I expected a kind of item ('numbers', 'text', 'truth values', or 'lists of ...'), but found {}",
                self.line(),
                other.describe()
            )),
        }
    }

    fn name(&mut self, after: &str) -> Result<String, String> {
        match self.peek().clone() {
            Tok::Ident(s) => {
                self.bump();
                Ok(s)
            }
            other => Err(format!(
                "line {}: {after} I expected a name, but found {}",
                self.line(),
                other.describe()
            )),
        }
    }

    /// A name, optionally followed by `.part` pieces. Dots only appear in
    /// references to an imported module's names; declarations stay plain.
    fn qualified_name(&mut self, after: &str) -> Result<String, String> {
        let mut name = self.name(after)?;
        while self.peek() == &Tok::Dot {
            self.bump();
            let part = self.name("after '.'")?;
            name.push('.');
            name.push_str(&part);
        }
        Ok(name)
    }

    /// The parameters after `with`, including borrowed views written
    /// `as a view of ...`.
    fn param_list(&mut self) -> Result<Vec<Param>, String> {
        let mut params = Vec::new();
        loop {
            let pname = self.name("after 'with'")?;
            self.need_word("as", &format!("after the parameter '{pname}',"))?;
            // "a number", "an answer" and bare "number" all read fine.
            if !self.eat_word("a") {
                self.eat_word("an");
            }
            let borrowed = if self.is_word("view") {
                self.bump();
                self.need_word("of", "after 'view',")?;
                if !self.eat_word("a") {
                    self.eat_word("an");
                }
                true
            } else {
                false
            };
            let ty = self.type_name(&format!("for the parameter '{pname}',"))?;
            params.push(Param {
                name: pname,
                ty,
                borrowed,
            });
            if !self.eat_word("and") {
                break;
            }
        }
        Ok(params)
    }

    /// Does the current token start `a function with ...:` or `function ...:`?
    fn is_lambda_start(&self) -> bool {
        matches!(self.peek(), Tok::Ident(s) if is_function_word(s))
            || ((self.is_word("a") || self.is_word("an"))
                && matches!(self.peek_at(1), Tok::Ident(s) if is_function_word(s)))
    }

    /// Parse a function value after `be`; the caller knows the `be` is there.
    fn lambda_expr(&mut self) -> Result<Expr, String> {
        if !self.eat_word("a") {
            self.eat_word("an");
        }
        if !matches!(self.peek(), Tok::Ident(s) if is_function_word(s)) {
            return Err(format!(
                "line {}: to start a function value I expected 'function', 'func', 'fun', or 'fn', but found {}",
                self.line(),
                self.peek().describe()
            ));
        }
        self.bump();
        let params = if self.eat_word("with") {
            self.param_list()?
        } else {
            Vec::new()
        };
        self.need(Tok::Colon, "after the function value header,")?;
        let body = self.block("this function value")?;
        Ok(Expr::Lambda { params, body })
    }

    /// The value part of `call VALUE with ...`. This deliberately does not use
    /// the full primary parser: `call f with 1` must not turn `f with 1` into
    /// an ordinary call.
    fn call_target(&mut self) -> Result<Expr, String> {
        if self.is_word("the") && matches!(self.peek_at(1), Tok::Ident(s) if s == "function") {
            self.bump(); // "the"
            self.bump(); // "function"
            let name = self.qualified_name("after 'the function'")?;
            return Ok(Expr::FuncRef(name));
        }
        if self.peek() == &Tok::LParen {
            self.bump();
            let inner = self.expr(true)?;
            self.need(Tok::RParen, "to close this '('")?;
            return Ok(inner);
        }
        if matches!(self.peek(), Tok::Ident(_)) {
            let name = self.qualified_name("after 'call'")?;
            return Ok(Expr::Var(name));
        }
        Err(format!(
            "line {}: after 'call' I expected a function value, but found {}",
            self.line(),
            self.peek().describe()
        ))
    }

    /// The indented `field as TYPE` lines of a kind declaration.
    fn kind_fields(&mut self) -> Result<Vec<Param>, String> {
        self.need(Tok::Newline, "after the ':' on this kind line,")?;
        self.need(Tok::Indent, "to open the fields of this kind,")?;
        let mut fields = Vec::new();
        loop {
            while self.peek() == &Tok::Newline {
                self.bump();
            }
            match self.peek() {
                Tok::Dedent => {
                    self.bump();
                    break;
                }
                Tok::Eof => {
                    return Err(format!(
                        "line {}: this kind never finishes its fields",
                        self.line()
                    ))
                }
                _ => {}
            }
            let name = self.name("for a field name")?;
            self.need_word("as", &format!("after the field '{name}',"))?;
            if !self.eat_word("a") {
                self.eat_word("an");
            }
            let ty = self.type_name(&format!("for the field '{name}',"))?;
            self.end_of_line()?;
            fields.push(Param {
                name,
                ty,
                borrowed: false,
            });
        }
        Ok(fields)
    }

    fn block(&mut self, what: &str) -> Result<Vec<Stmt>, String> {
        self.need(Tok::Newline, &format!("after the ':' on {what} line,"))?;
        self.need(Tok::Indent, &format!("to open the body of {what},"))?;
        let mut stmts = Vec::new();
        loop {
            while self.peek() == &Tok::Newline {
                self.bump();
            }
            match self.peek() {
                Tok::Dedent => {
                    self.bump();
                    break;
                }
                Tok::Eof => {
                    return Err(format!(
                        "line {}: {what} never gets its body — indent the lines under it",
                        self.line()
                    ))
                }
                _ => stmts.push(self.stmt()?),
            }
        }
        if stmts.is_empty() {
            return Err(format!("line {}: {what} has an empty body", self.line()));
        }
        Ok(stmts)
    }

    fn expr(&mut self, allow_and: bool) -> Result<Expr, String> {
        self.or_expr(allow_and)
    }

    fn or_expr(&mut self, allow_and: bool) -> Result<Expr, String> {
        let mut left = self.and_expr(allow_and)?;
        while self.eat_word("or") {
            let right = self.and_expr(allow_and)?;
            left = Expr::Binary(BinOp::Or, Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn and_expr(&mut self, allow_and: bool) -> Result<Expr, String> {
        let mut left = self.comparison()?;
        while allow_and && self.eat_word("and") {
            let right = self.comparison()?;
            left = Expr::Binary(BinOp::And, Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn comparison(&mut self) -> Result<Expr, String> {
        let left = self.sum()?;

        let symbol_op = match self.peek() {
            Tok::EqEq => Some(BinOp::Eq),
            Tok::NotEq => Some(BinOp::NotEq),
            Tok::Lt => Some(BinOp::Lt),
            Tok::LtEq => Some(BinOp::LtEq),
            Tok::Gt => Some(BinOp::Gt),
            Tok::GtEq => Some(BinOp::GtEq),
            _ => None,
        };
        if let Some(op) = symbol_op {
            self.bump();
            let right = self.sum()?;
            return Ok(Expr::Binary(op, Box::new(left), Box::new(right)));
        }

        if self.eat_word("is") {
            let op = if self.eat_word("not") {
                BinOp::NotEq
            } else if self.eat_word("more") {
                self.need_word("than", "after 'is more',")?;
                BinOp::Gt
            } else if self.eat_word("less") {
                self.need_word("than", "after 'is less',")?;
                BinOp::Lt
            } else if self.eat_word("equal") {
                self.need_word("to", "after 'is equal',")?;
                BinOp::Eq
            } else if self.eat_word("at") {
                if self.eat_word("least") {
                    BinOp::GtEq
                } else if self.eat_word("most") {
                    BinOp::LtEq
                } else {
                    return Err(format!(
                        "line {}: after 'is at' I expected 'least' or 'most', but found {}",
                        self.line(),
                        self.peek().describe()
                    ));
                }
            } else {
                // A bare `is` is plain equality: `if name is "Rusk":`.
                BinOp::Eq
            };
            let right = self.sum()?;
            return Ok(Expr::Binary(op, Box::new(left), Box::new(right)));
        }

        Ok(left)
    }

    fn sum(&mut self) -> Result<Expr, String> {
        let mut left = self.term()?;
        loop {
            let op = match self.peek() {
                Tok::Plus => BinOp::Add,
                Tok::Minus => BinOp::Sub,
                _ => break,
            };
            self.bump();
            let right = self.term()?;
            left = Expr::Binary(op, Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn term(&mut self) -> Result<Expr, String> {
        let mut left = self.unary()?;
        loop {
            let op = match self.peek() {
                Tok::Star => BinOp::Mul,
                Tok::Slash => BinOp::Div,
                _ => break,
            };
            self.bump();
            let right = self.unary()?;
            left = Expr::Binary(op, Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn unary(&mut self) -> Result<Expr, String> {
        if self.peek() == &Tok::Minus {
            self.bump();
            let inner = self.unary()?;
            return Ok(Expr::Unary(UnOp::Neg, Box::new(inner)));
        }
        if self.is_word("not") {
            self.bump();
            let inner = self.unary()?;
            return Ok(Expr::Unary(UnOp::Not, Box::new(inner)));
        }
        self.primary()
    }

    fn primary(&mut self) -> Result<Expr, String> {
        if self.is_lambda_start() {
            return self.lambda_expr();
        }
        match self.peek().clone() {
            Tok::Int(n) => {
                self.bump();
                Ok(Expr::Int(n))
            }
            Tok::Float(n) => {
                self.bump();
                Ok(Expr::Float(n))
            }
            Tok::Str(s) => {
                self.bump();
                Ok(Expr::Str(s))
            }
            Tok::LParen => {
                self.bump();
                let e = self.expr(true)?;
                self.need(Tok::RParen, "to close this '('")?;
                Ok(e)
            }
            Tok::LBracket => {
                self.bump();
                let mut items = Vec::new();
                while self.peek() != &Tok::RBracket {
                    items.push(self.expr(true)?);
                    if self.peek() == &Tok::Comma {
                        self.bump();
                    } else {
                        break;
                    }
                }
                self.need(Tok::RBracket, "to close this '['")?;
                Ok(Expr::Array(items))
            }
            Tok::Ident(word) => {
                if word == "make"
                    && matches!(self.peek_at(1), Tok::Ident(s) if s == "simple")
                    && matches!(self.peek_at(2), Tok::Ident(s) if s == "window")
                {
                    self.bump(); // "make"
                    self.bump(); // "simple"
                    self.bump(); // "window"
                    return self.gui_window_tail();
                }
                if word == "add" && matches!(self.peek_at(1), Tok::Ident(s) if s == "simple") {
                    self.bump(); // "add"
                    self.bump(); // "simple"
                    let kind = match self.peek().clone() {
                        Tok::Ident(s) if s == "button" => {
                            self.bump();
                            GuiControlKind::Button
                        }
                        Tok::Ident(s) if s == "label" => {
                            self.bump();
                            GuiControlKind::Label
                        }
                        Tok::Ident(s) if s == "field" => {
                            self.bump();
                            GuiControlKind::Field
                        }
                        other => {
                            return Err(format!(
                                "line {}: after 'add simple' I expected 'button', 'label', or 'field', but found {}",
                                self.line(),
                                other.describe()
                            ))
                        }
                    };
                    return self.gui_control_tail(kind);
                }
                if word == "next"
                    && matches!(self.peek_at(1), Tok::Ident(s) if s == "simple")
                    && matches!(self.peek_at(2), Tok::Ident(s) if s == "event")
                {
                    self.bump();
                    self.bump();
                    self.bump();
                    return Ok(Expr::GuiNextEvent);
                }
                if word == "simple"
                    && matches!(self.peek_at(1), Tok::Ident(s) if s == "event")
                    && matches!(self.peek_at(2), Tok::Ident(s) if s == "control")
                {
                    self.bump();
                    self.bump();
                    self.bump();
                    return Ok(Expr::GuiEventControl);
                }
                if word == "simple"
                    && matches!(self.peek_at(1), Tok::Ident(s) if s == "text")
                    && matches!(self.peek_at(2), Tok::Ident(s) if s == "of")
                {
                    self.bump();
                    self.bump();
                    self.bump();
                    let control = self.expr(false)?;
                    return Ok(Expr::GuiControlText(Box::new(control)));
                }
                if word == "simple"
                    && matches!(self.peek_at(1), Tok::Ident(s) if s == "confirm")
                    && matches!(self.peek_at(2), Tok::Ident(s) if s == "with")
                {
                    self.bump();
                    self.bump();
                    self.bump();
                    let text = self.expr(true)?;
                    return Ok(Expr::GuiConfirm(Box::new(text)));
                }
                if word == "view" && matches!(self.peek_at(1), Tok::Ident(s) if s == "of") {
                    self.bump(); // "view"
                    self.bump(); // "of"
                    let inner = self.primary()?;
                    return Ok(Expr::View(Box::new(inner)));
                }
                if word == "a"
                    && matches!(self.peek_at(1), Tok::Ident(s) if s == "view")
                    && matches!(self.peek_at(2), Tok::Ident(s) if s == "of")
                {
                    self.bump(); // "a"
                    self.bump(); // "view"
                    self.bump(); // "of"
                    let inner = self.primary()?;
                    return Ok(Expr::View(Box::new(inner)));
                }
                if word == "the" && matches!(self.peek_at(1), Tok::Ident(s) if s == "function") {
                    self.bump(); // "the"
                    self.bump(); // "function"
                    let name = self.qualified_name("after 'the function'")?;
                    return Ok(Expr::FuncRef(name));
                }
                if word == "call" && matches!(self.peek_at(1), Tok::Ident(s) if s == "foreign") {
                    self.bump(); // "call"
                    self.bump(); // "foreign"
                                 // A name must not swallow the following `with` as its own
                                 // call, so parse the address like a call target.
                    let address =
                        if matches!(self.peek(), Tok::Ident(_)) || self.peek() == &Tok::LParen {
                            self.call_target()?
                        } else {
                            self.primary()?
                        };
                    let mut args = Vec::new();
                    if self.eat_word("with") {
                        loop {
                            args.push(self.expr(false)?);
                            if !self.eat_word("and") {
                                break;
                            }
                        }
                    }
                    return Ok(Expr::CallForeign {
                        address: Box::new(address),
                        args,
                    });
                }
                if word == "call"
                    && (matches!(self.peek_at(1), Tok::Ident(s) if s != "with")
                        || self.peek_at(1) == &Tok::LParen)
                {
                    self.bump(); // "call"
                    let func = self.call_target()?;
                    let mut args = Vec::new();
                    if self.eat_word("with") {
                        loop {
                            args.push(self.expr(false)?);
                            if !self.eat_word("and") {
                                break;
                            }
                        }
                    }
                    return Ok(Expr::CallValue {
                        func: Box::new(func),
                        args,
                    });
                }
                if (word == "empty" && matches!(self.peek_at(1), Tok::Ident(s) if s == "list"))
                    || (word == "an"
                        && matches!(self.peek_at(1), Tok::Ident(s) if s == "empty")
                        && matches!(self.peek_at(2), Tok::Ident(s) if s == "list"))
                {
                    self.eat_word("an");
                    self.bump(); // "empty"
                    self.need_word("list", "after 'empty',")?;
                    self.need_word("of", "after 'empty list',")?;
                    let elem = self.elem_name("after 'empty list of',")?;
                    return Ok(Expr::EmptyArray(elem));
                }
                if word == "length" && matches!(self.peek_at(1), Tok::Ident(s) if s == "of") {
                    self.bump(); // "length"
                    self.bump(); // "of"
                    let inner = self.primary()?;
                    return Ok(Expr::Length(Box::new(inner)));
                }
                if word == "argument" {
                    self.bump(); // "argument"
                    if self.eat_word("count") {
                        return Ok(Expr::ArgCount);
                    }
                    let n = self.primary()?;
                    return Ok(Expr::Argument(Box::new(n)));
                }
                if word == "number" && matches!(self.peek_at(1), Tok::Ident(s) if s == "at") {
                    self.bump(); // "number"
                    self.bump(); // "at"
                    let address = self.primary()?;
                    return Ok(Expr::NumberAt(Box::new(address)));
                }
                if word == "number"
                    && matches!(self.peek_at(1), Tok::Ident(s) if s == "of")
                    && matches!(self.peek_at(2), Tok::Ident(s) if s == "arguments")
                {
                    self.bump(); // "number"
                    self.bump(); // "of"
                    self.bump(); // "arguments"
                    return Ok(Expr::ArgCount);
                }
                if word == "environment" {
                    self.bump(); // "environment"
                    let name = self.primary()?;
                    return Ok(Expr::Environment(Box::new(name)));
                }
                if word == "read" {
                    self.bump(); // "read"
                    if self.eat_word("line") {
                        if self.eat_word("from") {
                            let socket = self.expr(false)?;
                            return Ok(Expr::ReadFrom {
                                socket: Box::new(socket),
                                line: true,
                            });
                        }
                        return Ok(Expr::ReadLine);
                    }
                    if self.eat_word("all") {
                        if self.eat_word("from") {
                            let socket = self.expr(false)?;
                            return Ok(Expr::ReadFrom {
                                socket: Box::new(socket),
                                line: false,
                            });
                        }
                        self.need_word("input", "after 'read all',")?;
                        return Ok(Expr::ReadAll);
                    }
                    if self.eat_word("key") {
                        return Ok(Expr::ReadKey);
                    }
                    if self.eat_word("file") {
                        let path = self.primary()?;
                        return Ok(Expr::ReadFile(Box::new(path)));
                    }
                    if self.eat_word("up") {
                        self.need_word("to", "after 'read up',")?;
                        let count = self.expr(true)?;
                        self.eat_word("bytes");
                        self.need_word("from", "after the byte count in 'read up to',")?;
                        let socket = self.expr(false)?;
                        return Ok(Expr::ReadUpTo {
                            socket: Box::new(socket),
                            count: Box::new(count),
                        });
                    }
                    return Err(format!(
                        "line {}: after 'read' I expected 'line', 'all input', 'key', 'file', or 'up to', but found {}",
                        self.line(),
                        self.peek().describe()
                    ));
                }
                if word == "connect" {
                    self.bump(); // "connect"
                    self.need_word("to", "after 'connect',")?;
                    let host = self.expr(false)?;
                    self.need_word("at", "after the host in 'connect',")?;
                    let port = self.expr(false)?;
                    return Ok(Expr::Connect {
                        host: Box::new(host),
                        port: Box::new(port),
                    });
                }
                if word == "listen" {
                    self.bump(); // "listen"
                    self.need_word("at", "after 'listen',")?;
                    let port = self.expr(false)?;
                    return Ok(Expr::Listen(Box::new(port)));
                }
                if word == "accept" {
                    self.bump(); // "accept"
                    self.need_word("from", "after 'accept',")?;
                    let listener = self.expr(false)?;
                    return Ok(Expr::Accept(Box::new(listener)));
                }
                if word == "wait" {
                    self.bump(); // "wait"
                    self.need_word("for", "after 'wait',")?;
                    if self.eat_word("one") {
                        self.need_word("of", "after 'wait for one',")?;
                        let descriptors = self.expr(false)?;
                        self.need_word("for", "after the descriptors in 'wait for one of',")?;
                        let millis = self.expr(true)?;
                        self.eat_word("milliseconds");
                        return Ok(Expr::WaitAny {
                            descriptors: Box::new(descriptors),
                            millis: Box::new(millis),
                        });
                    }
                    let socket = self.expr(false)?;
                    self.need_word("for", "after the descriptor in 'wait for',")?;
                    let millis = self.expr(true)?;
                    self.eat_word("milliseconds");
                    return Ok(Expr::WaitFor {
                        socket: Box::new(socket),
                        millis: Box::new(millis),
                    });
                }
                if word == "list" && matches!(self.peek_at(1), Tok::Ident(s) if s == "directory") {
                    self.bump(); // "list"
                    self.bump(); // "directory"
                    let path = self.primary()?;
                    return Ok(Expr::ListDirectory(Box::new(path)));
                }
                if word == "file" && matches!(self.peek_at(1), Tok::Ident(s) if s == "exists") {
                    self.bump(); // "file"
                    self.bump(); // "exists"
                    let path = self.primary()?;
                    return Ok(Expr::FileExists(Box::new(path)));
                }
                if word == "all" && matches!(self.peek_at(1), Tok::Ident(s) if s == "arguments") {
                    self.bump(); // "all"
                    self.bump(); // "arguments"
                    return Ok(Expr::AllArguments);
                }
                if word == "run" && matches!(self.peek_at(1), Tok::Ident(s) if s == "command") {
                    self.bump(); // "run"
                    self.bump(); // "command"
                    let command = self.expr(true)?;
                    return Ok(Expr::RunCommand(Box::new(command)));
                }
                if word == "byte" && matches!(self.peek_at(1), Tok::Ident(s) if s == "at") {
                    self.bump(); // "byte"
                    self.bump(); // "at"
                    let address = self.primary()?;
                    return Ok(Expr::ByteAt(Box::new(address)));
                }
                if word == "byte"
                    && matches!(self.peek_at(1), Tok::Ident(s) if s == "value")
                    && matches!(self.peek_at(2), Tok::Ident(s) if s == "of")
                {
                    self.bump(); // "byte"
                    self.bump(); // "value"
                    self.bump(); // "of"
                    let text = self.primary()?;
                    return Ok(Expr::ByteValue(Box::new(text)));
                }
                if word == "field"
                    && matches!(self.peek_at(1), Tok::Ident(_))
                    && matches!(self.peek_at(2), Tok::Ident(s) if s == "of")
                {
                    self.bump(); // "field"
                    let name = self.name("after 'field'")?;
                    self.bump(); // "of"
                    let record = self.primary()?;
                    return Ok(Expr::Field {
                        record: Box::new(record),
                        name,
                    });
                }
                if word == "decimal" && matches!(self.peek_at(1), Tok::Ident(s) if s == "of") {
                    self.bump(); // "decimal"
                    self.bump(); // "of"
                    let inner = self.primary()?;
                    return Ok(Expr::ToDecimal(Box::new(inner)));
                }
                if word == "whole" && matches!(self.peek_at(1), Tok::Ident(s) if s == "of") {
                    self.bump(); // "whole"
                    self.bump(); // "of"
                    let inner = self.primary()?;
                    return Ok(Expr::ToWhole(Box::new(inner)));
                }
                if word == "rounded" && matches!(self.peek_at(1), Tok::Ident(s) if s == "of") {
                    self.bump(); // "rounded"
                    self.bump(); // "of"
                    let inner = self.primary()?;
                    return Ok(Expr::ToRounded(Box::new(inner)));
                }
                if word == "reserve" {
                    self.bump(); // "reserve"
                    let count = self.expr(true)?;
                    self.need_word("bytes", "after the size in 'reserve',")?;
                    self.need_word("of", "after the size in 'reserve ... bytes',")?;
                    self.need_word("code", "after 'reserve ... bytes of',")?;
                    return Ok(Expr::MapCode(Box::new(count)));
                }
                if word == "copy" && matches!(self.peek_at(1), Tok::Ident(s) if s == "of") {
                    self.bump(); // "copy"
                    self.bump(); // "of"
                    let inner = self.primary()?;
                    return Ok(Expr::Copy(Box::new(inner)));
                }
                if word == "part" && self.starts_index() {
                    self.bump(); // "part"
                    let from = self.expr(true)?;
                    self.need_word("to", "after the start of the part,")?;
                    let to = self.expr(true)?;
                    self.need_word("of", "after the end of the part,")?;
                    let text = self.primary()?;
                    return Ok(Expr::Part {
                        text: Box::new(text),
                        from: Box::new(from),
                        to: Box::new(to),
                    });
                }
                if word == "letter" && self.starts_index() {
                    self.bump(); // "letter"
                    let n = self.expr(true)?;
                    self.need_word("of", "after the letter number,")?;
                    let text = self.primary()?;
                    return Ok(Expr::Letter(Box::new(n), Box::new(text)));
                }
                if word == "item" && self.starts_index() {
                    self.bump(); // "item"
                    let index = self.expr(true)?;
                    self.need_word("of", "after the item number,")?;
                    let array = self.primary()?;
                    return Ok(Expr::Item(Box::new(index), Box::new(array)));
                }

                self.bump();
                match word.as_str() {
                    "true" => Ok(Expr::Bool(true)),
                    "false" => Ok(Expr::Bool(false)),
                    _ => {
                        let mut name = word;
                        while self.peek() == &Tok::Dot {
                            self.bump();
                            let part = self.name("after '.'")?;
                            name.push('.');
                            name.push_str(&part);
                        }
                        if self.eat_word("with") {
                            let mut args = Vec::new();
                            loop {
                                args.push(self.expr(false)?);
                                if !self.eat_word("and") {
                                    break;
                                }
                            }
                            Ok(Expr::Call(name, args))
                        } else {
                            Ok(Expr::Var(name))
                        }
                    }
                }
            }
            other => Err(format!(
                "line {}: I expected a value here, but found {}",
                self.line(),
                other.describe()
            )),
        }
    }
}

fn is_function_word(word: &str) -> bool {
    matches!(word, "function" | "func" | "fun" | "fn")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::lex;

    fn p(src: &str) -> Program {
        parse(lex(src).unwrap()).unwrap()
    }

    #[test]
    fn say_a_number() {
        let prog = p("say 42\n");
        assert_eq!(prog.stmts, vec![Stmt::Say(Expr::Int(42), 1)]);
    }

    #[test]
    fn english_comparison() {
        let prog = p("if x is more than 3:\n    say \"big\"\n");
        match &prog.stmts[0] {
            Stmt::If { cond, .. } => match cond {
                Expr::Binary(BinOp::Gt, _, _) => {}
                other => panic!("expected a 'more than' comparison, got {other:?}"),
            },
            other => panic!("expected an if, got {other:?}"),
        }
    }

    #[test]
    fn precedence_is_multiplication_first() {
        let prog = p("say 1 + 2 * 3\n");
        match &prog.stmts[0] {
            Stmt::Say(Expr::Binary(BinOp::Add, _, right), _) => {
                assert!(matches!(**right, Expr::Binary(BinOp::Mul, _, _)));
            }
            other => panic!("unexpected: {other:?}"),
        }
    }

    #[test]
    fn otherwise_attaches_to_if() {
        let prog = p("if x:\n    say \"a\"\notherwise:\n    say \"b\"\n");
        match &prog.stmts[0] {
            Stmt::If { other, .. } => assert_eq!(other.len(), 1),
            other => panic!("unexpected: {other:?}"),
        }
    }

    #[test]
    fn otherwise_if_is_a_nested_if() {
        let src = "if x:\n    say \"a\"\notherwise if y:\n    say \"b\"\n";
        let prog = p(src);
        match &prog.stmts[0] {
            Stmt::If { other, .. } => match &other[0] {
                Stmt::If { .. } => {}
                other => panic!("expected a nested if, got {other:?}"),
            },
            other => panic!("unexpected: {other:?}"),
        }
    }

    #[test]
    fn else_is_another_spelling_of_otherwise() {
        let prog = p("if x:\n    say \"a\"\nelse:\n    say \"b\"\n");
        match &prog.stmts[0] {
            Stmt::If { other, .. } => assert_eq!(other.len(), 1),
            other => panic!("unexpected: {other:?}"),
        }
    }

    #[test]
    fn else_if_is_a_nested_if() {
        let src = "if x:\n    say \"a\"\nelse if y:\n    say \"b\"\n";
        let prog = p(src);
        match &prog.stmts[0] {
            Stmt::If { other, .. } => match &other[0] {
                Stmt::If { .. } => {}
                other => panic!("expected a nested if, got {other:?}"),
            },
            other => panic!("unexpected: {other:?}"),
        }
    }

    #[test]
    fn unless_negates_the_condition() {
        let prog = p("unless x is 0:\n    say \"nonzero\"\n");
        match &prog.stmts[0] {
            Stmt::If { cond, .. } => match cond {
                Expr::Unary(UnOp::Not, inner) => {
                    assert!(matches!(**inner, Expr::Binary(BinOp::Eq, ..)));
                }
                other => panic!("expected 'not ...', got {other:?}"),
            },
            other => panic!("unexpected: {other:?}"),
        }
    }

    #[test]
    fn until_negates_the_loop_condition() {
        let prog = p("until x is 0:\n    say x\n");
        match &prog.stmts[0] {
            Stmt::While { cond, .. } => match cond {
                Expr::Unary(UnOp::Not, inner) => {
                    assert!(matches!(**inner, Expr::Binary(BinOp::Eq, ..)));
                }
                other => panic!("expected 'not ...', got {other:?}"),
            },
            other => panic!("unexpected: {other:?}"),
        }
    }

    #[test]
    fn function_words_declare_named_functions() {
        for word in ["function", "func", "fun", "fn", "define"] {
            let src = format!("{word} add with a as a number:\n    return a + 1\n");
            let prog = p(&src);
            match &prog.stmts[0] {
                Stmt::FuncDef { name, body, .. } => {
                    assert_eq!(name, "add");
                    assert!(matches!(body[0], Stmt::GiveBack(_, _)));
                }
                other => panic!("unexpected for {word}: {other:?}"),
            }
        }
    }

    #[test]
    fn const_and_var_are_optional_spellings() {
        let prog = p("var count be 0\nconst answer be 42\n");
        assert!(matches!(prog.stmts[0], Stmt::Let { .. }));
        assert!(matches!(prog.stmts[1], Stmt::Const { .. }));
    }

    #[test]
    fn a_trailing_bang_is_optional() {
        let prog = p("say \"hi\"!\nlet x be 1!\nset x to 2!\nreturn x!\n");
        assert!(matches!(prog.stmts[0], Stmt::Say(_, _)));
        assert!(matches!(prog.stmts[1], Stmt::Let { .. }));
        assert!(matches!(prog.stmts[2], Stmt::Set { .. }));
        assert!(matches!(prog.stmts[3], Stmt::GiveBack(_, _)));
    }

    #[test]
    fn while_parses() {
        let prog = p("while x is less than 3:\n    say x\n");
        match &prog.stmts[0] {
            Stmt::While { body, .. } => assert_eq!(body.len(), 1),
            other => panic!("unexpected: {other:?}"),
        }
    }

    #[test]
    fn for_each_parses() {
        let prog = p("for each n from 1 to 3:\n    say n\n");
        match &prog.stmts[0] {
            Stmt::ForEach { name, body, .. } => {
                assert_eq!(name, "n");
                assert_eq!(body.len(), 1);
            }
            other => panic!("unexpected: {other:?}"),
        }
    }

    #[test]
    fn bare_is_means_equality() {
        let prog = p("say \"a\" is \"a\"\n");
        assert!(matches!(
            &prog.stmts[0],
            Stmt::Say(Expr::Binary(BinOp::Eq, ..), _)
        ));
    }

    #[test]
    fn text_operations_parse() {
        let prog = p("say length of \"hello\"\n");
        assert!(matches!(&prog.stmts[0], Stmt::Say(Expr::Length(_), _)));

        let prog = p("say letter 2 of \"hello\"\n");
        assert!(matches!(&prog.stmts[0], Stmt::Say(Expr::Letter(..), _)));

        let prog = p("say part 2 to 4 of \"hello\"\n");
        assert!(matches!(&prog.stmts[0], Stmt::Say(Expr::Part { .. }, _)));
    }

    #[test]
    fn letter_can_still_be_a_variable_name() {
        let prog = p("say letter\n");
        assert!(matches!(&prog.stmts[0], Stmt::Say(Expr::Var(name), _) if name == "letter"));

        let prog = p("say letter + 1\n");
        assert!(matches!(
            &prog.stmts[0],
            Stmt::Say(Expr::Binary(BinOp::Add, ..), _)
        ));
    }

    #[test]
    fn lists_and_items_parse() {
        let prog = p("let xs be [1, 2, 3]\n");
        match &prog.stmts[0] {
            Stmt::Let {
                value: Expr::Array(items),
                ..
            } => assert_eq!(items.len(), 3),
            other => panic!("unexpected: {other:?}"),
        }

        let prog = p("let empty be an empty list of text\n");
        match &prog.stmts[0] {
            Stmt::Let {
                value: Expr::EmptyArray(Elem::STR),
                ..
            } => {}
            other => panic!("unexpected: {other:?}"),
        }

        let prog = p("say item 2 of xs\n");
        assert!(matches!(&prog.stmts[0], Stmt::Say(Expr::Item(..), _)));

        let prog = p("set item 2 of xs to 9\n");
        assert!(matches!(&prog.stmts[0], Stmt::SetItem { .. }));

        let prog = p("for each x in xs:\n    say x\n");
        match &prog.stmts[0] {
            Stmt::ForEachIn { name, body, .. } => {
                assert_eq!(name, "x");
                assert_eq!(body.len(), 1);
            }
            other => panic!("unexpected: {other:?}"),
        }

        let prog = p("to takes with xs as a list of numbers:\n    give back length of xs\n");
        match &prog.stmts[0] {
            Stmt::FuncDef { params, .. } => assert_eq!(params[0].ty, Ty::Array(Elem::INT)),
            other => panic!("unexpected: {other:?}"),
        }
    }

    #[test]
    fn remove_parses_both_forms() {
        let prog = p("remove last from xs\n");
        match &prog.stmts[0] {
            Stmt::Remove { index, name, .. } => {
                assert!(index.is_none());
                assert_eq!(name, "xs");
            }
            other => panic!("unexpected: {other:?}"),
        }

        let prog = p("remove item 2 from xs\n");
        match &prog.stmts[0] {
            Stmt::Remove {
                index: Some(Expr::Int(2)),
                name,
                ..
            } => assert_eq!(name, "xs"),
            other => panic!("unexpected: {other:?}"),
        }

        let prog = p("remove item n + 1 from xs\n");
        assert!(matches!(
            &prog.stmts[0],
            Stmt::Remove {
                index: Some(Expr::Binary(BinOp::Add, ..)),
                ..
            }
        ));
    }

    #[test]
    fn remove_needs_a_target_and_from() {
        let err = parse(lex("remove from xs\n").unwrap()).unwrap_err();
        assert!(err.contains("expected 'last' or 'item N'"), "{err}");

        let err = parse(lex("remove last xs\n").unwrap()).unwrap_err();
        assert!(err.contains("'from'"), "{err}");

        let err = parse(lex("remove item 2 xs\n").unwrap()).unwrap_err();
        assert!(err.contains("'from'"), "{err}");
    }

    #[test]
    fn constants_and_imports_parse() {
        let prog = p("constant pi be 3\n");
        assert!(matches!(&prog.stmts[0], Stmt::Const { name, .. } if name == "pi"));

        let prog = p("variable x be 1\n");
        assert!(matches!(&prog.stmts[0], Stmt::Let { name, .. } if name == "x"));

        let prog = p("import \"lib/helpers\"\n");
        match &prog.stmts[0] {
            Stmt::Import { path, line, .. } => {
                assert_eq!(path, "lib/helpers");
                assert_eq!(*line, 1);
            }
            other => panic!("unexpected: {other:?}"),
        }
    }

    #[test]
    fn empty_can_still_be_a_variable_name() {
        let prog = p("let empty be 0\nsay empty + 1\n");
        assert!(matches!(
            &prog.stmts[1],
            Stmt::Say(Expr::Binary(BinOp::Add, ..), _)
        ));
    }

    #[test]
    fn named_and_selective_imports_parse() {
        let prog = p("import \"math\" as math\n");
        assert!(matches!(
            &prog.stmts[0],
            Stmt::Import { path, alias: Some(alias), names, .. }
                if path == "math" && alias == "math" && names.is_empty()
        ));

        let prog = p("from \"math\" import double\n");
        match &prog.stmts[0] {
            Stmt::Import {
                path, alias, names, ..
            } => {
                assert_eq!(path, "math");
                assert!(alias.is_none());
                assert_eq!(names, &vec![("double".to_string(), None)]);
            }
            other => panic!("unexpected: {other:?}"),
        }

        let prog = p("from \"math\" import double as twice, pi\n");
        assert!(matches!(
            &prog.stmts[0],
            Stmt::Import { names, .. }
                if names == &vec![
                    ("double".to_string(), Some("twice".to_string())),
                    ("pi".to_string(), None),
                ]
        ));
    }

    #[test]
    fn exports_parse() {
        let prog = p("export \"math\"\n");
        assert!(matches!(
            &prog.stmts[0],
            Stmt::Export { path: Some(path), names, .. } if path == "math" && names.is_empty()
        ));

        let prog = p("export \"math\" as m\n");
        assert!(matches!(
            &prog.stmts[0],
            Stmt::Export { path: Some(path), alias: Some(alias), .. }
                if path == "math" && alias == "m"
        ));

        let prog = p("export double, add as plus from \"math\"\n");
        assert!(matches!(
            &prog.stmts[0],
            Stmt::Export { path: Some(path), names, .. }
                if path == "math"
                    && names == &vec![
                        ("double".to_string(), None),
                        ("add".to_string(), Some("plus".to_string())),
                    ]
        ));

        let prog = p("export double, add\n");
        assert!(matches!(
            &prog.stmts[0],
            Stmt::Export { path: None, names, .. }
                if names == &vec![
                    ("double".to_string(), None),
                    ("add".to_string(), None),
                ]
        ));
    }

    #[test]
    fn dotted_names_are_references() {
        let prog = p("say math.double with 2\nsay math.answer\n");
        assert!(matches!(
            &prog.stmts[0],
            Stmt::Say(Expr::Call(name, args), _)
                if name == "math.double" && args.len() == 1
        ));
        assert!(matches!(
            &prog.stmts[1],
            Stmt::Say(Expr::Var(name), _) if name == "math.answer"
        ));
    }

    #[test]
    fn nested_list_types_parse() {
        let prog = p("let xs be an empty list of lists of numbers\n");
        assert!(matches!(
            &prog.stmts[0],
            Stmt::Let {
                value: Expr::EmptyArray(elem),
                ..
            } if elem.depth() == 1 && elem.base() == Base::Int
        ));

        let prog = p("to rows with xs as a list of lists of text:\n    give back xs\n");
        match &prog.stmts[0] {
            Stmt::FuncDef { params, .. } => {
                let elem = params[0].ty.elem().unwrap();
                assert_eq!(elem.depth(), 1);
                assert_eq!(elem.base(), Base::Str);
            }
            other => panic!("unexpected: {other:?}"),
        }
    }

    #[test]
    fn borrowed_parameters_parse_as_views() {
        let prog =
            p("to total with xs as a view of a list of numbers:\n    give back item 1 of xs\n");
        match &prog.stmts[0] {
            Stmt::FuncDef { params, .. } => {
                assert!(params[0].borrowed);
                assert_eq!(params[0].ty, Ty::Array(Elem::INT));
            }
            other => panic!("unexpected: {other:?}"),
        }
    }

    #[test]
    fn function_values_parse() {
        let prog = p("let add be a function with n as a number:\n    give back n + 1\n");
        match &prog.stmts[0] {
            Stmt::Let {
                value: Expr::Lambda { params, body },
                ..
            } => {
                assert_eq!(params.len(), 1);
                assert_eq!(params[0].ty, Ty::Int);
                assert_eq!(body.len(), 1);
            }
            other => panic!("unexpected: {other:?}"),
        }
    }

    #[test]
    fn views_named_functions_and_indirect_calls_parse() {
        let prog = p("let f be the function double\nsay call f with 2\nlet v be a view of xs\n");
        assert!(matches!(
            &prog.stmts[0],
            Stmt::Let {
                value: Expr::FuncRef(name),
                ..
            } if name == "double"
        ));
        assert!(matches!(
            &prog.stmts[1],
            Stmt::Say(
                Expr::CallValue { func, args },
                _
            ) if matches!(&**func, Expr::Var(name) if name == "f") && args.len() == 1
        ));
        assert!(matches!(
            &prog.stmts[2],
            Stmt::Let {
                value: Expr::View(inner),
                ..
            } if matches!(&**inner, Expr::Var(name) if name == "xs")
        ));
    }

    #[test]
    fn simple_gui_forms_parse() {
        let prog = p(concat!(
            "let w be make simple window titled \"Hi\" wide 320 high 200\n",
            "let b be add simple button to w labelled \"Press\" at 10 and 10 sized 100 and 30\n",
            "let l be add simple label to w labelled \"Text\" at 10 and 50 sized 100 and 30\n",
            "let f be add simple field to w labelled \"Name\" at 10 and 90 sized 100 and 30\n",
            "show simple window w\n",
            "set simple text of b to \"Thanks\"\n",
            "say simple text of f\n",
            "show simple message \"Done\"\n",
            "say simple confirm with \"OK?\"\n",
            "pump simple events\n",
            "say next simple event\n",
            "say simple event control\n",
            "close simple window\n",
        ));
        assert_eq!(prog.stmts.len(), 13);
        assert!(matches!(
            &prog.stmts[0],
            Stmt::Let {
                value: Expr::GuiWindow { .. },
                ..
            }
        ));
        for (index, kind) in [
            (1usize, GuiControlKind::Button),
            (2, GuiControlKind::Label),
            (3, GuiControlKind::Field),
        ] {
            assert!(matches!(
                &prog.stmts[index],
                Stmt::Let {
                    value: Expr::GuiControl { kind: got, .. },
                    ..
                } if *got == kind
            ));
        }
        assert!(matches!(&prog.stmts[4], Stmt::GuiShow(_, _)));
        assert!(matches!(&prog.stmts[5], Stmt::GuiSetText { .. }));
        assert!(matches!(
            &prog.stmts[6],
            Stmt::Say(Expr::GuiControlText(_), _)
        ));
        assert!(matches!(&prog.stmts[7], Stmt::GuiMessage(_, _)));
        assert!(matches!(&prog.stmts[8], Stmt::Say(Expr::GuiConfirm(_), _)));
        assert!(matches!(&prog.stmts[9], Stmt::GuiPump(_)));
        assert!(matches!(&prog.stmts[10], Stmt::Say(Expr::GuiNextEvent, _)));
        assert!(matches!(
            &prog.stmts[11],
            Stmt::Say(Expr::GuiEventControl, _)
        ));
        assert!(matches!(&prog.stmts[12], Stmt::GuiClose(_)));
    }
}
