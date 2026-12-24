//! Comparison modes, persisted sessions and recent-file history.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{Error, IoContext, Result};
use crate::folder::FolderOptions;
use crate::image_compare::ImageCompareOptions;
use crate::table::TableCompareOptions;
use crate::text::TextCompareOptions;
use crate::version::VersionScheme;

/// The eight comparison views offered by fcompare.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CompareMode {
    #[default]
    Text,
    Folder,
    Archive,
    Table,
    Image,
    Hex,
    Mp3,
    Version,
}

impl CompareMode {
    pub const ALL: [CompareMode; 8] = [
        CompareMode::Text,
        CompareMode::Folder,
        CompareMode::Archive,
        CompareMode::Table,
        CompareMode::Image,
        CompareMode::Hex,
        CompareMode::Mp3,
        CompareMode::Version,
    ];

    pub fn label(self) -> &'static str {
        match self {
            CompareMode::Text => "Text",
            CompareMode::Folder => "Folder",
            CompareMode::Archive => "Archive",
            CompareMode::Table => "Table",
            CompareMode::Image => "Image",
            CompareMode::Hex => "Hex",
            CompareMode::Mp3 => "MP3",
            CompareMode::Version => "Version",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            CompareMode::Text => "Line and word diff for source code and documents",
            CompareMode::Folder => "Recursive directory comparison by content",
            CompareMode::Archive => "ZIP archive entries compared by path and CRC32",
            CompareMode::Table => "CSV / TSV row and cell comparison",
            CompareMode::Image => "Pixel-level picture comparison with a difference map",
            CompareMode::Hex => "Binary comparison aligned byte by byte",
            CompareMode::Mp3 => "MP3 stream metadata and duration comparison",
            CompareMode::Version => "Semantic and natural version number comparison",
        }
    }

    pub fn from_label(label: &str) -> Option<Self> {
        CompareMode::ALL
            .into_iter()
            .find(|mode| mode.label().eq_ignore_ascii_case(label.trim()))
    }

    /// Suggested file-dialog filter list for this mode.
    pub fn file_filters(self) -> &'static [&'static str] {
        match self {
            CompareMode::Text => &[
                "txt", "md", "rs", "json", "toml", "yaml", "yml", "xml", "html", "css", "js", "ts",
                "py", "c", "h", "cpp", "java", "go", "log", "ini", "cfg", "csv",
            ],
            CompareMode::Folder => &[],
            CompareMode::Archive => &["zip"],
            CompareMode::Table => &["csv", "tsv", "tab", "txt"],
            CompareMode::Image => &["png", "jpg", "jpeg", "gif", "bmp", "webp"],
            CompareMode::Hex => &[],
            CompareMode::Mp3 => &["mp3"],
            CompareMode::Version => &["txt"],
        }
    }
}

pub const SESSION_VERSION: u32 = 1;

/// Which rows a result view is currently showing.
///
/// This is a presentation-only view filter. It never changes the comparison
/// result, stats, sync plan or report source.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ViewFilter {
    /// Every row matched by the text search.
    #[default]
    All,
    /// Rows reported as different, missing on one side, renamed, etc.
    Differences,
    /// Rows considered equal on both sides.
    Same,
    /// Differences plus two surrounding rows.
    Context,
    /// Text changes limited to letter case, whitespace or punctuation.
    Minor,
}

impl ViewFilter {
    pub const ALL: [ViewFilter; 5] = [
        ViewFilter::All,
        ViewFilter::Differences,
        ViewFilter::Same,
        ViewFilter::Context,
        ViewFilter::Minor,
    ];

    /// Short label for the Chinese-language desktop toolbar.
    pub const fn label_zh(self) -> &'static str {
        match self {
            ViewFilter::All => "全部",
            ViewFilter::Differences => "差别",
            ViewFilter::Same => "相同",
            ViewFilter::Context => "上下文",
            ViewFilter::Minor => "次要",
        }
    }

    /// Help text shown on the filter buttons.
    pub const fn tooltip_zh(self) -> &'static str {
        match self {
            ViewFilter::All => "显示搜索命中的全部行",
            ViewFilter::Differences => "只显示有差异的行",
            ViewFilter::Same => "只显示相同的行",
            ViewFilter::Context => "显示差异行及其上下的上下文行（可调行数）",
            ViewFilter::Minor => "只显示仅大小写、空白或标点不同的文本行",
        }
    }

    /// Whether reports should keep the old differences-only behaviour.
    pub fn is_differences_only(self) -> bool {
        matches!(self, ViewFilter::Differences)
    }
}

