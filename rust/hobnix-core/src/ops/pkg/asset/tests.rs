use super::*;

#[test]
fn a_screenshot_is_a_png_or_webp_below_a_plain_name() {
    assert!(is_picture("shots/a.png"));
    assert!(is_picture("b.webp"));
    for file in [".png", "a.svg", "a.PNG", "a b.png", "a.png\n"] {
        assert!(!is_picture(file), "{file}");
    }
}
