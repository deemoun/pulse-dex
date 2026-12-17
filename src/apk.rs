// SPDX-License-Identifier: GPL-3.0-only
use crate::{DexFile, Error, Result};
use std::{
    fs,
    io::{BufReader, Cursor, Read, Seek},
    path::Path,
};
use zip::ZipArchive;

/// One root DEX in an APK.
pub struct ApkDex {
    /// Original filename, e.g. classes2.dex.
    pub name: String,
    /// Parsed file with its own class indices and DEX version.
    pub dex: DexFile,
    number: u32,
}

impl ApkDex {
    /// Relative directory used by [ApkFile::disassemble_to] for this DEX.
    pub fn smali_dir(&self) -> String {
        if self.number == 1 {
            "smali".to_owned()
        } else {
            format!("smali_classes{}", self.number)
        }
    }
}

/// The DEX files of a single APK, ordered by numeric suffix.
/// Files are parsed eagerly. Method bodies are disassembled on demand.
/// This reader does not verify APK signatures or interpret resources.
pub struct ApkFile {
    files: Vec<ApkDex>,
}

pub(crate) fn number(name: &[u8]) -> Option<u32> {
    let suffix = name.strip_prefix(b"classes")?.strip_suffix(b".dex")?;
    if suffix.is_empty() {
        return Some(1);
    }
    if suffix[0] == b'0' || !suffix.iter().all(u8::is_ascii_digit) {
        return None;
    }
    std::str::from_utf8(suffix)
        .ok()?
        .parse()
        .ok()
        .filter(|&n| n >= 2)
}

impl ApkFile {
    /// Open an APK on disk without extracting entries to disk.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        Self::read(BufReader::new(fs::File::open(path)?))
    }

    /// Read an APK from memory. The resulting index owns its data.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        Self::read(Cursor::new(bytes))
    }

    /// Read a seekable APK. Only root classes.dex and classesN.dex (N >= 2)
    /// are loaded, with a combined uncompressed limit of 512 MiB.
    pub fn read(reader: impl Read + Seek) -> Result<Self> {
        let mut files = Vec::new();
        Self::walk(reader, |name, number, bytes| {
            let dex = DexFile::from_vec(bytes).map_err(|e| Error::Apk(format!("{name}: {e}")))?;
            files.push(ApkDex { name, dex, number });
            Ok(true)
        })?;
        Ok(Self { files })
    }

    /// Collect a global class index in numeric DEX order, one entry at a time.
    /// This reads class descriptors only. Use [Self::open] for full parsing.
    pub fn index(path: impl AsRef<Path>) -> Result<Vec<String>> {
        let mut names = Vec::new();
        Self::walk(BufReader::new(fs::File::open(path)?), |name, _, bytes| {
            names.extend(DexFile::index(&bytes).map_err(|e| Error::Apk(format!("{name}: {e}")))?);
            Ok(true)
        })?;
        Ok(names)
    }

    /// Read a global class position without parsing unrelated DEX method bodies.
    /// Entries after the selected DEX are not read.
    pub fn smali_at_path(path: impl AsRef<Path>, index: usize) -> Result<String> {
        let mut local = index;
        let mut result = None;
        Self::walk(BufReader::new(fs::File::open(path)?), |name, _, bytes| {
            let count = DexFile::index(&bytes)
                .map_err(|e| Error::Apk(format!("{name}: {e}")))?
                .len();
            if local < count {
                result = Some(DexFile::from_vec(bytes)?.smali_at(local)?);
                return Ok(false);
            }
            local -= count;
            Ok(true)
        })?;
        result.ok_or(Error::ClassIndex(index))
    }

    /// Decode one DEX at a time. A failed decode can leave a partial output directory.
    pub fn decode(path: impl AsRef<Path>, dest: impl AsRef<Path>) -> Result<()> {
        let dest = dest.as_ref();
        Self::walk(
            BufReader::new(fs::File::open(path)?),
            |name, number, bytes| {
                let dex =
                    DexFile::from_vec(bytes).map_err(|e| Error::Apk(format!("{name}: {e}")))?;
                if number == 1 {
                    fs::create_dir(dest)?;
                }
                let file = ApkDex { name, number, dex };
                let dir = dest.join(file.smali_dir());
                file.dex.disassemble_to(dir)?;
                Ok(true)
            },
        )
    }

    pub(crate) fn walk(
        reader: impl Read + Seek,
        mut visit: impl FnMut(String, u32, Vec<u8>) -> Result<bool>,
    ) -> Result<()> {
        let mut archive = ZipArchive::new(reader)?;
        let mut remaining = DEX_LIMIT;
        for (number, name) in entries(&archive)? {
            let bytes = read_entry(&mut archive, &name, &mut remaining)?;
            if !visit(name, number, bytes)? {
                break;
            }
        }
        Ok(())
    }

    /// Access each DEX separately, in Android filename order.
    pub fn dex_files(&self) -> &[ApkDex] {
        &self.files
    }

    /// Iterate over (DEX filename, descriptor) pairs in global index order.
    pub fn classes(&self) -> impl Iterator<Item = (&str, &str)> {
        self.files.iter().flat_map(|file| {
            file.dex
                .classes()
                .iter()
                .map(move |name| (file.name.as_str(), name.as_str()))
        })
    }

    /// Disassemble the class at a zero-based APK-wide index.
    pub fn smali_at(&self, index: usize) -> Result<String> {
        let (dex, local) = self.dex_at(index)?;
        dex.smali_at(local)
    }
    pub(crate) fn dex_at(&self, index: usize) -> Result<(&DexFile, usize)> {
        let mut local = index;
        for file in &self.files {
            if local < file.dex.classes().len() {
                return Ok((&file.dex, local));
            }
            local -= file.dex.classes().len();
        }
        Err(Error::ClassIndex(index))
    }

    /// Find an exact descriptor across DEX files. Ambiguous matches return DuplicateClass.
    pub fn smali(&self, descriptor: &str) -> Result<String> {
        let mut matches = self
            .classes()
            .enumerate()
            .filter(|(_, (_, name))| *name == descriptor);
        let (index, _) = matches
            .next()
            .ok_or_else(|| Error::ClassNotFound(descriptor.into()))?;
        if matches.next().is_some() {
            return Err(Error::DuplicateClass(descriptor.into()));
        }
        self.smali_at(index)
    }

    /// Create a new directory containing smali, smali_classes2, etc.
    /// A failed write can leave partial output. No other APK entries are extracted.
    pub fn disassemble_to(self, dest: impl AsRef<Path>) -> Result<()> {
        let dest = dest.as_ref();
        fs::create_dir(dest)?;
        for file in self.files {
            let folder = file.smali_dir();
            file.dex.disassemble_to(dest.join(folder))?;
        }
        Ok(())
    }
}

