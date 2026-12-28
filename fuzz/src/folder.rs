//! Device redirection with a folder shared: `RdpdrHandler::process` over a
//! file system device's requests (MS-RDPEFS 2.2.3, 3.2.5.2) and the
//! frontend's answers to what they ask of the folder, in any order
//! (docs/design/2026-12-28-a-folder-of-this-computers.md).
//!
//! The input is a sequence of messages, each prefixed by a little-endian
//! u16 length, as `rdpdr`'s are. A message of length 0 is the person's:
//! the folder taken back, or shared again under the next id. One that
//! begins with `0xFF` is the frontend's answer to a question it has: which
//! of them, whether it fails, then what is found, listed or read.
//!
//! What is held is what `protocol::drive` promises. Every request is
//! answered once: none twice, and none left once the folder is gone. A
//! question's number and a file's are never given twice. A path has names
//! Windows allows and nothing else. A list is asked of a folder that was
//! found, and a read of a file, within its size. Every file asked for is
//! closed once, found or not, at the latest with the folder, and an answer
//! that comes after that is nobody's.

use remo_core::protocol::drive::{DriveAsk, DriveEntry, DriveEvent, DriveFailure, MAX_DRIVE_READ};
use remo_core::protocol::rdpdr::RdpdrHandler;
use std::collections::BTreeMap;

/// What a file the server has asked for turned out to be.
enum File {
    Asked,
    Folder,
    Of(u64),
}

/// The most of a read answered whole: a longer one costs a run its time and
/// shows nothing more.
const READ_WHOLE: u32 = 0x1_0000;

/// The frontend's side: the questions it has and the files it holds.
#[derive(Default)]
struct Frontend {
    asks: Vec<(u32, u32, DriveAsk)>,
    files: BTreeMap<(u32, u32), File>,
    newest: BTreeMap<u32, (u32, u32)>,
}

impl Frontend {
    fn hear(&mut self, handler: &mut RdpdrHandler) {
        for (drive, event) in handler.take_drive_events() {
            // What the wasm does with each: its Debug never prints a name.
            log::trace!("{event:?}");
            match event {
                DriveEvent::Accepted | DriveEvent::Refused { .. } => {}
                DriveEvent::Closed { file } => {
                    let held = self.files.remove(&(drive, file));
                    assert!(held.is_some(), "a file closed that is not open");
                }
                DriveEvent::Ask { ask, what } => {
                    let newest = self.newest.entry(drive).or_default();
                    assert!(ask > newest.0, "a question's number given twice");
                    newest.0 = ask;
                    match &what {
                        DriveAsk::Find { file, path } => {
                            assert!(*file > newest.1, "a file's number given twice");
                            newest.1 = *file;
                            for name in path.names() {
                                assert!(!name.is_empty() && name != "." && name != "..");
                                assert!(!name.contains(['\\', '/', ':', '\0']));
                            }
                            self.files.insert((drive, *file), File::Asked);
                        }
                        DriveAsk::List { file } => {
                            let held = self.files.get(&(drive, *file));
                            assert!(matches!(held, Some(File::Folder)), "a list of no folder");
                        }
                        DriveAsk::Read {
                            file,
                            offset,
                            length,
                        } => {
                            let Some(File::Of(size)) = self.files.get(&(drive, *file)) else {
                                panic!("a read of no file");
                            };
                            assert!((1..=MAX_DRIVE_READ).contains(length));
                            assert!(offset
                                .checked_add((*length).into())
                                .is_some_and(|end| end <= *size));
                        }
                    }
                    self.asks.push((drive, ask, what));
                }
            }
        }
    }

