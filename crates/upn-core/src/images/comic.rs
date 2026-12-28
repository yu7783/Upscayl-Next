//! Comic book archives (`.cbz`): ZIP files full of pictures.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};

use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use super::names::{decode_entry_name, is_comic_page, page_names, sanitize_entry};
use crate::jobs::JobContext;
use crate::output::Staged;
use crate::types::ImageFormat;
use crate::{Error, Result};

/// Unpacked bytes allowed, so that a small archive cannot fill the disk.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Limits {
    pub entry: u64,
    pub total: u64,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            entry: 512 << 20,
            total: 8 << 30,
        }
    }
}

type Archive = ZipArchive<BufReader<File>>;

fn failed(error: impl std::fmt::Display) -> Error {
    Error::Failed(error.to_string())
}

/// The archive and its files: index and clean name, in the order of the archive.
fn open(file: &Path) -> Result<(Archive, Vec<(usize, String)>)> {
    let mut archive = ZipArchive::new(BufReader::new(File::open(file)?)).map_err(failed)?;
    let mut entries = Vec::new();
    let mut seen = HashSet::new();
    for index in 0..archive.len() {
        let entry = archive.by_index_raw(index).map_err(failed)?;
        let decoded = decode_entry_name(entry.name_raw());
        let name = sanitize_entry(&decoded);
        if decoded.ends_with(['/', '\\']) || name.is_empty() || name.starts_with("__MACOSX/") {
            continue;
        }
        if entry.encrypted() {
            return Err(Error::failed(
                "Password-protected archives are not supported.",
            ));
        }
        if seen.insert(name.clone()) {
            entries.push((index, name));
        }
    }
    Ok((archive, entries))
}

/// Copy, counting what really comes out: the sizes in the header can be
/// anything.
fn copy_limited(
    from: &mut impl Read,
    to: &mut impl Write,
    name: &str,
    limits: Limits,
    total: &mut u64,
    job: &JobContext,
) -> Result<()> {
    let mut chunk = vec![0; 64 * 1024];
    let mut size = 0;
    loop {
        job.check()?;
        let count = from.read(&mut chunk)?;
        if count == 0 {
            return Ok(());
        }
        size += count as u64;
        *total += count as u64;
        if size > limits.entry || *total > limits.total {
            return Err(Error::Failed(format!(
                "The archive unpacks to too much data: {name}"
            )));
        }
        to.write_all(&chunk[..count])?;
    }
}

pub(crate) fn count_pages(file: &Path) -> Result<usize> {
    let (_, entries) = open(file)?;
    Ok(entries.iter().filter(|(_, n)| is_comic_page(n)).count())
}

/// Unpack the pages as "00001.jpg", "00002.png", ... into `folder`. Returns the
/// name in the archive and the numbered file of each page.
pub(crate) fn extract_pages(
    file: &Path,
    folder: &Path,
    job: &JobContext,
    limits: Limits,
) -> Result<Vec<(String, String)>> {
    let (mut archive, entries) = open(file)?;
    let mut pages = Vec::new();
    let mut total = 0;
    for (index, name) in entries {
        if !is_comic_page(&name) {
            continue;
        }
        let extension = name
            .rsplit_once('.')
            .map_or_else(String::new, |(_, e)| e.to_lowercase());
        let numbered = format!("{:05}.{extension}", pages.len() + 1);
        let mut entry = archive.by_index(index).map_err(failed)?;
        let mut target = File::create(folder.join(&numbered))?;
        copy_limited(&mut entry, &mut target, &name, limits, &mut total, job)?;
        pages.push((name, numbered));
    }
    Ok(pages)
}

