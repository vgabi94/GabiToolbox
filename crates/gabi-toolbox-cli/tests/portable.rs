use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    path::Path,
    process::{Command, Stdio},
};
fn copy_cli(dir: &Path) -> std::path::PathBuf {
    let path = dir.join(format!("gabi-toolbox-cli{}", std::env::consts::EXE_SUFFIX));
    fs::copy(env!("CARGO_BIN_EXE_gabi-toolbox-cli"), &path).unwrap();
    path
}
fn run(cli: &Path, args: &[&str], ok: bool) -> Value {
    let out = Command::new(cli).arg("--json").args(args).output().unwrap();
    assert_eq!(out.status.success(), ok, "{:?}", out);
    serde_json::from_slice(&out.stdout).unwrap()
}
#[test]
fn portable_root_and_confirmation() {
    let d = tempfile::tempdir().unwrap();
    let folder = d.path().join("portable folder");
    fs::create_dir(&folder).unwrap();
    let cli = copy_cli(&folder);
    assert_eq!(
        run(&cli, &["root"], true)["root"],
        json!(folder.join("app"))
    );
    assert!(run(&cli, &["list"], true)["apps"].as_array().unwrap().len() >= 3);
    assert!(
        run(&cli, &["uninstall", "musicspin"], false)["error"]
            .as_str()
            .unwrap()
            .contains("--yes")
    );
    let root = d.path().join("custom folder");
    assert_eq!(
        run(&cli, &["root", root.to_str().unwrap()], true)["root"],
        json!(root)
    );
    run(&cli, &["root", "--portable"], true);
    let moved = d.path().join("moved");
    fs::rename(&folder, &moved).unwrap();
    assert_eq!(
        run(&moved.join(cli.file_name().unwrap()), &["root"], true)["root"],
        json!(moved.join("app"))
    );
}
#[test]
fn stdio_server_reloads_policy_and_refuses_unapproved_calls() {
    let dir = tempfile::tempdir().unwrap();
    let cli = copy_cli(dir.path());
    let mut child = Command::new(&cli)
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut output = BufReader::new(child.stdout.take().unwrap());
    let mut send = |id: u32, method: &str, params: Value| -> Value {
        let mut req = json!({"jsonrpc":"2.0","method":method,"params":params});
        if id > 0 {
            req["id"] = json!(id);
        }
        writeln!(input, "{req}").unwrap();
        input.flush().unwrap();
        if id == 0 {
            return Value::Null;
        }
        let mut response = String::new();
        output.read_line(&mut response).unwrap();
        let v: Value = serde_json::from_str(&response).unwrap();
        assert_eq!(v["id"], id);
        v
    };
    let init = send(
        1,
        "initialize",
        json!({"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"smoke","version":"1"}}),
    );
    assert_eq!(init["result"]["serverInfo"]["name"], "gabi-toolbox-cli");
    send(0, "notifications/initialized", json!({}));
    assert_eq!(
        send(2, "tools/list", json!({}))["result"]["tools"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
    let list = json!({"name":"list_apps","arguments":{}});
    assert!(send(3, "tools/call", list.clone())["result"]["structuredContent"]["apps"].is_array());
    let blocked = send(
        4,
        "tools/call",
        json!({"name":"install","arguments":{"id":"unknown"}}),
    );
    assert!(blocked["result"]["isError"] == true || blocked["error"].is_object());
    run(
        &cli,
        &["mcp", "config", "set", "--allow", "app_status,uninstall"],
        true,
    );
    assert_eq!(
        send(5, "tools/list", json!({}))["result"]["tools"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(send(6, "tools/call", list)["result"]["isError"], true);
    assert_eq!(
        send(
            7,
            "tools/call",
            json!({"name":"uninstall","arguments":{"id":"musicspin"}})
        )["result"]["isError"],
        true
    );
    assert_eq!(
        send(
            8,
            "tools/call",
            json!({"name":"app_status","arguments":{"id":"vvo","path":"."}})
        )["result"]["isError"],
        true
    );
    drop(input);
    assert!(child.wait().unwrap().success());
}