/// Persisted workspace state for the desktop app.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    pub version: u32,
    pub left: Option<PathBuf>,
    pub right: Option<PathBuf>,
    pub mode: CompareMode,
    pub text: TextCompareOptions,
    pub folder: FolderOptions,
    pub table: TableCompareOptions,
    pub image: ImageCompareOptions,
    pub version_scheme: VersionScheme,
    /// Whether Version mode ranks a list of versions instead of comparing two.
    pub version_sort_mode: bool,
    /// Raw batch version list (newline separated, or a single comma-separated line).
    pub version_list: String,
    pub word_wrap: bool,
    /// Kept for backwards compatibility with sessions written before the
    /// five-way [`ViewFilter`] existed.
    pub show_only_differences: bool,
    /// The active result-view filter.
    pub view_filter: ViewFilter,
    /// How many neighbouring visible rows the "上下文" filter keeps on each
    /// side of a difference.
    pub context_lines: usize,
    /// Whether the result-view query is interpreted as a case-insensitive
    /// regular expression instead of a plain substring.
    pub filter_regex: bool,
    /// Whether syntax highlighting is shown in the text result view.
    pub syntax_highlight: bool,
    /// `"auto"` (infer from file extension) or a language name/alias.
    pub syntax_language: String,
    /// Editable text backing per-file folder encoding rules (`GLOB=ENCODING`).
    /// The effective parsed rules live in `folder.text_encoding_rules`.
    pub folder_encoding_rules_draft: String,
}

impl Default for Session {
    fn default() -> Self {
        Self {
            version: SESSION_VERSION,
            left: None,
            right: None,
            mode: CompareMode::Text,
            text: TextCompareOptions::default(),
            folder: FolderOptions::default(),
            table: TableCompareOptions::default(),
            image: ImageCompareOptions::default(),
            version_scheme: VersionScheme::Auto,
            version_sort_mode: false,
            version_list: String::new(),
            word_wrap: true,
            show_only_differences: false,
            view_filter: ViewFilter::All,
            context_lines: 2,
            filter_regex: false,
            syntax_highlight: true,
            syntax_language: String::from("auto"),
            folder_encoding_rules_draft: String::new(),
        }
    }
}

impl Session {
    /// Returns the active filter, upgrading a pre-ViewFilter session where
    /// `show_only_differences` was set to `true`.
    pub fn effective_view_filter(&self) -> ViewFilter {
        if self.show_only_differences && self.view_filter == ViewFilter::All {
            ViewFilter::Differences
        } else {
            self.view_filter
        }
    }

    /// Saves the session as pretty JSON, creating parent directories.
    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent).with_path(parent)?;
        }
        let mut snapshot = self.clone();
        snapshot.version = SESSION_VERSION;
        snapshot.view_filter = self.effective_view_filter();
        snapshot.show_only_differences = snapshot.view_filter.is_differences_only();
        let json = serde_json::to_vec_pretty(&snapshot)?;
        std::fs::write(path, json).with_path(path)
    }

    /// Loads a session and rejects files written by a newer format version.
    pub fn load(path: &Path) -> Result<Self> {
        let bytes = std::fs::read(path).with_path(path)?;
        let mut session: Session = serde_json::from_slice(&bytes)?;
        if session.version > SESSION_VERSION {
            return Err(Error::Message(format!(
                "session version {} is newer than supported version {SESSION_VERSION}",
                session.version
            )));
        }
        session.view_filter = session.effective_view_filter();
        session.show_only_differences = session.view_filter.is_differences_only();
        Ok(session)
    }

    /// Loads a session, falling back to defaults when the file is missing or invalid.
    pub fn load_or_default(path: &Path) -> Self {
        Self::load(path).unwrap_or_default()
    }
}

pub const SESSION_LIBRARY_VERSION: u32 = 1;
pub const SAVED_SESSION_NAME_MAX_CHARS: usize = 80;

/// A named copy of a complete comparison setup.
///
/// The name is presentation-only: the session inside is the same typed
/// [`Session`] used by the live workspace, including every compare option.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedSession {
    pub name: String,
    pub session: Session,
    /// Version-mode inputs, which are plain strings rather than file paths.
    #[serde(default)]
    pub version_left: String,
    #[serde(default)]
    pub version_right: String,
}

