//! Keeps to one running viewer, so documents opened while it runs become tabs
//! in its window rather than windows of their own.
//!
//! The first instance takes a lock and listens on a Unix socket beside it. A
//! later one finds the lock taken, sends its documents over the socket and
//! exits once told that they were taken. One that is not told, as when the
//! first is just shutting down, tries the lock again. The lock, rather than
//! the socket, decides which instance is first, because a socket file outlives
//! an instance that crashed but its lock does not.
//!
//! Version 0.14.1 and older ones may be at either end after an update. As the
//! first they take the documents without a word, and as a later one they leave
//! without waiting for one.

use std::ffi::OsStr;
use std::fs::{self, File, TryLockError};
use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::thread;
use std::time::{Duration, Instant};

const LOCK_NAME: &str = "instance.lock";
const SOCKET_NAME: &str = "instance.sock";
/// How long a later instance keeps trying to hand its documents to the first
/// before opening a window of its own, and how long the lock may stay taken
/// after the first has let go of them unanswered before it counts as having
/// taken them. The first binds its socket right after taking the lock, and
/// lets go of both soon after its window closes, so this only runs out when
/// that instance is stuck or of an older version.
const CLAIM_TIMEOUT: Duration = Duration::from_secs(2);
const CLAIM_RETRY: Duration = Duration::from_millis(50);
/// How long a later instance waits to be told that its documents were taken.
/// The first only answers from its event loop, which may not have started yet
/// while it opens its window. The reader sees nothing until this has run out,
/// so it is no longer than a slow start takes.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(5);
/// What the first instance answers with. Any byte would do, as the lock says
/// what it means to close the connection without one.
const TAKEN: u8 = 1;
/// What a request starts with when its sender waits for an answer. It reads as
/// the end of an empty path, which every version passes over, so an older first
/// instance takes the request all the same.
const WAITS: u8 = 0;
/// How long the first instance waits for a later one to finish sending, so one
/// that stalls cannot hold up the ones after it.
const READ_TIMEOUT: Duration = Duration::from_secs(2);

/// What this instance should do, now that it knows whether another runs.
pub enum Claim {
    /// No other instance runs, so this one opens the window and takes the
    /// documents later instances are asked to open.
    First(Listener),
    /// The documents went to the instance already running, which leaves
    /// nothing for this one to do.
    Forwarded,
    /// Another instance runs but could not be handed the documents, so this one
    /// opens a window of its own beside it, and leaves it the tabs to reopen.
    Beside,
    /// Whether another instance runs could not be told, so this one opens a
    /// window as if there were none.
    Alone,
}

/// The first instance's socket, and the lock that keeps it the first.
pub struct Listener {
    lock: File,
    socket: UnixListener,
}

/// Documents a later instance sent, which waits to be told they were taken.
pub struct Request {
    paths: Vec<PathBuf>,
    /// Whether the instance that sent them waits for an answer.
    waits: bool,
    stream: UnixStream,
}

impl Request {
    /// Tells the instance that sent the documents that they are taken, which
    /// has it exit, and gives them to `open`. A request dropped instead has it
    /// open them itself.
    ///
    /// One that has given up waiting opens them itself, and they are left to
    /// it. It is told first since that is how it is found to be gone.
    pub fn take(mut self, open: impl FnOnce(Vec<PathBuf>)) {
        let told = self.stream.write_all(&[TAKEN]);
        if self.waits && told.is_err() {
            log!("Left the documents another instance sent to it, as it gave up waiting.");
            return;
        }
        open(self.paths);
    }
}

impl Listener {
    /// Sends each later instance's documents to `requests` from a thread of
    /// its own, calling `wake` after each so the event loop takes them in.
    /// The lock goes with the thread, which lives as long as the app does.
    pub fn serve(self, requests: Sender<Request>, wake: impl Fn() + Send + 'static) {
        let Self { lock, socket } = self;
        thread::spawn(move || {
            let _lock = lock;
            for stream in socket.incoming() {
                let request = match stream.and_then(read_request) {
                    Ok(request) => request,
                    Err(err) => {
                        log!("Failed to take the documents another instance sent: {err}.");
                        continue;
                    }
                };
                if requests.send(request).is_err() {
                    return;
                }
                wake();
            }
        });
    }
}

