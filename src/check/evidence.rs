use super::*;
use image::RgbaImage;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::io::Cursor;
use std::path::PathBuf;

pub fn hash(bytes: impl AsRef<[u8]>) -> String {
    Sha256::digest(bytes.as_ref())
        .iter()
        .fold(String::with_capacity(64), |mut s, b| {
            write!(s, "{b:02x}").unwrap();
            s
        })
}

pub fn cache() -> Result<PathBuf> {
    let project = std::env::current_dir()?.canonicalize()?;
    let base = std::env::var_os("IRIS_CACHE_DIR")
        .map(PathBuf::from)
        .unwrap_or(crate::capture::data_root()?.join("checks"));
    ensure!(!base.is_symlink(), "refusing a symlinked cache");
    let dir = base.join(hash(project.as_os_str().as_encoded_bytes()));
    ensure!(!dir.is_symlink(), "refusing a symlinked project cache");
    Ok(dir)
}

pub fn private_dir(dir: &Path) -> Result<()> {
    ensure!(
        !dir.is_symlink() && !dir.parent().is_some_and(|p| p.is_symlink()),
        "refusing a symlinked output directory"
    );
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder
        .create(dir)
        .context("expected a new directory with an existing parent")
}

pub fn store(name: &str, frames: &[Frame]) -> Result<()> {
    let dir = cache()?;
    std::fs::create_dir_all(&dir)?;
    let temp = tempfile::Builder::new()
        .prefix(".pending-")
        .tempdir_in(&dir)?;
    let mut manifest = vec![];
    for (i, frame) in frames.iter().enumerate() {
        std::fs::write(temp.path().join(format!("{i}.png")), &frame.png)?;
        manifest.push(json!({"identity":frame.identity,"sha256":hash(&frame.png)}));
    }
    std::fs::write(
        temp.path().join("manifest.json"),
        serde_json::to_vec(&manifest)?,
    )?;
    let path = dir.join(name);
    ensure!(
        !path.try_exists()? && !path.is_symlink(),
        "reference exists, choose another name"
    );
    std::fs::rename(temp.path(), path).context("cannot save reference")?;
    Ok(())
}

pub struct Reference {
    dir: PathBuf,
    entries: Vec<Value>,
}
impl Reference {
    pub fn load(name: &str) -> Result<Self> {
        let dir = cache()?.join(name);
        let manifest = dir.join("manifest.json");
        ensure!(
            !dir.is_symlink() && !manifest.is_symlink(),
            "refusing a symlinked reference"
        );
        ensure!(
            manifest
                .metadata()
                .is_ok_and(|m| m.is_file() && m.len() <= 65536),
            "reference unavailable or invalid"
        );
        Ok(Self {
            dir,
            entries: serde_json::from_slice(&std::fs::read(manifest)?)
                .context("invalid reference")?,
        })
    }
    pub fn len(&self) -> usize {
        self.entries.len()
    }
    pub fn read(&self, i: usize, frame: &Frame) -> Result<RgbaImage> {
        let entry = &self.entries[i];
        ensure!(entry["identity"] == frame.identity, "incompatible");
        let file = self.dir.join(format!("{i}.png"));
        ensure!(
            !file.is_symlink()
                && file
                    .metadata()
                    .is_ok_and(|m| m.is_file() && m.len() < 64 * 1024 * 1024),
            "invalid reference image"
        );
        let bytes = std::fs::read(&file)?;
        ensure!(
            entry["sha256"] == hash(&bytes),
            "reference checksum mismatch"
        );
        let decoder = image::ImageReader::new(Cursor::new(bytes))
            .with_guessed_format()?
            .into_decoder()?;
        let (w, h) = image::ImageDecoder::dimensions(&decoder);
        ensure!((w, h) == (frame.width, frame.height), "incompatible");
        Ok(image::DynamicImage::from_decoder(decoder)?.into_rgba8())
    }
}

#[derive(Serialize, Clone, Copy, Debug)]
pub struct Region {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub pixels: u64,
}

