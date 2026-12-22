//! GPUI images for a desktop monitor. Cached tiles are sampled only at device-aligned 1:1.

use crate::{
    geometry::Rect,
    rfb::{Framebuffer, Screen},
};
use gpui::{point, px, size, Bounds, Corners, Pixels, RenderImage, Window};
use std::sync::{Arc, OnceLock};

const EDGE: u32 = 256;

#[derive(Clone)]
pub(crate) enum MonitorImage {
    Full(Arc<RenderImage>),
    Grid(Arc<Grid>),
}

pub(crate) struct Grid {
    size: (u32, u32),
    pieces: Vec<(Screen, Arc<RenderImage>)>,
    full: OnceLock<Arc<RenderImage>>,
}

pub(crate) enum StagedImage {
    Full((u32, u32), Vec<u8>),
    Grid((u32, u32), Vec<(Screen, StagedPiece)>),
}

pub(crate) enum StagedPiece {
    Reuse(Arc<RenderImage>),
    Pixels(Vec<u8>),
}

pub(crate) fn make_image(w: u32, h: u32, bgra: Vec<u8>) -> Option<Arc<RenderImage>> {
    let buf = image::RgbaImage::from_raw(w, h, bgra)?;
    Some(Arc::new(RenderImage::new(smallvec::smallvec![
        image::Frame::new(buf)
    ])))
}

/// Use the same picture geometry for the cached and full-image paths.
pub(crate) fn device_aligned(rect: Rect, scale: f32, dimensions: (u32, u32)) -> bool {
    let close = |a: f32, b: f32| (a - b).abs() < 0.001;
    let (x, y) = (rect.x * scale, rect.y * scale);
    dimensions.0 > 0
        && dimensions.1 > 0
        && close(rect.w * scale, dimensions.0 as f32)
        && close(rect.h * scale, dimensions.1 as f32)
        && close(x, x.round())
        && close(y, y.round())
}

fn intersects(a: Screen, b: Screen) -> bool {
    a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
}

pub(crate) fn affected(rect: Screen, damage: &[Screen]) -> bool {
    damage.iter().any(|&d| intersects(rect, d))
}

/// Copy only changed grid cells under the framebuffer lock. Adjacent edits coalesce
/// when they hit the same cell. Dense cell coverage uses a single monitor image.
pub(crate) fn stage(
    frame: &Framebuffer,
    rect: Screen,
    previous: Option<&MonitorImage>,
    damage: Option<&[Screen]>,
    tiled: bool,
) -> (StagedImage, usize) {
    let dimensions = (rect.w, rect.h);
    let full = || {
        let pixels = frame.crop(rect);
        let bytes = pixels.len();
        (StagedImage::Full(dimensions, pixels), bytes)
    };
    if !tiled || (rect.w <= EDGE && rect.h <= EDGE) {
        return full();
    }
    let grid = match (previous, damage) {
        (Some(MonitorImage::Grid(grid)), Some(damage)) if grid.size == dimensions => {
            Some((grid, damage))
        }
        _ => None,
    };
    let cells = (0..rect.h).step_by(EDGE as usize).flat_map(|y| {
        (0..rect.w).step_by(EDGE as usize).map(move |x| Screen {
            x,
            y,
            w: EDGE.min(rect.w - x),
            h: EDGE.min(rect.h - y),
        })
    });
    let global = |cell: Screen| Screen {
        x: rect.x + cell.x,
        y: rect.y + cell.y,
        ..cell
    };
    if let Some(damage) = damage {
        let dirty_pixels: u64 = cells
            .clone()
            .filter(|&cell| affected(global(cell), damage))
            .map(|cell| u64::from(cell.w) * u64::from(cell.h))
            .sum();
        if dirty_pixels * 4 >= u64::from(rect.w) * u64::from(rect.h) * 3 {
            return full();
        }
    }
    let mut bytes = 0;
    let pieces = cells
        .enumerate()
        .map(|(index, cell)| {
            if let Some((grid, damage)) = grid {
                if !affected(global(cell), damage) {
                    return (cell, StagedPiece::Reuse(grid.pieces[index].1.clone()));
                }
            }
            let pixels = frame.crop(global(cell));
            bytes += pixels.len();
            (cell, StagedPiece::Pixels(pixels))
        })
        .collect();
    (StagedImage::Grid(dimensions, pieces), bytes)
}

impl StagedImage {
    pub(crate) fn build(self) -> Option<MonitorImage> {
        match self {
            Self::Full((w, h), pixels) => make_image(w, h, pixels).map(MonitorImage::Full),
            Self::Grid(size, staged) => {
                let mut pieces = Vec::with_capacity(staged.len());
                for (rect, piece) in staged {
                    let image = match piece {
                        StagedPiece::Reuse(image) => image,
                        StagedPiece::Pixels(pixels) => make_image(rect.w, rect.h, pixels)?,
                    };
                    pieces.push((rect, image));
                }
                Some(MonitorImage::Grid(Arc::new(Grid {
                    size,
                    pieces,
                    full: OnceLock::new(),
                })))
            }
        }
    }
}

impl MonitorImage {
    pub(crate) fn is_grid(&self) -> bool {
        matches!(self, Self::Grid(_))
    }

