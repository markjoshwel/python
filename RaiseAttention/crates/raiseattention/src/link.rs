//! skeletons to a call graph: working out what every name, call and handler refers to
//!
//! there's no type checker here, only what a reader could tell at a glance:
//! imports, annotations, `x = Class()`, `self`, and what a known call returns.
//! when the object a method is called on can't be told, its name alone may do,
//! see `Linker::duck`

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::rc::Rc;

use ruff_text_size::TextRange;

use crate::ir::{Bind, Check, Expr, FnKind, Func, Handler, Import, Module, Node, Raised, Slot};
use crate::know::{Guard, Kind, Level, kind_of, kind_of_own, kind_of_read};
use crate::world::{OLDEST_PYTHON, World};

/// exception classes with their kinds
type Raises = Vec<(String, Kind)>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FnRef {
    pub module: u32,
    pub index: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ClassRef {
    pub module: u32,
    pub index: u32,
}

/// what an expression turned out to be
#[derive(Clone, Debug, PartialEq)]
enum Val {
    Module(u32),
    Func(FnRef),
    Class(ClassRef),
    Instance(ClassRef),
    /// something outside the project, by its dotted name
    Ext(String),
    ExtInstance(String),
    /// a container of these, as an annotation says, and its class, if it's a builtin one
    /// and the place is `demonic`
    Many(Box<Val>, Option<String>),
    /// a tuple of so many members: one a dict's `items()` gives, or anything at `demonic`
    Members(Vec<Val>),
    /// a mapping of these keys to these values, and the class whose methods it has. a
    /// builtin dict's are gone by only at `demonic`, as a list's are
    Mapping(Box<Val>, Box<Val>, Option<String>),
    /// `super()` in a method of this class
    Super(ClassRef),
    Unknown,
}

/// where an attribute of a class comes from
enum Found {
    Method(FnRef),
    Attr(FnRef, Bind),
    /// not in any class we can read, but one of them inherits from this
    Ext(String),
    Nothing,
}

/// a place in the project's own code where exceptions enter: a raise, or a call out
#[derive(Clone, Debug)]
pub struct Origin {
    pub function: FnRef,
    pub at: TextRange,
    pub statement: TextRange,
    /// how the place reads: `json.loads()`, `raise`
    pub what: String,
    /// what would let it be seen into, where `demonic` can't
    pub hint: Option<String>,
    /// the classes raised here only from some python on, newer than the oldest the
    /// project runs on: said, so one that isn't raised on the python at hand isn't a puzzle
    pub since: BTreeMap<String, (u8, u8)>,
}

/// what an op says of the length of what it's done to
#[derive(Clone, Copy)]
struct Length {
    unpacks: Option<usize>,
    index: Option<i64>,
}

/// what `demonic` calls whatever comes out of a call it can't see into
pub const UNKNOWN: &str = "Unknown";

/// the origin of everything that happens inside installed code, which nobody's shown
pub const ELSEWHERE: u32 = u32::MAX;

#[derive(Clone, Debug)]
pub enum Linked {
    Raise {
        class: String,
        kind: Kind,
        origin: u32,
    },
    Call {
        targets: Vec<FnRef>,
        raises: Vec<(String, Kind)>,
        origin: u32,
    },
    /// a re-raise of what the handler caught: all of it, or only what passes a test
    Again(Option<Test>),
    Try {
        body: Vec<Linked>,
        handlers: Vec<Catch>,
        orelse: Vec<Linked>,
        finally: Vec<Linked>,
    },
    Suppress {
        classes: Option<Vec<String>>,
        body: Vec<Linked>,
    },
}

/// a check of what class an exception is, with its classes named
#[derive(Clone, Debug)]
pub enum Test {
    /// it's one of these
    Is(Vec<String>),
    Not(Box<Test>),
    All(Vec<Test>),
    Any(Vec<Test>),
    /// something that can't be told: a call of anything but a check
    Unknown,
}

#[derive(Clone, Debug)]
pub struct Catch {
    /// None catches everything
    pub classes: Option<Vec<String>>,
    pub body: Vec<Linked>,
}

/// method names the builtin types have, so too common to guess a class from
const COMMON: &[&str] = &[
    "add",
    "append",
    "capitalize",
    "casefold",
    "center",
    "clear",
    "close",
    "copy",
    "count",
    "decode",
    "difference",
    "discard",
    "encode",
    "endswith",
    "expandtabs",
    "extend",
    "find",
    "flush",
    "format",
    "fromkeys",
    "get",
    "index",
    "insert",
    "intersection",
    "isalnum",
    "isalpha",
    "isdigit",
    "isspace",
    "items",
    "join",
    "keys",
    "ljust",
    "lower",
    "lstrip",
    "open",
    "partition",
    "pop",
    "popitem",
    "read",
    "readline",
    "readlines",
    "remove",
    "removeprefix",
    "removesuffix",
    "replace",
    "reverse",
    "rfind",
    "rindex",
    "rjust",
    "rpartition",
    "rsplit",
    "rstrip",
    "seek",
    "setdefault",
    "sort",
    "split",
    "splitlines",
    "startswith",
    "strip",
    "swapcase",
    "tell",
    "title",
    "translate",
    "union",
    "update",
    "upper",
    "values",
    "write",
    "writelines",
    "zfill",
];

/// base classes that say nothing about what a method raises
const PLAIN: &[&str] = &[
    "object",
    "ABC",
    "Protocol",
    "Generic",
    "NamedTuple",
    "TypedDict",
    "Enum",
    "IntEnum",
    "StrEnum",
];

/// buffers in memory, which don't fail the way a file does
const MEMORY: &[&str] = &["io.BytesIO", "io.StringIO", "_io.BytesIO", "_io.StringIO"];

/// encoders whose output is all ASCII, when they're given nothing that changes their alphabet
const ASCII: &[&str] = &[
    "base64.b64encode",
    "base64.urlsafe_b64encode",
    "base64.standard_b64encode",
    "base64.b32encode",
    "base64.b32hexencode",
    "base64.b16encode",
    "base64.b85encode",
    "base64.a85encode",
    "base64.z85encode",
    "base64.encodebytes",
    "binascii.hexlify",
    "binascii.b2a_hex",
    "binascii.b2a_base64",
];

/// the most first-party methods a bare method name may stand for
const MAX_DUCKS: usize = 8;

/// a try or a suppress round a `@contextmanager` function's yield, to put a `with` body in
enum Round {
    Try(Vec<Catch>),
    Suppress(Vec<String>),
}

impl Round {
    fn round(self, body: Vec<Linked>) -> Linked {
        match self {
            Round::Try(handlers) => Linked::Try {
                body,
                handlers,
                orelse: Vec::new(),
                finally: Vec::new(),
            },
            Round::Suppress(classes) => Linked::Suppress {
                classes: Some(classes),
                body,
            },
        }
    }
}

pub struct Linker<'w> {
    pub world: &'w mut World,
    /// names being looked up right now, so `x = x.strip()` doesn't go round for ever
    busy: HashSet<(FnRef, String)>,
    names: HashMap<(FnRef, String), Val>,
    depth: u32,
    /// the project's own methods and properties by name
    methods: HashMap<String, Vec<FnRef>>,
    properties: HashMap<String, Vec<FnRef>>,
    subclasses: HashMap<ClassRef, Vec<ClassRef>>,
    /// the project's classes that have every method a protocol asks for
    implementers: HashMap<ClassRef, Vec<ClassRef>>,
    /// whether a function calls one of its own parameters
    invokes: HashMap<FnRef, bool>,
    /// the project's functions the project hands to each parameter of its own
    handed: HashMap<(FnRef, String), BTreeSet<FnRef>>,
    /// the direct bases of every class that's been raised or caught, by name
    pub bases: HashMap<String, Vec<String>>,
    pub origins: Vec<Origin>,
    pub linked: BTreeMap<FnRef, Vec<Linked>>,
    /// functions something calls
    pub called: BTreeSet<FnRef>,
    /// (calls we could place, calls there are) in the project's own code
    pub resolved: (usize, usize),
    /// calls in the project's own code we couldn't place: the function, where, how it reads
    pub unplaced: Vec<(FnRef, TextRange, String)>,
    /// the classes the call being linked raises only from some python on
    newer: RefCell<Vec<(String, (u8, u8))>>,
    /// calls in the project's own code that nothing is known to come out of, placed or not
    pub silent: Vec<(FnRef, TextRange, TextRange)>,
    /// origins of the project's calls to a function, not a method of some object, given
    /// only constants: `randint(1, 10)`
    pub constants: HashSet<u32>,
    /// which of the project's modules are `demonic`
    demonic: Vec<bool>,
}

