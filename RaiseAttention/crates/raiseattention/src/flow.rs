//! the call graph to findings: what escapes each function, and what's never caught at all
//!
//! every function gets the set of exceptions that can leave it, once its own
//! handlers have had their say. a finding is an exception that leaves a root:
//! a function nothing in the project calls, so nothing in the project can catch for

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::RangeInclusive;

use ruff_text_size::TextRange;

use serde::Serialize;

use crate::ir::Module;
use crate::know::Kind;
use crate::link::{ELSEWHERE, FnRef, Linked, Linker, Origin, Test, collect_targets};
use crate::world::{Roots, World};

#[derive(Clone, Debug, PartialEq)]
struct Escape {
    kind: Kind,
    /// the function called here that it came out of, or None if it starts in this one
    via: Option<FnRef>,
}

/// what leaves a function, by class and origin
type Escapes = BTreeMap<(String, u32), Escape>;

/// add an escape. one already there keeps its place unless this one is told sooner: a
/// docstring's condition beats a maybe the same call's source raises too
fn add(out: &mut Escapes, key: (String, u32), escape: Escape) {
    match out.entry(key) {
        Entry::Vacant(entry) => {
            entry.insert(escape);
        }
        Entry::Occupied(mut entry) if escape.kind < entry.get().kind => {
            entry.insert(escape);
        }
        Entry::Occupied(_) => {}
    }
}

/// what gets out from one origin: its classes, the ways out, and the classes by root
type Gathered = (
    BTreeMap<String, Kind>,
    Vec<Vec<FnRef>>,
    BTreeMap<FnRef, BTreeMap<String, Kind>>,
);

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Escaped {
    pub class: String,
    pub kind: Kind,
}

/// exceptions from one place that nothing catches on some way out of the project
#[derive(Clone, Debug)]
pub struct Finding {
    pub origin: Origin,
    pub classes: Vec<Escaped>,
    /// one chain of calls per root it escapes, from the root down to the origin's function
    pub routes: Vec<Vec<FnRef>>,
    /// each root it gets out of, with the classes that get out of that one
    pub roots: Vec<(FnRef, Vec<Escaped>)>,
}

/// something wrong with how the project talks to us, not with its exceptions
#[derive(Clone, Debug)]
pub struct Complaint {
    pub module: u32,
    pub at: TextRange,
    pub message: String,
}

/// a call nothing is said about, since we couldn't tell what it calls
#[derive(Clone, Debug)]
pub struct Unplaced {
    pub module: u32,
    pub at: TextRange,
    /// how the call reads: `thing.fetch()`
    pub what: String,
}

/// what a place in the code raises, caught or not, for an editor's hover
#[derive(Clone, Debug)]
pub struct Site {
    pub origin: Origin,
    pub classes: Vec<Escaped>,
}

#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct Stats {
    pub files: usize,
    pub functions: usize,
    /// installed modules read to see what they raise
    pub installed: usize,
    pub calls: usize,
    pub calls_placed: usize,
}

#[derive(Debug, Default)]
pub struct Analysis {
    pub findings: Vec<Finding>,
    pub complaints: Vec<Complaint>,
    pub unplaced: Vec<Unplaced>,
    pub sites: Vec<Site>,
    /// what leaves each of the project's own functions
    pub leaves: BTreeMap<FnRef, Vec<Escaped>>,
    pub stats: Stats,
}

/// dunder methods that are called by name, so can be roots like any other
const CALLED_DUNDERS: &[&str] = &["__init__", "__new__", "__post_init__", "__call__"];

