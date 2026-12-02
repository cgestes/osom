//! Command-line interface for `osom`.
use crate::Tab;
use clap::{Args, Parser, Subcommand};
use std::sync::OnceLock;

static CLI: OnceLock<Cli> = OnceLock::new();

#[derive(Clone, Debug, Default, Parser)]
#[command(
    name = "osom",
    about = "Osom — isolated ZeroClaw Spaces, living wiki, agenda, and agent chat",
    after_help = "Run `osom` with no subcommand to open Osom.",
    args_conflicts_with_subcommands = true
)]
pub struct Cli {
    #[command(flatten)]
    pub window: TopicsArgs,

    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(Clone, Debug, Subcommand)]
pub enum Command {
    /// Open the Topics window (the same flags as `osom` itself).
    Topics(TopicsArgs),

    /// Configure the Osom gateway URL.
    Setup {
        /// Gateway base URL (e.g. `https://osom.tailnet.ts.net`).
        gateway: String,
        /// Legacy positional gateway URL when called with the old 3-arg `<space> <url> <agent>` form.
        #[arg(hide = true)]
        legacy_url: Option<String>,
        /// Legacy positional agent alias (ignored; agents belong to spaces on the server).
        #[arg(hide = true)]
        legacy_agent: Option<String>,
    },

    /// Discover reachable Osom gateways on Tailscale.
    Discover,

    /// Pair this device with ZeroClaw using a one-time paircode.
    Pair {
        /// Code from `zeroclaw gateway get-paircode --new`.
        code: String,
    },

    /// Run one throwaway comment-agent turn against a Space page and print the reply.
    CommentTest {
        /// Space page path (e.g. `car/maintenance.md`).
        page: String,
        /// Exact quote to anchor inside the page.
        quote: String,
        /// Instruction for the comment agent.
        request: String,
    },

    /// List, create, rename, archive, or restore isolated spaces on ZeroClaw.
    Space {
        #[command(subcommand)]
        action: SpaceCommand,
    },
}

#[derive(Clone, Debug, Subcommand)]
pub enum SpaceCommand {
    /// List spaces declared on ZeroClaw.
    List {
        /// Include archived (disabled) spaces.
        #[arg(long)]
        archived: bool,
    },
    /// Create a new isolated space, git repository, and dedicated agent(s).
    Create {
        /// Lowercase slug identifier (e.g. `climbing`, `family`).
        id: String,
        /// Human-readable title (defaults to `id`).
        #[arg(long)]
        title: Option<String>,
        /// Owning agent alias (defaults to `id`, with `_` for `-`).
        #[arg(long)]
        agent: Option<String>,
        /// Read-only review agent alias (defaults to `scribe_<id>`, with `_` for `-`).
        #[arg(long)]
        review_agent: Option<String>,
        /// Clone an existing git repository instead of scaffolding an empty space.
        #[arg(long, alias = "git-url", value_name = "GIT_URL")]
        from: Option<String>,
        /// Git branch to check out when cloning `--from`.
        #[arg(long, requires = "from")]
        branch: Option<String>,
    },
    /// Rename an existing space's display title.
    Rename {
        id: String,
        title: String,
    },
    /// Archive (disable) a space without deleting its git repository.
    Archive { id: String },
    /// Restore a previously archived space.
    Restore { id: String },
}

#[derive(Clone, Debug, Default, Args)]
pub struct TopicsArgs {
    /// Print a text summary of the live topics to stdout without opening a window.
    #[arg(long, conflicts_with_all = ["open", "tab", "doc"])]
    pub print: bool,

    /// Place to open: `today`, `inbox`, `topics` or `chats` (a phone's lists), `dashboard`,
    /// or a topic id (e.g. `house`; `topic:<id>` for a topic named like one of those places).
    #[arg(long, value_name = "PLACE")]
    pub open: Option<String>,

    /// Topic tab to open initially.
    #[arg(long, value_enum)]
    pub tab: Option<Tab>,

    /// Space page path to open directly in the embedded editor.
    #[arg(long, value_name = "PATH")]
    pub doc: Option<String>,
}

impl Cli {
    /// The window's flags: from `osom topics …`, or given to `osom` directly.
    pub fn topics_args(&self) -> &TopicsArgs {
        match &self.command {
            Some(Command::Topics(args)) => args,
            _ => &self.window,
        }
    }
}

/// Parse the process's arguments and keep them for the window.
pub fn init() -> &'static Cli {
    let parsed = Cli::parse();
    CLI.get_or_init(|| parsed)
}

/// The parsed arguments (empty in unit tests).
pub fn current() -> &'static Cli {
    CLI.get_or_init(Cli::default)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Cli, clap::Error> {
        Cli::try_parse_from(args)
    }

    #[test]
    fn parses_window_flags_and_headless_commands() {
        let default = parse(&["osom"]).unwrap();
        assert!(!default.topics_args().print && default.command.is_none());

        let direct = parse(&["osom", "--open", "house", "--tab", "docs", "--doc", "car/log.md"]).unwrap();
        let t = direct.topics_args();
        assert_eq!(t.open.as_deref(), Some("house"));
        assert_eq!(t.tab, Some(Tab::Docs));
        assert_eq!(t.doc.as_deref(), Some("car/log.md"));

        let sub = parse(&["osom", "topics", "--tab", "calendar"]).unwrap();
        assert_eq!(sub.topics_args().tab, Some(Tab::Calendar));
        assert!(parse(&["osom", "topics", "--print"]).unwrap().topics_args().print);
        assert!(parse(&["osom", "--print"]).unwrap().topics_args().print);

        assert!(matches!(
            parse(&["osom", "setup", "https://osom.tailnet.ts.net"]).unwrap().command,
            Some(Command::Setup { gateway, legacy_url: None, .. }) if gateway == "https://osom.tailnet.ts.net"
        ));
        assert!(matches!(
            parse(&["osom", "setup", "personal", "https://osom.tailnet.ts.net", "luc"]).unwrap().command,
            Some(Command::Setup { legacy_url: Some(_), .. })
        ));
        assert!(matches!(
            parse(&["osom", "discover"]).unwrap().command,
            Some(Command::Discover)
        ));
        assert!(matches!(
            parse(&["osom", "space", "list", "--archived"]).unwrap().command,
            Some(Command::Space { action: SpaceCommand::List { archived: true } })
        ));
        assert!(matches!(
            parse(&["osom", "space", "create", "climbing", "--title", "Climbing"]).unwrap().command,
            Some(Command::Space { action: SpaceCommand::Create { from: None, branch: None, .. } })
        ));
        assert!(matches!(
            parse(&["osom", "space", "create", "climbing", "--from", "git@github.com:u/c.git", "--branch", "main"])
                .unwrap()
                .command,
            Some(Command::Space {
                action: SpaceCommand::Create {
                    from: Some(_),
                    branch: Some(_),
                    ..
                }
            })
        ));
        assert!(matches!(
            parse(&["osom", "space", "archive", "climbing"]).unwrap().command,
            Some(Command::Space { action: SpaceCommand::Archive { .. } })
        ));
        assert!(matches!(parse(&["osom", "pair", "123456"]).unwrap().command, Some(Command::Pair { .. })));
        assert!(matches!(
            parse(&["osom", "comment-test", "car/log.md", "quote", "req"]).unwrap().command,
            Some(Command::CommentTest { .. })
        ));

        assert!(parse(&["osom", "--demo"]).is_err());
        assert!(parse(&["osom", "topics", "--print", "--open", "car"]).is_err());
        assert!(parse(&["osom", "--tab", "bogus"]).is_err());
    }
}
