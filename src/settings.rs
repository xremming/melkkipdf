//! Remembers each document's view settings and bookmarks, and the tabs that
//! were open, between runs.
//!
//! Everything lives in one small JSON file under the platform's state
//! directory. It is rewritten whole, through a temporary file synced and then
//! renamed over the old one, so a crash or a power cut mid-write leaves the
//! previous version intact.

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::{ImageFilters, ViewSettings};

/// Bumped whenever a release changes the file's layout or adds to it, so an
/// old build never misreads a newer file as its own, nor overwrites it without
/// what it does not know. Version 2 added bookmarks, and version 3 the shapes
/// of their flags and the image filters.
const VERSION: u32 = 3;
/// The oldest layout that still reads as the current one: the earlier versions
/// only lack what was added since, all of which has a default.
const OLDEST_READABLE: u32 = 1;
/// How many documents are remembered. The least recently opened are dropped
/// first, so the file cannot grow without bound.
const MAX_DOCUMENTS: usize = 500;
const FILE_NAME: &str = "documents.json";

/// The file as stored on disk.
#[derive(Serialize, Deserialize)]
struct StateFile {
    version: u32,
    #[serde(default)]
    documents: Vec<DocumentEntry>,
    #[serde(default)]
    session: Session,
    /// How the reader likes the sidebar's list of images, whatever the
    /// document.
    #[serde(default)]
    image_filters: ImageFilters,
}

#[derive(Clone, Serialize, Deserialize)]
struct DocumentEntry {
    path: PathBuf,
    /// Seconds since the Unix epoch, used to drop the least recently opened
    /// documents once there are too many.
    last_opened: u64,
    settings: ViewSettings,
    /// Sorted by page, with at most one bookmark per page.
    #[serde(default)]
    bookmarks: Vec<Bookmark>,
}

/// A page the reader has flagged.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bookmark {
    pub page: usize,
    /// The hue of its flag in degrees of OKLCH: one of [`PALETTE`], given in
    /// turn as flags are added so they are told apart at a glance, or
    /// whatever the reader picked for it.
    pub hue: u16,
    /// The shape of its flag: one of [`SHAPES`], given in turn as flags are
    /// added like the hue, or whatever the reader picked for it. A flag
    /// saved before there were shapes is a tab.
    #[serde(default)]
    pub shape: Shape,
}

/// The shape of a flag: how its end is cut.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Shape {
    /// Rounded corners, as a tab sticking out of a file.
    #[default]
    Tab,
    /// A notch cut into the end, as a ribbon's.
    Pennant,
    /// The end brought to a point.
    Arrow,
    /// A half-round end.
    Round,
}

/// The shapes a flag can have, with their names, in the order the menu
/// lists them and new flags take them (see [`next_hue`]).
pub const SHAPES: [(&str, Shape); 4] = [
    ("Tab", Shape::Tab),
    ("Pennant", Shape::Pennant),
    ("Arrow", Shape::Arrow),
    ("Round", Shape::Round),
];

impl Shape {
    /// The shape's place in [`SHAPES`], which the window tells shapes by.
    pub fn index(self) -> usize {
        SHAPES.iter().position(|&(_, shape)| shape == self).expect("every shape is listed")
    }

    /// The shape at `index` in [`SHAPES`], if there is one.
    pub fn from_index(index: usize) -> Option<Self> {
        SHAPES.get(index).map(|&(_, shape)| shape)
    }
}

/// The colours a flag can have, as names and hues in degrees of OKLCH, far
/// enough apart to be told from one another at a glance. A new flag takes
/// the first of them used by the fewest of the document's flags, so flags
/// go round the palette and a colour freed up is taken again.
pub const PALETTE: [(&str, u16); 6] =
    [("Red", 25), ("Orange", 60), ("Yellow", 108), ("Green", 145), ("Blue", 265), ("Purple", 310)];

