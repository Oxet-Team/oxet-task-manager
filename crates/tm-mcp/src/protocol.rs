//! The Model Context Protocol over standard input and output: one JSON
//! message per line.
//!
//! The version from July 2026 has no handshake: every request says which
//! version it uses. Older clients start with `initialize`. Both work here, and
//! `initialize` selects the older behavior for the rest of this process.

use std::io::{self, BufRead, Read, Write};

use serde_json::{Map, Value, json};
use tm_core::one_line;

use crate::link::{LinkError, MAX_MESSAGE};
use crate::tools;

const CURRENT: &str = "2026-07-28";
/// Versions with a handshake, newest first.
const WITH_HANDSHAKE: [&str; 3] = ["2025-11-25", "2025-06-18", "2024-11-05"];

const VERSION_KEY: &str = "io.modelcontextprotocol/protocolVersion";
const CLIENT_KEY: &str = "io.modelcontextprotocol/clientInfo";
const CAPABILITIES_KEY: &str = "io.modelcontextprotocol/clientCapabilities";
const SERVER_KEY: &str = "io.modelcontextprotocol/serverInfo";

const NOT_JSON: i64 = -32700;
const NOT_A_REQUEST: i64 = -32600;
const NO_SUCH_METHOD: i64 = -32601;
const WRONG_PARAMETERS: i64 = -32602;
const UNSUPPORTED_VERSION: i64 = -32022;

const MAX_CLIENT_NAME: usize = 40;
/// The list only changes with a new version of Oxet.
const LIST_VALID_MS: u64 = 3_600_000;

const INSTRUCTIONS: &str = "Oxet is a task manager for Windows. These tools customize how it looks: \
which parts each layout shows, in which order, and the theme. They cannot end or change processes, \
control services, run anything or read what is running. Call get_parts and read_layouts first, \
then make all changes to a layout in one change_layout call, because each call is one step the \
person can undo.";

/// Where requests for Oxet go.
pub trait Ask {
    fn ask(&mut self, from: &str, body: &Value) -> Result<Value, LinkError>;
}

#[cfg(windows)]
impl Ask for crate::link::Link {
    fn ask(&mut self, from: &str, body: &Value) -> Result<Value, LinkError> {
        crate::link::Link::ask(self, from, body)
    }
}

/// Answer requests until the input ends.
pub fn serve(
    mut input: impl BufRead,
    mut output: impl Write,
    oxet: &mut dyn Ask,
) -> io::Result<()> {
    let mut server = Server::default();
    let mut line = Vec::new();
    loop {
        line.clear();
        let limit = MAX_MESSAGE as u64 + 1;
        if input.by_ref().take(limit).read_until(b'\n', &mut line)? == 0 {
            return Ok(());
        }
        let answer = if line.len() as u64 == limit && line.last() != Some(&b'\n') {
            skip_line(&mut input)?;
            Some(failure(
                &Value::Null,
                &Failure::new(NOT_A_REQUEST, "The message is larger than 1 MB."),
            ))
        } else if line.iter().all(u8::is_ascii_whitespace) {
            None
        } else {
            server.answer(&line, oxet)
        };
        if let Some(answer) = answer {
            // Compact JSON has no line breaks.
            output.write_all(format!("{answer}\n").as_bytes())?;
            output.flush()?;
        }
    }
}

fn skip_line(input: &mut impl BufRead) -> io::Result<()> {
    loop {
        let buffer = input.fill_buf()?;
        if buffer.is_empty() {
            return Ok(());
        }
        let end = buffer.iter().position(|byte| *byte == b'\n');
        let used = end.map_or(buffer.len(), |end| end + 1);
        input.consume(used);
        if end.is_some() {
            return Ok(());
        }
    }
}

struct Failure {
    code: i64,
    message: String,
    data: Option<Value>,
}

impl Failure {
    fn new(code: i64, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            data: None,
        }
    }
}

