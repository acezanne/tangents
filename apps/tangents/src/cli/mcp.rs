//! `tangents mcp`: the command line's commands as MCP tools, over stdio (newline-delimited
//! JSON-RPC 2.0; the protocol is `craft_mcp_server`'s). A tool is a command of the catalog: its
//! name, description, arguments and annotations are read from the command line's grammar
//! (`args`), and a call is parsed and run as that command line, so the two cannot drift and
//! what the command line refuses is refused here. Where the server works (`--data-dir` or
//! `--real`, `--in-place`) is given when it starts; no tool can change it.

use super::{Fail, Global, args, dispatch, leaves, open_store, writes_files};
use craft_mcp_server::{Effect, Info, Options, Server, Tools, object, text_result, tool};
use serde_json::{Map, Value, json};
use std::any::TypeId;
use std::ffi::OsString;
use std::io::{BufRead, Write};

/// The commands that are no tool: this server, and the catalog of command lines (`tools/list`
/// is a client's).
pub const NOT_TOOLS: &[&str] = &["mcp", "commands"];

/// Arguments left out of the tools: `--progress` prints lines between the results.
const NOT_ARGUMENTS: &[&str] = &["help", "version", "progress"];

/// The longest request line read, in bytes.
const MAX_LINE: usize = 1 << 20;

const INSTRUCTIONS: &str = "tangents is a small loop-based music sketchpad. Call the `guide` tool first: the model, the pattern notation and a safe workflow (it shows command lines; each command is a tool here, e.g. `pattern set` is `pattern_set`). Make a project with `project_new`, orient with `state`, edit with `pattern_set`, read back with `render`, measure with `bounce`, step back with `undo`. An edit to a project you did not make goes into a new version of it, named in the result: keep using that name.";

/// One command as a tool: its words (`pattern set`), its arguments and its MCP definition.
struct Entry {
    command: String,
    args: Vec<clap::Arg>,
    dry_run: bool,
    definition: Value,
}

/// The tools, run in the data folder (and with the flags) the server was started with.
struct Commands {
    global: Global,
    entries: Vec<Entry>,
}

/// A command's tool name.
fn tool_name(command: &str) -> String {
    command.replace(' ', "_")
}

/// The JSON schema of argument `a`.
fn property(a: &clap::Arg) -> Value {
    let parser = a.get_value_parser().type_id();
    let mut help = a.get_help().map(ToString::to_string).unwrap_or_default();
    let kind = if parser == TypeId::of::<f64>() {
        "number"
    } else if parser == TypeId::of::<i64>() || parser == TypeId::of::<u32>() {
        "integer"
    } else if parser == TypeId::of::<bool>() {
        "boolean"
    } else {
        "string"
    };
    if parser == TypeId::of::<std::path::PathBuf>() {
        help.push_str("; give an absolute path. A file already there is replaced");
    }
    let default = a.get_default_values().first().map(|d| d.to_string_lossy().into_owned());
    if let Some(d) = default.filter(|_| kind != "boolean") {
        help.push_str(&format!(" (default: {d})"));
    }
    let mut p = json!({"type": kind, "description": help});
    let choices: Vec<String> = a.get_possible_values().iter().map(|v| v.get_name().to_string()).collect();
    if kind == "string" && !choices.is_empty() {
        p["enum"] = json!(choices);
    }
    p
}

impl Entry {
    fn new(command: String, c: &clap::Command, edits: bool) -> Entry {
        let args: Vec<clap::Arg> =
            c.get_arguments().filter(|a| !a.is_global_set() && !NOT_ARGUMENTS.contains(&a.get_id().as_str())).cloned().collect();
        // Making a project has no dry run.
        let dry_run = edits && !command.starts_with("project ");
        let mut props: Map<String, Value> = args.iter().map(|a| (a.get_id().to_string(), property(a))).collect();
        if dry_run {
            props.insert("dry_run".into(), json!({"type": "boolean", "description": "Say what the edit would do, without writing anything"}));
        }
        let required: Vec<&str> = args.iter().filter(|a| a.is_required_set()).map(|a| a.get_id().as_str()).collect();
        let about = c.get_about().map(ToString::to_string).unwrap_or_default();
        let effect = if writes_files(&command) {
            Effect::Files
        } else if edits {
            Effect::Edits
        } else {
            Effect::ReadOnly
        };
        let definition = tool(&tool_name(&command), &command, &about, object(Value::Object(props), &required), effect);
        Entry { command, args, dry_run, definition }
    }

    /// The command line for a call with `given` (checked against the definition): options as
    /// `--name=value`, then the positionals after `--`, so no value can be read as a flag.
    fn line(&self, given: &Value) -> Vec<OsString> {
        let mut line: Vec<OsString> = self.command.split(' ').map(OsString::from).collect();
        let mut positionals: Vec<OsString> = vec!["--".into()];
        for a in &self.args {
            let value = match given.get(a.get_id().as_str()) {
                None | Some(Value::Null) => continue,
                Some(Value::String(s)) => s.clone(),
                Some(v) => v.to_string(),
            };
            match a.get_long() {
                Some(long) => line.push(format!("--{long}={value}").into()),
                None => positionals.push(value.into()),
            }
        }
        line.extend(positionals);
        line
    }
}

