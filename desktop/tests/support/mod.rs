//! Outils communs des tests. Chaque fichier de `tests/` est compilé à part et n'en emploie qu'une
//! partie : le reste n'y est pas du code mort.
#![allow(dead_code)]

pub mod answers;
pub mod app;
pub mod busy_org;
pub mod computer;
pub mod fake_server;
pub mod following;
pub mod launches;

use std::{
    env, fs,
    path::{Path, PathBuf},
    process,
    sync::atomic::{AtomicU32, Ordering},
};

/// Un dossier à soi, effacé à la fin du test.
pub struct TemporaryFolder(PathBuf);

impl TemporaryFolder {
    pub fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = env::temp_dir().join(format!("easyactions-test-{}-{number}", process::id()));
        fs::create_dir_all(&path).expect("temporary folder");
        Self(path)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TemporaryFolder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