pub fn analyse(world: &mut World) -> Analysis {
    let linker = Linker::run(world);
    let flow = Flow::settle(&linker);
    let world = &*linker.world;

    let mut analysis = Analysis::default();
    let mut found: BTreeMap<u32, Gathered> = BTreeMap::new();

    // the silencers that name something that gets out, at any level: ignore comments by
    // module, line and class, and docstring raises by root and class. the rest are dead
    let mut ignores_used: BTreeSet<(u32, u32, &str)> = BTreeSet::new();
    let mut declared_used: BTreeSet<(FnRef, &str)> = BTreeSet::new();
    let mut roots: BTreeSet<FnRef> = BTreeSet::new();

    for (function, escapes) in &flow.escapes {
        if !flow.own(*function) {
            continue;
        }

        let module = &world.modules[function.module as usize];
        let definition = &module.funcs[function.index as usize];

        let mut leaves: Vec<Escaped> = escapes
            .iter()
            .map(|((class, _), escape)| Escaped {
                class: class.clone(),
                kind: escape.kind,
            })
            .collect();
        leaves.sort_by(|a, b| a.class.cmp(&b.class));
        leaves.dedup_by(|a, b| a.class == b.class);
        analysis.leaves.insert(*function, leaves);

        let public =
            !definition.name.starts_with('_') || CALLED_DUNDERS.contains(&definition.name.as_str());
        let dunder = definition.name.starts_with("__")
            && !CALLED_DUNDERS.contains(&definition.name.as_str());

        let root = function.index == 0
            || (!linker.called.contains(function) && !dunder)
            || (world.config.roots == Roots::Public
                && public
                && !definition.qualname.starts_with('_'));
        if !root {
            continue;
        }
        roots.insert(*function);

        // a root may say what it lets out: in its docstring, or in a comment on its def line
        let def_line = module.line(definition.def.start().to_u32());
        let mut declared = definition.declared.clone();
        if let Some(ignore) = module.ignores.get(&def_line) {
            declared.extend(ignore.classes.iter().cloned());
        }

        for ((class, origin), escape) in escapes {
            let place = &linker.origins[*origin as usize];
            let source = &world.modules[place.function.module as usize];

            for name in &definition.declared {
                if related(&linker, class, name) {
                    declared_used.insert((*function, name));
                }
            }
            if let Some(ignore) = module.ignores.get(&def_line) {
                for name in &ignore.classes {
                    if related(&linker, class, name) {
                        ignores_used.insert((function.module, def_line, name));
                    }
                }
            }
            for (line, ignore) in silencers(source, place) {
                for name in &ignore.classes {
                    if related(&linker, class, name) {
                        ignores_used.insert((place.function.module, *line, name));
                    }
                }
            }

            let allowed = world
                .know
                .allow
                .iter()
                .any(|allowed| linker.is_a(class, allowed));
            if allowed
                || listed(&linker, class, &declared)
                || !world.level(source).hears(escape.kind)
                || ignored(&linker, source, place, class)
            {
                continue;
            }

            let (classes, routes, by_root) = found.entry(*origin).or_default();
            classes.insert(class.clone(), escape.kind);
            by_root
                .entry(*function)
                .or_default()
                .insert(class.clone(), escape.kind);

            let route = flow.route(*function, &(class.clone(), *origin));
            if !routes.contains(&route) {
                routes.push(route);
            }
        }
    }

    // shortest first, since that's the likeliest place for a handler, then by name, read
    // from the origin up as they're shown. never by where in memory or which file came first
    let name = |function: &FnRef| {
        let module = &world.modules[function.module as usize];
        (
            module.funcs[function.index as usize].qualname.as_str(),
            module.name.as_str(),
        )
    };

    for (origin, (classes, mut routes, by_root)) in found {
        routes.sort_by_cached_key(|route| {
            (
                route.len(),
                route.iter().rev().map(name).collect::<Vec<_>>(),
            )
        });

        // FileNotFoundError beside OSError says nothing OSError didn't, unless it's told
        // sooner: a NotImplementedError that's the world's doing isn't a maybe RuntimeError
        let uncovered = |classes: BTreeMap<String, Kind>| {
            let listed = classes.clone();
            let covered = |class: &str, kind: Kind| {
                listed.iter().any(|(other, told)| {
                    other != class
                        && *told <= kind
                        && linker.is_a(class, other)
                        && !linker.is_a(other, class)
                })
            };

            classes
                .into_iter()
                .filter(|(class, kind)| !covered(class, *kind))
                .map(|(class, kind)| Escaped { class, kind })
                .collect()
        };

        analysis.findings.push(Finding {
            origin: linker.origins[origin as usize].clone(),
            classes: uncovered(classes),
            routes,
            roots: by_root
                .into_iter()
                .map(|(root, classes)| (root, uncovered(classes)))
                .collect(),
        });
    }

    let place = |origin: &Origin| {
        (
            world.modules[origin.function.module as usize].path.clone(),
            origin.at.start(),
        )
    };
    analysis
        .findings
        .sort_by_key(|finding| place(&finding.origin));

    // a silencer is only told off where we can see all there is. an ignore on a line with a
    // call nothing is known of, or a root that reaches a call we couldn't place, may be right
    // about something we can't see
    let mut excused: BTreeSet<(u32, u32)> = BTreeSet::new();
    for (function, at, statement) in &linker.silent {
        let module = &world.modules[function.module as usize];
        excused.extend(lines(module, *at, *statement).map(|line| (function.module, line)));
    }
    let blind = blind(&linker);
    for root in roots.intersection(&blind) {
        let module = &world.modules[root.module as usize];
        let def = module.funcs[root.index as usize].def;
        excused.insert((root.module, module.line(def.start().to_u32())));
    }

    for (index, module) in world.modules.iter().take(world.own).enumerate() {
        let index = index as u32;

        for (line, ignore) in &module.ignores {
            let dead: Vec<&str> = ignore
                .classes
                .iter()
                .map(String::as_str)
                .filter(|name| !ignores_used.contains(&(index, *line, *name)))
                .collect();

            let message = if ignore.bare {
                "an ignore needs its classes: `# ra: ignore[OSError]`".into()
            } else if !dead.is_empty() && !excused.contains(&(index, *line)) {
                format!(
                    "ignore[{}] stops nothing: no such exception gets out from here",
                    dead.join(", ")
                )
            } else {
                continue;
            };
            analysis.complaints.push(Complaint {
                module: index,
                at: ignore.at,
                message,
            });
        }
    }

    for function in roots.difference(&blind) {
        // a protocol's method raises nothing itself: what it declares is for what fits it
        if linker.asked(*function).is_some() {
            continue;
        }

        let definition = &world.modules[function.module as usize].funcs[function.index as usize];
        let dead: Vec<&str> = definition
            .declared
            .iter()
            .map(String::as_str)
            .filter(|name| !declared_used.contains(&(*function, *name)))
            .collect();
        if !dead.is_empty() {
            let module = &world.modules[function.module as usize];
            let whose = match function.index {
                0 => crate::report::relative(world, module),
                _ => format!("{}()", definition.qualname),
            };
            analysis.complaints.push(Complaint {
                module: function.module,
                at: definition.def,
                message: format!(
                    "{} is in {whose}'s raises, but can't get out of it",
                    dead.join(", ")
                ),
            });
        }
    }

    analysis.complaints.sort_by(|a, b| {
        (&world.modules[a.module as usize].path, a.at.start())
            .cmp(&(&world.modules[b.module as usize].path, b.at.start()))
    });

    analysis.unplaced = linker
        .unplaced
        .iter()
        .map(|(function, at, what)| Unplaced {
            module: function.module,
            at: *at,
            what: what.clone(),
        })
        .collect();
    analysis.unplaced.sort_by(|a, b| {
        (&world.modules[a.module as usize].path, a.at.start())
            .cmp(&(&world.modules[b.module as usize].path, b.at.start()))
    });

    analysis.sites = flow.sites();
    analysis.stats = Stats {
        files: world.own,
        functions: world
            .modules
            .iter()
            .take(world.own)
            .map(|module| module.funcs.len() - 1)
            .sum(),
        installed: world.modules.len() - world.own,
        calls: linker.resolved.1,
        calls_placed: linker.resolved.0,
    };

    analysis
}

