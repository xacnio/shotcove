use gpui::{App, Asset, ImageCacheError, ImageSource, RenderImage, Window};
use std::future::Future;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::SystemTime,
};

pub fn decode(path: &Path) -> anyhow::Result<image::DynamicImage> {
    let bytes = std::fs::read(path)?;
    decode_bytes(&bytes)
}

pub fn decode_bytes(bytes: &[u8]) -> anyhow::Result<image::DynamicImage> {
    match image::load_from_memory(bytes) {
        Ok(image) => Ok(image),
        #[cfg(windows)]
        Err(_) => crate::direct_link::wic_load_image(bytes),
        #[cfg(not(windows))]
        Err(error) => Err(error.into()),
    }
}

/// Image pixels.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Size(pub u32, pub u32);

impl Size {
    pub const CARD: Size = Size(384, 240);
}

/// JPEG copy of AVIF files.
fn is_avif(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("avif"))
}

/// Full image; AVIF prefers a JPEG copy over the system decoder.
pub fn decode_local(path: &Path, drive_size: u32) -> anyhow::Result<image::DynamicImage> {
    if is_avif(path) {
        if let Some(name) = path.file_name().and_then(|name| name.to_str()) {
            if let Ok(bytes) = std::fs::read(crate::pipeline::sidecar_path(name)?) {
                return decode_bytes(&bytes);
            }
            if let Some(id) = crate::engine::recorded(name) {
                if let Ok(bytes) =
                    crate::library::run(crate::library::save_sidecar(&id, name, drive_size))
                {
                    return decode_bytes(&bytes);
                }
            }
        }
    }
    decode(path)
}

/// Center-crops to the box shape, so cards can round the image itself.
fn cover(image: image::DynamicImage, size: Size) -> image::DynamicImage {
    let (width, height) = (image.width().max(1), image.height().max(1));
    let (across, down) = (u64::from(size.0.max(1)), u64::from(size.1.max(1)));
    let (kept_width, kept_height) = if u64::from(width) * down > u64::from(height) * across {
        ((u64::from(height) * across / down) as u32, height)
    } else {
        (width, (u64::from(width) * down / across) as u32)
    };
    let (kept_width, kept_height) = (kept_width.max(1), kept_height.max(1));
    let image = image.crop_imm(
        (width - kept_width) / 2,
        (height - kept_height) / 2,
        kept_width,
        kept_height,
    );
    let scale = (size.0 as f32 / image.width().max(1) as f32)
        .max(size.1 as f32 / image.height().max(1) as f32);
    if scale >= 1. {
        return image;
    }
    image.thumbnail_exact(
        ((image.width() as f32 * scale).round() as u32).max(1),
        ((image.height() as f32 * scale).round() as u32).max(1),
    )
}

fn render(image: image::DynamicImage) -> Arc<RenderImage> {
    let mut pixels = image.into_rgba8();
    for pixel in pixels.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Arc::new(RenderImage::new(vec![image::Frame::new(pixels)]))
}

type LocalKey = (PathBuf, Option<SystemTime>, Size);

/// Decoded pictures GPUI keeps, so they can be dropped again.
#[derive(Clone, PartialEq, Debug)]
enum Key {
    Card(LocalKey),
    Full(PathBuf),
    Drive(String, u32),
}

impl Key {
    fn is_large(&self) -> bool {
        matches!(self, Key::Full(_)) || matches!(self, Key::Drive(_, size) if *size > 480)
    }

    fn forget(&self, window: &mut Window, cx: &mut App) {
        match self {
            Key::Card(key) => forget::<Thumbnail>(key, window, cx),
            Key::Full(path) => forget::<Full>(path, window, cx),
            Key::Drive(id, size) => forget::<DriveThumbnail>(&(id.clone(), *size), window, cx),
        }
    }
}

fn forget<A>(source: &A::Source, window: &mut Window, cx: &mut App)
where
    A: Asset<Output = Result<Arc<RenderImage>, ImageCacheError>>,
{
    if let Some(Ok(image)) = window.get_asset::<A>(source, cx) {
        cx.drop_image(image, Some(window));
    }
    cx.remove_asset::<A>(source);
}

const CARD_BUDGET: usize = 128 * 1024 * 1024;
/// Previews are megabytes each.
const LARGE_BUDGET: usize = 64 * 1024 * 1024;

/// Least recently drawn first, with byte sizes.
#[derive(Default)]
struct Recent {
    order: Vec<(Key, usize)>,
    total: usize,
}

