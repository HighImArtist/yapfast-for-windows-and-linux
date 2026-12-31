use crate::Renderer;
use crate::core::image::{self, Renderer as _};
use crate::core::renderer::Renderer as _;
use crate::core::{Color, Font, Image, Pixels, Point, Rectangle, Size};
use crate::graphics::{Viewport, futures::futures::executor::block_on};

fn renderer() -> Renderer {
    crate::set_enabled(true);
    block_on(<Renderer as crate::core::renderer::Headless>::new(
        Font::DEFAULT,
        Pixels(16.0),
        None,
    ))
    .expect("graphics adapter")
}

fn frame(width: u32, height: u32, pixel: [u8; 4]) -> Image {
    Image::new(image::Handle::from_rgba(
        width,
        height,
        pixel.repeat((width * height) as usize),
    ))
}

#[test]
#[ignore = "requires a graphics adapter"]
fn reuse_is_per_source_and_releases_absent_sources() {
    let renderer = renderer();
    let device = &renderer.engine.device;
    let pipeline = &renderer.engine.image_pipeline;
    let mut cache =
        super::Cache::new(pipeline.backend, pipeline.texture_layout.clone());
    let mut encoder = device.create_command_encoder(&Default::default());
    let mut belt = crate::staging::Belt::new(1024);
    let a = frame(64, 4, [255, 0, 0, 255]);
    let b = frame(64, 4, [0, 255, 0, 255]);
    let first = cache
        .upload(device, &mut encoder, &mut belt, 1, &a.handle)
        .unwrap()
        .1
        .clone();
    let second_source = cache
        .upload(device, &mut encoder, &mut belt, 2, &b.handle)
        .unwrap()
        .1
        .clone();
    assert_ne!(first, second_source);
    cache.trim();
    let updated = cache
        .upload(device, &mut encoder, &mut belt, 1, &b.handle)
        .unwrap()
        .1;
    assert_eq!(&first, updated);
    assert_eq!(cache.sources[&1].frame, Some(b.handle.id()));
    cache.trim();
    assert!(!cache.sources.contains_key(&2));

    let resized = frame(61, 5, [0, 0, 255, 255]);
    let resized = cache
        .upload(device, &mut encoder, &mut belt, 1, &resized.handle)
        .unwrap()
        .1;
    assert_ne!(&first, resized);
    cache.trim();
    cache.trim();
    assert!(cache.sources.is_empty());
}

#[test]
#[ignore = "requires a graphics adapter"]
fn video_frames_render_in_order_and_replace_the_texture_on_resize() {
    let mut renderer = renderer();
    let size = Size::new(24, 16);
    let viewport = Viewport::with_physical_size(size, 1.0);
    let bounds = Rectangle::new(Point::ORIGIN, Size::new(24.0, 16.0));
    let clip = Rectangle::new(Point::new(0.0, 0.0), Size::new(12.0, 16.0));
    let right = Rectangle::new(Point::new(12.0, 0.0), Size::new(12.0, 16.0));
    let red = [255, 0, 0, 255];
    let green = [0, 255, 0, 255];
    let blue = [0, 0, 255, 255];
    let black = [0, 0, 0, 255];

    // Odd widths exercise row padding. Redraw one frame, update its pixels
    // at the same size, then resize and evict each source independently.
    let first = frame(9, 7, red);
    for (left, expected, show_right) in [
        (Some(first.clone()), red, true),
        (Some(first), red, true),
        (Some(frame(9, 7, green)), green, true),
        (Some(frame(13, 5, blue)), blue, false),
        (None, black, false),
        (Some(frame(9, 7, red)), red, false),
    ] {
        renderer.reset(bounds);
        if let Some(left) = left {
            renderer.draw_video(1, left, bounds, clip);
        }
        if show_right {
            renderer.draw_video(2, frame(5, 3, blue), right, right);
        }
        let rgba = renderer.screenshot(&viewport, Color::BLACK);
        let pixel = |x: usize, y: usize| &rgba[(y * 24 + x) * 4..][..4];
        assert_eq!(pixel(6, 8), &expected);
        assert_eq!(pixel(18, 8), if show_right { &blue } else { &black });
    }
}

/// Six flat colours, each written the four ways a stream may name, come out
/// as they went in.
#[test]
#[ignore = "requires a graphics adapter"]
fn packed_video_shows_the_colours_it_names() {
    let mut renderer = renderer();
    let viewport = Viewport::with_physical_size(Size::new(8, 8), 1.0);
    let bounds = Rectangle::new(Point::ORIGIN, Size::new(8.0, 8.0));
    for colour in 0..4u8 {
        let (kr, kb) = if colour & 1 == 1 {
            (0.2126, 0.0722)
        } else {
            (0.299, 0.114)
        };
        for rgb in [
            [255u8, 0, 0],
            [0, 255, 0],
            [0, 0, 255],
            [64, 64, 64],
            [224, 172, 105],
            [200, 200, 200],
        ] {
            let [r, g, b] = rgb.map(f64::from);
            let y = kr * r + (1.0 - kr - kb) * g + kb * b;
            let (u, v) = (
                (b - y) / (2.0 * (1.0 - kb)),
                (r - y) / (2.0 * (1.0 - kr)),
            );
            let [y, u, v] = if colour & 2 == 2 {
                [y, 128.0 + u, 128.0 + v]
            } else {
                [
                    16.0 + y * 219.0 / 255.0,
                    128.0 + u * 224.0 / 255.0,
                    128.0 + v * 224.0 / 255.0,
                ]
            }
            .map(|n| n.round().clamp(0.0, 255.0) as u8);
            let mut pixels = vec![y; 64];
            for _ in 0..4 {
                pixels.extend([[u; 4], [v; 4]].concat());
            }
            pixels.push(colour);
            renderer.reset(bounds);
            renderer.draw_video(
                1,
                Image::new(image::Handle::from_rgba(8, 8, pixels)),
                bounds,
                bounds,
            );
            let shown = renderer.screenshot(&viewport, Color::BLACK);
            let shown = &shown[(4 * 8 + 4) * 4..][..3];
            assert!(
                shown.iter().zip(rgb).all(|(a, b)| a.abs_diff(b) <= 3),
                "colour {colour}: {rgb:?} shown as {shown:?}"
            );
        }
    }
}

