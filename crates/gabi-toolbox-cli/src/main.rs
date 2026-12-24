use anyhow::{Result, ensure};
use clap::{Parser, Subcommand};
use gabi_toolbox_api::{Action, Toolbox, VERSION};
use serde_json::{Value, json};
use std::path::PathBuf;

#[derive(Parser)]
#[command(name="gabi-toolbox-cli",version=VERSION,about="Gabi's Toolbox — manage portable apps")]
struct Args {
    /// Emit machine-readable results.
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Cmd,
}
#[derive(Subcommand)]
enum Cmd {
    /// List catalog IDs, installed versions and cached releases.
    List,
    Status {
        id: String,
    },
    /// Refresh GitHub release information.
    Check {
        id: Option<String>,
    },
    Install {
        id: String,
        #[arg(long)]
        with_cli: bool,
    },
    Update {
        id: String,
    },
    Open {
        id: String,
    },
    /// Keep app data unless --remove-data is also given.
    Uninstall {
        id: String,
        #[arg(long)]
        yes: bool,
        #[arg(long, requires = "yes")]
        remove_data: bool,
    },
    /// Show the shared apps folder or select a folder.
    Root {
        path: Option<PathBuf>,
        #[arg(long, conflicts_with = "path")]
        portable: bool,
    },
    /// Serve MCP over stdio, or manage its settings.
    Mcp {
        #[command(subcommand)]
        command: Option<Mcp>,
    },
}
#[derive(Subcommand)]
enum Mcp {
    Config {
        #[command(subcommand)]
        command: Config,
    },
}
#[derive(Subcommand)]
enum Config {
    Show,
    Set {
        #[arg(long)]
        enabled: Option<bool>,
        /// Replace the allowed tool list with comma-separated names.
        #[arg(long, value_delimiter = ',')]
        allow: Option<Vec<String>>,
    },
}
fn run(args: Args) -> Result<Value> {
    let tb = Toolbox::portable()?;
    let op = match args.command {
        Cmd::List => Action::List,
        Cmd::Status { id } => Action::Status(id),
        Cmd::Check { id } => Action::Check(id),
        Cmd::Install { id, with_cli } => Action::Install(id, with_cli),
        Cmd::Open { id } => Action::Open(id),
        Cmd::Update { id } => Action::Update(id),
        Cmd::Uninstall {
            id,
            yes,
            remove_data,
        } => {
            ensure!(yes, "Pass --yes to confirm uninstall");
            Action::Uninstall(id, remove_data)
        }
        Cmd::Root { path, portable } => {
            return Ok(
                json!({"root":if portable||path.is_some(){tb.store.configure(path.as_deref())?}else{tb.store.root()?}}),
            );
        }
        Cmd::Mcp { command: None } => {
            gabi_toolbox_mcp::serve(tb)?;
            return Ok(Value::Null);
        }
        Cmd::Mcp {
            command: Some(Mcp::Config { command }),
        } => {
            return Ok(json!(match command {
                Config::Show => tb.store.policy()?,
                Config::Set { enabled, allow } => tb.store.edit_policy(|p| {
                    if let Some(b) = enabled {
                        p.enabled = b
                    }
                    if let Some(names) = allow {
                        p.allowed_tools = names
                    }
                })?,
            }));
        }
    };
    let mut last = 0;
    tb.execute(op, &mut |done, total| {
        let pct = done * 100 / total.max(1);
        if !args.json && pct >= last + 10 {
            eprintln!("{pct}%");
            last = pct;
        }
        Ok(())
    })
}
fn main() {
    let args = Args::parse();
    let machine = args.json;
    match run(args) {
        Ok(Value::Null) => (),
        Ok(v) if machine => println!("{v}"),
        Ok(v) if v["apps"].is_array() => {
            for app in v["apps"].as_array().unwrap() {
                println!(
                    "{:<24} installed: {:<14} latest: {}",
                    app["id"].as_str().unwrap(),
                    app["installed"].as_str().unwrap_or("-"),
                    app["latest"]["version"].as_str().unwrap_or("-")
                )
            }
        }
        Ok(v) => println!("{v:#}"),
        Err(e) => {
            if machine {
                println!("{}", json!({"error":format!("{e:#}")}))
            } else {
                eprintln!("Error: {e:#}")
            }
            std::process::exit(1)
        }
    }
}
