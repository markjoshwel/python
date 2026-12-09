//! the skeleton of a python module: only what exception flow needs
//!
//! extraction boils a file down to functions, classes, name bindings and a tree
//! of calls, raises and handlers. nothing here knows about any other file, so a
//! module's skeleton only changes when its own source does

use std::collections::{BTreeMap, HashMap};
use std::ops::RangeInclusive;
use std::path::PathBuf;

use ruff_text_size::TextRange;

/// an expression, as far as name resolution cares
#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    Name(String),
    Attr(Box<Expr>, String),
    /// the result of calling the inner expression
    Call(Box<Expr>),
    Tuple(Vec<Expr>),
    /// a container of instances of the inner class, as an annotation says: `list[Path]`,
    /// `Iterator[Path]`, or the `Generator[Connection]` a `@contextmanager` is written as
    Many(Box<Expr>),
    /// one of what going over the inner expression gives: `x` in `for x in xs`
    Each(Box<Expr>),
    /// an instance of a builtin class, as a literal or an annotation with its parameters
    /// says: `{}`, `"text"`, `dict[str, int]`. only `demonic` goes by the class. anywhere
    /// else it's what's inside, which is what it was before there was a class to it
    Builtin(String, Box<Expr>),
    /// a tuple of so many members, each of its own class: `tuple[Path, str]`. `demonic` only
    Members(Vec<Expr>),
    /// a mapping of keys to values, as an annotation says: `dict[str, Path]`,
    /// `Mapping[str, Path]`. the third is the class written, whose methods it has, or
    /// unknown for a builtin's, which only `demonic` goes by
    Mapping(Box<Expr>, Box<Expr>, Box<Expr>),
    /// one member of a container: `b` in `a, b = pair`, `pair[1]`, or any of them for an
    /// index that isn't written out. `demonic` only
    Nth(Box<Expr>, Option<i64>),
    /// a slice of the inner expression, which is of its class: `args[1:]`. `demonic` only
    Sliced(Box<Expr>),
    /// what `demonic` makes of something, and what the other levels do: `cast(T, x)` is a T
    /// to `demonic`, and what it was before to the rest
    Demonic(Box<Expr>, Box<Expr>),
    /// an instance of the class an annotation names, as `x: T` binds x to one
    Annotated(Box<Expr>),
    /// an annotation of one of several classes, `str | Path`, and the one the other levels
    /// take it to be. `demonic` takes it to be none of them, unless they say the same
    Either(Vec<Expr>, Box<Expr>),
    /// one of several values, `a if test else b`, if they say the same. `demonic` only
    Any(Vec<Expr>),
    Unknown,
}

impl Expr {
    /// the last name in a dotted chain: `a.b.C` and `C()` are both `C`
    pub fn last(&self) -> Option<&str> {
        match self {
            Expr::Name(name) | Expr::Attr(_, name) => Some(name),
            Expr::Call(inner) => inner.last(),
            Expr::Demonic(_, before) | Expr::Either(_, before) => before.last(),
            _ => None,
        }
    }

    /// how the expression reads in source, near enough for a message
    pub fn render(&self) -> String {
        match self {
            Expr::Name(name) => name.clone(),
            Expr::Attr(base, name) => match base.as_ref() {
                Expr::Unknown => format!("….{name}"),
                base => format!("{}.{name}", base.render()),
            },
            Expr::Call(inner) => format!("{}()", inner.render()),
            Expr::Tuple(_) => "(…)".into(),
            Expr::Many(inner) => format!("[{}]", inner.render()),
            Expr::Each(inner) => format!("each of {}", inner.render()),
            Expr::Builtin(_, inner) | Expr::Annotated(inner) => inner.render(),
            Expr::Demonic(_, before) | Expr::Either(_, before) | Expr::Mapping(_, _, before) => {
                before.render()
            }
            Expr::Members(_) | Expr::Nth(..) | Expr::Sliced(_) | Expr::Any(_) | Expr::Unknown => {
                "…".into()
            }
        }
    }

    /// whether name resolution outside `demonic` can make nothing of it
    pub fn unknown(&self) -> bool {
        match self {
            Expr::Unknown
            | Expr::Members(_)
            | Expr::Nth(..)
            | Expr::Sliced(_)
            | Expr::Annotated(_)
            | Expr::Any(_) => true,
            Expr::Builtin(_, inner) | Expr::Demonic(_, inner) | Expr::Either(_, inner) => {
                inner.unknown()
            }
            _ => false,
        }
    }
}

/// `from module import name`, or `import module` when there's no name
#[derive(Clone, Debug, PartialEq)]
pub struct Import {
    pub module: String,
    pub name: Option<String>,
}

