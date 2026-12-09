//! findings as text for people and json for programs

use std::fmt::Write;
use std::path::Path;

use serde::Serialize;

use crate::flow::{Analysis, Escaped, Finding, Stats};
use crate::ir::Module;
use crate::know::Kind;
use crate::link::FnRef;
use crate::world::World;

/// how many ways out to spell before saying how many more there are
const ROUTES: usize = 3;

/// how many functions a way out may name before its middle is left out
const LINKS: usize = 5;

/// the path of a module from the project's root, if it's under it. written with `/` on
/// every platform, so a report reads the same on windows
pub fn relative(world: &World, module: &Module) -> String {
    shown(world, &module.path)
}

/// a path from the project's root, if it's under it, written with `/`
fn shown(world: &World, path: &Path) -> String {
    let Ok(path) = path.strip_prefix(&world.root) else {
        return path.to_string_lossy().into_owned();
    };

    let parts: Vec<_> = path
        .components()
        .map(|part| part.as_os_str().to_string_lossy())
        .collect();
    parts.join("/")
}

/// a class with its kind's mark, as a .pyras file would write it: `ValueError?`
pub fn marked(escaped: &Escaped) -> String {
    let mark = match escaped.kind {
        Kind::Condition => "",
        Kind::Maybe => "?",
        Kind::Bug => "~",
    };

    format!("{}{mark}", escaped.class)
}

/// a function as a line that already starts with its file names it: the module's own
/// body is `<module>`, as a traceback has it
fn listed(world: &World, function: FnRef) -> String {
    match function.index {
        0 => "<module>".into(),
        _ => named(world, function),
    }
}

/// a function as a message names it
pub fn named(world: &World, function: FnRef) -> String {
    let module = &world.modules[function.module as usize];

    match function.index {
        0 => relative(world, module),
        index => format!("{}()", module.funcs[index as usize].qualname),
    }
}

/// what a finding says, without where
pub fn message(finding: &Finding) -> String {
    let classes: Vec<String> = finding
        .classes
        .iter()
        .map(|escaped| match finding.origin.since.get(&escaped.class) {
            Some((major, minor)) => format!("{} (python {major}.{minor}+)", marked(escaped)),
            None => marked(escaped),
        })
        .collect();
    let classes = classes.join(", ");

    match finding.origin.what.as_str() {
        "raise" => format!("uncaught {classes}, raised here"),
        what => format!("uncaught {classes} from {what}"),
    }
}

/// one way out, read from the origin up: `load() ← main() ← cli.py`
///
/// a long one keeps its two ends, which are where a handler would go
pub fn route(world: &World, route: &[FnRef]) -> String {
    let names: Vec<String> = route
        .iter()
        .rev()
        .map(|function| named(world, *function))
        .collect();

    match names.len() {
        0..=LINKS => names.join(" ← "),
        length => {
            let (near, far) = (&names[..2], &names[length - 2..]);
            format!(
                "{} ← … {} more … ← {}",
                near.join(" ← "),
                length - 4,
                far.join(" ← ")
            )
        }
    }
}

pub fn text(world: &World, analysis: &Analysis, stats: bool, unplaced: bool) -> String {
    let mut out = String::new();

    for finding in &analysis.findings {
        let module = &world.modules[finding.origin.function.module as usize];
        let (line, column) = module.position(finding.origin.at.start().to_u32());

        let _ = writeln!(
            out,
            "{}:{line}:{column}: {}",
            relative(world, module),
            message(finding)
        );
        if let Some(hint) = &finding.origin.hint {
            let _ = writeln!(out, "    {hint}");
        }

        for way in finding.routes.iter().take(ROUTES) {
            let _ = writeln!(out, "    reaches {}", route(world, way));
        }
        if finding.routes.len() > ROUTES {
            let _ = writeln!(
                out,
                "    and {} more ways out",
                finding.routes.len() - ROUTES
            );
        }
    }

    after(world, analysis, stats, unplaced, &mut out);
    out
}

/// a root, and the findings that get out of it with what gets out of it from each
struct Root<'a> {
    function: FnRef,
    findings: Vec<(usize, &'a [Escaped])>,
}

impl<'a> Root<'a> {
    /// each class that gets out of the root, by how many places it gets out from, most
    /// first
    fn classes(&self) -> Vec<(&'a Escaped, usize)> {
        let mut classes: Vec<(&'a Escaped, usize)> = Vec::new();
        for escaped in self.findings.iter().flat_map(|(_, classes)| *classes) {
            match classes.iter_mut().find(|(seen, _)| *seen == escaped) {
                Some((_, places)) => *places += 1,
                None => classes.push((escaped, 1)),
            }
        }
        classes.sort_by(|a, b| (b.1, &a.0.class, a.0.kind).cmp(&(a.1, &b.0.class, b.0.kind)));
        classes
    }
}

/// the findings by the root they get out of, the root that lets out the most places
/// first. a finding with several roots is under each
fn roots<'a>(world: &World, analysis: &'a Analysis) -> Vec<Root<'a>> {
    let mut roots: Vec<Root> = Vec::new();
    for (index, finding) in analysis.findings.iter().enumerate() {
        for (function, classes) in &finding.roots {
            match roots.iter_mut().find(|root| root.function == *function) {
                Some(root) => root.findings.push((index, classes)),
                None => roots.push(Root {
                    function: *function,
                    findings: vec![(index, classes)],
                }),
            }
        }
    }

    let key = |root: &Root| {
        let module = &world.modules[root.function.module as usize];
        (
            std::cmp::Reverse(root.findings.len()),
            relative(world, module),
            named(world, root.function),
        )
    };
    roots.sort_by_cached_key(key);
    roots
}

