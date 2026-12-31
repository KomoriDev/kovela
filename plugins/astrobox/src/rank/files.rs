//! libc close() on wasm32-wasip2 imports TCP/UDP destructors even for regular
//! files. AstroBox V5 links Preview 2 filesystem but rejects Preview 2 sockets.
use std::path::Path;
use wasip2::filesystem::{
    preopens,
    types::{Descriptor, DescriptorFlags, DescriptorType, ErrorCode, OpenFlags, PathFlags},
};

fn directory(root: &Path) -> Result<Descriptor, ErrorCode> {
    preopens::get_directories().into_iter()
        .find_map(|(dir, path)| (root == Path::new(&path)).then_some(dir))
        .ok_or(ErrorCode::NoEntry)
}

pub(super) fn read(root: &Path, name: &str) -> Result<Option<Vec<u8>>, ErrorCode> {
    let dir = directory(root)?;
    let file = match dir.open_at(PathFlags::empty(), name, OpenFlags::empty(), DescriptorFlags::READ) {
        Err(ErrorCode::NoEntry) => return Ok(None),
        other => other?,
    };
    let stat = file.stat()?;
    if stat.type_ != DescriptorType::RegularFile { return Err(ErrorCode::Invalid); }
    let (mut data, _) = file.read(stat.size, 0)?;
    while (data.len() as u64) < stat.size {
        let offset = data.len() as u64;
        let (next, _) = file.read(stat.size - offset, offset)?;
        if next.is_empty() { return Err(ErrorCode::Io); }
        data.extend_from_slice(&next);
    }
    Ok(Some(data))
}

pub(super) fn write(root: &Path, name: &str, data: &[u8]) -> Result<(), ErrorCode> {
    let dir = directory(root)?;
    let temp = format!("{name}.tmp");
    match dir.unlink_file_at(&temp) {
        Err(ErrorCode::NoEntry) | Ok(()) => {}
        Err(error) => return Err(error),
    }
    let commit = || {
        let file = dir.open_at(PathFlags::empty(), &temp, OpenFlags::CREATE | OpenFlags::EXCLUSIVE, DescriptorFlags::WRITE)?;
        let mut offset = 0;
        while offset < data.len() {
            let written = file.write(&data[offset..], offset as u64)?;
            if written == 0 { return Err(ErrorCode::Io); }
            offset += written as usize;
        }
        file.sync_data()?;
        drop(file);
        dir.rename_at(&temp, &dir, name)
    };
    let result = commit();
    if result.is_err() { let _ = dir.unlink_file_at(&temp); }
    result
}
