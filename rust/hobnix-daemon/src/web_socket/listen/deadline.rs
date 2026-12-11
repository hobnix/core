//! A deadline for each line of a connection. A read or write time limit on the socket only bounds one call, so a peer that sends or takes
//! one byte at a time could hold a slot for ever; here the limit of every call is what is left of the line's time, and once that is
//! over the call fails with `TimedOut`.

use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

/// The stream of one connection with the deadline of the line that is read or written now.
#[derive(Debug)]
pub(super) struct Deadline<'stream> {
    stream: &'stream UnixStream,
    /// How long one line may take in all.
    wait: Duration,
    /// The end of the current line; None before the first one starts (then a call gets the whole wait).
    until: Option<Instant>,
}

impl<'stream> Deadline<'stream> {
    /// `stream` with `wait` for each line.
    pub(super) fn new(stream: &'stream UnixStream, wait: Duration) -> Deadline<'stream> {
        Deadline {
            stream,
            wait,
            until: None,
        }
    }

    /// Starts the time of the next line.
    pub(super) fn start_line(&mut self) {
        // a wait too long for the clock has no end the clock can hold: then each call gets the whole wait
        self.until = Instant::now().checked_add(self.wait);
    }

    /// The time left of the current line; `TimedOut` once it is over.
    fn left(&self) -> io::Result<Duration> {
        let left = self.until.map_or(self.wait, |until| {
            until.saturating_duration_since(Instant::now())
        });
        if left.is_zero() {
            return Err(io::Error::from(io::ErrorKind::TimedOut));
        }
        Ok(left)
    }
}

impl Read for Deadline<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.stream.set_read_timeout(Some(self.left()?))?;
        let mut stream = self.stream;
        stream.read(buf)
    }
}

impl Write for Deadline<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.stream.set_write_timeout(Some(self.left()?))?;
        let mut stream = self.stream;
        stream.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        let mut stream = self.stream;
        stream.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_that_drips_in_ends_at_its_deadline() {
        let (ours, theirs) = UnixStream::pair().expect("pair");
        let mut deadline = Deadline::new(&ours, Duration::from_millis(200));
        deadline.start_line();
        let started = Instant::now();
        let mut got = 0;
        let mut buffer = [0_u8; 1];
        let ended = loop {
            (&theirs).write_all(b"x").expect("write");
            match deadline.read(&mut buffer) {
                Ok(read) => got += read,
                Err(error) => break error,
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        assert_eq!(ended.kind(), io::ErrorKind::TimedOut);
        assert!(got >= 2, "{got}");
        assert!(started.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn a_new_line_gets_the_whole_wait_again() {
        let (ours, theirs) = UnixStream::pair().expect("pair");
        let mut deadline = Deadline::new(&ours, Duration::from_millis(100));
        deadline.start_line();
        std::thread::sleep(Duration::from_millis(150));
        assert!(deadline.left().is_err());
        deadline.start_line();
        (&theirs).write_all(b"y").expect("write");
        let mut buffer = [0_u8; 1];
        assert_eq!(deadline.read(&mut buffer).expect("read"), 1);
    }
}
