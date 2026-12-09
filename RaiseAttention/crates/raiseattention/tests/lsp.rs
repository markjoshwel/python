//! a short conversation with the language server, as an editor would have it

use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::time::Duration;

use serde_json::{Value, json};

struct Editor {
    server: Child,
    to: ChildStdin,
    from: BufReader<ChildStdout>,
}

impl Editor {
    fn start() -> Editor {
        let mut server = Command::new(env!("CARGO_BIN_EXE_raiseattention"))
            .arg("lsp")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();

        let to = server.stdin.take().unwrap();
        let from = BufReader::new(server.stdout.take().unwrap());

        // a server that stops answering shouldn't hang the tests for ever
        let id = server.id();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(30));
            let _ = Command::new("kill").arg(id.to_string()).status();
        });

        Editor { server, to, from }
    }

    fn send(&mut self, message: Value) {
        let body = message.to_string();
        write!(self.to, "Content-Length: {}\r\n\r\n{body}", body.len()).unwrap();
        self.to.flush().unwrap();
    }

    fn read(&mut self) -> Value {
        let mut length = 0;

        loop {
            let mut header = String::new();
            assert!(
                self.from.read_line(&mut header).unwrap() > 0,
                "the server hung up"
            );

            if let Some(value) = header.strip_prefix("Content-Length: ") {
                length = value.trim().parse().unwrap();
            } else if header.trim().is_empty() {
                break;
            }
        }

        let mut body = vec![0; length];
        self.from.read_exact(&mut body).unwrap();
        serde_json::from_slice(&body).unwrap()
    }

    /// read until the message with this id or method
    fn wait_for(&mut self, wanted: &str) -> Value {
        loop {
            let message = self.read();
            // an id is a number on the wire, so it's compared as it's written
            if message["method"] == wanted || message["id"].to_string().as_str() == wanted {
                return message;
            }
        }
    }
}

#[test]
fn diagnostics_follow_the_typing_and_hover_tells() {
    let project = std::env::temp_dir()
        .canonicalize()
        .unwrap()
        .join(format!("raiseattention-lsp-{}", std::process::id()));
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(project.join("pyproject.toml"), "").unwrap();

    let path = project.join("app.py");
    let on_disk = "def main():\n    pass\n";
    std::fs::write(&path, on_disk).unwrap();
    // as an editor writes it: `file:///C:/...` on windows, never the `\\?\` form
    let written = path.display().to_string();
    let written = written.trim_start_matches(r"\\?\").replace('\\', "/");
    let uri = match written.starts_with('/') {
        true => format!("file://{written}"),
        false => format!("file:///{written}"),
    };

    let mut editor = Editor::start();
    editor.send(
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"capabilities": {}}}),
    );
    let capabilities = editor.wait_for("1");
    assert_eq!(
        capabilities["result"]["capabilities"]["hoverProvider"],
        true
    );
    editor.send(json!({"jsonrpc": "2.0", "method": "initialized", "params": {}}));

    // typed but not saved: the file on disk raises nothing
    let typed = "def main():\n    return open('🙂').read()\n";
    let opened =
        json!({"textDocument": {"uri": uri, "languageId": "python", "version": 1, "text": typed}});
    editor.send(json!({"jsonrpc": "2.0", "method": "textDocument/didOpen", "params": opened}));

    let published = editor.wait_for("textDocument/publishDiagnostics");
    let diagnostics = published["params"]["diagnostics"].as_array().unwrap();
    assert_eq!(diagnostics.len(), 2, "{published}");
    assert_eq!(
        diagnostics[0]["message"],
        "uncaught OSError from open()\ngets out through main()"
    );
    assert_eq!(
        diagnostics[0]["range"]["start"],
        json!({"line": 1, "character": 11})
    );

    // `read` is told at its own name, after an emoji, which is two columns to the protocol
    // and four bytes to us
    assert_eq!(
        diagnostics[1]["range"]["start"],
        json!({"line": 1, "character": 22})
    );
    assert_eq!(
        diagnostics[1]["range"]["end"],
        json!({"line": 1, "character": 26})
    );

    let position = json!({"textDocument": {"uri": uri}, "position": {"line": 1, "character": 13}});
    editor.send(
        json!({"jsonrpc": "2.0", "id": 2, "method": "textDocument/hover", "params": position}),
    );
    let hover = editor.wait_for("2");
    assert_eq!(
        hover["result"]["contents"]["value"],
        "open() raises `OSError`\n\ngets out through main()"
    );

    // and hovering it tells of it, not of `open()` it hangs off
    let position = json!({"textDocument": {"uri": uri}, "position": {"line": 1, "character": 23}});
    editor.send(
        json!({"jsonrpc": "2.0", "id": 4, "method": "textDocument/hover", "params": position}),
    );
    let hover = editor.wait_for("4");
    assert_eq!(
        hover["result"]["contents"]["value"],
        "open().read() raises `OSError`, `UnicodeDecodeError`\n\ngets out through main()"
    );

    // catching it clears the file
    let caught = "def main():\n    try:\n        return open('x').read()\n    except OSError:\n        return ''\n";
    let changed =
        json!({"textDocument": {"uri": uri, "version": 2}, "contentChanges": [{"text": caught}]});
    editor.send(json!({"jsonrpc": "2.0", "method": "textDocument/didChange", "params": changed}));

    let published = editor.wait_for("textDocument/publishDiagnostics");
    assert_eq!(
        published["params"]["diagnostics"],
        json!([{
            "code": "UnicodeDecodeError",
            "message": "uncaught UnicodeDecodeError from open().read()\ngets out through main()",
            "range": {"start": {"line": 2, "character": 25}, "end": {"line": 2, "character": 29}},
            "relatedInformation": [{
                "location": {"uri": uri, "range": {"start": {"line": 0, "character": 4}, "end": {"line": 0, "character": 8}}},
                "message": "gets out through main()",
            }],
            "severity": 2,
            "source": "raiseattention",
        }])
    );

    editor.send(json!({"jsonrpc": "2.0", "id": 3, "method": "shutdown"}));
    editor.wait_for("3");
    editor.send(json!({"jsonrpc": "2.0", "method": "exit"}));
    assert!(editor.server.wait().unwrap().success());

    std::fs::remove_dir_all(Path::new(&project)).unwrap();
}

