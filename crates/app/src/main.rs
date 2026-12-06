// SPDX-FileCopyrightText: 2026 Arthur Jean
// SPDX-License-Identifier: GPL-3.0-or-later

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

//! The GPUI client.
//!
//! It opens one window, asks the daemon what the machine exposes and renders
//! the four destinations. It never writes to hardware itself: every control it
//! offers is gated on a capability the daemon confirmed.

use std::process::ExitCode;

use gpui::{AppContext, Application, Bounds, WindowBounds, WindowOptions, px, size};
use kori_app::assets::Assets;
use kori_app::feed::Feed;
use kori_app::icon_cache;
use kori_app::offline::NoNetwork;
use kori_app::shell::{Shell, key_bindings};
use kori_app::startup::{
    EXIT_AFTER_FIRST_FRAME_ENV, StartupTrace, detect_backend_from_env, is_enabled,
};
use kori_app::theme::{APP_ID, PRODUCT_NAME, opening_size};
use kori_core::ipc::socket_path_from_env;

fn main() -> ExitCode {
    let trace = StartupTrace::start();

    // The backend is checked before GPUI initializes, so a headless or broken
    // session produces a diagnostic instead of a panic inside the graphics
    // stack.
    let backend = match detect_backend_from_env() {
        Ok(backend) => backend,
        Err(error) => {
            eprintln!("{PRODUCT_NAME}: {error}");
            return ExitCode::FAILURE;
        }
    };

    // A failure deeper in the stack still reaches the operator as one line
    // naming the backend, rather than an unwinding panic message.
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        eprintln!(
            "{PRODUCT_NAME}: the {} backend failed during initialization. \
             Check that a compositor is running and that a Vulkan driver is installed. \
             Details: {info}",
            backend.name()
        );
        default_hook(info);
    }));

    // An index an earlier tarball install left in the user's icon theme can
    // hide the packaged icon; see `kori_app::icon_cache`. It is a file read of
    // a few hundred bytes, done before the window exists so the desktop picks
    // up the repair at the next login.
    for theme in icon_cache::user_themes_from_env() {
        match icon_cache::repair(&theme, APP_ID) {
            Ok(Some(removed)) => eprintln!(
                "{PRODUCT_NAME}: removed {}, which listed an icon that no longer exists; \
                 the icon appears at the next login",
                removed.display()
            ),
            Ok(None) => {}
            Err(error) => eprintln!(
                "{PRODUCT_NAME}: could not check the icon index in {}: {error}",
                theme.display()
            ),
        }
    }

    // The worker subscribes to the daemon's stream at its own cadence and
    // wakes the window when a push lands, so the interface never repaints on a
    // timer of its own, and the interval is also how long it waits between two
    // attempts to reach a daemon that is not answering.
    let socket = socket_path_from_env();
    let (feed, notifications) = Feed::spawn(
        socket,
        std::time::Duration::from_millis(kori_core::telemetry::SAMPLE_INTERVAL_MS),
    );
    let exit_after_first_frame = is_enabled(EXIT_AFTER_FIRST_FRAME_ENV);

    // GPUI ships an HTTP client whether or not an application wants one.
    // Replacing it with a refusing client makes the local-only guarantee a
    // property of the binary rather than a promise about call sites.
    Application::new()
        // Icons are compiled in, so the window draws the same whether it runs
        // from a checkout or from an installed package.
        .with_assets(Assets)
        .with_http_client(std::sync::Arc::new(NoNetwork))
        .run(move |cx| {
            cx.bind_keys(key_bindings());
            // A face that failed to register is not a reason to refuse to
            // start: the text system falls back to the platform face, and the
            // window still says everything it has to.
            if let Err(error) = kori_app::assets::load_fonts(cx) {
                eprintln!("{PRODUCT_NAME}: the bundled interface face did not load: {error}");
            }

            let display = cx.primary_display().map(|display| display.bounds().size);
            let bounds = Bounds::centered(None, opening_size(display), cx);
            let window = cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    // What a compositor matches against the desktop entry to
                    // find the icon and to group the window. Without it the
                    // toplevel carries no id at all, so the shell falls back to
                    // a generic icon whatever is installed under hicolor.
                    app_id: Some(APP_ID.to_owned()),
                    // The window draws its own caption bar, its own frame and
                    // its own resize band: see `kori_app::window_chrome`. The
                    // title is still declared, because that is what a task
                    // switcher and a window list read.
                    window_decorations: Some(gpui::WindowDecorations::Client),
                    titlebar: Some(gpui::TitlebarOptions {
                        title: Some(PRODUCT_NAME.into()),
                        appears_transparent: true,
                        ..Default::default()
                    }),
                    // Below this the rail and the work surface cannot both hold
                    // their minimum widths.
                    window_min_size: Some(size(px(760.0), px(520.0))),
                    ..Default::default()
                },
                |window, cx| {
                    cx.new(|cx| {
                        Shell::new(
                            feed,
                            notifications,
                            kori_app::update::UpdaterSetup::from_env(),
                            kori_app::update::Motion::from_desktop(),
                            window,
                            cx,
                        )
                    })
                },
            );

            match window {
                Ok(handle) => {
                    cx.activate(true);
                    // Timed on the frame the compositor actually presents, not on
                    // the internal draw `open_window` performs before returning.
                    let _ = handle.update(cx, move |_, window, _| {
                        window.on_next_frame(move |_, cx| {
                            trace.first_frame(backend);
                            if exit_after_first_frame {
                                cx.quit();
                            }
                        });
                    });
                }
                Err(error) => {
                    eprintln!(
                        "{PRODUCT_NAME}: the {} backend could not open a window: {error}",
                        backend.name()
                    );
                    cx.quit();
                }
            }
        });

    ExitCode::SUCCESS
}