impl Commands {
    fn new(global: &Global) -> Commands {
        let entries =
            leaves().into_iter().filter(|l| !NOT_TOOLS.contains(&l.name.as_str())).map(|l| Entry::new(l.name, &l.command, l.edits)).collect();
        Commands { global: Global { json: true, compact: true, ..global.clone() }, entries }
    }

    /// Runs `e` as the command line would; its output, or its message.
    fn run(&self, e: &Entry, given: &Value) -> Result<String, String> {
        let mut cli = args::parse(&e.line(given)).map_err(|e| e.render().to_string().trim_end().to_string())?;
        cli.global = self.global.clone();
        cli.global.dry_run = e.dry_run && given["dry_run"] == true;
        let mut out = Vec::new();
        let r = dispatch(&cli, &mut out);
        let text = String::from_utf8_lossy(&out).trim_end().to_string();
        match r {
            Ok(()) => Ok(text),
            // `pattern check` says all of it (the caret too) in its output.
            Err(Fail::Usage(_) | Fail::Failed(_)) if !text.is_empty() => Err(text),
            Err(Fail::Usage(m) | Fail::Failed(m)) => Err(m),
        }
    }
}

impl Tools for Commands {
    fn instructions(&self) -> String {
        INSTRUCTIONS.into()
    }

    fn list(&mut self) -> Vec<Value> {
        self.entries.iter().map(|e| e.definition.clone()).collect()
    }

    fn call(&mut self, name: &str, given: &Value) -> Value {
        let Some(e) = self.entries.iter().find(|e| e.definition["name"] == name) else {
            return text_result(format!("unknown tool `{name}`"), true);
        };
        match self.run(e, given) {
            Ok(text) => text_result(text, false),
            Err(m) => text_result(m, true),
        }
    }
}