#[test]
#[ignore = "requires a graphics adapter and measures performance"]
fn compare_video_atlas_and_texture_uploads() {
    use std::time::Instant;

    let size = Size::new(640, 360);
    let viewport = Viewport::with_physical_size(size, 1.0);
    let bounds = Rectangle::new(Point::ORIGIN, Size::new(640.0, 360.0));
    for (width, height) in [(1920, 1080), (3840, 2160)] {
        let frames: Vec<_> = [[255, 0, 0, 255], [0, 255, 0, 255]]
            .into_iter()
            .map(|pixel| match frame(width, height, pixel).handle {
                image::Handle::Rgba { pixels, .. } => pixels,
                _ => unreachable!(),
            })
            .collect();
        for run in 0..3 {
            let order = if run % 2 == 0 {
                [false, true]
            } else {
                [true, false]
            };
            for video in order {
                let mut renderer = renderer();
                let device = renderer.engine.device.clone();
                let surface = device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("video benchmark render target"),
                    size: wgpu::Extent3d {
                        width: size.width,
                        height: size.height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: renderer.engine.format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                    view_formats: &[],
                });
                let view = surface.create_view(&Default::default());
                let mut submit_times = Vec::new();
                let mut frame_times = Vec::new();
                for i in 0..70 {
                    let image = Image::new(image::Handle::from_rgba(
                        width,
                        height,
                        frames[i % 2].clone(),
                    ));
                    renderer.reset(bounds);
                    if video {
                        renderer.draw_video(1, image, bounds, bounds);
                    } else {
                        renderer.draw_image(image, bounds, bounds);
                    }
                    let start = Instant::now();
                    let submission = renderer.present(
                        Some(Color::BLACK),
                        renderer.engine.format,
                        &view,
                        &viewport,
                    );
                    let submit = start.elapsed();
                    let _ = device
                        .poll(wgpu::PollType::Wait {
                            submission_index: Some(submission),
                            timeout: None,
                        })
                        .unwrap();
                    if i >= 10 {
                        submit_times.push(submit.as_secs_f64() * 1000.0);
                        frame_times
                            .push(start.elapsed().as_secs_f64() * 1000.0);
                    }
                }
                submit_times.sort_by(f64::total_cmp);
                frame_times.sort_by(f64::total_cmp);
                let variant = if video { "texture" } else { "atlas" };
                println!(
                    "{width}x{height} {variant} run {}: submit median {:.3} ms, p95 {:.3} ms; complete median {:.3} ms, p95 {:.3} ms",
                    run + 1,
                    submit_times[30],
                    submit_times[56],
                    frame_times[30],
                    frame_times[56]
                );
                if let Some(report) = device.generate_allocator_report() {
                    let image_bytes: u64 = report
                        .allocations
                        .iter()
                        .filter(|alloc| {
                            matches!(
                                alloc.name.as_str(),
                                "iced_wgpu video frame"
                                    | "iced_wgpu::image texture atlas"
                            )
                        })
                        .map(|alloc| alloc.size)
                        .sum();
                    println!(
                        "{width}x{height} {variant} run {}: live image texture bytes {image_bytes}",
                        run + 1
                    );
                }
            }
        }
    }
}

#[cfg(feature = "web-colors")]
#[test]
#[ignore = "requires a graphics adapter"]
fn yuv_and_rgba_can_alternate_at_one_size() {
    let mut renderer = renderer();
    let viewport = Viewport::with_physical_size(Size::new(16, 16), 1.0);
    let bounds = Rectangle::new(Point::ORIGIN, Size::new(16.0, 16.0));
    let mut planes = vec![82u8; 16 * 16];
    for _ in 0..8 {
        planes.extend([90; 8]);
        planes.extend([240; 8]);
    }
    let red = Image::new(image::Handle::from_rgba(16, 16, planes));
    for (image, expected) in [
        (red.clone(), [255u8, 0, 0]),
        (frame(16, 16, [0, 255, 0, 255]), [0, 255, 0]),
        (red, [255, 0, 0]),
    ] {
        renderer.reset(bounds);
        renderer.draw_video(1, image, bounds, bounds);
        let pixels = renderer.screenshot(&viewport, Color::BLACK);
        for pixel in pixels.chunks_exact(4) {
            assert!(
                (0..3).all(|i| pixel[i].abs_diff(expected[i]) <= 3),
                "{pixel:?}"
            );
        }
    }
}
