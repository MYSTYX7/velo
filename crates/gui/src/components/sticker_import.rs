//! Adding sticker packs from outside Velo, the way WhatsApp takes them.
//!
//! Sticker apps and sites share packs as `.wastickers` files: a zip of WebP
//! stickers with `title.txt` and `author.txt` beside them. A plain `.zip` of
//! images works the same way, and a single picture becomes a sticker in a
//! pack called "My stickers".
//!
//! Every sticker is made into what WhatsApp sends: 512 × 512 WebP, at most
//! 100 KB (500 KB animated), by [`velo_sticker`]. Anything that cannot be is
//! skipped and counted, never sent broken.
//!
//! Packs live in Velo's data folder, one folder each, so they survive
//! updates and are removed with Velo's data.

use std::path::{Path, PathBuf};

/// The largest file an import reads: far beyond any real pack.
pub const MAX_IMPORT: usize = 64 * 1024 * 1024;
/// WhatsApp's own limit on a pack.
const MAX_STICKERS: usize = 120;
/// The largest picture taken out of a pack. A photo is made smaller; a file
/// beyond this is not one sticker of many.
const MAX_ENTRY: usize = 8 * 1024 * 1024;
/// What a phone shows under a sticker as its maker, where the pack has none.
const PUBLISHER: &str = "Velo";

/// What an import did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Imported {
    pub title: String,
    pub added: usize,
    pub skipped: usize,
}

/// Where imported packs are kept.
#[must_use]
pub fn packs_dir() -> Option<PathBuf> {
    velo_ipc::data_dir().map(|dir| dir.join("sticker-packs"))
}

/// One entry of a zip archive, decompressed.
struct Entry {
    name: String,
    data: Vec<u8>,
}

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

/// Read a zip's files through its central directory. Stored and deflated
/// entries only, which is everything sticker apps write; each is bounded so
/// a hostile archive cannot inflate without limit.
fn unzip(bytes: &[u8]) -> Result<Vec<Entry>, String> {
    const END: u32 = 0x0605_4b50;
    const CENTRAL: u32 = 0x0201_4b50;
    const LOCAL: u32 = 0x0403_4b50;
    let not_zip = || crate::tr!(StickerPackUnreadable).to_owned();
    // The end record sits in the last 64 KB + 22 bytes.
    let floor = bytes.len().saturating_sub(65_557);
    let end = (floor..bytes.len().saturating_sub(21))
        .rev()
        .find(|&at| u32_at(bytes, at) == Some(END))
        .ok_or_else(not_zip)?;
    let count = usize::from(u16_at(bytes, end + 10).ok_or_else(not_zip)?);
    let mut at = u32_at(bytes, end + 16).ok_or_else(not_zip)? as usize;
    let mut entries = Vec::new();
    for _ in 0..count.min(MAX_STICKERS * 2 + 8) {
        if u32_at(bytes, at) != Some(CENTRAL) {
            return Err(not_zip());
        }
        let method = u16_at(bytes, at + 10).ok_or_else(not_zip)?;
        let compressed = u32_at(bytes, at + 20).ok_or_else(not_zip)? as usize;
        let size = u32_at(bytes, at + 24).ok_or_else(not_zip)? as usize;
        let name_len = usize::from(u16_at(bytes, at + 28).ok_or_else(not_zip)?);
        let extra_len = usize::from(u16_at(bytes, at + 30).ok_or_else(not_zip)?);
        let comment_len = usize::from(u16_at(bytes, at + 32).ok_or_else(not_zip)?);
        let local = u32_at(bytes, at + 42).ok_or_else(not_zip)? as usize;
        let name = bytes
            .get(at + 46..at + 46 + name_len)
            .map(|name| String::from_utf8_lossy(name).into_owned())
            .ok_or_else(not_zip)?;
        at += 46 + name_len + extra_len + comment_len;
        if name.ends_with('/') || size > MAX_ENTRY {
            continue;
        }
        if u32_at(bytes, local) != Some(LOCAL) {
            continue;
        }
        let local_name = usize::from(u16_at(bytes, local + 26).ok_or_else(not_zip)?);
        let local_extra = usize::from(u16_at(bytes, local + 28).ok_or_else(not_zip)?);
        let start = local + 30 + local_name + local_extra;
        let Some(raw) = bytes.get(start..start + compressed) else {
            continue;
        };
        let data = match method {
            0 => raw.to_vec(),
            8 => match miniz_oxide::inflate::decompress_to_vec_with_limit(raw, size.max(1)) {
                Ok(data) => data,
                Err(_) => continue,
            },
            _ => continue,
        };
        entries.push(Entry { name, data });
    }
    Ok(entries)
}