impl<'w> Linker<'w> {
    /// link every function of the project, and every installed function they reach
    pub fn run(world: &'w mut World) -> Linker<'w> {
        let mut linker = Linker {
            world,
            busy: HashSet::new(),
            names: HashMap::new(),
            depth: 0,
            methods: HashMap::new(),
            properties: HashMap::new(),
            subclasses: HashMap::new(),
            implementers: HashMap::new(),
            invokes: HashMap::new(),
            handed: HashMap::new(),
            bases: HashMap::new(),
            origins: Vec::new(),
            linked: BTreeMap::new(),
            called: BTreeSet::new(),
            resolved: (0, 0),
            unplaced: Vec::new(),
            newer: RefCell::new(Vec::new()),
            silent: Vec::new(),
            constants: HashSet::new(),
            demonic: Vec::new(),
        };

        linker.demonic = (0..linker.world.own)
            .map(|module| linker.world.level(&linker.world.modules[module]) == Level::Demonic)
            .collect();

        let mut queue = VecDeque::new();
        for module in 0..linker.world.own as u32 {
            let own = linker.world.modules[module as usize].clone();

            for (index, function) in own.funcs.iter().enumerate() {
                let function_ref = FnRef {
                    module,
                    index: index as u32,
                };
                queue.push_back(function_ref);

                if function.class.is_some() {
                    let by_name = if function.kind == FnKind::Property {
                        &mut linker.properties
                    } else {
                        &mut linker.methods
                    };
                    by_name
                        .entry(function.name.clone())
                        .or_default()
                        .push(function_ref);
                }
            }
        }

        for module in 0..linker.world.own as u32 {
            let own = linker.world.modules[module as usize].clone();

            for (index, class) in own.classes.iter().enumerate() {
                for base in &class.bases {
                    if let Val::Class(base) = linker.eval(
                        FnRef {
                            module,
                            index: class.scope,
                        },
                        base,
                    ) {
                        linker.subclasses.entry(base).or_default().push(ClassRef {
                            module,
                            index: index as u32,
                        });
                    }
                }
            }

            // what a framework was told to handle may escape anything
            for class in &own.handled {
                if let Some(class) = linker.class_name(FnRef { module, index: 0 }, class) {
                    linker.world.know.allow.insert(class);
                }
            }
        }

        for module in 0..linker.world.own as u32 {
            let own = linker.world.modules[module as usize].clone();
            for (index, function) in own.funcs.iter().enumerate() {
                let scope = FnRef {
                    module,
                    index: index as u32,
                };
                linker.hand(scope, &function.body);
            }
        }

        // linking a function finds the functions it calls, which then need linking themselves
        while let Some(function) = queue.pop_front() {
            if linker.linked.contains_key(&function) {
                continue;
            }

            let module = linker.module(function.module);
            let definition = &module.funcs[function.index as usize];
            let mut body = linker.nodes(function, &definition.body);

            // what an installed function's docstring says it raises, it raises
            if module.external {
                for declared in &definition.declared {
                    // a docstring may name a class its module never imports. if it isn't a
                    // builtin, it's most likely the one the package exports under that name
                    let root = module.name.split('.').next().unwrap_or(&module.name);
                    let exported = match linker.lookup(function, declared) {
                        Val::Ext(ext)
                            if ext == *declared && linker.world.know.bases(declared).is_none() =>
                        {
                            match linker.module_named(root, module.depth) {
                                Val::Module(package) => match linker.member(package, declared) {
                                    Val::Class(class) => Some(linker.register(class)),
                                    _ => None,
                                },
                                _ => None,
                            }
                        }
                        _ => None,
                    };
                    let class = exported
                        .or_else(|| linker.class_name(function, &Expr::Name(declared.clone())));

                    if let Some((class, kind)) = class
                        .and_then(|class| Some((kind_of(&class)?, class)))
                        .map(|(kind, class)| (class, kind))
                    {
                        body.push(Linked::Raise {
                            class,
                            kind,
                            origin: ELSEWHERE,
                        });
                    }
                }
            }

            let mut targets = Vec::new();
            collect_targets(&body, &mut targets);
            linker.called.extend(&targets);
            queue.extend(targets);

            linker.linked.insert(function, body);
        }

        linker
    }

    pub fn module(&self, module: u32) -> Rc<Module> {
        self.world.modules[module as usize].clone()
    }

    fn own(&self, function: FnRef) -> bool {
        (function.module as usize) < self.world.own
    }

    /// whether code in this function is read at `demonic`
    fn demonic(&self, scope: FnRef) -> bool {
        self.demonic
            .get(scope.module as usize)
            .copied()
            .unwrap_or(false)
    }

    // names

    /// what a name means in a function: its own, an enclosing function's, the module's or a builtin
    fn lookup(&mut self, scope: FnRef, name: &str) -> Val {
        let module = self.module(scope.module);
        let mut index = Some(scope.index);

        while let Some(current) = index {
            let function = &module.funcs[current as usize];

            if let Some(binds) = function.locals.get(name) {
                let key = (
                    FnRef {
                        module: scope.module,
                        index: current,
                    },
                    name.to_string(),
                );

                if let Some(known) = self.names.get(&key) {
                    return known.clone();
                }
                if !self.busy.insert(key.clone()) {
                    return Val::Unknown;
                }

                let found = match self.demonic(key.0) {
                    // a guess at which binding it is won't do: every one has to say the same
                    true => {
                        let mut unions = Vec::new();
                        let mut values = Vec::new();
                        // `start = start.parent` is followed once the rest say what start is
                        let mut again = Vec::new();
                        for bind in binds {
                            match bind {
                                Bind::Annot(Expr::Either(members, _)) => unions.push(members),
                                Bind::Value(value) | Bind::Unpacked(value)
                                    if mentions(value, name) =>
                                {
                                    again.push(bind)
                                }
                                bind => values.push(self.bound(key.0, bind)),
                            }
                        }
                        let found = values
                            .into_iter()
                            .map(Some)
                            .reduce(|a, b| agree(a?, b?))
                            .flatten();

                        // `start: str | Path` made a Path all through is a Path. where it's
                        // used as a str, a type checker would have it narrowed first
                        let fits = |linker: &mut Linker, found: &Val| {
                            unions.iter().all(|members| {
                                members.iter().any(|member| {
                                    agree(linker.annotated(key.0, member), found.clone()).is_some()
                                })
                            })
                        };
                        let found = match found {
                            Some(found) if fits(self, &found) => Some(found),
                            _ => None,
                        };

                        // if start is a Path, start.parent is one too, and so it stays a Path.
                        // if they don't agree, what was worked out meanwhile may be wrong
                        match found {
                            Some(found) if !again.is_empty() => {
                                let before: HashSet<(FnRef, String)> =
                                    self.names.keys().cloned().collect();
                                self.names.insert(key.clone(), found.clone());
                                let holds = again.iter().all(|bind| {
                                    agree(self.bound(key.0, bind), found.clone()).is_some()
                                });
                                if !holds {
                                    self.names.retain(|name, _| before.contains(name));
                                }
                                holds.then_some(found)
                            }
                            found => found,
                        }
                    }
                    false => binds
                        .iter()
                        .map(|bind| self.bound(key.0, bind))
                        .find(|value| *value != Val::Unknown),
                };
                self.busy.remove(&key);

                if let Some(found) = &found {
                    self.names.insert(key, found.clone());
                }
                return found.unwrap_or(Val::Unknown);
            }

            index = function.parent;
        }

        Val::Ext(name.into())
    }

    /// one of what going over something gives
    fn each(&mut self, scope: FnRef, values: &Expr) -> Val {
        match self.eval(scope, values) {
            Val::Many(each, _) => *each,
            Val::Mapping(key, ..) => *key,
            // a tuple's members, if they're all of one class
            Val::Members(members) if self.demonic(scope) => agreed(members),
            // text goes over as text, and bytes as numbers
            Val::ExtInstance(class) if self.demonic(scope) => match class.as_str() {
                "str" => Val::ExtInstance(class),
                "bytes" | "bytearray" => Val::ExtInstance("int".into()),
                _ => Val::Unknown,
            },
            _ => Val::Unknown,
        }
    }

    /// an instance of the class an annotation names
    fn annotated(&mut self, scope: FnRef, annotation: &Expr) -> Val {
        match self.eval(scope, annotation) {
            // `dict[str, int]` is an instance already
            Val::ExtInstance(class) if self.demonic(scope) => Val::ExtInstance(class),
            class => instance(class),
        }
    }

    fn bound(&mut self, scope: FnRef, bind: &Bind) -> Val {
        match bind {
            Bind::Annot(annotation) => self.annotated(scope, annotation),
            Bind::Value(value) => self.eval(scope, value),
            // a `@contextmanager` is written as giving a Generator[X], and entering it gives X
            Bind::Enter(value) => match self.eval(scope, value) {
                Val::Many(each, _) => *each,
                value => value,
            },
            Bind::Func(index) => Val::Func(FnRef {
                module: scope.module,
                index: *index,
            }),
            Bind::Class(index) => Val::Class(ClassRef {
                module: scope.module,
                index: *index,
            }),
            Bind::Import(import) => self.import(scope.module, import),
            Bind::SelfOf(index) => Val::Instance(ClassRef {
                module: scope.module,
                index: *index,
            }),
            Bind::ClsOf(index) => Val::Class(ClassRef {
                module: scope.module,
                index: *index,
            }),
            Bind::Opaque => Val::Unknown,
            // only `demonic` makes anything of a member, but for a loop's: a dict's pairs, and
            // what `zip()` gives
            Bind::Unpacked(member) => self.eval(scope, member),
        }
    }

    fn eval(&mut self, scope: FnRef, expression: &Expr) -> Val {
        if self.depth > 48 {
            return Val::Unknown;
        }
        self.depth += 1;

        let value = match expression {
            Expr::Name(name) => self.lookup(scope, name),
            Expr::Attr(base, name) => {
                let base = self.eval(scope, base);
                self.attr(base, name, self.demonic(scope))
            }
            Expr::Call(callee) if let Some(value) = self.member_of(scope, callee) => value,
            Expr::Call(callee) => {
                let class = self.module(scope.module).funcs[scope.index as usize].class;
                match (self.eval(scope, callee), class) {
                    (Val::Ext(name), Some(class)) if name == "super" => Val::Super(ClassRef {
                        module: scope.module,
                        index: class,
                    }),
                    (callee, _) => self.result(callee, self.demonic(scope)),
                }
            }
            Expr::Many(class) => {
                let each = instance(self.eval(scope, class));
                Val::Many(Box::new(each), None)
            }
            Expr::Each(values) => self.each(scope, values),

            // what only `demonic` goes by. anywhere else they're what they were before
            Expr::Builtin(class, inner) => match (self.eval(scope, inner), self.demonic(scope)) {
                (Val::Many(each, _), true) => Val::Many(each, Some(class.clone())),
                (Val::Mapping(key, value, _), true) => {
                    Val::Mapping(key, value, Some(class.clone()))
                }
                (members @ Val::Members(_), true) => members,
                (_, true) => Val::ExtInstance(class.clone()),
                (value, false) => value,
            },
            Expr::Members(members) if self.demonic(scope) => Val::Members(
                members
                    .iter()
                    .map(|member| instance(self.eval(scope, member)))
                    .collect(),
            ),
            // `(start, *start.parents)` is as long as anyone's guess, of what its members agree on
            Expr::Tuple(members)
                if self.demonic(scope)
                    && members.iter().any(|member| matches!(member, Expr::Each(_))) =>
            {
                let each = members
                    .iter()
                    .map(|member| match member {
                        Expr::Each(values) => self.each(scope, values),
                        member => self.eval(scope, member),
                    })
                    .collect();
                Val::Many(Box::new(agreed(each)), Some("tuple".into()))
            }
            Expr::Tuple(members) if self.demonic(scope) => Val::Members(
                members
                    .iter()
                    .map(|member| self.eval(scope, member))
                    .collect(),
            ),
            Expr::Sliced(values) if self.demonic(scope) => match self.eval(scope, values) {
                Val::Members(members) => Val::Many(Box::new(agreed(members)), Some("tuple".into())),
                many @ Val::Many(..) => many,
                Val::ExtInstance(class)
                    if matches!(
                        class.as_str(),
                        "str" | "bytes" | "bytearray" | "list" | "tuple"
                    ) =>
                {
                    Val::ExtInstance(class)
                }
                _ => Val::Unknown,
            },
            Expr::Demonic(demonic, before) => match self.demonic(scope) {
                true => self.eval(scope, demonic),
                false => self.eval(scope, before),
            },
            Expr::Annotated(class) => self.annotated(scope, class),
            Expr::Either(members, before) => match self.demonic(scope) {
                true => {
                    let members = members
                        .iter()
                        .map(|member| self.eval(scope, member))
                        .collect();
                    agreed(members)
                }
                false => self.eval(scope, before),
            },
            Expr::Any(values) if self.demonic(scope) => {
                let values = values.iter().map(|value| self.eval(scope, value)).collect();
                agreed(values)
            }
            Expr::Nth(values, index) if self.demonic(scope) => match self.eval(scope, values) {
                Val::Members(mut members) => {
                    let length = members.len() as i64;
                    match index.map(|index| if index < 0 { index + length } else { index }) {
                        Some(index) if (0..length).contains(&index) => {
                            members.swap_remove(index as usize)
                        }
                        _ => Val::Unknown,
                    }
                }
                // a list's members are all one class
                Val::Many(each, _) => *each,
                Val::Mapping(_, value, _) => *value,
                _ => Val::Unknown,
            },
            // `for name, path in found.items()`: each pair a dict's items give, at every level
            Expr::Nth(values, Some(index)) if matches!(values.as_ref(), Expr::Each(_)) => {
                match self.eval(scope, values) {
                    Val::Members(mut members) if (0..members.len() as i64).contains(index) => {
                        members.swap_remove(*index as usize)
                    }
                    _ => Val::Unknown,
                }
            }
            Expr::Mapping(key, value, class) => {
                let key = instance(self.eval(scope, key));
                let value = instance(self.eval(scope, value));
                let class = match instance(self.eval(scope, class)) {
                    Val::ExtInstance(class) => Some(class),
                    _ => None,
                };
                Val::Mapping(Box::new(key), Box::new(value), class)
            }
            Expr::Members(_)
            | Expr::Nth(..)
            | Expr::Tuple(_)
            | Expr::Sliced(_)
            | Expr::Any(_)
            | Expr::Unknown => Val::Unknown,
        };

        self.depth -= 1;
        value
    }

    /// what a method of a builtin container gives of what's in it: `d.get(key)` is one of
    /// d's values, `d.items()` its pairs, and at `demonic`, `xs.pop()` is one of xs
    fn member_of(&mut self, scope: FnRef, callee: &Expr) -> Option<Val> {
        let Expr::Attr(base, method) = callee else {
            return None;
        };
        let demonic = self.demonic(scope);

        match (self.eval(scope, base), method.as_str()) {
            (Val::Many(each, Some(_)), "pop") if demonic => Some(*each),
            (many @ Val::Many(_, Some(_)), "copy") if demonic => Some(many),
            (Val::Mapping(_, value, _), "get" | "pop" | "setdefault") => Some(*value),
            (Val::Mapping(key, ..), "keys") => Some(Val::Many(key, None)),
            (Val::Mapping(_, value, _), "values") => Some(Val::Many(value, None)),
            (Val::Mapping(key, value, _), "items") => {
                Some(Val::Many(Box::new(Val::Members(vec![*key, *value])), None))
            }
            (mapping @ Val::Mapping(..), "copy") => Some(mapping),
            _ => None,
        }
    }

    /// what calling something gives back
    fn result(&mut self, callee: Val, demonic: bool) -> Val {
        match callee {
            Val::Class(class) => Val::Instance(class),

            Val::Func(function) => {
                let module = self.module(function.module);
                let callee = &module.funcs[function.index as usize];
                let outside = FnRef {
                    module: function.module,
                    index: callee.parent.unwrap_or(0),
                };

                match (&callee.returns, callee.class) {
                    (Some(Expr::Name(name)), Some(class)) if name == "Self" => {
                        Val::Instance(ClassRef {
                            module: function.module,
                            index: class,
                        })
                    }
                    (Some(returns), _) => instance(self.eval(outside, returns)),
                    (None, _) => Val::Unknown,
                }
            }

            Val::Ext(name) => match self.world.know.returns_at(&name, demonic) {
                Some(class) => written(class),
                None => Val::ExtInstance(name),
            },

            _ => Val::Unknown,
        }
    }

    fn attr(&mut self, base: Val, name: &str, demonic: bool) -> Val {
        // a builtin container's methods are its class's
        let base = match base {
            Val::Many(_, Some(class)) | Val::Mapping(_, _, Some(class)) => Val::ExtInstance(class),
            // a builtin dict, as installed code's annotation says one is
            Val::Mapping(..) if demonic => Val::ExtInstance("dict".into()),
            Val::Members(_) => Val::ExtInstance("tuple".into()),
            base => base,
        };

        match base {
            Val::Module(module) => self.member(module, name),

            Val::Class(class) | Val::Instance(class) => match self.find(class, name) {
                Found::Method(method) => {
                    let module = self.module(method.module);
                    let property = module.funcs[method.index as usize].kind == FnKind::Property;

                    // reading a property gives what calling it would
                    if property && matches!(base, Val::Instance(_)) {
                        self.result(Val::Func(method), demonic)
                    } else {
                        Val::Func(method)
                    }
                }
                Found::Attr(scope, bind) => self.bound(scope, &bind),
                Found::Ext(class) => Val::Ext(format!("{class}.{name}")),
                Found::Nothing => Val::Unknown,
            },

            Val::Ext(base) | Val::ExtInstance(base) => {
                let name = format!("{base}.{name}");

                match self.world.know.attribute_at(&name, demonic) {
                    Some(class) => written(class),
                    None => Val::Ext(name),
                }
            }

            // what the classes it inherits from have under the name, not the class itself
            Val::Super(class) => {
                let found = &self.module(class.module).classes[class.index as usize];
                let scope = FnRef {
                    module: class.module,
                    index: found.scope,
                };

                for base in found.bases.clone() {
                    match self.eval(scope, &base) {
                        Val::Class(base) => match self.find(base, name) {
                            Found::Method(method) => return Val::Func(method),
                            Found::Ext(class) => return Val::Ext(format!("{class}.{name}")),
                            Found::Attr(..) | Found::Nothing => {}
                        },
                        Val::Ext(base) => return Val::Ext(format!("{base}.{name}")),
                        _ => {}
                    }
                }
                Val::Unknown
            }

            Val::Func(_) | Val::Many(..) | Val::Members(_) | Val::Mapping(..) | Val::Unknown => {
                Val::Unknown
            }
        }
    }

    /// a module's attribute: one of its names, or a submodule
    fn member(&mut self, module: u32, name: &str) -> Val {
        let found = self.module(module);
        let dotted = format!("{}.{name}", found.name);

        let here = found.funcs[0].locals.contains_key(name);
        let know = &self.world.know;

        // what we know of installed code beats what its source seems to say. knowing of
        // something inside a name speaks for the name too, unless it's a module of its own.
        // an exception class we know keeps its name wherever the source got it from:
        // `compression.zstd.ZstdError` comes from `_zstd`, and is `compression.ZstdError`
        let known = know.speaks_for(&dotted)
            || (here && (know.speaks_of(&dotted) || know.bases(&know.class(&dotted)).is_some()));

        if found.external && known {
            self.ext(dotted)
        } else if here {
            self.lookup(FnRef { module, index: 0 }, name)
        } else {
            self.module_named(&dotted, found.depth)
        }
    }

    fn module_named(&mut self, name: &str, from_depth: u8) -> Val {
        match self.world.module(name, from_depth) {
            Some(module) => Val::Module(module),
            None => Val::Ext(name.into()),
        }
    }

    fn import(&mut self, from: u32, import: &Import) -> Val {
        let depth = self.module(from).depth;
        let module = self.module_named(&import.module, depth);

        match (&import.name, module) {
            (None, module) => module,
            (Some(name), Val::Module(module)) => self.member(module, name),
            (Some(name), Val::Ext(module)) if module.is_empty() => Val::Ext(name.clone()),
            (Some(name), Val::Ext(module)) => self.ext(format!("{module}.{name}")),
            _ => Val::Unknown,
        }
    }

    /// something installed by name, or what the knowledge says it is: `from sys import stdin`
    fn ext(&self, name: String) -> Val {
        match self.world.know.attribute(&name) {
            Some(class) => Val::ExtInstance(class.into()),
            None => Val::Ext(name),
        }
    }

    /// find an attribute on a class or the classes it inherits from
    fn find(&mut self, class: ClassRef, name: &str) -> Found {
        let mut queue = VecDeque::from([class]);
        let mut seen = HashSet::new();
        let mut outside = None;

        while let Some(class) = queue.pop_front() {
            if !seen.insert(class) {
                continue;
            }

            let module = self.module(class.module);
            let found = &module.classes[class.index as usize];

            if let Some(method) = found.methods.get(name) {
                return Found::Method(FnRef {
                    module: class.module,
                    index: *method,
                });
            }
            if let Some(binds) = found.attrs.get(name) {
                let (scope, bind) = binds
                    .iter()
                    .find(|(_, bind)| !matches!(bind, Bind::Opaque | Bind::Unpacked(_)))
                    .unwrap_or(&binds[0]);
                return Found::Attr(
                    FnRef {
                        module: class.module,
                        index: *scope,
                    },
                    bind.clone(),
                );
            }

            for base in &found.bases {
                match self.eval(
                    FnRef {
                        module: class.module,
                        index: found.scope,
                    },
                    base,
                ) {
                    Val::Class(base) => queue.push_back(base),
                    Val::Ext(base) if !PLAIN.contains(&base.rsplit('.').next().unwrap_or("")) => {
                        outside.get_or_insert(base);
                    }
                    _ => {}
                }
            }
        }

        outside.map_or(Found::Nothing, Found::Ext)
    }

    /// a method and every override of it in the project's subclasses
    fn overrides(&self, class: ClassRef, method: FnRef, name: &str) -> Vec<FnRef> {
        let mut targets = vec![method];
        let mut queue: VecDeque<ClassRef> = self
            .subclasses
            .get(&class)
            .into_iter()
            .flatten()
            .copied()
            .collect();
        let mut seen = HashSet::new();

        while let Some(class) = queue.pop_front() {
            if !seen.insert(class) {
                continue;
            }

            if let Some(index) = self.world.modules[class.module as usize].classes
                [class.index as usize]
                .methods
                .get(name)
            {
                targets.push(FnRef {
                    module: class.module,
                    index: *index,
                });
            }
            queue.extend(self.subclasses.get(&class).into_iter().flatten());
        }

        targets
    }

    /// whether a class is a protocol: what's typed as one may be anything that fits
    fn protocol(&self, class: ClassRef) -> bool {
        self.module(class.module).classes[class.index as usize]
            .bases
            .iter()
            .any(|base| base.last() == Some("Protocol"))
    }

    /// the protocol a method is one of, if it's one
    pub fn asked(&self, method: FnRef) -> Option<ClassRef> {
        let index = self.module(method.module).funcs[method.index as usize].class?;
        let class = ClassRef {
            module: method.module,
            index,
        };
        self.protocol(class).then_some(class)
    }

    /// what a protocol's method says in its docstring that whatever fits it may raise. a
    /// caller has to mind that much, whatever the project's own classes that fit do
    fn contract(&mut self, method: FnRef) -> Vec<(String, Kind)> {
        if self.asked(method).is_none() {
            return Vec::new();
        }

        let declared = self.module(method.module).funcs[method.index as usize]
            .declared
            .clone();
        declared
            .into_iter()
            .filter_map(|name| self.class_name(method, &Expr::Name(name)))
            .map(|class| (class, Kind::Condition))
            .collect()
    }

    /// the project's classes that fit a protocol: they have all of its methods
    fn implementers(&mut self, protocol: ClassRef) -> Vec<ClassRef> {
        if let Some(known) = self.implementers.get(&protocol) {
            return known.clone();
        }

        let module = self.module(protocol.module);
        let class = &module.classes[protocol.index as usize];
        let methods: Vec<&String> = class
            .methods
            .keys()
            .filter(|name| !name.starts_with("__") || *name == "__call__")
            .collect();

        let mut implementers = Vec::new();
        if self.protocol(protocol) && !methods.is_empty() {
            for module in 0..self.world.own as u32 {
                for index in 0..self.module(module).classes.len() as u32 {
                    let candidate = ClassRef { module, index };
                    let fits = |linker: &mut Linker, name: &&String| {
                        matches!(linker.find(candidate, name), Found::Method(_))
                    };

                    if candidate != protocol && methods.iter().all(|name| fits(self, name)) {
                        implementers.push(candidate);
                    }
                }
            }
        }

        self.implementers.insert(protocol, implementers.clone());
        implementers
    }

    /// note the project's functions handed to the project's functions and classes, by the
    /// parameter they're handed to, so a call of that parameter, or of an attribute it's kept
    /// in, can be followed into them
    fn hand(&mut self, scope: FnRef, nodes: &[Node]) {
        for node in nodes {
            match node {
                Node::Call {
                    callee,
                    callbacks,
                    implicit: false,
                    ..
                } if !callbacks.is_empty() => {
                    let Some((function, offset)) = self.receiver(scope, callee) else {
                        continue;
                    };
                    for (slot, callback) in callbacks {
                        if let Some(parameter) = self.parameter(function, offset, slot)
                            && let Val::Func(handed) = self.eval(scope, callback)
                            && self.own(handed)
                        {
                            self.handed
                                .entry((function, parameter))
                                .or_default()
                                .insert(handed);
                        }
                    }
                }
                Node::Try {
                    body,
                    handlers,
                    orelse,
                    finally,
                } => {
                    self.hand(scope, body);
                    for handler in handlers {
                        self.hand(scope, &handler.body);
                    }
                    self.hand(scope, orelse);
                    self.hand(scope, finally);
                }
                Node::Suppress { body, .. } | Node::With { body, .. } => self.hand(scope, body),
                _ => {}
            }
        }
    }

    /// the function of the project's a call runs, and how many of its parameters are filled
    /// before the arguments: one for `self` in `Store(x)`, `store.open(x)` or
    /// `super().__init__(x)`, none in `Store.__init__(self, x)`
    fn receiver(&mut self, scope: FnRef, callee: &Expr) -> Option<(FnRef, usize)> {
        let (function, bound) = match self.eval(scope, callee) {
            Val::Func(function) => {
                let bound = match callee {
                    Expr::Attr(base, _) => {
                        !matches!(self.eval(scope, base), Val::Class(_) | Val::Module(_))
                    }
                    _ => false,
                };
                (function, bound)
            }
            Val::Class(class) => match self.find(class, "__init__") {
                Found::Method(function) => (function, true),
                _ => return None,
            },
            _ => return None,
        };
        if !self.own(function) {
            return None;
        }

        let definition =
            &self.world.modules[function.module as usize].funcs[function.index as usize];
        let offset = match (definition.class, definition.kind) {
            (None, _) | (_, FnKind::Static) => 0,
            (_, FnKind::ClassMethod) => 1,
            _ => usize::from(bound),
        };
        Some((function, offset))
    }

    /// the parameter an argument is for, if it's one that's never bound to anything else
    fn parameter(&self, function: FnRef, offset: usize, slot: &Slot) -> Option<String> {
        let definition =
            &self.world.modules[function.module as usize].funcs[function.index as usize];
        let name = match slot {
            Slot::At(at) if at + offset < definition.positional => &definition.params[at + offset],
            Slot::Keyword(name) => definition.params.iter().skip(offset).find(|p| *p == name)?,
            Slot::At(_) | Slot::Unknown => return None,
        };
        untouched(definition, name).then(|| name.clone())
    }

    /// the functions of the project's that may be what a call of a parameter, or of an
    /// attribute that only ever keeps one, calls: the ones the project hands to it
    fn handed_to(&mut self, scope: FnRef, callee: &Expr) -> Vec<FnRef> {
        let kept = match callee {
            // the parameter may be an enclosing function's
            Expr::Name(name) => {
                let module = self.module(scope.module);
                let mut index = Some(scope.index);
                let mut found = None;
                while let Some(current) = index {
                    let function = &module.funcs[current as usize];
                    if function.locals.contains_key(name) {
                        found = untouched(function, name).then(|| {
                            let function = FnRef {
                                module: scope.module,
                                index: current,
                            };
                            (function, name.clone())
                        });
                        break;
                    }
                    index = function.parent;
                }
                found
            }
            Expr::Attr(base, name) => match self.eval(scope, base) {
                Val::Instance(class) => self.keeps(class, name),
                _ => None,
            },
            _ => None,
        };

        kept.and_then(|kept| self.handed.get(&kept))
            .map(|handed| handed.iter().copied().collect())
            .unwrap_or_default()
    }

    /// the parameter an attribute keeps, if it's bound nowhere but to that parameter, as
    /// `self._connect = connect` in `__init__`. a declaration in the class body binds nothing.
    /// one a subclass binds too isn't only that parameter
    fn keeps(&mut self, class: ClassRef, name: &str) -> Option<(FnRef, String)> {
        let mut queue = VecDeque::from([class]);
        let mut seen = HashSet::new();

        while let Some(class) = queue.pop_front() {
            if !seen.insert(class) {
                continue;
            }

            let module = self.module(class.module);
            let found = &module.classes[class.index as usize];
            if found.methods.contains_key(name) {
                return None;
            }

            if let Some(binds) = found.attrs.get(name) {
                let mut values = binds
                    .iter()
                    .filter(|(_, bind)| !matches!(bind, Bind::Annot(_)));
                let (Some((scope, Bind::Value(Expr::Name(parameter)))), None) =
                    (values.next(), values.next())
                else {
                    return None;
                };

                let function = FnRef {
                    module: class.module,
                    index: *scope,
                };
                let definition = &module.funcs[function.index as usize];
                return (untouched(definition, parameter) && !self.bound_below(class, name))
                    .then(|| (function, parameter.clone()));
            }

            let scope = FnRef {
                module: class.module,
                index: found.scope,
            };
            for base in &found.bases {
                if let Val::Class(base) = self.eval(scope, base) {
                    queue.push_back(base);
                }
            }
        }

        None
    }

    /// whether a subclass of the project's binds an attribute of its own under the name
    fn bound_below(&self, class: ClassRef, name: &str) -> bool {
        let mut queue: VecDeque<ClassRef> = self
            .subclasses
            .get(&class)
            .into_iter()
            .flatten()
            .copied()
            .collect();
        let mut seen = HashSet::new();

        while let Some(class) = queue.pop_front() {
            if !seen.insert(class) {
                continue;
            }
            let found = &self.world.modules[class.module as usize].classes[class.index as usize];
            if found.attrs.contains_key(name) || found.methods.contains_key(name) {
                return true;
            }
            queue.extend(self.subclasses.get(&class).into_iter().flatten());
        }

        false
    }

    /// whether a function calls one of its own parameters, so runs the functions it's handed
    fn invokes(&mut self, function: FnRef) -> bool {
        fn calls(nodes: &[Node], parameters: &dyn Fn(&str) -> bool) -> bool {
            nodes.iter().any(|node| match node {
                Node::Call {
                    callee: Expr::Name(name),
                    ..
                } => parameters(name),
                Node::Try {
                    body,
                    handlers,
                    orelse,
                    finally,
                } => {
                    let handled = handlers
                        .iter()
                        .any(|handler| calls(&handler.body, parameters));
                    handled
                        || calls(body, parameters)
                        || calls(orelse, parameters)
                        || calls(finally, parameters)
                }
                Node::Suppress { body, .. } | Node::With { body, .. } => calls(body, parameters),
                _ => false,
            })
        }

        if let Some(known) = self.invokes.get(&function) {
            return *known;
        }

        let module = self.module(function.module);
        let definition = &module.funcs[function.index as usize];

        // a parameter is a local that's only ever opaque or annotated
        let parameter = |name: &str| {
            let binds = definition.locals.get(name);
            binds.is_some_and(|binds| {
                binds
                    .iter()
                    .all(|bind| matches!(bind, Bind::Opaque | Bind::Unpacked(_) | Bind::Annot(_)))
            })
        };

        let invokes = calls(&definition.body, &parameter);
        self.invokes.insert(function, invokes);
        invokes
    }

    // exception classes

    /// the name of the exception class an expression is, noting what it inherits from
    fn class_name(&mut self, scope: FnRef, expression: &Expr) -> Option<String> {
        match self.eval(scope, expression) {
            Val::Class(class) | Val::Instance(class) => Some(self.register(class)),
            Val::Ext(name) | Val::ExtInstance(name) => Some(self.world.know.class(&name)),

            // unplaceable, but a capitalised name in a raise or an except is a class all the same
            _ => {
                let name = expression
                    .last()
                    .filter(|name| name.starts_with(char::is_uppercase))?;
                let module = self.module(scope.module);

                // in installed code it's most likely the package's own
                let root = module.name.split('.').next().unwrap_or("");
                Some(if module.external {
                    format!("{root}.{name}")
                } else {
                    name.into()
                })
            }
        }
    }

    fn register(&mut self, class: ClassRef) -> String {
        let module = self.module(class.module);
        let found = &module.classes[class.index as usize];
        let name = self
            .world
            .know
            .class(&format!("{}.{}", module.name, found.name));

        if !self.bases.contains_key(&name) {
            self.bases.insert(name.clone(), Vec::new());

            let scope = FnRef {
                module: class.module,
                index: found.scope,
            };
            let bases = found
                .bases
                .iter()
                .filter_map(|base| self.class_name(scope, base))
                .collect();
            self.bases.insert(name.clone(), bases);
        }

        name
    }

    /// whether a class is, or inherits from, another
    ///
    /// an ancestor written without its package, as docstrings and comments do, matches any package's
    pub fn is_a(&self, class: &str, ancestor: &str) -> bool {
        let mut queue = VecDeque::from([class]);
        let mut seen = HashSet::new();

        while let Some(class) = queue.pop_front() {
            if class == ancestor
                || (!ancestor.contains('.') && class.rsplit('.').next() == Some(ancestor))
            {
                return true;
            }
            if !seen.insert(class) {
                continue;
            }

            let bases = self
                .bases
                .get(class)
                .map(Vec::as_slice)
                .or_else(|| self.world.know.bases(class));
            queue.extend(bases.into_iter().flatten().map(String::as_str));
        }

        // everything we report inherits from these two, whatever else we know of it
        matches!(ancestor, "Exception" | "BaseException")
    }

    /// the classes an isinstance check names, or None if any of them can't be told
    fn catches(&mut self, scope: FnRef, classes: &[Expr]) -> Option<Vec<String>> {
        let mut names = Vec::new();

        for class in classes {
            match self.tuple(scope, class) {
                Some((within, members)) => names.extend(self.catches(within, &members)?),
                None => names.push(self.class_name(scope, class)?),
            }
        }

        Some(names)
    }

    /// the classes an except clause or a suppress() names, as far as they can be told
    ///
    /// one that can't be told is left out, so it catches nothing: a handler that might
    /// catch something is no reason to say nothing gets out
    fn caught(&mut self, scope: FnRef, classes: &[Expr]) -> Vec<String> {
        let mut names = Vec::new();

        for class in classes {
            match self.tuple(scope, class) {
                Some((within, members)) => names.extend(self.caught(within, &members)),
                None => names.extend(self.class_name(scope, class)),
            }
        }

        names
    }

    /// the members of a tuple of classes, and the scope they're written in. the tuple may
    /// be written out, kept in a variable (`ERRORS = (A, B)`) or imported from where it's kept
    fn tuple(&mut self, scope: FnRef, expression: &Expr) -> Option<(FnRef, Vec<Expr>)> {
        match expression {
            Expr::Tuple(members) => Some((scope, members.clone())),

            // `(A, *MORE)` holds what MORE holds
            Expr::Each(inner) => self.tuple(scope, inner),

            Expr::Name(name) => {
                let module = self.module(scope.module);
                let mut index = Some(scope.index);

                while let Some(current) = index {
                    let function = &module.funcs[current as usize];

                    if let Some(binds) = function.locals.get(name) {
                        let written = binds.iter().find_map(|bind| match bind {
                            Bind::Value(Expr::Tuple(members)) => Some(members.clone()),
                            _ => None,
                        });
                        if let Some(members) = written {
                            let within = FnRef {
                                module: scope.module,
                                index: current,
                            };
                            return Some((within, members));
                        }

                        let import = binds.iter().find_map(|bind| match bind {
                            Bind::Import(Import {
                                module,
                                name: Some(name),
                            }) => Some((module.clone(), name.clone())),
                            _ => None,
                        })?;

                        return self.kept(module.depth, &import.0, &import.1, 0);
                    }
                    index = function.parent;
                }

                None
            }

            _ => None,
        }
    }

    /// a tuple kept at the top of another module of the project, through re-exports
    fn kept(
        &mut self,
        depth: u8,
        module: &str,
        name: &str,
        hops: u8,
    ) -> Option<(FnRef, Vec<Expr>)> {
        let found = self.world.module(module, depth)?;
        let scope = FnRef {
            module: found,
            index: 0,
        };

        match self.tuple(scope, &Expr::Name(name.into())) {
            Some(tuple) => Some(tuple),
            None if hops < 4 => {
                let module = self.module(found);
                let binds = module.funcs[0].locals.get(name)?;
                let (next, name) = binds.iter().find_map(|bind| match bind {
                    Bind::Import(Import {
                        module,
                        name: Some(name),
                    }) => Some((module.clone(), name.clone())),
                    _ => None,
                })?;

                self.kept(depth, &next, &name, hops + 1)
            }
            None => None,
        }
    }

    /// a check with its classes named. a call is of a check only if it calls a function
    /// of the project's that's nothing but one, and it isn't followed any further
    fn test(&mut self, scope: FnRef, check: &Check, calls: bool) -> Test {
        let each = |linker: &mut Linker, checks: &[Check]| {
            checks
                .iter()
                .map(|check| linker.test(scope, check, calls))
                .collect()
        };

        match check {
            Check::Is(classes) => self.catches(scope, classes).map_or(Test::Unknown, Test::Is),
            Check::Not(check) => Test::Not(Box::new(self.test(scope, check, calls))),
            Check::All(checks) => Test::All(each(self, checks)),
            Check::Any(checks) => Test::Any(each(self, checks)),
            Check::Calls(callee) => match self.eval(scope, callee) {
                Val::Func(function) if calls && self.own(function) => {
                    let module = self.module(function.module);
                    match &module.funcs[function.index as usize].check {
                        Some(check) => self.test(function, check, false),
                        None => Test::Unknown,
                    }
                }
                _ => Test::Unknown,
            },
        }
    }

    // nodes

    fn origin(
        &mut self,
        function: FnRef,
        at: TextRange,
        statement: TextRange,
        what: String,
    ) -> u32 {
        if !self.own(function) {
            return ELSEWHERE;
        }

        // a handler round a `@contextmanager` function's yield is linked again for each
        // `with` that enters it, and it's still the one place
        let same =
            |origin: &Origin| origin.at == at && origin.function == function && origin.what == what;
        if let Some(known) = self.origins.iter().position(same) {
            return known as u32;
        }

        self.origins.push(Origin {
            function,
            at,
            statement,
            what,
            hint: None,
            since: BTreeMap::new(),
        });
        self.origins.len() as u32 - 1
    }

    fn nodes(&mut self, scope: FnRef, nodes: &[Node]) -> Vec<Linked> {
        let mut linked = Vec::new();

        for node in nodes {
            match node {
                Node::Call {
                    callee,
                    args,
                    at,
                    statement,
                    implicit,
                    callbacks,
                } => {
                    let demonic = self.demonic(scope);
                    let entered = matches!(callee, Expr::Attr(_, method) if method == "__enter__");

                    // at `demonic`, the op of `x[key]` says what it raises, and `with` is told
                    // once, where it's entered
                    if demonic && *implicit && !entered {
                        continue;
                    }

                    self.newer.take();
                    let (mut targets, mut raises) = self.call(scope, callee, args, *implicit);
                    let hint = match demonic {
                        true => self.unseen(scope, callee, *implicit),
                        false => None,
                    };
                    if hint.is_some() {
                        raises.push((UNKNOWN.into(), Kind::Maybe));
                    }

                    if self.own(scope) && !implicit {
                        let placed = !matches!(self.eval(scope, callee), Val::Unknown)
                            || !targets.is_empty();
                        self.resolved.1 += 1;
                        self.resolved.0 += usize::from(placed);
                        if !placed {
                            self.unplaced
                                .push((scope, *at, format!("{}()", callee.render())));
                        }
                    }

                    // a function handed to a call runs inside it only if the callee calls what it's
                    // handed. one that keeps it for later, like a route table, makes it a root instead
                    let calls = match self.eval(scope, callee) {
                        Val::Func(function) => self.invokes(function),
                        Val::Ext(name) => self.world.know.calls(&name),
                        _ => false,
                    };
                    // one handed to a parameter of the project's runs where that's called, inside
                    // whatever try is round it there
                    if calls {
                        let receiver = self.receiver(scope, callee);
                        for (slot, callback) in callbacks {
                            let followed = receiver.is_some_and(|(function, offset)| {
                                self.parameter(function, offset, slot).is_some()
                            });
                            if !followed
                                && let Val::Func(function) = self.eval(scope, callback)
                                && self.own(function)
                            {
                                targets.push(function);
                            }
                        }
                    }

                    // entering and leaving a manager that's known, and does nothing we can see
                    // as it's entered or left, isn't a call we can't see into
                    let entered = *implicit
                        && matches!(callee, Expr::Attr(base, _)
                            if !matches!(self.eval(scope, base), Val::Unknown));
                    if self.own(scope) && targets.is_empty() && raises.is_empty() && !entered {
                        self.silent.push((scope, *at, *statement));
                    }

                    if !targets.is_empty() || !raises.is_empty() {
                        let what = match (implicit, callee) {
                            (true, Expr::Attr(base, method)) if method == "__getitem__" => {
                                format!("{}[…]", base.render())
                            }
                            (true, Expr::Attr(base, _)) => format!("with {}", base.render()),
                            _ => format!("{}()", callee.render()),
                        };

                        let origin = self.origin(scope, *at, *statement, what);
                        let newer = self.newer.take();
                        if let Some(origin) = self.origins.get_mut(origin as usize) {
                            origin.hint = hint;
                            origin.since.extend(newer.into_iter().filter(|(class, _)| {
                                raises.iter().any(|(raised, _)| raised == class)
                            }));
                        }

                        let function = match callee {
                            Expr::Name(_) => true,
                            Expr::Attr(base, _) => !matches!(
                                self.eval(scope, base),
                                Val::Instance(_)
                                    | Val::ExtInstance(_)
                                    | Val::Unknown
                                    | Val::Many(_, Some(_))
                                    | Val::Members(_)
                                    | Val::Mapping(..)
                            ),
                            _ => false,
                        };
                        if self.own(scope) && args.constants && function {
                            self.constants.insert(origin);
                        }

                        linked.push(Linked::Call {
                            targets,
                            raises,
                            origin,
                        });
                    }
                }

                Node::Access {
                    expr,
                    at,
                    statement,
                } => {
                    let targets = self.access(scope, expr);

                    if !targets.is_empty() {
                        let origin = self.origin(scope, *at, *statement, expr.render());
                        linked.push(Linked::Call {
                            targets,
                            raises: Vec::new(),
                            origin,
                        });
                    }
                }

                Node::Raise {
                    what: Raised::Again,
                    ..
                } => linked.push(Linked::Again(None)),

                Node::Raise {
                    what: Raised::Only(check),
                    ..
                } => {
                    let test = self.test(scope, check, true);
                    linked.push(Linked::Again(Some(test)));
                }

                Node::Raise {
                    what: Raised::Class(class),
                    at,
                    statement,
                } => {
                    let Some(class) = self.class_name(scope, class) else {
                        continue;
                    };

                    // `raise core.ex` of something installed we can't see into raises whatever
                    // `ex` holds, not a class called `ex`. lowercase classes we know of, like
                    // struct.error, are classes all the same
                    let last = class.rsplit('.').next().unwrap_or(&class);
                    if !last.starts_with(char::is_uppercase)
                        && !self.bases.contains_key(&class)
                        && self.world.know.bases(&class).is_none()
                    {
                        continue;
                    }

                    let kind = if self.own(scope) {
                        kind_of_own(&class)
                    } else {
                        kind_of_read(&class)
                    };

                    if let Some(kind) = kind {
                        let origin = self.origin(scope, *at, *statement, "raise".into());
                        linked.push(Linked::Raise {
                            class,
                            kind,
                            origin,
                        });
                    }
                }

                Node::Try {
                    body,
                    handlers,
                    orelse,
                    finally,
                } => {
                    let handlers = handlers.iter().map(|Handler { classes, body }| Catch {
                        classes: classes.as_ref().map(|classes| self.caught(scope, classes)),
                        body: self.nodes(scope, body),
                    });
                    let handlers = handlers.collect();

                    linked.push(Linked::Try {
                        body: self.nodes(scope, body),
                        handlers,
                        orelse: self.nodes(scope, orelse),
                        finally: self.nodes(scope, finally),
                    });
                }

                Node::Suppress { classes, body } => linked.push(Linked::Suppress {
                    classes: Some(self.caught(scope, classes)),
                    body: self.nodes(scope, body),
                }),

                Node::Op {
                    operand,
                    methods,
                    raises,
                    checked,
                    unpacks,
                    index,
                    what,
                    at,
                    statement,
                } => {
                    if !self.demonic(scope) {
                        continue;
                    }

                    let length = Length {
                        unpacks: *unpacks,
                        index: *index,
                    };
                    let (targets, raises) =
                        self.op(scope, operand, methods, raises, checked, length);
                    if !targets.is_empty() || !raises.is_empty() {
                        let origin = self.origin(scope, *at, *statement, what.clone());
                        linked.push(Linked::Call {
                            targets,
                            raises,
                            origin,
                        });
                    }
                }

                Node::With { manager, body } => {
                    let mut inside = self.nodes(scope, body);

                    for around in self.manager(scope, manager) {
                        inside = vec![around.round(inside)];
                    }
                    linked.extend(inside);
                }

                Node::Yield => {}

                Node::Import {
                    import,
                    at,
                    statement,
                } => {
                    let (targets, raises) = self.lazy(scope, import);
                    let what = format!("the lazy import of {}", import.module);
                    let origin = self.origin(scope, *at, *statement, what);

                    linked.push(Linked::Call {
                        targets,
                        raises,
                        origin,
                    });
                }
            }
        }

        linked
    }

    /// what a `@contextmanager` function has round its `yield`, innermost first, as tries
    /// and suppresses with nothing in them yet. empty if what's called isn't one we can
    /// read, or it yields in more than one place
    fn manager(&mut self, scope: FnRef, callee: &Expr) -> Vec<Round> {
        /// the tries and suppresses on the way down to the only yield, outermost first
        fn down<'a>(nodes: &'a [Node], path: &mut Vec<&'a Node>, found: &mut Vec<Vec<&'a Node>>) {
            for node in nodes {
                match node {
                    Node::Yield => found.push(path.clone()),
                    Node::Try {
                        body,
                        handlers,
                        orelse,
                        finally,
                    } => {
                        path.push(node);
                        down(body, path, found);
                        path.pop();

                        // a yield in a handler, an else or a finally isn't under this try
                        for handler in handlers {
                            down(&handler.body, path, found);
                        }
                        down(orelse, path, found);
                        down(finally, path, found);
                    }
                    Node::Suppress { body, .. } => {
                        path.push(node);
                        down(body, path, found);
                        path.pop();
                    }
                    Node::With { body, .. } => down(body, path, found),
                    _ => {}
                }
            }
        }

        let (targets, _) = self.call(scope, callee, &crate::ir::Args::default(), false);
        let [function] = targets[..] else {
            return Vec::new();
        };

        let module = self.world.modules[function.module as usize].clone();
        let definition = &module.funcs[function.index as usize];
        if !definition.manages {
            return Vec::new();
        }

        let mut found = Vec::new();
        down(&definition.body, &mut Vec::new(), &mut found);
        let [path] = &found[..] else {
            return Vec::new();
        };

        let mut rounds = Vec::new();
        for node in path.iter().rev() {
            match node {
                Node::Try { handlers, .. } => {
                    let handlers = handlers.iter().map(|Handler { classes, body }| Catch {
                        classes: classes
                            .as_ref()
                            .map(|classes| self.caught(function, classes)),
                        body: self.nodes(function, body),
                    });
                    rounds.push(Round::Try(handlers.collect()));
                }
                Node::Suppress { classes, .. } => {
                    rounds.push(Round::Suppress(self.caught(function, classes)))
                }
                _ => {}
            }
        }

        rounds
    }