/// Becomes the first instance, or hands `paths` to the one already running.
pub fn claim(paths: &[PathBuf]) -> Claim {
    let Some(directory) = directory() else {
        return Claim::Alone;
    };
    // LaunchServices never starts a second copy of a running bundle, and it
    // hands a bundle its documents by Apple Event once running rather than on
    // the command line. A bundle that finds the lock taken was started for
    // documents it has yet to receive, by a copy run outside the bundle, and
    // forwarding now would lose them.
    let may_forward = !cfg!(target_os = "macos") || !launched_from_bundle();
    claim_in(&directory, paths, may_forward)
}

fn claim_in(directory: &Path, paths: &[PathBuf], may_forward: bool) -> Claim {
    match try_claim(directory, paths, may_forward) {
        Ok(claim) => claim,
        Err(err) => {
            log!("Failed to tell whether another instance runs, so opening a window: {err}.");
            Claim::Alone
        }
    }
}

fn try_claim(directory: &Path, paths: &[PathBuf], may_forward: bool) -> io::Result<Claim> {
    fs::create_dir_all(directory)?;
    // The lock file is never removed: an instance could otherwise lock a file
    // that has just been unlinked while another creates a fresh one.
    let lock =
        File::options().write(true).create(true).truncate(false).open(directory.join(LOCK_NAME))?;
    let socket = directory.join(SOCKET_NAME);
    let mut started = Instant::now();
    let mut failure = None;
    let mut unanswered = false;
    loop {
        match lock.try_lock() {
            Ok(()) => break,
            Err(TryLockError::WouldBlock) if may_forward => {}
            Err(TryLockError::WouldBlock) => return Ok(Claim::Beside),
            Err(TryLockError::Error(err)) => return Err(err),
        }
        // Decided only now that the lock is still taken, since the other
        // instance may have taken its time to exit.
        if started.elapsed() >= CLAIM_TIMEOUT {
            if unanswered {
                return Ok(Claim::Forwarded);
            }
            if let Some(err) = failure {
                log!("Failed to reach the other instance, so opening a window beside it: {err}.");
                return Ok(Claim::Beside);
            }
        }
        // Never sent again once let go of unanswered, as an older version has
        // opened them by then.
        if !unanswered {
            match forward(&socket, paths) {
                Ok(Answer::Taken) => return Ok(Claim::Forwarded),
                Ok(Answer::None) => {
                    unanswered = true;
                    started = Instant::now();
                }
                Err(err) => failure = Some(err),
            }
        }
        thread::sleep(CLAIM_RETRY);
    }

    // A socket left behind by an instance that crashed would stop the bind, and
    // holding the lock means no live instance is using it.
    match fs::remove_file(&socket) {
        Err(err) if err.kind() != io::ErrorKind::NotFound => return Err(err),
        _ => {}
    }
    let socket = UnixListener::bind(&socket)?;
    Ok(Claim::First(Listener { lock, socket }))
}

/// Where the lock and socket live: the user's runtime directory on Linux, or
/// the part of it a flatpak shares between its instances when sandboxed, and
/// the per-user temporary directory on macOS, which has no runtime directory.
fn directory() -> Option<PathBuf> {
    if cfg!(target_os = "macos") {
        return Some(std::env::temp_dir().join("melkkipdf"));
    }
    let runtime = dirs::runtime_dir()?;
    Some(match std::env::var_os("FLATPAK_ID") {
        Some(id) => runtime.join("app").join(id),
        None => runtime.join("melkkipdf"),
    })
}

fn launched_from_bundle() -> bool {
    std::env::current_exe()
        .is_ok_and(|exe| exe.parent().is_some_and(|dir| dir.ends_with("Contents/MacOS")))
}

