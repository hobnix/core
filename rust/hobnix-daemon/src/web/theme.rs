//! `/theme.css` and `/favicon.svg`: a port of `theme_tokens`, `theme_css`, `favicon_svg` and `valid_accent` of scripts/web-serve.py with
//! its numbers copied. Nocturne's accent ramp, converted once to OKLCH: another accent keeps the lightness steps and the relative chroma
//! of this ramp and takes its own hue. The float steps are those of Python (`**` is `pow`, `round` rounds half to even), so the bytes are
//! the same (tests/web-skeleton-test.py compares their hashes).

use std::fmt::Write as _;

/// `DEFAULT_ACCENT` of web-serve.py, and the accent of the reference ramp.
pub(crate) const DEFAULT_ACCENT: &str = "#9184d9";

/// `REF_RAMP`, in Python's order.
const REF_RAMP: [(u16, &str); 9] = [
    (100, "#f5f4ff"),
    (200, "#e7e5fe"),
    (300, "#d2cefd"),
    (400, "#b5abfc"),
    (500, "#968ae0"),
    (600, "#796cbf"),
    (700, "#5d5294"),
    (800, "#423a6a"),
    (900, "#2b2741"),
];

/// `REF_SECTION`, in Python's order.
const REF_SECTION: [(&str, &str); 3] = [
    ("section", "#262a60"),
    ("section-glow", "#353b80"),
    ("section-ghost", "#4c5397"),
];

/// `valid_accent`: `#` and six hex digits.
pub(crate) fn valid_accent(value: &str) -> bool {
    value.len() == 7
        && value
            .strip_prefix('#')
            .is_some_and(|digits| digits.bytes().all(|byte| byte.is_ascii_hexdigit()))
}

