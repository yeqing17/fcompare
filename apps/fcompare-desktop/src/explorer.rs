//! Per-user Windows Explorer context-menu integration.
//!
//! The integration uses ordinary static registry verbs under
//! `HKCU\Software\Classes`, so it never needs administrator rights and leaves
//! the machine-wide associations untouched. Windows 11 exposes such classic
//! verbs from "Show more options" (Shift+F10).

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use fcompare_core::CompareMode;

use crate::config;

const PICK_LEFT_LABEL: &str = "选择左侧文件用于 Fcompare 比较";
const COMPARE_LEFT_LABEL: &str = "与已选择的左侧文件比较（Fcompare）";
const ROOTS: [&str; 2] = ["*", "Directory"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExplorerAction {
    Install,
    Uninstall,
    PickLeft(PathBuf),
    CompareWithLeft(PathBuf),
}

#[derive(Clone, Debug)]
pub enum StartupRequest {
    Compare { left: PathBuf, right: PathBuf },
    MissingLeft { right: PathBuf },
}

static STARTUP: OnceLock<StartupRequest> = OnceLock::new();

pub fn set_startup(request: StartupRequest) {
    let _ = STARTUP.set(request);
}

pub fn startup_request() -> Option<&'static StartupRequest> {
    STARTUP.get()
}

/// Parses only the shell-integration arguments; ordinary paths are left for
/// CPUI's normal startup path.
pub fn parse_action(args: &[OsString]) -> Result<Option<ExplorerAction>, String> {
    let Some(first) = args.first().and_then(|value| value.to_str()) else {
        return Ok(None);
    };
    let require_path = |args: &[OsString]| -> Result<PathBuf, String> {
        args.get(1)
            .map(PathBuf::from)
            .ok_or_else(|| format!("{first} requires a path argument"))
    };
    match first {
        "--explorer-install" => Ok(Some(ExplorerAction::Install)),
        "--explorer-uninstall" => Ok(Some(ExplorerAction::Uninstall)),
        "--explorer-pick-left" => Ok(Some(ExplorerAction::PickLeft(require_path(args)?))),
        "--explorer-compare-left" => Ok(Some(ExplorerAction::CompareWithLeft(require_path(args)?))),
        value if value.starts_with("--explorer-") => {
            Err(format!("unknown Explorer integration option {value:?}"))
        }
        _ => Ok(None),
    }
}

fn explorer_left_path() -> PathBuf {
    config::config_dir().join("explorer-left.txt")
}

/// Remembers an absolute path for the next "compare with selected left file"
/// invocation. The state is intentionally tiny and local to this user.
pub fn remember_left(path: &Path) -> Result<(), String> {
    let absolute = std::path::absolute(path).map_err(|error| error.to_string())?;
    if !absolute.exists() {
        return Err(format!("{} does not exist", absolute.display()));
    }
    let config_path = explorer_left_path();
    if let Some(parent) = config_path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    std::fs::write(&config_path, absolute.to_string_lossy().as_bytes())
        .map_err(|error| format!("{}: {error}", config_path.display()))
}

pub fn load_left() -> Option<PathBuf> {
    let raw = std::fs::read_to_string(explorer_left_path()).ok()?;
    let path = PathBuf::from(raw.trim_end_matches(['\r', '\n']));
    path.exists().then_some(path)
}