#[test]
fn knowledge_left_out_is_shown_where_it_is() {
    let project = std::env::temp_dir().canonicalize().unwrap().join(format!(
        "raiseattention-lsp-knowledge-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(
        project.join("pyproject.toml"),
        "[tool.raiseattention]\nknowledge = [\"raises.pyras\", \"missing/*.pyras\"]\n",
    )
    .unwrap();
    std::fs::write(
        project.join("raises.pyras"),
        "app.fetch: OSError\napp.fetch OSError\n",
    )
    .unwrap();
    std::fs::write(project.join("app.py"), "def main():\n    pass\n").unwrap();

    let uri = |name: &str| {
        let written = project.join(name).display().to_string();
        let written = written.trim_start_matches(r"\\?\").replace('\\', "/");
        match written.starts_with('/') {
            true => format!("file://{written}"),
            false => format!("file:///{written}"),
        }
    };

    let mut editor = Editor::start();
    editor.send(
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"capabilities": {}}}),
    );
    editor.wait_for("1");
    editor.send(json!({"jsonrpc": "2.0", "method": "initialized", "params": {}}));

    let opened = json!({"textDocument": {"uri": uri("app.py"), "languageId": "python", "version": 1, "text": "def main():\n    pass\n"}});
    editor.send(json!({"jsonrpc": "2.0", "method": "textDocument/didOpen", "params": opened}));

    // one notification per file, in no particular order
    let mut published = std::collections::BTreeMap::new();
    while published.len() < 2 {
        let message = editor.wait_for("textDocument/publishDiagnostics");
        let file = message["params"]["uri"].as_str().unwrap().to_string();
        published.insert(file, message["params"]["diagnostics"].clone());
    }

    assert_eq!(
        published[&uri("raises.pyras")],
        json!([{
            "message": "can't read `app.fetch OSError`",
            "range": {"start": {"line": 1, "character": 0}, "end": {"line": 2, "character": 0}},
            "severity": 2,
            "source": "raiseattention",
        }])
    );
    assert_eq!(
        published[&uri("pyproject.toml")],
        json!([{
            "message": "`missing/*.pyras` in knowledge matches no file",
            "range": {"start": {"line": 1, "character": 0}, "end": {"line": 2, "character": 0}},
            "severity": 2,
            "source": "raiseattention",
        }])
    );

    editor.send(json!({"jsonrpc": "2.0", "id": 2, "method": "shutdown"}));
    editor.wait_for("2");
    editor.send(json!({"jsonrpc": "2.0", "method": "exit"}));
    assert!(editor.server.wait().unwrap().success());

    std::fs::remove_dir_all(Path::new(&project)).unwrap();
}

