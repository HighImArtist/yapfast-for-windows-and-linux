//! The overlay's window on Linux: a surface of the compositor's own overlay
//! layer (wlr-layer-shell, as KDE Plasma, Hyprland and Sway have it; GNOME has
//! none) that takes no clicks or keys, so nothing is injected into a game.

use std::os::fd::AsFd;
use std::os::unix::fs::FileExt;
use std::sync::OnceLock;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

use cosmic_text::{FontSystem, SwashCache};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{
    wl_buffer, wl_compositor, wl_region, wl_registry, wl_shm, wl_shm_pool, wl_surface,
};
use wayland_client::{Connection, Dispatch, EventQueue, QueueHandle, delegate_noop};
use wayland_protocols_wlr::layer_shell::v1::client::{
    zwlr_layer_shell_v1::{self, Layer, ZwlrLayerShellV1},
    zwlr_layer_surface_v1::{self, Anchor, KeyboardInteractivity, ZwlrLayerSurfaceV1},
};

use super::{Canvas, MARGIN, Painter, Shown, paint};

/// Whether the desktop can show an overlay, asked once.
pub fn supported() -> bool {
    static SUPPORTED: OnceLock<bool> = OnceLock::new();
    *SUPPORTED.get_or_init(|| {
        Connection::connect_to_env()
            .ok()
            .and_then(|connection| registry_queue_init::<State>(&connection).ok())
            .is_some_and(|(globals, _)| {
                globals.contents().with_list(|list| {
                    list.iter()
                        .any(|global| global.interface == "zwlr_layer_shell_v1")
                })
            })
    })
}

#[derive(Default)]
struct State {
    /// The size the compositor last asked for, once it has.
    configured: bool,
    /// The compositor took the surface away.
    closed: bool,
}

struct Window {
    surface: wl_surface::WlSurface,
    layer: ZwlrLayerSurfaceV1,
    size: (usize, usize),
    corner: usize,
}

impl Window {
    fn destroy(self) {
        self.layer.destroy();
        self.surface.destroy();
    }
}

pub(super) fn run(receive: mpsc::Receiver<Shown>) -> Result<(), Box<dyn std::error::Error>> {
    let connection = Connection::connect_to_env()?;
    let (globals, mut queue) = registry_queue_init::<State>(&connection)?;
    let handle = queue.handle();
    let compositor: wl_compositor::WlCompositor = globals.bind(&handle, 4..=6, ())?;
    let shm: wl_shm::WlShm = globals.bind(&handle, 1..=1, ())?;
    let shell: ZwlrLayerShellV1 = globals.bind(&handle, 1..=4, ())?;
    let mut state = State::default();
    let mut window: Option<Window> = None;
    let mut painter: Option<Painter> = None;
    loop {
        let next = if window.is_some() {
            match receive.recv_timeout(Duration::from_millis(250)) {
                Ok(shown) => Some(shown),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => break,
            }
        } else {
            match receive.recv() {
                Ok(shown) => Some(shown),
                Err(_) => break,
            }
        };
        // Releases of drawn buffers, and the surface closing.
        queue.roundtrip(&mut state)?;
        if state.closed {
            state.closed = false;
            if let Some(window) = window.take() {
                window.destroy();
            }
        }
        let Some(mut shown) = next else { continue };
        while let Ok(later) = receive.try_recv() {
            shown = later;
        }
        let (speakers, corner) = shown;
        if speakers.is_empty() {
            if let Some(window) = window.take() {
                window.destroy();
            }
            queue.roundtrip(&mut state)?;
            continue;
        }
        let painter = painter.get_or_insert_with(|| Painter {
            fonts: FontSystem::new(),
            cache: SwashCache::new(),
        });
        let canvas = paint(painter, &speakers, corner % 2 == 1);
        let size = (canvas.width, canvas.height);
        if window
            .as_ref()
            .is_some_and(|window| window.corner != corner)
            && let Some(window) = window.take()
        {
            window.destroy();
        }
        if window.is_none() {
            state.configured = false;
            let surface = compositor.create_surface(&handle, ());
            let layer = shell.get_layer_surface(
                &surface,
                None,
                Layer::Overlay,
                "yapfast-voice".into(),
                &handle,
                (),
            );
            layer.set_anchor(anchor(corner));
            layer.set_margin(MARGIN, MARGIN, MARGIN, MARGIN);
            layer.set_keyboard_interactivity(KeyboardInteractivity::None);
            // No clicks: an empty input region lets them reach the game.
            let region = compositor.create_region(&handle, ());
            surface.set_input_region(Some(&region));
            region.destroy();
            layer.set_size(size.0 as u32, size.1 as u32);
            surface.commit();
            window = Some(Window {
                surface,
                layer,
                size,
                corner,
            });
            wait_configured(&mut queue, &mut state)?;
        }
        let Some(window) = window.as_mut() else {
            continue;
        };
        if window.size != size {
            window.size = size;
            window.layer.set_size(size.0 as u32, size.1 as u32);
            window.surface.commit();
            queue.roundtrip(&mut state)?;
        }
        let buffer = buffer(&shm, &canvas, &handle)?;
        window.surface.attach(Some(&buffer), 0, 0);
        window
            .surface
            .damage_buffer(0, 0, size.0 as i32, size.1 as i32);
        window.surface.commit();
        connection.flush()?;
    }
    if let Some(window) = window {
        window.destroy();
        connection.flush()?;
    }
    Ok(())
}