pub fn guess_mode(left: &Path, right: &Path) -> CompareMode {
    if left.is_dir() || right.is_dir() {
        return CompareMode::Folder;
    }
    let extension = |path: &Path| {
        path.extension()
            .and_then(|value| value.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default()
    };
    let left_ext = extension(left);
    let right_ext = extension(right);
    if left_ext == "zip" || right_ext == "zip" {
        return CompareMode::Archive;
    }
    let is_image = |ext: &str| {
        matches!(
            ext,
            "png" | "jpg" | "jpeg" | "bmp" | "gif" | "webp" | "tif" | "tiff" | "ico"
        )
    };
    if is_image(&left_ext) || is_image(&right_ext) {
        return CompareMode::Image;
    }
    if left_ext == "mp3" || right_ext == "mp3" {
        return CompareMode::Mp3;
    }
    let is_table = |ext: &str| {
        matches!(
            ext,
            "csv" | "tsv" | "tab" | "json" | "jsonl" | "ndjson" | "xlsx"
        )
    };
    if is_table(&left_ext) || is_table(&right_ext) {
        return CompareMode::Table;
    }
    if probably_text(left) && probably_text(right) {
        CompareMode::Text
    } else {
        CompareMode::Hex
    }
}

fn probably_text(path: &Path) -> bool {
    use std::io::Read;

    let Ok(mut file) = std::fs::File::open(path) else {
        return true;
    };
    let mut buffer = [0u8; 4096];
    let Ok(read) = file.read(&mut buffer) else {
        return true;
    };
    !buffer[..read].contains(&0)
}

fn run_reg(args: &[&str]) -> Result<(), String> {
    let output = Command::new("reg.exe")
        .args(args)
        .output()
        .map_err(|error| format!("could not start reg.exe: {error}"))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(format!(
            "reg.exe failed ({}): {}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }
}

fn add_default(key: &str, value: &str) -> Result<(), String> {
    run_reg(&["add", key, "/ve", "/t", "REG_SZ", "/d", value, "/f"])
}

fn add_string(key: &str, name: &str, value: &str) -> Result<(), String> {
    run_reg(&["add", key, "/v", name, "/t", "REG_SZ", "/d", value, "/f"])
}

/// Installs (or updates) the current user's Explorer verbs. No administrator
/// rights are requested; deleting the executable leaves removable registry
/// entries that `uninstall` cleans up.
pub fn install() -> Result<(), String> {
    let executable = std::env::current_exe().map_err(|error| error.to_string())?;
    let exe = executable.display();
    let icon = format!("\"{exe}\",0");
    for root in ROOTS {
        let pick = format!("HKCU\\Software\\Classes\\{root}\\shell\\fcompare.pick-left");
        add_default(&pick, PICK_LEFT_LABEL)?;
        add_string(&pick, "Icon", &icon)?;
        add_default(
            &format!("{pick}\\command"),
            &format!("\"{exe}\" --explorer-pick-left \"%1\""),
        )?;
        let compare = format!("HKCU\\Software\\Classes\\{root}\\shell\\fcompare.compare-left");
        add_default(&compare, COMPARE_LEFT_LABEL)?;
        add_string(&compare, "Icon", &icon)?;
        add_default(
            &format!("{compare}\\command"),
            &format!("\"{exe}\" --explorer-compare-left \"%1\""),
        )?;
    }
    Ok(())
}

pub fn uninstall() {
    for root in ROOTS {
        for verb in ["fcompare.pick-left", "fcompare.compare-left"] {
            let key = format!("HKCU\\Software\\Classes\\{root}\\shell\\{verb}");
            let _ = Command::new("reg.exe")
                .args(["delete", &key, "/f"])
                .output();
        }
    }
}

/// Whether this user currently has the Explorer verbs registered.
pub fn is_installed() -> bool {
    ["*", "Directory"].into_iter().all(|root| {
        Command::new("reg.exe")
            .args([
                "query",
                &format!("HKCU\\Software\\Classes\\{root}\\shell\\fcompare.pick-left"),
            ])
            .output()
            .map(|output| output.status.success())
            .unwrap_or(false)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_explorer_install_and_pick_arguments() {
        let args = |values: &[&str]| {
            values
                .iter()
                .map(|value| OsString::from(*value))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            parse_action(&args(&["--explorer-install"])).unwrap(),
            Some(ExplorerAction::Install)
        );
        assert_eq!(
            parse_action(&args(&["--explorer-pick-left", "some file.txt"])).unwrap(),
            Some(ExplorerAction::PickLeft(PathBuf::from("some file.txt")))
        );
        assert!(parse_action(&args(&["--explorer-compare-left"])).is_err());
        assert_eq!(
            parse_action(&args(&["left.txt", "right.txt"])).unwrap(),
            None
        );
    }

    #[test]
    fn guesses_modes_from_extensions_and_directories() {
        assert_eq!(
            guess_mode(Path::new("a.csv"), Path::new("b.csv")),
            CompareMode::Table
        );
        assert_eq!(
            guess_mode(Path::new("a.png"), Path::new("b.png")),
            CompareMode::Image
        );
        assert_eq!(
            guess_mode(Path::new("a.zip"), Path::new("b.zip")),
            CompareMode::Archive
        );
        assert_eq!(
            guess_mode(Path::new("."), Path::new(".")),
            CompareMode::Folder
        );
    }
}
