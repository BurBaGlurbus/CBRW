//! Runs the map importer, which reads the installed game (`importers/import_map.py`).

use serde::Deserialize;
use std::{
    collections::BTreeSet,
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
    process::Command,
    sync::{Condvar, Mutex, PoisonError},
};

/// `FORMAT` in the importer. Maps of older ones are imported again.
const FORMAT: u32 = 2;

#[derive(Deserialize, Clone, Debug)]
pub struct MapEntry {
    pub id: u32,
    pub name: String,
    pub category: String,
}

/// The maps that somebody is importing at the moment.
static RUNNING: Mutex<BTreeSet<u32>> = Mutex::new(BTreeSet::new());
static FINISHED: Condvar = Condvar::new();

pub fn maps_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/maps")
}

fn importer() -> Command {
    let mut command = Command::new("uv");
    command
        .args([
            "run",
            "--no-project",
            "--with",
            "UnityPy==1.25.4",
            "--with",
            "numpy",
            "python",
        ])
        .arg(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("importers/import_map.py"));
    command
}

pub fn ensure_catalog() -> io::Result<Vec<MapEntry>> {
    let catalog = maps_dir().join("catalog.json");
    if !catalog.exists() {
        let status = importer()
            .arg("--list")
            .arg(crate::effect::game_data())
            .arg(&catalog)
            .status()?;
        if !status.success() {
            return Err(io::Error::other("import_map.py --list failed"));
        }
    }
    let text = fs::read_to_string(&catalog)?;
    serde_json::from_str(&text).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

/// The importer writes `scene.json` last, and its format first.
fn is_imported(folder: &Path) -> bool {
    let mut start = [0; 32];
    let read = File::open(folder.join("scene.json")).and_then(|mut file| file.read(&mut start));
    let wanted = format!("{{\"format\": {FORMAT},");
    read.is_ok() && start.starts_with(wanted.as_bytes())
}

pub fn map_folder(id: u32) -> PathBuf {
    maps_dir().join(format!("level{id}"))
}

pub fn is_map_imported(id: u32) -> bool {
    is_imported(&map_folder(id))
}

/// Imports a map unless that has happened before. Several threads can ask for the same one.
pub fn ensure_map_imported(id: u32) -> io::Result<PathBuf> {
    let folder = map_folder(id);
    let mut running = RUNNING.lock().unwrap_or_else(PoisonError::into_inner);
    while running.contains(&id) {
        running = FINISHED
            .wait(running)
            .unwrap_or_else(PoisonError::into_inner);
    }
    if is_imported(&folder) {
        return Ok(folder);
    }
    running.insert(id);
    drop(running);

    let status = importer()
        .arg(crate::effect::game_data())
        .arg(id.to_string())
        .arg(maps_dir())
        .status();

    let mut running = RUNNING.lock().unwrap_or_else(PoisonError::into_inner);
    running.remove(&id);
    drop(running);
    FINISHED.notify_all();
    if !status?.success() {
        return Err(io::Error::other(format!(
            "import_map.py failed for level{id}"
        )));
    }
    Ok(folder)
}
