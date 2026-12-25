use super::*;

#[test]
fn a_newer_channel_has_a_higher_rank() {
    assert!(rank("edge") > rank("beta"));
    assert!(rank("beta") > rank("stable"));
}