fn wait_configured(
    queue: &mut EventQueue<State>,
    state: &mut State,
) -> Result<(), wayland_client::DispatchError> {
    for _ in 0..10 {
        if state.configured || state.closed {
            break;
        }
        queue.roundtrip(state)?;
    }
    Ok(())
}

fn anchor(corner: usize) -> Anchor {
    let side = if corner % 2 == 1 {
        Anchor::Right
    } else {
        Anchor::Left
    };
    let edge = if corner >= 2 {
        Anchor::Bottom
    } else {
        Anchor::Top
    };
    side | edge
}

/// The canvas in shared memory, as the compositor reads it.
fn buffer(
    shm: &wl_shm::WlShm,
    canvas: &Canvas,
    handle: &QueueHandle<State>,
) -> std::io::Result<wl_buffer::WlBuffer> {
    let folder = std::env::var_os("XDG_RUNTIME_DIR")
        .map_or_else(std::env::temp_dir, std::path::PathBuf::from);
    let file = tempfile::tempfile_in(folder)?;
    let bytes: Vec<u8> = canvas
        .pixels
        .iter()
        .flat_map(|pixel| pixel.to_le_bytes())
        .collect();
    file.write_all_at(&bytes, 0)?;
    let (width, height) = (canvas.width as i32, canvas.height as i32);
    let pool = shm.create_pool(file.as_fd(), bytes.len() as i32, handle, ());
    let buffer = pool.create_buffer(
        0,
        width,
        height,
        width * 4,
        wl_shm::Format::Argb8888,
        handle,
        (),
    );
    pool.destroy();
    Ok(buffer)
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(State: ignore wl_compositor::WlCompositor);
delegate_noop!(State: ignore wl_shm::WlShm);
delegate_noop!(State: ignore wl_shm_pool::WlShmPool);
delegate_noop!(State: ignore wl_surface::WlSurface);
delegate_noop!(State: ignore wl_region::WlRegion);

impl Dispatch<wl_buffer::WlBuffer, ()> for State {
    fn event(
        _: &mut Self,
        buffer: &wl_buffer::WlBuffer,
        event: wl_buffer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_buffer::Event::Release = event {
            buffer.destroy();
        }
    }
}

impl Dispatch<ZwlrLayerShellV1, ()> for State {
    fn event(
        _: &mut Self,
        _: &ZwlrLayerShellV1,
        _: zwlr_layer_shell_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwlrLayerSurfaceV1, ()> for State {
    fn event(
        state: &mut Self,
        layer: &ZwlrLayerSurfaceV1,
        event: zwlr_layer_surface_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            zwlr_layer_surface_v1::Event::Configure { serial, .. } => {
                layer.ack_configure(serial);
                state.configured = true;
            }
            zwlr_layer_surface_v1::Event::Closed => state.closed = true,
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use yapfast_iced::OverlaySpeaker;

    fn person(name: &str, speaking: bool, muted: bool) -> OverlaySpeaker {
        OverlaySpeaker {
            name: name.into(),
            speaking,
            muted,
            deafened: false,
        }
    }

    /// Against a compositor with layer-shell, such as KWin:
    /// `dbus-run-session -- kwin_wayland --virtual --no-lockscreen --socket yapfast-test`
    /// and this with `WAYLAND_DISPLAY=yapfast-test`. Keep `dbus-run-session`:
    /// a second KWin on the desktop's own bus switches off its shortcuts,
    /// Alt+Tab too, when it closes. Stop it with
    /// `pkill -f 'socket yapfast-test'`; killing `dbus-run-session` leaves it
    /// running.
    #[test]
    #[ignore = "needs a compositor with layer-shell"]
    fn shows_moves_and_hides_on_a_compositor() {
        assert!(supported(), "no layer-shell here");
        let (send, receive) = mpsc::channel::<Shown>();
        let thread = std::thread::spawn(move || run(receive).map_err(|error| error.to_string()));
        for shown in [
            (vec![person("Maya", false, false)], 0),
            // A longer list resizes it; another corner makes it anew.
            (
                vec![person("Maya", true, false), person("Theo", false, true)],
                0,
            ),
            (vec![person("Maya", true, false)], 3),
            (vec![], 3),
            (vec![person("Theo", false, false)], 1),
        ] {
            send.send(shown).unwrap();
            std::thread::sleep(Duration::from_millis(600));
        }
        drop(send);
        thread.join().unwrap().unwrap();
    }
}