fn is_picture_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    [".webp", ".png", ".jpg", ".jpeg", ".gif"]
        .iter()
        .any(|extension| lower.ends_with(extension))
}

/// A folder name from a title: letters, digits and dashes.
fn slug(title: &str) -> String {
    let slug: String = title
        .chars()
        .map(|c| {
            if c.is_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect::<String>()
        .split('-')
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    let slug: String = slug.chars().take(40).collect();
    if slug.is_empty() {
        "pack".to_string()
    } else {
        slug
    }
}

/// The number after the last sticker's in a pack.
fn next_number(folder: &Path) -> usize {
    stickers_in(folder)
        .iter()
        .filter_map(|path| path.file_stem()?.to_str()?.parse::<usize>().ok())
        .max()
        .map_or(0, |last| last + 1)
}

/// The stickers of a pack, oldest first.
fn stickers_in(folder: &Path) -> Vec<PathBuf> {
    let mut stickers: Vec<PathBuf> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|file| file.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "webp"))
        .collect();
    stickers.sort();
    stickers
}

/// A sticker in one of the person's packs.
#[derive(Debug, PartialEq, Eq)]
pub struct Kept {
    /// What the panel calls it: `user/<pack>/<file>`.
    pub name: String,
    /// Whether it was not there before.
    pub new: bool,
}

/// Put one finished sticker into the pack called `title`, making the pack if
/// there is none.
///
/// # Errors
///
/// The pack is full, or could not be written.
pub fn keep(root: &Path, title: &str, sticker: Vec<u8>) -> Result<Kept, String> {
    let title: String = title.trim().chars().take(60).collect();
    let id = slug(&title);
    let folder = root.join(&id);
    std::fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
    let named = |file: &str, new| Kept {
        name: format!("user/{id}/{file}"),
        new,
    };
    let sticker = velo_sticker::with_pack(sticker, &id, &title, PUBLISHER);
    let here = stickers_in(&folder);
    if let Some(same) = here
        .iter()
        .find(|path| std::fs::read(path).is_ok_and(|bytes| bytes == sticker))
        .and_then(|path| path.file_name()?.to_str())
    {
        return Ok(named(same, false));
    }
    if here.len() >= MAX_STICKERS {
        return Err(crate::tr!(PackFull).into());
    }
    let file = format!("{:03}.webp", next_number(&folder));
    std::fs::write(folder.join(&file), sticker).map_err(|error| error.to_string())?;
    let about = folder.join("pack.txt");
    if !about.exists() {
        std::fs::write(about, format!("{title}\n\n")).map_err(|error| error.to_string())?;
    }
    Ok(named(&file, true))
}

/// Remove one sticker, and its pack with the last of them.
///
/// # Errors
///
/// It is not in a pack, or would not go.
pub fn remove_one(root: &Path, name: &str) -> Result<(), String> {
    let (pack, file) = name
        .strip_prefix("user/")
        .and_then(|rest| rest.split_once('/'))
        .filter(|(pack, file)| {
            [pack, file].iter().all(|part| {
                !part.is_empty() && !part.contains(['/', '\\']) && !part.starts_with('.')
            })
        })
        .ok_or("not a sticker in a pack")?;
    let folder = root.join(pack);
    std::fs::remove_file(folder.join(file)).map_err(|error| error.to_string())?;
    if stickers_in(&folder).is_empty() {
        return remove(root, pack);
    }
    Ok(())
}