pub fn compare(before: &RgbaImage, after: &RgbaImage, threshold: u8) -> Result<(u64, Vec<Region>)> {
    ensure!(before.dimensions() == after.dimensions(), "incompatible");
    const TILE: u32 = 24;
    let (w, h) = before.dimensions();
    let cols = w.div_ceil(TILE);
    let mut counts = vec![0u32; (cols * h.div_ceil(TILE)) as usize];
    let mut changed = 0u64;
    for (x, y, a) in before.enumerate_pixels() {
        if crate::diff::differs(a, after.get_pixel(x, y), threshold) {
            counts[((y / TILE) * cols + x / TILE) as usize] += 1;
            changed += 1;
        }
    }
    let mut tiles: BTreeSet<_> = counts
        .iter()
        .enumerate()
        .filter(|(_, n)| **n != 0)
        .map(|(i, _)| (i as u32 % cols, i as u32 / cols))
        .collect();
    let mut regions = Vec::new();
    while let Some((x, y)) = tiles.pop_first() {
        let mut todo = vec![(x, y)];
        let (mut l, mut t, mut r, mut b, mut pixels) = (x, y, x, y, 0u64);
        while let Some((u, v)) = todo.pop() {
            pixels += u64::from(counts[(v * cols + u) as usize]);
            l = l.min(u);
            t = t.min(v);
            r = r.max(u);
            b = b.max(v);
            for a in u.saturating_sub(1)..=u + 1 {
                for c in v.saturating_sub(1)..=v + 1 {
                    if tiles.remove(&(a, c)) {
                        todo.push((a, c))
                    }
                }
            }
        }
        let x = (l * TILE).saturating_sub(16);
        let y = (t * TILE).saturating_sub(16);
        regions.push(Region {
            x,
            y,
            width: ((r + 1) * TILE + 16).min(w) - x,
            height: ((b + 1) * TILE + 16).min(h) - y,
            pixels,
        })
    }
    regions.sort_by_key(|r| std::cmp::Reverse(r.pixels));
    Ok((changed, regions))
}

pub fn preview(im: &RgbaImage, r: Region) -> Result<Vec<u8>> {
    let crop = image::imageops::crop_imm(im, r.x, r.y, r.width, r.height).to_image();
    let mut image = image::DynamicImage::ImageRgba8(crop);
    let mut side = 512;
    loop {
        if image.width() > side || image.height() > side {
            image = image.thumbnail(side, side)
        }
        let mut buf = Cursor::new(Vec::new());
        image.write_to(&mut buf, image::ImageFormat::Png)?;
        if buf.position() <= 250 * 1024 {
            return Ok(buf.into_inner());
        }
        side /= 2;
    }
}
pub fn context(frame: &Frame, f: &Finding) -> Region {
    let (w, h) = (frame.width, frame.height);
    let width = w.min(384);
    let height = h.min(300);
    let x = if f.rule == "no-horizontal-overflow" {
        w - width
    } else {
        f.rect
            .map_or(0, |r| (r.x as u32).saturating_sub(40))
            .min(w - width)
    };
    let y = f
        .rect
        .map_or(0, |r| (r.y as u32).saturating_sub(40))
        .min(h - height);
    Region {
        x,
        y,
        width,
        height,
        pixels: 0,
    }
}

// Only generated previews rotate. Named references and user exports never do.
pub fn save_preview(bytes: &[u8]) -> Result<PathBuf> {
    use std::io::Write;
    let base = cache()?;
    std::fs::create_dir_all(&base)?;
    let dir = base.join(".previews");
    if !dir.try_exists()?
        && let Err(e) = private_dir(&dir)
        && !dir.is_dir()
    {
        return Err(e);
    }
    ensure!(!dir.is_symlink(), "refusing a symlinked preview directory");
    let mut entries: Vec<_> = std::fs::read_dir(&dir)?
        .flatten()
        .filter_map(|e| {
            let path = e.path();
            if !e.file_type().ok()?.is_file()
                || !e.file_name().to_str()?.starts_with("iris-")
                || path.extension().is_none_or(|ext| ext != "png")
            {
                return None;
            }
            Some((e.metadata().ok()?.modified().ok()?, path))
        })
        .collect();
    entries.sort_unstable_by(|a, b| b.cmp(a));
    for (i, (time, path)) in entries.into_iter().enumerate() {
        if i >= 15 || time.elapsed().is_ok_and(|d| d.as_secs() > 86400) {
            let _ = std::fs::remove_file(path);
        }
    }
    let mut file = tempfile::Builder::new()
        .prefix("iris-")
        .suffix(".png")
        .tempfile_in(dir)?;
    file.write_all(bytes)?;
    Ok(file.keep()?.1)
}
