//! the language server: findings as you type, and what a call raises when you point at it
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
use lsp_types::request::{HoverRequest, Request as _};
use lsp_types::{
    Diagnostic, DiagnosticRelatedInformation, DiagnosticSeverity, Hover, HoverContents,
    HoverParams, HoverProviderCapability, Location, MarkupContent, MarkupKind, NumberOrString,
    Position, PublishDiagnosticsParams, Range, ServerCapabilities, TextDocumentSyncCapability,
    TextDocumentSyncKind, Uri,
};
use ruff_text_size::TextRange;

use crate::flow::{Analysis, analyse};
use crate::ir::Module;
use crate::know::Kind;
use crate::report;
use crate::world::{Cache, Config, World, find_root};

/// how long to wait for typing to stop before looking again
const SETTLE: Duration = Duration::from_millis(120);

struct Project {
    world: World,
    analysis: Analysis,
}

#[derive(Default)]
struct Server {
    /// unsaved text of the files the editor has open
    open: HashMap<PathBuf, String>,
    /// one project per root that has a file open
    projects: BTreeMap<PathBuf, Project>,
    cache: Cache,
    /// files we've put diagnostics on, to take them off again
    published: HashSet<PathBuf>,
}

/// serve an editor over stdin and stdout until it says to stop
pub fn serve() -> Result<(), String> {
    let (connection, threads) = Connection::stdio();

    let capabilities = ServerCapabilities {
        text_document_sync: Some(TextDocumentSyncCapability::Kind(TextDocumentSyncKind::FULL)),
        hover_provider: Some(HoverProviderCapability::Simple(true)),
        ..ServerCapabilities::default()
    };
    let capabilities = serde_json::to_value(capabilities).map_err(|error| error.to_string())?;
    connection
        .initialize(capabilities)
        .map_err(|error| error.to_string())?;

    let mut server = Server::default();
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
                    self.open.insert(path, change.text);
                }
            }

            DidCloseTextDocument::METHOD => {
                let Some(closed) = parameters::<DidCloseTextDocument>(notification) else {
                    return false;
                };
                if let Some(path) = path_of(&closed.text_document.uri) {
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

        match request.method.as_str() {
            HoverRequest::METHOD => match request.extract::<HoverParams>(HoverRequest::METHOD) {
                Ok((id, hover)) => Response::new_ok(id, self.hover(&hover)),
                Err(error) => Response::new_err(
                    id,
                    lsp_server::ErrorCode::InvalidParams as i32,
                    format!("{error:?}"),
                ),
            },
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
}

impl Project {
    fn diagnostics(&self) -> Vec<(PathBuf, Diagnostic)> {
        let mut diagnostics = Vec::new();

        for finding in &self.analysis.findings {
            let module = &self.world.modules[finding.origin.function.module as usize];

            // as loud as the surest class in it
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

            let diagnostic = Diagnostic {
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
            };
            diagnostics.push((module.path.clone(), diagnostic));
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
