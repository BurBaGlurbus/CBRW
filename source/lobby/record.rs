//! `--record-packets` writes every message of a lobby into a file, and the lines of the console
//! between them: the messages show what the others said, and the console why nobody answered.

use bevy::{
    log::{BoxedLayer, tracing_subscriber::fmt},
    prelude::*,
};
use fps_controller::net::journal::Journal;
use std::{
    fs::{self, File},
    io::{self, BufWriter},
    panic,
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
    time::{SystemTime, UNIX_EPOCH},
};

type Record = Journal<BufWriter<File>>;

/// Empty without the flag, and after a line that could not be written.
static RECORD: Mutex<Option<Record>> = Mutex::new(None);

/// Begins the record. Bevy's log asks for this before it runs, and adds what it gets to the
/// readers of its lines.
pub fn start(_: &mut App) -> Option<BoxedLayer> {
    if !std::env::args_os().any(|arg| arg == "--record-packets") {
        return None;
    }
    match create() {
        Ok((path, record)) => {
            eprintln!("Every message of a lobby goes into {}", path.display());
            *RECORD.lock().unwrap_or_else(PoisonError::into_inner) = Some(record);
        }
        Err(error) => {
            eprintln!("The messages of a lobby cannot be recorded: {error}");
            return None;
        }
    }
    let report = panic::take_hook();
    panic::set_hook(Box::new(move |panic| {
        // This thread may be the one that writes a line.
        if let Ok(mut record) = RECORD.try_lock()
            && let Some(record) = record.as_mut()
        {
            let _ = record.remark(&panic.to_string());
        }
        report(panic);
    }));
    let console = fmt::layer().with_ansi(false).without_time();
    Some(Box::new(console.with_writer(|| Console)))
}

/// Every run has a file of its own, because a test may need a few.
fn create() -> io::Result<(PathBuf, Record)> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("target");
    fs::create_dir_all(&folder)?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let path = folder.join(format!("packets-{}.txt", now.unwrap_or_default().as_secs()));
    let file = File::create_new(&path)?;
    Ok((path, Journal::new(BufWriter::new(file))))
}

/// Does nothing unless this run is recorded.
pub fn note(write: impl FnOnce(&mut Record) -> io::Result<()>) {
    let mut record = RECORD.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(Err(error)) = record.as_mut().map(write) {
        *record = None;
        // The log would come back here with this line.
        drop(record);
        warn!("No more messages are recorded: {error}");
    }
}

/// Gets each line of the log in one piece.
struct Console;

impl io::Write for Console {
    fn write(&mut self, line: &[u8]) -> io::Result<usize> {
        note(|record| record.remark(&String::from_utf8_lossy(line)));
        Ok(line.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