/// User-named sessions persisted as one small JSON library.
///
/// Entries are ordered most recently saved first. Saving an existing name
/// (case-insensitively) replaces that entry and moves it to the top.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionLibrary {
    pub version: u32,
    pub entries: Vec<SavedSession>,
}

impl Default for SessionLibrary {
    fn default() -> Self {
        Self {
            version: SESSION_LIBRARY_VERSION,
            entries: Vec::new(),
        }
    }
}

impl SessionLibrary {
    pub fn new() -> Self {
        Self::default()
    }

    /// Trims and collapses whitespace so a name stays a single readable line.
    pub fn normalize_name(raw: &str) -> Result<String> {
        let name = raw.split_whitespace().collect::<Vec<_>>().join(" ");
        if name.is_empty() {
            return Err(Error::Message(
                "a saved session needs a non-empty name".to_string(),
            ));
        }
        if name.chars().count() > SAVED_SESSION_NAME_MAX_CHARS {
            return Err(Error::Message(format!(
                "saved session names are limited to {SAVED_SESSION_NAME_MAX_CHARS} characters"
            )));
        }
        Ok(name)
    }

    /// Finds a saved setup by name, ignoring surrounding whitespace and ASCII
    /// letter case.
    pub fn get(&self, name: &str) -> Option<&SavedSession> {
        let name = Self::normalize_name(name).ok()?;
        self.entries
            .iter()
            .find(|entry| entry.name.to_lowercase() == name.to_lowercase())
    }

    /// Saves `session` under `name`. Returns `true` when an existing name was
    /// replaced and `false` when a new entry was added.
    pub fn upsert(&mut self, name: &str, session: &Session) -> Result<bool> {
        self.upsert_entry(SavedSession {
            name: name.to_owned(),
            session: session.clone(),
            version_left: String::new(),
            version_right: String::new(),
        })
    }

    /// Saves a full [`SavedSession`] snapshot, preserving version-mode values.
    pub fn upsert_entry(&mut self, mut entry: SavedSession) -> Result<bool> {
        let name = Self::normalize_name(&entry.name)?;
        entry.name = name.clone();
        entry.session.version = SESSION_VERSION;
        let existing = self
            .entries
            .iter()
            .position(|entry| entry.name.to_lowercase() == name.to_lowercase());
        if let Some(index) = existing {
            self.entries.remove(index);
        }
        self.entries.insert(0, entry);
        Ok(existing.is_some())
    }

    /// Removes the entry at `index`, returning it so the caller can show what
    /// was deleted. Out-of-range indices are ignored.
    pub fn remove(&mut self, index: usize) -> Option<SavedSession> {
        if index < self.entries.len() {
            Some(self.entries.remove(index))
        } else {
            None
        }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent).with_path(parent)?;
        }
        let mut snapshot = self.clone();
        snapshot.version = SESSION_LIBRARY_VERSION;
        for entry in &mut snapshot.entries {
            entry.session.version = SESSION_VERSION;
        }
        let json = serde_json::to_vec_pretty(&snapshot)?;
        std::fs::write(path, json).with_path(path)
    }

    pub fn load(path: &Path) -> Result<Self> {
        let bytes = std::fs::read(path).with_path(path)?;
        let mut library: Self = serde_json::from_slice(&bytes)?;
        if library.version > SESSION_LIBRARY_VERSION {
            return Err(Error::Message(format!(
                "saved-session library version {} is newer than supported version {SESSION_LIBRARY_VERSION}",
                library.version
            )));
        }
        if let Some(entry) = library
            .entries
            .iter()
            .find(|entry| entry.session.version > SESSION_VERSION)
        {
            return Err(Error::Message(format!(
                "saved session \"{}\" uses version {}; newest supported session version is {SESSION_VERSION}",
                entry.name, entry.session.version
            )));
        }
        library.version = SESSION_LIBRARY_VERSION;
        Ok(library)
    }

    pub fn load_or_default(path: &Path) -> Self {
        Self::load(path).unwrap_or_default()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentEntry {
    pub left: PathBuf,
    pub right: PathBuf,
    pub mode: CompareMode,
}

/// Most-recently-used comparison pairs, newest first.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RecentFiles {
    pub entries: Vec<RecentEntry>,
    #[serde(skip)]
    pub capacity: usize,
}