impl From<zip::result::ZipError> for Error {
    fn from(e: zip::result::ZipError) -> Self {
        Self::Apk(e.to_string())
    }
}

const DEX_LIMIT: u64 = 512 * 1024 * 1024;

fn entries<R: Read + Seek>(
    archive: &ZipArchive<R>,
) -> Result<impl Iterator<Item = (u32, String)> + use<R>> {
    if archive.has_duplicate_names() {
        return Err(Error::Apk("Duplicate ZIP entry names".into()));
    }
    let mut numbers: Vec<_> = archive.file_names_raw().filter_map(number).collect();
    numbers.sort_unstable();
    if numbers.first() != Some(&1) {
        return Err(Error::Apk("Missing classes.dex at APK root".into()));
    }

    Ok(numbers.into_iter().map(|n| {
        (
            n,
            if n == 1 {
                "classes.dex".into()
            } else {
                format!("classes{n}.dex")
            },
        )
    }))
}

fn read_entry<R: Read + Seek>(
    archive: &mut ZipArchive<R>,
    name: &str,
    remaining: &mut u64,
) -> Result<Vec<u8>> {
    let entry = archive.by_name(name)?;
    let size = entry.size();
    if size > *remaining {
        return Err(Error::Apk(format!(
            "{name} exceeds combined DEX limit of 512 MiB"
        )));
    }
    let mut bytes = Vec::with_capacity((size + 1).min(16 * 1024 * 1024) as usize);
    entry
        .take(size + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| Error::Apk(format!("{name}: {e}")))?;
    if bytes.len() as u64 != size {
        return Err(Error::Apk(format!("Unexpected size of {name}")));
    }
    *remaining -= size;

    Ok(bytes)
}

/// A borrowed entry in the APK class index. Both indices start at zero.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct ClassLocation<'a> {
    /// Root filename, such as classes2.dex.
    pub dex_name: &'a str,
    /// Position across the APK in numeric DEX order.
    pub index: usize,
    /// Position in the containing DEX.
    pub local_index: usize,
    /// JNI class descriptor.
    pub descriptor: &'a str,
}

struct Entry {
    name: String,
    start: usize,
    names: Vec<String>,
}

