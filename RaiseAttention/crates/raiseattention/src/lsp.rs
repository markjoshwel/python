//! the language server: findings as you type, what a call raises when you point at it, and
//! quick fixes that settle a finding
//!
//! there's nothing incremental about it. a change re-reads the changed files and
//! links and flows the whole project again, which takes less time than a keystroke

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::time::Duration;

use lsp_server::{Connection, Message, Notification, Request, Response};
use lsp_types::notification::{
    DidChangeTextDocument, DidCloseTextDocument, DidOpenTextDocument, DidSaveTextDocument,
};
use lsp_types::notification::{Notification as _, PublishDiagnostics};
use lsp_types::request::{CodeActionRequest, HoverRequest, Request as _};
use lsp_types::{
    CodeAction, CodeActionKind, CodeActionOptions, CodeActionOrCommand, CodeActionParams,
    CodeActionProviderCapability, Diagnostic, DiagnosticRelatedInformation, DiagnosticSeverity,
    DocumentChanges, Hover, HoverContents, HoverParams, HoverProviderCapability, Location,
    MarkupContent, MarkupKind, NumberOrString, OneOf, OptionalVersionedTextDocumentIdentifier,
    Position, PublishDiagnosticsParams, Range, ServerCapabilities, TextDocumentEdit,
    TextDocumentSyncCapability, TextDocumentSyncKind, TextEdit, Uri, WorkspaceEdit,
};
use ruff_python_ast::token::TokenKind;
use ruff_python_ast::visitor::{self, Visitor};
use ruff_python_ast::{self as ast, Stmt, StringFlags};
use ruff_python_parser::{Mode, ParseOptions, parse_unchecked};
use ruff_text_size::{Ranged, TextRange};

use crate::extract::extract;
use crate::flow::{Analysis, Finding, analyse};
use crate::ir::Module;
use crate::know::Kind;
use crate::link::Origin;
use crate::report;
use crate::world::{Cache, Config, World, find_root};

/// how long to wait for typing to stop before looking again
const SETTLE: Duration = Duration::from_millis(120);

struct Project {
    world: World,
    analysis: Analysis,
}

/// what the editor said it can take
#[derive(Default)]
struct Client {
    /// code actions as they are, edit and all, and not only as commands
    literals: bool,
    /// an edit for one version of a document, which it won't apply to another
    versioned: bool,
}

impl Client {
    fn of(initialize: &serde_json::Value) -> Client {
        let capabilities = &initialize["capabilities"];
        Client {
            literals: capabilities["textDocument"]["codeAction"]["codeActionLiteralSupport"]
                .is_object(),
            versioned: capabilities["workspace"]["workspaceEdit"]["documentChanges"] == true,
        }
    }
}

#[derive(Default)]
struct Server {
    client: Client,
    /// unsaved text of the files the editor has open
    open: HashMap<PathBuf, String>,
    /// the version of each, so an edit is only applied to the text it was made for
    versions: HashMap<PathBuf, i32>,
    /// one project per root that has a file open
    projects: BTreeMap<PathBuf, Project>,
    cache: Cache,
    /// files we've put diagnostics on, to take them off again
    published: HashSet<PathBuf>,
}

/// serve an editor over stdin and stdout until it says to stop
pub fn serve() -> Result<(), String> {
    let (connection, threads) = Connection::stdio();

    let (id, initialize) = connection
        .initialize_start()
        .map_err(|error| error.to_string())?;
    let client = Client::of(&initialize);

    let capabilities = ServerCapabilities {
        text_document_sync: Some(TextDocumentSyncCapability::Kind(TextDocumentSyncKind::FULL)),
        hover_provider: Some(HoverProviderCapability::Simple(true)),
        // a fix is an edit, never a command, so only an editor that takes those gets them
        code_action_provider: client.literals.then(|| {
            CodeActionProviderCapability::Options(CodeActionOptions {
                code_action_kinds: Some(vec![CodeActionKind::QUICKFIX]),
                ..CodeActionOptions::default()
            })
        }),
        ..ServerCapabilities::default()
    };
    let capabilities = serde_json::to_value(capabilities).map_err(|error| error.to_string())?;
    connection
        .initialize_finish(id, serde_json::json!({ "capabilities": capabilities }))
        .map_err(|error| error.to_string())?;

    let mut server = Server {
        client,
        ..Server::default()
    };
    let mut stale = false;

    loop {
        // while there's a change to look at, only wait as long as it takes typing to settle
        let message = if stale {
            match connection.receiver.recv_timeout(SETTLE) {
                Ok(message) => message,
                Err(error) if error.is_timeout() => {
                    server.look(&connection)?;
                    stale = false;
                    continue;
                }
                Err(_) => break,
            }
        } else {
            match connection.receiver.recv() {
                Ok(message) => message,
                Err(_) => break,
            }
        };

        match message {
            Message::Request(request) => {
                if connection
                    .handle_shutdown(&request)
                    .map_err(|error| error.to_string())?
                {
                    break;
                }
                if stale {
                    server.look(&connection)?;
                    stale = false;
                }

                let response = server.answer(request);
                connection
                    .sender
                    .send(Message::Response(response))
                    .map_err(|error| error.to_string())?;
            }
            Message::Notification(notification) => stale |= server.note(notification),
            Message::Response(_) => {}
        }
    }

    drop(connection);
    threads.join().map_err(|error| error.to_string())
}