/// How the first instance dealt with documents it has been sent in full.
enum Answer {
    Taken,
    /// It closed the connection without a word. It is either exiting or of an
    /// older version, which does so once it has them.
    None,
}

/// Sends `paths` to the first instance and waits for it to take them. They are
/// made absolute first, because that instance resolves relative paths against
/// its own working directory.
fn forward(socket: &Path, paths: &[PathBuf]) -> io::Result<Answer> {
    let mut stream = UnixStream::connect(socket)?;
    let mut request = vec![WAITS];
    for path in paths {
        let path = std::path::absolute(path).unwrap_or_else(|_| path.clone());
        request.extend_from_slice(path.as_os_str().as_bytes());
        request.push(0);
    }
    stream.write_all(&request)?;
    stream.shutdown(Shutdown::Write)?;
    // macOS refuses a timeout on a socket whose peer has already closed, but
    // then reading cannot block either.
    let _ = stream.set_read_timeout(Some(ANSWER_TIMEOUT));
    match stream.read_exact(&mut [0]) {
        Ok(()) => Ok(Answer::Taken),
        Err(err) if err.kind() == io::ErrorKind::UnexpectedEof => Ok(Answer::None),
        Err(err) => Err(err),
    }
}

/// The paths a later instance sent, each ended by a NUL, which no path can
/// contain.
fn read_request(mut stream: UnixStream) -> io::Result<Request> {
    // Refused at times, as in [`forward`].
    let _ = stream.set_read_timeout(Some(READ_TIMEOUT));
    let mut request = Vec::new();
    stream.read_to_end(&mut request)?;
    let waits = request.first() == Some(&WAITS);
    let paths = request
        .split(|&byte| byte == 0)
        .filter(|path| !path.is_empty())
        .map(|path| PathBuf::from(OsStr::from_bytes(path)))
        .collect();
    Ok(Request { paths, waits, stream })
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;
    use std::io::{Read, Write};
    use std::net::Shutdown;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::net::UnixStream;
    use std::path::PathBuf;
    use std::sync::mpsc::{self, Receiver};
    use std::thread;
    use std::time::Duration;

    use super::{Claim, SOCKET_NAME, claim_in};

    /// A fresh, empty directory for one test's lock and socket, removed again
    /// when the test is done with it.
    struct Scratch(PathBuf);

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn scratch(name: &str) -> Scratch {
        let directory =
            std::env::temp_dir().join(format!("melkkipdf-instance-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        Scratch(directory)
    }

    fn first(claim: Claim) -> super::Listener {
        match claim {
            Claim::First(listener) => listener,
            Claim::Forwarded => panic!("expected the first instance, but it forwarded"),
            Claim::Beside => panic!("expected the first instance, but it ran beside another"),
            Claim::Alone => panic!("expected the first instance, but it ran alone"),
        }
    }

    /// Serves `listener`, taking each request as the app does, and returns
    /// where the documents it was asked to open arrive.
    fn serve(listener: super::Listener) -> Receiver<Vec<PathBuf>> {
        let (requests, received) = mpsc::channel::<super::Request>();
        let (opened, documents) = mpsc::channel();
        listener.serve(requests, || {});
        thread::spawn(move || {
            for request in received {
                request.take(|paths| opened.send(paths).unwrap());
            }
        });
        documents
    }

    #[test]
    fn a_later_instance_hands_its_documents_to_the_first() {
        let directory = scratch("forward");
        let received = serve(first(claim_in(&directory.0, &[], true)));

        // The first name is not valid UTF-8, as one from an old archive.
        let name = PathBuf::from(OsStr::from_bytes(b"/docs/caf\xe9.pdf"));
        let paths = [name.clone(), "b.pdf".into()];
        assert!(matches!(claim_in(&directory.0, &paths, true), Claim::Forwarded));

        let relative = std::env::current_dir().unwrap().join("b.pdf");
        let expected = vec![name, relative];
        assert_eq!(received.recv_timeout(Duration::from_secs(5)).unwrap(), expected);
    }

    #[test]
    fn a_later_instance_without_documents_still_reaches_the_first() {
        let directory = scratch("empty");
        let received = serve(first(claim_in(&directory.0, &[], true)));

        assert!(matches!(claim_in(&directory.0, &[], true), Claim::Forwarded));
        assert_eq!(received.recv_timeout(Duration::from_secs(5)).unwrap(), Vec::<PathBuf>::new());
    }

    #[test]
    fn documents_the_first_never_took_make_the_later_instance_first() {
        let directory = scratch("exiting");
        let listener = first(claim_in(&directory.0, &[], true));
        let (requests, received) = mpsc::channel();
        listener.serve(requests, || {});

        thread::scope(|scope| {
            let paths = ["/docs/a.pdf".into()];
            let directory = &directory.0;
            let later = scope.spawn(move || first(claim_in(directory, &paths, true)));
            // The first has its window closed with the request still waiting.
            let request = received.recv_timeout(Duration::from_secs(5)).unwrap();
            drop(received);
            drop(request);
            // Its exit lets go of the lock. Here it is held by a thread, which
            // ends once it has another request and nobody to give it to.
            drop(UnixStream::connect(directory.join(SOCKET_NAME)).unwrap());
            later.join().unwrap();
        });
    }

    #[test]
    fn documents_an_older_version_took_without_a_word_are_sent_once() {
        let directory = scratch("older");
        let super::Listener { lock: _lock, socket } = first(claim_in(&directory.0, &[], true));
        let (opened, received) = mpsc::channel();
        // Reads each request to its end and closes the connection, as 0.14.1.
        thread::spawn(move || {
            for stream in socket.incoming() {
                let mut request = Vec::new();
                stream.unwrap().read_to_end(&mut request).unwrap();
                if opened.send(request).is_err() {
                    return;
                }
            }
        });

        let paths = ["/docs/a.pdf".into()];
        assert!(matches!(claim_in(&directory.0, &paths, true), Claim::Forwarded));
        let requests: Vec<_> = received.try_iter().collect();
        assert_eq!(requests, [b"\0/docs/a.pdf\0"]);
    }

    #[test]
    fn documents_whose_sender_gave_up_waiting_are_left_to_it() {
        let directory = scratch("gave-up");
        let listener = first(claim_in(&directory.0, &[], true));
        let (requests, received) = mpsc::channel();
        listener.serve(requests, || {});
        let sent = |request: &[u8]| {
            let mut stream = UnixStream::connect(directory.0.join(SOCKET_NAME)).unwrap();
            stream.write_all(request).unwrap();
            stream.shutdown(Shutdown::Write).unwrap();
            drop(stream);
            let mut opened = Vec::new();
            let request = received.recv_timeout(Duration::from_secs(5)).unwrap();
            request.take(|paths| opened = paths);
            opened
        };

        assert_eq!(sent(b"\0/docs/a.pdf\0"), Vec::<PathBuf>::new());
        // An older version never waits, and counts on them being opened.
        assert_eq!(sent(b"/docs/b.pdf\0"), [PathBuf::from("/docs/b.pdf")]);
    }

    #[test]
    fn a_later_instance_that_may_not_forward_runs_beside_the_first() {
        let directory = scratch("beside");
        let _listener = first(claim_in(&directory.0, &[], true));
        assert!(matches!(claim_in(&directory.0, &[], false), Claim::Beside));
    }

    #[test]
    fn a_socket_left_by_a_crashed_instance_is_replaced() {
        let directory = scratch("stale");
        std::fs::write(directory.0.join(SOCKET_NAME), "").unwrap();
        first(claim_in(&directory.0, &[], true));
    }

    #[test]
    fn the_next_instance_is_first_once_the_first_has_gone() {
        let directory = scratch("gone");
        drop(first(claim_in(&directory.0, &[], true)));
        first(claim_in(&directory.0, &[], true));
    }
}