/// where a function starts: its file and line
fn defined(world: &World, function: FnRef) -> (String, u32) {
    let module = &world.modules[function.module as usize];
    let line = module
        .position(module.funcs[function.index as usize].def.start().to_u32())
        .0;

    (relative(world, module), line)
}

/// `check --by-root`: the same findings, under each root they get out of, so a handler
/// can be put where it catches the most
pub fn by_root(world: &World, analysis: &Analysis, stats: bool, unplaced: bool) -> String {
    let mut out = String::new();

    for root in roots(world, analysis) {
        let (path, line) = defined(world, root.function);
        let _ = match root.findings.len() {
            1 => writeln!(
                out,
                "{path}:{line}:1: {}: 1 uncaught exception",
                listed(world, root.function)
            ),
            places => writeln!(
                out,
                "{path}:{line}:1: {}: {places} uncaught exceptions",
                listed(world, root.function)
            ),
        };

        for (escaped, places) in root.classes() {
            let _ = match places {
                1 => writeln!(out, "    {} from 1 place", marked(escaped)),
                places => writeln!(out, "    {} from {places} places", marked(escaped)),
            };
        }

        for (index, classes) in &root.findings {
            let finding = &analysis.findings[*index];
            let module = &world.modules[finding.origin.function.module as usize];
            let (line, column) = module.position(finding.origin.at.start().to_u32());
            // what gets out of this root, which may be less than gets out of all of them
            let only = Finding {
                origin: finding.origin.clone(),
                classes: classes.to_vec(),
                routes: Vec::new(),
                roots: Vec::new(),
            };

            let _ = writeln!(
                out,
                "    {}:{line}:{column}: {}",
                relative(world, module),
                message(&only)
            );
        }
    }

    after(world, analysis, stats, unplaced, &mut out);
    out
}

/// what both kinds of text end with: the silencers that need fixing, the knowledge that
/// was left out, how many, and the calls that couldn't be placed
fn after(world: &World, analysis: &Analysis, stats: bool, unplaced: bool, out: &mut String) {
    for complaint in &analysis.complaints {
        let module = &world.modules[complaint.module as usize];
        let (line, column) = module.position(complaint.at.start().to_u32());

        let _ = writeln!(
            out,
            "{}:{line}:{column}: {}",
            relative(world, module),
            complaint.message
        );
    }
    for unlearnt in &world.unlearnt {
        let path = shown(world, &unlearnt.path);
        let _ = writeln!(out, "{path}:{}:1: {}", unlearnt.line, unlearnt.message);
    }

    let places = analysis.findings.len();
    let _ = match places {
        0 => writeln!(out, "no uncaught exceptions"),
        1 => writeln!(out, "1 uncaught exception"),
        places => writeln!(out, "{places} uncaught exceptions"),
    };
    let _ = match analysis.complaints.len() {
        0 => Ok(()),
        1 => writeln!(out, "1 stale ignore or raises entry"),
        silencers => writeln!(out, "{silencers} stale ignores or raises entries"),
    };
    let globs = world
        .unlearnt
        .iter()
        .filter(|unlearnt| unlearnt.glob)
        .count();
    let _ = match world.unlearnt.len() - globs {
        0 => Ok(()),
        1 => writeln!(out, "1 .pyras line skipped"),
        lines => writeln!(out, "{lines} .pyras lines skipped"),
    };
    let _ = match globs {
        0 => Ok(()),
        1 => writeln!(out, "1 knowledge glob matches no file"),
        globs => writeln!(out, "{globs} knowledge globs match no file"),
    };

    if stats {
        let Stats {
            files,
            functions,
            installed,
            calls,
            calls_placed,
        } = analysis.stats;
        let plural = |count: usize, one: &str, many: &str| match count {
            1 => format!("1 {one}"),
            count => format!("{count} {many}"),
        };
        let _ = writeln!(
            out,
            "{}, {}, {calls_placed} of {calls} calls resolved, {} read",
            plural(files, "file", "files"),
            plural(functions, "function", "functions"),
            plural(installed, "installed module", "installed modules"),
        );
    }

    // indented, so nothing that reads `path:line:column:` lines takes them for findings
    if unplaced && !analysis.unplaced.is_empty() {
        let _ = writeln!(out, "unresolved calls:");
        for call in &analysis.unplaced {
            let module = &world.modules[call.module as usize];
            let (line, column) = module.position(call.at.start().to_u32());
            let _ = writeln!(
                out,
                "    {}:{line}:{column}: {}",
                relative(world, module),
                call.what
            );
        }
    }
}