/// Import `bytes`, named `file_name`, into `root`.
///
/// # Errors
///
/// The file is not a pack or picture, holds no usable sticker, or could not
/// be written.
pub fn import(root: &Path, file_name: &str, bytes: &[u8]) -> Result<Imported, String> {
    if bytes.len() > MAX_IMPORT {
        return Err(crate::tr!(StickerPackTooLarge).to_owned());
    }
    let is_zip = bytes.starts_with(b"PK\x03\x04");
    let (title, author, pictures): (String, String, Vec<Entry>) = if is_zip {
        let entries = unzip(bytes)?;
        let text = |wanted: &str| {
            entries
                .iter()
                .find(|entry| {
                    entry
                        .name
                        .rsplit('/')
                        .next()
                        .is_some_and(|name| name.eq_ignore_ascii_case(wanted))
                })
                .map(|entry| String::from_utf8_lossy(&entry.data).trim().to_string())
                .filter(|text| !text.is_empty())
        };
        let fallback = file_name
            .rsplit_once('.')
            .map_or(file_name, |(stem, _)| stem)
            .to_string();
        let title = text("title.txt").unwrap_or(fallback);
        let author = text("author.txt").unwrap_or_default();
        // The tray icon is the pack's cover, not a sticker.
        let pictures = entries
            .into_iter()
            .filter(|entry| is_picture_name(&entry.name))
            .filter(|entry| !entry.name.to_ascii_lowercase().contains("tray"))
            .collect();
        (title, author, pictures)
    } else if image::guess_format(bytes).is_ok() {
        (
            crate::tr!(MyStickers).to_string(),
            String::new(),
            vec![Entry {
                name: file_name.to_string(),
                data: bytes.to_vec(),
            }],
        )
    } else {
        return Err(crate::tr!(StickerPackChoose).to_owned());
    };
    let slug = slug(&title);
    let maker = if author.is_empty() {
        PUBLISHER
    } else {
        author.as_str()
    };
    let folder = root.join(&slug);
    std::fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
    let mut next = next_number(&folder);
    let mut added = 0;
    let mut skipped = 0;
    for picture in pictures.into_iter().take(MAX_STICKERS) {
        match velo_sticker::make(&picture.data) {
            Ok(sticker) => {
                let sticker = velo_sticker::with_pack(sticker, &slug, &title, maker);
                let path = folder.join(format!("{next:03}.webp"));
                next += 1;
                std::fs::write(&path, sticker).map_err(|error| error.to_string())?;
                added += 1;
            }
            Err(_) => skipped += 1,
        }
    }
    if added == 0 {
        let _ = std::fs::remove_dir(&folder);
        return Err(crate::tr!(StickerPackNoneUsable).to_owned());
    }
    std::fs::write(folder.join("pack.txt"), format!("{title}\n{author}\n"))
        .map_err(|error| error.to_string())?;
    Ok(Imported {
        title,
        added,
        skipped,
    })
}

/// One imported pack, as found on disk.
pub struct UserPack {
    pub id: String,
    pub title: String,
    pub stickers: Vec<PathBuf>,
}

/// The packs in `root`, sorted by title.
#[must_use]
pub fn list(root: &Path) -> Vec<UserPack> {
    let Ok(folders) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut packs: Vec<UserPack> = folders
        .flatten()
        .filter(|entry| entry.path().is_dir())
        .filter_map(|entry| {
            let id = entry.file_name().to_string_lossy().into_owned();
            let title = std::fs::read_to_string(entry.path().join("pack.txt"))
                .ok()
                .and_then(|text| text.lines().next().map(str::to_string))
                .unwrap_or_else(|| id.clone());
            let stickers = stickers_in(&entry.path());
            (!stickers.is_empty()).then_some(UserPack {
                id,
                title,
                stickers,
            })
        })
        .collect();
    packs.sort_by_key(|pack| pack.title.to_lowercase());
    packs
}

