//! Resolving a foreign object name can block indefinitely in a filesystem driver.
//! Keep those queries in a disposable instance of our own executable. No file on
//! disk, shell interpolation, or writable commands are part of this protocol.
use std::io::{self, BufRead, Read, Write};
use std::os::windows::process::CommandExt;
use std::process::{Command, ExitCode, Stdio};
use std::time::Duration;

use super::{ActionError, Entry, Id, Kind};
use argus_core::{
    filelock::{self, LockReport},
    handles::{self, HandleReport, ScanEvent},
    inspector::{self, Event, Report, Request},
};
use serde::{Deserialize, Serialize};

const FLAG: &str = "--dirweave-task-inspect";
const MAX_OUTPUT: u64 = 32 * 1024 * 1024;
#[derive(Serialize, Deserialize)]
enum Query {
    Process(Request),
    Path(String),
}
#[derive(Serialize, Deserialize)]
enum Reply {
    Process(Event),
    Locks(Result<LockReport, ActionError>),
    Scan(ScanEvent),
}

fn serve() -> io::Result<()> {
    let q: Query = serde_json::from_reader(io::stdin().lock().take(65536))?;
    let mut out = io::BufWriter::new(io::stdout().lock());
    let mut send = |message: Reply, flush: bool| {
        serde_json::to_writer(&mut out, &message).is_ok()
            && out.write_all(b"\n").is_ok()
            && (!flush || out.flush().is_ok())
    };
    match q {
        Query::Process(req) if Id(req.pid, req.create_time).valid() => {
            // Argus emits the handle table before the first potentially blocking
            // name query. Publish it even when it is smaller than the pipe buffer.
            let mut resolving = false;
            if let Err(e) = inspector::scan(req, |event| {
                if matches!(event, Event::Progress(_)) {
                    if resolving {
                        return true;
                    }
                    resolving = true;
                }
                send(Reply::Process(event), resolving)
            }) {
                send(Reply::Process(Event::Error(e)), true);
            }
        }
        Query::Path(path) => {
            let paths = [path];
            handles::validate_paths(&paths).map_err(|_reason| io::ErrorKind::InvalidInput)?;
            if !send(Reply::Locks(filelock::find_lockers(&paths)), true) {
                return Ok(());
            }
            let mut emit =
                |ev| matches!(ev, ScanEvent::Progress { .. }) || send(Reply::Scan(ev), true);
            if let Err(e) = handles::scan(&paths, None, &mut emit) {
                emit(ScanEvent::Error(e));
            }
        }
        Query::Process(_) => return Err(io::ErrorKind::InvalidInput.into()),
    }
    out.flush()
}

/// Dispatch only the private read-only protocol before GUI and single-instance startup.
pub fn scan_helper() -> Option<ExitCode> {
    if std::env::args_os().nth(1).as_deref() != Some(std::ffi::OsStr::new(FLAG)) {
        return None;
    }
    Some(if serve().is_ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

fn run(query: &Query, mut consume: impl FnMut(Reply)) -> io::Result<bool> {
    let input = serde_json::to_vec(query)?;
    let mut child = Command::new(std::env::current_exe()?)
        .arg(FLAG)
        .creation_flags(0x0800_0000)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let mut input_pipe = child.stdin.take().ok_or(io::ErrorKind::BrokenPipe)?;
    let output = child.stdout.take().ok_or(io::ErrorKind::BrokenPipe)?;
    let (done, completion) = std::sync::mpsc::channel();
    let deadline = match query {
        Query::Process(_) => Duration::from_secs(5),
        Query::Path(_) => Duration::from_secs(12),
    };
    std::thread::scope(|scope| {
        let watchdog = scope.spawn(move || {
            if completion.recv_timeout(deadline).is_err() {
                let _ = child.kill();
            }
            child.wait()
        });
        input_pipe.write_all(&input)?;
        drop(input_pipe);
        let mut stream = io::BufReader::new(output.take(MAX_OUTPUT));
        let mut line = Vec::new();
        loop {
            line.clear();
            if stream.read_until(b'\n', &mut line)? == 0 {
                break;
            }
            let Ok(reply) = serde_json::from_slice(&line) else {
                break;
            };
            consume(reply);
        }
        let complete = stream.get_ref().limit() > 0 && line.is_empty();
        drop(stream);
        if complete {
            let _ = done.send(());
        }
        drop(done);
        Ok(watchdog
            .join()
            .map_err(|_panic| io::ErrorKind::Other)??
            .success()
            && complete)
    })
}

/// Inspect an original process instance and retain partial results on timeout.
pub fn inspect(id: Id, kind: Kind) -> Result<Report, ActionError> {
    if !id.valid() {
        return Err(ActionError::NotFound);
    }
    let request = Request {
        pid: id.0,
        create_time: id.1,
        kind,
    };
    let mut report = Report {
        request,
        ..Report::default()
    };
    let mut slots = std::collections::HashMap::new();
    let mut done = false;
    let finished = run(&Query::Process(request), |reply| match reply {
        Reply::Process(Event::Entry(entry)) => {
            if let Entry::Handle { value, .. } = &entry {
                slots.insert(*value, report.entries.len());
            }
            report.entries.push(entry);
        }
        Reply::Process(Event::Resolved(entry @ Entry::Handle { value, .. })) => {
            if let Some(&i) = slots.get(&value) {
                report.entries[i] = entry;
            }
        }
        Reply::Process(Event::Partial) => report.incomplete = true,
        Reply::Process(Event::Error(e)) => report.error = Some(e),
        Reply::Process(Event::Done) => done = true,
        _ => {}
    })
    .map_err(|e| ActionError::io(&e))?;
    if let Some(e) = report.error.take() {
        return Err(e);
    }
    report.incomplete |= !finished || !done;
    Ok(report)
}

/// Merge Restart Manager and handle evidence for one local path, by process identity.
pub fn lockers(path: String) -> Result<LockReport, ActionError> {
    handles::validate_paths(std::slice::from_ref(&path))?;
    let mut base = Err(ActionError::Failed);
    let mut report = HandleReport::default();
    let finished = run(&Query::Path(path), |reply| match reply {
        Reply::Locks(r) => base = r,
        Reply::Scan(ScanEvent::Found(hit)) => {
            report.summary.available = true;
            report.lockers.push(hit);
        }
        Reply::Scan(ScanEvent::Done(summary)) => report.summary = summary,
        Reply::Scan(ScanEvent::Error(e)) => {
            report.summary.error = Some(handles::HandleFailure::from_action_error(e));
        }
        _ => {}
    })
    .map_err(|e| ActionError::io(&e))?;
    if !finished {
        report.summary.truncated = true;
    }
    LockReport::combine(base, report)
}
