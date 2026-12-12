//! Sessions and workers.

use std::sync::mpsc::Receiver;
use std::time::Duration;

use typed_music_session::{Command, Event, Session, SeverityReport, Worker};

const SONG: &str = r#"
import { InKey } from "std/theory"
const chords MAIN: InKey = chords in C major { | C | Eb | G | C | }
function main() {
    print("hello")
    play(new Song { tracks: [new Track { instrument: Instrument.sine(), phrase: MAIN.block() }] })
}
"#;

fn next(events: &Receiver<Event>) -> Event {
    events.recv_timeout(Duration::from_secs(30)).expect("an event")
}

#[test]
fn documents_override_the_loader_and_reports_have_places() {
    let mut session = Session::in_memory();
    session.set_document("main", SONG);
    let report = typed_music_eval::with_stack(|| session.check("main", None));
    assert_eq!(report.errors, 0);
    assert_eq!(report.warnings, 1);
    let warning = &report.diagnostics[0];
    assert_eq!(warning.severity, SeverityReport::Warning);
    assert_eq!(warning.code, "evaluation.theory_violation");
    assert_eq!(warning.location.module, "main");
    assert_eq!((warning.location.from.line, warning.location.from.column), (3, 54));
    assert_eq!(&SONG[warning.location.start..warning.location.end], "Eb");
    assert_eq!(warning.labels[0].message, "checked by `InKey`");
    assert!(report.rendered.contains("warning: InKey: the root is not in the key"));
}

#[test]
fn reports_speak_the_session_s_language() {
    let mut session = Session::in_memory();
    session.language = "ja".to_string();
    session.set_document("main", "const chords A = chords in C major { | C | ? | }");
    let report = typed_music_eval::with_stack(|| session.check("main", None));
    let placeholder = &report.diagnostics[0];
    assert_eq!(placeholder.message, "`?` にはまだ音がありません: コードを選んでください");
    assert_eq!(placeholder.fixes[0].message, "`C` と書く");
    assert!(report.rendered.contains("修正案"));
}

#[test]
fn reports_serialize_to_json() {
    let mut session = Session::in_memory();
    session.set_document("main", SONG);
    let report = typed_music_eval::with_stack(|| {
        let mut host = typed_music_eval::RecordingHost::default();
        session.run("main", &mut host, None)
    });
    let json = serde_json::to_value(&report).unwrap();
    assert_eq!(json["ran"], true);
    assert_eq!(json["output"][0], "hello");
    assert_eq!(json["diagnostics"][0]["severity"], "warning");
    assert_eq!(json["diagnostics"][0]["phase"], "evaluation");
    assert_eq!(json["scores"][0]["tracks"][0]["notes"][0]["key"], 48);
}

#[test]
fn a_worker_checks_in_the_background() {
    let (worker, events) = Worker::with_channel(Session::in_memory());
    worker.send(Command::SetDocument {
        module: "main".to_string(),
        text: SONG.to_string(),
    });
    worker.send(Command::Check {
        entry: "main".to_string(),
    });
    match next(&events) {
        Event::Checked(report) => assert_eq!((report.errors, report.warnings), (0, 1)),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_worker_streams_a_run() {
    let (worker, events) = Worker::with_channel(Session::in_memory());
    worker.send(Command::SetDocument {
        module: "main".to_string(),
        text: SONG.to_string(),
    });
    worker.send(Command::Run {
        entry: "main".to_string(),
    });
    assert_eq!(next(&events), Event::Printed("hello".to_string()));
    assert!(matches!(next(&events), Event::Played(_)));
    match next(&events) {
        Event::Ran(report) => {
            assert!(report.ran);
            assert_eq!(report.scores.len(), 1);
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn newer_edits_win_over_older_checks() {
    let (worker, events) = Worker::with_channel(Session::in_memory());
    // a check that would take long, then a quick one: only the second is answered
    let slow = "const function spin(n: int) -> int { var i = 0\n while i < n { i += 1 }\n i }\nconst X = spin(100000000)";
    worker.send(Command::SetDocument {
        module: "main".to_string(),
        text: slow.to_string(),
    });
    worker.send(Command::Check {
        entry: "main".to_string(),
    });
    std::thread::sleep(Duration::from_millis(50));
    worker.send(Command::SetDocument {
        module: "main".to_string(),
        text: "const chords A = chords in C major { | C | ? | }".to_string(),
    });
    worker.send(Command::Check {
        entry: "main".to_string(),
    });
    match next(&events) {
        Event::Checked(report) => {
            assert_eq!(report.diagnostics[0].code, "evaluation.chord_placeholder");
        }
        other => panic!("{other:?}"),
    }
    assert!(events.recv_timeout(Duration::from_millis(200)).is_err());
}

#[test]
fn a_run_can_be_cancelled() {
    let (worker, events) = Worker::with_channel(Session::in_memory());
    worker.send(Command::SetDocument {
        module: "main".to_string(),
        text: "function main() { var i = 0\n while true { i += 1 } }".to_string(),
    });
    worker.send(Command::Run {
        entry: "main".to_string(),
    });
    std::thread::sleep(Duration::from_millis(50));
    worker.send(Command::Cancel);
    match next(&events) {
        Event::Ran(report) => {
            assert!(report.cancelled);
            assert!(!report.ran);
        }
        other => panic!("{other:?}"),
    }
}