    /// the functions a call runs, and what it raises if it leaves the code we can read
    fn call(
        &mut self,
        scope: FnRef,
        callee: &Expr,
        args: &crate::ir::Args,
        implicit: bool,
    ) -> (Vec<FnRef>, Vec<(String, Kind)>) {
        let mut targets = Vec::new();
        let mut raises = Vec::new();

        let mut args = args.clone();
        args.memory = args.first.as_ref().is_some_and(|first| {
            matches!(self.eval(scope, first), Val::ExtInstance(class) if MEMORY.contains(&class.as_str()))
        });
        args.python = Some(self.world.config.python.unwrap_or(OLDEST_PYTHON));
        args.newest = self.world.config.newest;
        // `b64encode(data).decode()` decodes nothing but ASCII
        if let Some(encoder) = &args.ascii
            && let Some(name) = self.named(scope, encoder)
            && ASCII.contains(&name.as_str())
        {
            args.checked.push("UnicodeDecodeError".into());
        }
        let args = &args;

        let own = self.own(scope);
        let demonic = self.demonic(scope);
        let known = |linker: &Linker, name: &str| -> Option<Vec<(String, Kind)>> {
            let mut raises: Vec<(String, Kind)> = Vec::new();

            for raise in linker
                .world
                .know
                .raises_at(name, demonic)?
                .iter()
                .filter(|raise| raise.applies(args) && !args.checked.contains(&raise.class))
                .filter(|raise| !(demonic && args.guarded.contains(&raise.class)))
            {
                // an entry may say a generic class is the world's fault, as int()'s ValueError is
                // when the project parses its input. inside installed code that's not ours to say
                let kind = match kind_of(&raise.class) {
                    Some(Kind::Condition) | None => raise.kind(),
                    usual if !own => usual,
                    _ => raise.kind(),
                };

                // a class may be listed twice with different guards, and the first that applies wins
                if let Some(kind) = kind
                    && !raises.iter().any(|(class, _)| *class == raise.class)
                {
                    for guard in &raise.guards {
                        if let Guard::Since(major, minor) = guard
                            && args.python.is_some_and(|oldest| oldest < (*major, *minor))
                        {
                            let newer = (raise.class.clone(), (*major, *minor));
                            linker.newer.borrow_mut().push(newer);
                        }
                    }
                    raises.push((raise.class.clone(), kind));
                }
            }

            Some(raises)
        };

        match self.eval(scope, callee) {
            // installed code we know better than its source
            Val::Func(function)
                if self
                    .known_as(function)
                    .is_some_and(|name| known(self, &name).is_some()) =>
            {
                raises = self
                    .known_as(function)
                    .and_then(|name| known(self, &name))
                    .unwrap_or_default();
            }

            Val::Func(function) => match callee {
                // a method called on an instance may be any subclass's override of it, and
                // one called on a protocol is whichever class happens to fit
                Expr::Attr(base, name) => match self.eval(scope, base) {
                    Val::Instance(class) => {
                        targets = self.overrides(class, function, name);

                        for implementer in self.implementers(class) {
                            if let Found::Method(method) = self.find(implementer, name) {
                                targets.extend(self.overrides(implementer, method, name));
                            }
                        }
                        raises = self.contract(function);
                    }
                    _ => targets.push(function),
                },
                _ => targets.push(function),
            },

            Val::Class(class) => {
                for method in ["__new__", "__init__", "__post_init__"] {
                    match self.find(class, method) {
                        Found::Method(function) => targets.push(function),
                        Found::Ext(base) if method == "__init__" => {
                            raises = known(self, &base).unwrap_or_default()
                        }
                        _ => {}
                    }
                }
            }

            Val::Instance(class) => {
                if let Found::Method(function) = self.find(class, "__call__") {
                    targets.push(function);
                    raises = self.contract(function);

                    // a protocol that's called is whichever class fits, or a function the
                    // project hands in under it
                    if self.asked(function).is_some() {
                        for implementer in self.implementers(class) {
                            if let Found::Method(method) = self.find(implementer, "__call__") {
                                targets.extend(self.overrides(implementer, method, "__call__"));
                            }
                        }
                        targets.extend(self.handed_to(scope, callee));
                    }
                }
            }

            Val::Ext(name) | Val::ExtInstance(name) => match known(self, &name) {
                Some(known) => raises = known,
                None if !implicit => {
                    // nothing known of the full name, but the method's name may be telling
                    if let Some(method) = callee
                        .last()
                        .and_then(|method| self.world.know.duck(method))
                        && name.contains('.')
                    {
                        raises = known(self, method).unwrap_or_default();
                    }
                }
                None => {}
            },

            Val::Unknown if !implicit => {
                targets = self.handed_to(scope, callee);
                if let Expr::Attr(_, method) = callee
                    && targets.is_empty()
                {
                    (targets, raises) = self.duck(scope, method, &known);
                }
            }

            _ => {}
        }

        (targets, raises)
    }

