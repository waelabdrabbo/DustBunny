//! Keeps one app per data folder: a second launch hands its command line to
//! the first and leaves.

use super::{Event, Services};
use serde::{Deserialize, Serialize};
use std::fs::{File, TryLockError};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

const LOCK_FILE: &str = "instance.lock";
const ADDRESS_FILE: &str = "instance.json";
const TIMEOUT: Duration = Duration::from_secs(2);
const LONGEST: u64 = 64 * 1024;

/// Where the running app listens, and the word that shows a caller can read
/// this person's files.
#[derive(Serialize, Deserialize)]
struct Address {
    port: u16,
    token: String,
}

#[derive(Serialize, Deserialize)]
struct Message {
    token: String,
    args: Vec<String>,
    cwd: PathBuf,
}

/// Holds this folder's lock while the app runs.
pub struct Instance {
    root: PathBuf,
    _lock: File,
}

pub enum Claim {
    First(Instance),
    /// Another app has this folder and took the command line.
    Forwarded,
}

pub fn claim(root: &Path, args: Vec<String>) -> std::io::Result<Claim> {
    let lock = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(root.join(LOCK_FILE))?;
    match lock.try_lock() {
        Ok(()) => Ok(Claim::First(Instance {
            root: root.to_owned(),
            _lock: lock,
        })),
        Err(TryLockError::WouldBlock) => forward(root, args).map(|()| Claim::Forwarded),
        Err(TryLockError::Error(err)) => Err(err),
    }
}

fn forward(root: &Path, args: Vec<String>) -> std::io::Result<()> {
    let address: Address = serde_json::from_slice(&std::fs::read(root.join(ADDRESS_FILE))?)?;
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, address.port))?;
    stream.set_write_timeout(Some(TIMEOUT))?;
    let message = Message {
        token: address.token,
        args,
        cwd: std::env::current_dir().unwrap_or_default(),
    };
    writeln!(stream, "{}", serde_json::to_string(&message)?)
}

impl Instance {
    /// Listens for later launches for as long as the app runs.
    pub fn listen(self, app: Services) -> std::io::Result<()> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let address = Address {
            port: listener.local_addr()?.port(),
            token: uuid::Uuid::new_v4().to_string(),
        };
        write_private(
            &self.root.join(ADDRESS_FILE),
            &serde_json::to_vec(&address)?,
        )?;
        std::thread::Builder::new()
            .name("dustbunny-launches".to_owned())
            .spawn(move || {
                let _held = self;
                for stream in listener.incoming().flatten() {
                    if let Some(message) = read(stream, &address.token) {
                        app.emit(Event::Launched {
                            args: message.args,
                            cwd: message.cwd,
                        });
                    }
                }
            })?;
        Ok(())
    }
}

fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let _ = std::fs::remove_file(path);
    let mut options = File::options();
    options.create_new(true).write(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)?.write_all(bytes)
}

fn read(stream: TcpStream, token: &str) -> Option<Message> {
    stream.set_read_timeout(Some(TIMEOUT)).ok()?;
    let mut line = String::new();
    BufReader::new(stream.take(LONGEST))
        .read_line(&mut line)
        .ok()?;
    let message: Message = serde_json::from_str(&line).ok()?;
    (message.token == token).then_some(message)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_launch_hands_over_its_command_line() {
        let root = tempfile::tempdir().unwrap();
        let args = || vec!["--path".to_owned(), "Photos".to_owned()];
        let Claim::First(first) = claim(root.path(), Vec::new()).unwrap() else {
            panic!("the folder was free");
        };
        let store = dustbunny_core::store::SnapshotStore::open(Some(root.path().into())).unwrap();
        let (sender, mut events) = futures_channel::mpsc::unbounded();
        let services = Services::new(super::super::state::AppState::from_store(store), sender);
        first.listen(services).unwrap();
        assert!(matches!(
            claim(root.path(), args()).unwrap(),
            Claim::Forwarded
        ));
        for _ in 0..200 {
            if let Ok(event) = events.try_recv() {
                let Event::Launched { args: sent, cwd } = event else {
                    panic!("an unexpected event");
                };
                assert_eq!(sent, args());
                assert_eq!(cwd, std::env::current_dir().unwrap());
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("the first launch heard nothing");
    }

    #[test]
    fn a_caller_without_the_word_is_ignored() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let mut caller = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        writeln!(caller, r#"{{"token":"guess","args":[],"cwd":"/"}}"#).unwrap();
        assert!(read(listener.accept().unwrap().0, "word").is_none());
    }
}