#[derive(Serialize)]
struct Place {
    function: String,
    path: String,
    line: u32,
}

#[derive(Serialize)]
struct Found<'a> {
    path: String,
    line: u32,
    column: u32,
    end_line: u32,
    end_column: u32,
    what: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    hint: Option<&'a str>,
    function: String,
    message: String,
    classes: &'a [Escaped],
    routes: Vec<Vec<Place>>,
}

#[derive(Serialize)]
struct Complained<'a> {
    path: String,
    line: u32,
    column: u32,
    message: &'a str,
}

/// a class that gets out of a root, and from how many places
#[derive(Serialize)]
struct Let<'a> {
    class: &'a str,
    kind: Kind,
    places: usize,
}

/// a finding under a root: its index in `findings`, and what of it gets out of the root
#[derive(Serialize)]
struct Under<'a> {
    finding: usize,
    classes: &'a [Escaped],
}

#[derive(Serialize)]
struct Rooted<'a> {
    function: String,
    path: String,
    line: u32,
    places: usize,
    classes: Vec<Let<'a>>,
    findings: Vec<Under<'a>>,
}

#[derive(Serialize)]
struct Report<'a> {
    findings: Vec<Found<'a>>,
    roots: Vec<Rooted<'a>>,
    complaints: Vec<Complained<'a>>,
    stats: Stats,
    #[serde(skip_serializing_if = "Option::is_none")]
    unplaced: Option<Vec<Complained<'a>>>,
}

pub fn json(world: &World, analysis: &Analysis, unplaced: bool) -> String {
    let place = |function: FnRef| {
        let module = &world.modules[function.module as usize];
        let line = module
            .position(module.funcs[function.index as usize].def.start().to_u32())
            .0;

        Place {
            function: named(world, function),
            path: relative(world, module),
            line,
        }
    };

    let findings = analysis.findings.iter().map(|finding| {
        let module = &world.modules[finding.origin.function.module as usize];
        let (line, column) = module.position(finding.origin.at.start().to_u32());
        let (end_line, end_column) = module.position(finding.origin.at.end().to_u32());

        Found {
            path: relative(world, module),
            line,
            column,
            end_line,
            end_column,
            what: &finding.origin.what,
            hint: finding.origin.hint.as_deref(),
            function: named(world, finding.origin.function),
            message: message(finding),
            classes: &finding.classes,
            routes: finding
                .routes
                .iter()
                .map(|route| route.iter().map(|function| place(*function)).collect())
                .collect(),
        }
    });

    let roots = roots(world, analysis).into_iter().map(|root| {
        let (path, line) = defined(world, root.function);

        Rooted {
            function: named(world, root.function),
            path,
            line,
            places: root.findings.len(),
            classes: root
                .classes()
                .into_iter()
                .map(|(escaped, places)| Let {
                    class: &escaped.class,
                    kind: escaped.kind,
                    places,
                })
                .collect(),
            findings: root
                .findings
                .iter()
                .map(|(finding, classes)| Under {
                    finding: *finding,
                    classes,
                })
                .collect(),
        }
    });

    let complaints = analysis.complaints.iter().map(|complaint| {
        let module = &world.modules[complaint.module as usize];
        let (line, column) = module.position(complaint.at.start().to_u32());

        Complained {
            path: relative(world, module),
            line,
            column,
            message: &complaint.message,
        }
    });
    let unlearnt = world.unlearnt.iter().map(|unlearnt| Complained {
        path: shown(world, &unlearnt.path),
        line: unlearnt.line as u32,
        column: 1,
        message: &unlearnt.message,
    });

    let unplaced = unplaced.then(|| {
        let calls = analysis.unplaced.iter().map(|call| {
            let module = &world.modules[call.module as usize];
            let (line, column) = module.position(call.at.start().to_u32());

            Complained {
                path: relative(world, module),
                line,
                column,
                message: &call.what,
            }
        });
        calls.collect()
    });

    let report = Report {
        findings: findings.collect(),
        roots: roots.collect(),
        complaints: complaints.chain(unlearnt).collect(),
        stats: analysis.stats,
        unplaced,
    };
    serde_json::to_string_pretty(&report).expect("a report is plain data")
}

/// what leaves each function of the given files, for `raiseattention raises`
pub fn raises(world: &World, analysis: &Analysis, wanted: &dyn Fn(&Path) -> bool) -> String {
    let mut out = String::new();

    for (function, leaves) in &analysis.leaves {
        let module = &world.modules[function.module as usize];
        if leaves.is_empty() || !wanted(&module.path) {
            continue;
        }

        let line = module
            .position(module.funcs[function.index as usize].def.start().to_u32())
            .0;
        let classes: Vec<String> = leaves.iter().map(marked).collect();

        let _ = writeln!(
            out,
            "{}:{line}: {}: {}",
            relative(world, module),
            listed(world, *function),
            classes.join(", ")
        );
    }

    out
}
