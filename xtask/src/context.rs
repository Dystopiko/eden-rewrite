use xshell::Shell;

/// Shared context passed to `xtask` subcommands.
#[derive(Debug)]
pub struct RunContext {
    /// Shell working in the workspace root directory.
    pub sh: Shell,
}