impl Server {
    /// take in a notification, and say whether it changed what there is to look at
    fn note(&mut self, notification: Notification) -> bool {
        fn parameters<N: lsp_types::notification::Notification>(
            notification: Notification,
        ) -> Option<N::Params> {
            notification.extract(N::METHOD).ok()
        }

        match notification.method.as_str() {
            DidOpenTextDocument::METHOD => {
                let Some(opened) = parameters::<DidOpenTextDocument>(notification) else {
                    return false;
                };
                if let Some(path) = path_of(&opened.text_document.uri) {
                    self.versions
                        .insert(path.clone(), opened.text_document.version);
                    self.open.insert(path, opened.text_document.text);
                }
            }

            DidChangeTextDocument::METHOD => {
                let Some(mut changed) = parameters::<DidChangeTextDocument>(notification) else {
                    return false;
                };
                // we asked for whole documents, so the last change is the document
                if let (Some(path), Some(change)) = (
                    path_of(&changed.text_document.uri),
                    changed.content_changes.pop(),
                ) {
                    self.versions
                        .insert(path.clone(), changed.text_document.version);
                    self.open.insert(path, change.text);
                }
            }

            DidCloseTextDocument::METHOD => {
                let Some(closed) = parameters::<DidCloseTextDocument>(notification) else {
                    return false;
                };
                if let Some(path) = path_of(&closed.text_document.uri) {
                    self.versions.remove(&path);
                    self.open.remove(&path);
                }
            }

            // a save may be of a file that isn't open, or of the configuration
            DidSaveTextDocument::METHOD => {}

            _ => return false,
        }

        true
    }

    /// read every project with a file open again, and publish what's found
    fn look(&mut self, connection: &Connection) -> Result<(), String> {
        let roots: HashSet<PathBuf> = self.open.keys().map(|path| find_root(path)).collect();
        self.projects.retain(|root, _| roots.contains(root));

        for root in roots {
            // a broken configuration shouldn't take the server down with it
            let config = Config::load(&root).unwrap_or_default();
            let Ok(mut world) =
                World::open(&root, config, &self.open, std::mem::take(&mut self.cache))
            else {
                continue;
            };

            let analysis = analyse(&mut world);
            self.cache = std::mem::take(&mut world.cache);
            self.projects.insert(root, Project { world, analysis });
        }

        let mut diagnostics: HashMap<PathBuf, Vec<Diagnostic>> = HashMap::new();
        for project in self.projects.values() {
            for (path, diagnostic) in project.diagnostics() {
                diagnostics.entry(path).or_default().push(diagnostic);
            }
        }

        // files that had diagnostics and no longer do get an empty list, which clears them
        let stale: Vec<PathBuf> = self
            .published
            .iter()
            .filter(|path| !diagnostics.contains_key(*path))
            .cloned()
            .collect();
        diagnostics.extend(stale.into_iter().map(|path| (path, Vec::new())));
        self.published = diagnostics
            .iter()
            .filter(|(_, found)| !found.is_empty())
            .map(|(path, _)| path.clone())
            .collect();

        for (path, diagnostics) in diagnostics {
            let Some(uri) = uri_of(&path) else {
                continue;
            };

            let parameters = PublishDiagnosticsParams {
                uri,
                diagnostics,
                version: None,
            };
            let notification = Notification::new(PublishDiagnostics::METHOD.into(), parameters);
            connection
                .sender
                .send(Message::Notification(notification))
                .map_err(|error| error.to_string())?;
        }

        Ok(())
    }

    fn answer(&self, request: Request) -> Response {
        let id = request.id.clone();

        let invalid = |id, error| {
            Response::new_err(
                id,
                lsp_server::ErrorCode::InvalidParams as i32,
                format!("{error:?}"),
            )
        };

        match request.method.as_str() {
            HoverRequest::METHOD => match request.extract::<HoverParams>(HoverRequest::METHOD) {
                Ok((id, hover)) => Response::new_ok(id, self.hover(&hover)),
                Err(error) => invalid(id, error),
            },
            CodeActionRequest::METHOD => {
                match request.extract::<CodeActionParams>(CodeActionRequest::METHOD) {
                    Ok((id, asked)) => Response::new_ok(id, self.code_actions(&asked)),
                    Err(error) => invalid(id, error),
                }
            }
            method => Response::new_err(
                id,
                lsp_server::ErrorCode::MethodNotFound as i32,
                format!("no {method} here"),
            ),
        }
    }

    /// what the call, raise or def under the cursor raises
    fn hover(&self, hover: &HoverParams) -> Option<Hover> {
        let path = path_of(&hover.text_document_position_params.text_document.uri)?;
        let project = self.projects.get(&find_root(&path))?;
        let module = project
            .world
            .modules
            .iter()
            .take(project.world.own)
            .find(|module| module.path == path)?;
        let offset = offset_of(module, hover.text_document_position_params.position);

        let inside =
            |range: TextRange| range.start().to_u32() <= offset && offset <= range.end().to_u32();
        let here = |function: crate::link::FnRef| {
            std::ptr::eq(&*project.world.modules[function.module as usize], &**module)
        };

        // the smallest place around the cursor, as calls nest
        let sites = project
            .analysis
            .sites
            .iter()
            .filter(|site| here(site.origin.function) && inside(site.origin.at));
        if let Some(site) = sites.min_by_key(|site| site.origin.at.len()) {
            let classes: Vec<String> = site
                .classes
                .iter()
                .map(|class| format!("`{}`", report::marked(class)))
                .collect();
            let mut text = format!("{} raises {}", site.origin.what, classes.join(", "));

            let finding = project.analysis.findings.iter().find(|finding| {
                finding.origin.at == site.origin.at
                    && finding.origin.function == site.origin.function
            });
            match finding {
                Some(finding) => {
                    for way in &finding.routes {
                        text.push_str(&format!(
                            "\n\ngets out through {}",
                            report::route(&project.world, way)
                        ));
                    }
                }
                None => text.push_str("\n\ncaught, declared or allowed on every way out"),
            }

            return Some(markdown(text, range_of(module, site.origin.at)));
        }

        let (function, leaves) = project.analysis.leaves.iter().find(|(function, _)| {
            here(**function)
                && function.index != 0
                && inside(module.funcs[function.index as usize].def)
        })?;
        if leaves.is_empty() {
            return None;
        }

        let classes: Vec<String> = leaves
            .iter()
            .map(|class| format!("`{}`", report::marked(class)))
            .collect();
        let text = format!(
            "{} lets out {}",
            report::named(&project.world, *function),
            classes.join(", ")
        );

        Some(markdown(
            text,
            range_of(module, module.funcs[function.index as usize].def),
        ))
    }

