# Yapfast's iced_winit

iced_winit 0.14.1 from crates.io under its original MIT licence, with two
patches: a frame-rate cap (`src/frame_limit.rs`, `Window::request_redraw`
in `src/window.rs`, and who asks it in `src/lib.rs`), and a line in the log
when the desktop refuses to move the window (`Action::Drag` in `src/lib.rs`).