    /// A resize, scale change or preview can request a full image before the next tick.
    pub(crate) fn full(&self) -> Arc<RenderImage> {
        match self {
            Self::Full(image) => image.clone(),
            Self::Grid(grid) => grid
                .full
                .get_or_init(|| {
                    let (w, h) = grid.size;
                    let stride = w as usize * 4;
                    let mut pixels = vec![0; stride * h as usize];
                    for (rect, image) in &grid.pieces {
                        let row_bytes = rect.w as usize * 4;
                        for (row, source) in image
                            .as_bytes(0)
                            .unwrap()
                            .chunks_exact(row_bytes)
                            .enumerate()
                        {
                            let start = (rect.y as usize + row) * stride + rect.x as usize * 4;
                            pixels[start..start + row_bytes].copy_from_slice(source);
                        }
                    }
                    make_image(w, h, pixels).expect("grid fills the monitor")
                })
                .clone(),
        }
    }

    pub(crate) fn for_each(&self, mut visit: impl FnMut(&Arc<RenderImage>)) {
        match self {
            Self::Full(image) => visit(image),
            Self::Grid(grid) => {
                for (_, image) in &grid.pieces {
                    visit(image);
                }
                if let Some(image) = grid.full.get() {
                    visit(image);
                }
            }
        }
    }

    pub(crate) fn paint(&self, bounds: Bounds<Pixels>, window: &mut Window) {
        let paint = |bounds: Bounds<Pixels>, image, window: &mut Window| {
            let visible = bounds.intersect(&window.content_mask().bounds);
            if visible.size.width > px(0.) && visible.size.height > px(0.) {
                window.paint_image(bounds, bounds, Corners::default(), image, 0, false)
            } else {
                Ok(())
            }
        };
        if let Self::Grid(grid) = self {
            let scale = window.scale_factor();
            let rect = Rect {
                x: bounds.origin.x.into(),
                y: bounds.origin.y.into(),
                w: bounds.size.width.into(),
                h: bounds.size.height.into(),
            };
            if device_aligned(rect, scale, grid.size) {
                let painted = grid.pieces.iter().try_for_each(|(cell, image)| {
                    paint(
                        Bounds::new(
                            point(
                                bounds.origin.x + px(cell.x as f32 / scale),
                                bounds.origin.y + px(cell.y as f32 / scale),
                            ),
                            size(px(cell.w as f32 / scale), px(cell.h as f32 / scale)),
                        ),
                        image.clone(),
                        window,
                    )
                });
                if painted.is_ok() {
                    return;
                }
            }
        }
        if let Err(error) = paint(bounds, self.full(), window) {
            log::debug!("could not paint desktop image: {error:#}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{device_aligned, stage, MonitorImage, Rect};
    use crate::rfb::{Framebuffer, Screen};
    use std::sync::Arc;

    #[test]
    fn tile_damage_copies_only_changed_cells_and_dense_updates_use_full_images() {
        let mut frame = Framebuffer::default();
        frame.resize(1100, 600);
        let monitor = Screen {
            x: 27,
            y: 38,
            w: 1025,
            h: 513,
        };
        let (initial, bytes) = stage(&frame, monitor, None, None, true);
        assert_eq!(bytes, 1025 * 513 * 4);
        let initial = initial.build().unwrap();
        let edit = Screen {
            x: 27 + 300,
            y: 38 + 257,
            w: 1,
            h: 1,
        };
        let at = ((edit.y * frame.width + edit.x) * 4) as usize;
        frame.bgra[at] = 73;

        let (next, bytes) = stage(&frame, monitor, Some(&initial), Some(&[edit]), true);
        assert_eq!(bytes, 256 * 256 * 4);
        let next = next.build().unwrap();
        let (MonitorImage::Grid(initial_grid), MonitorImage::Grid(next_grid)) = (&initial, &next)
        else {
            panic!("sparse damage must use grid images");
        };
        let dirty = initial_grid
            .pieces
            .iter()
            .zip(&next_grid.pieces)
            .filter(|((_, before), (_, after))| !Arc::ptr_eq(before, after))
            .count();
        assert_eq!(dirty, 1);
        assert_eq!(next.full().as_bytes(0).unwrap(), frame.crop(monitor));

        let (dense, bytes) = stage(&frame, monitor, Some(&next), Some(&[monitor]), true);
        assert_eq!(bytes, 1025 * 513 * 4);
        let dense = dense.build().unwrap();
        assert!(!dense.is_grid());
        let (dense_again, _) = stage(&frame, monitor, Some(&dense), Some(&[monitor]), true);
        assert!(!dense_again.build().unwrap().is_grid());
        let (fractional, _) = stage(&frame, monitor, Some(&next), Some(&[edit]), false);
        assert_eq!(
            fractional.build().unwrap().full().as_bytes(0).unwrap(),
            frame.crop(monitor)
        );
    }

    #[test]
    fn fractional_scale_or_origin_uses_the_full_monitor_path() {
        let aligned = Rect {
            x: -13.5,
            y: 8.0,
            w: 960.0,
            h: 540.0,
        };
        assert!(device_aligned(aligned, 2.0, (1920, 1080)));
        assert!(!device_aligned(
            Rect {
                x: -13.25,
                ..aligned
            },
            2.0,
            (1920, 1080)
        ));
        assert!(!device_aligned(
            Rect {
                w: 1200.0,
                h: 675.0,
                ..aligned
            },
            2.0,
            (1920, 1080)
        ));
    }
}