    /// what `demonic` can't see of a call, and so what would let it: None if it sees all
    /// there is to it
    fn unseen(&mut self, scope: FnRef, callee: &Expr, implicit: bool) -> Option<String> {
        let say = |name: &str| format!("can't tell what {name} raises: say it in a .pyras file");

        // `with manager():` of a function of the project's, or one the knowledge knows, is
        // seen into where it's called
        if implicit
            && let Expr::Attr(manager, _) = callee
            && let Expr::Call(function) = manager.as_ref()
            && let Val::Func(_) = self.eval(scope, function)
        {
            return None;
        }

        match self.eval(scope, callee) {
            Val::Class(class) | Val::Instance(class) => {
                let method = match self.eval(scope, callee) {
                    Val::Class(_) => "__init__",
                    _ => "__call__",
                };
                match self.find(class, method) {
                    Found::Ext(base) if !self.seen(&base) => Some(say(&base)),
                    Found::Method(function) => self.unsaid(function),
                    _ => None,
                }
            }
            // a method called on what's typed as a protocol
            Val::Func(function) => match callee {
                Expr::Attr(base, _) if matches!(self.eval(scope, base), Val::Instance(_)) => {
                    self.unsaid(function)
                }
                _ => None,
            },
            Val::Ext(name) | Val::ExtInstance(name) if !self.seen(&name) => Some(say(&name)),
            Val::Unknown => Some(match callee {
                Expr::Attr(base, method) => match (base.as_ref(), self.eval(scope, base)) {
                    (Expr::Call(function), Val::Unknown) => format!(
                        "can't tell what {}() returns: annotate its return",
                        function.render()
                    ),
                    (base, Val::Unknown) => {
                        format!("can't tell what {} is: annotate it", base.render())
                    }
                    // one that only ever keeps what its class was made with
                    (_, Val::Instance(class))
                        if let Some((maker, _)) = self.keeps(class, method) =>
                    {
                        let maker = &self.module(maker.module).funcs[maker.index as usize];
                        let made = maker.qualname.trim_end_matches(".__init__");
                        passed(&callee.render(), made)
                    }
                    // an attribute of one of the project's own classes: no file would say it
                    (_, Val::Instance(_)) => {
                        format!("can't tell what {} is: annotate it", callee.render())
                    }
                    (base, _) => say(&format!("{}.{method}", base.render())),
                },
                Expr::Name(name) => {
                    let handed = self.module(scope.module).funcs[scope.index as usize]
                        .locals
                        .get(name)
                        .is_some_and(|binds| {
                            binds
                                .iter()
                                .all(|bind| matches!(bind, Bind::Opaque | Bind::Annot(_)))
                        });
                    let within = &self.module(scope.module).funcs[scope.index as usize].qualname;
                    match handed {
                        true => passed(name, within),
                        false => format!("can't tell what {name} is: annotate it"),
                    }
                }
                callee => format!(
                    "can't tell what {} is, so it could raise anything",
                    callee.render()
                ),
            }),
            _ => None,
        }
    }

