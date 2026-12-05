// SPDX-FileCopyrightText: 2026 Arthur Jean
// SPDX-License-Identifier: GPL-3.0-or-later

//! The icons the interface draws, compiled into the binary.
//!
//! GPUI reaches an SVG through one interface only, [`gpui::AssetSource`], and
//! the path it resolves is a plain string looked up while painting. A wrong
//! path is therefore a silently missing icon, not a compile error: `Svg::paint`
//! logs the miss and draws nothing. Two things push that failure back to build
//! time. The bytes are embedded with `include_bytes!`, so a moved file stops the
//! build, and the only way to name an icon is [`Icon`], so a caller cannot spell
//! a path at all.
//!
//! Embedding also keeps the binary self-contained, which the packaged install
//! needs: the upstream GPUI example reads assets from `CARGO_MANIFEST_DIR` at
//! runtime, which is a developer's checkout and not a deployed program.

use std::borrow::Cow;

use anyhow::Result;
use gpui::{AssetSource, SharedString};

/// An icon this interface can draw.
///
/// The enum is the whole vocabulary: [`Assets`] resolves nothing else, so an
/// icon exists here or it cannot be requested.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    /// The mark on the chosen row of a menu.
    Check,
    /// The up-and-down chevron at the right edge of a select trigger.
    Selector,
    /// Monitoring, in the rail.
    ChartLine,
    /// Cooling, in the rail.
    Snowflake,
    /// Lighting, in the rail.
    Bulb,
    /// Settings, at the foot of the rail.
    Settings,
    /// `Back to the app`, at the head of the Settings navigation.
    ArrowLeft,
    /// The Service page of Settings.
    Server,
    /// The Devices page of Settings.
    Cpu,
    /// The Diagnostics page of Settings.
    FileExport,
    /// The About page of Settings, and a note that informs.
    InfoCircle,
    /// A note that warns, and the offline banner of the rail.
    AlertTriangle,
    /// The dim end of a brightness slider.
    SunLow,
    /// The bright end of one.
    SunHigh,
    /// The pump.
    Droplet,
    /// The fan.
    Propeller,
    /// The coolant temperature.
    Temperature,
    /// Minimize, in the title bar.
    WindowMinimize,
    /// Maximize, in the title bar.
    WindowMaximize,
    /// Restore a maximized window, in the title bar.
    WindowRestore,
    /// Close, in the title bar.
    WindowClose,
    /// The update button when a check is what a click does.
    Refresh,
    /// The update button when a download is what a click does.
    Download,
    /// The update button when a restart is what a click does.
    RotateClockwise,
}

impl Icon {
    pub const ALL: [Icon; 24] = [
        Self::Check,
        Self::Selector,
        Self::ChartLine,
        Self::Snowflake,
        Self::Bulb,
        Self::Settings,
        Self::ArrowLeft,
        Self::Server,
        Self::Cpu,
        Self::FileExport,
        Self::InfoCircle,
        Self::AlertTriangle,
        Self::SunLow,
        Self::SunHigh,
        Self::Droplet,
        Self::Propeller,
        Self::Temperature,
        Self::WindowMinimize,
        Self::WindowMaximize,
        Self::WindowRestore,
        Self::WindowClose,
        Self::Refresh,
        Self::Download,
        Self::RotateClockwise,
    ];

    /// The asset path GPUI resolves for this icon.
    pub fn path(self) -> &'static str {
        match self {
            Self::Check => "icons/check.svg",
            Self::Selector => "icons/selector.svg",
            Self::ChartLine => "icons/chart-line.svg",
            Self::Snowflake => "icons/snowflake.svg",
            Self::Bulb => "icons/bulb.svg",
            Self::Settings => "icons/settings.svg",
            Self::ArrowLeft => "icons/arrow-left.svg",
            Self::Server => "icons/server.svg",
            Self::Cpu => "icons/cpu.svg",
            Self::FileExport => "icons/file-export.svg",
            Self::InfoCircle => "icons/info-circle.svg",
            Self::AlertTriangle => "icons/alert-triangle.svg",
            Self::SunLow => "icons/sun-low.svg",
            Self::SunHigh => "icons/sun-high.svg",
            Self::Droplet => "icons/droplet.svg",
            Self::Propeller => "icons/propeller.svg",
            Self::Temperature => "icons/temperature.svg",
            Self::WindowMinimize => "icons/caption/minus-sign.svg",
            Self::WindowMaximize => "icons/caption/square.svg",
            Self::WindowRestore => "icons/caption/copy-01.svg",
            Self::WindowClose => "icons/caption/cancel-01.svg",
            Self::Refresh => "icons/refresh.svg",
            Self::Download => "icons/download.svg",
            Self::RotateClockwise => "icons/rotate-clockwise.svg",
        }
    }
}

