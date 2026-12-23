//! Folders for tests under the system's temporary one, each gone once the test that asked for it is
//! over, whether it passed or failed. Shared by the unit tests and the test files of every crate
//! (`#[path]`).

use std::cell::RefCell;
use std::io::ErrorKind;
use std::path::PathBuf;
use std::time::Duration;

/// The folders the tests of this thread asked for. Every test runs in a thread of its own, which
/// drops this after all the test itself held (a database still open, a program still running), also
/// when it panicked.
struct Folders(RefCell<Vec<PathBuf>>);

thread_local! {
    static FOLDERS: Folders = const { Folders(RefCell::new(Vec::new())) };
}

impl Drop for Folders {
    fn drop(&mut self) {
        for dir in self.0.take() {
            // A thread or a program the test stopped may write its last while the folder goes.
            for _ in 0..20 {
                match std::fs::remove_dir_all(&dir) {
                    Err(e) if e.kind() != ErrorKind::NotFound => std::thread::sleep(Duration::from_millis(50)),
                    _ => break,
                }
            }
        }
    }
}

/// The folder `slakio-<name>-<process>` for the test running, not made yet; nothing of an earlier
/// one is left in it.
pub fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("slakio-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    FOLDERS.with(|f| f.0.borrow_mut().push(dir.clone()));
    dir
}