fn failure(id: &Value, failure: &Failure) -> Value {
    let mut error = json!({ "code": failure.code, "message": failure.message });
    if let Some(data) = &failure.data {
        error["data"] = data.clone();
    }
    json!({ "jsonrpc": "2.0", "id": id, "error": error })
}

fn server_info() -> Value {
    json!({
        "name": "oxet",
        "title": "Oxet Task Manager",
        "version": env!("CARGO_PKG_VERSION"),
    })
}

fn client_name(info: &Value) -> String {
    let title = info["title"].as_str();
    client_label(
        title
            .filter(|title| !title.trim().is_empty())
            .or(info["name"].as_str())
            .unwrap_or_default(),
    )
}

/// What a client calls itself, as one short line. It can claim anything, so it
/// is only good for showing.
pub fn client_label(name: &str) -> String {
    let name: String = one_line(name)
        .trim()
        .chars()
        .take(MAX_CLIENT_NAME)
        .collect();
    if name.is_empty() {
        "An AI tool".to_string()
    } else {
        name
    }
}

#[derive(Default)]
struct Server {
    /// Set by `initialize`: the agreed version and the client's name.
    handshake: Option<(&'static str, String)>,
}

impl Server {
    /// `None` when nothing has to be said.
    fn answer(&mut self, line: &[u8], oxet: &mut dyn Ask) -> Option<Value> {
        let Ok(message) = serde_json::from_slice::<Value>(line) else {
            let error = Failure::new(NOT_JSON, "That is not valid JSON.");
            return Some(failure(&Value::Null, &error));
        };
        let id = &message["id"];
        let Some(method) = message["method"].as_str() else {
            // Answers to requests this server never sends, or not a message.
            if message.get("result").is_some() || message.get("error").is_some() {
                return None;
            }
            let error = Failure::new(NOT_A_REQUEST, "Send one request per line.");
            return Some(failure(id, &error));
        };
        // Without an ID it is a notification.
        message.get("id")?;
        if !(id.is_string() || id.is_number()) {
            let error = Failure::new(NOT_A_REQUEST, "The id has to be text or a number.");
            return Some(failure(&Value::Null, &error));
        }
        Some(match self.handle(method, &message["params"], oxet) {
            Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
            Err(error) => failure(id, &error),
        })
    }

    fn handle(
        &mut self,
        method: &str,
        params: &Value,
        oxet: &mut dyn Ask,
    ) -> Result<Value, Failure> {
        if method == "initialize" {
            return Ok(self.initialize(params));
        }
        let meta = &params["_meta"];
        let asked = meta.get(VERSION_KEY);
        // After a handshake, only requests for the current version leave it.
        let handshake = self
            .handshake
            .clone()
            .filter(|_| asked.and_then(Value::as_str) != Some(CURRENT));
        if let Some((_, from)) = handshake {
            return match method {
                "ping" => Ok(json!({})),
                "tools/list" => Ok(json!({ "tools": tools::list() })),
                "tools/call" => call(&from, params, oxet),
                _ => Err(no_such_method(method)),
            };
        }
        match asked {
            None if method == "ping" => return Ok(json!({})),
            None => {
                return Err(Failure::new(
                    WRONG_PARAMETERS,
                    format!(
                        "params._meta[\"{VERSION_KEY}\"] is missing. Send it, or start with initialize."
                    ),
                ));
            }
            Some(version) if version.as_str() != Some(CURRENT) => {
                return Err(Failure {
                    code: UNSUPPORTED_VERSION,
                    message: "Unsupported protocol version".to_string(),
                    data: Some(json!({ "supported": [CURRENT], "requested": version })),
                });
            }
            Some(_) => {}
        }
        if !meta[CAPABILITIES_KEY].is_object() {
            return Err(Failure::new(
                WRONG_PARAMETERS,
                format!("params._meta[\"{CAPABILITIES_KEY}\"] is missing."),
            ));
        }
        let mut result = match method {
            "server/discover" => json!({
                "supportedVersions": [CURRENT],
                "capabilities": { "tools": {} },
                "instructions": INSTRUCTIONS,
                "ttlMs": LIST_VALID_MS,
                "cacheScope": "public",
            }),
            "tools/list" => json!({
                "tools": tools::list(),
                "ttlMs": LIST_VALID_MS,
                "cacheScope": "public",
            }),
            "tools/call" => call(&client_name(&meta[CLIENT_KEY]), params, oxet)?,
            _ => return Err(no_such_method(method)),
        };
        result["resultType"] = json!("complete");
        let mut meta = Map::new();
        meta.insert(SERVER_KEY.to_string(), server_info());
        result["_meta"] = Value::Object(meta);
        Ok(result)
    }

