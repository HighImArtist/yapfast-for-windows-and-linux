//! The in-game overlay: who is in your call and who is speaking, in a corner
//! of the screen, above fullscreen games, taking no clicks or keys. A thread of
//! its own draws it, only when what it shows changes. The drawing is here; the
//! window is each system's own.

use std::sync::Mutex;
use std::sync::mpsc::{self, Sender};

use cosmic_text::{Attrs, Buffer, FontSystem, Metrics, Shaping, SwashCache, Weight};
use yapfast_iced::OverlaySpeaker;

#[cfg_attr(target_os = "linux", path = "overlay/linux.rs")]
#[cfg_attr(windows, path = "overlay/windows.rs")]
mod window;

pub use window::supported;

/// What the overlay should show, and in which corner.
pub(super) type Shown = (Vec<OverlaySpeaker>, usize);

/// The most people shown.
const MOST: usize = 12;
const ROW: usize = 34;
const GAP: usize = 4;
/// The distance from the screen's edges.
pub(super) const MARGIN: i32 = 16;
/// A name is cut to this many characters.
const NAME: usize = 24;

/// Shows `speakers` in `corner` (0 top left, 1 top right, 2 bottom left,
/// 3 bottom right), or hides the overlay when there are none.
pub fn show(speakers: &[OverlaySpeaker], corner: usize) {
    static SENDER: Mutex<Option<Sender<Shown>>> = Mutex::new(None);
    static LAST: Mutex<Option<Shown>> = Mutex::new(None);
    let shown: Shown = (speakers.iter().take(MOST).cloned().collect(), corner);
    let mut last = LAST.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if last.as_ref() == Some(&shown) || (last.is_none() && shown.0.is_empty()) {
        return;
    }
    *last = Some(shown.clone());
    let mut sender = SENDER
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    // A thread that lost its window is started again for the next call.
    if sender
        .as_ref()
        .is_some_and(|sender| sender.send(shown.clone()).is_ok())
    {
        return;
    }
    let (send, receive) = mpsc::channel();
    let _ = send.send(shown);
    *sender = Some(send);
    let spawned = std::thread::Builder::new()
        .name("yapfast-overlay".into())
        .spawn(move || {
            if let Err(error) = window::run(receive) {
                tracing::warn!(%error, "the in-game overlay stopped");
            }
        });
    if let Err(error) = spawned {
        tracing::warn!(%error, "could not start the in-game overlay");
    }
}

pub(super) struct Painter {
    pub(super) fonts: FontSystem,
    pub(super) cache: SwashCache,
}

/// Premultiplied ARGB pixels.
pub(super) struct Canvas {
    pub(super) width: usize,
    pub(super) height: usize,
    pub(super) pixels: Vec<u32>,
}

impl Canvas {
    /// Lays `rgb` over a pixel at `alpha` from 0 to 1.
    fn blend(&mut self, x: i32, y: i32, rgb: u32, alpha: f32) {
        if x < 0 || y < 0 || x as usize >= self.width || y as usize >= self.height {
            return;
        }
        let under = &mut self.pixels[y as usize * self.width + x as usize];
        let alpha = alpha.clamp(0.0, 1.0);
        let mix = |shift: u32, over: f32| {
            let below = ((*under >> shift) & 0xff) as f32;
            ((over * alpha + below * (1.0 - alpha)).round() as u32).min(255) << shift
        };
        let channel = |shift: u32| ((rgb >> shift) & 0xff) as f32;
        *under = mix(24, 255.0) | mix(16, channel(16)) | mix(8, channel(8)) | mix(0, channel(0));
    }

    /// Fills every pixel within `radius` of the segment from (x0, y) to
    /// (x1, y), smoothing the edge: a circle where the ends meet, else a
    /// pill. `hollow`, only that far in from the edge.
    fn pill(
        &mut self,
        (x0, x1, y): (f32, f32, f32),
        radius: f32,
        hollow: Option<f32>,
        rgb: u32,
        alpha: f32,
    ) {
        for py in (y - radius - 1.0) as i32..=(y + radius + 1.0) as i32 {
            for px in (x0 - radius - 1.0) as i32..=(x1 + radius + 1.0) as i32 {
                let (cx, cy) = (px as f32 + 0.5, py as f32 + 0.5);
                let distance = (cx - cx.clamp(x0, x1)).hypot(cy - y);
                let mut cover = (radius - distance + 0.5).clamp(0.0, 1.0);
                if let Some(width) = hollow {
                    cover *= (distance - (radius - width) + 0.5).clamp(0.0, 1.0);
                }
                if cover > 0.0 {
                    self.blend(px, py, rgb, alpha * cover);
                }
            }
        }
    }
}

/// One line of text, shaped, with its width.
fn line(fonts: &mut FontSystem, words: &str, size: f32) -> (Buffer, f32) {
    let mut buffer = Buffer::new(fonts, Metrics::new(size, size * 1.3));
    let attrs = Attrs::new().weight(Weight::SEMIBOLD);
    buffer.set_text(fonts, words, &attrs, Shaping::Advanced, None);
    buffer.shape_until_scroll(fonts, false);
    let width = buffer
        .layout_runs()
        .fold(0.0f32, |widest, run| widest.max(run.line_w));
    (buffer, width)
}

