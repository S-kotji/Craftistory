//! Closed, bounded grammar; no scripts, calls, interpolation, I/O or implicit casts.
//! condition = or(and(not(comparison))); atoms are typed literals, variables, (condition).
//! action = declared_name ("=" | "+=" | "-=") expression; arithmetic updates are numeric.
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Scalar {
    Bool(bool),
    Num(f64),
    Text(String),
}
pub(super) type Vars = BTreeMap<String, Scalar>;
/// Rehearsal diagnostics retain their typed producer identity; Display is legacy Russian.
#[derive(Clone,Debug,PartialEq,Eq)]
pub enum ExpressionDiagnostic {
    NumberRange,
    InvalidNumber(String),
    BooleanExpected,
    UnknownType(String),
    TooLong,
    TooComplex,
    EscapeInvalid,
    UnclosedQuote,
    UnsupportedSymbol(String),
    DifferentTypes,
    OrderingOnlyNumbers,
    ClosingParenExpected,
    ValueExpected,
    UnknownVariableN(String),
    VariableOrValueExpected,
    ParenDepth,
    ExtraClosingParen,
    TrailingUnsupported,
    AssignmentExpected,
    UnknownVariableName(String),
    AssignmentTypeChange,
    NumericOps,
    ActionOps
}
impl std::fmt::Display for ExpressionDiagnostic {
    fn fmt(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result {match self{
        Self::NumberRange=>f.write_str("Число вне допустимого диапазона"),
        Self::InvalidNumber(s)=>write!(f,"Некорректное число: {s}"),
        Self::BooleanExpected=>f.write_str("Ожидалось логическое значение"),
        Self::UnknownType(kind)=>write!(f,"Неизвестный тип переменной: {kind}"),
        Self::TooLong=>f.write_str("Выражение длиннее 4096 байт"),
        Self::TooComplex=>f.write_str("Слишком сложное выражение (более 128 элементов)"),
        Self::EscapeInvalid=>f.write_str("Неизвестная escape-последовательность в строке"),
        Self::UnclosedQuote=>f.write_str("Не закрыты кавычки"),
        Self::UnsupportedSymbol(other)=>write!(f,"Неподдерживаемый символ «{other}»"),
        Self::DifferentTypes=>f.write_str("Типы сравниваемых значений различаются"),
        Self::OrderingOnlyNumbers=>f.write_str("Сравнение по величине доступно только для чисел"),
        Self::ClosingParenExpected=>f.write_str("Ожидалась закрывающая скобка"),
        Self::ValueExpected=>f.write_str("Ожидалось значение"),
        Self::UnknownVariableN(n)=>write!(f,"Неизвестная или некорректная переменная «{n}»"),
        Self::VariableOrValueExpected=>f.write_str("Ожидались переменная, значение или скобки"),
        Self::ParenDepth=>f.write_str("Вложенность скобок превышает 16"),
        Self::ExtraClosingParen=>f.write_str("Лишняя закрывающая скобка"),
        Self::TrailingUnsupported=>f.write_str("Неподдерживаемое выражение после значения"),
        Self::AssignmentExpected=>f.write_str("Ожидалось присваивание: имя = значение"),
        Self::UnknownVariableName(name)=>write!(f,"Неизвестная или некорректная переменная «{name}»"),
        Self::AssignmentTypeChange=>f.write_str("Присваивание изменило бы тип переменной"),
        Self::NumericOps=>f.write_str("Операции += и -= доступны только для чисел"),
        Self::ActionOps=>f.write_str("Для действия используйте =, += или -=")
    }}
}
type R<T> = Result<T, ExpressionDiagnostic>;


fn finite(n: f64) -> R<f64> {
    if n.is_finite() {
        Ok(n)
    } else {
        Err(ExpressionDiagnostic::NumberRange)
    }
}
fn number(s: &str) -> R<f64> {
    finite(
        s.replace(',', ".")
            .parse()
            .map_err(|_| ExpressionDiagnostic::InvalidNumber(s.to_string()))?,
    )
}
fn boolean(s: &str) -> Option<bool> {
    match s {
        "true" | "да" | "истина" => Some(true),
        "false" | "нет" | "ложь" => Some(false),
        _ => None,
    }
}
impl Scalar {
    pub(super) fn initial(kind:&str,raw:&str)->Result<Self,String>{Self::initial_diagnostic(kind,raw).map_err(|e|e.to_string())}
    pub(super) fn initial_diagnostic(kind: &str, raw: &str) -> R<Self> {
        match kind {
            "boolean" => match raw.trim().to_lowercase().as_str() {
                "1" => Ok(Self::Bool(true)),
                "0" => Ok(Self::Bool(false)),
                s => boolean(s)
                    .map(Self::Bool)
                    .ok_or(ExpressionDiagnostic::BooleanExpected),
            },
            "number" => number(raw.trim()).map(Self::Num),
            "text" => Ok(Self::Text(raw.to_owned())),
            _ => Err(ExpressionDiagnostic::UnknownType(kind.to_string())),
        }
    }
    fn bool(&self) -> R<bool> {
        if let Self::Bool(b) = self {
            Ok(*b)
        } else {
            Err(ExpressionDiagnostic::BooleanExpected)
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
enum T {
    Val(Scalar),
    Name(String),
    L,
    R,
    Not,
    And,
    Or,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Set,
    Add,
    Sub,
}
fn ident_start(c: char) -> bool {
    c == '_' || c.is_alphabetic()
}
fn word(s: &str) -> T {
    let n = s.to_lowercase();
    if let Some(b) = boolean(&n) {
        return T::Val(Scalar::Bool(b));
    }
    match n.as_str() {
        "and" | "и" => T::And,
        "or" | "или" => T::Or,
        "not" | "не" => T::Not,
        "равно" => T::Eq,
        "больше" => T::Gt,
        "меньше" => T::Lt,
        _ => T::Name(n),
    }
}
pub(super) fn valid_name(s: &str) -> bool {
    let mut chars = s.chars();
    chars.next().is_some_and(ident_start)
        && chars.all(|c| c == '_' || c.is_alphanumeric())
        && matches!(word(s), T::Name(_))
}
fn tokens(expr: &str) -> R<Vec<T>> {
    if expr.len() > 4096 {
        return Err(ExpressionDiagnostic::TooLong);
    }
    let mut chars = expr.chars().peekable();
    let mut out = vec![];
    while let Some(c) = chars.next() {
        if c.is_whitespace() {
            continue;
        }
        if out.len() >= 128 {
            return Err(ExpressionDiagnostic::TooComplex);
        }
        out.push(match c {
            '(' => T::L,
            ')' => T::R,
            '!' if chars.next_if_eq(&'=').is_some() => T::Ne,
            '!' => T::Not,
            '=' if chars.next_if_eq(&'=').is_some() => T::Eq,
            '=' => T::Set,
            '<' if chars.next_if_eq(&'=').is_some() => T::Le,
            '<' => T::Lt,
            '>' if chars.next_if_eq(&'=').is_some() => T::Ge,
            '>' => T::Gt,
            '+' if chars.next_if_eq(&'=').is_some() => T::Add,
            '-' if chars.next_if_eq(&'=').is_some() => T::Sub,
            '&' if chars.next_if_eq(&'&').is_some() => T::And,
            '|' if chars.next_if_eq(&'|').is_some() => T::Or,
            '"' | '\'' => {
                let mut s = String::new();
                loop {
                    match chars.next() {
                        Some(ch) if ch == c => break,
                        Some('\\') => match chars.next() {
                            Some(ch) if ch == '\\' || ch == c => s.push(ch),
                            Some('n') => s.push('\n'),
                            Some('t') => s.push('\t'),
                            _ => {
                                return Err(ExpressionDiagnostic::EscapeInvalid)
                            }
                        },
                        Some(ch) => s.push(ch),
                        None => return Err(ExpressionDiagnostic::UnclosedQuote),
                    }
                }
                T::Val(Scalar::Text(s))
            }
            ch if ch.is_ascii_digit()
                || (ch == '-' && chars.peek().is_some_and(char::is_ascii_digit)) =>
            {
                let mut s = String::from(ch);
                while let Some(ch) = chars.next_if(|v| v.is_ascii_digit() || *v == '.' || *v == ',')
                {
                    s.push(ch);
                }
                if let Some(e) = chars.next_if(|v| *v == 'e' || *v == 'E') {
                    s.push(e);
                    if let Some(sign) = chars.next_if(|v| *v == '+' || *v == '-') {
                        s.push(sign);
                    }
                    while let Some(d) = chars.next_if(char::is_ascii_digit) {
                        s.push(d);
                    }
                }
                T::Val(Scalar::Num(number(&s)?))
            }
            ch if ident_start(ch) => {
                let mut s = String::from(ch);
                while let Some(c) = chars.next_if(|v| *v == '_' || v.is_alphanumeric()) {
                    s.push(c);
                }
                word(&s)
            }
            other => return Err(ExpressionDiagnostic::UnsupportedSymbol(other.to_string())),
        });
    }
    Ok(out)
}

struct Parser<'a> {
    rem: &'a [T],
    vars: &'a Vars,
}
impl Parser<'_> {
    fn take(&mut self, t: &T) -> bool {
        if self.rem.first() == Some(t) {
            self.rem = &self.rem[1..];
            true
        } else {
            false
        }
    }
    fn any(&mut self) -> R<Scalar> {
        let mut v = self.all()?;
        while self.take(&T::Or) {
            let r = self.all()?.bool()?;
            v = Scalar::Bool(v.bool()? || r);
        }
        Ok(v)
    }
    fn all(&mut self) -> R<Scalar> {
        let mut v = self.not()?;
        while self.take(&T::And) {
            let r = self.not()?.bool()?;
            v = Scalar::Bool(v.bool()? && r);
        }
        Ok(v)
    }
    fn not(&mut self) -> R<Scalar> {
        if self.take(&T::Not) {
            return Ok(Scalar::Bool(!self.not()?.bool()?));
        }
        let a = self.atom()?;
        let Some((op, rest)) = self.rem.split_first() else {
            return Ok(a);
        };
        if !matches!(op, T::Eq | T::Ne | T::Lt | T::Le | T::Gt | T::Ge) {
            return Ok(a);
        }
        self.rem = rest;
        let b = self.atom()?;
        if std::mem::discriminant(&a) != std::mem::discriminant(&b) {
            return Err(ExpressionDiagnostic::DifferentTypes);
        }
        let yes = match op {
            T::Eq => a == b,
            T::Ne => a != b,
            _ => {
                if let (Scalar::Num(x), Scalar::Num(y)) = (a, b) {
                    match op {
                        T::Lt => x < y,
                        T::Le => x <= y,
                        T::Gt => x > y,
                        T::Ge => x >= y,
                        _ => unreachable!(),
                    }
                } else {
                    return Err(ExpressionDiagnostic::OrderingOnlyNumbers);
                }
            }
        };
        Ok(Scalar::Bool(yes))
    }
    fn atom(&mut self) -> R<Scalar> {
        if self.take(&T::L) {
            let v = self.any()?;
            if self.take(&T::R) {
                return Ok(v);
            }
            return Err(ExpressionDiagnostic::ClosingParenExpected);
        }
        let (token, rest) = self.rem.split_first().ok_or(ExpressionDiagnostic::ValueExpected)?;
        self.rem = rest;
        match token {
            T::Val(v) => Ok(v.clone()),
            T::Name(n) => self
                .vars
                .get(n)
                .cloned()
                .ok_or_else(|| ExpressionDiagnostic::UnknownVariableN(n.to_string())),
            _ => Err(ExpressionDiagnostic::VariableOrValueExpected),
        }
    }
}
fn evaluate(seq: &[T], vars: &Vars) -> R<Scalar> {
    // Limit parentheses separately before recursively descending the boolean grammar.
    let mut depth = 0u32;
    for t in seq {
        match t {
            T::L => {
                depth += 1;
                if depth > 16 {
                    return Err(ExpressionDiagnostic::ParenDepth);
                }
            }
            T::R => {
                depth = depth.checked_sub(1).ok_or(ExpressionDiagnostic::ExtraClosingParen)?;
            }
            _ => (),
        }
    }
    let mut p = Parser { rem: seq, vars };
    let v = p.any()?;
    if !p.rem.is_empty() {
        return Err(ExpressionDiagnostic::TrailingUnsupported);
    }
    Ok(v)
}
pub(super) fn condition(s: &str, vars: &Vars) -> R<bool> {
    evaluate(&tokens(s)?, vars)?.bool()
}

/// Returns a single validated change; on any error the caller's state is untouched.
pub(super) fn change(s: &str, vars: &Vars) -> R<(String, Scalar)> {
    let ts = tokens(s)?;
    let [T::Name(name), op, rest @ ..] = ts.as_slice() else {
        return Err(ExpressionDiagnostic::AssignmentExpected);
    };
    let old = vars
        .get(name)
        .ok_or_else(|| ExpressionDiagnostic::UnknownVariableName(name.to_string()))?;
    let new = evaluate(rest, vars)?;
    let val = match op {
        T::Set if std::mem::discriminant(old) == std::mem::discriminant(&new) => new,
        T::Set => return Err(ExpressionDiagnostic::AssignmentTypeChange),
        T::Add | T::Sub => {
            if let (Scalar::Num(a), Scalar::Num(b)) = (old, new) {
                Scalar::Num(finite(if *op == T::Add { a + b } else { a - b })?)
            } else {
                return Err(ExpressionDiagnostic::NumericOps);
            }
        }
        _ => return Err(ExpressionDiagnostic::ActionOps),
    };
    Ok((name.clone(), val))
}

// Export uses the *same* closed lexer and evaluator as rehearsal. Validation
// against the initial typed variable table is static for this subset: no
// operation changes a type, no numeric arithmetic, no side effects in tests.
// Never pass raw expression text to a target-language interpreter.
fn renpy_tokens(ts: &[T], ids: &BTreeMap<String,String>) -> Result<String,crate::error::ValidationMessage> {
    use crate::error::{ValidationMessage as M,DiagnosticCode as C,DiagnosticArg as A};
    let mut out=Vec::with_capacity(ts.len());
    for t in ts {
        let p=match t {
            T::Val(v)=>super::renpy::scalar_literal_typed(v)?,
            T::Name(n)=>ids.get(n).ok_or_else(||M::localized(C::CoreUnknownVariableN,format!("Неизвестная переменная «{n}»"),vec![("n",A::Literal(n.clone()))]))?.clone(),
            T::L=>"(".into(), T::R=>")".into(), T::Not=>"not".into(),
            T::And=>"and".into(), T::Or=>"or".into(),
            T::Eq=>"==".into(), T::Ne=>"!=".into(),
            T::Lt=>"<".into(), T::Le=>"<=".into(), T::Gt=>">".into(), T::Ge=>">=".into(),
            T::Set|T::Add|T::Sub=>return Err(M::localized(C::CoreRenpyInvalidOperator,"Недопустимый оператор в выражении Ren'Py",vec![])),
        };
        out.push(p);
    }
    Ok(out.join(" "))
}
pub(super) fn renpy_condition(s:&str, vars:&Vars, ids:&BTreeMap<String,String>)->Result<String,crate::error::ValidationMessage>{
    let ts=tokens(s)?;
    evaluate(&ts,vars).and_then(|v|v.bool())?;
    renpy_tokens(&ts,ids)
}
pub(super) fn renpy_assignment(s:&str, vars:&Vars, ids:&BTreeMap<String,String>)->Result<String,crate::error::ValidationMessage>{
    use crate::error::{ValidationMessage as M,DiagnosticCode as C,DiagnosticArg as A};
    let ts=tokens(s)?;
    let [T::Name(name),op,rest @ ..]=ts.as_slice() else{return Err(M::from(ExpressionDiagnostic::AssignmentExpected))};
    if !matches!(op,T::Set){return Err(M::localized(C::CoreRenpyAssignmentOnly,"Первый экспорт Ren'Py поддерживает только присваивание =, не += и -=",vec![]));}
    change(s,vars)?;
    let id=ids.get(name).ok_or_else(||M::localized(C::CoreUnknownVariableName,format!("Неизвестная переменная «{name}»"),vec![("name",A::Literal(name.clone()))]))?;
    Ok(format!("{id} = {}",renpy_tokens(rest,ids)?))
}