impl Recent {
    /// Marks as used and returns evictions.
    fn touch(&mut self, key: &Key, bytes: usize, budget: usize) -> Vec<Key> {
        match self.order.iter().rposition(|(other, _)| other == key) {
            Some(at) => {
                let entry = self.order.remove(at);
                self.order.push(entry);
            }
            None => {
                self.order.push((key.clone(), bytes));
                self.total += bytes;
            }
        }
        let mut dropped = Vec::new();
        while self.total > budget && self.order.len() > 1 {
            let (key, bytes) = self.order.remove(0);
            self.total -= bytes;
            dropped.push(key);
        }
        dropped
    }

    fn clear(&mut self) -> Vec<Key> {
        self.total = 0;
        self.order.drain(..).map(|(key, _)| key).collect()
    }
}

/// Cards and previews, so a preview cannot push the grid out.
static RECENT: std::sync::LazyLock<std::sync::Mutex<[Recent; 2]>> =
    std::sync::LazyLock::new(Default::default);

fn keep(key: &Key, image: &RenderImage, window: &mut Window, cx: &mut App) {
    let size = image.size(0);
    let bytes = (i32::from(size.width) * i32::from(size.height) * 4) as usize;
    let large = key.is_large();
    let budget = if large { LARGE_BUDGET } else { CARD_BUDGET };
    let dropped = RECENT.lock().unwrap()[usize::from(large)].touch(key, bytes, budget);
    for old in dropped {
        old.forget(window, cx);
    }
}

/// Drops every decoded picture. They load again when next drawn.
pub fn release(window: &mut Window, cx: &mut App) {
    let dropped: Vec<Key> = RECENT
        .lock()
        .unwrap()
        .iter_mut()
        .flat_map(Recent::clear)
        .collect();
    for key in dropped {
        key.forget(window, cx);
    }
    window.refresh();
}

fn cached<A>(source: A::Source, key: Key) -> ImageSource
where
    A: Asset<Output = Result<Arc<RenderImage>, ImageCacheError>>,
    A::Source: Send + Sync + 'static,
{
    ImageSource::Custom(Arc::new(move |window, cx| {
        let loaded = window.use_asset::<A>(&source, cx);
        if let Some(Ok(image)) = &loaded {
            keep(&key, image, window, cx);
        }
        loaded
    }))
}

pub fn source(path: PathBuf, modified: Option<SystemTime>, size: Size) -> ImageSource {
    let key = (path, modified, size);
    cached::<Thumbnail>(key.clone(), Key::Card(key))
}

struct Thumbnail;

impl Asset for Thumbnail {
    type Source = LocalKey;
    type Output = Result<Arc<RenderImage>, ImageCacheError>;

    fn load(
        (path, _, size): Self::Source,
        _: &mut App,
    ) -> impl Future<Output = Self::Output> + Send + 'static {
        async move {
            static DECODERS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(3);
            let _permit = DECODERS
                .acquire()
                .await
                .expect("thumbnail semaphore remains open");
            Ok(render(cover(decode_local(&path, size.0)?, size)))
        }
    }
}

pub fn full_source(path: PathBuf) -> ImageSource {
    cached::<Full>(path.clone(), Key::Full(path))
}

struct Full;

impl Asset for Full {
    type Source = PathBuf;
    type Output = Result<Arc<RenderImage>, ImageCacheError>;

    fn load(
        path: Self::Source,
        _: &mut App,
    ) -> impl Future<Output = Self::Output> + Send + 'static {
        async move { Ok(render(decode_local(&path, 1600)?)) }
    }
}

pub fn drive_source(id: String, size: u32) -> ImageSource {
    cached::<DriveThumbnail>((id.clone(), size), Key::Drive(id, size))
}

struct DriveThumbnail;

impl Asset for DriveThumbnail {
    type Source = (String, u32);
    type Output = Result<Arc<RenderImage>, ImageCacheError>;

    fn load(
        (id, size): Self::Source,
        _: &mut App,
    ) -> impl Future<Output = Self::Output> + Send + 'static {
        async move {
            static DOWNLOADS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(3);
            let _permit = DOWNLOADS
                .acquire()
                .await
                .expect("download semaphore remains open");
            let bytes = crate::library::run(crate::library::drive_thumbnail(&id, size))?;
            let image = decode_bytes(&bytes)?;
            let image = if size <= 480 {
                cover(image, Size::CARD)
            } else {
                image
            };
            Ok(render(image))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_least_recently_drawn_pictures_are_dropped() {
        let key = |name: &str| Key::Full(PathBuf::from(name));
        let mut recent = Recent::default();
        assert!(recent.touch(&key("a"), 40, 100).is_empty());
        assert!(recent.touch(&key("b"), 40, 100).is_empty());
        assert!(recent.touch(&key("a"), 40, 100).is_empty());
        assert_eq!(recent.touch(&key("c"), 40, 100), [key("b")]);
        assert_eq!(recent.total, 80);
    }
}
