use std::path::{Path, PathBuf};
use thiserror::Error;

#[derive(Error, Debug)]
pub enum PathError {
    #[error("Gagal melakukan canonicalize pada path {0}: {1}")]
    Canonicalize(PathBuf, std::io::Error),
}

#[derive(Debug, Clone)]
pub struct PathResolver {
    base_dir: PathBuf,
}

impl PathResolver {
    pub fn new<P: AsRef<Path>>(base: P) -> Result<Self, PathError> {
        let raw = base.as_ref();
        let canonical =
            dunce::canonicalize(raw).map_err(|e| PathError::Canonicalize(raw.to_path_buf(), e))?;
        Ok(Self {
            base_dir: canonical,
        })
    }

    pub fn base_dir(&self) -> &Path {
        &self.base_dir
    }

    /// Format path dengan backslash (\) untuk perintah native Windows
    pub fn native_path<P: AsRef<Path>>(&self, relative: P) -> String {
        let full = self.base_dir.join(relative);
        dunce::canonicalize(&full)
            .unwrap_or(full)
            .to_string_lossy()
            .replace('/', "\\")
    }

    /// Format path dengan forward slash (/) untuk config Apache/Nginx/PHP
    pub fn unix_path<P: AsRef<Path>>(&self, relative: P) -> String {
        let full = self.base_dir.join(relative);
        dunce::canonicalize(&full)
            .unwrap_or(full)
            .to_string_lossy()
            .replace('\\', "/")
    }
}
