//! Where the program finds its importers, the folder for generated data, and the installed game.
//!
//! A build from source uses its checkout. A packed copy (`package.ps1`) has the importers and
//! `uv.exe` beside `CBRW.exe` and keeps everything in its own folder, wherever that is.

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
    sync::LazyLock,
};

const GAME: &str = r"steamapps\common\Crab Game";
const STEAM: &str = r"C:\Program Files (x86)\Steam";

/// The folder of a packed copy.
static PACKED: LazyLock<Option<PathBuf>> = LazyLock::new(|| {
    let folder = env::current_exe().ok()?.parent()?.to_path_buf();
    folder.join("importers").is_dir().then_some(folder)
});

static GAME_DATA: LazyLock<PathBuf> = LazyLock::new(|| {
    let game = env::var_os("CRAB_GAME_DIR")
        .map(PathBuf::from)
        .or_else(installed_game)
        .unwrap_or_else(|| Path::new(STEAM).join(GAME));
    game.join("Crab Game_Data")
});

pub fn is_packed() -> bool {
    PACKED.is_some()
}

/// The folder with `importers/` and `target/`.
pub fn root() -> &'static Path {
    match &*PACKED {
        Some(folder) => folder,
        None => Path::new(env!("CARGO_MANIFEST_DIR")),
    }
}

/// A file or folder of generated data.
pub fn generated(name: &str) -> PathBuf {
    root().join("target").join(name)
}

pub fn importer(script: &str) -> PathBuf {
    root().join("importers").join(script)
}

/// Starts one of the importers. `uv` fetches Python and the packages when they are missing.
pub fn python(script: &str) -> Command {
    let own = root().join("uv.exe");
    let mut command = Command::new(if own.exists() { own } else { "uv".into() });
    command
        .args(["run", "--no-project", "--python", "3.14"])
        .args(["--with", "UnityPy==1.25.4", "--with", "numpy", "python"])
        .arg(importer(script));
    command
}

/// `Crab Game_Data` of the installed game.
pub fn game_data() -> PathBuf {
    GAME_DATA.clone()
}

/// Steam can keep games on several drives and lists these in `libraryfolders.vdf`.
fn installed_game() -> Option<PathBuf> {
    let steam = steam_folder().unwrap_or_else(|| STEAM.into());
    let list = fs::read_to_string(steam.join(r"steamapps\libraryfolders.vdf")).unwrap_or_default();
    [steam]
        .into_iter()
        .chain(libraries(&list))
        .map(|library| library.join(GAME))
        .find(|game| game.join("Crab Game_Data").is_dir())
}

fn steam_folder() -> Option<PathBuf> {
    let output = Command::new("reg")
        .args(["query", r"HKCU\Software\Valve\Steam", "/v", "SteamPath"])
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    let (_, path) = text.split_once("REG_SZ")?;
    Some(path.trim().into())
}

fn libraries(list: &str) -> Vec<PathBuf> {
    list.lines()
        .filter_map(|line| line.trim().strip_prefix("\"path\""))
        .map(|path| path.trim().trim_matches('"').replace(r"\\", r"\").into())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_steam_libraries_are_found() {
        let list = r#"
"libraryfolders"
{
	"0"
	{
		"path"		"C:\\Program Files (x86)\\Steam"
		"label"		""
	}
	"1"
	{
		"path"		"D:\\My Games"
		"apps" { "1782210" "525570978" }
	}
}"#;
        let expected = [r"C:\Program Files (x86)\Steam", r"D:\My Games"];
        assert_eq!(libraries(list), expected.map(PathBuf::from));
        assert!(libraries("").is_empty());
    }

    #[test]
    fn a_checkout_has_its_importers() {
        assert!(!is_packed());
        assert!(importer("import_map.py").exists());
    }
}
