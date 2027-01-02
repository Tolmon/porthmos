use porthmos_vfs::VfsPath;
#[cfg(any(windows, test))]
use porthmos_vfs::{Entry, FileKind, Metadata};

#[cfg(any(windows, test))]
const LETTERS: u32 = 26;

#[cfg(any(windows, test))]
pub(crate) fn drive_letters(mask: u32) -> Vec<char> {
    (0..LETTERS).filter(|bit| mask & (1 << bit) != 0).map(|bit| char::from(b'A' + bit as u8)).collect()
}

#[cfg(unix)]
pub(crate) fn lists_drives(_path: &VfsPath) -> bool {
    false
}

#[cfg(windows)]
pub(crate) fn lists_drives(path: &VfsPath) -> bool {
    path.is_root()
}

#[cfg(windows)]
pub(crate) fn present_drives() -> Vec<char> {
    use windows_sys::Win32::Storage::FileSystem::GetLogicalDrives;

    drive_letters(unsafe { GetLogicalDrives() })
}

#[cfg(any(windows, test))]
fn drive_name(letter: char) -> String {
    format!("{letter}:")
}

#[cfg(any(windows, test))]
pub(crate) fn root_metadata() -> Metadata {
    Metadata::new(FileKind::Dir, 0)
}

#[cfg(any(windows, test))]
pub(crate) fn entries_for(letters: &[char]) -> Vec<Entry> {
    letters.iter().map(|&letter| Entry::new(VfsPath::root().join(drive_name(letter)), root_metadata())).collect()
}

#[cfg(test)]
mod tests;