/// Remove an imported pack.
///
/// # Errors
///
/// The folder could not be removed.
pub fn remove(root: &Path, id: &str) -> Result<(), String> {
    if id.is_empty() || id.contains(['/', '\\', '.']) {
        return Err("not a pack".into());
    }
    std::fs::remove_dir_all(root.join(id)).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn png(width: u32, height: u32) -> Vec<u8> {
        let picture = image::RgbaImage::from_pixel(width, height, image::Rgba([200, 30, 90, 255]));
        let mut out = Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(picture)
            .write_to(&mut out, image::ImageFormat::Png)
            .unwrap();
        out.into_inner()
    }

    /// A zip with stored entries, written by hand like the archives above
    /// are read.
    fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut central = Vec::new();
        for (name, data) in files {
            let offset = out.len() as u32;
            out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
            out.extend_from_slice(&[20, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
            out.extend_from_slice(&0u32.to_le_bytes());
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend_from_slice(&(name.len() as u16).to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(data);
            central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
            central.extend_from_slice(&[20, 0, 20, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
            central.extend_from_slice(&0u32.to_le_bytes());
            central.extend_from_slice(&(data.len() as u32).to_le_bytes());
            central.extend_from_slice(&(data.len() as u32).to_le_bytes());
            central.extend_from_slice(&(name.len() as u16).to_le_bytes());
            central.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
            central.extend_from_slice(&offset.to_le_bytes());
            central.extend_from_slice(name.as_bytes());
        }
        let start = out.len() as u32;
        out.extend_from_slice(&central);
        out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        out.extend_from_slice(&[0, 0, 0, 0]);
        out.extend_from_slice(&(files.len() as u16).to_le_bytes());
        out.extend_from_slice(&(files.len() as u16).to_le_bytes());
        out.extend_from_slice(&(central.len() as u32).to_le_bytes());
        out.extend_from_slice(&start.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("velo-stickers-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn a_wastickers_pack_becomes_a_shelf_of_whatsapp_stickers() {
        let root = scratch("pack");
        let pack = zip(&[
            ("title.txt", b"Office Cats"),
            ("author.txt", b"Someone"),
            ("tray.png", &png(96, 96)),
            ("1.png", &png(800, 600)),
            ("2.png", &png(300, 300)),
            ("notes.txt", b"not a sticker"),
        ]);
        let imported = import(&root, "cats.wastickers", &pack).unwrap();
        assert_eq!(imported.title, "Office Cats");
        assert_eq!(imported.added, 2, "the tray icon is not a sticker");
        let packs = list(&root);
        assert_eq!(packs.len(), 1);
        assert_eq!(packs[0].id, "office-cats");
        for sticker in &packs[0].stickers {
            let data = std::fs::read(sticker).unwrap();
            let picture = image::load_from_memory(&data).unwrap();
            assert_eq!((picture.width(), picture.height()), (512, 512));
            assert!(velo_sticker::ready(&data));
        }
        remove(&root, "office-cats").unwrap();
        assert!(list(&root).is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_single_picture_joins_my_stickers() {
        let root = scratch("single");
        import(&root, "a.png", &png(100, 50)).unwrap();
        import(&root, "b.png", &png(100, 50)).unwrap();
        let packs = list(&root);
        assert_eq!(packs[0].title, "My stickers");
        assert_eq!(packs[0].stickers.len(), 2);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_made_sticker_is_kept_once_and_removed_with_its_pack() {
        let root = scratch("keep");
        let sticker = |shade| {
            velo_sticker::encode(&image::RgbaImage::from_pixel(
                512,
                512,
                image::Rgba([shade, 0, 0, 255]),
            ))
            .unwrap()
        };
        let first = keep(&root, " Trip ", sticker(1)).unwrap();
        assert_eq!(first.name, "user/trip/000.webp");
        assert!(first.new);
        let again = keep(&root, "Trip", sticker(1)).unwrap();
        assert_eq!(
            (again.name.as_str(), again.new),
            ("user/trip/000.webp", false)
        );
        let second = keep(&root, "Trip", sticker(2)).unwrap();
        assert_eq!(second.name, "user/trip/001.webp");
        remove_one(&root, &first.name).unwrap();
        // The number of a removed one is not given out again while a later
        // one is there, so a favourite never points at another sticker.
        assert_eq!(
            keep(&root, "Trip", sticker(3)).unwrap().name,
            "user/trip/002.webp"
        );
        assert!(remove_one(&root, "user/../trip/001.webp").is_err());
        assert!(remove_one(&root, "hinglish-01").is_err());
        remove_one(&root, "user/trip/001.webp").unwrap();
        remove_one(&root, "user/trip/002.webp").unwrap();
        assert!(list(&root).is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn anything_else_is_refused_by_name() {
        let root = scratch("refuse");
        assert!(import(&root, "notes.txt", b"hello").is_err());
        assert!(remove(&root, "../escape").is_err());
    }
}