/// a project of one file, `app.py`, with nothing installed read, gone again when dropped
struct Project {
    root: PathBuf,
    path: PathBuf,
    uri: String,
}

impl Project {
    fn new(name: &str) -> Project {
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("raiseattention-lsp-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(
            root.join("pyproject.toml"),
            "[tool.raiseattention]\nexternal = false\n",
        )
        .unwrap();

        let path = root.join("app.py");
        std::fs::write(&path, "").unwrap();
        let written = path.display().to_string();
        let written = written.trim_start_matches(r"\\?\").replace('\\', "/");
        let uri = match written.starts_with('/') {
            true => format!("file://{written}"),
            false => format!("file:///{written}"),
        };

        Project { root, path, uri }
    }

    /// what the checker says of the project with this as `app.py`, and whether it passed
    fn check(&self, text: &str) -> (String, bool) {
        std::fs::write(&self.path, text).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_raiseattention"))
            .arg("check")
            .current_dir(&self.root)
            .output()
            .unwrap();
        (
            String::from_utf8_lossy(&output.stdout).into_owned(),
            output.status.success(),
        )
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// what an editor that takes code actions says of itself
fn takes_fixes() -> Value {
    json!({
        "textDocument": {"codeAction": {"codeActionLiteralSupport": {"codeActionKind": {"valueSet": ["quickfix"]}}}},
        "workspace": {"workspaceEdit": {"documentChanges": true}},
    })
}

impl Editor {
    /// start a server and say hello with these capabilities, giving back its own
    fn begin(capabilities: Value) -> (Editor, Value) {
        let mut editor = Editor::start();
        editor.send(json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"capabilities": capabilities}}));
        let answer = editor.wait_for("1");
        editor.send(json!({"jsonrpc": "2.0", "method": "initialized", "params": {}}));
        (editor, answer["result"]["capabilities"].clone())
    }

    /// open a file, and give back the diagnostics it gets
    fn open(&mut self, uri: &str, text: &str) -> Vec<Value> {
        let opened = json!({"textDocument": {"uri": uri, "languageId": "python", "version": 1, "text": text}});
        self.send(json!({"jsonrpc": "2.0", "method": "textDocument/didOpen", "params": opened}));
        let published = self.wait_for("textDocument/publishDiagnostics");
        published["params"]["diagnostics"]
            .as_array()
            .unwrap()
            .clone()
    }

    /// ask for code actions, and give back the answer
    fn actions(&mut self, id: u32, uri: &str, range: &Value, context: Value) -> Value {
        let asked = json!({"textDocument": {"uri": uri}, "range": range, "context": context});
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": "textDocument/codeAction", "params": asked}));
        self.wait_for(&id.to_string())["result"].clone()
    }

    fn stop(mut self) {
        self.send(json!({"jsonrpc": "2.0", "id": 99, "method": "shutdown"}));
        self.wait_for("99");
        self.send(json!({"jsonrpc": "2.0", "method": "exit"}));
        assert!(self.server.wait().unwrap().success());
    }
}

/// the byte offset of a position, whose column is in utf-16 units as the protocol counts
fn offset(text: &str, position: &Value) -> usize {
    let line = position["line"].as_u64().unwrap() as usize;
    let column = position["character"].as_u64().unwrap() as usize;
    let start: usize = text.split_inclusive('\n').take(line).map(str::len).sum();

    let mut units = 0;
    for (index, character) in text[start..].char_indices() {
        if units >= column || character == '\n' {
            return start + index;
        }
        units += character.len_utf16();
    }
    text.len()
}

