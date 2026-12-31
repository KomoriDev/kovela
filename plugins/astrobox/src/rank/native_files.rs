//! Native filesystem adapter for host-side tests.
use std::{fs, io::{self, ErrorKind, Write}, path::Path};

pub(super) fn read(root: &Path, name: &str) -> io::Result<Option<Vec<u8>>> {
    let path = root.join(name);
    match fs::symlink_metadata(&path) {
        Ok(meta) if meta.is_file() => fs::read(path).map(Some),
        Err(error) if error.kind() == ErrorKind::NotFound && root.is_dir() => Ok(None),
        _ => Err(ErrorKind::InvalidData.into()),
    }
}

pub(super) fn write(root: &Path, name: &str, data: &[u8]) -> io::Result<()> {
    let path = root.join(name);
    let temp = path.with_extension("json.tmp");
    let commit = || -> io::Result<()> {
        match fs::remove_file(&temp) {
            Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        let mut file = fs::File::create_new(&temp)?;
        file.write_all(data)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp, path)
    };
    let result = commit();
    if result.is_err() { let _ = fs::remove_file(temp); }
    result
}
