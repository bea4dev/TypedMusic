//! The server driven over an in-memory connection, the way an editor drives it.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use lsp_server::{Connection, Message, Notification, Request, RequestId};
use serde_json::{Value, json};

struct Client {
    connection: Connection,
    next_id: i32,
    /// Notifications received while waiting for something else.
    notifications: Vec<Notification>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Client {
    fn start(options: Value) -> Client {
        let (server, client) = Connection::memory();
        let thread = std::thread::Builder::new()
            .stack_size(typed_music_eval::STACK_SIZE)
            .spawn(move || typed_music_lsp::serve(server).unwrap())
            .unwrap();
        let mut client = Client {
            connection: client,
            next_id: 0,
            notifications: Vec::new(),
            thread: Some(thread),
        };
        let result = client.request(
            "initialize",
            json!({ "capabilities": {}, "initializationOptions": options }),
        );
        assert!(result["capabilities"]["semanticTokensProvider"].is_object());
        client.notify("initialized", json!({}));
        client
    }

    fn notify(&self, method: &str, params: Value) {
        self.connection
            .sender
            .send(Message::Notification(Notification::new(method.to_string(), params)))
            .unwrap();
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        self.next_id += 1;
        let id = RequestId::from(self.next_id);
        self.connection
            .sender
            .send(Message::Request(Request::new(id.clone(), method.to_string(), params)))
            .unwrap();
        loop {
            match self.connection.receiver.recv_timeout(Duration::from_secs(30)).expect("an answer") {
                Message::Response(response) if response.id == id => {
                    if let Some(error) = response.error {
                        return json!({ "error": error.message });
                    }
                    return response.result.unwrap_or(Value::Null);
                }
                Message::Notification(notification) => self.notifications.push(notification),
                _ => {}
            }
        }
    }

    /// Waits for a notification `method` that `accept` takes.
    fn wait_for(&mut self, method: &str, accept: impl Fn(&Value) -> bool) -> Value {
        if let Some(index) = self
            .notifications
            .iter()
            .position(|notification| notification.method == method && accept(&notification.params))
        {
            return self.notifications.remove(index).params;
        }
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.connection.receiver.recv_timeout(left).unwrap_or_else(|_| panic!("no {method}")) {
                Message::Notification(notification) if notification.method == method && accept(&notification.params) => {
                    return notification.params;
                }
                Message::Notification(notification) => self.notifications.push(notification),
                _ => {}
            }
        }
    }

    fn shutdown(mut self) {
        self.request("shutdown", Value::Null);
        self.notify("exit", Value::Null);
        self.thread.take().unwrap().join().unwrap();
    }
}