    /// quick fixes for the findings the editor has in hand: the diagnostics it sent, or if
    /// it sent none, those in the range it asked about
    fn code_actions(&self, asked: &CodeActionParams) -> Vec<CodeActionOrCommand> {
        // every fix is a quick fix, so an editor that asks for only some other kind gets none
        let wanted = asked.context.only.as_ref().is_none_or(|kinds| {
            kinds
                .iter()
                .any(|kind| kind.as_str().is_empty() || *kind == CodeActionKind::QUICKFIX)
        });
        if !self.client.literals || !wanted {
            return Vec::new();
        }

        let Some(path) = path_of(&asked.text_document.uri) else {
            return Vec::new();
        };
        let Some(project) = self.projects.get(&find_root(&path)) else {
            return Vec::new();
        };
        let Some(here) = project
            .world
            .modules
            .iter()
            .take(project.world.own)
            .position(|module| module.path == path)
        else {
            return Vec::new();
        };

        let overlaps = |a: Range, b: Range| {
            let at = |position: Position| (position.line, position.character);
            at(a.start) <= at(b.end) && at(b.start) <= at(a.end)
        };

        let mut actions = Vec::new();
        for finding in &project.analysis.findings {
            if finding.origin.function.module as usize != here {
                continue;
            }

            // what the editor has is what it's answered with. a diagnostic of an older text
            // matches nothing here, so gets no fix that would land in the wrong place
            let ours = project.diagnostic(finding);
            let theirs = match asked.context.diagnostics.is_empty() {
                true if overlaps(ours.range, asked.range) => ours,
                true => continue,
                false => match asked.context.diagnostics.iter().find(|sent| {
                    sent.source == ours.source
                        && sent.range == ours.range
                        && sent.message == ours.message
                }) {
                    Some(sent) => sent.clone(),
                    None => continue,
                },
            };

            for fix in project.fixes(finding) {
                let module = &project.world.modules[fix.module];
                let uri = match fix.module == here {
                    true => Some(asked.text_document.uri.clone()),
                    false => uri_of(&module.path),
                };
                let Some(uri) = uri else {
                    continue;
                };

                let edits = vec![edit(module, &fix.text)];
                let change = match self.client.versioned {
                    true => WorkspaceEdit {
                        document_changes: Some(DocumentChanges::Edits(vec![TextDocumentEdit {
                            // a file that isn't open has no version, and is edited on disk
                            text_document: OptionalVersionedTextDocumentIdentifier {
                                uri,
                                version: self.versions.get(&module.path).copied(),
                            },
                            edits: edits.into_iter().map(OneOf::Left).collect(),
                        }])),
                        ..WorkspaceEdit::default()
                    },
                    false => WorkspaceEdit {
                        changes: Some(HashMap::from([(uri, edits)])),
                        ..WorkspaceEdit::default()
                    },
                };

                actions.push(CodeActionOrCommand::CodeAction(CodeAction {
                    title: fix.title,
                    kind: Some(CodeActionKind::QUICKFIX),
                    diagnostics: fix.whole.then(|| vec![theirs.clone()]),
                    edit: Some(change),
                    ..CodeAction::default()
                }));
            }
        }

        actions
    }
}

impl Project {
    fn diagnostics(&self) -> Vec<(PathBuf, Diagnostic)> {
        let mut diagnostics = Vec::new();

        for finding in &self.analysis.findings {
            let module = &self.world.modules[finding.origin.function.module as usize];
            diagnostics.push((module.path.clone(), self.diagnostic(finding)));
        }

        for complaint in &self.analysis.complaints {
            let module = &self.world.modules[complaint.module as usize];

            let diagnostic = Diagnostic {
                range: range_of(module, complaint.at),
                severity: Some(DiagnosticSeverity::WARNING),
                source: Some("raiseattention".into()),
                message: complaint.message.clone(),
                ..Diagnostic::default()
            };
            diagnostics.push((module.path.clone(), diagnostic));
        }

        // knowledge left out, on the whole line of the file it's in
        for unlearnt in &self.world.unlearnt {
            let line = unlearnt.line.saturating_sub(1) as u32;
            let diagnostic = Diagnostic {
                range: Range {
                    start: Position { line, character: 0 },
                    end: Position {
                        line: line + 1,
                        character: 0,
                    },
                },
                severity: Some(DiagnosticSeverity::WARNING),
                source: Some("raiseattention".into()),
                message: unlearnt.message.clone(),
                ..Diagnostic::default()
            };
            diagnostics.push((unlearnt.path.clone(), diagnostic));
        }

        diagnostics
    }

