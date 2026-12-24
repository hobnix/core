//! `numfmt --to=iec`: a size as the plan of an image shows it, `4.4G` for 4.7 billion bytes.

const UNITS: [&str; 9] = ["", "K", "M", "G", "T", "P", "E", "Z", "Y"];

/// The size in the largest binary unit that keeps it under 1024, rounded up (away from zero) to one decimal below 10 and to a whole number
/// from 10 on; below 1024 the number itself.
pub(super) fn iec(bytes: u64) -> String {
    if bytes < 1024 {
        return bytes.to_string();
    }
    // tenths of the unit, rounded up, in whole numbers: no floating point
    let mut unit = 0_usize;
    let mut whole = u128::from(bytes);
    let mut divisor: u128 = 1;
    while whole >= 1024 && unit + 1 < UNITS.len() {
        divisor *= 1024;
        whole = u128::from(bytes) / divisor;
        unit += 1;
    }
    let value = u128::from(bytes);
    let tenths = (value * 10).div_ceil(divisor);
    let (shown, unit) = if tenths < 100 {
        (format!("{}.{}", tenths / 10, tenths % 10), unit)
    } else {
        let rounded = value.div_ceil(divisor);
        if rounded >= 1024 && unit + 1 < UNITS.len() {
            // rounding up reached the next unit
            ("1.0".to_string(), unit + 1)
        } else {
            (rounded.to_string(), unit)
        }
    };
    format!("{shown}{}", UNITS.get(unit).copied().unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::iec;

    #[test]
    fn a_size_is_shown_as_numfmt_shows_it() {
        for (bytes, text) in [
            (0, "0"),
            (1023, "1023"),
            (1024, "1.0K"),
            (1025, "1.1K"),
            (10239, "10K"),
            (10240, "10K"),
            (10241, "11K"),
            (4_700_000_000, "4.4G"),
            (1_048_575, "1.0M"),
            (1_048_576, "1.0M"),
        ] {
            assert_eq!(iec(bytes), text, "{bytes}");
        }
    }
}