/// whether a class, or one it inherits from, is in a list of names
fn listed(linker: &Linker, class: &str, names: &[String]) -> bool {
    names.iter().any(|name| linker.is_a(class, name))
}

/// the project's own functions that reach a call we couldn't place, so may let out more
/// than we know of
fn blind(linker: &Linker) -> BTreeSet<FnRef> {
    let mut callers: BTreeMap<FnRef, Vec<FnRef>> = BTreeMap::new();
    for (function, body) in &linker.linked {
        let mut targets = Vec::new();
        collect_targets(body, &mut targets);
        for target in targets {
            callers.entry(target).or_default().push(*function);
        }
    }

    let mut blind = BTreeSet::new();
    let mut queue: Vec<FnRef> = linker
        .unplaced
        .iter()
        .map(|(function, ..)| *function)
        .collect();
    while let Some(function) = queue.pop() {
        if blind.insert(function) {
            queue.extend(callers.get(&function).into_iter().flatten());
        }
    }

    blind
}

/// whether a silencer's class could be about an exception: either is a kind of the other.
/// a docstring that says FileNotFoundError where OSError gets out isn't wrong, only narrow
fn related(linker: &Linker, class: &str, name: &str) -> bool {
    linker.is_a(class, name) || linker.is_a(name, class)
}