/// one thing a name may be bound to
#[derive(Clone, Debug, PartialEq)]
pub enum Bind {
    /// `x: T`, so an instance of T
    Annot(Expr),
    /// `x = value`
    Value(Expr),
    /// `with value as x`
    Enter(Expr),
    Func(u32),
    Class(u32),
    Import(Import),
    /// the first parameter of a method
    SelfOf(u32),
    /// the first parameter of a classmethod
    ClsOf(u32),
    /// bound, but to nothing we can follow: a bare parameter, a loop variable
    Opaque,
    /// a name unpacking bound, `a` in `a, b = pair`: opaque, but for `demonic`, which
    /// follows it to its member. a loop's, `for name, path in found.items()` or `zip()`, is
    /// followed at every level
    Unpacked(Expr),
}

/// whether a keyword argument's value is known to be truthy or falsy
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Truth {
    True,
    False,
    Unknown,
}

/// the shape of a call's arguments, enough to rule exceptions in or out
#[derive(Clone, Debug, Default)]
pub struct Args {
    pub positional: u8,
    pub keywords: Vec<(String, Truth)>,
    /// the first argument, if there is one, is a literal or an ALL_CAPS constant, so the
    /// call can't be fed bad outside data
    pub literal: bool,
    /// the first argument is provably a number, not text
    pub numeric: bool,
    /// the first argument comes straight from outside: `input()`, `sys.argv`, `os.environ`
    pub outside: bool,
    /// the first argument, for what linking can tell of it
    pub first: Option<Expr>,
    /// the first argument is a buffer in memory, not a file. linking sets it
    pub memory: bool,
    /// the oldest python the project runs on. linking sets it
    pub python: Option<(u8, u8)>,
    /// the newest python the project says it runs on, if it says. linking sets it
    pub newest: Option<(u8, u8)>,
    /// classes a check around the call rules out: `ValueError` from `a.relative_to(b)` inside
    /// `if a.is_relative_to(b):`
    pub checked: Vec<String>,
    /// classes a check around the call rules out, that only `demonic` goes by: `IndexError`
    /// from `xs.pop()` inside `if xs:`
    pub guarded: Vec<String>,
    /// there are arguments, and every one, keywords too, is a literal or an ALL_CAPS constant
    pub constants: bool,
    /// a `.decode()` that reads ASCII as itself, of bytes only this callee made and nothing
    /// since has made anything but ASCII of: `b64encode(data).rstrip(b"=").decode("ascii")`.
    /// linking says whether the callee is an encoder that only ever gives ASCII
    pub ascii: Option<Expr>,
}

/// which parameter an argument is for
#[derive(Clone, Debug, PartialEq)]
pub enum Slot {
    /// the nth positional argument, counted from 0
    At(usize),
    Keyword(String),
    /// after a `*args`, or in a `**kwargs`
    Unknown,
}

/// a test of what class an exception is
#[derive(Clone, Debug, PartialEq)]
pub enum Check {
    /// `isinstance(e, (X, Y))`
    Is(Vec<Expr>),
    /// `f(e)`, which is a check of its own if f is a function of the project that's
    /// nothing but one
    Calls(Expr),
    Not(Box<Check>),
    All(Vec<Check>),
    Any(Vec<Check>),
}

#[derive(Clone, Debug)]
pub enum Raised {
    Class(Expr),
    /// a bare `raise`, or `raise e` of the handler's own exception
    Again,
    /// the handler's own exception again, where a check of it has come out true: `raise e`
    /// inside `if isinstance(e, X):`, or a bare `raise` after `if is_outage(e): raise ...`
    Only(Check),
}

#[derive(Clone, Debug)]
pub struct Handler {
    /// None is a bare `except:`
    pub classes: Option<Vec<Expr>>,
    pub body: Vec<Node>,
}

