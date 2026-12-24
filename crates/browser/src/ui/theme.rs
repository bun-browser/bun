use base64::{engine::general_purpose::STANDARD, Engine};
use bun_core::settings::{normalize_accent_color, PastelMode, SurfaceStyle, UiState};
use std::{fmt::Write, sync::LazyLock};

pub const PRESETS: [&str; 8] = [
    "#9db8ff", "#b9a4ff", "#ffa6c9", "#ffbe98", "#9fe0bd", "#8fd6e8", "#ff9fa8", "#ecd08f",
];

type Color = [f64; 3];
const DARK: Color = [29., 24., 48.];
const WHITE: Color = [255., 255., 255.];

fn hex([r, g, b]: Color) -> String {
    format!(
        "#{:02x}{:02x}{:02x}",
        r.round() as u8,
        g.round() as u8,
        b.round() as u8
    )
}

fn mix(a: Color, b: Color, t: f64) -> Color {
    std::array::from_fn(|i| a[i] * t + b[i] * (1. - t))
}

fn luminance(color: Color) -> f64 {
    let [r, g, b] = color.map(|v| {
        let c = v / 255.;
        if c <= 0.03928 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    });
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

fn contrast(a: Color, b: Color) -> f64 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

pub fn surface(style: SurfaceStyle) -> &'static str {
    match style {
        SurfaceStyle::Matte => "matte",
        SurfaceStyle::Glass => "glass",
        SurfaceStyle::Pastel => "pastel",
        SurfaceStyle::Ribbed => "ribbed",
    }
}

fn accent(ui: &UiState) -> Color {
    let color = normalize_accent_color(&ui.accent_color);
    let accent =
        [1, 3, 5].map(|i| u8::from_str_radix(&color[i..i + 2], 16).unwrap_or_default() as f64);
    if ui.surface_style == SurfaceStyle::Pastel && ui.pastel_mode == PastelMode::Light {
        mix(accent, DARK, 0.72)
    } else {
        accent
    }
}

// Approximate the --chrome-panel gradient at the two ends of the page.
// Only the narrow antialiased edge needs a color; the shell paints the rest.
pub fn corner_colors(ui: &UiState) -> [[u8; 3]; 2] {
    let fill = accent(ui);
    let stops = match ui.surface_style {
        SurfaceStyle::Matte => [([23., 26., 39.], 0.075), ([18., 20., 29.], 0.03)],
        SurfaceStyle::Glass => [([22., 28., 44.], 0.17), ([13., 16., 27.], 0.04)],
        SurfaceStyle::Ribbed => [([34., 36., 48.], 0.075), ([25., 27., 35.], 0.03)],
        SurfaceStyle::Pastel if ui.pastel_mode == PastelMode::Light => {
            [([251., 242., 238.], 0.125), ([242., 228., 228.], 0.07)]
        }
        SurfaceStyle::Pastel => [([49., 41., 63.], 0.09), ([34., 28., 44.], 0.05)],
    };
    stops.map(|(base, weight)| mix(fill, base, weight).map(|v| v.round() as u8))
}

pub fn properties(ui: &UiState) -> String {
    let pastel = ui.surface_style == SurfaceStyle::Pastel;
    let light = pastel && ui.pastel_mode == PastelMode::Light;
    let fill = accent(ui);
    let ink = if contrast(fill, [16., 18., 26.]) >= contrast(fill, WHITE) {
        "#10121a"
    } else {
        "#ffffff"
    };
    let background = if light {
        [251., 245., 241.]
    } else if pastel {
        [35., 29., 46.]
    } else {
        [18., 19., 26.]
    };
    let mut text = fill;
    for _ in 0..24 {
        if contrast(text, background) >= 4.6 {
            break;
        }
        text = mix(text, if light { DARK } else { WHITE }, 0.85);
    }
    format!("--accent:{};--accent-ink:{ink};--accent-text:{};--sidebar-w:{}px;--toolbar-h:{}px;--tab-h:{}px;",
        hex(fill),hex(text),ui.sidebar_width,ui.toolbar_height,ui.tab_height)
}

macro_rules! image {
    ($name:ident,$path:literal) => {
        pub static $name: LazyLock<String> = LazyLock::new(|| {
            format!(
                "data:image/png;base64,{}",
                STANDARD.encode(include_bytes!(concat!("../../../../assets/", $path)))
            )
        });
    };
}
image!(ICON, "bun-icon.png");
image!(LOGO, "bun-logo.png");
image!(BTC, "support/bitcoin-qr.png");
image!(ETH, "support/ethereum-qr.png");
image!(USDT_BEP20, "support/usdt-bep20-qr.png");

pub static FONTS: LazyLock<String> = LazyLock::new(|| {
    let mut result = String::new();
    for (font,range) in [
        (include_bytes!("../../../../assets/fonts/rubik-latin-ext.woff2").as_slice(),
         "U+0100-02BA,U+02BD-02C5,U+02C7-02CC,U+02CE-02D7,U+02DD-02FF,U+0304,U+0308,U+0329,U+1D00-1DBF,U+1E00-1E9F,U+1EF2-1EFF,U+2020,U+20A0-20AB,U+20AD-20C4,U+2113,U+2C60-2C7F,U+A720-A7FF"),
        (include_bytes!("../../../../assets/fonts/rubik-cyrillic-ext.woff2").as_slice(),
         "U+0460-052F,U+1C80-1C8A,U+20B4,U+2DE0-2DFF,U+A640-A69F,U+FE2E-FE2F"),
        (include_bytes!("../../../../assets/fonts/rubik-cyrillic.woff2").as_slice(),
         "U+0301,U+0400-045F,U+0490-0491,U+04B0-04B1,U+2116"),
        (include_bytes!("../../../../assets/fonts/rubik-latin.woff2").as_slice(),
         "U+0000-00FF,U+0131,U+0152-0153,U+02BB-02BC,U+02C6,U+02DA,U+02DC,U+0304,U+0308,U+0329,U+2000-206F,U+20AC,U+2122,U+2191,U+2193,U+2212,U+2215,U+FEFF,U+FFFD"),
    ] {
        write!(&mut result,"@font-face{{font-family:Rubik;font-style:normal;font-weight:300 700;font-display:swap;src:url('data:font/woff2;base64,{}') format('woff2');unicode-range:{range}}}",STANDARD.encode(font)).unwrap();
    }
    result
});