    /// a finding as the editor is shown it, in the file it starts in
    fn diagnostic(&self, finding: &Finding) -> Diagnostic {
        let module = &self.world.modules[finding.origin.function.module as usize];

        {
            let severity = match finding.classes.iter().map(|class| class.kind).min() {
                Some(Kind::Condition) | None => DiagnosticSeverity::WARNING,
                Some(Kind::Maybe) => DiagnosticSeverity::INFORMATION,
                Some(Kind::Bug) => DiagnosticSeverity::HINT,
            };

            // the first way out, a function at a time, for the editor to jump along
            let related = finding
                .routes
                .first()
                .into_iter()
                .flatten()
                .rev()
                .filter_map(|function| {
                    let module = &self.world.modules[function.module as usize];
                    let range = range_of(module, module.funcs[function.index as usize].def);

                    Some(DiagnosticRelatedInformation {
                        location: Location {
                            uri: uri_of(&module.path)?,
                            range,
                        },
                        message: format!(
                            "gets out through {}",
                            report::named(&self.world, *function)
                        ),
                    })
                });

            let ways: Vec<String> = finding
                .routes
                .iter()
                .take(3)
                .map(|way| report::route(&self.world, way))
                .collect();
            let hint = finding
                .origin
                .hint
                .as_ref()
                .map_or(String::new(), |hint| format!("\n{hint}"));
            let message = format!(
                "{}{hint}\ngets out through {}",
                report::message(finding),
                ways.join("\nand through ")
            );

            Diagnostic {
                range: range_of(module, finding.origin.at),
                severity: Some(severity),
                code: finding
                    .classes
                    .first()
                    .map(|class| NumberOrString::String(class.class.clone())),
                source: Some("raiseattention".into()),
                message,
                related_information: Some(related.collect()),
                ..Diagnostic::default()
            }
        }
    }

    /// the ways to settle a finding, each as the whole new text of one file: declaring it on
    /// a way out first, as that makes it part of a contract, and ignoring it last
    fn fixes(&self, finding: &Finding) -> Vec<Fix> {
        let mut fixes = Vec::new();

        // the roots in the order the message has their ways out, as many as it tells
        let mut roots = Vec::new();
        for route in &finding.routes {
            if let Some(root) = route.first()
                && !roots.contains(root)
            {
                roots.push(*root);
            }
        }

        for root in roots.into_iter().take(3) {
            let Some((_, classes)) = finding.roots.iter().find(|(other, _)| *other == root) else {
                continue;
            };
            let names = names(classes.iter().map(|class| class.class.as_str()));
            let module = &self.world.modules[root.module as usize];
            let Some(text) = declare(module, root.index as usize, &names) else {
                continue;
            };

            let whose = match root.index {
                0 => report::relative(&self.world, module),
                _ => format!("{}()", module.funcs[root.index as usize].qualname),
            };
            fixes.push(Fix {
                title: format!("declare {} in {whose}'s docstring", names.join(", ")),
                module: root.module as usize,
                text,
                whole: finding.roots.len() == 1,
            });
        }

        let names = names(finding.classes.iter().map(|class| class.class.as_str()));
        let module = finding.origin.function.module as usize;
        if let Some((title, text)) = ignore(&self.world.modules[module], &finding.origin, &names) {
            fixes.push(Fix {
                title,
                module,
                text,
                whole: true,
            });
        }

        fixes
    }
}

/// a way to settle a finding
struct Fix {
    title: String,
    /// the file it changes, and the whole of its new text
    module: usize,
    text: String,
    /// whether the finding is gone after it, and not only from one way out of several
    whole: bool,
}

/// the names a silencer is written with: the last part of each class, once each
fn names<'a>(classes: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for class in classes {
        let name = class.rsplit('.').next().unwrap_or(class);
        if !names.iter().any(|other| other == name) {
            names.push(name.into());
        }
    }
    names
}

/// the source with a range of it replaced
fn splice(source: &str, start: usize, end: usize, text: &str) -> String {
    format!("{}{text}{}", &source[..start], &source[end..])
}

/// whether python reads new text at least as well as it read the old: a fix may be offered
/// in a file that's half typed, but mustn't break it further
fn parses_as_well(old: &str, new: &str) -> bool {
    let errors = |text: &str| {
        parse_unchecked(text, ParseOptions::from(Mode::Module))
            .errors()
            .len()
    };
    errors(new) <= errors(old)
}

