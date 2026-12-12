use image::{ImageFormat, ImageReader, RgbaImage};
use std::fs::File;
use std::io::{BufReader, Cursor, Read};
use std::path::{Path, PathBuf};
use unrar::{Archive, CursorBeforeHeader, OpenArchive, Process};

const MAX_PAGE_BYTES: u64 = 128 * 1024 * 1024;

pub fn is_comic(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("cbz") || ext.eq_ignore_ascii_case("cbr"))
}

struct Member {
    index: usize,
    name: String,
    format: ImageFormat,
}

impl Member {
    fn stem(&self) -> &str {
        self.name
            .rsplit_once('.')
            .map_or(&self.name, |(stem, _)| stem)
    }

    fn new(index: usize, name: &str) -> Option<Self> {
        let name = name.replace('\\', "/");
        if name
            .split('/')
            .any(|part| part.starts_with('.') || part == "__MACOSX")
        {
            return None;
        }
        let format = ImageFormat::from_path(&name).ok()?;
        format.can_read().then_some(Self {
            index,
            name,
            format,
        })
    }
}

enum Reader {
    Zip(Box<zip::ZipArchive<BufReader<File>>>),
    Rar {
        path: PathBuf,
        cursor: Option<OpenArchive<Process, CursorBeforeHeader>>,
        next: usize,
    },
}

pub struct ComicArchive {
    reader: Reader,
    members: Vec<Member>,
}

impl ComicArchive {
    pub fn open(path: &Path) -> Result<Self, String> {
        let (reader, mut members): (_, Vec<_>) = if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("cbr"))
        {
            let archive = Archive::new(path).open_for_listing().map_err(message)?;
            let mut members = Vec::new();
            for (index, entry) in archive.enumerate() {
                let entry = entry.map_err(message)?;
                if entry.is_file() {
                    members.extend(Member::new(index, &entry.filename.to_string_lossy()));
                }
            }
            (
                Reader::Rar {
                    path: path.to_owned(),
                    cursor: None,
                    next: 0,
                },
                members,
            )
        } else {
            let file = File::open(path).map_err(message)?;
            let mut archive = zip::ZipArchive::new(BufReader::new(file)).map_err(message)?;
            let mut members = Vec::new();
            for index in 0..archive.len() {
                let entry = archive.by_index_raw(index).map_err(message)?;
                if entry.is_file() {
                    members.extend(Member::new(index, entry.name()));
                }
            }
            (Reader::Zip(Box::new(archive)), members)
        };
        members.sort_by(|a, b| {
            crate::files::natural_cmp(a.stem(), b.stem())
                .then_with(|| crate::files::natural_cmp(&a.name, &b.name))
                .then(a.index.cmp(&b.index))
        });
        if members.is_empty() {
            return Err("The archive contains no readable image files.".into());
        }
        Ok(Self { reader, members })
    }

    pub fn len(&self) -> usize {
        self.members.len()
    }

    pub fn page(&mut self, index: usize) -> Result<(RgbaImage, ImageFormat), String> {
        let member = self.members.get(index).ok_or("The page does not exist.")?;
        let bytes = match &mut self.reader {
            Reader::Zip(archive) => {
                let file = archive.by_index(member.index).map_err(message)?;
                check_size(file.size())?;
                let mut bytes = Vec::new();
                file.take(MAX_PAGE_BYTES + 1)
                    .read_to_end(&mut bytes)
                    .map_err(message)?;
                check_size(bytes.len() as u64)?;
                bytes
            }
            Reader::Rar { path, cursor, next } => {
                let mut archive = match cursor.take().filter(|_| member.index >= *next) {
                    Some(archive) => archive,
                    None => {
                        *next = 0;
                        Archive::new(&*path)
                            .open_for_processing()
                            .map_err(message)?
                    }
                };
                loop {
                    let entry = archive
                        .read_header()
                        .map_err(message)?
                        .ok_or("Missing archive entry.")?;
                    let current = *next;
                    *next += 1;
                    if current == member.index {
                        if entry.entry().is_encrypted() {
                            return Err("This comic page is password-protected.".into());
                        }
                        check_size(entry.entry().unpacked_size)?;
                        let (bytes, rest) = entry.read().map_err(message)?;
                        *cursor = Some(rest);
                        break bytes;
                    }
                    archive = entry.skip().map_err(message)?;
                }
            }
        };

        let format = image::guess_format(&bytes).unwrap_or(member.format);
        let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(16_384);
        limits.max_image_height = Some(16_384);
        limits.max_alloc = Some(MAX_PAGE_BYTES);
        reader.limits(limits);
        let image = reader.decode().map_err(message)?;
        Ok((image.into_rgba8(), format))
    }
}

fn message(error: impl std::fmt::Display) -> String {
    error.to_string()
}

fn check_size(size: u64) -> Result<(), String> {
    if size > MAX_PAGE_BYTES {
        return Err("This comic page exceeds the supported size.".into());
    }
    Ok(())
}

pub fn thumbnail(path: &Path, width: u32, height: u32) -> Result<(RgbaImage, String), String> {
    let mut archive = ComicArchive::open(path)?;
    let (page, _) = archive.page(0)?;
    let image = image::DynamicImage::ImageRgba8(page)
        .thumbnail(width.max(1), height.max(1))
        .into_rgba8();
    Ok((image, format!("Comic, {} pages", archive.len())))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn cbz_sorts_numbered_page_names() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("comic.cbz");
        let mut archive = zip::ZipWriter::new(File::create(&path).unwrap());
        for (name, width) in [("abc11.png", 11), ("abc2.5.png", 5), ("abc2.png", 2)] {
            let png = image::DynamicImage::ImageRgb8(image::RgbImage::new(width, 6));
            let mut data = Cursor::new(Vec::new());
            png.write_to(&mut data, ImageFormat::Png).unwrap();
            archive
                .start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            archive.write_all(data.get_ref()).unwrap();
        }
        archive.finish().unwrap();

        let mut comic = ComicArchive::open(&path).unwrap();
        let widths: Vec<_> = (0..comic.len())
            .map(|page| comic.page(page).unwrap().0.width())
            .collect();
        assert_eq!(widths, [2, 5, 11]);
    }

    #[test]
    fn cbz_detects_jpeg_page_named_png() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("comic.cbz");
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut jpeg)
            .encode_image(&image::RgbImage::from_pixel(
                4,
                6,
                image::Rgb([180, 25, 30]),
            ))
            .unwrap();
        let mut archive = zip::ZipWriter::new(File::create(&path).unwrap());
        archive
            .start_file("001.png", zip::write::SimpleFileOptions::default())
            .unwrap();
        archive.write_all(&jpeg).unwrap();
        archive.finish().unwrap();

        let (page, format) = ComicArchive::open(&path).unwrap().page(0).unwrap();
        assert_eq!(format, ImageFormat::Jpeg);
        assert_eq!(page.dimensions(), (4, 6));
        assert!(page.get_pixel(0, 0)[0] > 150);
    }
}