/// The tabs that were open, in order, and which of them was shown.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Session {
    pub tabs: Vec<PathBuf>,
    pub active: Option<usize>,
}

/// The remembered settings, loaded from and saved to one file. Changes are
/// kept in memory and only written by [`Store::save`], and only when there is
/// something new to write.
pub struct Store {
    /// Where the file lives, or `None` for a store that is never written.
    file: Option<PathBuf>,
    documents: HashMap<PathBuf, DocumentEntry>,
    session: Session,
    image_filters: ImageFilters,
    dirty: bool,
}

impl Store {
    /// The store in the platform's usual place: `$XDG_STATE_HOME/melkkipdf`
    /// on Linux (inside the flatpak's own directory when sandboxed) and the
    /// application support directory on macOS, which has no state directory.
    pub fn open_default() -> Self {
        let directory = flatpak_state_dir(|name| std::env::var_os(name))
            .or_else(dirs::state_dir)
            .map(|dir| dir.join("melkkipdf"))
            .or_else(|| dirs::data_dir().map(|dir| dir.join("io.github.xremming.MelkkiPDF")));
        match directory {
            Some(directory) => Self::load(directory.join(FILE_NAME)),
            None => {
                log!("Found no directory to keep settings in, so they will not be saved.");
                Self::in_memory()
            }
        }
    }

    /// A store that starts empty and never touches the disk.
    pub fn in_memory() -> Self {
        Self {
            file: None,
            documents: HashMap::new(),
            session: Session::default(),
            image_filters: ImageFilters::default(),
            dirty: false,
        }
    }

    /// Loads the store from `file`. A missing file is simply an empty store. One
    /// that makes no sense is moved aside to a backup (see [`backup_path`]),
    /// rather than overwritten by the next save, and the store starts empty.
    ///
    /// A file written by a newer version, or one that cannot be read or moved
    /// aside, is left where it is and the store never writes it, so what it
    /// holds is not lost. That run remembers nothing.
    pub fn load(file: PathBuf) -> Self {
        let mut store = Self { file: Some(file.clone()), ..Self::in_memory() };
        let left_alone = match read(&file) {
            Ok(Contents::Missing) => return store,
            Ok(Contents::State(state)) => {
                store.documents =
                    state.documents.into_iter().map(|entry| (entry.path.clone(), entry)).collect();
                store.session = state.session;
                store.image_filters = state.image_filters;
                return store;
            }
            Ok(Contents::Garbled(reason)) => match move_aside(&file, &reason) {
                Ok(()) => return store,
                Err(err) => format!("are garbled and cannot be moved aside ({err})"),
            },
            Ok(Contents::Newer) => "come from a newer version".to_owned(),
            Err(err) => format!("cannot be read ({err})"),
        };
        log!(
            "Settings in {} {left_alone}, so they are left alone and nothing is remembered this \
             run.",
            file.display()
        );
        store.file = None;
        store
    }

    /// The settings remembered for the document at `path`, if any.
    pub fn document(&self, path: &Path) -> Option<ViewSettings> {
        self.documents.get(path).map(|entry| entry.settings.clone())
    }

