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
    /// The documents being read when the file was written. One still listed
    /// when the viewer starts took it down, or was cut short by whatever did.
    #[serde(default, with = "stored_paths")]
    reading: Vec<PathBuf>,
}

#[derive(Clone, Serialize, Deserialize)]
struct DocumentEntry {
    #[serde(with = "stored_path")]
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
    #[serde(with = "stored_paths")]
    pub tabs: Vec<PathBuf>,
    pub active: Option<usize>,
}

/// How a path is written: as a string when it is valid UTF-8, which nearly
/// every one is, and otherwise as serde writes an [`OsString`], its bytes as
/// numbers under the name `Unix`, since a JSON string cannot hold them.
#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum StoredPath {
    Text(String),
    Raw(OsString),
}

impl From<&PathBuf> for StoredPath {
    fn from(path: &PathBuf) -> Self {
        match path.to_str() {
            Some(text) => Self::Text(text.to_owned()),
            None => Self::Raw(path.clone().into_os_string()),
        }
    }
}

impl From<StoredPath> for PathBuf {
    fn from(path: StoredPath) -> Self {
        match path {
            StoredPath::Text(text) => text.into(),
            StoredPath::Raw(raw) => raw.into(),
        }
    }
}

mod stored_path {
    use super::{Deserialize, PathBuf, Serialize, StoredPath};
    use serde::{Deserializer, Serializer};

    pub fn serialize<S: Serializer>(path: &PathBuf, serializer: S) -> Result<S::Ok, S::Error> {
        StoredPath::from(path).serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<PathBuf, D::Error> {
        StoredPath::deserialize(deserializer).map(PathBuf::from)
    }
}

mod stored_paths {
    use super::{Deserialize, PathBuf, StoredPath};
    use serde::{Deserializer, Serializer};

    pub fn serialize<S: Serializer>(paths: &[PathBuf], serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(paths.iter().map(StoredPath::from))
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<Vec<PathBuf>, D::Error>
    where
        D: Deserializer<'de>,
    {
        let paths = Vec::<StoredPath>::deserialize(deserializer)?;
        Ok(paths.into_iter().map(PathBuf::from).collect())
    }
}

/// The remembered settings, loaded from and saved to one file. Changes are
/// kept in memory and only written by [`Store::save`], and only when there is
/// something new to write.
///
/// Two viewers can run at once and share the file (see
/// [`crate::instance::Claim`]), so a save merges what changed here into what
/// the file holds by then rather than replace what the other has saved.
pub struct Store {
    /// Where the file lives, or `None` for a store that is never written.
    file: Option<PathBuf>,
    documents: HashMap<PathBuf, DocumentEntry>,
    session: Session,
    image_filters: ImageFilters,
    /// The documents being read here, and those that were when the last run
    /// crashed and have not been read to the end since.
    reading: Vec<PathBuf>,
    /// Whether the tabs to reopen are this viewer's to write.
    keeps_session: bool,
    changes: Changes,
}

/// What has changed since the store was last written.
#[derive(Default)]
struct Changes {
    /// The documents opened or changed.
    documents: HashMap<PathBuf, DocumentChanges>,
    session: bool,
    image_filters: bool,
    /// The documents that started or stopped being read, and which.
    reading: HashMap<PathBuf, bool>,
}

#[derive(Default)]
struct DocumentChanges {
    settings: bool,
    /// The pages whose flags were added, changed or taken away.
    flags: HashSet<usize>,
}

impl Changes {
    fn is_empty(&self) -> bool {
        self.documents.is_empty() && !self.session && !self.image_filters && self.reading.is_empty()
    }

    fn document(&mut self, path: &Path) -> &mut DocumentChanges {
        self.documents.entry(path.to_path_buf()).or_default()
    }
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
            reading: Vec::new(),
            keeps_session: true,
            changes: Changes::default(),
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
                store.documents = by_path(state.documents);
                store.session = state.session;
                store.image_filters = state.image_filters;
                store.reading = state.reading;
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
        self.changes.document(path);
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
        self.changes.document(path).flags.insert(page);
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
            self.changes.document(path).flags.insert(page);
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
            self.changes.document(path).flags.insert(page);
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
            self.changes.document(path).flags.insert(page);
        }
        entry.bookmarks.clone()
    }

