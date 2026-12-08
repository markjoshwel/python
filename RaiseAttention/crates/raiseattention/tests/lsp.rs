//! a short conversation with the language server, as an editor would have it

use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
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