fn lin(value: f64) -> f64 {
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

fn gam(value: f64) -> f64 {
    if value <= 0.003_130_8 {
        12.92 * value
    } else {
        1.055 * value.powf(1.0 / 2.4) - 0.055
    }
}

/// One channel of `#rrggbb` (the caller checked the text with [`valid_accent`]).
fn channel(hex: &str, at: usize) -> f64 {
    let digits = hex.get(at..at + 2).unwrap_or("00");
    f64::from(u8::from_str_radix(digits, 16).unwrap_or_default())
}

/// Python's `x % 360` for a float: the sign of the divisor.
fn python_mod(x: f64, divisor: f64) -> f64 {
    let rest = x % divisor;
    if rest.abs() > 0.0 && (rest < 0.0) != (divisor < 0.0) {
        rest + divisor
    } else {
        rest
    }
}

/// `hex_to_oklch`: lightness, chroma and hue in degrees.
fn hex_to_oklch(hex: &str) -> (f64, f64, f64) {
    let (red, green, blue) = (
        lin(channel(hex, 1) / 255.0),
        lin(channel(hex, 3) / 255.0),
        lin(channel(hex, 5) / 255.0),
    );
    let long = (0.412_221_470_8 * red + 0.536_332_536_3 * green + 0.051_445_992_9 * blue).cbrt();
    let medium = (0.211_903_498_2 * red + 0.680_699_545_1 * green + 0.107_396_956_6 * blue).cbrt();
    let short = (0.088_302_461_9 * red + 0.281_718_837_6 * green + 0.629_978_700_5 * blue).cbrt();
    let lightness = 0.210_454_255_3 * long + 0.793_617_785_0 * medium - 0.004_072_046_8 * short;
    let axis_a = 1.977_998_495_1 * long - 2.428_592_205_0 * medium + 0.450_593_709_9 * short;
    let axis_b = 0.025_904_037_1 * long + 0.782_771_766_2 * medium - 0.808_675_766_0 * short;
    (
        lightness,
        axis_a.hypot(axis_b),
        python_mod(axis_b.atan2(axis_a).to_degrees(), 360.0),
    )
}

/// `oklch_to_rgb`: linear sRGB, possibly outside 0..1.
fn oklch_to_rgb(lightness: f64, chroma: f64, hue: f64) -> [f64; 3] {
    let (axis_a, axis_b) = (
        chroma * hue.to_radians().cos(),
        chroma * hue.to_radians().sin(),
    );
    let long = (lightness + 0.396_337_777_4 * axis_a + 0.215_803_757_3 * axis_b).powf(3.0);
    let medium = (lightness - 0.105_561_345_8 * axis_a - 0.063_854_172_8 * axis_b).powf(3.0);
    let short = (lightness - 0.089_484_177_5 * axis_a - 1.291_485_548_0 * axis_b).powf(3.0);
    [
        4.076_741_662_1 * long - 3.307_711_591_3 * medium + 0.230_969_929_2 * short,
        -1.268_438_004_6 * long + 2.609_757_401_1 * medium - 0.341_319_396_5 * short,
        -0.004_196_086_3 * long - 0.703_418_614_7 * medium + 1.707_614_701_0 * short,
    ]
}

/// `oklch_to_hex`: too saturated for sRGB takes chroma away until it fits (keeps lightness and hue).
fn oklch_to_hex(lightness: f64, chroma: f64, hue: f64) -> String {
    let mut chroma = chroma;
    let mut tries = 0;
    // Python tries 40 times and keeps the last colour, fitting or not
    let rgb = loop {
        let rgb = oklch_to_rgb(lightness, chroma, hue);
        tries += 1;
        if tries == 40
            || rgb
                .iter()
                .all(|channel| (-0.0005..=1.0005).contains(channel))
        {
            break rgb;
        }
        chroma *= 0.95;
    };
    let mut out = String::from("#");
    for value in rgb {
        let scaled = (gam(value.clamp(0.0, 1.0)).clamp(0.0, 1.0) * 255.0).round_ties_even();
        // a whole number in 0..=255 after the clamps, found without a cast that could cut it
        let byte = (0..=u8::MAX)
            .find(|n| (f64::from(*n) - scaled).abs() < 0.5)
            .unwrap_or_default();
        // writing to a String cannot fail
        let _written = write!(out, "{byte:02x}");
    }
    out
}

/// `theme_tokens`: the custom properties that depend on the accent, in Python's order. The default accent gives the design's own values.
fn theme_tokens(accent: &str) -> Vec<(String, String)> {
    let mut tokens = Vec::new();
    if !valid_accent(accent) || accent.to_ascii_lowercase() == DEFAULT_ACCENT {
        tokens.push(("--color-accent".to_string(), DEFAULT_ACCENT.to_string()));
        for (step, hex) in REF_RAMP {
            tokens.push((format!("--color-accent-{step}"), hex.to_string()));
        }
        for (name, hex) in REF_SECTION {
            tokens.push((format!("--color-{name}"), hex.to_string()));
        }
        return tokens;
    }
    let accent = accent.to_ascii_lowercase();
    let (_, c_ref, h_ref) = hex_to_oklch(DEFAULT_ACCENT);
    let (_, c_user, h_user) = hex_to_oklch(&accent);
    let scale = if c_ref.abs() > 0.0 {
        c_user / c_ref
    } else {
        1.0
    };
    let derive = |hex: &str| {
        let (lightness, chroma, hue) = hex_to_oklch(hex);
        oklch_to_hex(
            lightness,
            chroma * scale,
            python_mod(hue - h_ref + h_user, 360.0),
        )
    };
    tokens.push(("--color-accent".to_string(), accent.clone()));
    for (step, hex) in REF_RAMP {
        tokens.push((format!("--color-accent-{step}"), derive(hex)));
    }
    for (name, hex) in REF_SECTION {
        tokens.push((format!("--color-{name}"), derive(hex)));
    }
    tokens
}

/// `theme_css`: the tokens as one `:root` rule.
pub(crate) fn theme_css(accent: &str) -> String {
    let mut body = String::new();
    for (name, value) in theme_tokens(accent) {
        // writing to a String cannot fail
        let _written = writeln!(body, "  {name}: {value};");
    }
    format!(":root {{\n{body}}}\n")
}

/// `favicon_svg`: the mark (web/src/ui/Logo.svelte) with the accent; the ring follows the browser's light or dark.
pub(crate) fn favicon_svg(accent: &str) -> String {
    let accent = if valid_accent(accent) {
        accent.to_ascii_lowercase()
    } else {
        DEFAULT_ACCENT.to_string()
    };
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 100 100\" width=\"64\" height=\"64\">\
         <style>.r{{stroke:#17161d}}@media (prefers-color-scheme:dark){{.r{{stroke:#f1f0f6}}}}</style>\
         <circle class=\"r\" cx=\"50\" cy=\"50\" r=\"38\" fill=\"none\" stroke-width=\"6\"/>\
         <path d=\"M36.5 33.5 L63.5 66.5 M50 50 L36.5 66.5\" fill=\"none\" stroke=\"{accent}\" stroke-width=\"7\"/></svg>"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_accent_is_a_hash_and_six_hex_digits() {
        assert!(valid_accent("#4F46e5"));
        for bad in [
            "",
            "4f46e5",
            "#4f46e",
            "#4f46e5 ",
            "#4f46g5",
            "not a colour",
        ] {
            assert!(!valid_accent(bad), "{bad}");
        }
    }

    #[test]
    fn the_default_and_an_invalid_accent_give_the_design_values() {
        let css = theme_css("not a colour");
        assert_eq!(css, theme_css("#9184D9"));
        assert!(
            css.starts_with(
                ":root {\n  --color-accent: #9184d9;\n  --color-accent-100: #f5f4ff;\n"
            )
        );
        assert!(css.ends_with("  --color-section-ghost: #4c5397;\n}\n"));
        assert_eq!(favicon_svg("bad"), favicon_svg(DEFAULT_ACCENT));
    }

    #[test]
    fn another_accent_takes_its_own_hue() {
        let css = theme_css("#E11D48");
        assert!(css.contains("  --color-accent: #e11d48;\n"));
        assert_eq!(css.lines().count(), 15);
        assert!(favicon_svg("#E11D48").contains("stroke=\"#e11d48\""));
        assert!((python_mod(-30.0, 360.0) - 330.0).abs() < 1e-9);
    }
}