impl RecentFiles {
    pub const DEFAULT_CAPACITY: usize = 12;

    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
            capacity: Self::DEFAULT_CAPACITY,
        }
    }

    pub fn add(&mut self, left: impl Into<PathBuf>, right: impl Into<PathBuf>, mode: CompareMode) {
        let entry = RecentEntry {
            left: left.into(),
            right: right.into(),
            mode,
        };
        self.entries.retain(|existing| *existing != entry);
        self.entries.insert(0, entry);
        let capacity = if self.capacity == 0 {
            Self::DEFAULT_CAPACITY
        } else {
            self.capacity
        };
        self.entries.truncate(capacity);
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent).with_path(parent)?;
        }
        let json = serde_json::to_vec_pretty(&self.entries)?;
        std::fs::write(path, json).with_path(path)
    }

    pub fn load(path: &Path) -> Result<Self> {
        let bytes = std::fs::read(path).with_path(path)?;
        let entries: Vec<RecentEntry> = serde_json::from_slice(&bytes)?;
        Ok(Self {
            entries,
            capacity: Self::DEFAULT_CAPACITY,
        })
    }

    pub fn load_or_default(path: &Path) -> Self {
        Self::load(path).unwrap_or_else(|_| Self::new())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_file(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir()
            .join(format!("fcompare-session-{}-{nanos}", std::process::id()))
            .join(name)
    }

    #[test]
    fn session_round_trips() {
        let path = temp_file("nested/session.json");
        let mut session = Session {
            left: Some(PathBuf::from("a.txt")),
            right: Some(PathBuf::from("b.txt")),
            mode: CompareMode::Table,
            ..Default::default()
        };
        session.text.ignore_case = true;
        session.table.delimiter = b'\t';
        session.word_wrap = false;
        session.save(&path).unwrap();
        let loaded = Session::load(&path).unwrap();
        assert_eq!(loaded, session);
        assert_eq!(loaded.mode, CompareMode::Table);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn unknown_fields_and_missing_fields_are_tolerated() {
        let path = temp_file("partial.json");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(
            &path,
            r#"{"mode":"Image","left":"x.png","future_field":42}"#,
        )
        .unwrap();
        let loaded = Session::load(&path).unwrap();
        assert_eq!(loaded.mode, CompareMode::Image);
        assert_eq!(loaded.left, Some(PathBuf::from("x.png")));
        assert_eq!(loaded.right, None);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn newer_session_version_is_rejected() {
        let path = temp_file("future.json");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, r#"{"version": 999}"#).unwrap();
        assert!(Session::load(&path).is_err());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn recent_files_dedupe_and_cap() {
        let mut recent = RecentFiles::new();
        recent.capacity = 3;
        for index in 0..5 {
            recent.add(
                format!("l{index}.txt"),
                format!("r{index}.txt"),
                CompareMode::Text,
            );
        }
        assert_eq!(recent.entries.len(), 3);
        assert_eq!(recent.entries[0].left, PathBuf::from("l4.txt"));
        recent.add("l4.txt", "r4.txt", CompareMode::Text);
        assert_eq!(recent.entries.len(), 3);
        assert_eq!(
            recent
                .entries
                .iter()
                .filter(|entry| entry.left == Path::new("l4.txt"))
                .count(),
            1
        );
    }

    #[test]
    fn mode_labels_round_trip() {
        for mode in CompareMode::ALL {
            assert_eq!(CompareMode::from_label(mode.label()), Some(mode));
        }
        assert_eq!(CompareMode::from_label("csv"), None);
    }

    #[test]
    fn saved_sessions_upsert_and_round_trip() {
        let path = temp_file("nested/sessions.json");
        let mut library = SessionLibrary::new();
        let text = Session {
            left: Some(PathBuf::from("left.txt")),
            right: Some(PathBuf::from("right.txt")),
            text: TextCompareOptions {
                ignore_case: true,
                ..Default::default()
            },
            ..Default::default()
        };
        assert!(!library.upsert("  Release   notes ", &text).unwrap());
        assert_eq!(library.entries[0].name, "Release notes");
        assert!(library.upsert("release NOTES", &text).unwrap());
        assert_eq!(library.entries.len(), 1);
        let mut table = Session {
            mode: CompareMode::Table,
            ..Default::default()
        };
        table.table.has_header = false;
        assert!(!library.upsert("Dataset", &table).unwrap());
        assert_eq!(library.entries[0].name, "Dataset");
        assert!(library.get("DATASET").is_some());
        assert_eq!(library.entries.len(), 2);
        assert_eq!(library.entries[1].name, "release NOTES");
        assert_eq!(library.entries[1].session, text);
        let version = Session {
            mode: CompareMode::Version,
            version_scheme: VersionScheme::SemVer,
            ..Default::default()
        };
        let snapshot = SavedSession {
            name: "Nightly release".into(),
            session: version,
            version_left: "1.4.0-rc.1".into(),
            version_right: "1.4.0".into(),
        };
        assert!(!library.upsert_entry(snapshot.clone()).unwrap());
        assert_eq!(library.get("nightly release"), Some(&snapshot));
        library.save(&path).unwrap();
        let loaded = SessionLibrary::load(&path).unwrap();
        assert_eq!(loaded, library);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn saved_session_names_are_validated() {
        let session = Session::default();
        let mut library = SessionLibrary::new();
        assert!(library.upsert("  \t\n ", &session).is_err());
        assert!(
            library
                .upsert(&"x".repeat(SAVED_SESSION_NAME_MAX_CHARS + 1), &session)
                .is_err()
        );
        assert!(library.entries.is_empty());
        assert!(
            library
                .upsert(&"x".repeat(SAVED_SESSION_NAME_MAX_CHARS), &session)
                .is_ok()
        );
        assert_eq!(library.get("missing"), None);
    }

    #[test]
    fn version_batch_session_fields_default_and_round_trip() {
        let legacy: Session =
            serde_json::from_str(r#"{"version":1,"mode":"Version","version_scheme":"SemVer"}"#)
                .unwrap();
        assert!(!legacy.version_sort_mode);
        assert!(legacy.version_list.is_empty());

        let batch = Session {
            mode: CompareMode::Version,
            version_scheme: VersionScheme::Natural,
            version_sort_mode: true,
            version_list: "item10\nItem2\nfile1\n".into(),
            ..Default::default()
        };
        let json = serde_json::to_string(&batch).unwrap();
        let loaded: Session = serde_json::from_str(&json).unwrap();
        assert_eq!(loaded, batch);
    }

    #[test]
    fn syntax_highlight_session_fields_default_and_round_trip() {
        let legacy: Session = serde_json::from_str(r#"{"version":1,"mode":"Text"}"#).unwrap();
        assert!(legacy.syntax_highlight);
        assert_eq!(legacy.syntax_language, "auto");

        let custom = Session {
            syntax_highlight: false,
            syntax_language: "python".into(),
            ..Default::default()
        };
        let json = serde_json::to_string(&custom).unwrap();
        let loaded: Session = serde_json::from_str(&json).unwrap();
        assert_eq!(loaded, custom);
    }

    #[test]
    fn saved_session_library_rejects_future_formats() {
        let path = temp_file("future-sessions.json");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, r#"{"version": 99, "entries": []}"#).unwrap();
        assert!(SessionLibrary::load(&path).is_err());
        std::fs::write(
            &path,
            r#"{"version": 1, "entries": [{"name": "future", "session": {"version": 77}}]}"#,
        )
        .unwrap();
        assert!(SessionLibrary::load(&path).is_err());
        let defaults = SessionLibrary::load_or_default(&path);
        assert!(defaults.entries.is_empty());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn view_filter_round_trips_and_legacy_differences_migrates() {
        let path = temp_file("view-filter.json");
        let session = Session {
            view_filter: ViewFilter::Context,
            ..Default::default()
        };
        session.save(&path).unwrap();
        let raw = std::fs::read_to_string(&path).unwrap();
        assert!(raw.contains("\"view_filter\": \"context\""));
        let loaded = Session::load(&path).unwrap();
        assert_eq!(loaded.view_filter, ViewFilter::Context);
        assert!(!loaded.show_only_differences);

        std::fs::write(&path, r#"{"version":1,"show_only_differences":true}"#).unwrap();
        let legacy = Session::load(&path).unwrap();
        assert_eq!(legacy.view_filter, ViewFilter::Differences);
        assert!(legacy.show_only_differences);

        std::fs::write(&path, r#"{"version":1,"view_filter":"same"}"#).unwrap();
        let same = Session::load(&path).unwrap();
        assert_eq!(same.effective_view_filter(), ViewFilter::Same);
        assert!(!same.show_only_differences);

        let minor = Session {
            view_filter: ViewFilter::Minor,
            ..Default::default()
        };
        assert_eq!(minor.effective_view_filter(), ViewFilter::Minor);
        assert_eq!(
            ViewFilter::ALL.map(ViewFilter::label_zh),
            ["全部", "差别", "相同", "上下文", "次要"]
        );
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }
}
