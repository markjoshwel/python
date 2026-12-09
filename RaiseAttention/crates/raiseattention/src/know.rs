//! what the world raises: kinds, levels and the .pyras knowledge format
//!
//! a .pyras file is lines of plain text, see docs/PYRAS.md

use std::collections::{BTreeSet, HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::ir::{Args, Truth};

/// the kind of an exception, which decides the level it's reported at
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// the world's: no correct code prevents it, so some code has to handle it
    Condition,
    /// can't tell: a generic class that's a bug in one call and bad input in the next
    Maybe,
    /// the programmer's: fix the code, don't catch it
    Bug,
}

/// how much a place wants to hear
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    /// conditions only
    #[default]
    Normal,
    /// and the maybes
    Strict,
    /// and the bugs
    Pedantic,
    /// and whatever can't be shown not to raise: calls it can't see into, and what python
    /// raises without a call, like `xs[i]` and `a / b`
    Demonic,
}

impl Level {
    pub fn parse(text: &str) -> Option<Level> {
        match text {
            "normal" => Some(Level::Normal),
            "strict" => Some(Level::Strict),
            "pedantic" => Some(Level::Pedantic),
            "demonic" => Some(Level::Demonic),
            _ => None,
        }
    }

    pub fn hears(self, kind: Kind) -> bool {
        match kind {
            Kind::Condition => true,
            Kind::Maybe => self >= Level::Strict,
            Kind::Bug => self >= Level::Pedantic,
        }
    }
}

/// control flow dressed as exceptions: never anyone's fault
const EXITS: &[&str] = &[
    "SystemExit",
    "KeyboardInterrupt",
    "GeneratorExit",
    "StopAsyncIteration",
    "CancelledError",
];

/// classes that mean the code is wrong
const BUGS: &[&str] = &[
    "TypeError",
    "AttributeError",
    "NameError",
    "UnboundLocalError",
    "AssertionError",
    "NotImplementedError",
    "RecursionError",
    "SyntaxError",
    "IndentationError",
    "TabError",
    "ImportError",
    "ModuleNotFoundError",
    "MemoryError",
    "SystemError",
    "ReferenceError",
    "BufferError",
];

/// classes too generic to judge by name
const GENERIC: &[&str] = &[
    "ValueError",
    "KeyError",
    "IndexError",
    "LookupError",
    "RuntimeError",
    "ArithmeticError",
    "ZeroDivisionError",
    "OverflowError",
    "FloatingPointError",
    "StopIteration",
    "UnicodeError",
    "UnicodeEncodeError",
    "UnicodeTranslateError",
    "Exception",
    "BaseException",
];

/// the kind of a class raised by code we can't ask, or None if it's never worth telling
///
/// a class with a package to its name, like `json.JSONDecodeError`, was made to be
/// caught. only the bare builtins are too generic, or too much a bug, to say
pub fn kind_of(class: &str) -> Option<Kind> {
    let last = class.rsplit('.').next().unwrap_or(class);

    if EXITS.contains(&last) || last.ends_with("Warning") {
        None
    } else if BUGS.contains(&class) {
        Some(Kind::Bug)
    } else if GENERIC.contains(&class) {
        Some(Kind::Maybe)
    } else {
        Some(Kind::Condition)
    }
}

/// the kind of a class that installed code raises, going by its source alone
///
/// reading a library's internals shows every raise it has, and most are for its
/// own misuse. so what's only read is a maybe at most. what's worth more is told:
/// by the knowledge, or by the docstring of the function that raises it
pub fn kind_of_read(class: &str) -> Option<Kind> {
    kind_of(class).map(|kind| kind.max(Kind::Maybe))
}

/// the kind of a class the project raises itself, in a `raise` statement
///
/// a raise you wrote is a raise you meant, so a generic class counts in full
pub fn kind_of_own(class: &str) -> Option<Kind> {
    match kind_of(class)? {
        Kind::Bug => Some(Kind::Bug),
        // but these two say nothing a handler could go by
        _ if matches!(class, "Exception" | "BaseException") => Some(Kind::Maybe),
        _ => Some(Kind::Condition),
    }
}