fn write_archive(
    archive: &mut Archive,
    entries: &[(usize, String)],
    target: &Path,
    upscaled: &HashMap<String, PathBuf>,
    format: ImageFormat,
    job: &JobContext,
    limits: Limits,
) -> Result<()> {
    let all: Vec<String> = entries.iter().map(|(_, name)| name.clone()).collect();
    let names = page_names(&all, format);
    let mut output = ZipWriter::new(BufWriter::new(File::create(target)?));
    let mut total = 0;
    for (index, name) in entries {
        job.check()?;
        match (upscaled.get(name), names.get(name)) {
            (Some(page), Some(new_name)) => {
                // Pictures are compressed already.
                let options =
                    SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
                output
                    .start_file(new_name.as_str(), options)
                    .map_err(failed)?;
                std::io::copy(&mut File::open(page)?, &mut output)?;
            }
            _ => {
                let options =
                    SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
                output.start_file(name.as_str(), options).map_err(failed)?;
                let mut entry = archive.by_index(*index).map_err(failed)?;
                copy_limited(&mut entry, &mut output, name, limits, &mut total, job)?;
            }
        }
    }
    output.finish().map_err(failed)?.flush()?;
    Ok(())
}

/// Write `target` with the content of `source`, the pages taken from `upscaled`
/// (name in the archive -> new file). Other files are kept. An unfinished
/// archive never replaces an existing one.
pub(crate) fn write_comic(
    source: &Path,
    target: &Path,
    upscaled: &HashMap<String, PathBuf>,
    format: ImageFormat,
    job: &JobContext,
    limits: Limits,
) -> Result<()> {
    let (mut archive, entries) = open(source)?;
    // A name of its own: two jobs can write the same book, and a file of the
    // user called "book.cbz.part" stays.
    let staged = Staged::new(target);
    let path = staged.path();
    write_archive(&mut archive, &entries, path, upscaled, format, job, limits)?;
    staged.commit()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jobs::{JobKind, Jobs};
    use crate::testing::TempFolder;

    fn archive(file: &Path, entries: &[(&str, &[u8])]) {
        let mut zip = ZipWriter::new(File::create(file).unwrap());
        for (name, data) in entries {
            zip.start_file(*name, SimpleFileOptions::default()).unwrap();
            zip.write_all(data).unwrap();
        }
        zip.finish().unwrap();
    }

    /// "comic archives are limited and leave no half written file" of version 2.
    #[test]
    fn archives_are_limited_and_leave_no_half_written_file() {
        let folder = TempFolder::new("comic-limits");
        let source = folder.path().join("a.cbz");
        archive(
            &source,
            &[
                ("p/001.jpg", &[1; 100]),
                ("__MACOSX/x.jpg", b"x"),
                ("info.xml", &[2; 100]),
            ],
        );
        let job = Jobs::default().start(JobKind::Interactive);
        let small = Limits {
            entry: 50,
            total: 1000,
        };
        assert_eq!(count_pages(&source).unwrap(), 1);
        let error = extract_pages(&source, folder.path(), &job, small).unwrap_err();
        assert_eq!(
            error.to_string(),
            "The archive unpacks to too much data: p/001.jpg"
        );
        let pages = extract_pages(&source, folder.path(), &job, Limits::default()).unwrap();
        assert_eq!(pages, [("p/001.jpg".into(), "00001.jpg".into())]);

        let target = folder.path().join("out.cbz");
        std::fs::write(&target, "old").unwrap();
        let theirs = folder.path().join("out.cbz.part");
        std::fs::write(&theirs, "theirs").unwrap();
        let none = HashMap::new();
        let write = |limits| write_comic(&source, &target, &none, ImageFormat::Png, &job, limits);
        assert!(write(small).is_err());
        assert_eq!(std::fs::read(&target).unwrap(), b"old");
        write(Limits::default()).unwrap();
        assert_eq!(std::fs::read(&theirs).unwrap(), b"theirs");
        let left = std::fs::read_dir(folder.path()).unwrap().flatten();
        assert!(!left
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .any(|name| name.starts_with(".upscayl-tmp")));
        assert_eq!(count_pages(&target).unwrap(), 1);
    }
}
