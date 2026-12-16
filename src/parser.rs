use crate::lexer::{Token, is_ident_start, lex};
use crate::syntax::*;
use crate::{Diagnostic, Span, Spanned};

type Result<T> = std::result::Result<T, Diagnostic>;

/// Parse a single source. Package compilation parses each file independently.
pub fn parse(source: &str) -> Result<Module> {
    parse_file(source, 0)
}

pub(crate) fn parse_file(source: &str, file: usize) -> Result<Module> {
    let mut parser = Parser {
        tokens: lex(source, file)?,
        pos: 0,
        depth: 0,
    };
    let mut items = Vec::new();
    while !parser.eof() {
        items.push(parser.item()?);
    }
    Ok(Module { items })
}

struct Parser<'s> {
    tokens: Vec<Spanned<Token<'s>>>,
    pos: usize,
    depth: usize,
}

const KEYWORDS: &[&str] = &[
    "pub", "multi", "fn", "const", "type", "enum", "struct", "let", "mut", "return", "if", "else",
    "match", "for", "in", "while", "break", "continue", "true", "false", "is",
];

impl<'s> Parser<'s> {
    fn token(&self) -> &Token<'s> {
        &self.tokens[self.pos].value
    }
    fn text(&self) -> &'s str {
        self.token().text()
    }
    fn span(&self) -> Span {
        self.tokens[self.pos].span
    }
    fn since(&self, start: Span) -> Span {
        start.through(self.tokens[self.pos - 1].span)
    }
    fn eof(&self) -> bool {
        self.token() == &Token::End
    }
    fn eat(&mut self, s: &str) -> bool {
        if self.text() == s {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn expect(&mut self, s: &str) -> Result<()> {
        if self.eat(s) {
            Ok(())
        } else {
            Err(self.span().error(format!("expected `{s}`")))
        }
    }

    fn ident(&mut self) -> Result<Ident> {
        let name = self.text();
        if !name.chars().next().is_some_and(is_ident_start) || KEYWORDS.contains(&name) {
            return Err(self.span().error("expected an identifier"));
        }
        let ident = self.span().at(name.to_owned());
        self.pos += 1;
        Ok(ident)
    }

    fn nested<T>(&mut self, f: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        if self.depth >= 96 {
            return Err(self.span().error("nesting limit exceeded"));
        }
        self.depth += 1;
        let value = f(self);
        self.depth -= 1;
        value
    }

    fn comma_list<T>(
        &mut self,
        end: &str,
        mut parse: impl FnMut(&mut Self) -> Result<T>,
    ) -> Result<Vec<T>> {
        let mut result = Vec::new();
        while !self.eat(end) {
            result.push(parse(self)?);
            if self.eat(end) {
                break;
            }
            self.expect(",")?;
        }
        Ok(result)
    }

    fn param(&mut self) -> Result<(Ident, Type)> {
        let name = self.ident()?;
        self.expect(":")?;
        Ok((name, self.ty()?))
    }

    fn angle_list<T>(&mut self, mut parse: impl FnMut(&mut Self) -> Result<T>) -> Result<Vec<T>> {
        if !self.eat("<") {
            return Ok(Vec::new());
        }
        let mut args = vec![parse(self)?];
        while self.eat(",") && !self.text().starts_with('>') {
            args.push(parse(self)?);
        }
        // In a type argument list a closing angle can be immediately
        // followed by another angle or by a binding's equals sign.
        if matches!(self.text(), ">>" | ">=") {
            let span = self.span();
            let rest = Span {
                start: span.start + 1,
                ..span
            }
            .at(Token::Text(&self.text()[1..]));
            self.tokens[self.pos] = Span {
                end: span.start + 1,
                ..span
            }
            .at(Token::Text(">"));
            self.tokens.insert(self.pos + 1, rest);
        }
        self.expect(">")?;
        Ok(args)
    }

    fn item(&mut self) -> Result<Item> {
        let public = self.eat("pub");
        let multi = self.eat("multi");
        let (name, kind) = if self.eat("fn") {
            let name = self.ident()?;
            let generics = self.angle_list(Self::ident)?;
            self.expect("(")?;
            let params = self.comma_list(")", Self::param)?;
            let result = if self.eat("->") {
                self.ty()?
            } else {
                name.span.at(TypeKind::Tuple(vec![]))
            };
            let body = self.block()?;
            (
                name,
                ItemKind::Function {
                    multi,
                    generics,
                    params,
                    result,
                    body,
                },
            )
        } else if multi {
            return Err(self.span().error("expected `fn` after `multi`"));
        } else if self.eat("type") {
            let name = self.ident()?;
            self.expect("=")?;
            let ty = self.ty()?;
            self.expect(";")?;
            (name, ItemKind::Alias(ty))
        } else if self.eat("struct") {
            let name = self.ident()?;
            let generics = self.angle_list(Self::ident)?;
            self.expect("{")?;
            (
                name,
                ItemKind::Struct(generics, self.comma_list("}", Self::param)?),
            )
        } else if self.eat("enum") {
            let name = self.ident()?;
            let generics = self.angle_list(Self::ident)?;
            self.expect("{")?;
            let variants = self.comma_list("}", |p| {
                let variant = p.ident()?;
                let fields = if p.eat("(") {
                    p.comma_list(")", Self::ty)?
                } else {
                    vec![]
                };
                Ok((variant, fields))
            })?;
            (name, ItemKind::Enum(generics, variants))
        } else if self.eat("const") {
            let (name, ty) = self.param()?;
            self.expect("=")?;
            let expr = self.expr()?;
            self.expect(";")?;
            (name, ItemKind::Const(ty, expr))
        } else {
            return Err(self.span().error("expected a package declaration")
                .help("Use `fn`, `const`, `type`, `struct`, or `enum`. Put executable statements in a function."));
        };
        Ok(Item { public, name, kind })
    }

    fn ty(&mut self) -> Result<Type> {
        self.nested(|p| {
            let first = p.type_atom()?;
            if p.text() != "|" {
                return Ok(first);
            }
            let start = first.span;
            let mut members = vec![first];
            while p.eat("|") {
                members.push(p.type_atom()?);
            }
            Ok(p.since(start).at(TypeKind::Union(members)))
        })
    }

    fn type_atom(&mut self) -> Result<Type> {
        let start = self.span();
        let kind = if self.eat("[") {
            let elem = self.ty()?;
            self.expect("]")?;
            TypeKind::List(Box::new(elem))
        } else if self.eat("(") {
            let mut params = self.comma_list(")", Self::ty)?;
            if self.eat("=>") {
                TypeKind::Function(params, Box::new(self.ty()?))
            } else if params.len() == 1 && self.tokens[self.pos - 2].value.text() != "," {
                return Ok(params.pop().unwrap());
            } else {
                TypeKind::Tuple(params)
            }
        } else {
            TypeKind::Named(self.ident()?.value, self.angle_list(Self::ty)?)
        };
        Ok(self.since(start).at(kind))
    }

    fn block(&mut self) -> Result<Block> {
        self.nested(Self::block_inner)
    }

    fn block_inner(&mut self) -> Result<Block> {
        let start = self.span();
        self.expect("{")?;
        let mut stmts = Vec::new();
        let mut tail = None;
        while self.text() != "}" {
            if self.eof() {
                return Err(self.span().error("expected `}` to close the block"));
            }
            let stmt_start = self.span();
            let stmt = if self.eat("let") {
                let mutable = self.eat("mut");
                let name = self.ident()?;
                let ty = if self.eat(":") {
                    Some(self.ty()?)
                } else {
                    None
                };
                self.expect("=")?;
                let init = self.expr()?;
                self.expect(";")?;
                StmtKind::Let {
                    mutable,
                    name,
                    ty,
                    init,
                }
            } else if self.eat("while") {
                StmtKind::While(self.expr_bp(0, false)?, self.block()?)
            } else if self.eat("for") {
                let var = self.ident()?;
                self.expect("in")?;
                let iter = self.expr_bp(0, false)?;
                let inclusive = self.eat("..=");
                let end = if inclusive || self.eat("..") {
                    Some((inclusive, self.expr_bp(0, false)?))
                } else {
                    None
                };
                StmtKind::For {
                    var,
                    iter,
                    end,
                    body: self.block()?,
                }
            } else if self.eat("return") {
                let value = if matches!(self.text(), ";" | "}") {
                    None
                } else {
                    Some(self.expr()?)
                };
                self.terminator()?;
                StmtKind::Return(value)
            } else if self.eat("break") {
                self.terminator()?;
                StmtKind::Break
            } else if self.eat("continue") {
                self.terminator()?;
                StmtKind::Continue
            } else {
                let expr = self.expr()?;
                if let Some(op) = assignment(self.text()) {
                    self.pos += 1;
                    let ExprKind::Var(name) = expr.value else {
                        return Err(expr.span.error("assignment requires a variable"));
                    };
                    let rhs = self.expr()?;
                    self.expect(";")?;
                    StmtKind::Assign(name, op, rhs)
                } else if self.text() == "}" {
                    tail = Some(Box::new(expr));
                    break;
                } else {
                    if !self.eat(";")
                        && !matches!(
                            expr.value,
                            ExprKind::Block(_) | ExprKind::If(..) | ExprKind::Match(..)
                        )
                    {
                        return Err(self.span().error("expected `;` or the end of the block"));
                    }
                    StmtKind::Eval(expr)
                }
            };
            stmts.push(self.since(stmt_start).at(stmt));
        }
        self.expect("}")?;
        Ok(Block {
            span: self.since(start),
            stmts,
            tail,
        })
    }

    fn terminator(&mut self) -> Result<()> {
        if self.text() == "}" {
            Ok(())
        } else {
            self.expect(";")
        }
    }

    fn expr(&mut self) -> Result<Expr> {
        self.expr_bp(0, true)
    }

    // Before a block or a match arrow, don't parse the delimiter as the start
    // of a record literal or lambda. Parentheses reopen the full grammar.
    fn expr_bp(&mut self, min_bp: u8, free: bool) -> Result<Expr> {
        self.nested(|p| {
            let start = p.span();
            let mut lhs = p.atom(free)?;
            let mut chain = 0;
            loop {
                let kind = if p.eat("(") {
                    ExprKind::Call(Box::new(lhs), p.comma_list(")", Self::expr)?)
                } else if p.eat("?") {
                    ExprKind::Try(Box::new(lhs))
                } else if p.eat("[") {
                    let index = p.expr()?;
                    p.expect("]")?;
                    ExprKind::Index(Box::new(lhs), Box::new(index))
                } else if p.eat(".") {
                    let field = match p.token() {
                        Token::Int(i) => {
                            let field = p.span().at(i.to_string());
                            p.pos += 1;
                            field
                        }
                        _ => p.ident()?,
                    };
                    ExprKind::Field(Box::new(lhs), field)
                } else if min_bp <= 7 && p.eat("is") {
                    ExprKind::Is(Box::new(lhs), p.ty()?)
                } else {
                    let Some((bp, op)) = binary(p.text()) else {
                        break;
                    };
                    if bp < min_bp {
                        break;
                    }
                    p.pos += 1;
                    let rhs = p.expr_bp(bp + 1, free)?;
                    ExprKind::Binary(op, Box::new(lhs), Box::new(rhs))
                };
                chain += 1;
                if chain > 128 {
                    return Err(start
                        .error("expression chain too long")
                        .help("Split the expression using a let binding."));
                }
                lhs = p.since(start).at(kind);
            }
            Ok(lhs)
        })
    }

    fn atom(&mut self, free: bool) -> Result<Expr> {
        let start = self.span();
        let kind = match self.token().clone() {
            Token::Int(n) => {
                self.pos += 1;
                ExprKind::Int(n)
            }
            Token::Str(s) => {
                self.pos += 1;
                ExprKind::Str(s)
            }
            Token::Text("true" | "false") => {
                let value = self.text() == "true";
                self.pos += 1;
                ExprKind::Bool(value)
            }
            Token::Text(s @ ("-" | "!" | "~")) => {
                self.pos += 1;
                let op = match s {
                    "-" => Unary::Neg,
                    "!" => Unary::Not,
                    _ => Unary::BitNot,
                };
                ExprKind::Unary(op, Box::new(self.expr_bp(12, free)?))
            }
            Token::Text("(") if free && self.lambda_ahead() => {
                self.pos += 1;
                let params = self.comma_list(")", |p| {
                    let name = p.ident()?;
                    let ty = if p.eat(":") { Some(p.ty()?) } else { None };
                    Ok((name, ty))
                })?;
                self.expect("=>")?;
                ExprKind::Lambda(params, Box::new(self.expr()?))
            }
            Token::Text("(") => {
                self.pos += 1;
                let mut fields = self.comma_list(")", Self::expr)?;
                if fields.len() == 1 && self.tokens[self.pos - 2].value.text() != "," {
                    return Ok(fields.pop().unwrap());
                }
                ExprKind::Tuple(fields)
            }
            Token::Text("[") => {
                self.pos += 1;
                ExprKind::List(self.comma_list("]", Self::expr)?)
            }
            Token::Text("{") => ExprKind::Block(self.block()?),
            Token::Text("if") => {
                self.pos += 1;
                let cond = self.expr_bp(0, false)?;
                let yes = self.block()?;
                let no = if self.eat("else") {
                    if !matches!(self.text(), "if" | "{") {
                        return Err(self.span().error("expected `if` or a block after `else`"));
                    }
                    Some(Box::new(self.nested(|p| p.atom(false))?))
                } else {
                    None
                };
                ExprKind::If(Box::new(cond), yes, no)
            }
            Token::Text("match") => {
                self.pos += 1;
                let subject = self.expr_bp(0, false)?;
                self.expect("{")?;
                let arms = self.comma_list("}", |p| {
                    let pattern = p.pattern()?;
                    let guard = if p.eat("if") {
                        Some(p.expr_bp(0, false)?)
                    } else {
                        None
                    };
                    p.expect("=>")?;
                    Ok(Arm {
                        pattern,
                        guard,
                        body: p.expr()?,
                    })
                })?;
                ExprKind::Match(Box::new(subject), arms)
            }
            Token::Text(word) if word.chars().next().is_some_and(is_ident_start) => {
                let name = self.ident()?;
                if free && self.eat("=>") {
                    ExprKind::Lambda(vec![(name, None)], Box::new(self.expr()?))
                } else if self.eat("::") {
                    ExprKind::Variant(name, self.ident()?)
                } else if free && self.eat("{") {
                    let fields = self.comma_list("}", |p| {
                        let name = p.ident()?;
                        let value = if p.eat(":") {
                            p.expr()?
                        } else {
                            name.span.at(ExprKind::Var(name.clone()))
                        };
                        Ok((name, value))
                    })?;
                    ExprKind::Record(name, fields)
                } else {
                    ExprKind::Var(name)
                }
            }
            _ => return Err(start.error("expected an expression")),
        };
        Ok(self.since(start).at(kind))
    }

    fn lambda_ahead(&self) -> bool {
        let mut depth = 0;
        for (i, token) in self.tokens.iter().enumerate().skip(self.pos) {
            match token.value.text() {
                "(" => depth += 1,
                ")" => {
                    depth -= 1;
                    if depth == 0 {
                        return self.tokens[i + 1].value.text() == "=>";
                    }
                }
                _ => (),
            }
        }
        false
    }

    fn pattern(&mut self) -> Result<Pattern> {
        let start = self.span();
        let kind = match self.token().clone() {
            Token::Text("-") => {
                self.pos += 1;
                let Token::Int(n) = *self.token() else {
                    return Err(self.span().error("expected an integer"));
                };
                self.pos += 1;
                PatternKind::Int(-n)
            }
            Token::Int(n) => {
                self.pos += 1;
                PatternKind::Int(n)
            }
            Token::Str(s) => {
                self.pos += 1;
                PatternKind::Str(s)
            }
            Token::Text(s @ ("true" | "false")) => {
                self.pos += 1;
                PatternKind::Bool(s == "true")
            }
            _ => {
                let name = self.ident()?;
                if self.eat("::") {
                    let variant = self.ident()?;
                    let bindings = if self.eat("(") {
                        self.comma_list(")", Self::ident)?
                    } else {
                        Vec::new()
                    };
                    PatternKind::Variant(name, variant, bindings)
                } else if self.eat(":") {
                    PatternKind::Typed(name, self.ty()?)
                } else {
                    PatternKind::Bind(name)
                }
            }
        };
        Ok(self.since(start).at(kind))
    }
}

fn assignment(s: &str) -> Option<Option<Binary>> {
    if s == "=" {
        return Some(None);
    }
    if matches!(s, "+=" | "-=" | "*=" | "/=" | "%=" | "&=" | "|=" | "^=") {
        return Some(Some(binary(&s[..1])?.1));
    }
    None
}

fn binary(s: &str) -> Option<(u8, Binary)> {
    use Binary::*;
    Some(match s {
        "|>" => (1, Pipe),
        "||" => (2, Or),
        "&&" => (3, And),
        "|" => (4, BitOr),
        "^" => (5, BitXor),
        "&" => (6, BitAnd),
        "==" => (7, Eq),
        "!=" => (7, Ne),
        "<" => (8, Lt),
        "<=" => (8, Le),
        ">" => (8, Gt),
        ">=" => (8, Ge),
        "<<" => (9, Shl),
        ">>" => (9, Shr),
        "+" => (10, Add),
        "-" => (10, Sub),
        "*" => (11, Mul),
        "/" => (11, Div),
        "%" => (11, Rem),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn excessive_nesting_reports_a_diagnostic() {
        let code = format!("fn f() {{ {}0{} }}", "(".repeat(1000), ")".repeat(1000));
        assert!(parse(&code).unwrap_err().message.contains("nesting"));
    }

    #[test]
    fn parse_design_examples() {
        for rfc in [
            include_str!("../rfcs/0001-package-compilation.md"),
            include_str!("../rfcs/0002-language-core.md"),
            include_str!("../rfcs/0003-targets.md"),
            include_str!("../rfcs/0004-generic-data.md"),
        ] {
            for block in rfc.split("```rust\n").skip(1) {
                let source = block.split("```").next().unwrap();
                parse(source).unwrap_or_else(|err| panic!("{}", err.render("RFC", source)));
            }
        }
    }

    #[test]
    fn parse_composite_forms() {
        parse(
            r#"
            type Op = (i32, i32) => i32;
            enum Step { Keep(i32), Stop }
            struct Pair { left: i32, right: [Step] }
            fn id<T>(x: T) -> T { x }
            fn example(f: Op) {
                let mut total = 0;
                for i in 0..=4 {
                    let left = f(i, 1);
                    let p = Pair { left, right: [Step::Keep(i), Step::Stop] };
                    total += match p.right[0] {
                        Step::Keep(x) if x > 0 => x,
                        _ => 0,
                    };
                }
                while total > 0 { total -= 1; }
                let inc = (x: i32) => (x + 1, -x);
                if inc(3).0 != 4 { return; }
            }
        "#,
        )
        .unwrap();
    }

    #[test]
    fn precedence_and_associativity() {
        let module = parse("const x: i32 = 1 - 2 - 3 * 4 |> f;").unwrap();
        let ItemKind::Const(_, e) = &module.items[0].kind else {
            panic!()
        };
        let ExprKind::Binary(Binary::Pipe, sub, _) = &e.value else {
            panic!()
        };
        let ExprKind::Binary(Binary::Sub, left, right) = &sub.value else {
            panic!()
        };
        assert!(matches!(left.value, ExprKind::Binary(Binary::Sub, ..)));
        assert!(matches!(right.value, ExprKind::Binary(Binary::Mul, ..)));
    }

    #[test]
    fn errors_point_to_the_original_source() {
        let source = "fn main() {\n    let λ = ;\n}";
        assert!(
            parse(source)
                .unwrap_err()
                .render("hi.goo", source)
                .contains("hi.goo:2:13")
        );
        for bad in [
            "fn",
            "let a = 1;",
            "fn f() {",
            "fn f() { x + y = 3; }",
            "fn f() { if x { 1 } else 2 }",
            "pub multi type X = i32;",
        ] {
            assert!(parse(bad).is_err(), "accepted {bad}");
        }
    }
}
