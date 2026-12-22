//! Saved screenshots: a small picture of each computer's screen, taken shortly after connecting,
//! shown in the boxes view while that computer is not connected. They are kept beside
//! settings.json, one PNG per connection.

use crate::desktop_tiles::{make_image, MonitorImage};
use gpui::RenderImage;
use std::collections::HashMap;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::Duration;

/// How long after connecting the screenshot is taken: the first pictures can be blank or partial.
pub const SHOT_DELAY: Duration = Duration::from_secs(2);

/// Largest saved size. The boxes are 244 wide, so this is sharp on high-density displays too.
const MAX_SIZE: (u32, u32) = (640, 400);

pub struct Shots {
    /// None: kept in memory only (tests).
    dir: Option<PathBuf>,
    images: HashMap<String, Arc<RenderImage>>,
    /// Replaced and removed pictures, for the window to free.
    retired: Vec<Arc<RenderImage>>,
    tx: Sender<(String, Vec<u8>)>,
    rx: Receiver<(String, Vec<u8>)>,
}

impl Shots {
    pub fn load<'a>(dir: Option<PathBuf>, ids: impl Iterator<Item = &'a str>) -> Self {
        let (tx, rx) = channel();
        let mut s = Self { dir, images: HashMap::new(), retired: vec![], tx, rx };
        for id in ids {
            let png = s.path(id).and_then(|p| std::fs::read(p).ok());
            if let Some(image) = png.and_then(|b| decode(&b)) {
                s.images.insert(id.to_string(), image);
            }
        }
        s
    }

    pub fn get(&self, id: &str) -> Option<&Arc<RenderImage>> {
        self.images.get(id)
    }

    /// Shrink and compress `picture` on another thread; `take_ready` hands over the result.
    pub(crate) fn capture(&self, id: &str, picture: MonitorImage) {
        let (id, tx) = (id.to_string(), self.tx.clone());
        std::thread::spawn(move || {
            if let Some(png) = encode(&picture.full()) {
                let _ = tx.send((id, png));
            }
        });
    }

    /// Screenshots finished since the last call. The caller stores the ones still wanted.
    pub fn take_ready(&self) -> Vec<(String, Vec<u8>)> {
        self.rx.try_iter().collect()
    }

    pub fn store(&mut self, id: &str, png: &[u8]) {
        let Some(image) = decode(png) else { return };
        self.retired.extend(self.images.insert(id.to_string(), image));
        if let Some(path) = self.path(id) {
            if let Err(e) = write_private(&path, png) {
                log::warn!("could not save the screenshot {}: {e}", path.display());
            }
        }
    }

    /// Forget a connection's screenshot, in memory and on disk.
    pub fn remove(&mut self, id: &str) {
        self.retired.extend(self.images.remove(id));
        if let Some(path) = self.path(id) {
            match std::fs::remove_file(&path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => log::warn!("could not delete the screenshot {}: {e}", path.display()),
                _ => {}
            }
        }
    }

    pub fn take_retired(&mut self) -> Vec<Arc<RenderImage>> {
        std::mem::take(&mut self.retired)
    }

    /// Ids come from connections.json, which people can edit: only plain ones become file names.
    fn path(&self, id: &str) -> Option<PathBuf> {
        let plain = !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        self.dir.as_ref().filter(|_| plain).map(|d| d.join(format!("{id}.png")))
    }
}

/// A BGRA picture as a PNG no larger than `MAX_SIZE`.
fn encode(picture: &RenderImage) -> Option<Vec<u8>> {
    let size = picture.size(0);
    let (w, h) = (size.width.0 as u32, size.height.0 as u32);
    let full: image::ImageBuffer<image::Rgba<u8>, &[u8]> = image::ImageBuffer::from_raw(w, h, picture.as_bytes(0)?)?;
    if w == 0 || h == 0 {
        return None;
    }
    let scale = (MAX_SIZE.0 as f32 / w as f32).min(MAX_SIZE.1 as f32 / h as f32).min(1.0);
    let small = image::imageops::thumbnail(&full, ((w as f32 * scale) as u32).max(1), ((h as f32 * scale) as u32).max(1));
    let rgb = image::RgbImage::from_fn(small.width(), small.height(), |x, y| {
        let [b, g, r, _] = small.get_pixel(x, y).0;
        image::Rgb([r, g, b])
    });
    let mut out = Cursor::new(vec![]);
    rgb.write_to(&mut out, image::ImageFormat::Png).ok()?;
    Some(out.into_inner())
}

fn decode(png: &[u8]) -> Option<Arc<RenderImage>> {
    let mut buf = image::load_from_memory_with_format(png, image::ImageFormat::Png).ok()?.into_rgba8();
    for p in buf.pixels_mut() {
        p.0.swap(0, 2);
    }
    make_image(buf.width(), buf.height(), buf.into_raw())
}

/// Write a file only this user can read: it shows what was on someone's screen.
fn write_private(path: &Path, data: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("png.tmp");
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(&tmp)?.write_all(data)?;
    std::fs::rename(tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screenshots_are_shrunk_saved_reloaded_and_removed() {
        let dir = std::env::temp_dir().join(format!("smm-shots-{}", std::process::id()));
        let mut s = Shots::load(Some(dir.clone()), std::iter::empty());
        // Blue, green, red, alpha: an orange-ish 1600x1000 screen.
        let picture = make_image(1600, 1000, [10, 120, 250, 255].repeat(1600 * 1000)).unwrap();
        s.store("c1", &encode(&picture).unwrap());
        s.store("../c2", &encode(&picture).unwrap());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "an odd id never becomes a path");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(dir.join("c1.png")).unwrap().permissions().mode() & 0o777, 0o600);
        }

        let mut back = Shots::load(Some(dir.clone()), ["c1", "c9"].into_iter());
        let image = back.get("c1").expect("reloaded");
        assert_eq!((image.size(0).width.0, image.size(0).height.0), (640, 400));
        assert_eq!(image.as_bytes(0).unwrap()[..4], [10, 120, 250, 255], "colours survive the round trip");
        assert!(back.get("c9").is_none());

        back.remove("c1");
        assert!(back.get("c1").is_none() && !dir.join("c1.png").exists());
        assert_eq!(back.take_retired().len(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }
}
