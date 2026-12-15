use super::*;
use rustix::termios::tcgetwinsize;

#[test]
fn what_is_written_to_the_master_is_echoed_by_the_terminal() {
    let (mut master, _slave) = open().expect("a pty");
    master.write_all(b"hi\n").unwrap();
    let mut seen = [0_u8; 4];
    master.read_exact(&mut seen).unwrap();
    assert_eq!(
        &seen, b"hi\r\n",
        "the line discipline echoes, and ends the line with CR LF"
    );
}

#[test]
fn a_pty_starts_at_80_by_24_and_takes_a_new_size() {
    let (master, slave) = open().expect("a pty");
    let start = tcgetwinsize(&slave).expect("size");
    assert_eq!((start.ws_col, start.ws_row), (80, 24));
    master.resize(132, 43).unwrap();
    let later = tcgetwinsize(&slave).expect("size");
    assert_eq!((later.ws_col, later.ws_row), (132, 43));
}

#[test]
fn a_second_handle_reads_what_the_first_wrote() {
    let (master, _slave) = open().expect("a pty");
    let mut writer = master.try_clone().expect("clone");
    let mut reader = master;
    writer.write_all(b"x\n").unwrap();
    let mut seen = [0_u8; 3];
    reader.read_exact(&mut seen).unwrap();
    assert_eq!(&seen, b"x\r\n");
}

#[test]
fn reading_after_the_slave_is_gone_is_an_error_not_a_wait() {
    let (mut master, slave) = open().expect("a pty");
    drop(slave);
    let mut seen = [0_u8; 1];
    // the shell ended: EIO on Linux, or the end of file
    assert!(matches!(master.read(&mut seen), Err(_) | Ok(0)));
}

#[test]
fn two_ptys_are_two_terminals() {
    let (mut first, _first_slave) = open().expect("a pty");
    let (mut second, _second_slave) = open().expect("a pty");
    first.write_all(b"a\n").unwrap();
    second.write_all(b"b\n").unwrap();
    let (mut one, mut other) = ([0_u8; 3], [0_u8; 3]);
    first.read_exact(&mut one).unwrap();
    second.read_exact(&mut other).unwrap();
    assert_eq!((&one, &other), (b"a\r\n", b"b\r\n"));
}