/// a code action's edit, applied as an editor would, to the version of the file it was for
fn apply(text: &str, action: &Value, uri: &str) -> String {
    let changes = action["edit"]["documentChanges"].as_array().unwrap();
    assert_eq!(changes.len(), 1, "{action}");
    assert_eq!(
        changes[0]["textDocument"],
        json!({"uri": uri, "version": 1})
    );

    let mut edits: Vec<&Value> = changes[0]["edits"].as_array().unwrap().iter().collect();
    edits.sort_by_key(|edit| std::cmp::Reverse(offset(text, &edit["range"]["start"])));
    let mut text = text.to_string();
    for edit in edits {
        let start = offset(&text, &edit["range"]["start"]);
        let end = offset(&text, &edit["range"]["end"]);
        text.replace_range(start..end, edit["newText"].as_str().unwrap());
    }
    text
}

/// open a file with one finding in a fresh project, and give back the fixes for it
fn offered(name: &str, text: &str) -> (Project, Value, Vec<Value>) {
    let project = Project::new(name);
    std::fs::write(&project.path, text).unwrap();
    let (mut editor, _) = Editor::begin(takes_fixes());

    let diagnostics = editor.open(&project.uri, text);
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    let diagnostic = diagnostics[0].clone();

    let actions = editor.actions(
        2,
        &project.uri,
        &diagnostic["range"],
        json!({"diagnostics": [diagnostic]}),
    );
    editor.stop();

    (project, diagnostic, actions.as_array().unwrap().clone())
}

/// the fix with this title, applied, with the checker passing on what it gives
fn settle(project: &Project, text: &str, actions: &[Value], title: &str) -> String {
    let action = actions
        .iter()
        .find(|action| action["title"] == title)
        .unwrap_or_else(|| panic!("no {title:?} in {actions:?}"));
    let fixed = apply(text, action, &project.uri);

    let (told, passed) = project.check(&fixed);
    assert!(passed, "{told}\nafter {title:?}:\n{fixed}");
    assert_eq!(told, "nothing gets out uncaught\n");
    fixed
}

fn titles(actions: &[Value]) -> Vec<&str> {
    actions
        .iter()
        .map(|action| action["title"].as_str().unwrap())
        .collect()
}

#[test]
fn a_finding_is_settled_by_declaring_or_ignoring_it() {
    // the finding comes after text that's longer in bytes than in utf-16 units, and the
    // ignore goes after more of it
    let line = "    label = \"café 🙂\"; handle = open(label)";
    let text = format!("def main():\n{line}\n    return handle\n");
    let (project, diagnostic, actions) = offered("fixes", &text);

    assert_eq!(
        titles(&actions),
        [
            "declare OSError in main()'s docstring",
            "ignore OSError here"
        ]
    );
    for action in &actions {
        assert_eq!(action["kind"], "quickfix");
        assert_eq!(action["diagnostics"], json!([diagnostic]));
    }

    let ignore = &actions[1]["edit"]["documentChanges"][0]["edits"][0];
    let end = line.encode_utf16().count();
    assert_ne!(end, line.len());
    assert_eq!(
        ignore["range"],
        json!({"start": {"line": 1, "character": end}, "end": {"line": 1, "character": end}})
    );

    assert_eq!(
        settle(&project, &text, &actions, "ignore OSError here"),
        format!("def main():\n{line}  # ra: ignore[OSError] why\n    return handle\n")
    );
    assert_eq!(
        settle(
            &project,
            &text,
            &actions,
            "declare OSError in main()'s docstring"
        ),
        format!(
            "def main():\n    \"\"\"\n    raises:\n        `OSError`\n            when\n    \"\"\"\n{line}\n    return handle\n"
        )
    );
}