/// the lines an ignore comment for a place may be on: from where it starts to where its
/// statement ends
pub fn lines(module: &Module, at: TextRange, statement: TextRange) -> RangeInclusive<u32> {
    let first = module.line(at.start().to_u32());
    let last = module
        .line(statement.end().to_u32().saturating_sub(1))
        .max(first);

    first..=last
}

/// whether an ignore comment on the origin's lines names the class
fn ignored(linker: &Linker, module: &Module, origin: &Origin, class: &str) -> bool {
    silencers(module, origin).any(|(_, ignore)| listed(linker, class, &ignore.classes))
}

/// the ignore comments that are for a place: the ones on its own lines, and the ones on
/// the header of a `with` it's in the body of, which are for all of that body
fn silencers<'m>(
    module: &'m Module,
    origin: &Origin,
) -> impl Iterator<Item = (&'m u32, &'m crate::ir::Ignore)> {
    let around = module
        .withs
        .iter()
        .filter(|(_, whole)| whole.contains_range(origin.at))
        .flat_map(|(header, _)| module.ignores.range(header.clone()));

    module
        .ignores
        .range(lines(module, origin.at, origin.statement))
        .chain(around)
}

struct Flow<'l, 'w> {
    linker: &'l Linker<'w>,
    escapes: BTreeMap<FnRef, Escapes>,
}

impl<'l, 'w> Flow<'l, 'w> {
    /// work out what leaves every function, going round until nothing changes
    fn settle(linker: &'l Linker<'w>) -> Flow<'l, 'w> {
        let mut flow = Flow {
            linker,
            escapes: BTreeMap::new(),
        };

        loop {
            let mut changed = false;

            // callees were mostly linked after their callers, so going backwards settles sooner
            for (function, body) in linker.linked.iter().rev() {
                let mut out = Escapes::new();
                flow.through(*function, body, None, &mut out);

                // escapes only grow, and their kinds only go down, so this settles
                if flow
                    .escapes
                    .get(function)
                    .map_or(!out.is_empty(), |old| *old != out)
                {
                    flow.escapes.insert(*function, out);
                    changed = true;
                }
            }

            if !changed {
                break;
            }
        }

        // every function has an entry, even one nothing leaves
        for function in linker.linked.keys() {
            flow.escapes.entry(*function).or_default();
        }

        flow
    }

    fn own(&self, function: FnRef) -> bool {
        (function.module as usize) < self.linker.world.own
    }