/// Serves until `input` closes. A data folder the command line refuses is refused before the
/// first message.
pub fn serve(g: &Global, input: impl BufRead, output: impl Write) -> Result<(), Fail> {
    if g.dry_run {
        return Err(Fail::Usage("mcp has no --dry-run: the tools that edit take `dry_run`".into()));
    }
    open_store(g)?;
    let info = Info { name: "tangents", title: "tangents", version: env!("CARGO_PKG_VERSION"), max_line: MAX_LINE };
    let options = Options { tool_errors_as_results: true, strict_request_ids: true, ..Options::default() };
    let mut server = Server::new(info, Commands::new(g)).with_options(options);
    server.serve(input, output).map_err(|e| Fail::Failed(format!("mcp: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tempdir::TempDir;

    /// Serves `lines` in data folder `d`; the replies.
    fn talk(d: &TempDir, lines: &[String]) -> Vec<Value> {
        let g = Global { data_dir: Some(d.to_path_buf()), ..Global::default() };
        let mut out = Vec::new();
        serve(&g, lines.join("\n").as_bytes(), &mut out).unwrap();
        String::from_utf8(out).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect()
    }

    fn call(id: u32, name: &str, args: &Value) -> String {
        json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": name, "arguments": args}}).to_string()
    }

    /// The text of a tool result, and whether it is an error.
    fn text(reply: &Value) -> (String, bool) {
        let r = &reply["result"];
        (r["content"][0]["text"].as_str().unwrap_or_else(|| panic!("{reply}")).to_string(), r["isError"] == true)
    }

    fn done(reply: &Value) -> Value {
        let (t, failed) = text(reply);
        assert!(!failed, "{t}");
        serde_json::from_str(&t).unwrap()
    }

    #[test]
    fn a_session_makes_a_beat_and_steps_back() {
        let d = TempDir::new("tangents-mcp");
        let p = "night drive";
        let replies = talk(
            &d,
            &[
                json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "t", "version": "1"}}}).to_string(),
                json!({"jsonrpc": "2.0", "method": "notifications/initialized"}).to_string(),
                json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}).to_string(),
                call(3, "project_new", &json!({"name": p})),
                call(4, "pattern_set", &json!({"project": p, "track": "drums", "text": "- bd*2"})),
                call(5, "state", &json!({"project": p})),
                call(6, "undo", &json!({"project": p})),
                call(7, "state", &json!({"project": p})),
                call(8, "key", &json!({"project": p, "key": "f# dorian"})),
                call(9, "tempo", &json!({"project": p, "value": 90, "dry_run": true})),
                call(10, "tempo", &json!({"project": p})),
                json!({"jsonrpc": "2.0", "id": 11, "method": "ping"}).to_string(),
            ],
        );
        assert_eq!(
            replies.iter().map(|r| r["id"].as_u64().unwrap()).collect::<Vec<_>>(),
            (1..=11).collect::<Vec<_>>(),
            "no reply to the notification"
        );
        assert_eq!(replies[0]["result"]["serverInfo"]["name"], "tangents");
        assert!(replies[0]["result"]["instructions"].as_str().unwrap().contains("`guide`"));
        assert!(replies[1]["result"]["tools"].as_array().unwrap().iter().any(|t| t["name"] == "pattern_set"));
        assert_eq!(done(&replies[2])["name"], p);
        assert_eq!(done(&replies[3])["version_made"], false, "its own project is edited itself");
        let drums = |r: &Value| done(r)["tracks"].as_array().unwrap().iter().find(|t| t["kind"] == "drums").unwrap().clone();
        assert_eq!(drums(&replies[4])["pattern"], "- bd*2", "a pattern that starts like a flag");
        done(&replies[5]);
        assert!(drums(&replies[6]).get("pattern").is_none(), "undone");
        assert_eq!(done(&replies[7])["key"], "f# dorian");
        assert_eq!(done(&replies[8])["dry_run"], true);
        assert_eq!(done(&replies[9])["bpm"], 120.0, "a dry run writes nothing");
        assert_eq!(replies[10]["result"], json!({}));
    }

    #[test]
    fn failures_are_results_and_bad_messages_are_protocol_errors() {
        let d = TempDir::new("tangents-mcp-errors");
        let replies = talk(
            &d,
            &[
                call(1, "state", &json!({"project": "nothing"})),
                "{not json".into(),
                call(2, "pattern_check", &json!({"text": "bd zz", "kind": "drums"})),
                call(3, "tempo", &json!({"project": "x", "data_dir": "/tmp/elsewhere"})),
                call(4, "tempo", &json!({})),
                call(5, "frobnicate", &json!({})),
                json!({"jsonrpc": "2.0", "id": 6, "method": "frobnicate"}).to_string(),
                // A value is never read as a flag.
                call(7, "state", &json!({"project": "--real"})),
                call(8, "guide", &json!({})),
            ],
        );
        assert_eq!(replies.len(), 9);
        let says = |i: usize, what: &str| {
            let (t, failed) = text(&replies[i]);
            assert!(failed && t.contains(what), "{t}");
        };
        says(0, "no project `nothing`");
        assert_eq!((&replies[1]["error"]["code"], &replies[1]["id"]), (&json!(-32700), &Value::Null));
        says(2, "unknown drum 'zz'");
        says(3, "unknown argument `data_dir`");
        says(4, "missing required argument `project`");
        says(5, "unknown tool");
        assert_eq!(replies[6]["error"]["code"], -32601);
        says(7, "no project `--real`");
        assert!(text(&replies[8]).0.contains("PATTERN NOTATION"), "it still serves");
    }

    #[test]
    fn the_folder_is_the_command_lines_rule() {
        let r = |g: Global| serve(&g, &b""[..], Vec::new());
        assert!(matches!(r(Global::default()), Err(Fail::Usage(m)) if m.contains("--data-dir")));
        assert!(matches!(r(Global { data_dir: Some("/tmp/x".into()), real: true, ..Global::default() }), Err(Fail::Usage(_))));
        assert!(matches!(r(Global { dry_run: true, ..Global::default() }), Err(Fail::Usage(_))));
    }

    /// Every command of the catalog is a tool or on the list of those that are not; a tool is
    /// marked read-only exactly when the catalog says it neither edits nor writes files.
    #[test]
    fn every_command_is_a_tool() {
        let mut out = Vec::new();
        let mut err = Vec::new();
        assert_eq!(super::super::run(["commands", "--json"], &mut out, &mut err), 0);
        let catalog: Value = serde_json::from_slice(&out).unwrap();
        let catalog = catalog["commands"].as_array().unwrap();
        let tools = Commands::new(&Global::default()).list();
        for c in catalog {
            let name = c["command"].as_str().unwrap();
            assert!(!name.starts_with("help"), "{name}: clap's help is no command");
            let tool = tools.iter().find(|t| t["name"] == tool_name(name));
            assert_ne!(tool.is_some(), NOT_TOOLS.contains(&name), "{name}: a tool, or on the list");
            let Some(t) = tool else { continue };
            assert_eq!(t["annotations"]["readOnlyHint"], c["edits"] == false && c["writes_files"] == false, "{name}");
            assert!(!t["description"].as_str().unwrap().is_empty(), "{name}");
            for (k, p) in t["inputSchema"]["properties"].as_object().unwrap() {
                assert!(!p["description"].as_str().unwrap().is_empty(), "{name} {k}");
                assert!(!["data_dir", "real", "in_place", "json", "compact"].contains(&k.as_str()), "{name} {k}: the server's to say");
            }
        }
        assert_eq!(tools.len() + NOT_TOOLS.len(), catalog.len());
        let by = |n: &str| tools.iter().find(|t| t["name"] == n).unwrap()["inputSchema"].clone();
        let add = by("track_add");
        assert_eq!(add["properties"]["kind"]["enum"], json!(["synth", "roll", "drums"]));
        assert_eq!(add["required"], json!(["project", "kind"]));
        assert_eq!(by("tempo")["properties"]["value"]["type"], "number");
        assert_eq!(by("bounce")["properties"]["passes"]["type"], "integer");
        for n in ["bounce", "screenshot", "session_export"] {
            assert!(tools.iter().any(|t| t["name"] == n && t["annotations"]["destructiveHint"] == true), "{n} can replace a file");
        }
    }
}