    /// Notes that the document at `path` was just opened, so it is the last to
    /// be forgotten.
    pub fn record_open(&mut self, path: &Path) {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs());
        let entry = self.documents.entry(path.to_path_buf()).or_insert_with(|| DocumentEntry {
            path: path.to_path_buf(),
            last_opened: now,
            settings: ViewSettings::default(),
            bookmarks: Vec::new(),
        });
        entry.last_opened = now;
        self.dirty = true;
    }

    /// The bookmarks of the document at `path`, sorted by page.
    pub fn bookmarks(&self, path: &Path) -> Vec<Bookmark> {
        self.documents.get(path).map_or_else(Vec::new, |entry| entry.bookmarks.clone())
    }

    /// Flags `page` of the document at `path`, or takes its flag away if it
    /// has one, and returns the document's bookmarks as they are now.
    pub fn toggle_bookmark(&mut self, path: &Path, page: usize) -> Vec<Bookmark> {
        if self
            .documents
            .get(path)
            .is_some_and(|entry| entry.bookmarks.iter().any(|b| b.page == page))
        {
            return self.remove_bookmark(path, page);
        }
        if !self.documents.contains_key(path) {
            self.record_open(path);
        }
        let entry = self.documents.get_mut(path).expect("the document was just recorded");
        let at = entry.bookmarks.partition_point(|bookmark| bookmark.page < page);
        let hue = next_hue(&entry.bookmarks);
        let shape = next_shape(&entry.bookmarks);
        entry.bookmarks.insert(at, Bookmark { page, hue, shape });
        self.dirty = true;
        entry.bookmarks.clone()
    }

    /// Gives the flag on `page` of the document at `path` the colour of
    /// `hue`, if it has one, and returns the document's bookmarks as they are
    /// now.
    pub fn set_bookmark_hue(&mut self, path: &Path, page: usize, hue: u16) -> Vec<Bookmark> {
        let Some(entry) = self.documents.get_mut(path) else {
            return Vec::new();
        };
        if let Some(bookmark) = entry.bookmarks.iter_mut().find(|bookmark| bookmark.page == page)
            && bookmark.hue != hue
        {
            bookmark.hue = hue;
            self.dirty = true;
        }
        entry.bookmarks.clone()
    }

    /// Gives the flag on `page` of the document at `path` the shape `shape`,
    /// if it has one, and returns the document's bookmarks as they are now.
    pub fn set_bookmark_shape(&mut self, path: &Path, page: usize, shape: Shape) -> Vec<Bookmark> {
        let Some(entry) = self.documents.get_mut(path) else {
            return Vec::new();
        };
        if let Some(bookmark) = entry.bookmarks.iter_mut().find(|bookmark| bookmark.page == page)
            && bookmark.shape != shape
        {
            bookmark.shape = shape;
            self.dirty = true;
        }
        entry.bookmarks.clone()
    }

    /// Takes away the flag on `page` of the document at `path`, if it has one,
    /// and returns the document's bookmarks as they are now.
    pub fn remove_bookmark(&mut self, path: &Path, page: usize) -> Vec<Bookmark> {
        let Some(entry) = self.documents.get_mut(path) else {
            return Vec::new();
        };
        let before = entry.bookmarks.len();
        entry.bookmarks.retain(|bookmark| bookmark.page != page);
        if entry.bookmarks.len() != before {
            self.dirty = true;
        }
        entry.bookmarks.clone()
    }

    /// Remembers `settings` for the document at `path`.
    pub fn update(&mut self, path: &Path, settings: ViewSettings) {
        match self.documents.get_mut(path) {
            Some(entry) if entry.settings == settings => {}
            Some(entry) => {
                entry.settings = settings;
                self.dirty = true;
            }
            None => {
                self.record_open(path);
                self.update(path, settings);
            }
        }
    }

    pub fn session(&self) -> Session {
        self.session.clone()
    }

    pub fn set_session(&mut self, session: Session) {
        if self.session != session {
            self.session = session;
            self.dirty = true;
        }
    }

    pub fn image_filters(&self) -> ImageFilters {
        self.image_filters
    }

    pub fn set_image_filters(&mut self, filters: ImageFilters) {
        if self.image_filters != filters {
            self.image_filters = filters;
            self.dirty = true;
        }
    }

    /// Writes the store out if anything changed since it was last written.
    pub fn save(&mut self) -> io::Result<()> {
        if !self.dirty {
            return Ok(());
        }
        self.forget_oldest();
        let Some(file) = &self.file else {
            self.dirty = false;
            return Ok(());
        };

        // A path that is not valid UTF-8 cannot be written as a JSON string, so
        // such a document is not remembered rather than failing the whole save.
        let mut documents: Vec<DocumentEntry> = self
            .documents
            .values()
            .filter(|entry| entry.path.to_str().is_some())
            .cloned()
            .collect();
        documents.sort_by(|a, b| a.path.cmp(&b.path));
        // Dropping a tab moves the ones after it down, so the active index
        // has to follow its tab, or go if the tab itself was dropped.
        let mut session = Session::default();
        for (index, tab) in self.session.tabs.iter().enumerate() {
            if tab.to_str().is_none() {
                continue;
            }
            if self.session.active == Some(index) {
                session.active = Some(session.tabs.len());
            }
            session.tabs.push(tab.clone());
        }
        let state =
            StateFile { version: VERSION, documents, session, image_filters: self.image_filters };
        let contents = serde_json::to_vec_pretty(&state).map_err(io::Error::other)?;

        if let Some(directory) = file.parent() {
            fs::create_dir_all(directory)?;
        }
        replace(file, &contents)?;
        self.dirty = false;
        Ok(())
    }

    /// Drops the least recently opened documents beyond [`MAX_DOCUMENTS`],
    /// sparing any that are open in a tab. A bookmarked document is spared
    /// too: its view is disposable, but its bookmarks are the reader's own
    /// work, and flagging takes enough effort that they cannot pile up.
    fn forget_oldest(&mut self) {
        if self.documents.len() <= MAX_DOCUMENTS {
            return;
        }
        let open: HashSet<&PathBuf> = self.session.tabs.iter().collect();
        let mut candidates: Vec<(u64, PathBuf)> = self
            .documents
            .values()
            .filter(|entry| !open.contains(&entry.path) && entry.bookmarks.is_empty())
            .map(|entry| (entry.last_opened, entry.path.clone()))
            .collect();
        candidates.sort();
        let excess = self.documents.len() - MAX_DOCUMENTS;
        for (_, path) in candidates.into_iter().take(excess) {
            self.documents.remove(&path);
        }
    }
}

