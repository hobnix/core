//! `hs sys <words>` as a follower: the lines it prints, and the end of everything it started when the handle is dropped.

use super::*;
use crate::system::follow::{Followed, LineFollower};
use std::os::unix::fs::PermissionsExt;
use std::time::Duration;

/// An `hs` that prints its words, starts a `sleep` of its own and waits.
fn fake_hs(scripted: &Scripted) -> String {
    let path = scripted.folder.0.join("fake-hs");
    fs::write(
        &path,
        "#!/bin/sh\nsleep 300 &\necho $! > \"$(dirname \"$0\")/child.pid\"\nprintf 'words=%s actor=%s\\n' \"$*\" \"$HS_ACTOR\"\necho second\nwait\n",
    )
    .expect("script");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("mode");
    path.display().to_string()
}

fn alive(pid: &str) -> bool {
    fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| {
        // a process that ended and is not collected yet is not running
        stat.rsplit_once(") ")
            .and_then(|(_, fields)| fields.chars().next())
            .is_some_and(|state| state != 'Z')
    })
}

#[test]
fn the_lines_of_a_follower_come_and_dropping_it_ends_what_hs_started() {
    let scripted = Scripted::new("sys-follow");
    let hs = fake_hs(&scripted);
    let adapter = scripted.adapter(&[("HS_WEB_HS", hs.as_str())]);
    let mut follower = adapter
        .sys_follow(&["logs".to_owned(), "follow".to_owned()], "anna")
        .expect("started");
    let wait = Duration::from_secs(10);
    assert_eq!(
        follower.next_line(wait),
        Followed::Line("words=sys logs follow actor=anna".to_owned())
    );
    assert_eq!(
        follower.next_line(wait),
        Followed::Line("second".to_owned())
    );
    let pid = fs::read_to_string(scripted.folder.0.join("child.pid")).expect("pid");
    let pid = pid.trim();
    assert!(alive(pid), "the sleep of hs runs while the handle is held");
    drop(follower);
    let mut gone = false;
    for _ in 0..50 {
        if !alive(pid) {
            gone = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(gone, "the sleep of hs is killed with the handle");
}