#[test]
fn an_ignore_already_on_the_line_is_added_to() {
    let text = "def main():\n    return open('x').read()  # ra: ignore[OSError] the file is ours\n";
    let (project, _, actions) = offered("added", text);

    assert_eq!(
        settle(
            &project,
            text,
            &actions,
            "add UnicodeDecodeError to the ignore here"
        ),
        "def main():\n    return open('x').read()  # ra: ignore[OSError, UnicodeDecodeError] the file is ours\n"
    );

    // one without its brackets is told off, and gets them
    let text = "def main():\n    return open('x')  # ra: ignore\n";
    let project = Project::new("bare");
    std::fs::write(&project.path, text).unwrap();
    let (mut editor, _) = Editor::begin(takes_fixes());
    let diagnostics = editor.open(&project.uri, text);
    assert_eq!(diagnostics.len(), 2, "{diagnostics:?}");
    let diagnostic = diagnostics
        .iter()
        .find(|diagnostic| diagnostic["code"] == "OSError")
        .unwrap();
    let actions = editor.actions(
        2,
        &project.uri,
        &diagnostic["range"],
        json!({"diagnostics": [diagnostic]}),
    );
    editor.stop();

    assert_eq!(
        settle(
            &project,
            text,
            actions.as_array().unwrap(),
            "add OSError to the ignore here"
        ),
        "def main():\n    return open('x')  # ra: ignore[OSError] why\n"
    );
}

#[test]
fn another_comment_on_the_line_goes_after_the_ignore() {
    // the checker only reads a comment that starts with its directive
    let text = "def main():\n    return open('x')  # noqa: SIM115\n";
    let (project, _, actions) = offered("noqa", text);
    assert_eq!(
        settle(&project, text, &actions, "ignore OSError here"),
        "def main():\n    return open('x')  # ra: ignore[OSError] why  # noqa: SIM115\n"
    );

    // but mypy only reads a type comment that's first, so that line gets no ignore
    let text = "def main():\n    return open('x')  # type: ignore\n";
    let (_, _, actions) = offered("typed", text);
    assert_eq!(titles(&actions), ["declare OSError in main()'s docstring"]);
}

#[test]
fn an_ignore_goes_on_a_line_of_the_statement_that_can_end_in_a_comment() {
    // not inside a string
    let text = "def main():\n    return open(\"\"\"x\ny\"\"\")\n";
    let (project, _, actions) = offered("string", text);
    assert_eq!(
        settle(&project, text, &actions, "ignore OSError here"),
        "def main():\n    return open(\"\"\"x\ny\"\"\")  # ra: ignore[OSError] why\n"
    );

    // nor after a backslash
    let text = "def main():\n    return open('x') or \\\n        None\n";
    let (project, _, actions) = offered("backslash", text);
    assert_eq!(
        settle(&project, text, &actions, "ignore OSError here"),
        "def main():\n    return open('x') or \\\n        None  # ra: ignore[OSError] why\n"
    );
}

#[test]
fn a_docstring_without_raises_gets_the_section_in_its_own_style() {
    // meadow, where raises goes before returns
    let text = "def main() -> object:\n    \"\"\"\n    open the thing\n\n    returns: `object`\n        the file\n    \"\"\"\n    return open('x')\n";
    let (project, _, actions) = offered("meadow", text);
    assert_eq!(
        settle(
            &project,
            text,
            &actions,
            "declare OSError in main()'s docstring"
        ),
        "def main() -> object:\n    \"\"\"\n    open the thing\n\n    raises:\n        `OSError`\n            when\n\n    returns: `object`\n        the file\n    \"\"\"\n    return open('x')\n"
    );

    // google, where it goes after
    let text = "def main(path):\n    \"\"\"Open it.\n\n    Args:\n        path: where it is.\n\n    Returns:\n        The file.\n    \"\"\"\n    return open(path)\n";
    let (project, _, actions) = offered("google", text);
    assert_eq!(
        settle(
            &project,
            text,
            &actions,
            "declare OSError in main()'s docstring"
        ),
        "def main(path):\n    \"\"\"Open it.\n\n    Args:\n        path: where it is.\n\n    Returns:\n        The file.\n\n    Raises:\n        OSError: when\n    \"\"\"\n    return open(path)\n"
    );

    // one line, which becomes more
    let text = "def main():\n    \"\"\"open the thing\"\"\"\n    return open('x')\n";
    let (project, _, actions) = offered("oneline", text);
    assert_eq!(
        settle(
            &project,
            text,
            &actions,
            "declare OSError in main()'s docstring"
        ),
        "def main():\n    \"\"\"open the thing\n\n    raises:\n        `OSError`\n            when\n    \"\"\"\n    return open('x')\n"
    );
}

