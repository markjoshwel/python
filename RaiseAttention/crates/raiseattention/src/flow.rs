//! the call graph to findings: what escapes each function, and what's never caught at all
//!
//! every function gets the set of exceptions that can leave it, once its own
//! handlers have had their say. a finding is an exception that leaves a root:
//! a function nothing in the project calls, so nothing in the project can catch for

use std::collections::BTreeMap;

use serde::Serialize;

use crate::ir::Module;
use crate::know::Kind;
use crate::link::{ELSEWHERE, FnRef, Linked, Linker, Origin};
use crate::world::{Roots, World};

#[derive(Clone, Debug)]
struct Escape {
    kind: Kind,
    /// the function called here that it came out of, or None if it starts in this one
    via: Option<FnRef>,
}

/// what leaves a function, by class and origin
type Escapes = BTreeMap<(String, u32), Escape>;

/// what gets out from one origin: its classes, and the ways out
type Gathered = (BTreeMap<String, Kind>, Vec<Vec<FnRef>>);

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
}

/// something wrong with how the project talks to us, not with its exceptions
#[derive(Clone, Debug)]
pub struct Complaint {
    pub module: u32,
    pub at: ruff_text_size::TextRange,
    pub message: String,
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

        // a root may say what it lets out: in its docstring, or in a comment on its def line
        let mut declared = definition.declared.clone();
        if let Some(ignore) = module
            .ignores
            .get(&module.line(definition.def.start().to_u32()))
        {
            declared.extend(ignore.classes.iter().cloned());
        }

        for ((class, origin), escape) in escapes {
            let place = &linker.origins[*origin as usize];
            let source = &world.modules[place.function.module as usize];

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

            let (classes, routes) = found.entry(*origin).or_default();
            classes.insert(class.clone(), escape.kind);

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

    for (origin, (classes, mut routes)) in found {
        routes.sort_by_cached_key(|route| {
            (
                route.len(),
                route.iter().rev().map(name).collect::<Vec<_>>(),
            )
        });

        // FileNotFoundError beside OSError says nothing OSError didn't
        let names: Vec<String> = classes.keys().cloned().collect();
        let covered = |class: &str| {
            names.iter().any(|other| {
                other != class && linker.is_a(class, other) && !linker.is_a(other, class)
            })
        };

        analysis.findings.push(Finding {
            origin: linker.origins[origin as usize].clone(),
            classes: classes
                .into_iter()
                .filter(|(class, _)| !covered(class))
                .map(|(class, kind)| Escaped { class, kind })
                .collect(),
            routes,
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

    for (index, module) in world.modules.iter().take(world.own).enumerate() {
        for ignore in module.ignores.values().filter(|ignore| ignore.bare) {
            analysis.complaints.push(Complaint {
                module: index as u32,
                at: ignore.at,
                message: "an ignore needs its classes: `# ra: ignore[OSError]`".into(),
            });
        }
    }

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

/// whether an ignore comment on the origin's lines names the class
fn ignored(linker: &Linker, module: &Module, origin: &Origin, class: &str) -> bool {
    let first = module.line(origin.at.start().to_u32());
    let last = module
        .line(origin.statement.end().to_u32().saturating_sub(1))
        .max(first);

    module
        .ignores
        .range(first..=last)
        .any(|(_, ignore)| listed(linker, class, &ignore.classes))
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

                // escapes only ever grow, so a set the same size is the same set
                if out.len() != flow.escapes.get(function).map_or(0, BTreeMap::len) {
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
        for (class, kind) in raises {
            out.entry((class.clone(), origin)).or_insert(Escape {
                kind: *kind,
                via: None,
            });
        }

        for target in targets {
            for ((class, from), escape) in self.escapes.get(target).into_iter().flatten() {
                // whatever happens in installed code is pinned on the project's call into it
                let (from, via) = match (self.own(caller), self.own(*target)) {
                    (true, true) => (*from, Some(*target)),
                    (true, false) => (origin, None),
                    (false, _) => (ELSEWHERE, None),
                };

                out.entry((class.clone(), from)).or_insert(Escape {
                    kind: escape.kind,
                    via,
                });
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
                    out.entry((class.clone(), *origin)).or_insert(Escape {
                        kind: *kind,
                        via: None,
                    });
                }

                Linked::Call {
                    targets,
                    raises,
                    origin,
                } => self.call(function, targets, raises, *origin, out),

                Linked::Again => {
                    for (key, escape) in caught.into_iter().flatten() {
                        out.entry(key.clone()).or_insert_with(|| escape.clone());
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
                            Some(handler) => taken[handler].insert(key, escape),
                            None => out.insert(key, escape),
                        };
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

                    out.extend(
                        raised
                            .into_iter()
                            .filter(|(key, _)| !self.catches(classes, &key.0)),
                    );
                }
            }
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
                Linked::Again => continue,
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
