//! A helper program held still between its check and its start.
//!
//! Lock it checks each shipped program's SHA-256 before it starts it. The
//! install folder belongs to the Windows user, so without care the file
//! could be swapped between the check and the start. Here the file is
//! opened once with only read sharing: while the handle is held, nothing
//! can write, rename or delete it (or rename its folder). It is hashed
//! through that same handle and held until the program has started
//! (audit LW-13).

use std::{
    fs::File,
    io::{self, Read},
    path::{Path, PathBuf},
};

use sha2::{Digest, Sha256};

/// An open, checked program file. Drop it once the program has started.
#[derive(Debug)]
pub struct PinnedProgram {
    path: PathBuf,
    sha256: String,
    _file: File,
}

impl PinnedProgram {
    /// Opens `path` so it can no longer change, and hashes it.
    pub fn open(path: &Path) -> io::Result<Self> {
        let mut file = open_still(path)?;
        let mut hasher = Sha256::new();
        let mut buf = vec![0u8; 1 << 20];
        loop {
            let n = file.read(&mut buf)?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
        }
        let sha256 = hasher.finalize().iter().map(|b| format!("{b:02x}")).collect();
        Ok(Self { path: path.to_owned(), sha256, _file: file })
    }

    /// Opens `path` and keeps it only if its SHA-256 is `expected`.
    pub fn checked(path: &Path, expected: &str) -> io::Result<Option<Self>> {
        let pinned = Self::open(path)?;
        Ok((pinned.sha256 == expected).then_some(pinned))
    }

    /// The program's SHA-256, as lowercase hex.
    pub fn sha256(&self) -> &str {
        &self.sha256
    }

    /// Where the program is.
    pub fn path(&self) -> &Path {
        &self.path
    }
}

#[cfg(windows)]
fn open_still(path: &Path) -> io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    // FILE_SHARE_READ only: no writing, renaming or deleting while held.
    const FILE_SHARE_READ: u32 = 0x0000_0001;
    std::fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_READ).open(path)
}

#[cfg(not(windows))]
fn open_still(path: &Path) -> io::Result<File> {
    File::open(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_and_checks() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("p.exe");
        std::fs::write(&path, b"abc").unwrap();
        let sha = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert_eq!(PinnedProgram::open(&path).unwrap().sha256(), sha);
        assert!(PinnedProgram::checked(&path, sha).unwrap().is_some());
        assert!(PinnedProgram::checked(&path, "00").unwrap().is_none());
    }

    #[cfg(windows)]
    #[test]
    fn cannot_be_swapped_while_held() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("p.exe");
        std::fs::write(&path, b"abc").unwrap();
        let held = PinnedProgram::open(&path).unwrap();
        assert!(std::fs::write(&path, b"evil").is_err());
        assert!(std::fs::rename(&path, dir.path().join("q.exe")).is_err());
        assert!(std::fs::remove_file(&path).is_err());
        drop(held);
        assert!(std::fs::write(&path, b"ok").is_ok());
    }
}
