#![cfg(unix)]

//! The program itself handing its documents to a viewer already running, which
//! the test stands in for, so no window opens.

use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::net::UnixListener;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

#[test]
fn a_document_whose_name_is_not_utf8_reaches_the_running_viewer() {
    // Kept short, as the path of a socket may only be about a hundred bytes.
    let scratch = std::env::temp_dir().join(format!("melkkipdf-{}", std::process::id()));
    let directory = scratch.join("melkkipdf");
    let _ = fs::remove_dir_all(&scratch);
    fs::create_dir_all(&directory).unwrap();
    let lock = File::create(directory.join("instance.lock")).unwrap();
    lock.lock().unwrap();
    let socket = UnixListener::bind(directory.join("instance.sock")).unwrap();
    socket.set_nonblocking(true).unwrap();

    let name = OsStr::from_bytes(b"/docs/caf\xe9.pdf");
    let mut program = Command::new(env!("CARGO_BIN_EXE_melkkipdf"))
        .arg(name)
        // Where the lock and socket are looked for on macOS and on Linux, and
        // a home of its own in case it opens a window after all.
        .env("TMPDIR", &scratch)
        .env("XDG_RUNTIME_DIR", &scratch)
        .env("HOME", &scratch)
        .env_remove("XDG_STATE_HOME")
        .env_remove("FLATPAK_ID")
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let started = Instant::now();
    let stream = loop {
        match socket.accept() {
            Ok((stream, _)) => break Some(stream),
            Err(_) if started.elapsed() > Duration::from_secs(30) => break None,
            Err(_) if program.try_wait().unwrap().is_some() => break None,
            Err(_) => thread::sleep(Duration::from_millis(10)),
        }
    };
    let request = stream.map(|mut stream| {
        stream.set_nonblocking(false).unwrap();
        let mut request = Vec::new();
        stream.read_to_end(&mut request).unwrap();
        // It exits only once told that the document was taken.
        assert!(program.try_wait().unwrap().is_none());
        stream.write_all(&[1]).unwrap();
        request
    });
    if request.is_none() {
        let _ = program.kill();
    }
    let status = program.wait().unwrap();
    let _ = fs::remove_dir_all(&scratch);

    assert_eq!(request.as_deref(), Some(b"\0/docs/caf\xe9.pdf\0".as_slice()));
    assert!(status.success(), "the program ended with {status}");
}