/// The state directory of the flatpak the viewer runs in, when it runs in one
/// from before 1.13.1. Those leave `XDG_STATE_HOME` as the reader's session has
/// it, set or not, and the usual place is then in the reader's own home, which
/// the sandbox may only read. This is where later ones point it. `var` looks up
/// an environment variable.
fn flatpak_state_dir(var: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    let id = var("FLATPAK_ID")?;
    let app = PathBuf::from(var("HOME")?).join(".var/app").join(id);
    if var("XDG_STATE_HOME").is_some_and(|dir| Path::new(&dir).starts_with(&app)) {
        return None;
    }
    Some(app.join(".local/state"))
}

/// The hue for a flag added to `bookmarks`: the first of [`PALETTE`] that
/// the fewest of them have.
fn next_hue(bookmarks: &[Bookmark]) -> u16 {
    least_used(PALETTE.iter().map(|&(_, hue)| hue), bookmarks.iter().map(|bookmark| bookmark.hue))
}

/// The shape for a flag added to `bookmarks`: the first of [`SHAPES`] that
/// the fewest of them have.
fn next_shape(bookmarks: &[Bookmark]) -> Shape {
    least_used(
        SHAPES.iter().map(|&(_, shape)| shape),
        bookmarks.iter().map(|bookmark| bookmark.shape),
    )
}

/// The first of `choices` that appears fewest times in `taken`, so handing
/// them out this way goes round the choices in order and takes a freed one
/// again.
fn least_used<T: Copy + PartialEq>(
    choices: impl Iterator<Item = T>,
    taken: impl Iterator<Item = T> + Clone,
) -> T {
    choices
        .map(|choice| (taken.clone().filter(|&used| used == choice).count(), choice))
        .min_by_key(|&(used, _)| used)
        .map(|(_, choice)| choice)
        .expect("there is always a choice")
}

/// What a settings file turned out to hold.
enum Contents {
    Missing,
    State(StateFile),
    /// The layout of a newer version of the viewer.
    Newer,
    /// Nothing any version wrote, and why it is taken for that.
    Garbled(String),
}