fn write(canvas: &mut Canvas, painter: &mut Painter, buffer: &Buffer, at: (i32, i32), alpha: f32) {
    buffer.draw(
        &mut painter.fonts,
        &mut painter.cache,
        cosmic_text::Color::rgb(0xff, 0xff, 0xff),
        |x, y, width, height, colour| {
            let rgb =
                u32::from(colour.r()) << 16 | u32::from(colour.g()) << 8 | u32::from(colour.b());
            let cover = f32::from(colour.a()) / 255.0;
            for dy in 0..height as i32 {
                for dx in 0..width as i32 {
                    canvas.blend(at.0 + x + dx, at.1 + y + dy, rgb, alpha * cover);
                }
            }
        },
    );
}

/// A colour of its own for each name's circle.
fn colour(name: &str) -> u32 {
    const COLOURS: [u32; 6] = [0x5865f2, 0xeb459e, 0xed7d31, 0x2d9c8f, 0x8e5bd9, 0x3b82c4];
    let sum = name.bytes().fold(0usize, |sum, byte| {
        sum.wrapping_mul(31).wrapping_add(usize::from(byte))
    });
    COLOURS[sum % COLOURS.len()]
}

/// A row for each person: their circle, ringed green while they speak, and
/// their name, on a dark pill that hugs the screen's side.
pub(super) fn paint(painter: &mut Painter, speakers: &[OverlaySpeaker], right: bool) -> Canvas {
    let lines: Vec<_> = speakers
        .iter()
        .map(|speaker| {
            let mut name: String = speaker.name.chars().take(NAME).collect();
            if speaker.name.chars().count() > NAME {
                name.push('…');
            }
            let (text, width) = line(&mut painter.fonts, &name, 13.0);
            let mark = if speaker.muted { 20.0 } else { 0.0 };
            (
                text,
                (ROW as f32 + 8.0 + width + 12.0 + mark).ceil() as usize,
            )
        })
        .collect();
    let width = lines.iter().map(|(_, width)| *width).max().unwrap_or(ROW);
    let height = speakers.len() * (ROW + GAP) - GAP;
    let mut canvas = Canvas {
        width,
        height,
        pixels: vec![0; width * height],
    };
    for (row, (speaker, (text, wide))) in speakers.iter().zip(&lines).enumerate() {
        let left = if right { width - wide } else { 0 } as f32;
        let middle = (row * (ROW + GAP)) as f32 + ROW as f32 / 2.0;
        let half = ROW as f32 / 2.0;
        // Quiet people stay readable but step back.
        let alpha = if speaker.speaking { 1.0 } else { 0.62 };
        canvas.pill(
            (left + half, left + *wide as f32 - half, middle),
            half,
            None,
            0x111214,
            if speaker.speaking { 0.9 } else { 0.66 },
        );
        let centre = (left + half, left + half, middle);
        canvas.pill(centre, 12.0, None, colour(&speaker.name), alpha);
        if speaker.speaking {
            canvas.pill(centre, 15.0, Some(2.0), 0x23a55a, 1.0);
        }
        let initial: String = speaker
            .name
            .chars()
            .take(1)
            .flat_map(char::to_uppercase)
            .collect();
        let (letter, wide_letter) = line(&mut painter.fonts, &initial, 12.0);
        let x = (left + half - wide_letter / 2.0).round() as i32;
        write(
            &mut canvas,
            painter,
            &letter,
            (x, (middle - 8.0) as i32),
            alpha,
        );
        let x = (left + ROW as f32 + 6.0) as i32;
        write(
            &mut canvas,
            painter,
            text,
            (x, (middle - 9.0) as i32),
            alpha,
        );
        if speaker.muted {
            // A red dot with a bar through it: muted, or deafened with a
            // second bar.
            let x = left + *wide as f32 - 17.0;
            canvas.pill((x, x, middle), 7.0, None, 0xf23f43, alpha);
            let bars: &[f32] = if speaker.deafened {
                &[-2.5, 2.5]
            } else {
                &[0.0]
            };
            for bar in bars {
                canvas.pill((x - 4.0, x + 4.0, middle + bar), 1.0, None, 0xffffff, alpha);
            }
        }
    }
    canvas
}

#[cfg(test)]
mod tests {
    use super::*;

    fn person(name: &str, speaking: bool, muted: bool) -> OverlaySpeaker {
        OverlaySpeaker {
            name: name.into(),
            speaking,
            muted,
            deafened: false,
        }
    }

    #[test]
    fn draws_a_row_for_each_person() {
        let mut painter = Painter {
            fonts: FontSystem::new(),
            cache: SwashCache::new(),
        };
        let people = [person("Maya", true, false), person("Theo", false, true)];
        let canvas = paint(&mut painter, &people, false);
        assert_eq!(canvas.height, 2 * ROW + GAP);
        // The gap between the rows stays clear.
        let gap = &canvas.pixels[(ROW + 1) * canvas.width..][..canvas.width];
        assert!(gap.iter().all(|pixel| pixel >> 24 == 0));
        // The speaker's ring is green.
        let ring = canvas.pixels[(ROW / 2 - 14) * canvas.width + ROW / 2];
        assert!((ring >> 8) & 0xff > (ring >> 16) & 0xff, "{ring:08x}");
        // For a look at it: YAPFAST_OVERLAY_PICTURE=out.ppm.
        if let Some(path) = std::env::var_os("YAPFAST_OVERLAY_PICTURE") {
            let mut picture = format!("P6 {} {} 255\n", canvas.width, canvas.height).into_bytes();
            for pixel in &canvas.pixels {
                // Over a game's mid grey.
                let under = 255 - (pixel >> 24);
                for shift in [16, 8, 0] {
                    let value = ((pixel >> shift) & 0xff) + 90 * under / 255;
                    picture.push(value.min(255) as u8);
                }
            }
            std::fs::write(path, picture).unwrap();
        }
    }
}