    /// whether what something installed raises is known, or it's an exception class or one
    /// of its methods, which raise nothing worth telling
    fn seen(&self, name: &str) -> bool {
        let know = &self.world.know;
        if know.raises_at(name, true).is_some() {
            return true;
        }

        let exception = |class: &str| class == "BaseException" || know.bases(class).is_some();
        exception(name)
            || name
                .rsplit_once('.')
                .is_some_and(|(class, method)| method.starts_with("__") && exception(class))
    }

    /// what something python does raises, at `demonic`: what the operand's own method does,
    /// if it's the project's, or what the knowledge says the method of its class does, or
    /// else what the op raises of itself. less what the checks around it rule out
    fn op(
        &mut self,
        scope: FnRef,
        operand: &Expr,
        methods: &[String],
        raises: &[String],
        checked: &[String],
        length: Length,
    ) -> (Vec<FnRef>, Raises) {
        let value = self.eval(scope, operand);

        // a tuple exactly as long as the names it's unpacked into, or long enough for the
        // index written
        if let Val::Members(members) = &value {
            let members = members.len() as i64;
            let fits = length.unpacks.is_some_and(|names| names as i64 == members)
                || length
                    .index
                    .is_some_and(|index| (-members..members).contains(&index));
            if fits {
                return (Vec::new(), Vec::new());
            }
        }

        let mut class = match &value {
            Val::Ext(name) | Val::ExtInstance(name) | Val::Many(_, Some(name)) => {
                Some(name.clone())
            }
            Val::Members(_) => Some("tuple".into()),
            Val::Mapping(_, _, class) => Some(class.clone().unwrap_or_else(|| "dict".into())),
            _ => None,
        };

        if let Val::Instance(instance) = value {
            for method in methods {
                match self.find(instance, method) {
                    Found::Method(function) => {
                        return (self.overrides(instance, function, method), Vec::new());
                    }
                    Found::Ext(base) => {
                        class = Some(base);
                        break;
                    }
                    Found::Attr(..) | Found::Nothing => {}
                }
            }
        }

        let args = crate::ir::Args {
            python: Some(self.world.config.python.unwrap_or(OLDEST_PYTHON)),
            ..crate::ir::Args::default()
        };
        let known = class.and_then(|class| {
            methods.iter().find_map(|method| {
                self.world
                    .know
                    .raises_at(&format!("{class}.{method}"), true)
            })
        });

        let raised: Raises = match known {
            Some(known) => known
                .iter()
                .filter(|raise| raise.applies(&args))
                .filter_map(|raise| Some((raise.class.clone(), raise.kind()?)))
                .collect(),
            None => raises
                .iter()
                .filter_map(|class| Some((class.clone(), kind_of(class)?)))
                .collect(),
        };

        let raised = raised
            .into_iter()
            .filter(|(class, _)| !checked.contains(class))
            .collect();
        (Vec::new(), raised)
    }

