//! Remembers which documents are being read, so that a start after a crash
//! knows which of them not to go straight back to.
//!
//! The notes go to a file of their own beside the settings, a line for each
//! document that starts or stops being read. A line is only ever appended and
//! not synced, since what a process has written outlives it. That makes a note
//! cheap enough to be written on the UI thread before the first of the document
//! is read.
//!
//! Every viewer has such a file to itself, and holds a lock on it for as long
//! as it runs. A file with notes that nobody has locked was therefore left by a
//! viewer that is gone, and what it was reading took it down, or was cut short
//! by what did. Where files cannot be locked, nothing can be said of the
//! documents still noted, and none is blamed.

use std::collections::HashSet;
use std::fs::{self, File, TryLockError};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::settings::stored_path;

/// One line of the file. A document that took a viewer down and is tried again
/// has been started twice, and still counts as being read once it is stopped.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Note {
    Started(#[serde(with = "stored_path")] PathBuf),
    /// Whoever started it stopped before the end, by choice.
    Stopped(#[serde(with = "stored_path")] PathBuf),
    /// It has been read to the end, or its tab was closed after it had taken
    /// a viewer down, so nothing noted of it before counts any longer.
    Cleared(#[serde(with = "stored_path")] PathBuf),
}

/// The documents being read, by this viewer and by the last to crash.
#[derive(Default)]
pub struct Reading {
    /// The file with the notes, locked, or `None` when none are kept.
    file: Option<File>,
    /// The documents this viewer is reading.
    started: HashSet<PathBuf>,
    /// The documents that were being read when a viewer crashed, and have not
    /// been cleared since.
    crashed: HashSet<PathBuf>,
}

impl Reading {
    /// Finds this viewer a file for its notes, which is `file` unless another
    /// viewer has it, and takes over what those that are gone have left.
    pub fn open(file: &Path) -> Self {
        Self::try_open(file).unwrap_or_else(|err| {
            log!(
                "Failed to use {}, so a document that crashes the viewer will be opened again: \
                 {err}.",
                file.display()
            );
            Self::default()
        })
    }

    fn try_open(first: &Path) -> io::Result<Self> {
        if let Some(directory) = first.parent() {
            fs::create_dir_all(directory)?;
        }
        let mut own: Option<File> = None;
        let mut crashed = HashSet::new();
        // The files are never removed, as another viewer could be about to lock
        // one, so there are as many as have ever been needed at once.
        for number in 0.. {
            let path = match number {
                0 => first.to_path_buf(),
                _ => first.with_added_extension(number.to_string()),
            };
            let opened = File::options().read(true).append(true).create(own.is_none()).open(path);
            let mut file = match opened {
                Err(err) if own.is_some() && err.kind() == io::ErrorKind::NotFound => break,
                opened => opened?,
            };
            match file.try_lock() {
                Ok(()) => {}
                Err(TryLockError::WouldBlock) => continue,
                Err(TryLockError::Error(err)) => return Err(err),
            }
            let mut notes = Vec::new();
            file.read_to_end(&mut notes)?;
            let left = still_read(&notes);
            // Written anew, or the file would only ever grow. The notes of
            // another are only taken away once they are in this viewer's own.
            if own.is_none() {
                file.set_len(0)?;
            }
            let notes = own.as_ref().unwrap_or(&file);
            for path in left {
                if crashed.insert(path.clone()) {
                    append(notes, &Note::Started(path))?;
                }
            }
            match own {
                Some(_) => file.set_len(0)?,
                None => own = Some(file),
            }
        }
        Ok(Self { file: own, started: HashSet::new(), crashed })
    }

    /// The documents that took a viewer down and have not been read to the end
    /// since, in the order of their paths.
    pub fn crashed(&self) -> Vec<PathBuf> {
        let mut crashed: Vec<PathBuf> = self.crashed.iter().cloned().collect();
        crashed.sort();
        crashed
    }

    /// Whether the document at `path` took a viewer down and has not been read
    /// to the end since.
    pub fn crashed_on(&self, path: &Path) -> bool {
        self.crashed.contains(path)
    }

    /// Notes that this viewer is about to read the document at `path`.
    pub fn start(&mut self, path: &Path) {
        if self.started.insert(path.to_path_buf()) {
            self.note(Note::Started(path.to_path_buf()));
        }
    }

    /// Notes that the document at `path` has been read to the end.
    pub fn finish(&mut self, path: &Path) {
        let started = self.started.remove(path);
        if self.crashed.remove(path) || started {
            self.note(Note::Cleared(path.to_path_buf()));
        }
    }

    /// Notes that the tab of the document at `path` was closed, however much
    /// of it has been read.
    pub fn close(&mut self, path: &Path) {
        let started = self.started.remove(path);
        if self.crashed.remove(path) {
            self.note(Note::Cleared(path.to_path_buf()));
        } else if started {
            self.note(Note::Stopped(path.to_path_buf()));
        }
    }

    /// Notes that this viewer stops reading as it is closing properly. What
    /// took a viewer down before stays noted, tried again since or not.
    pub fn quit(&mut self) {
        for path in std::mem::take(&mut self.started) {
            self.note(Note::Stopped(path));
        }
    }

    fn note(&self, note: Note) {
        if let Some(file) = &self.file
            && let Err(err) = append(file, &note)
        {
            log!("Failed to note which documents are being read: {err}.");
        }
    }
}

/// Adds `note` to the end of `file` in a single write, so that a crash leaves
/// all of it or nothing.
fn append(mut file: &File, note: &Note) -> io::Result<()> {
    let mut line = serde_json::to_vec(note).map_err(io::Error::other)?;
    line.push(b'\n');
    file.write_all(&line)
}

/// The documents that `notes` leaves being read, each once. A line that makes
/// no sense, as a power cut may leave, is passed over.
fn still_read(notes: &[u8]) -> Vec<PathBuf> {
    let mut reading: Vec<PathBuf> = Vec::new();
    for line in notes.split(|&byte| byte == b'\n') {
        match serde_json::from_slice(line) {
            Ok(Note::Started(path)) => reading.push(path),
            Ok(Note::Stopped(path)) => {
                if let Some(at) = reading.iter().position(|reading| *reading == path) {
                    reading.remove(at);
                }
            }
            Ok(Note::Cleared(path)) => reading.retain(|reading| *reading != path),
            Err(_) => {}
        }
    }
    let mut seen = HashSet::new();
    reading.retain(|path| seen.insert(path.clone()));
    reading
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::Reading;

    /// A fresh, empty directory for one test's notes, removed again when the
    /// test is done with it.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let directory = std::env::temp_dir()
                .join(format!("melkkipdf-reading-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&directory);
            Self(directory)
        }

        /// Starts a viewer. Dropping it without [`Reading::quit`] is a crash.
        fn viewer(&self) -> Reading {
            Reading::open(&self.file())
        }

        fn file(&self) -> PathBuf {
            self.0.join("documents.json.reading")
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const A: &str = "/docs/a.pdf";
    const B: &str = "/docs/b.pdf";

    /// Whether A and B are each held to have crashed a viewer.
    fn crashed(viewer: &Reading) -> [bool; 2] {
        [A, B].map(|path| viewer.crashed_on(Path::new(path)))
    }

    #[test]
    fn a_document_being_read_in_a_crash_is_noted_until_it_has_been_read() {
        let directory = Scratch::new("crash");
        let mut viewer = directory.viewer();
        viewer.start(Path::new(A));
        viewer.start(Path::new(B));
        viewer.finish(Path::new(B));
        assert_eq!(crashed(&viewer), [false, false]);
        drop(viewer);

        // Neither closing properly nor trying again without getting to the
        // end changes that.
        let mut viewer = directory.viewer();
        assert_eq!(crashed(&viewer), [true, false]);
        viewer.quit();
        drop(viewer);
        let mut viewer = directory.viewer();
        assert_eq!(crashed(&viewer), [true, false]);
        viewer.start(Path::new(A));
        viewer.quit();
        drop(viewer);

        let mut viewer = directory.viewer();
        assert_eq!(crashed(&viewer), [true, false]);
        viewer.start(Path::new(A));
        viewer.finish(Path::new(A));
        drop(viewer);
        assert_eq!(crashed(&directory.viewer()), [false, false]);
    }

    #[test]
    fn closing_the_tab_or_the_viewer_is_no_crash() {
        let directory = Scratch::new("closed");
        let mut viewer = directory.viewer();
        viewer.start(Path::new(A));
        viewer.close(Path::new(A));
        viewer.start(Path::new(B));
        viewer.quit();
        drop(viewer);
        let mut viewer = directory.viewer();
        assert_eq!(crashed(&viewer), [false, false]);

        // Closing the tab of one that crashed a viewer forgets about it too.
        viewer.start(Path::new(A));
        drop(viewer);
        directory.viewer().close(Path::new(A));
        assert_eq!(crashed(&directory.viewer()), [false, false]);
    }

    #[test]
    fn a_document_another_viewer_is_reading_is_not_blamed() {
        let directory = Scratch::new("two");
        let mut first = directory.viewer();
        first.start(Path::new(A));

        let mut second = directory.viewer();
        assert_eq!(crashed(&second), [false, false]);
        second.start(Path::new(A));
        second.start(Path::new(B));
        // Reading it to the end or closing properly says nothing of what the
        // first is reading, though it be the same document.
        second.finish(Path::new(A));
        second.quit();
        drop(second);
        assert_eq!(crashed(&directory.viewer()), [false, false]);
        drop(first);
        assert_eq!(crashed(&directory.viewer()), [true, false]);
    }

    #[test]
    fn a_crash_is_told_of_though_another_viewer_runs() {
        let directory = Scratch::new("beside");
        let mut first = directory.viewer();
        let mut second = directory.viewer();
        first.start(Path::new(A));
        second.start(Path::new(B));
        drop(first);
        let first = directory.viewer();
        assert_eq!(crashed(&first), [true, false]);

        // The notes of every viewer that is gone end up with the next, once.
        drop(first);
        drop(second);
        let mut first = directory.viewer();
        assert_eq!(crashed(&first), [true, true]);
        assert_eq!(crashed(&directory.viewer()), [false, false]);
        first.close(Path::new(A));
        first.close(Path::new(B));
        drop(first);
        assert_eq!(crashed(&directory.viewer()), [false, false]);
    }

    #[cfg(unix)]
    #[test]
    fn notes_hold_any_path_and_lines_cut_short_are_passed_over() {
        use std::ffi::OsStr;
        use std::io::Write;
        use std::os::unix::ffi::OsStrExt;

        let directory = Scratch::new("lines");
        let raw = Path::new(OsStr::from_bytes(b"/docs/caf\xe9\n.pdf"));
        directory.viewer().start(raw);
        let mut file = std::fs::File::options().append(true).open(directory.file()).unwrap();
        file.write_all(b"\0\0{\"started\":\n{\"started\":\"/docs/a.pdf\"}\n{\"clea").unwrap();
        drop(file);
        let viewer = directory.viewer();
        assert!(viewer.crashed_on(raw));
        assert_eq!(crashed(&viewer), [true, false]);
    }
}
