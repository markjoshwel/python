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

/// a function as a message names it
pub fn named(world: &World, function: FnRef) -> String {
    let module = &world.modules[function.module as usize];

    match function.index {
        0 => format!("{} itself", relative(world, module)),
        index => format!("{}()", module.funcs[index as usize].qualname),
    }
}

/// what a finding says, without where
pub fn message(finding: &Finding) -> String {
    let classes: Vec<String> = finding.classes.iter().map(marked).collect();
    let classes = classes.join(", ");

    match finding.origin.what.as_str() {
        "raise" => format!("uncaught {classes}, raised here"),
        what => format!("uncaught {classes} from {what}"),
    }
}

/// one way out, read from the origin up: `load() ← main() ← cli.py itself`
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

        for way in finding.routes.iter().take(ROUTES) {
            let _ = writeln!(out, "    gets out through {}", route(world, way));
        }
        if finding.routes.len() > ROUTES {
            let _ = writeln!(
                out,
                "    and {} more ways out",
                finding.routes.len() - ROUTES
            );
        }
    }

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
        0 => writeln!(out, "nothing gets out uncaught"),
        1 => writeln!(out, "1 place lets exceptions out uncaught"),
        places => writeln!(out, "{places} places let exceptions out uncaught"),
    };
    let _ = match analysis.complaints.len() {
        0 => Ok(()),
        1 => writeln!(out, "1 silencer needs fixing"),
        silencers => writeln!(out, "{silencers} silencers need fixing"),
    };
    let _ = match world.unlearnt.len() {
        0 => Ok(()),
        1 => writeln!(out, "1 line of knowledge was left out"),
        lines => writeln!(out, "{lines} lines of knowledge were left out"),
    };

    if stats {
        let Stats {
            files,
            functions,
            installed,
            calls,
            calls_placed,
        } = analysis.stats;
        let _ = writeln!(
            out,
            "{files} files, {functions} functions, {calls_placed} of {calls} calls placed, {installed} installed modules read"
        );
    }

    // indented, so nothing that reads `path:line:column:` lines takes them for findings
    if unplaced && !analysis.unplaced.is_empty() {
        let _ = writeln!(out, "calls it couldn't place:");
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

    out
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

#[derive(Serialize)]
struct Report<'a> {
    findings: Vec<Found<'a>>,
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
            named(world, *function),
            classes.join(", ")
        );
    }

    out
}