    /// Remembers `settings` for the document at `path`.
    pub fn update(&mut self, path: &Path, settings: ViewSettings) {
        match self.documents.get_mut(path) {
            Some(entry) if entry.settings == settings => {}
            Some(entry) => {
                entry.settings = settings;
                self.changes.document(path).settings = true;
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
            self.changes.session = self.keeps_session;
        }
    }

    /// Leaves the tabs to reopen to another viewer already running, so the
    /// ones open here are never written. What that viewer is reading has not
    /// crashed anything either, so its notes of it are not for this one.
    pub fn leave_session(&mut self) {
        self.keeps_session = false;
        self.reading.clear();
    }

    /// Whether the document at `path` is being read here, or was when the
    /// viewer last crashed.
    pub fn is_reading(&self, path: &Path) -> bool {
        self.reading.iter().any(|reading| reading == path)
    }

    /// Notes that the document at `path` is being read. The note only helps
    /// once [`Store::save`] has written it, before the reading starts.
    pub fn start_reading(&mut self, path: &Path) {
        if !self.is_reading(path) {
            self.reading.push(path.to_path_buf());
            self.changes.reading.insert(path.to_path_buf(), true);
        }
    }

    /// Notes that the document at `path` has been read to the end, or no
    /// longer is being read, and returns whether it was until now.
    pub fn finish_reading(&mut self, path: &Path) -> bool {
        let finished = self.is_reading(path);
        if finished {
            self.reading.retain(|reading| reading != path);
            self.changes.reading.insert(path.to_path_buf(), false);
        }
        finished
    }

    /// Notes that no document is being read, as the viewer is closing
    /// properly.
    pub fn finish_reading_all(&mut self) {
        for path in std::mem::take(&mut self.reading) {
            self.changes.reading.insert(path, false);
        }
    }

    pub fn image_filters(&self) -> ImageFilters {
        self.image_filters
    }

    pub fn set_image_filters(&mut self, filters: ImageFilters) {
        if self.image_filters != filters {
            self.image_filters = filters;
            self.changes.image_filters = true;
        }
    }

    /// Writes what changed since the store was last written, if anything did,
    /// and takes in what another viewer has written to the file meanwhile.
    pub fn save(&mut self) -> io::Result<()> {
        if self.changes.is_empty() {
            return Ok(());
        }
        let Some(file) = self.file.clone() else {
            forget_oldest(&mut self.documents, &self.session.tabs);
            self.changes = Changes::default();
            return Ok(());
        };
        if let Some(directory) = file.parent() {
            fs::create_dir_all(directory)?;
        }
        let _lock = lock_beside(&file);
        let stored = match read(&file)? {
            Contents::State(state) => state,
            Contents::Missing => self.everything(),
            Contents::Garbled(reason) => {
                move_aside(&file, &reason)?;
                self.everything()
            }
            Contents::Newer => {
                log!(
                    "Settings in {} now come from a newer version, so they are left alone and \
                     nothing more is remembered this run.",
                    file.display()
                );
                self.file = None;
                return Ok(());
            }
        };

        let mut documents = by_path(stored.documents);
        self.merge_into(&mut documents);
        let session = if self.changes.session { self.session.clone() } else { stored.session };
        let mut reading = stored.reading;
        reading.retain(|path| !self.changes.reading.contains_key(path));
        reading.extend(
            self.reading.iter().filter(|path| self.changes.reading.contains_key(*path)).cloned(),
        );
        forget_oldest(&mut documents, self.session.tabs.iter().chain(&session.tabs));
        let mut entries: Vec<DocumentEntry> = documents.values().cloned().collect();
        entries.sort_by(|a, b| a.path.cmp(&b.path));
        let state = StateFile {
            version: VERSION,
            documents: entries,
            session,
            image_filters: if self.changes.image_filters {
                self.image_filters
            } else {
                stored.image_filters
            },
            reading,
        };
        replace(&file, &serde_json::to_vec_pretty(&state).map_err(io::Error::other)?)?;

        // The documents open here go on as the window shows them.
        for tab in &self.session.tabs {
            if let Some(entry) = self.documents.remove(tab) {
                documents.insert(tab.clone(), entry);
            }
        }
        self.documents = documents;
        self.changes = Changes::default();
        Ok(())
    }

    /// All that is remembered, for a file that no longer holds any of it.
    fn everything(&self) -> StateFile {
        StateFile {
            version: VERSION,
            documents: self.documents.values().cloned().collect(),
            session: if self.keeps_session { self.session.clone() } else { Session::default() },
            image_filters: self.image_filters,
            reading: self.reading.clone(),
        }
    }

    /// Makes the changes to documents since the last save to `documents`.
    fn merge_into(&self, documents: &mut HashMap<PathBuf, DocumentEntry>) {
        for (path, changes) in &self.changes.documents {
            let Some(ours) = self.documents.get(path) else {
                continue;
            };
            let entry = documents.entry(path.clone()).or_insert_with(|| ours.clone());
            entry.last_opened = entry.last_opened.max(ours.last_opened);
            if changes.settings {
                entry.settings = ours.settings.clone();
            }
            let changed = |bookmark: &Bookmark| changes.flags.contains(&bookmark.page);
            entry.bookmarks.retain(|bookmark| !changed(bookmark));
            entry.bookmarks.extend(ours.bookmarks.iter().filter(|bookmark| changed(bookmark)));
            entry.bookmarks.sort_by_key(|bookmark| bookmark.page);
        }
    }
}

fn by_path(entries: Vec<DocumentEntry>) -> HashMap<PathBuf, DocumentEntry> {
    entries.into_iter().map(|entry| (entry.path.clone(), entry)).collect()
}

/// Drops the least recently opened documents beyond [`MAX_DOCUMENTS`],
/// sparing any that are `open` in a tab. A bookmarked document is spared too:
/// its view is disposable, but its bookmarks are the reader's own work, and
/// flagging takes enough effort that they cannot pile up.
fn forget_oldest<'a>(
    documents: &mut HashMap<PathBuf, DocumentEntry>,
    open: impl IntoIterator<Item = &'a PathBuf>,
) {
    if documents.len() <= MAX_DOCUMENTS {
        return;
    }
    let open: HashSet<&PathBuf> = open.into_iter().collect();
    let mut candidates: Vec<(u64, PathBuf)> = documents
        .values()
        .filter(|entry| !open.contains(&entry.path) && entry.bookmarks.is_empty())
        .map(|entry| (entry.last_opened, entry.path.clone()))
        .collect();
    candidates.sort();
    let excess = documents.len() - MAX_DOCUMENTS;
    for (_, path) in candidates.into_iter().take(excess) {
        documents.remove(&path);
    }
}