impl Entry {
    fn location(&self, local_index: usize) -> ClassLocation<'_> {
        ClassLocation {
            dex_name: &self.name,
            index: self.start + local_index,
            local_index,
            descriptor: &self.names[local_index],
        }
    }
}

/// Reusable class browser for a seekable APK. Requires the apk feature.
///
/// Opening reads descriptors for every DEX (512 MiB combined input limit).
/// The first lookup in a DEX reads it again and parses it. Switching DEX
/// drops the previous parsed file. Keep the source unchanged while browsing.
/// Index creation does not validate method bodies or signatures.
pub struct ApkBrowser<R = BufReader<fs::File>> {
    archive: ZipArchive<R>,
    entries: Vec<Entry>,
    count: usize,
    cached: Option<(usize, DexFile)>,
}

impl ApkBrowser {
    /// Open an APK and retain the file handle until the browser is dropped.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        Self::read(BufReader::new(fs::File::open(path)?))
    }
}

impl<'a> ApkBrowser<Cursor<&'a [u8]>> {
    /// Browse an APK in memory without copying the archive.
    pub fn from_bytes(bytes: &'a [u8]) -> Result<Self> {
        Self::read(Cursor::new(bytes))
    }
}

impl<R: Read + Seek> ApkBrowser<R> {
    /// Build a descriptor index in numeric DEX order.
    pub fn read(reader: R) -> Result<Self> {
        let mut archive = ZipArchive::new(reader)?;
        let mut remaining = DEX_LIMIT;
        let mut count = 0;
        let mut files = Vec::new();
        for (_, name) in entries(&archive)? {
            let bytes = read_entry(&mut archive, &name, &mut remaining)?;
            let names = DexFile::index(&bytes).map_err(|e| Error::Apk(format!("{name}: {e}")))?;
            let start = count;
            count += names.len();
            files.push(Entry { name, start, names });
        }
        Ok(Self {
            archive,
            entries: files,
            count,
            cached: None,
        })
    }

    /// Number of indexed classes, including duplicate descriptors.
    pub fn len(&self) -> usize {
        self.count
    }

    /// Whether the APK has no class definitions.
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// Iterate over descriptors and their positions without reading the archive again.
    pub fn classes(&self) -> impl Iterator<Item = ClassLocation<'_>> {
        self.entries
            .iter()
            .flat_map(|entry| (0..entry.names.len()).map(move |i| entry.location(i)))
    }

    fn position(&self, index: usize) -> Result<(usize, usize)> {
        if index >= self.count {
            return Err(Error::ClassIndex(index));
        }
        let slot = self.entries.partition_point(|e| e.start <= index) - 1;
        Ok((slot, index - self.entries[slot].start))
    }

    /// Resolve an APK-wide position using the in-memory index.
    pub fn location(&self, index: usize) -> Result<ClassLocation<'_>> {
        let (slot, local) = self.position(index)?;
        Ok(self.entries[slot].location(local))
    }

    /// Release the parsed DEX while retaining the descriptor index.
    pub fn clear_cache(&mut self) {
        self.cached = None;
    }

    /// Render one class, reusing the last parsed DEX when possible.
    pub fn smali_at(&mut self, index: usize) -> Result<String> {
        self.render(index, DexFile::smali_at)
    }
    pub(crate) fn render<T>(
        &mut self,
        index: usize,
        render: impl FnOnce(&DexFile, usize) -> Result<T>,
    ) -> Result<T> {
        let (slot, local) = self.position(index)?;
        if let Some((key, dex)) = &self.cached
            && *key == slot
        {
            return render(dex, local);
        }
        self.clear_cache();
        let entry = &self.entries[slot];
        let mut remaining = DEX_LIMIT;
        let bytes = read_entry(&mut self.archive, &entry.name, &mut remaining)?;
        let dex =
            DexFile::from_vec(bytes).map_err(|e| Error::Apk(format!("{}: {e}", entry.name)))?;
        if dex.classes() != entry.names {
            return Err(Error::Apk(format!("Class index changed in {}", entry.name)));
        }
        let text = render(&dex, local)?;
        self.cached = Some((slot, dex));
        Ok(text)
    }

    /// Render an exact descriptor. Duplicate definitions return [Error::DuplicateClass].
    pub fn smali(&mut self, descriptor: &str) -> Result<String> {
        let index = {
            let mut found = self.classes().filter(|c| c.descriptor == descriptor);
            let first = found
                .next()
                .ok_or_else(|| Error::ClassNotFound(descriptor.into()))?;
            if found.next().is_some() {
                return Err(Error::DuplicateClass(descriptor.into()));
            }
            first.index
        };
        self.smali_at(index)
    }
}