/// the one edit that turns a module's text into new text, from where they first differ to
/// where they last do
fn edit(module: &Module, new: &str) -> TextEdit {
    let old = module.source.as_str();

    let mut start = old
        .bytes()
        .zip(new.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    while !old.is_char_boundary(start) || !new.is_char_boundary(start) {
        start -= 1;
    }

    let room = (old.len() - start).min(new.len() - start);
    let mut end = old
        .bytes()
        .rev()
        .zip(new.bytes().rev())
        .take(room)
        .take_while(|(a, b)| a == b)
        .count();
    while !old.is_char_boundary(old.len() - end) || !new.is_char_boundary(new.len() - end) {
        end -= 1;
    }

    TextEdit {
        range: Range {
            start: position_of(module, start as u32),
            end: position_of(module, (old.len() - end) as u32),
        },
        new_text: new[start..new.len() - end].into(),
    }
}

/// the placeholder for what a person has to say in their own words
const WHY: &str = "why";
const WHEN: &str = "when";

/// add the names to an ignore comment on the lines of the place, or write one, so the
/// checker reads it there: a title, and the module's new text
fn ignore(module: &Module, origin: &Origin, names: &[String]) -> Option<(String, String)> {
    let source = module.source.as_str();
    let lines = crate::flow::lines(module, origin.at, origin.statement);

    // one that's already on the place's lines is added to, not written again. one without
    // its brackets is told off already, and gets them
    let existing = module
        .ignores
        .range(lines.clone())
        .min_by_key(|(_, ignore)| ignore.bare);

    let (line, title, text) = match existing {
        Some((line, ignore)) => {
            let missing: Vec<&str> = names
                .iter()
                .map(String::as_str)
                .filter(|name| !ignore.classes.iter().any(|class| class == name))
                .collect();
            if missing.is_empty() {
                return None;
            }
            let missing = missing.join(", ");

            let start = ignore.at.start().to_usize();
            let comment = &source[start..ignore.at.end().to_usize()];
            let (at, insert) = if ignore.bare {
                let after = comment.to_ascii_lowercase().find("ignore")? + "ignore".len();
                let why = match comment[after..].trim().is_empty() {
                    true => format!(" {WHY}"),
                    false => String::new(),
                };
                (start + after, format!("[{missing}]{why}"))
            } else {
                // the checker reads from the first `[` to the first `]` after it
                let open = comment.find('[')?;
                let close = open + comment[open..].find(']')?;
                let inside = comment[open + 1..close].trim_end();
                let separator = match inside.trim_start() {
                    "" => "",
                    listed if listed.ends_with(',') => " ",
                    _ => ", ",
                };
                (
                    start + open + 1 + inside.len(),
                    format!("{separator}{missing}"),
                )
            };

            (
                *line,
                format!("add {missing} to the ignore here"),
                splice(source, at, at, &insert),
            )
        }

        None => {
            let parsed = parse_unchecked(source, ParseOptions::from(Mode::Module));

            // where a comment can't go: inside a string, or an f-string with its fields
            let mut strings = Vec::new();
            let mut opened = Vec::new();
            for token in parsed.tokens().iter() {
                match token.kind() {
                    TokenKind::String => strings.push(token.range()),
                    TokenKind::FStringStart | TokenKind::TStringStart => opened.push(token.start()),
                    TokenKind::FStringEnd | TokenKind::TStringEnd => {
                        if let Some(start) = opened.pop()
                            && opened.is_empty()
                        {
                            strings.push(TextRange::new(start, token.end()));
                        }
                    }
                    _ => {}
                }
            }

            let written = format!("# ra: ignore[{}] {WHY}", names.join(", "));

            // the first of the place's lines that can end in a comment the checker reads
            let fitted = lines.into_iter().find_map(|line| {
                let start = module.lines[line as usize] as usize;
                let mut end = module
                    .lines
                    .get(line as usize + 1)
                    .map_or(source.len(), |next| *next as usize - 1);
                if source[..end].ends_with('\r') {
                    end -= 1;
                }

                let comment = parsed.tokens().iter().find(|token| {
                    token.kind() == TokenKind::Comment
                        && (start..end).contains(&token.start().to_usize())
                });

                match comment {
                    // the checker only reads a comment that starts with its directive, so
                    // that goes first and what was there becomes part of the reason. a
                    // directive of ours, or a type comment, has to stay first, so the line
                    // is no good
                    Some(comment) => {
                        let text = source[comment.range()]
                            .trim_start_matches('#')
                            .trim()
                            .to_ascii_lowercase();
                        let first = ["ra:", "raiseattention:", "type:"]
                            .iter()
                            .any(|prefix| text.starts_with(prefix));
                        let at = comment.start().to_usize();
                        (!first).then(|| (line, splice(source, at, at, &format!("{written}  "))))
                    }

                    None => {
                        let inside = strings.iter().any(|string| {
                            string.start().to_usize() < end && end < string.end().to_usize()
                        });
                        let code = start + source[start..end].trim_end().len();
                        let continued = source[..code].ends_with('\\');
                        (!inside && !continued && code > start)
                            .then(|| (line, splice(source, code, end, &format!("  {written}"))))
                    }
                }
            })?;

            (
                fitted.0,
                format!("ignore {} here", names.join(", ")),
                fitted.1,
            )
        }
    };

    // as the checker will read it: on that line, with every name, and nothing broken
    let read = extract(
        &module.name,
        &module.path,
        text.clone(),
        module.external,
        module.depth,
    );
    let ignored = read.ignores.get(&line).is_some_and(|ignore| {
        !ignore.bare && names.iter().all(|name| ignore.classes.contains(name))
    });
    (ignored && parses_as_well(source, &text)).then_some((title, text))
}

/// add the names to the raises of a function's docstring, or of the module's for function
/// 0, writing the section or the docstring if there isn't one: the module's new text
fn declare(module: &Module, index: usize, names: &[String]) -> Option<String> {
    /// the def whose name is at a place
    struct Def<'a> {
        name: TextRange,
        found: Option<&'a ast::StmtFunctionDef>,
    }
    impl<'a> Visitor<'a> for Def<'a> {
        fn visit_stmt(&mut self, stmt: &'a Stmt) {
            if let Stmt::FunctionDef(def) = stmt
                && def.name.range() == self.name
            {
                self.found = Some(def);
            }
            if self.found.is_none() {
                visitor::walk_stmt(self, stmt);
            }
        }
    }

    let source = module.source.as_str();
    let parsed = parse_unchecked(source, ParseOptions::from(Mode::Module));
    let ast::Mod::Module(tree) = parsed.syntax() else {
        return None;
    };
    let body = match index {
        0 => &tree.body[..],
        _ => {
            let mut def = Def {
                name: module.funcs.get(index)?.def,
                found: None,
            };
            def.visit_body(&tree.body);
            &def.found?.body[..]
        }
    };

    // the body's indentation, which a docstring keeps to. a body on the def's own line has
    // no room for one
    let first = body.first()?;
    let start = first.start().to_usize();
    let line = source[..start].rfind('\n').map_or(0, |newline| newline + 1);
    let indent = &source[line..start];
    if !indent
        .chars()
        .all(|character| character == ' ' || character == '\t')
    {
        return None;
    }
    let newline = match source.contains("\r\n") {
        true => "\r\n",
        false => "\n",
    };

    let string = match first {
        Stmt::Expr(statement) => match statement.value.as_ref() {
            ast::Expr::StringLiteral(string) => Some(string),
            _ => None,
        },
        _ => None,
    };

    let text = match string {
        Some(string) => {
            if string.value.is_implicit_concatenated() {
                return None;
            }
            let part = string.value.iter().next()?;
            if !part.flags.is_triple_quoted() || part.flags.is_unclosed() {
                return None;
            }

            // edited as it's written, so only where that's what python reads
            let range = part.content_range();
            let written = &source[range];
            if written.replace("\r\n", "\n") != part.value.replace("\r\n", "\n") {
                return None;
            }

            let content = declared_in(written, indent, names, newline)?;
            splice(
                source,
                range.start().to_usize(),
                range.end().to_usize(),
                &content,
            )
        }

        // a docstring of nothing but what the person chose to declare
        None => {
            let mut lines = vec![format!("{indent}\"\"\"")];
            lines.extend(section(Style::Meadow, indent, names));
            lines.push(format!("{indent}\"\"\""));
            let docstring = lines.join(newline) + newline;
            splice(source, line, line, &docstring)
        }
    };

    // as the checker will read it: the same functions, this one declaring every name
    let read = extract(
        &module.name,
        &module.path,
        text.clone(),
        module.external,
        module.depth,
    );
    let declared = read.funcs.len() == module.funcs.len()
        && read.funcs.get(index).is_some_and(|function| {
            function.qualname == module.funcs[index].qualname
                && names.iter().all(|name| function.declared.contains(name))
        });
    (declared && parses_as_well(source, &text)).then_some(text)
}