    /// The answer `words` spell.
    fn answer(&mut self, handler: &mut RdpdrHandler, words: &[u8]) -> Vec<Vec<u8>> {
        let (&[which, how], words) = words.split_first_chunk::<2>().unwrap_or((&[0, 0], &[]));
        if self.asks.is_empty() {
            return Vec::new();
        }
        let (drive, ask, what) = self.asks.remove(usize::from(which) % self.asks.len());
        let entry = |words: &[u8]| DriveEntry {
            name: String::from_utf8_lossy(words.get(9..).unwrap_or(b"a")).into_owned(),
            folder: how & 1 != 0,
            size: words
                .first_chunk()
                .map_or(5, |s| u64::from_le_bytes(*s) >> (how >> 2)),
            modified: i64::from(how) << 36,
        };
        let failed = [
            DriveFailure::NotFound,
            DriveFailure::NoFolder,
            DriveFailure::Denied,
            DriveFailure::Changed,
        ];
        match what {
            _ if how & 2 != 0 => {
                handler.drive_failed(drive, ask, failed[usize::from(how >> 2) % 4])
            }
            DriveAsk::Find { file, .. } => {
                let entry = entry(words);
                if let Some(held) = self.files.get_mut(&(drive, file)) {
                    *held = if entry.folder {
                        File::Folder
                    } else {
                        File::Of(entry.size)
                    };
                }
                handler.drive_found(drive, ask, entry)
            }
            DriveAsk::List { .. } => {
                handler.drive_listed(drive, ask, words.chunks(12).map(entry).collect())
            }
            DriveAsk::Read { length, .. } => {
                let whole = length.min(READ_WHOLE) as usize - usize::from(how >> 7);
                handler.drive_read(drive, ask, &vec![how; whole])
            }
        }
    }
}

/// One input, one run of the target.
pub fn run(data: &[u8]) {
    crate::logging::all();
    let mut handler = RdpdrHandler::new();
    let mut id = 1u32;
    let mut shared = handler.share_drive(id, "work").is_some();
    let mut frontend = Frontend::default();
    // Requests not yet answered, but where the server started over, which
    // then waits for none of those before.
    let (mut owed, mut started_over) = (0u32, false);
    let mut rest = data;
    while let Some((len, tail)) = rest.split_first_chunk::<2>() {
        let (message, next) = tail.split_at(usize::from(u16::from_le_bytes(*len)).min(tail.len()));
        rest = next;
        let replies = match message {
            [] => {
                shared = !shared;
                if shared {
                    id += 1;
                    handler.share_drive(id, "work").expect("none is shared")
                } else {
                    handler.unshare_drive()
                }
            }
            [0xFF, words @ ..] => frontend.answer(&mut handler, words),
            _ => {
                owed += u32::from(message.len() >= 24 && message.starts_with(b"rDRI"));
                started_over |= message.starts_with(b"rDnI");
                handler.process(message)
            }
        };
        frontend.hear(&mut handler);
        settle(&replies, &mut owed);
        if !shared {
            assert!(frontend.files.is_empty(), "a file outlived its folder");
            assert!(owed == 0 || started_over, "a request never answered");
        }
    }
    settle(&handler.unshare_drive(), &mut owed);
    frontend.hear(&mut handler);
    assert!(frontend.files.is_empty(), "a file outlived its folder");
    assert!(owed == 0 || started_over, "a request never answered");
}

/// The completions among `replies` taken off what is owed.
fn settle(replies: &[Vec<u8>], owed: &mut u32) {
    for reply in replies {
        assert!(reply.len() <= MAX_DRIVE_READ as usize + 64);
        if reply.starts_with(b"rDCI") {
            *owed = owed.checked_sub(1).expect("a request answered twice");
        }
    }
}

#[cfg(test)]
mod tests {
    /// The seeds are whole runs of the target's own checks, which the gate
    /// has go through it as it has the tracked crashes.
    #[test]
    fn every_seed_holds() {
        let seeds = concat!(env!("CARGO_MANIFEST_DIR"), "/seeds/folder");
        let seeds: Vec<_> = std::fs::read_dir(seeds).unwrap().collect();
        assert_eq!(seeds.len(), 3);
        for seed in seeds {
            super::run(&std::fs::read(seed.unwrap().path()).unwrap());
        }
    }
}