fn read(file: &Path) -> io::Result<Contents> {
    let contents = match fs::read(file) {
        Ok(contents) => contents,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Contents::Missing),
        Err(err) => return Err(err),
    };

    // The version alone, so a newer file is recognised even when the rest of
    // its layout would not parse.
    #[derive(Deserialize)]
    struct Versioned {
        version: u32,
    }
    if let Ok(Versioned { version }) = serde_json::from_slice(&contents)
        && version > VERSION
    {
        return Ok(Contents::Newer);
    }

    Ok(match serde_json::from_slice::<StateFile>(&contents) {
        Ok(state) if state.version >= OLDEST_READABLE => Contents::State(state),
        Ok(state) => Contents::Garbled(format!("unknown version {}", state.version)),
        Err(err) => Contents::Garbled(err.to_string()),
    })
}

/// Writes `contents` over `file` so that a crash or a power cut leaves either
/// the old file or the new one.
fn replace(file: &Path, contents: &[u8]) -> io::Result<()> {
    // Named after the process, so two that save at once never write the same.
    let temporary = file.with_extension(format!("json.{}.tmp", std::process::id()));
    let replaced = File::create(&temporary)
        .and_then(|mut out| {
            out.write_all(contents)?;
            // Some file systems would otherwise let the new name reach the disk
            // before what it names, and a power cut in between empties the file.
            out.sync_all()
        })
        .and_then(|()| fs::rename(&temporary, file));
    if replaced.is_err() {
        // No later process would write over it, as it has a name of its own.
        let _ = fs::remove_file(&temporary);
    }
    replaced
}

/// Moves a garbled settings `file` out of the way of the next save.
fn move_aside(file: &Path, reason: &str) -> io::Result<()> {
    let backup = backup_path(file);
    fs::rename(file, &backup)?;
    log!(
        "Settings in {} are garbled ({reason}), so they were moved to {}.",
        file.display(),
        backup.display()
    );
    Ok(())
}

