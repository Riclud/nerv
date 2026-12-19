/// A number the way `String(number)` prints it: plain digits between 1e-6
/// and 1e21, an exponent outside that, and the named values for the rest.
pub fn format_number(number: f64) -> String {
    if number.is_nan() {
        return String::from("NaN");
    }

    if number == 0.0 {
        return String::from("0");
    }

    if number.is_infinite() {
        return String::from(if number > 0.0 {
            "Infinity"
        } else {
            "-Infinity"
        });
    }

    let abs = number.abs();

    // Rust prints the shortest form that round-trips, the same digits JS
    // picks; only the notation differs, so the plain range is already equal.
    if (1e-6..1e21).contains(&abs) {
        return format!("{number}");
    }

    let text = format!("{number:e}");
    let (mantissa, exponent) = text.split_once('e').unwrap_or((&text, "0"));
    let sign = if exponent.starts_with('-') { "" } else { "+" };

    format!("{mantissa}e{sign}{exponent}")
}