    fn initialize(&mut self, params: &Value) -> Value {
        let asked = params["protocolVersion"].as_str().unwrap_or_default();
        // A client that does not know the version it gets back disconnects.
        let version = WITH_HANDSHAKE
            .into_iter()
            .find(|version| *version == asked)
            .unwrap_or(WITH_HANDSHAKE[0]);
        self.handshake = Some((version, client_name(&params["clientInfo"])));
        json!({
            "protocolVersion": version,
            "capabilities": { "tools": {} },
            "serverInfo": server_info(),
            "instructions": INSTRUCTIONS,
        })
    }
}

fn no_such_method(method: &str) -> Failure {
    let method: String = one_line(method).chars().take(60).collect();
    Failure::new(NO_SUCH_METHOD, format!("There is no method \"{method}\"."))
}

/// Use a tool. What goes wrong there is an answer the model can read, not an
/// error of the protocol.
fn call(from: &str, params: &Value, oxet: &mut dyn Ask) -> Result<Value, Failure> {
    let name = params["name"].as_str().unwrap_or_default();
    if !tools::exists(name) {
        return Err(Failure::new(
            WRONG_PARAMETERS,
            "There is no such tool. Use tools/list to see them.",
        ));
    }
    let body = json!({ "tool": name, "arguments": params["arguments"] });
    let (text, wrong) = match oxet.ask(from, &body) {
        Ok(answer) => read_answer(&answer),
        Err(error) => (error.to_string(), true),
    };
    Ok(json!({ "content": [{ "type": "text", "text": text }], "isError": wrong }))
}

/// What Oxet sends back for a tool.
pub fn answer(result: Result<Value, String>) -> Value {
    match result {
        Ok(done) => json!({ "done": done }),
        Err(reason) => json!({ "refused": reason }),
    }
}

fn read_answer(answer: &Value) -> (String, bool) {
    if let Some(reason) = answer["refused"].as_str() {
        return (reason.to_string(), true);
    }
    match &answer["done"] {
        Value::String(text) => (text.clone(), false),
        done => (done.to_string(), false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Stands in for the open Oxet and remembers what it was asked.
    #[derive(Default)]
    struct Fake {
        asked: Vec<(String, Value)>,
        closed: bool,
    }

    impl Ask for Fake {
        fn ask(&mut self, from: &str, body: &Value) -> Result<Value, LinkError> {
            if self.closed {
                return Err(LinkError::Closed);
            }
            self.asked.push((from.to_string(), body.clone()));
            Ok(answer(match body["tool"].as_str() {
                Some("set_theme") => Err("Line one\nline two".to_string()),
                _ => Ok(json!({ "fine": true })),
            }))
        }
    }

    fn talk_to(oxet: &mut Fake, lines: &[String]) -> Vec<Value> {
        let mut output = Vec::new();
        serve(lines.join("\n").as_bytes(), &mut output, oxet).unwrap();
        String::from_utf8(output)
            .unwrap()
            .lines()
            .map(|line| {
                let message: Value = serde_json::from_str(line).expect("only messages");
                assert_eq!(message["jsonrpc"], "2.0");
                message
            })
            .collect()
    }

    fn talk(lines: &[Value]) -> Vec<Value> {
        let lines: Vec<String> = lines.iter().map(Value::to_string).collect();
        talk_to(&mut Fake::default(), &lines)
    }

    fn new(id: u64, method: &str, mut params: Value) -> Value {
        params["_meta"] = json!({
            VERSION_KEY: CURRENT,
            CLIENT_KEY: { "name": "tester", "version": "1" },
            CAPABILITIES_KEY: {},
        });
        json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })
    }

    fn old(id: u64, method: &str, params: Value) -> Value {
        json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })
    }

    fn hello(version: &str) -> Value {
        old(
            0,
            "initialize",
            json!({ "protocolVersion": version, "capabilities": {}, "clientInfo": { "name": "older", "version": "1" } }),
        )
    }

    #[test]
    fn discover_names_the_versions() {
        let answers = talk(&[new(1, "server/discover", json!({}))]);
        let result = &answers[0]["result"];
        assert_eq!(result["supportedVersions"], json!([CURRENT]));
        assert!(result["capabilities"]["tools"].is_object());
        assert_eq!(result["_meta"][SERVER_KEY]["name"], "oxet");
        assert!(result["instructions"].as_str().unwrap().contains("undo"));
    }

    #[test]
    fn a_request_without_its_details_is_refused() {
        let mut incomplete = new(2, "tools/list", json!({}));
        incomplete["params"]["_meta"]
            .as_object_mut()
            .unwrap()
            .remove(CAPABILITIES_KEY);
        let answers = talk(&[old(1, "tools/list", json!({})), incomplete]);
        for answer in answers {
            assert_eq!(answer["error"]["code"], -32602, "{answer}");
        }
    }

    #[test]
    fn an_unknown_version_lists_the_supported_ones() {
        let mut future = new(1, "tools/list", json!({}));
        future["params"]["_meta"][VERSION_KEY] = json!("2030-01-01");
        let error = &talk(&[future])[0]["error"];
        assert_eq!(error["code"], -32022);
        assert_eq!(
            error["data"],
            json!({ "supported": [CURRENT], "requested": "2030-01-01" })
        );
    }

    #[test]
    fn every_result_says_it_is_complete() {
        let answers = talk(&[
            new(1, "server/discover", json!({})),
            new(2, "tools/list", json!({})),
            new(3, "tools/call", json!({ "name": "get_parts" })),
            new(4, "tools/call", json!({ "name": "set_theme" })),
        ]);
        assert_eq!(answers.len(), 4);
        for (index, answer) in answers.iter().enumerate() {
            assert_eq!(answer["id"], index + 1);
            assert_eq!(answer["result"]["resultType"], "complete");
        }
        assert_eq!(answers[1]["result"]["tools"], tools::list());
        assert_eq!(answers[1]["result"]["cacheScope"], "public");
    }

    #[test]
    fn initialize_picks_a_shared_version() {
        for (asked, agreed) in [
            ("2025-11-25", "2025-11-25"),
            ("2024-11-05", "2024-11-05"),
            ("2025-03-26", "2025-11-25"),
            ("1999-01-01", "2025-11-25"),
        ] {
            let answers = talk(&[
                hello(asked),
                json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
                old(1, "ping", json!({})),
                old(2, "tools/list", json!({})),
                old(3, "server/discover", json!({})),
            ]);
            assert_eq!(answers.len(), 4, "notifications get no answer");
            assert_eq!(answers[0]["result"]["protocolVersion"], agreed);
            assert_eq!(answers[0]["result"]["serverInfo"]["name"], "oxet");
            assert_eq!(answers[1]["result"], json!({}));
            assert_eq!(answers[2]["result"]["tools"], tools::list());
            assert_eq!(answers[3]["error"]["code"], -32601);
        }
    }

    #[test]
    fn a_client_that_tries_the_new_way_first_can_fall_back() {
        let answers = talk(&[
            new(1, "server/discover", json!({})),
            hello("2025-06-18"),
            old(2, "tools/list", json!({})),
            new(3, "tools/list", json!({})),
        ]);
        assert!(answers.iter().all(|answer| answer["error"].is_null()));
        assert_eq!(answers[2]["result"]["resultType"], Value::Null);
        assert_eq!(answers[3]["result"]["resultType"], "complete");
    }

    #[test]
    fn a_tool_is_passed_on_with_the_name_of_the_client() {
        let mut oxet = Fake::default();
        let arguments = json!({ "layout": "Full" });
        let lines = [
            new(
                1,
                "tools/call",
                json!({ "name": "switch_layout", "arguments": arguments }),
            ),
            hello("2025-06-18"),
            old(2, "tools/call", json!({ "name": "read_layouts" })),
        ];
        let answers = talk_to(&mut oxet, &lines.map(|line| line.to_string()));
        assert_eq!(
            oxet.asked,
            [
                (
                    "tester".to_string(),
                    json!({ "tool": "switch_layout", "arguments": arguments })
                ),
                (
                    "older".to_string(),
                    json!({ "tool": "read_layouts", "arguments": null })
                ),
            ]
        );
        let result = &answers[0]["result"];
        assert_eq!(result["isError"], false);
        assert_eq!(result["content"][0]["text"], r#"{"fine":true}"#);
    }

    #[test]
    fn a_refusal_is_an_answer_the_model_can_read() {
        let answers = talk(&[
            new(1, "tools/call", json!({ "name": "set_theme" })),
            new(2, "tools/call", json!({ "name": "end_task" })),
        ]);
        assert_eq!(answers[0]["result"]["isError"], true);
        assert_eq!(
            answers[0]["result"]["content"][0]["text"],
            "Line one\nline two"
        );
        assert_eq!(answers[1]["error"]["code"], -32602);
    }

    #[test]
    fn a_closed_oxet_explains_itself() {
        let mut oxet = Fake {
            closed: true,
            ..Default::default()
        };
        let line = new(1, "tools/call", json!({ "name": "get_parts" })).to_string();
        let answers = talk_to(&mut oxet, &[line]);
        let result = &answers[0]["result"];
        assert_eq!(result["isError"], true);
        let text = result["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("Settings > AI tools"));
    }

    #[test]
    fn broken_input_does_not_end_it() {
        let good = new(9, "tools/list", json!({})).to_string();
        let lines = [
            "{ not json".to_string(),
            "\u{1}\u{2}".to_string(),
            "[]".to_string(),
            "42".to_string(),
            r#"{"jsonrpc":"2.0","id":null,"method":"ping"}"#.to_string(),
            r#"{"jsonrpc":"2.0","id":4,"result":{}}"#.to_string(),
            String::new(),
            new(5, "resources/list", json!({})).to_string(),
            format!("\"{}\"", "x".repeat(MAX_MESSAGE * 2)),
            good,
        ];
        let answers = talk_to(&mut Fake::default(), &lines);
        let codes: Vec<&Value> = answers
            .iter()
            .map(|answer| &answer["error"]["code"])
            .collect();
        assert_eq!(
            codes,
            [
                &json!(-32700),
                &json!(-32700),
                &json!(-32600),
                &json!(-32600),
                &json!(-32600),
                &json!(-32601),
                &json!(-32600),
                &Value::Null
            ]
        );
        assert_eq!(answers.last().unwrap()["id"], 9);
    }

    #[test]
    fn a_client_name_cannot_break_the_notice() {
        let name = |info: Value| client_name(&info);
        assert_eq!(name(json!({ "name": "opencode" })), "opencode");
        assert_eq!(
            name(json!({ "name": "a", "title": "Nice Tool" })),
            "Nice Tool"
        );
        assert_eq!(name(json!({ "name": "a\nb\u{202E}c" })), "a bc");
        assert_eq!(name(json!({ "name": "x".repeat(900) })).len(), 40);
        for empty in [json!({ "name": " \n" }), json!({ "name": 5 }), Value::Null] {
            assert_eq!(name(empty), "An AI tool");
        }
    }

    #[test]
    fn it_ends_when_the_input_closes() {
        assert!(talk(&[]).is_empty());
        // Also in the middle of a line.
        let mut output = Vec::new();
        serve(&b"{\"json"[..], &mut output, &mut Fake::default()).unwrap();
        assert!(String::from_utf8(output).unwrap().contains("-32700"));
    }
}
