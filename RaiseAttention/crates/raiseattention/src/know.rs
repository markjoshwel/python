//! what the world raises: kinds, levels and the .pyras knowledge format
//!
//! a .pyras file is lines of plain text, see docs/PYRAS.md

use std::collections::{BTreeSet, HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::ir::{Args, Truth};

/// whose fault an exception is, which decides who gets told about it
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
}

impl Level {
    pub fn parse(text: &str) -> Option<Level> {
        match text {
            "normal" => Some(Level::Normal),
            "strict" => Some(Level::Strict),
            "pedantic" => Some(Level::Pedantic),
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
    /// not when the first argument is a literal, or an ALL_CAPS constant
    UnlessLiteral,
    /// not when the first argument is a number
    UnlessNumeric,
    /// not when the first argument is a buffer in memory: `ZipFile(BytesIO(data))`
    UnlessMemory,
    /// only on pythons older than this one, which the project still supports
    Before(u8, u8),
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
            Guard::UnlessLiteral => !args.literal,
            Guard::UnlessNumeric => !args.numeric && args.positional > 0,
            Guard::UnlessMemory => !args.memory,
            Guard::Before(major, minor) => {
                args.python.is_some_and(|floor| floor < (*major, *minor))
            }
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
    ducks: HashMap<String, String>,
    bases: HashMap<String, Vec<String>>,
    aliases: HashMap<String, String>,
    /// every name an entry is about, and every name one of those is inside of
    spoken: HashSet<String>,
    /// classes that may escape: a framework catches them
    pub allow: BTreeSet<String>,
    /// callables that call the functions they're handed, there and then: `map`, `sorted`
    calls: HashSet<String>,
}

const MINED: &str = include_str!("../knowledge/stdlib-3.15.pyras");
const CURATED: &str = include_str!("../knowledge/curated.pyras");

impl Knowledge {
    /// the knowledge that ships with the binary: what the docs say, then what we know better
    pub fn bundled() -> Knowledge {
        let mut knowledge = Knowledge::default();

        for (name, text) in [("stdlib-3.15.pyras", MINED), ("curated.pyras", CURATED)] {
            if let Err(error) = knowledge.load(text) {
                panic!("bundled {name}: {error}");
            }
        }

        knowledge
    }

    /// read a .pyras text over what's already known. later entries replace earlier ones
    pub fn load(&mut self, text: &str) -> Result<(), String> {
        for (number, line) in text.lines().enumerate() {
            let line = line.split('#').next().unwrap_or("").trim();
            if line.is_empty() {
                continue;
            }

            self.line(line)
                .map_err(|error| format!("line {}: {error}", number + 1))?;
        }

        Ok(())
    }

    fn line(&mut self, line: &str) -> Result<(), String> {
        let (word, rest) = line.split_once(' ').unwrap_or((line, ""));

        match word {
            "allow" => self.allow.extend(rest.split_whitespace().map(String::from)),
            "calls" => self.calls.extend(rest.split_whitespace().map(String::from)),

            "class" => {
                let (name, bases) = rest.split_once('(').ok_or("expected `class Name(Base)`")?;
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
                self.aliases
                    .insert(alias.trim().into(), class.trim().into());
            }

            "duck" => {
                let (name, target) = rest
                    .split_once(':')
                    .ok_or("expected `duck name: qualified.name`")?;
                self.ducks.insert(name.trim().into(), target.trim().into());
            }

            _ => {
                if let Some((names, class)) = line.split_once("->") {
                    for name in expand(names.trim()) {
                        self.speak(&name);
                        self.returns.insert(name, class.trim().into());
                    }
                } else if let Some((names, class)) = line.split_once(" = ") {
                    for name in expand(names.trim()) {
                        self.speak(&name);
                        self.attributes.insert(name, class.trim().into());
                    }
                } else if let Some((names, raises)) = line.split_once(':') {
                    let raises = parse_raises(raises)?;

                    for name in expand(names.trim()) {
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

    /// the class a call to this returns an instance of
    pub fn returns(&self, name: &str) -> Option<&str> {
        self.returns.get(name).map(String::as_str)
    }

    /// the class this attribute is an instance of
    pub fn attribute(&self, name: &str) -> Option<&str> {
        self.attributes.get(name).map(String::as_str)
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

/// `a.{b,c}.d` is `a.b.d` and `a.c.d`
fn expand(names: &str) -> Vec<String> {
    let Some((before, rest)) = names.split_once('{') else {
        return vec![names.into()];
    };
    let Some((choices, after)) = rest.split_once('}') else {
        return vec![names.into()];
    };

    choices
        .split(',')
        .map(|choice| format!("{before}{}{after}", choice.trim()))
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
                ("if", name) => Guard::If(name.into()),
                ("unless", "literal") => Guard::UnlessLiteral,
                ("unless", "numeric") => Guard::UnlessNumeric,
                ("unless", "memory") => Guard::UnlessMemory,
                ("before", version) => match version
                    .split_once('.')
                    .map(|(major, minor)| (major.parse::<u8>(), minor.parse::<u8>()))
                {
                    Some((Ok(major), Ok(minor))) => Guard::Before(major, minor),
                    _ => {
                        return Err(format!(
                            "`before` needs a version like 3.13, not `{version}`"
                        ));
                    }
                },
                ("unless", value) => match value.parse() {
                    Ok(count) => Guard::UnlessCount(count),
                    Err(_) => Guard::Unless(value.into()),
                },
                _ => return Err(format!("expected `if`, `unless` or `before`, not `{word}`")),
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
    fn reads_every_kind_of_line() {
        let mut knowledge = Knowledge::default();
        knowledge
            .load(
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
                 print: -",
            )
            .unwrap();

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
    fn guards_read_the_arguments() {
        let raises = parse_raises("CalledProcessError if check, StopIteration unless 2").unwrap();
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