/// when a call's arguments rule an exception in or out
#[derive(Clone, Debug, PartialEq)]
pub enum Guard {
    /// only with this keyword argument, and not a false one
    If(String),
    /// only when the first argument comes straight from outside the program
    IfOutside,
    /// not with this keyword argument set
    Unless(String),
    /// not with this many positional arguments or more: `next(it, default)`
    UnlessCount(u8),
    /// only with this many positional arguments or more: `uuid1(node)`
    IfCount(u8),
    /// not when the first argument is a literal, or an ALL_CAPS constant
    UnlessLiteral,
    /// not when the first argument is a number
    UnlessNumeric,
    /// not when the first argument is a buffer in memory: `ZipFile(BytesIO(data))`
    UnlessMemory,
    /// only on pythons older than this one, which the project still supports
    Before(u8, u8),
    /// only from this python on, which the project may not run on at all
    Since(u8, u8),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Raise {
    pub class: String,
    /// a kind the entry sets itself, over the class's own
    pub kind: Option<Kind>,
    pub guards: Vec<Guard>,
}

impl Raise {
    /// whether a call with these arguments can raise it
    pub fn applies(&self, args: &Args) -> bool {
        let keyword = |name: &str| {
            args.keywords
                .iter()
                .find(|(key, _)| key == name)
                .map(|(_, truth)| *truth)
        };

        self.guards.iter().all(|guard| match guard {
            Guard::If(name) => !matches!(keyword(name), None | Some(Truth::False)),
            Guard::IfOutside => args.outside,
            Guard::Unless(name) => keyword(name) != Some(Truth::True),
            Guard::UnlessCount(count) => args.positional < *count && keyword("default").is_none(),
            Guard::IfCount(count) => args.positional >= *count,
            Guard::UnlessLiteral => !args.literal,
            Guard::UnlessNumeric => !args.numeric && args.positional > 0,
            Guard::UnlessMemory => !args.memory,
            Guard::Before(major, minor) => {
                args.python.is_some_and(|floor| floor < (*major, *minor))
            }
            Guard::Since(major, minor) => args
                .newest
                .is_none_or(|ceiling| ceiling >= (*major, *minor)),
        })
    }

    pub fn kind(&self) -> Option<Kind> {
        self.kind.or_else(|| kind_of(&self.class))
    }
}

#[derive(Debug, Default)]
pub struct Knowledge {
    raises: HashMap<String, Vec<Raise>>,
    returns: HashMap<String, String>,
    attributes: HashMap<String, String>,
    /// what `demonic` knows over the rest: what the builtin types' methods raise and return,
    /// which the other levels leave unsaid. anything read after it replaces it
    demonic: Demonic,
    ducks: HashMap<String, String>,
    bases: HashMap<String, Vec<String>>,
    aliases: HashMap<String, String>,
    /// every name an entry is about, and every name one of those is inside of
    spoken: HashSet<String>,
    /// classes that may escape: a framework catches them
    pub allow: BTreeSet<String>,
    /// callables that call the functions they're handed, there and then: `map`, `sorted`
    calls: HashSet<String>,
    /// modules that are always there to import: the standard library's
    standard: HashSet<String>,
}

/// the entries only `demonic` reads
#[derive(Debug, Default)]
struct Demonic {
    raises: HashMap<String, Vec<Raise>>,
    returns: HashMap<String, String>,
    attributes: HashMap<String, String>,
}

const MINED: &str = include_str!("../knowledge/stdlib-3.15.pyras");
const CURATED: &str = include_str!("../knowledge/curated.pyras");
const DEMONIC: &str = include_str!("../knowledge/demonic.pyras");

/// what's known of packages outside the standard library, read with the curated file
const PACKAGES: &[(&str, &str)] = &[
    ("bs4.pyras", include_str!("../knowledge/packages/bs4.pyras")),
    (
        "click.pyras",
        include_str!("../knowledge/packages/click.pyras"),
    ),
    (
        "databricks.pyras",
        include_str!("../knowledge/packages/databricks.pyras"),
    ),
    (
        "django.pyras",
        include_str!("../knowledge/packages/django.pyras"),
    ),
    (
        "fastapi.pyras",
        include_str!("../knowledge/packages/fastapi.pyras"),
    ),
    (
        "flask.pyras",
        include_str!("../knowledge/packages/flask.pyras"),
    ),
    (
        "httpx.pyras",
        include_str!("../knowledge/packages/httpx.pyras"),
    ),
    ("jwt.pyras", include_str!("../knowledge/packages/jwt.pyras")),
    ("PIL.pyras", include_str!("../knowledge/packages/PIL.pyras")),
    (
        "psycopg.pyras",
        include_str!("../knowledge/packages/psycopg.pyras"),
    ),
    (
        "psutil.pyras",
        include_str!("../knowledge/packages/psutil.pyras"),
    ),
    (
        "pydantic.pyras",
        include_str!("../knowledge/packages/pydantic.pyras"),
    ),
    (
        "requests.pyras",
        include_str!("../knowledge/packages/requests.pyras"),
    ),
    (
        "starlette.pyras",
        include_str!("../knowledge/packages/starlette.pyras"),
    ),
    (
        "tomlkit.pyras",
        include_str!("../knowledge/packages/tomlkit.pyras"),
    ),
    (
        "typer.pyras",
        include_str!("../knowledge/packages/typer.pyras"),
    ),
    (
        "uvicorn.pyras",
        include_str!("../knowledge/packages/uvicorn.pyras"),
    ),
    (
        "werkzeug.pyras",
        include_str!("../knowledge/packages/werkzeug.pyras"),
    ),
];

impl Knowledge {
    /// the knowledge that ships with the binary: what the docs say, then what we know better
    pub fn bundled() -> Knowledge {
        let mut knowledge = Knowledge::default();

        let files = [("stdlib-3.15.pyras", MINED), ("curated.pyras", CURATED)];
        for (name, text) in files.iter().chain(PACKAGES) {
            if let Some((line, error)) = knowledge.load(text, None).first() {
                panic!("bundled {name}: line {line}: {error}");
            }
        }

        // read on its own, so the other levels never see it
        let mut demonic = Knowledge::default();
        if let Some((line, error)) = demonic.load(DEMONIC, None).first() {
            panic!("bundled demonic.pyras: line {line}: {error}");
        }
        knowledge.demonic = Demonic {
            raises: demonic.raises,
            returns: demonic.returns,
            attributes: demonic.attributes,
        };

        knowledge
    }