#[test]
fn a_raises_section_already_there_is_added_to() {
    let text = "import sys\n\n\nclass Missing(Exception):\n    pass\n\n\ndef main() -> object:\n    \"\"\"\n    open the thing\n\n    raises:\n        `Missing`\n            if there's nothing to open\n    \"\"\"\n    if len(sys.argv) < 2:\n        raise Missing()\n    return open(sys.argv[1])\n";
    let project = Project::new("raises");
    std::fs::write(&project.path, text).unwrap();
    let (mut editor, _) = Editor::begin(takes_fixes());
    let diagnostics = editor.open(&project.uri, text);
    let diagnostic = diagnostics
        .iter()
        .find(|diagnostic| diagnostic["code"] == "OSError")
        .unwrap_or_else(|| panic!("{diagnostics:?}"));
    let actions = editor.actions(
        2,
        &project.uri,
        &diagnostic["range"],
        json!({"diagnostics": [diagnostic]}),
    );
    editor.stop();

    assert_eq!(
        settle(
            &project,
            text,
            actions.as_array().unwrap(),
            "declare OSError in main()'s docstring"
        ),
        text.replace(
            "nothing to open\n",
            "nothing to open\n        `OSError`\n            when\n"
        )
    );
}

#[test]
fn what_gets_out_of_the_module_is_declared_at_its_top() {
    let text = "#!/usr/bin/env python3\nhandle = open('x')\n";
    let (project, _, actions) = offered("module", text);
    assert_eq!(
        settle(
            &project,
            text,
            &actions,
            "declare OSError in app.py's docstring"
        ),
        "#!/usr/bin/env python3\n\"\"\"\nraises:\n    `OSError`\n        when\n\"\"\"\nhandle = open('x')\n"
    );
}

#[test]
fn only_what_the_editor_asks_for_is_offered() {
    let text = "def main():\n    return open('x')\n";
    let project = Project::new("asked");
    std::fs::write(&project.path, text).unwrap();

    let (mut editor, capabilities) = Editor::begin(takes_fixes());
    assert_eq!(
        capabilities["codeActionProvider"],
        json!({"codeActionKinds": ["quickfix"]})
    );
    let diagnostics = editor.open(&project.uri, text);
    let diagnostic = diagnostics[0].clone();
    let range = diagnostic["range"].clone();

    // only another kind, then only this one
    let actions = editor.actions(
        2,
        &project.uri,
        &range,
        json!({"diagnostics": [diagnostic], "only": ["refactor"]}),
    );
    assert_eq!(actions, json!([]));
    let actions = editor.actions(
        3,
        &project.uri,
        &range,
        json!({"diagnostics": [diagnostic], "only": ["quickfix"]}),
    );
    assert_eq!(actions.as_array().unwrap().len(), 2);

    // a diagnostic the server no longer has
    let mut stale = diagnostic.clone();
    stale["message"] = json!("uncaught OSError from close()");
    let actions = editor.actions(4, &project.uri, &range, json!({"diagnostics": [stale]}));
    assert_eq!(actions, json!([]));

    // none sent: what's in the range, and nothing outside it
    let actions = editor.actions(5, &project.uri, &range, json!({"diagnostics": []}));
    assert_eq!(actions.as_array().unwrap().len(), 2);
    let elsewhere =
        json!({"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 3}});
    let actions = editor.actions(6, &project.uri, &elsewhere, json!({"diagnostics": []}));
    assert_eq!(actions, json!([]));
    editor.stop();

    // an editor that can't take an action with its edit is offered none
    let (mut editor, capabilities) = Editor::begin(json!({}));
    assert_eq!(capabilities.get("codeActionProvider"), None);
    editor.open(&project.uri, text);
    let actions = editor.actions(
        2,
        &project.uri,
        &range,
        json!({"diagnostics": [diagnostic]}),
    );
    assert_eq!(actions, json!([]));
    editor.stop();
}