    /// what a lazy import does where it happens: run the bodies of the project's modules
    /// it imports, or fail with ImportError if what it imports isn't the project's own
    ///
    /// an installed module's body isn't followed, as it isn't for an eager import, and nor
    /// are installed code's own lazy imports
    fn lazy(&mut self, scope: FnRef, import: &Import) -> (Vec<FnRef>, Raises) {
        if !self.own(scope) {
            return (Vec::new(), Vec::new());
        }

        let depth = self.module(scope.module).depth;
        let own = |linker: &mut Linker, name: &str| {
            linker
                .world
                .module(name, depth)
                .filter(|module| (*module as usize) < linker.world.own)
        };

        // `import a.b.c` runs a, a.b and a.b.c, and `from a.b import c` runs c too if it's
        // a module
        let mut names: Vec<String> = Vec::new();
        for part in import.module.split('.') {
            names.push(match names.last() {
                Some(parent) => format!("{parent}.{part}"),
                None => part.into(),
            });
        }
        let found = own(self, &import.module).is_some();
        if found && let Some(name) = &import.name {
            names.push(format!("{}.{name}", import.module));
        }

        let targets = names
            .iter()
            .filter_map(|name| own(self, name))
            .map(|module| FnRef { module, index: 0 })
            .collect();
        // the standard library is always there
        let raises = match found || self.world.know.standard(&import.module) {
            true => Vec::new(),
            false => vec![("ImportError".into(), Kind::Bug)],
        };

        (targets, raises)
    }