/// Keeps other viewers from saving to `file` until the lock is dropped, so
/// none of them writes between the read and the write of a save here. The lock
/// file is never removed, as another could be waiting on it. A file system
/// without locks is no reason not to save, so there is not always one.
fn lock_beside(file: &Path) -> Option<File> {
    let lock = File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(file.with_extension("json.lock"))
        .ok()?;
    lock.lock().ok()?;
    Some(lock)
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
    use crate::{FitMode, ImageFilters, Spread, ViewSettings};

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
    fn a_path_that_is_not_utf8_loads_back() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;

        let directory = scratch("raw");
        let file = directory.join("documents.json");
        let raw = PathBuf::from(OsStr::from_bytes(b"/docs/caf\xe9.pdf"));
        let plain = PathBuf::from("/docs/caf\u{e9}.pdf");
        let session = Session { tabs: vec![raw.clone(), plain.clone()], active: Some(1) };
        let mut store = Store::load(file.clone());
        store.update(&raw, custom());
        store.toggle_bookmark(&plain, 3);
        store.set_session(session.clone());
        store.start_reading(&raw);
        store.save().unwrap();

        let loaded = Store::load(file.clone());
        assert_eq!(loaded.session(), session);
        assert!(loaded.is_reading(&raw));
        assert_eq!(loaded.document(&raw), Some(custom()));
        assert_eq!(pages(&loaded, &plain), [3]);

        // The other paths are the plain strings they always were.
        let contents: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        assert_eq!(contents["session"]["tabs"][1], "/docs/caf\u{e9}.pdf");
        assert_eq!(contents["session"]["tabs"][0]["Unix"][9], 0xe9);
    }

    fn pages(store: &Store, path: &Path) -> Vec<usize> {
        store.bookmarks(path).iter().map(|bookmark| bookmark.page).collect()
    }

    #[test]
    fn two_viewers_at_once_keep_each_others_changes() {
        let directory = scratch("two");
        let file = directory.join("documents.json");
        let (shared, other) = (Path::new("/docs/a.pdf"), Path::new("/docs/b.pdf"));
        let mut store = Store::load(file.clone());
        store.toggle_bookmark(shared, 1);
        store.toggle_bookmark(shared, 2);
        store.save().unwrap();

        // Both have loaded the file before either changes anything.
        let mut a = Store::load(file.clone());
        let mut b = Store::load(file.clone());
        a.toggle_bookmark(shared, 3);
        a.remove_bookmark(shared, 1);
        a.toggle_bookmark(other, 5);
        a.set_image_filters(ImageFilters { hide_small: false, group_repeats: false });
        a.save().unwrap();
        b.update(shared, custom());
        b.set_bookmark_hue(shared, 2, 77);
        b.save().unwrap();

        let loaded = Store::load(file.clone());
        assert_eq!(pages(&loaded, shared), [2, 3]);
        assert_eq!(loaded.bookmarks(shared)[0].hue, 77);
        assert_eq!(loaded.document(shared), Some(custom()));
        assert_eq!(pages(&loaded, other), [5]);
        assert_eq!(
            loaded.image_filters(),
            ImageFilters { hide_small: false, group_repeats: false }
        );

        // What one has saved is no longer its to insist on.
        b.remove_bookmark(shared, 3);
        b.toggle_bookmark(shared, 3);
        b.remove_bookmark(shared, 3);
        b.save().unwrap();
        a.toggle_bookmark(shared, 9);
        a.save().unwrap();
        assert_eq!(pages(&Store::load(file), shared), [2, 9]);
    }

    #[test]
    fn viewers_saving_at_the_same_moment_lose_nothing() {
        let directory = scratch("race");
        let file = directory.join("documents.json");
        std::thread::scope(|scope| {
            for viewer in 0..4 {
                let mut store = Store::load(file.clone());
                scope.spawn(move || {
                    for page in 0..10 {
                        store.toggle_bookmark(Path::new(&format!("/docs/{viewer}.pdf")), page);
                        store.save().unwrap();
                    }
                });
            }
        });
        let loaded = Store::load(file);
        for viewer in 0..4 {
            let path = format!("/docs/{viewer}.pdf");
            assert_eq!(pages(&loaded, Path::new(&path)), (0..10).collect::<Vec<_>>());
        }
    }

    #[test]
    fn only_the_first_viewer_writes_the_tabs() {
        let directory = scratch("session");
        let file = directory.join("documents.json");
        let session = |path: &str| Session { tabs: vec![path.into()], active: Some(0) };
        let mut first = Store::load(file.clone());
        let mut second = Store::load(file.clone());
        second.leave_session();
        second.set_session(session("/docs/b.pdf"));
        second.update(Path::new("/docs/b.pdf"), custom());
        second.save().unwrap();
        assert_eq!(Store::load(file.clone()).session(), Session::default());

        first.set_session(session("/docs/a.pdf"));
        first.save().unwrap();
        second.toggle_bookmark(Path::new("/docs/b.pdf"), 2);
        second.save().unwrap();
        let loaded = Store::load(file);
        assert_eq!(loaded.session(), session("/docs/a.pdf"));
        assert_eq!(loaded.document(Path::new("/docs/b.pdf")), Some(custom()));
    }

    #[test]
    fn an_open_document_keeps_the_view_its_window_shows() {
        let directory = scratch("open");
        let file = directory.join("documents.json");
        let (open, closed) = (Path::new("/docs/a.pdf"), Path::new("/docs/b.pdf"));
        let mut a = Store::load(file.clone());
        a.set_session(Session { tabs: vec![open.into()], active: Some(0) });
        a.record_open(open);
        let mut b = Store::load(file.clone());
        for path in [open, closed] {
            b.update(path, custom());
            b.toggle_bookmark(path, 4);
        }
        b.save().unwrap();
        a.save().unwrap();

        // A document not open here takes on what the other viewer saved, and
        // the open one goes on as its window shows it.
        assert_eq!(a.document(closed), Some(custom()));
        assert_eq!(a.document(open), Some(ViewSettings::default()));
        assert_eq!(pages(&a, open), Vec::<usize>::new());
        // That is not a change of its own, so the file keeps the other's.
        a.update(open, ViewSettings::default());
        a.set_image_filters(ImageFilters { hide_small: false, group_repeats: false });
        a.save().unwrap();
        let loaded = Store::load(file);
        assert_eq!(loaded.document(open), Some(custom()));
        assert_eq!(pages(&loaded, open), [4]);
    }

    #[test]
    fn a_file_replaced_since_it_was_loaded_is_not_overwritten() {
        let directory = scratch("replaced");
        let file = directory.join("documents.json");
        let path = Path::new("/docs/a.pdf");
        let mut store = Store::load(file.clone());
        store.toggle_bookmark(path, 3);
        store.save().unwrap();

        // One garbled meanwhile is moved aside, and all that is remembered
        // written in its place.
        std::fs::write(&file, "{ not json").unwrap();
        store.update(path, custom());
        store.save().unwrap();
        assert_eq!(
            std::fs::read_to_string(directory.join("documents.json.bak")).unwrap(),
            "{ not json"
        );
        assert_eq!(pages(&Store::load(file.clone()), path), [3]);

        // One a newer version has written meanwhile is left alone.
        let newer = r#"{"version": 99}"#;
        std::fs::write(&file, newer).unwrap();
        store.toggle_bookmark(path, 5);
        store.save().unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), newer);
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
    fn documents_being_read_are_remembered_until_they_have_been() {
        let directory = scratch("reading");
        let file = directory.join("documents.json");
        let (a, b) = (Path::new("/docs/a.pdf"), Path::new("/docs/b.pdf"));
        let mut store = Store::load(file.clone());
        store.start_reading(a);
        store.start_reading(b);
        assert!(store.finish_reading(b));
        assert!(!store.finish_reading(b));
        store.save().unwrap();

        let mut loaded = Store::load(file.clone());
        assert!(loaded.is_reading(a));
        assert!(!loaded.is_reading(b));
        loaded.finish_reading_all();
        loaded.save().unwrap();
        assert!(!Store::load(file).is_reading(a));
    }

    #[test]
    fn viewers_at_once_keep_apart_what_they_are_reading() {
        let directory = scratch("reading-two");
        let file = directory.join("documents.json");
        let (a, b) = (Path::new("/docs/a.pdf"), Path::new("/docs/b.pdf"));
        let mut first = Store::load(file.clone());
        first.start_reading(a);
        first.save().unwrap();

        // The first is alive and reading, so to the second nothing crashed.
        let mut second = Store::load(file.clone());
        second.leave_session();
        assert!(!second.is_reading(a));
        second.start_reading(b);
        second.save().unwrap();
        let loaded = Store::load(file.clone());
        assert!(loaded.is_reading(a) && loaded.is_reading(b));

        // One closing properly says nothing of what the other is reading.
        second.finish_reading_all();
        second.save().unwrap();
        let loaded = Store::load(file);
        assert!(loaded.is_reading(a) && !loaded.is_reading(b));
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