    /// whether a module is in the standard library, so importing it can't fail
    pub fn standard(&self, module: &str) -> bool {
        let top = module.split('.').next().unwrap_or(module);
        self.standard.contains(top)
    }

    /// read a .pyras text over what's already known. later entries replace earlier ones
    ///
    /// a line that can't be read is left out, and so is one that names something outside
    /// `package`, if it's given: a package may speak only for itself. what was left out
    /// comes back as (line number, why)
    pub fn load(&mut self, text: &str, package: Option<&str>) -> Vec<(usize, String)> {
        let mut left = Vec::new();

        for (number, line) in text.lines().enumerate() {
            let line = line.split('#').next().unwrap_or("").trim();
            if line.is_empty() {
                continue;
            }

            if let Err(error) = self.line(line, package) {
                left.push((number + 1, error));
            }
        }

        left
    }

    fn line(&mut self, line: &str, package: Option<&str>) -> Result<(), String> {
        let (word, rest) = line.split_once(' ').unwrap_or((line, ""));

        // a package's own file mustn't be able to silence another package's exceptions
        let own = |names: &[String]| match (
            package,
            names.iter().find(|name| !inside(package, name)),
        ) {
            (Some(package), Some(name)) => Err(format!(
                "`{name}` isn't in `{package}`, so the file for `{package}` can't describe it. put it in your project's own .pyras file"
            )),
            _ => Ok(()),
        };

        match word {
            "allow" | "calls" | "modules" => {
                let names: Vec<String> = rest.split_whitespace().map(String::from).collect();
                own(&names)?;

                match word {
                    "allow" => self.allow.extend(names),
                    "calls" => self.calls.extend(names),
                    _ => self.standard.extend(names),
                }
            }

            "class" => {
                let (name, bases) = rest.split_once('(').ok_or("expected `class Name(Base)`")?;
                own(&[name.trim().into()])?;
                let bases = bases
                    .trim_end_matches(')')
                    .split(',')
                    .map(|base| base.trim().to_string());

                self.bases.insert(
                    name.trim().into(),
                    bases.filter(|base| !base.is_empty()).collect(),
                );
            }

            "alias" => {
                let (alias, class) = rest
                    .split_once(' ')
                    .ok_or("expected `alias other.Name its.Name`")?;
                own(&[alias.trim().into()])?;
                self.aliases
                    .insert(alias.trim().into(), class.trim().into());
            }

            "duck" => {
                let (name, target) = rest
                    .split_once(':')
                    .ok_or("expected `duck name: qualified.name`")?;
                // a method name is anyone's
                if package.is_some() {
                    let name = name.trim();
                    return Err(format!(
                        "skipped `{line}`: a duck line applies to every unresolved .{name}() call in your project, so a package's file can't have one"
                    ));
                }
                self.ducks.insert(name.trim().into(), target.trim().into());
            }

            _ => {
                if let Some((names, class)) = line.split_once("->") {
                    let names = expand(names.trim());
                    own(&names)?;
                    for name in names {
                        self.speak(&name);
                        self.demonic.returns.remove(&name);
                        self.returns.insert(name, class.trim().into());
                    }
                } else if let Some((names, class)) = line.split_once(" = ") {
                    let names = expand(names.trim());
                    own(&names)?;
                    for name in names {
                        self.speak(&name);
                        self.demonic.attributes.remove(name.as_str());
                        self.attributes.insert(name, class.trim().into());
                    }
                } else if let Some((names, raises)) = line.split_once(':') {
                    let raises = parse_raises(raises)?;
                    let names = expand(names.trim());
                    own(&names)?;

                    for name in names {
                        self.know(&name, raises.clone());
                    }
                } else {
                    return Err(format!("can't read `{line}`"));
                }
            }
        }

        Ok(())
    }