    /// the name the knowledge has an installed function under, if it has it at all
    ///
    /// that's its module and qualified name, or its top-level package and qualified name,
    /// since `pathlib.Path` lives in `pathlib._local` and nobody calls it that
    /// the dotted name of something installed an expression is: `base64.b64encode`, whether
    /// its source was read or not
    fn named(&mut self, scope: FnRef, expression: &Expr) -> Option<String> {
        match self.eval(scope, expression) {
            Val::Ext(name) => Some(name),
            Val::Func(function) => {
                let module = self.module(function.module);
                let qualname = &module.funcs[function.index as usize].qualname;
                module
                    .external
                    .then(|| format!("{}.{qualname}", module.name))
            }
            _ => None,
        }
    }

    fn known_as(&self, function: FnRef) -> Option<String> {
        let module = self.module(function.module);
        if !module.external {
            return None;
        }

        let qualname = &module.funcs[function.index as usize].qualname;
        let root = module.name.split('.').next().unwrap_or(&module.name);
        let names = [
            format!("{}.{qualname}", module.name),
            format!("{root}.{qualname}"),
        ];

        names
            .into_iter()
            .find(|name| self.world.know.raises(name).is_some())
    }

    /// guess a method from its name alone, when the object it's called on is anyone's guess
    ///
    /// a name the knowledge marks as telling, like `read_text`, is that method.
    /// otherwise it's every method of that name in the project, unless the name
    /// is one the builtin types have too, or too many classes share it
    fn duck(
        &mut self,
        scope: FnRef,
        method: &str,
        known: &dyn Fn(&Linker, &str) -> Option<Raises>,
    ) -> (Vec<FnRef>, Raises) {
        if let Some(name) = self.world.know.duck(method).map(String::from) {
            return (Vec::new(), known(self, &name).unwrap_or_default());
        }

        let candidates = self
            .methods
            .get(method)
            .filter(|_| self.own(scope) && !COMMON.contains(&method));
        match candidates {
            Some(candidates) if candidates.len() <= MAX_DUCKS => (candidates.clone(), Vec::new()),
            _ => (Vec::new(), Vec::new()),
        }
    }