fn workspace(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("typed-music-lsp-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn uri(path: &std::path::Path) -> String {
    format!("file://{}", path.display())
}

/// Line and UTF-16 column of the first `needle` in `text`.
fn position(text: &str, needle: &str) -> Value {
    let offset = text.find(needle).unwrap();
    let line = text[..offset].matches('\n').count();
    let start = text[..offset].rfind('\n').map(|at| at + 1).unwrap_or(0);
    json!({ "line": line, "character": text[start..offset].encode_utf16().count() })
}

const SONG: &str = "import { InKey } from \"std/theory\"\n\
\n\
const chords MAIN: InKey = chords in C major { | C | ? | F | G7 | }\n\
const phrase TUNE = phrase over MAIN { | E5:2 D5 | C5:1 | A4:1 | B4:1 | }\n\
\n\
function main() {\n\
    play(new Song { tracks: [new Track { instrument: Instrument.sine(), phrase: TUNE }] })\n\
}\n";

#[test]
fn an_editing_session() {
    // SAFETY of the test environment: no other thread reads the variable yet
    unsafe { std::env::set_var("TYPED_MUSIC_AUDIO_DEVICE", "null") };
    let dir = workspace("session");
    let path = dir.join("song.tm");
    std::fs::write(&path, SONG).unwrap();
    let uri = uri(&path);
    let mut client = Client::start(json!({ "language": "en" }));

    client.notify(
        "textDocument/didOpen",
        json!({ "textDocument": { "uri": uri, "languageId": "typedmusic", "version": 1, "text": SONG } }),
    );

    // the `?` is an error with candidates, and its fixes are quick fixes
    let diagnostics = client.wait_for("textDocument/publishDiagnostics", |params| {
        params["diagnostics"].as_array().is_some_and(|list| !list.is_empty())
    });
    let placeholder = diagnostics["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .find(|diagnostic| diagnostic["code"] == "evaluation.chord_placeholder")
        .cloned()
        .expect("the placeholder is reported");
    let actions = client.request(
        "textDocument/codeAction",
        json!({
            "textDocument": { "uri": uri },
            "range": placeholder["range"],
            "context": { "diagnostics": [placeholder] },
        }),
    );
    let actions = actions.as_array().unwrap();
    assert!(!actions.is_empty());
    let edit = &actions[0]["edit"]["changes"][&uri][0];
    assert_eq!(edit["range"], placeholder["range"]);
    assert!(edit["newText"].as_str().is_some_and(|text| !text.is_empty()));

    // completion at the `?` offers the same candidates first, in the same order
    let completion = client.request(
        "textDocument/completion",
        json!({ "textDocument": { "uri": uri }, "position": placeholder["range"]["end"] }),
    );
    let items = completion.as_array().unwrap();
    assert_eq!(items[0]["label"], edit["newText"], "{completion}");
    assert_eq!(items[0]["textEdit"]["range"], placeholder["range"]);
    assert_eq!(items[0]["preselect"], true);

    // hover on a chord and on a name
    let hover = client.request(
        "textDocument/hover",
        json!({ "textDocument": { "uri": uri }, "position": position(SONG, "G7") }),
    );
    assert!(hover["contents"]["value"].as_str().unwrap().contains("G B D F"), "{hover}");
    let hover = client.request(
        "textDocument/hover",
        json!({ "textDocument": { "uri": uri }, "position": position(SONG, "TUNE }") }),
    );
    assert!(hover["contents"]["value"].as_str().unwrap().contains("const phrase TUNE"), "{hover}");

    // definition of `MAIN` in `over MAIN`
    let over = SONG.find("over MAIN").unwrap() + 5;
    let line = SONG[..over].matches('\n').count();
    let column = over - SONG[..over].rfind('\n').unwrap() - 1;
    let definition = client.request(
        "textDocument/definition",
        json!({ "textDocument": { "uri": uri }, "position": { "line": line, "character": column } }),
    );
    assert_eq!(definition["uri"], uri);
    assert_eq!(definition["range"]["start"]["line"], 2);

    // and into std, which is written out to be read
    let definition = client.request(
        "textDocument/definition",
        json!({ "textDocument": { "uri": uri }, "position": position(SONG, "Song {") }),
    );
    let std_file = definition["uri"].as_str().unwrap().strip_prefix("file://").unwrap().to_string();
    assert!(std::fs::read_to_string(&std_file).unwrap().contains("type Song"));

    // completion after a dot, in an edit that leaves the file broken
    let edited = SONG.replace("Instrument.sine()", "Instrument.");
    client.notify(
        "textDocument/didChange",
        json!({ "textDocument": { "uri": uri, "version": 2 }, "contentChanges": [{ "text": edited }] }),
    );
    let after_dot = edited.find("Instrument.").unwrap() + "Instrument.".len();
    let line = edited[..after_dot].matches('\n').count();
    let column = after_dot - edited[..after_dot].rfind('\n').unwrap() - 1;
    let completion = client.request(
        "textDocument/completion",
        json!({ "textDocument": { "uri": uri }, "position": { "line": line, "character": column } }),
    );
    let labels: Vec<&str> = completion.as_array().unwrap().iter().filter_map(|item| item["label"].as_str()).collect();
    assert!(labels.contains(&"sine"), "{labels:?}");

    // an incremental change puts it back
    client.notify(
        "textDocument/didChange",
        json!({
            "textDocument": { "uri": uri, "version": 3 },
            "contentChanges": [{
                "range": { "start": { "line": line, "character": column }, "end": { "line": line, "character": column } },
                "text": "sine()",
            }],
        }),
    );
    let formatted = client.request("textDocument/formatting", json!({ "textDocument": { "uri": uri }, "options": { "tabSize": 4, "insertSpaces": true } }));
    // the song is formatted already but for the aligned chord bars, so the edit is small
    assert!(formatted.is_null() || formatted.as_array().is_some_and(|edits| edits.len() <= 1), "{formatted}");

    let tokens = client.request("textDocument/semanticTokens/full", json!({ "textDocument": { "uri": uri } }));
    assert!(tokens["data"].as_array().unwrap().len() > 50);

    let hints = client.request(
        "textDocument/inlayHint",
        json!({ "textDocument": { "uri": uri }, "range": { "start": { "line": 0, "character": 0 }, "end": { "line": 9, "character": 0 } } }),
    );
    let labels: Vec<String> = hints.as_array().unwrap().iter().map(|hint| hint["label"].as_str().unwrap().to_string()).collect();
    assert!(labels.contains(&"V7".to_string()), "{labels:?}");

    let symbols = client.request("textDocument/documentSymbol", json!({ "textDocument": { "uri": uri } }));
    assert!(symbols.as_array().unwrap().iter().any(|symbol| symbol["name"] == "TUNE"));

    // the lenses, and playing a phrase from one
    let lenses = client.request("textDocument/codeLens", json!({ "textDocument": { "uri": uri } }));
    let play = lenses
        .as_array()
        .unwrap()
        .iter()
        .find(|lens| lens["command"]["command"] == "typed-music.play" && lens["command"]["arguments"][1] == "TUNE")
        .cloned()
        .expect("a play lens over TUNE");
    // fill the `?` first: a phrase over a progression with an error does not play
    let fixed = SONG.replace("| ? |", "| Am |");
    client.notify(
        "textDocument/didChange",
        json!({ "textDocument": { "uri": uri, "version": 4 }, "contentChanges": [{ "text": fixed }] }),
    );
    client.wait_for("textDocument/publishDiagnostics", |params| {
        params["diagnostics"].as_array().is_some_and(|list| list.iter().all(|d| d["severity"] != 1))
    });
    let result = client.request(
        "workspace/executeCommand",
        json!({ "command": "typed-music.play", "arguments": play["command"]["arguments"] }),
    );
    assert!(result.get("error").is_none(), "{result}");
    let message = client.wait_for("window/showMessage", |params| {
        params["message"].as_str().is_some_and(|text| text.contains("playing") || text.contains("sound device"))
    });
    assert!(message["message"].is_string());
    client.request("workspace/executeCommand", json!({ "command": "typed-music.stop", "arguments": [] }));

    // rename across the file
    let rename = client.request(
        "textDocument/rename",
        json!({ "textDocument": { "uri": uri }, "position": position(&fixed, "TUNE"), "newName": "MELODY" }),
    );
    assert_eq!(rename["changes"][&uri].as_array().unwrap().len(), 2);
    let refused = client.request(
        "textDocument/rename",
        json!({ "textDocument": { "uri": uri }, "position": position(&fixed, "Song {"), "newName": "Tune" }),
    );
    assert!(refused["error"].as_str().unwrap().contains("std"), "{refused}");

    client.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn edits_in_an_imported_file_reach_the_importer() {
    let dir = workspace("imports");
    let lib = dir.join("lib.tm");
    let song = dir.join("song.tm");
    std::fs::write(&lib, "const BEAT = 4\n").unwrap();
    let song_text = "import { BEAT } from \"./lib\"\nconst TWICE = BEAT * 2\n";
    std::fs::write(&song, song_text).unwrap();
    let mut client = Client::start(json!({}));
    client.notify(
        "textDocument/didOpen",
        json!({ "textDocument": { "uri": uri(&song), "languageId": "typedmusic", "version": 1, "text": song_text } }),
    );
    client.notify(
        "textDocument/didOpen",
        json!({ "textDocument": { "uri": uri(&lib), "languageId": "typedmusic", "version": 1, "text": "const BEAT = 4\n" } }),
    );
    // rename the constant in the unsaved library: the song now has an unknown name
    client.notify(
        "textDocument/didChange",
        json!({ "textDocument": { "uri": uri(&lib), "version": 2 }, "contentChanges": [{ "text": "const BEATS = 4\n" }] }),
    );
    let song_uri = uri(&song);
    client.wait_for("textDocument/publishDiagnostics", |params| {
        params["uri"] == song_uri.as_str() && params["diagnostics"].as_array().is_some_and(|list| !list.is_empty())
    });

    // references to BEAT from the library find the song's use too
    client.notify(
        "textDocument/didChange",
        json!({ "textDocument": { "uri": uri(&lib), "version": 3 }, "contentChanges": [{ "text": "const BEAT = 4\n" }] }),
    );
    let references = client.request(
        "textDocument/references",
        json!({
            "textDocument": { "uri": uri(&lib) },
            "position": { "line": 0, "character": 7 },
            "context": { "includeDeclaration": false },
        }),
    );
    let uris: Vec<&str> = references.as_array().unwrap().iter().filter_map(|location| location["uri"].as_str()).collect();
    assert!(uris.contains(&song_uri.as_str()), "{references}");
    client.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}
