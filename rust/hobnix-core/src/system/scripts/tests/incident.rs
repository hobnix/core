//! The alert line of a storage incident: `storage-incident.sh --alert-line`, read for the push message of the health check.

use super::*;

#[test]
fn the_line_is_what_the_script_prints_without_its_trailing_newlines() {
    let scripted = Scripted::new("incident-line");
    scripted.write(
        "storage-incident.sh",
        "printf 'args=%s full=%s other=%s\\n\\n' \"$*\" \"$HS_INCIDENT_FULL\" \"${HS_NOT_ON_THE_LIST-none}\"; echo noise >&2\n",
    );
    let adapter = scripted.adapter(&[("HS_INCIDENT_FULL", "tank"), ("HS_NOT_ON_THE_LIST", "x")]);
    assert_eq!(
        adapter.incident_alert_line(),
        "args=--alert-line full=tank other=none"
    );
}

#[test]
fn a_script_that_fails_still_gives_what_it_printed() {
    let scripted = Scripted::new("incident-fails");
    scripted.write(
        "storage-incident.sh",
        "echo 'Guided steps: hs storage incident'; exit 3\n",
    );
    assert_eq!(
        scripted.adapter(&[]).incident_alert_line(),
        "Guided steps: hs storage incident"
    );
}

#[test]
fn the_knob_names_another_script_and_no_script_is_no_line() {
    let scripted = Scripted::new("incident-knob");
    scripted.write("other.sh", "echo from the knob\n");
    let other = scripted.folder.0.join("other.sh").display().to_string();
    let adapter = scripted.adapter(&[("HS_STORAGE_INCIDENT", other.as_str())]);
    assert_eq!(adapter.incident_alert_line(), "from the knob");
    assert_eq!(scripted.adapter(&[]).incident_alert_line(), "");
}