/// the docstring formats the checker reads
#[derive(Clone, Copy, PartialEq)]
enum Style {
    Meadow,
    Google,
    Numpy,
    Sphinx,
}

/// a raises section, or for sphinx its fields, with a placeholder for when each is raised
fn section(style: Style, margin: &str, names: &[String]) -> Vec<String> {
    let mut lines = match style {
        Style::Meadow => vec![format!("{margin}raises:")],
        Style::Google => vec![format!("{margin}Raises:")],
        Style::Numpy => vec![format!("{margin}Raises"), format!("{margin}------")],
        Style::Sphinx => Vec::new(),
    };
    let lead = match style {
        Style::Meadow | Style::Google => format!("{margin}    "),
        Style::Numpy | Style::Sphinx => margin.into(),
    };
    lines.extend(entries(style, &lead, names));
    lines
}

/// the entries for the names, each starting at `lead`: a section's members, or sphinx's
/// fields
fn entries(style: Style, lead: &str, names: &[String]) -> Vec<String> {
    let mut lines = Vec::new();
    for name in names {
        match style {
            Style::Meadow => {
                lines.push(format!("{lead}`{name}`"));
                lines.push(format!("{lead}    {WHEN}"));
            }
            Style::Google => lines.push(format!("{lead}{name}: {WHEN}")),
            Style::Numpy => {
                lines.push(format!("{lead}{name}"));
                lines.push(format!("{lead}    {WHEN}"));
            }
            Style::Sphinx => lines.push(format!("{lead}:raises {name}: {WHEN}")),
        }
    }
    lines
}

