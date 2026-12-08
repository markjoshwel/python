//! RaiseAttention for zed: starts `raiseattention lsp` for python files
//!
//! the extension holds no checker of its own. it finds the `raiseattention`
//! command, from zed's settings or on the PATH, and zed talks to it from there

use zed_extension_api::settings::LspSettings;
use zed_extension_api::{self as zed, Command, LanguageServerId, Result, Worktree};

struct RaiseAttention;

impl zed::Extension for RaiseAttention {
    fn new() -> Self {
        RaiseAttention
    }

    fn language_server_command(&mut self, server: &LanguageServerId, worktree: &Worktree) -> Result<Command> {
        // "lsp": {"raiseattention": {"binary": {"path": "...", "arguments": [...]}}} comes first
        let configured = LspSettings::for_worktree(server.as_ref(), worktree).ok().and_then(|settings| settings.binary);
        let (path, arguments) = match configured {
            Some(binary) => (binary.path, binary.arguments),
            None => (None, None),
        };

        let command = path.or_else(|| worktree.which("raiseattention")).ok_or_else(|| {
            "can't find the raiseattention command. install it, or set lsp.raiseattention.binary.path in zed's settings"
                .to_string()
        })?;

        Ok(Command {
            command,
            args: arguments.unwrap_or_else(|| vec!["lsp".into()]),
            env: worktree.shell_env(),
        })
    }
}

zed::register_extension!(RaiseAttention);