    /// set what a callable raises
    pub fn know(&mut self, name: &str, raises: Vec<Raise>) {
        self.speak(name);
        self.demonic.raises.remove(name);
        self.raises.insert(name.into(), raises);
    }

    fn speak(&mut self, name: &str) {
        let mut name = name;

        while self.spoken.insert(name.into()) {
            match name.rsplit_once('.') {
                Some((parent, _)) => name = parent,
                None => break,
            }
        }
    }

    pub fn raises(&self, name: &str) -> Option<&[Raise]> {
        self.raises.get(name).map(Vec::as_slice)
    }

    /// what a callable raises, as a place at `demonic` or not knows it
    pub fn raises_at(&self, name: &str, demonic: bool) -> Option<&[Raise]> {
        match self.demonic.raises.get(name) {
            Some(raises) if demonic => Some(raises),
            _ => self.raises(name),
        }
    }

    /// the class a call to this returns an instance of
    pub fn returns(&self, name: &str) -> Option<&str> {
        self.returns.get(name).map(String::as_str)
    }

    /// the class a call returns, as a place at `demonic` or not knows it. `demonic`'s may
    /// say what's in it: `list[str]`, `tuple[str, str, str]`
    pub fn returns_at(&self, name: &str, demonic: bool) -> Option<&str> {
        match self.demonic.returns.get(name) {
            Some(class) if demonic => Some(class),
            _ => self.returns(name),
        }
    }

    /// the class this attribute is an instance of
    pub fn attribute(&self, name: &str) -> Option<&str> {
        self.attributes.get(name).map(String::as_str)
    }

    /// the class an attribute is, as a place at `demonic` or not knows it
    pub fn attribute_at(&self, name: &str, demonic: bool) -> Option<&str> {
        match self.demonic.attributes.get(name) {
            Some(class) if demonic => Some(class),
            _ => self.attribute(name),
        }
    }

    /// the method a name most likely is, when nothing's known about its object
    pub fn duck(&self, method: &str) -> Option<&str> {
        self.ducks.get(method).map(String::as_str)
    }

    /// the name an exception class goes by: its top-level package and its own name
    ///
    /// `json.decoder.JSONDecodeError` is `json.JSONDecodeError` however it was imported,
    /// builtins stay bare, and an alias like `socket.timeout` gives the class it stands for
    pub fn class(&self, dotted: &str) -> String {
        let name = match (dotted.split_once('.'), dotted.rsplit_once('.')) {
            (Some((root, _)), Some((_, last))) => format!("{root}.{last}"),
            _ => dotted.into(),
        };

        self.aliases.get(&name).cloned().unwrap_or(name)
    }

    pub fn bases(&self, class: &str) -> Option<&[String]> {
        self.bases.get(class).map(Vec::as_slice)
    }

    /// whether we know something of a name, or of something inside it
    ///
    /// knowing `pathlib.Path.read_text` speaks of `pathlib.Path`, and of `pathlib`
    pub fn speaks_of(&self, name: &str) -> bool {
        self.spoken.contains(name)
    }