    /// the property getters an attribute read runs
    fn access(&mut self, scope: FnRef, expression: &Expr) -> Vec<FnRef> {
        let Expr::Attr(base, name) = expression else {
            return Vec::new();
        };
        match self.eval(scope, base) {
            Val::Instance(class) => match self.find(class, name) {
                Found::Method(method)
                    if self.module(method.module).funcs[method.index as usize].kind
                        == FnKind::Property =>
                {
                    self.overrides(class, method, name)
                }
                _ => Vec::new(),
            },

            Val::Unknown if self.own(scope) => match self.properties.get(name) {
                Some(candidates)
                    if candidates.len() <= MAX_DUCKS && !COMMON.contains(&name.as_str()) =>
                {
                    candidates.clone()
                }
                _ => Vec::new(),
            },

            _ => Vec::new(),
        }
    }
}

impl Linker<'_> {
    /// the hint for a call of a protocol's method that doesn't say what it raises: code
    /// outside the project may fit the protocol too, and raise anything
    fn unsaid(&self, method: FnRef) -> Option<String> {
        self.asked(method)?;

        let function = &self.module(method.module).funcs[method.index as usize];
        (!function.stated).then(|| {
            format!(
                "can't tell what {} raises: say it in its docstring, or say `raises: nothing`",
                function.qualname
            )
        })
    }
}

/// the hint for a call of what a function or class was given: nothing in the project
/// says what its callers outside it pass
fn passed(what: &str, to: &str) -> String {
    format!(
        "{what} is a function passed in to {to}(), so it could raise anything: catch Exception round the call, or type it as a protocol that says what it raises"
    )
}

/// whether a name is one of a function's parameters, and never bound to anything else
fn untouched(function: &Func, name: &str) -> bool {
    let only = |binds: &Vec<Bind>| {
        binds
            .iter()
            .all(|bind| matches!(bind, Bind::Opaque | Bind::Annot(_)))
    };
    function.params.iter().any(|parameter| parameter == name)
        && function.locals.get(name).is_some_and(only)
}

fn instance(class: Val) -> Val {
    match class {
        Val::Class(class) => Val::Instance(class),
        Val::Ext(name) => Val::ExtInstance(name),
        Val::Many(each, class) => Val::Many(each, class),
        members @ (Val::Members(_) | Val::Mapping(..)) => members,
        _ => Val::Unknown,
    }
}

/// what two bindings of one name say it is, if they say the same
fn agree(a: Val, b: Val) -> Option<Val> {
    match (a, b) {
        (a, b) if a == b => Some(a),
        // `xs = []` and `xs: list[str]` are both lists
        (Val::ExtInstance(class), many @ Val::Many(_, Some(_)))
        | (many @ Val::Many(_, Some(_)), Val::ExtInstance(class))
            if matches!(&many, Val::Many(_, Some(other)) if *other == class) =>
        {
            Some(many)
        }
        _ => None,
    }
}

/// whether an expression reads a name
fn mentions(expression: &Expr, name: &str) -> bool {
    match expression {
        Expr::Name(own) => own == name,
        Expr::Attr(inner, _)
        | Expr::Call(inner)
        | Expr::Many(inner)
        | Expr::Each(inner)
        | Expr::Builtin(_, inner)
        | Expr::Nth(inner, _)
        | Expr::Sliced(inner)
        | Expr::Annotated(inner) => mentions(inner, name),
        Expr::Demonic(demonic, before) => mentions(demonic, name) || mentions(before, name),
        Expr::Mapping(key, value, class) => {
            mentions(key, name) || mentions(value, name) || mentions(class, name)
        }
        Expr::Tuple(members) | Expr::Members(members) | Expr::Any(members) => {
            members.iter().any(|member| mentions(member, name))
        }
        Expr::Either(members, before) => {
            members.iter().any(|member| mentions(member, name)) || mentions(before, name)
        }
        Expr::Unknown => false,
    }
}

/// what several values are, if they all say the same
fn agreed(values: Vec<Val>) -> Val {
    values
        .into_iter()
        .map(Some)
        .reduce(|a, b| agree(a?, b?))
        .flatten()
        .unwrap_or(Val::Unknown)
}

/// a class as the knowledge writes it, with what's in it: `list[str]`, `tuple[str, str]`,
/// `tuple[str, ...]`, `dict[str, int]`, `Iterator[tuple[str, list[str]]]`
fn written(class: &str) -> Val {
    let class = class.trim();
    let Some((outer, inner)) = class
        .strip_suffix(']')
        .and_then(|class| class.split_once('['))
    else {
        return Val::ExtInstance(class.into());
    };

    // the commas between members, not those inside one
    let mut members = Vec::new();
    let (mut depth, mut start) = (0, 0);
    for (at, character) in inner.char_indices() {
        match character {
            '[' => depth += 1,
            ']' => depth -= 1,
            ',' if depth == 0 => {
                members.push(inner[start..at].trim());
                start = at + 1;
            }
            _ => {}
        }
    }
    members.push(inner[start..].trim());

    match (outer, &members[..]) {
        ("tuple", [each, "..."]) => Val::Many(Box::new(written(each)), Some(outer.into())),
        ("tuple", members) => Val::Members(members.iter().map(|member| written(member)).collect()),
        (_, [each]) => Val::Many(Box::new(written(each)), Some(outer.into())),
        ("dict", [key, value]) => Val::Mapping(
            Box::new(written(key)),
            Box::new(written(value)),
            Some(outer.into()),
        ),
        (outer, _) => Val::ExtInstance(outer.into()),
    }
}

pub(crate) fn collect_targets(nodes: &[Linked], targets: &mut Vec<FnRef>) {
    for node in nodes {
        match node {
            Linked::Call {
                targets: called, ..
            } => targets.extend(called),
            Linked::Try {
                body,
                handlers,
                orelse,
                finally,
            } => {
                collect_targets(body, targets);
                handlers
                    .iter()
                    .for_each(|handler| collect_targets(&handler.body, targets));
                collect_targets(orelse, targets);
                collect_targets(finally, targets);
            }
            Linked::Suppress { body, .. } => collect_targets(body, targets),
            Linked::Raise { .. } | Linked::Again(_) => {}
        }
    }
}