    /// add what a call lets into its caller
    fn call(
        &self,
        caller: FnRef,
        targets: &[FnRef],
        raises: &[(String, Kind)],
        origin: u32,
        out: &mut Escapes,
    ) {
        // a ValueError from a function given only constants is the constants being wrong,
        // which no input changes: `randint(1, 10)`
        let fixed = |class: &str, kind: Kind| match kind {
            Kind::Maybe
                if self.linker.constants.contains(&origin)
                    && self.linker.is_a(class, "ValueError") =>
            {
                Kind::Bug
            }
            kind => kind,
        };

        for (class, kind) in raises {
            let escape = Escape {
                kind: fixed(class, *kind),
                via: None,
            };
            add(out, (class.clone(), origin), escape);
        }

        for target in targets {
            for ((class, from), escape) in self.escapes.get(target).into_iter().flatten() {
                // whatever happens in installed code is pinned on the project's call into it
                let (from, via, kind) = match (self.own(caller), self.own(*target)) {
                    (true, true) => (*from, Some(*target), escape.kind),
                    (true, false) => (origin, None, fixed(class, escape.kind)),
                    (false, _) => (ELSEWHERE, None, escape.kind),
                };

                let escape = Escape { kind, via };
                add(out, (class.clone(), from), escape);
            }
        }
    }

    /// add what gets out of some nodes to `out`. `caught` is what the handler we're in caught
    fn through(
        &self,
        function: FnRef,
        nodes: &[Linked],
        caught: Option<&Escapes>,
        out: &mut Escapes,
    ) {
        for node in nodes {
            match node {
                Linked::Raise {
                    class,
                    kind,
                    origin,
                } => {
                    let escape = Escape {
                        kind: *kind,
                        via: None,
                    };
                    add(out, (class.clone(), *origin), escape);
                }

                Linked::Call {
                    targets,
                    raises,
                    origin,
                } => self.call(function, targets, raises, *origin, out),

                Linked::Again(only) => {
                    for ((class, origin), escape) in caught.into_iter().flatten() {
                        // `if isinstance(e, X): raise e` lets out what's an X. something caught
                        // as an X's base may be an X too, and then it's that X that gets out
                        let class = match only {
                            None => Some(class),
                            Some(Test::Is(only))
                                if only.iter().any(|x| self.linker.is_a(class, x)) =>
                            {
                                Some(class)
                            }
                            Some(Test::Is(only)) => {
                                only.iter().find(|x| self.linker.is_a(x, class))
                            }
                            // anything else lets out what may pass it
                            Some(test) => {
                                (self.passes(test, class) != Some(false)).then_some(class)
                            }
                        };

                        if let Some(class) = class {
                            add(out, (class.clone(), *origin), escape.clone());
                        }
                    }
                }

                Linked::Try {
                    body,
                    handlers,
                    orelse,
                    finally,
                } => {
                    let mut raised = Escapes::new();
                    self.through(function, body, caught, &mut raised);

                    // the first handler that matches takes it, as python does
                    let mut taken = vec![Escapes::new(); handlers.len()];
                    for (key, escape) in raised {
                        match handlers
                            .iter()
                            .position(|handler| self.catches(&handler.classes, &key.0))
                        {
                            Some(handler) => add(&mut taken[handler], key, escape),
                            None => add(out, key, escape),
                        }
                    }

                    for (handler, taken) in handlers.iter().zip(&taken) {
                        self.through(function, &handler.body, Some(taken), out);
                    }
                    self.through(function, orelse, caught, out);
                    self.through(function, finally, caught, out);
                }

                Linked::Suppress { classes, body } => {
                    let mut raised = Escapes::new();
                    self.through(function, body, caught, &mut raised);

                    for (key, escape) in raised {
                        if !self.catches(classes, &key.0) {
                            add(out, key, escape);
                        }
                    }
                }
            }
        }
    }

