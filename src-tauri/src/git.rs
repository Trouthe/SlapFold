//! Keeps icon files out of Git projects, without touching the project's own `.gitignore`.

use std::fs;
use std::path::{Path, PathBuf};

/// Finds the private ignore file of the Git project a folder is in, if there is one.
fn exclude(folder: &Path) -> Option<PathBuf> {
    let dot = folder.ancestors().map(|p| p.join(".git")).find(|p| p.exists())?;
    if dot.is_dir() {
        return dot.join("HEAD").exists().then(|| dot.join("info").join("exclude"));
    }
    let link = fs::read_to_string(&dot).ok()?;
    let real = dot.parent()?.join(link.strip_prefix("gitdir:")?.trim());
    let shared = fs::read_to_string(real.join("commondir")).map(|c| real.join(c.trim())).unwrap_or(real);
    Some(shared.join("info").join("exclude"))
}

fn bare(line: &[u8]) -> &[u8] {
    line.strip_suffix(b"\n").unwrap_or(line)
}

/// Adds a line to the ignore file. Gives back the file if it was changed, so Undo can take the line out again.
pub fn skip(folder: &Path, line: &[u8]) -> Option<PathBuf> {
    let file = exclude(folder)?;
    let mut b = fs::read(&file).unwrap_or_default();
    if b.split_inclusive(|c| *c == b'\n').any(|l| bare(l) == line) {
        return None;
    }
    if !b.is_empty() && !b.ends_with(b"\n") {
        b.push(b'\n');
    }
    b.extend_from_slice(line);
    b.push(b'\n');
    fs::create_dir_all(file.parent()?).ok()?;
    fs::write(&file, b).ok()?;
    Some(file)
}

pub fn stop_skipping(file: &Path, line: &[u8]) {
    let Ok(b) = fs::read(file) else { return };
    let keep: Vec<&[u8]> = b.split_inclusive(|c| *c == b'\n').filter(|l| bare(l) != line).collect();
    let _ = fs::write(file, keep.concat());
}
