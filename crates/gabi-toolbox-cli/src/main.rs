use anyhow::{Result, ensure};
use clap::{Parser, Subcommand};
use gabi_toolbox_api::{Action, TITLE, Toolbox, VERSION};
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
    /// Remove the app folder, keeping declared app data unless --remove-data is given.
    Uninstall {
        id: String,
        #[arg(long)]
        yes: bool,
        #[arg(long, requires = "yes")]
        remove_data: bool,
    },
    /// Check for a new launcher version. Add --yes to install it.
    SelfUpdate {
        #[arg(long)]
        yes: bool,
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
        Cmd::Install { id, with_cli } => Action::Install(id, with_cli, None),
        Cmd::Open { id } => Action::Open(id),
        Cmd::Update { id } => Action::Update(id, None),
        Cmd::Uninstall {
            id,
            yes,
            remove_data,
        } => {
            ensure!(yes, "Pass --yes to confirm uninstall");
            Action::Uninstall(id, remove_data)
        }
        Cmd::SelfUpdate { yes: true } => Action::UpdateLauncher(None),
        Cmd::SelfUpdate { yes: false } => {
            tb.store.check_launcher()?;
            return Ok(json!({"launcher":tb.store.launcher()?}));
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
fn launcher_line(v: &Value) -> String {
    let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
    let installed = text(&v["installed"]);
    if v["update_available"] == true {
        let latest = text(&v["latest"]["version"]);
        format!(
            "{TITLE} {latest} is available, {installed} is installed. Run self-update --yes to install it."
        )
    } else if v["latest"].is_null() {
        format!("{TITLE} {installed} is installed. No published release was found.")
    } else {
        format!("{TITLE} {installed} is up to date.")
    }
}
fn main() {
    let args = Args::parse();
    let machine = args.json;
    match run(args) {
        Ok(Value::Null) => (),
        Ok(v) if machine => println!("{v}"),
        Ok(v) if v["apps"].is_array() => {
            for problem in v["skipped"].as_array().into_iter().flatten() {
                eprintln!("Skipped {}", problem.as_str().unwrap_or_default())
            }
            for app in v["apps"].as_array().unwrap() {
                println!(
                    "{:<24} installed: {:<14} latest: {}",
                    app["id"].as_str().unwrap(),
                    app["installed"].as_str().unwrap_or("-"),
                    app["latest"]["version"].as_str().unwrap_or("-")
                )
            }
            if v["launcher"]["update_available"] == true {
                println!("{}", launcher_line(&v["launcher"]))
            }
        }
        Ok(v) if v["launcher"].is_object() => println!("{}", launcher_line(&v["launcher"])),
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