    /// whether an exception caught as this class passes a test: surely, surely not, or None
    /// if it might. caught as an OSError, it might be a ConnectionError
    fn passes(&self, test: &Test, class: &str) -> Option<bool> {
        match test {
            Test::Is(classes) if classes.iter().any(|x| self.linker.is_a(class, x)) => Some(true),
            Test::Is(classes) if classes.iter().any(|x| self.linker.is_a(x, class)) => None,
            Test::Is(_) => Some(false),
            Test::Not(test) => self.passes(test, class).map(|passes| !passes),
            Test::All(tests) => {
                let each: Vec<Option<bool>> =
                    tests.iter().map(|test| self.passes(test, class)).collect();
                if each.contains(&Some(false)) {
                    Some(false)
                } else if each.iter().all(|passes| *passes == Some(true)) {
                    Some(true)
                } else {
                    None
                }
            }
            Test::Any(tests) => {
                let each: Vec<Option<bool>> =
                    tests.iter().map(|test| self.passes(test, class)).collect();
                if each.contains(&Some(true)) {
                    Some(true)
                } else if each.iter().all(|passes| *passes == Some(false)) {
                    Some(false)
                } else {
                    None
                }
            }
            Test::Unknown => None,
        }
    }

    fn catches(&self, classes: &Option<Vec<String>>, class: &str) -> bool {
        match classes {
            Some(classes) => classes.iter().any(|caught| self.linker.is_a(class, caught)),
            None => true,
        }
    }

    /// the chain of calls an escape took, from a root down to the function it starts in
    fn route(&self, root: FnRef, key: &(String, u32)) -> Vec<FnRef> {
        let mut route = vec![root];

        while let Some(next) = self.escapes[route.last().unwrap()]
            .get(key)
            .and_then(|escape| escape.via)
        {
            if route.contains(&next) {
                break;
            }
            route.push(next);
        }

        route
    }

    /// what every raise and call in the project's own code raises, before anything catches it
    fn sites(&self) -> Vec<Site> {
        let mut sites = Vec::new();

        for (function, body) in self
            .linker
            .linked
            .iter()
            .filter(|(function, _)| self.own(**function))
        {
            self.sites_in(*function, body, &mut sites);
        }

        sites
    }

    fn sites_in(&self, function: FnRef, nodes: &[Linked], sites: &mut Vec<Site>) {
        for node in nodes {
            let (origin, raised) = match node {
                Linked::Raise {
                    class,
                    kind,
                    origin,
                } => (
                    origin,
                    BTreeMap::from([(
                        (class.clone(), *origin),
                        Escape {
                            kind: *kind,
                            via: None,
                        },
                    )]),
                ),
                Linked::Call {
                    targets,
                    raises,
                    origin,
                } => {
                    let mut out = Escapes::new();
                    self.call(function, targets, raises, *origin, &mut out);
                    (origin, out)
                }

                Linked::Try {
                    body,
                    handlers,
                    orelse,
                    finally,
                } => {
                    self.sites_in(function, body, sites);
                    handlers
                        .iter()
                        .for_each(|handler| self.sites_in(function, &handler.body, sites));
                    self.sites_in(function, orelse, sites);
                    self.sites_in(function, finally, sites);
                    continue;
                }
                Linked::Suppress { body, .. } => {
                    self.sites_in(function, body, sites);
                    continue;
                }
                Linked::Again(_) => continue,
            };

            let mut classes: Vec<Escaped> = raised
                .into_iter()
                .map(|((class, _), escape)| Escaped {
                    class,
                    kind: escape.kind,
                })
                .collect();
            classes.sort_by(|a, b| a.class.cmp(&b.class));
            classes.dedup_by(|a, b| a.class == b.class);

            if !classes.is_empty() {
                sites.push(Site {
                    origin: self.linker.origins[*origin as usize].clone(),
                    classes,
                });
            }
        }
    }
}