/// Where to move a garbled settings `file`: `<file>.bak`, or the first of
/// `<file>.1.bak`, `<file>.2.bak` and so on that is free, so a second
/// garbled file never replaces the backup of the first.
fn backup_path(file: &Path) -> PathBuf {
    let first = file.with_extension("json.bak");
    if !first.exists() {
        return first;
    }
    (1..)
        .map(|number| file.with_extension(format!("json.{number}.bak")))
        .find(|path| !path.exists())
        .expect("ran out of backup names")
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::{
        MAX_DOCUMENTS, PALETTE, SHAPES, Session, Shape, Store, flatpak_state_dir, replace,
    };
    use crate::{FitMode, Spread, ViewSettings};

    /// A fresh, empty directory for one test's settings file, removed again
    /// when the test is done with it.
    struct Scratch(PathBuf);

    impl Scratch {
        fn join(&self, path: &str) -> PathBuf {
            self.0.join(path)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn scratch(name: &str) -> Scratch {
        let directory =
            std::env::temp_dir().join(format!("melkkipdf-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        Scratch(directory)
    }

    fn custom() -> ViewSettings {
        ViewSettings {
            continuous: false,
            spread: Spread::Even,
            fit: FitMode::Free,
            zoom: 1.5,
            page: 7,
        }
    }

    #[test]
    fn saved_settings_load_back() {
        let directory = scratch("round-trip");
        let file = directory.join("documents.json");
        let mut store = Store::load(file.clone());
        store.update(Path::new("/docs/a.pdf"), custom());
        store.set_session(Session { tabs: vec!["/docs/a.pdf".into()], active: Some(0) });
        store.save().unwrap();

        let loaded = Store::load(file);
        assert_eq!(loaded.document(Path::new("/docs/a.pdf")), Some(custom()));
        assert_eq!(loaded.document(Path::new("/docs/b.pdf")), None);
        assert_eq!(loaded.session(), Session { tabs: vec!["/docs/a.pdf".into()], active: Some(0) });
    }

    #[test]
    fn flags_go_round_the_palette_and_take_a_freed_colour_again() {
        let mut store = Store::in_memory();
        let path = Path::new("/docs/a.pdf");
        let hues = |store: &Store| -> Vec<u16> {
            store.bookmarks(path).iter().map(|bookmark| bookmark.hue).collect()
        };
        for page in 0..PALETTE.len() + 1 {
            store.toggle_bookmark(path, page);
        }
        let mut expected: Vec<u16> = PALETTE.iter().map(|&(_, hue)| hue).collect();
        expected.push(PALETTE[0].1);
        assert_eq!(hues(&store), expected);

        // Taking away a flag frees its colour for the next flag added.
        store.remove_bookmark(path, 3);
        store.toggle_bookmark(path, 20);
        assert_eq!(hues(&store).last(), Some(&PALETTE[3].1));

        // A colour the reader picks sticks, and only that flag changes.
        let bookmarks = store.set_bookmark_hue(path, 20, PALETTE[5].1);
        assert_eq!(bookmarks.last().map(|bookmark| bookmark.hue), Some(PALETTE[5].1));
        assert_eq!(hues(&store)[0], PALETTE[0].1);
        assert!(store.set_bookmark_hue(path, 999, 0).len() == bookmarks.len());
    }

    #[test]
    fn flags_go_round_the_shapes_too() {
        let mut store = Store::in_memory();
        let path = Path::new("/docs/a.pdf");
        let shapes = |store: &Store| -> Vec<Shape> {
            store.bookmarks(path).iter().map(|bookmark| bookmark.shape).collect()
        };
        for page in 0..SHAPES.len() + 1 {
            store.toggle_bookmark(path, page);
        }
        let mut expected: Vec<Shape> = SHAPES.iter().map(|&(_, shape)| shape).collect();
        expected.push(Shape::Tab);
        assert_eq!(shapes(&store), expected);

        store.set_bookmark_shape(path, 1, Shape::Arrow);
        assert_eq!(shapes(&store)[1], Shape::Arrow);
        assert_eq!(shapes(&store)[0], Shape::Tab);
        assert_eq!(Shape::from_index(Shape::Arrow.index()), Some(Shape::Arrow));
        assert_eq!(Shape::from_index(SHAPES.len()), None);
    }

    #[test]
    fn bookmarks_are_kept_by_page() {
        let mut store = Store::in_memory();
        let path = Path::new("/docs/a.pdf");
        store.toggle_bookmark(path, 7);
        store.toggle_bookmark(path, 2);
        store.toggle_bookmark(path, 12);
        let pages = |store: &Store| -> Vec<usize> {
            store.bookmarks(path).iter().map(|bookmark| bookmark.page).collect()
        };
        assert_eq!(pages(&store), vec![2, 7, 12]);

        // Flagging a flagged page takes the flag away, and only that one.
        store.toggle_bookmark(path, 7);
        assert_eq!(pages(&store), vec![2, 12]);
        store.remove_bookmark(path, 12);
        store.remove_bookmark(path, 12);
        assert_eq!(pages(&store), vec![2]);
        assert_eq!(store.bookmarks(Path::new("/docs/b.pdf")), Vec::new());
    }

    #[test]
    fn saved_bookmarks_load_back() {
        let directory = scratch("bookmarks");
        let file = directory.join("documents.json");
        let mut store = Store::load(file.clone());
        let bookmarks = store.toggle_bookmark(Path::new("/docs/a.pdf"), 3);
        store.save().unwrap();

        let loaded = Store::load(file);
        assert_eq!(loaded.bookmarks(Path::new("/docs/a.pdf")), bookmarks);
    }

    #[test]
    fn a_file_from_before_bookmarks_still_loads() {
        let directory = scratch("v1");
        let file = directory.join("documents.json");
        let older = r#"{
            "version": 1,
            "documents": [{
                "path": "/docs/a.pdf",
                "last_opened": 1,
                "settings": {"continuous": false, "spread": "even", "fit": "free", "zoom": 1.5, "page": 7}
            }],
            "session": {"tabs": ["/docs/a.pdf"], "active": 0}
        }"#;
        std::fs::write(&file, older).unwrap();

        let store = Store::load(file);
        assert_eq!(store.document(Path::new("/docs/a.pdf")), Some(custom()));
        assert_eq!(store.bookmarks(Path::new("/docs/a.pdf")), Vec::new());
        assert!(!directory.join("documents.json.bak").exists());
    }

    #[test]
    fn builds_that_would_drop_shapes_and_filters_leave_the_file_alone() {
        let directory = scratch("newer");
        let file = directory.join("documents.json");
        let mut store = Store::load(file.clone());
        store.toggle_bookmark(Path::new("/docs/a.pdf"), 3);
        store.save().unwrap();

        // Version 2 is what the builds without shapes or filters write, and
        // the newest version they take for their own.
        let contents: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        assert!(contents["documents"][0]["bookmarks"][0]["shape"].is_string());
        assert!(contents["image_filters"].is_object());
        assert!(contents["version"].as_u64().unwrap() > 2);
    }

    #[test]
    fn an_old_flatpak_keeps_its_state_in_the_apps_own_directory() {
        let state_dir = |variables: &[(&str, &str)]| {
            flatpak_state_dir(|name| {
                variables.iter().find(|(known, _)| *known == name).map(|(_, value)| value.into())
            })
        };
        let (home, id) = (("HOME", "/home/a"), ("FLATPAK_ID", "org.example.App"));
        let own = "/home/a/.var/app/org.example.App/.local/state";
        assert_eq!(state_dir(&[home, id]), Some(own.into()));
        // The reader's session may say where to keep state outside it.
        let session = ("XDG_STATE_HOME", "/home/a/.local/state");
        assert_eq!(state_dir(&[home, id, session]), Some(own.into()));
        // A flatpak that points into its own directory, and no flatpak at all,
        // are left to the usual place.
        assert_eq!(state_dir(&[home, id, ("XDG_STATE_HOME", own)]), None);
        assert_eq!(state_dir(&[home, session]), None);
    }

    #[test]
    fn a_missing_file_is_an_empty_store() {
        let directory = scratch("missing");
        let store = Store::load(directory.join("documents.json"));
        assert_eq!(store.session(), Session::default());
    }

    #[test]
    fn an_unreadable_file_is_moved_aside() {
        let directory = scratch("corrupt");
        let file = directory.join("documents.json");
        std::fs::write(&file, "{ not json").unwrap();

        let store = Store::load(file.clone());
        assert_eq!(store.session(), Session::default());
        assert!(!file.exists(), "the unreadable file should not stay in place");
        assert_eq!(
            std::fs::read_to_string(directory.join("documents.json.bak")).unwrap(),
            "{ not json"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_file_that_cannot_be_read_is_left_alone() {
        use std::fs::{Permissions, set_permissions};
        use std::os::unix::fs::PermissionsExt;

        let directory = scratch("denied");
        let file = directory.join("documents.json");
        let path = Path::new("/docs/a.pdf");
        let mut store = Store::load(file.clone());
        let bookmarks = store.toggle_bookmark(path, 3);
        store.save().unwrap();

        set_permissions(&file, Permissions::from_mode(0o000)).unwrap();
        if std::fs::read(&file).is_ok() {
            // Nothing is out of root's reach, so there is nothing to test.
            return;
        }
        let mut store = Store::load(file.clone());
        store.record_open(path);
        store.save().unwrap();
        set_permissions(&file, Permissions::from_mode(0o600)).unwrap();
        assert_eq!(Store::load(file).bookmarks(path), bookmarks);
    }

    #[test]
    fn a_file_from_a_newer_version_is_left_alone() {
        let directory = scratch("version");
        let file = directory.join("documents.json");
        let newer = r#"{"version": 99, "documents": {"a new": "layout"}}"#;
        std::fs::write(&file, newer).unwrap();

        let mut store = Store::load(file.clone());
        store.update(Path::new("/docs/a.pdf"), custom());
        store.save().unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), newer);
        assert!(!directory.join("documents.json.bak").exists());
    }

    #[test]
    fn a_second_unreadable_file_keeps_the_first_backup() {
        let directory = scratch("backups");
        let file = directory.join("documents.json");
        std::fs::write(&file, "first").unwrap();
        Store::load(file.clone());
        std::fs::write(&file, "second").unwrap();
        Store::load(file.clone());

        let read = |name: &str| std::fs::read_to_string(directory.join(name)).unwrap();
        assert_eq!(read("documents.json.bak"), "first");
        assert_eq!(read("documents.json.1.bak"), "second");
    }

    #[cfg(unix)]
    #[test]
    fn the_active_tab_follows_it_past_an_unsaveable_path() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;

        let directory = scratch("active");
        let file = directory.join("documents.json");
        let unsaveable = PathBuf::from(OsStr::from_bytes(b"/docs/\xff.pdf"));
        let mut store = Store::load(file.clone());
        store
            .set_session(Session { tabs: vec![unsaveable, "/docs/a.pdf".into()], active: Some(1) });
        store.save().unwrap();

        let loaded = Store::load(file);
        assert_eq!(loaded.session(), Session { tabs: vec!["/docs/a.pdf".into()], active: Some(0) });
    }

    #[test]
    fn saving_leaves_no_temporary_file_behind() {
        let directory = scratch("temporary");
        // A directory in the file's place fails the rename, the last step.
        let file = directory.join("documents.json");
        std::fs::create_dir(&file).unwrap();
        let names = || -> Vec<_> {
            let entries = std::fs::read_dir(&directory.0).unwrap();
            entries.map(|entry| entry.unwrap().file_name()).collect()
        };
        assert!(replace(&file, b"new").is_err());
        assert_eq!(names(), ["documents.json"]);

        std::fs::remove_dir(&file).unwrap();
        replace(&file, b"new").unwrap();
        assert_eq!(names(), ["documents.json"]);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "new");
    }

    #[test]
    fn saving_without_changes_does_not_write() {
        let directory = scratch("unchanged");
        let file = directory.join("documents.json");
        let mut store = Store::load(file.clone());
        store.update(Path::new("/docs/a.pdf"), custom());
        store.save().unwrap();
        std::fs::remove_file(&file).unwrap();

        store.update(Path::new("/docs/a.pdf"), custom());
        store.save().unwrap();
        assert!(!file.exists(), "an unchanged store was written again");
    }

    #[test]
    fn the_least_recently_opened_are_forgotten_first() {
        let mut store = Store::in_memory();
        for index in 0..MAX_DOCUMENTS + 2 {
            let path = PathBuf::from(format!("/docs/{index}.pdf"));
            store.update(&path, custom());
            store.documents.get_mut(&path).unwrap().last_opened = index as u64;
        }
        // The oldest document is open in a tab and the next oldest has a
        // bookmark, so they survive in place of the two after them.
        store.set_session(Session { tabs: vec!["/docs/0.pdf".into()], active: Some(0) });
        store.toggle_bookmark(Path::new("/docs/1.pdf"), 0);
        store.save().unwrap();

        assert_eq!(store.documents.len(), MAX_DOCUMENTS);
        assert!(store.document(Path::new("/docs/0.pdf")).is_some());
        assert!(store.document(Path::new("/docs/1.pdf")).is_some());
        assert!(store.document(Path::new("/docs/2.pdf")).is_none());
        assert!(store.document(Path::new("/docs/3.pdf")).is_none());
        assert!(store.document(Path::new("/docs/4.pdf")).is_some());
    }
}
