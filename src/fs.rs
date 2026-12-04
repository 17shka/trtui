//! Catalog files.
//!
//! On desktop the catalog is read from and written to the disk. In the browser
//! there is no directory to write to: files picked in the dialog live in an
//! in-memory store for the session, and a save hands the text to the browser.
//! Both sides expose the same functions, so the catalog code is shared.

use std::io;
use std::path::{Path, PathBuf};

/// Reads a text file.
pub fn read_to_string(path: &Path) -> io::Result<String> {
    imp::read_to_string(path)
}

/// Writes a text file, creating it if needed.
pub fn write(path: &Path, text: &str) -> io::Result<()> {
    imp::write(path, text)
}

/// Entries of a directory: files and subdirectories, unsorted.
pub fn read_dir(path: &Path) -> io::Result<Vec<PathBuf>> {
    imp::read_dir(path)
}

/// Creates a directory and its parents.
pub fn create_dir_all(path: &Path) -> io::Result<()> {
    imp::create_dir_all(path)
}

/// Removes a file.
pub fn remove_file(path: &Path) -> io::Result<()> {
    imp::remove_file(path)
}

/// Whether the path is an existing directory.
pub fn is_dir(path: &Path) -> bool {
    imp::is_dir(path)
}

/// Whether the path is an existing file.
pub fn is_file(path: &Path) -> bool {
    imp::is_file(path)
}

#[cfg(not(target_arch = "wasm32"))]
mod imp {
    use super::*;

    pub fn read_to_string(path: &Path) -> io::Result<String> {
        std::fs::read_to_string(path)
    }

    pub fn write(path: &Path, text: &str) -> io::Result<()> {
        std::fs::write(path, text)
    }

    pub fn read_dir(path: &Path) -> io::Result<Vec<PathBuf>> {
        Ok(std::fs::read_dir(path)?
            .filter_map(|entry| entry.ok().map(|entry| entry.path()))
            .collect())
    }

    pub fn create_dir_all(path: &Path) -> io::Result<()> {
        std::fs::create_dir_all(path)
    }

    pub fn remove_file(path: &Path) -> io::Result<()> {
        std::fs::remove_file(path)
    }

    pub fn is_dir(path: &Path) -> bool {
        path.is_dir()
    }

    pub fn is_file(path: &Path) -> bool {
        path.is_file()
    }
}

#[cfg(target_arch = "wasm32")]
mod imp {
    use std::cell::RefCell;
    use std::collections::{BTreeMap, BTreeSet};

    use super::*;

    thread_local! {
        /// Text of every file picked or saved in this session.
        static FILES: RefCell<BTreeMap<PathBuf, String>> = const { RefCell::new(BTreeMap::new()) };
        /// Directories: known explicitly or implied by a file path.
        static DIRS: RefCell<BTreeSet<PathBuf>> = const { RefCell::new(BTreeSet::new()) };
    }

    fn not_found(path: &Path) -> io::Error {
        io::Error::new(
            io::ErrorKind::NotFound,
            format!("{}: no such file", path.display()),
        )
    }

    /// Registers every parent of the path as a directory.
    fn remember_parents(path: &Path) {
        let mut parent = path.parent();
        while let Some(dir) = parent {
            if dir.as_os_str().is_empty() {
                break;
            }
            DIRS.with_borrow_mut(|dirs| dirs.insert(dir.to_path_buf()));
            parent = dir.parent();
        }
    }

    pub fn read_to_string(path: &Path) -> io::Result<String> {
        FILES.with_borrow(|files| files.get(path).cloned().ok_or_else(|| not_found(path)))
    }

    pub fn write(path: &Path, text: &str) -> io::Result<()> {
        remember_parents(path);
        FILES.with_borrow_mut(|files| files.insert(path.to_path_buf(), text.to_string()));
        Ok(())
    }

    pub fn read_dir(path: &Path) -> io::Result<Vec<PathBuf>> {
        let files: Vec<PathBuf> = FILES.with_borrow(|files| {
            files
                .keys()
                .filter(|file| file.parent() == Some(path))
                .cloned()
                .collect()
        });
        let dirs: Vec<PathBuf> = DIRS.with_borrow(|dirs| {
            dirs.iter()
                .filter(|dir| dir.parent() == Some(path))
                .cloned()
                .collect()
        });
        if files.is_empty() && dirs.is_empty() && dirs_of(path).is_none() {
            return Err(not_found(path));
        }
        Ok(files.into_iter().chain(dirs).collect())
    }

    pub fn create_dir_all(path: &Path) -> io::Result<()> {
        DIRS.with_borrow_mut(|dirs| dirs.insert(path.to_path_buf()));
        remember_parents(path);
        Ok(())
    }

    pub fn remove_file(path: &Path) -> io::Result<()> {
        match FILES.with_borrow_mut(|files| files.remove(path)) {
            Some(_) => Ok(()),
            None => Err(not_found(path)),
        }
    }

    pub fn is_dir(path: &Path) -> bool {
        dirs_of(path).is_some()
    }

    pub fn is_file(path: &Path) -> bool {
        FILES.with_borrow(|files| files.contains_key(path))
    }

    /// Path of the directory registered for this path.
    fn dirs_of(path: &Path) -> Option<PathBuf> {
        DIRS.with_borrow(|dirs| dirs.get(path).cloned())
    }
}