/// a docstring's text as written, with the names added to its raises, or with a raises
/// section added in the style the rest of it is in. `indent` is its statement's
fn declared_in(content: &str, indent: &str, names: &[String], newline: &str) -> Option<String> {
    let lines: Vec<&str> = content
        .split('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line))
        .collect();
    let blank = |line: &str| line.trim().is_empty();
    let depth = |line: &str| line.len() - line.trim_start().len();
    let lead = |line: &'_ str| line[..depth(line)].to_string();
    let dashes = |line: &str| {
        let text = line.trim();
        !text.is_empty() && text.chars().all(|character| character == '-')
    };

    let names: Vec<String> = names
        .iter()
        .filter(|name| !crate::docstring::declared(content).contains(name))
        .cloned()
        .collect();
    if names.is_empty() {
        return None;
    }

    // nothing written yet: the section is the whole of it
    if lines.iter().all(|line| blank(line)) {
        let mut out = vec![String::new()];
        out.extend(section(Style::Meadow, indent, &names));
        out.push(indent.into());
        return Some(out.join(newline));
    }

    // its own indentation, from the lines after the first, or its statement's if there are
    // none
    let margin = lines
        .iter()
        .skip(1)
        .filter(|line| !blank(line))
        .min_by_key(|line| depth(line))
        .map_or(indent.to_string(), |line| lead(line));
    let last = lines.iter().rposition(|line| !blank(line))?;

    // the last line of what's under the line at `header`, by indentation
    let under = |header: usize| {
        let mut end = header;
        for (index, line) in lines.iter().enumerate().skip(header + 1) {
            if blank(line) {
                continue;
            }
            if depth(line) <= depth(lines[header]) {
                break;
            }
            end = index;
        }
        end
    };

    let header = lines.iter().position(|line| {
        line.trim()
            .to_lowercase()
            .strip_prefix("raises")
            .is_some_and(|after| after.is_empty() || after.starts_with(':'))
    });
    let field = lines.iter().rposition(|line| {
        let text = line.trim_start();
        text.starts_with(":raises ") || text.starts_with(":raise ")
    });

    // where the new lines go, and what they are
    let (at, new): (usize, Vec<String>) = if let Some(field) = field {
        (
            under(field) + 1,
            entries(Style::Sphinx, &lead(lines[field]), &names),
        )
    } else if let Some(header) = header {
        let own = lead(lines[header]);
        let numpy = lines
            .get(header + 1)
            .is_some_and(|line| dashes(line) && depth(line) == own.len());

        if numpy {
            // to the next underlined header, or anything further out
            let mut end = header + 1;
            for index in header + 2..lines.len() {
                let line = lines[index];
                if blank(line) {
                    continue;
                }
                let underlined = lines
                    .get(index + 1)
                    .is_some_and(|next| dashes(next) && depth(next) == depth(line));
                if depth(line) < own.len() || (depth(line) == own.len() && underlined) {
                    break;
                }
                end = index;
            }
            (end + 1, entries(Style::Numpy, &own, &names))
        } else {
            // meadow's one declaration after the colon would take another below it for its
            // description
            let text = lines[header].trim();
            if !text["raises".len()..]
                .trim_start_matches(':')
                .trim()
                .is_empty()
            {
                return None;
            }

            let end = under(header);
            let member = lines[header + 1..=end].iter().find(|line| !blank(line));
            let meadow = match member {
                Some(member) => member.trim_start().starts_with('`'),
                None => text.starts_with('r'),
            };
            // in line with the entries there are, or a level in from the header
            let entry = member.map_or(format!("{own}    "), |member| lead(member));
            let style = match meadow {
                true => Style::Meadow,
                false => Style::Google,
            };
            (end + 1, entries(style, &entry, &names))
        }
    } else {
        let at_margin = |line: &str| !blank(line) && depth(line) == margin.len();
        let underlined = |index: usize| {
            lines.get(index + 1).is_some_and(|next| {
                dashes(next) && depth(next) == depth(lines[index]) && !dashes(lines[index])
            })
        };
        let named = |line: &str| line.trim().trim_end_matches(':').to_lowercase();

        let sphinx = lines.iter().rposition(|line| {
            let text = line.trim_start();
            [":param", ":type", ":return", ":rtype", ":yield", ":raise"]
                .iter()
                .any(|field| text.starts_with(field))
        });
        let numpy = (0..lines.len()).any(|index| !blank(lines[index]) && underlined(index));
        let google = lines.iter().filter(|line| at_margin(line)).any(|line| {
            GOOGLE_BEFORE
                .iter()
                .chain(GOOGLE_LATER)
                .any(|header| line.trim() == format!("{}:", capitalised(header)))
        });

        // where the headers of some names are, in order
        let headers = |wanted: &[&str], numpy: bool| -> Vec<usize> {
            (0..lines.len())
                .filter(|index| {
                    let line = lines[*index];
                    let header = match numpy {
                        true => underlined(*index),
                        false => {
                            at_margin(line)
                                && line.trim().split_once(':').is_some_and(|(_, after)| {
                                    after.trim().is_empty() || after.trim().starts_with('`')
                                })
                        }
                    };
                    let name = line.trim().split_once(':').map_or(line, |(name, _)| name);
                    header && wanted.contains(&named(name).as_str())
                })
                .collect()
        };

        // a new section is set off by a blank line: before it when it goes after something,
        // after it when it goes before something
        let before = |index: usize, style: Style| {
            let mut new = section(style, &margin, &names);
            new.push(String::new());
            (index, new)
        };
        let after = |index: usize, style: Style| {
            let mut new = vec![String::new()];
            new.extend(section(style, &margin, &names));
            (index + 1, new)
        };

        if let Some(sphinx) = sphinx {
            (
                under(sphinx) + 1,
                entries(Style::Sphinx, &lead(lines[sphinx]), &names),
            )
        } else if numpy {
            match headers(NUMPY_LATER, true).first() {
                Some(later) => before(*later, Style::Numpy),
                None => after(last, Style::Numpy),
            }
        } else if google {
            match (
                headers(GOOGLE_BEFORE, false).last().copied(),
                headers(GOOGLE_LATER, false).first().copied(),
            ) {
                (Some(earlier), _) => after(under(earlier), Style::Google),
                (None, Some(later)) => before(later, Style::Google),
                (None, None) => after(last, Style::Google),
            }
        } else {
            // meadow's order: what comes in, then raises, yields and returns, with usage
            // before or after them all
            match (
                headers(&["yields", "returns"], false).first().copied(),
                headers(MEADOW_BEFORE, false).last().copied(),
                headers(&["usage", "example", "examples"], false)
                    .first()
                    .copied(),
            ) {
                (Some(later), ..) => before(later, Style::Meadow),
                (None, Some(earlier), _) => after(under(earlier), Style::Meadow),
                (None, None, Some(later)) => before(later, Style::Meadow),
                (None, None, None) => after(last, Style::Meadow),
            }
        }
    };

    let mut out: Vec<String> = lines.iter().map(|line| line.to_string()).collect();
    let end = at == out.len();
    out.splice(at..at, new);
    // the closing quotes were on the last line of text, and go on one of their own
    if end {
        out.push(indent.into());
    }
    Some(out.join(newline))
}

/// google's headers of what comes before raises, and after it
const GOOGLE_BEFORE: &[&str] = &[
    "args",
    "arguments",
    "parameters",
    "params",
    "keyword args",
    "keyword arguments",
    "other parameters",
    "attributes",
    "returns",
    "return",
    "yields",
    "yield",
];
const GOOGLE_LATER: &[&str] = &[
    "examples",
    "example",
    "note",
    "notes",
    "todo",
    "see also",
    "warns",
    "warning",
    "warnings",
    "references",
];
/// numpy's headers of what comes after raises
const NUMPY_LATER: &[&str] = &[
    "warns",
    "warnings",
    "see also",
    "notes",
    "references",
    "examples",
];
/// meadow's headers of what comes in, before raises
const MEADOW_BEFORE: &[&str] = &[
    "attributes",
    "arguments",
    "parameters",
    "functions",
    "methods",
];

fn capitalised(text: &str) -> String {
    let mut characters = text.chars();
    characters.next().map_or(String::new(), |first| {
        first.to_uppercase().chain(characters).collect()
    })
}

fn markdown(text: String, range: Range) -> Hover {
    Hover {
        contents: HoverContents::Markup(MarkupContent {
            kind: MarkupKind::Markdown,
            value: text,
        }),
        range: Some(range),
    }
}

/// an offset as the protocol counts: lines from 0, columns in utf-16 units
fn position_of(module: &Module, offset: u32) -> Position {
    let line = module.line(offset);
    let start = module.lines[line as usize] as usize;
    let end = (offset as usize).min(module.source.len());
    let column = module
        .source
        .get(start..end)
        .map_or(0, |text| text.encode_utf16().count());

    Position {
        line,
        character: column as u32,
    }
}

fn range_of(module: &Module, range: TextRange) -> Range {
    Range {
        start: position_of(module, range.start().to_u32()),
        end: position_of(module, range.end().to_u32()),
    }
}

fn offset_of(module: &Module, position: Position) -> u32 {
    let Some(start) = module.lines.get(position.line as usize).copied() else {
        return module.source.len() as u32;
    };

    let mut units = 0;
    for (index, character) in module.source[start as usize..].char_indices() {
        if units >= position.character || character == '\n' {
            return start + index as u32;
        }
        units += character.len_utf16() as u32;
    }

    module.source.len() as u32
}

/// the file a `file://` uri names, as the world knows it
fn path_of(uri: &Uri) -> Option<PathBuf> {
    let encoded = uri.as_str().strip_prefix("file://")?;

    let mut bytes = Vec::new();
    let mut rest = encoded.bytes();
    while let Some(byte) = rest.next() {
        match byte {
            b'%' => {
                let digits = [rest.next()?, rest.next()?];
                bytes.push(u8::from_str_radix(std::str::from_utf8(&digits).ok()?, 16).ok()?);
            }
            byte => bytes.push(byte),
        }
    }

    let path = String::from_utf8(bytes).ok()?;
    // file:///C:/project is C:/project
    let path = if path.as_bytes().get(2) == Some(&b':') {
        &path[1..]
    } else {
        &path[..]
    };
    let path = PathBuf::from(path);

    Some(path.canonicalize().unwrap_or(path))
}

fn uri_of(path: &Path) -> Option<Uri> {
    // windows canonicalises to `\\?\C:\...` and `\\?\UNC\server\...`, which no editor writes
    let text = path.to_str()?;
    let text = match text.strip_prefix(r"\\?\") {
        Some(unc) if unc.starts_with(r"UNC\") => format!(r"\\{}", &unc[4..]),
        Some(disk) => disk.into(),
        None => text.into(),
    };
    let text = text.replace('\\', "/");
    let mut encoded = String::from("file://");
    if !text.starts_with('/') {
        encoded.push('/');
    }

    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' | b':' => {
                encoded.push(byte as char)
            }
            byte => encoded.push_str(&format!("%{byte:02X}")),
        }
    }

    Uri::from_str(&encoded).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_survive_the_trip_through_a_uri() {
        // the file is there, as an editor's always is, so it canonicalises as the world's do
        let directory = std::env::temp_dir().join("raiseattention a project");
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("naïve file.py");
        std::fs::write(&path, "").unwrap();
        let path = path.canonicalize().unwrap();
        let uri = uri_of(&path).unwrap();

        assert!(
            uri.as_str()
                .contains("raiseattention%20a%20project/na%C3%AFve%20file.py")
        );
        assert!(!uri.as_str().contains("%3F"));
        assert_eq!(path_of(&uri), Some(path));
    }

    #[test]
    fn raises_are_declared_in_the_docstring_s_own_style() {
        let declare = |content: &str| {
            let declared = declared_in(content, "    ", &["OSError".into()], "\n").unwrap();
            assert!(
                crate::docstring::declared(&declared).contains(&"OSError".to_string()),
                "{declared}"
            );
            declared
        };

        // numpy, before what comes after raises
        assert_eq!(
            declare(
                "Open it.\n\n    Returns\n    -------\n    int\n        The file.\n\n    Examples\n    --------\n    >>> main()\n    "
            ),
            "Open it.\n\n    Returns\n    -------\n    int\n        The file.\n\n    Raises\n    ------\n    OSError\n        when\n\n    Examples\n    --------\n    >>> main()\n    "
        );
        assert_eq!(
            declare(
                "Open it.\n\n    Raises\n    ------\n    ValueError\n        If bad.\n\n    Notes\n    -----\n    None.\n    "
            ),
            "Open it.\n\n    Raises\n    ------\n    ValueError\n        If bad.\n    OSError\n        when\n\n    Notes\n    -----\n    None.\n    "
        );

        // sphinx, after its fields
        assert_eq!(
            declare("Open it.\n\n    :param path: where\n    :returns: the file\n    "),
            "Open it.\n\n    :param path: where\n    :returns: the file\n    :raises OSError: when\n    "
        );
        assert_eq!(
            declare("Open it.\n\n    :raises ValueError: if bad\n    "),
            "Open it.\n\n    :raises ValueError: if bad\n    :raises OSError: when\n    "
        );

        // google's own section, two spaces in, and the closing quotes on the last line
        assert_eq!(
            declare("Open it.\n\n    Raises:\n      ValueError: if bad."),
            "Open it.\n\n    Raises:\n      ValueError: if bad.\n      OSError: when\n    "
        );

        // meadow, with nothing but usage
        assert_eq!(
            declare("\n    open it\n\n    usage:\n        main()\n    "),
            "\n    open it\n\n    raises:\n        `OSError`\n            when\n\n    usage:\n        main()\n    "
        );
    }

    #[test]
    fn a_docstring_it_cant_add_to_cleanly_is_left_alone() {
        // meadow's one declaration after the colon would take another for its description
        assert_eq!(
            declared_in(
                "\n    raises: `KeyError`\n        if missing\n    ",
                "    ",
                &["OSError".into()],
                "\n"
            ),
            None
        );
        // already there
        assert_eq!(
            declared_in(
                "\n    raises:\n        `OSError`\n    ",
                "    ",
                &["OSError".into()],
                "\n"
            ),
            None
        );
    }

    #[test]
    fn positions_count_in_utf16() {
        let source = "x = '🙂'; y()\nz()\n";
        let module =
            crate::extract::extract("module", Path::new("module.py"), source.into(), false, 0);
        let call = source.find("y()").unwrap() as u32;

        // the emoji is four bytes, one character and two utf-16 units
        assert_eq!(
            position_of(&module, call),
            Position {
                line: 0,
                character: 10
            }
        );
        assert_eq!(
            offset_of(
                &module,
                Position {
                    line: 0,
                    character: 10
                }
            ),
            call
        );
        assert_eq!(
            offset_of(
                &module,
                Position {
                    line: 1,
                    character: 0
                }
            ),
            source.find("z()").unwrap() as u32
        );
    }
}
