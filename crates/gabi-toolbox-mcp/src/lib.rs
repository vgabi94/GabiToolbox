//! The CLI owns this stdio transport. Authorization is read anew for every request.
use anyhow::{Context, Result, ensure};
use gabi_toolbox_api::{Action, TOOLS, Toolbox, VERSION};
use rmcp::{
    ErrorData, RoleServer, ServerHandler, ServiceExt,
    model::{
        CallToolRequestParams, CallToolResponse, CallToolResult, Implementation, ListToolsResult,
        PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool,
    },
    service::{QuitReason, RequestContext},
    transport::stdio_pipes,
};
use serde_json::{Value, json};

struct Server(Toolbox);
fn invalid(msg: &'static str) -> ErrorData {
    ErrorData::invalid_params(msg, None)
}
fn schema(tool: &str) -> Value {
    let mut v = json!({"type":"object","properties":{},"additionalProperties":false,"required":[]});
    if tool != "list_apps" {
        v["properties"]["id"] =
            json!({"type":"string","description":"Catalog ID returned by list_apps"});
        if tool != "check_updates" {
            v["required"] = json!(["id"]);
        }
    }
    if tool == "uninstall" {
        v["properties"]["confirm"] = json!({"type":"boolean","const":true});
        v["required"] = json!(["id", "confirm"]);
    }
    v
}
fn action(tool: &str, args: Value) -> Result<Action> {
    let obj = args.as_object().context("Expected arguments")?;
    let spec = schema(tool);
    ensure!(
        obj.keys().all(|k| spec["properties"].get(k).is_some()),
        "Unknown argument"
    );
    let id = || {
        args["id"]
            .as_str()
            .map(String::from)
            .context("Expected app ID")
    };
    Ok(match tool {
        "list_apps" => Action::List,
        "app_status" => Action::Status(id()?),
        "check_updates" => Action::Check(obj.contains_key("id").then(id).transpose()?),
        "install" => Action::Install(id()?, false, None),
        "update" => Action::Update(id()?, None),
        "open" => Action::Open(id()?),
        "uninstall" => {
            ensure!(args["confirm"] == true, "Confirm uninstall explicitly");
            Action::Uninstall(id()?, false)
        }
        _ => anyhow::bail!("Unknown tool"),
    })
}
impl ServerHandler for Server {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("gabi-toolbox-cli", VERSION))
    }
    async fn list_tools(
        &self,
        _: Option<PaginatedRequestParams>,
        _: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        let policy = self
            .0
            .store
            .policy()
            .map_err(|_| invalid("Cannot read MCP policy"))?;
        let descriptions = [
            "List catalog IDs and local versions",
            "Get one app's status",
            "Refresh release metadata from GitHub",
            "Install an app into the configured folder",
            "Update an installed app",
            "Launch an installed app",
            "Remove the app folder while retaining declared user data",
        ];
        Ok(ListToolsResult::with_all_items(
            TOOLS
                .into_iter()
                .zip(descriptions)
                .filter(|(t, _)| policy.allows(t))
                .map(|(name, desc)| {
                    Tool::new(name, desc, schema(name).as_object().unwrap().clone())
                })
                .collect(),
        ))
    }
    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let name = request.name.to_string();
        let store = self.0.store.clone();
        let result = tokio::task::spawn_blocking(move || -> Result<Value> {
            ensure!(
                store.policy()?.allows(&name),
                "Tool disabled by MCP configuration"
            );
            let op = action(&name, Value::Object(request.arguments.unwrap_or_default()))?;
            Toolbox::new(store)?.execute(op, &mut |_, _| Ok(()))
        })
        .await
        .map_err(|_| invalid("Tool worker failed"))?;
        Ok(match result {
            Ok(v) => CallToolResult::structured(v),
            Err(e) => CallToolResult::structured_error(json!({"error":format!("{e:#}")})),
        }
        .into())
    }
}
pub fn serve(tb: Toolbox) -> Result<()> {
    ensure!(tb.store.policy()?.enabled, "MCP is disabled");
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let service = Server(tb).serve(stdio_pipes()).await?;
            if let QuitReason::JoinError(e) = service.waiting().await? {
                return Err(e.into());
            }
            Ok(())
        })
}