#[derive(Clone, Debug)]
pub enum Node {
    Call {
        callee: Expr,
        args: Args,
        /// the callee, or a method's own name, which is what gets underlined
        at: TextRange,
        /// the whole statement, for ignore comments on its last line
        statement: TextRange,
        /// not a call in the source: `x[key]` or a `with` entering and exiting
        implicit: bool,
        /// arguments that may be functions the callee will call, and where each goes
        callbacks: Vec<(Slot, Expr)>,
    },
    /// an attribute read, which is a call if the attribute is a property
    Access {
        expr: Expr,
        at: TextRange,
        statement: TextRange,
    },
    Raise {
        what: Raised,
        at: TextRange,
        statement: TextRange,
    },
    Try {
        body: Vec<Node>,
        handlers: Vec<Handler>,
        orelse: Vec<Node>,
        finally: Vec<Node>,
    },
    /// `with suppress(...)`
    Suppress { classes: Vec<Expr>, body: Vec<Node> },
    /// `with manager(...):`, where what's called may be a `@contextmanager` function. what
    /// the body raises is raised at that function's `yield`, inside whatever try is round it
    With { manager: Expr, body: Vec<Node> },
    /// a `yield` statement, which is where a `@contextmanager` function's `with` body runs
    Yield,
    /// a use of a name a `lazy import` bound, which is where the importing happens. `module`
    /// is the module's whole dotted name, not only the name it binds
    Import {
        import: Import,
        at: TextRange,
        statement: TextRange,
    },
    /// something python does that isn't a call in the source but can raise like one:
    /// `xs[i]`, `a / b`, unpacking, `str(x)` of an object of the project's. only `demonic`
    /// hears of these
    Op {
        /// what it's done to, whose class may have a method of its own for it
        operand: Expr,
        /// the operand's method it runs, the first of these its class has: `__getitem__`
        methods: Vec<String>,
        /// what it raises when the operand's class has no method for it that's known
        raises: Vec<String>,
        /// what the checks around it rule out, whatever the method
        checked: Vec<String>,
        /// how many names it unpacks into, so a tuple known to be that long can't fail
        unpacks: Option<usize>,
        /// the index it reads, if it's written out, so a tuple known to be that long can't
        /// fail
        index: Option<i64>,
        /// how it reads: `xs[…]`, `a / b`
        what: String,
        at: TextRange,
        statement: TextRange,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FnKind {
    Plain,
    Static,
    ClassMethod,
    Property,
}

#[derive(Clone, Debug)]
pub struct Func {
    pub name: String,
    pub qualname: String,
    /// the name in the `def` line. empty for a module's own body
    pub def: TextRange,
    pub class: Option<u32>,
    /// the enclosing function, which is the module body (function 0) at the top level
    pub parent: Option<u32>,
    pub kind: FnKind,
    /// decorated with `@contextmanager` or `@asynccontextmanager`
    pub manages: bool,
    pub returns: Option<Expr>,
    /// exceptions the docstring's raises section declares
    pub declared: Vec<String>,
    /// whether the docstring has a raises section at all, if only `raises: nothing`
    pub stated: bool,
    /// what it checks of its only parameter, if its whole body is `return` of isinstance
    /// checks of it, joined by `and`, `or` and `not`
    pub check: Option<Check>,
    /// its named parameters in order, `self` too, and how many of them may be given by
    /// position
    pub params: Vec<String>,
    pub positional: usize,
    pub locals: HashMap<String, Vec<Bind>>,
    pub body: Vec<Node>,
}

#[derive(Clone, Debug)]
pub struct Class {
    pub name: String,
    pub bases: Vec<Expr>,
    pub methods: HashMap<String, u32>,
    /// attribute bindings, each with the function whose scope its expression reads from
    pub attrs: HashMap<String, Vec<(u32, Bind)>>,
    /// the function the class statement sits in
    pub scope: u32,
}

/// a `# ra: ignore[...]` comment
#[derive(Clone, Debug, Default)]
pub struct Ignore {
    pub classes: Vec<String>,
    /// the comment's own place, to complain at when it has no brackets
    pub at: TextRange,
    pub bare: bool,
}

#[derive(Debug)]
pub struct Module {
    pub name: String,
    pub path: PathBuf,
    pub is_package: bool,
    /// installed, not the project's own: never reported on, only read
    pub external: bool,
    /// how many imports away from the project's own code
    pub depth: u8,
    pub source: String,
    /// where each line starts
    pub lines: Vec<u32>,
    /// function 0 is the module's own body, and its locals are the module's names
    pub funcs: Vec<Func>,
    pub classes: Vec<Class>,
    /// ignore comments by line, counted from 0
    pub ignores: BTreeMap<u32, Ignore>,
    /// every `with`: the lines its header is on, and all it spans. an ignore comment on
    /// the header is for the whole body
    pub withs: Vec<(RangeInclusive<u32>, TextRange)>,
    /// a `# ra: strict` style comment for the whole file
    pub level: Option<crate::know::Level>,
    /// classes a framework was told to handle: `@app.exception_handler(X)`
    pub handled: Vec<Expr>,
}

impl Module {
    /// the line of an offset, counted from 0
    pub fn line(&self, offset: u32) -> u32 {
        self.lines
            .partition_point(|start| *start <= offset)
            .saturating_sub(1) as u32
    }

    /// line and column of an offset, both counted from 1, the column in characters
    pub fn position(&self, offset: u32) -> (u32, u32) {
        let line = self.line(offset);
        let start = self.lines[line as usize] as usize;
        let end = (offset as usize).min(self.source.len());
        let column = self
            .source
            .get(start..end)
            .map_or(0, |text| text.chars().count());

        (line + 1, column as u32 + 1)
    }
}