    /// whether there's an entry for exactly this name
    pub fn speaks_for(&self, name: &str) -> bool {
        self.raises.contains_key(name)
            || self.returns.contains_key(name)
            || self.attributes.contains_key(name)
    }

    pub fn calls(&self, name: &str) -> bool {
        self.calls.contains(name)
    }
}

/// whether a name is the package's or something inside it. anything is, without a package
fn inside(package: Option<&str>, name: &str) -> bool {
    package.is_none_or(|package| {
        name.strip_prefix(package)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
    })
}

/// `a.{b,c}.d` is `a.b.d` and `a.c.d`, and each pair of braces multiplies
fn expand(names: &str) -> Vec<String> {
    let Some((before, rest)) = names.split_once('{') else {
        return vec![names.into()];
    };
    let Some((choices, after)) = rest.split_once('}') else {
        return vec![names.into()];
    };

    // what's after may have braces of its own: `a.{B,C}.{d,e}`
    choices
        .split(',')
        .flat_map(|choice| expand(&format!("{before}{}{after}", choice.trim())))
        .collect()
}

/// `OSError, CalledProcessError if check, ValueError! unless literal`, or `-` for nothing
pub fn parse_raises(text: &str) -> Result<Vec<Raise>, String> {
    let mut raises = Vec::new();

    for item in text
        .split(',')
        .map(str::trim)
        .filter(|item| !item.is_empty() && *item != "-")
    {
        let mut words = item.split_whitespace();
        let class = words.next().unwrap_or_default();

        let (class, kind) = match class.chars().last() {
            Some('!') => (&class[..class.len() - 1], Some(Kind::Condition)),
            Some('?') => (&class[..class.len() - 1], Some(Kind::Maybe)),
            Some('~') => (&class[..class.len() - 1], Some(Kind::Bug)),
            _ => (class, None),
        };

        let mut guards = Vec::new();
        while let Some(word) = words.next() {
            let value = words
                .next()
                .ok_or_else(|| format!("`{word}` needs something after it"))?;

            guards.push(match (word, value) {
                ("if", "outside") => Guard::IfOutside,
                ("if", value) => match value.parse() {
                    Ok(count) => Guard::IfCount(count),
                    Err(_) => Guard::If(value.into()),
                },
                ("unless", "literal") => Guard::UnlessLiteral,
                ("unless", "numeric") => Guard::UnlessNumeric,
                ("unless", "memory") => Guard::UnlessMemory,
                ("before" | "since", version) => match version
                    .split_once('.')
                    .map(|(major, minor)| (major.parse::<u8>(), minor.parse::<u8>()))
                {
                    Some((Ok(major), Ok(minor))) if word == "before" => Guard::Before(major, minor),
                    Some((Ok(major), Ok(minor))) => Guard::Since(major, minor),
                    _ => {
                        return Err(format!(
                            "`{word}` needs a version like 3.13, not `{version}`"
                        ));
                    }
                },
                ("unless", value) => match value.parse() {
                    Ok(count) => Guard::UnlessCount(count),
                    Err(_) => Guard::Unless(value.into()),
                },
                _ => {
                    return Err(format!(
                        "expected `if`, `unless`, `before` or `since`, not `{word}`"
                    ));
                }
            });
        }

        raises.push(Raise {
            class: class.into(),
            kind,
            guards,
        });
    }

    Ok(raises)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn braces_multiply() {
        assert_eq!(expand("os.{remove,unlink}"), ["os.remove", "os.unlink"]);
        assert_eq!(
            expand("a.{B,C}.{d,e}"),
            ["a.B.d", "a.B.e", "a.C.d", "a.C.e"]
        );
        assert_eq!(expand("plain"), ["plain"]);
    }

    #[test]
    fn reads_every_kind_of_line() {
        let mut knowledge = Knowledge::default();
        let left = knowledge.load(
            "class json.JSONDecodeError(ValueError)
                 alias socket.timeout TimeoutError
                 json.loads: json.JSONDecodeError  # a comment
                 os.{remove,unlink}: OSError
                 subprocess.run: OSError, CalledProcessError if check
                 next: StopIteration? unless 2
                 open -> io.TextIOWrapper
                 pathlib.Path.{parent,root} = pathlib.Path
                 duck read_text: pathlib.Path.read_text
                 requests.get: RequestException
                 modules abc json
                 print: -",
            None,
        );
        assert!(left.is_empty());
        assert!(knowledge.standard("abc") && knowledge.standard("json.decoder"));
        assert!(!knowledge.standard("yaml"));

        assert_eq!(knowledge.raises("os.unlink").unwrap()[0].class, "OSError");
        assert_eq!(knowledge.raises("print").unwrap().len(), 0);
        assert_eq!(
            knowledge.bases("json.JSONDecodeError").unwrap(),
            ["ValueError"]
        );
        assert_eq!(
            knowledge.class("json.decoder.JSONDecodeError"),
            "json.JSONDecodeError"
        );
        assert_eq!(knowledge.class("socket.timeout"), "TimeoutError");
        assert_eq!(knowledge.class("OSError"), "OSError");
        assert_eq!(knowledge.returns("open"), Some("io.TextIOWrapper"));
        assert_eq!(
            knowledge.attribute("pathlib.Path.parent"),
            Some("pathlib.Path")
        );
        assert_eq!(knowledge.duck("read_text"), Some("pathlib.Path.read_text"));
        assert!(
            knowledge.speaks_of("json.loads")
                && knowledge.speaks_of("pathlib.Path")
                && knowledge.speaks_of("json")
        );
        assert!(knowledge.speaks_for("json.loads") && !knowledge.speaks_for("pathlib.Path"));
        assert!(!knowledge.speaks_of("json.dumps"));
    }

    #[test]
    fn a_package_speaks_only_for_itself() {
        let mut knowledge = Knowledge::default();
        let left = knowledge.load(
            "keys.fetch: keys.KeysError
             class keys.KeysError(OSError)
             keyset.fetch: -
             json.loads: -
             allow keys.KeysError requests.HTTPError
             duck fetch: keys.fetch
             keys.fetch broken",
            Some("keys"),
        );

        let lines: Vec<usize> = left.iter().map(|(line, _)| *line).collect();
        assert_eq!(lines, [3, 4, 5, 6, 7]);
        assert!(knowledge.raises("keys.fetch").is_some());
        assert!(knowledge.raises("keyset.fetch").is_none());
        assert!(knowledge.raises("json.loads").is_none());
        assert!(knowledge.allow.is_empty());
    }

    #[test]
    fn guards_read_the_arguments() {
        let raises =
            parse_raises("CalledProcessError if check, StopIteration unless 2, ValueError if 1")
                .unwrap();
        let checked = Args {
            keywords: vec![("check".into(), Truth::True)],
            ..Args::default()
        };
        let unchecked = Args {
            keywords: vec![("check".into(), Truth::False)],
            ..Args::default()
        };
        let defaulted = Args {
            positional: 2,
            ..Args::default()
        };

        assert!(raises[0].applies(&checked));
        assert!(!raises[0].applies(&unchecked));
        assert!(!raises[0].applies(&Args::default()));
        assert!(raises[1].applies(&Args {
            positional: 1,
            ..Args::default()
        }));
        assert!(!raises[1].applies(&defaulted));
        assert!(raises[2].applies(&defaulted));
        assert!(!raises[2].applies(&Args::default()));
    }

    #[test]
    fn versions_are_the_projects_oldest() {
        let raises = parse_raises("RuntimeError before 3.13").unwrap();
        let on = |python| Args {
            python,
            ..Args::default()
        };

        assert!(raises[0].applies(&on(Some((3, 10)))));
        assert!(!raises[0].applies(&on(Some((3, 13)))));
        assert!(!raises[0].applies(&on(None)));
        assert!(parse_raises("RuntimeError before soon").is_err());
    }

    #[test]
    fn kinds_follow_the_class() {
        assert_eq!(kind_of("OSError"), Some(Kind::Condition));
        assert_eq!(kind_of("ValueError"), Some(Kind::Maybe));
        assert_eq!(kind_of("TypeError"), Some(Kind::Bug));
        assert_eq!(kind_of("SystemExit"), None);
        assert_eq!(kind_of("asyncio.CancelledError"), None);
        assert_eq!(kind_of("json.JSONDecodeError"), Some(Kind::Condition));
        assert_eq!(kind_of_own("ValueError"), Some(Kind::Condition));
    }
}