/// Every asset the interface can name, with the bytes it resolves to.
///
/// Tabler Icons, MIT, recorded in `REUSE.toml` and kept byte-identical to
/// upstream so the annotation there stays checkable against the source. The
/// four caption glyphs under `icons/caption/` are Hugeicons, MIT as well, and
/// the same files Paneflow draws its caption buttons with, named after their
/// Hugeicons icon.
const ASSETS: &[(&str, &[u8])] = &[
    (
        "icons/check.svg",
        include_bytes!("../assets/icons/check.svg"),
    ),
    (
        "icons/selector.svg",
        include_bytes!("../assets/icons/selector.svg"),
    ),
    (
        "icons/chart-line.svg",
        include_bytes!("../assets/icons/chart-line.svg"),
    ),
    (
        "icons/snowflake.svg",
        include_bytes!("../assets/icons/snowflake.svg"),
    ),
    ("icons/bulb.svg", include_bytes!("../assets/icons/bulb.svg")),
    (
        "icons/settings.svg",
        include_bytes!("../assets/icons/settings.svg"),
    ),
    (
        "icons/arrow-left.svg",
        include_bytes!("../assets/icons/arrow-left.svg"),
    ),
    (
        "icons/server.svg",
        include_bytes!("../assets/icons/server.svg"),
    ),
    ("icons/cpu.svg", include_bytes!("../assets/icons/cpu.svg")),
    (
        "icons/file-export.svg",
        include_bytes!("../assets/icons/file-export.svg"),
    ),
    (
        "icons/info-circle.svg",
        include_bytes!("../assets/icons/info-circle.svg"),
    ),
    (
        "icons/alert-triangle.svg",
        include_bytes!("../assets/icons/alert-triangle.svg"),
    ),
    (
        "icons/droplet.svg",
        include_bytes!("../assets/icons/droplet.svg"),
    ),
    (
        "icons/propeller.svg",
        include_bytes!("../assets/icons/propeller.svg"),
    ),
    (
        "icons/temperature.svg",
        include_bytes!("../assets/icons/temperature.svg"),
    ),
    (
        "icons/sun-low.svg",
        include_bytes!("../assets/icons/sun-low.svg"),
    ),
    (
        "icons/sun-high.svg",
        include_bytes!("../assets/icons/sun-high.svg"),
    ),
    (
        "icons/refresh.svg",
        include_bytes!("../assets/icons/refresh.svg"),
    ),
    (
        "icons/download.svg",
        include_bytes!("../assets/icons/download.svg"),
    ),
    (
        "icons/rotate-clockwise.svg",
        include_bytes!("../assets/icons/rotate-clockwise.svg"),
    ),
    (
        "icons/caption/minus-sign.svg",
        include_bytes!("../assets/icons/caption/minus-sign.svg"),
    ),
    (
        "icons/caption/square.svg",
        include_bytes!("../assets/icons/caption/square.svg"),
    ),
    (
        "icons/caption/copy-01.svg",
        include_bytes!("../assets/icons/caption/copy-01.svg"),
    ),
    (
        "icons/caption/cancel-01.svg",
        include_bytes!("../assets/icons/caption/cancel-01.svg"),
    ),
];

/// The interface face, Geist, in the three weights the interface sets.
///
/// Compiled in for the same reason the icons are, and handed to the text system
/// rather than to [`Assets`]: GPUI resolves a family by name from the fonts it
/// was given, not from a path. OFL 1.1, recorded in `REUSE.toml`, and taken
/// byte-identical from the copies Paneflow bundles.
pub const FONTS: [&[u8]; 3] = [
    include_bytes!("../assets/fonts/Geist-Regular.ttf"),
    include_bytes!("../assets/fonts/Geist-Medium.ttf"),
    include_bytes!("../assets/fonts/Geist-SemiBold.ttf"),
];

/// Register [`FONTS`] with the window's text system.
pub fn load_fonts(cx: &gpui::App) -> Result<()> {
    cx.text_system()
        .add_fonts(FONTS.iter().map(|bytes| Cow::Borrowed(*bytes)).collect())
}

/// The application's compiled-in asset source.
pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        Ok(ASSETS
            .iter()
            .find(|(name, _)| *name == path)
            .map(|(_, bytes)| Cow::Borrowed(*bytes)))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let prefix = path.trim_end_matches('/');
        Ok(ASSETS
            .iter()
            .filter_map(|(name, _)| name.strip_prefix(prefix))
            .map(|name| SharedString::from(name.trim_start_matches('/').to_string()))
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_resolves_to_an_svg_that_is_compiled_in() {
        // The path is resolved while painting, so a name with no bytes behind
        // it is an icon that quietly fails to draw. Asserting it here is what
        // keeps that from reaching the screen.
        for icon in Icon::ALL {
            let bytes = Assets
                .load(icon.path())
                .expect("loading a compiled-in asset cannot fail")
                .unwrap_or_else(|| panic!("{} resolves to nothing", icon.path()));
            let text = String::from_utf8_lossy(&bytes);
            assert!(text.contains("<svg"), "{} is not an SVG", icon.path());
            // Tabler strokes its icons and leaves the fill empty. GPUI renders
            // the file to an alpha mask and tints it with the element's text
            // color, so a file that painted its own fill would ignore the
            // theme; `currentColor` is what keeps the theme in charge.
            assert!(
                text.contains("stroke=\"currentColor\""),
                "{} does not follow the current color",
                icon.path()
            );
        }
    }

    #[test]
    fn an_unknown_path_resolves_to_nothing_rather_than_an_error() {
        assert!(
            Assets
                .load("icons/does-not-exist.svg")
                .expect("a miss is not a failure")
                .is_none()
        );
        assert_eq!(
            Assets.list("icons").expect("listing cannot fail").len(),
            Icon::ALL.len()
        );
    }
}
