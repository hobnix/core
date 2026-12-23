//! What the plan of an image asks of the machine (scripts/iso-change.sh): the file a path names, the free room of the library folder
//! (`df -PB1`) and the size a server says an image has (`curl -sIL`, flags as the script has them). Read only; a program that fails or does
//! not answer gives no number, as the script's `|| size=0` and `|| free=""` do.

use super::config::Config;
use super::error::{SystemError, SystemErrorKind, SystemName};
use super::process::{self, Call, Stderr, Stdin, Streams};
use super::program::Program;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The script lets `curl` ask for 8 seconds; the program gets a little more to be started and read.
const CURL_TIME_LIMIT: Duration = Duration::from_secs(12);
const DF_TIME_LIMIT: Duration = Duration::from_secs(10);
/// Headers of a redirect chain are small.
const OUTPUT_LIMIT: usize = 1 << 20;

/// What `curl` and `df` read from the caller's environment: the way out to the network (proxies and certificates), and the home of `.curlrc`.
const ENVIRONMENT: [&str; 12] = [
    "HOME",
    "http_proxy",
    "https_proxy",
    "all_proxy",
    "no_proxy",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "ALL_PROXY",
    "NO_PROXY",
    "CURL_CA_BUNDLE",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
];

/// What a path that names an image to copy is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SourceFile {
    /// A file, after links are followed (`-f`).
    pub is_file: bool,
    /// The file can be opened to read (`-r`).
    pub is_readable: bool,
    /// What `stat -c %s` says: the size of the file, of a link the size of the link itself; 0 when it cannot be told.
    pub bytes: u64,
}

/// The questions of the plan.
#[derive(Debug)]
pub(crate) struct IsoProbe {
    curl: Option<Program>,
    df: Option<Program>,
    search_path: OsString,
    environment: Vec<(&'static str, OsString)>,
}

impl IsoProbe {
    pub(crate) fn new(config: &Config) -> IsoProbe {
        IsoProbe {
            curl: config.program(config.filled("HS_CURL").unwrap_or("curl")),
            df: config.program("df"),
            search_path: config.search_path().to_os_string(),
            environment: config
                .named(ENVIRONMENT)
                .map(|(name, value)| (name, value.to_os_string()))
                .collect(),
        }
    }

    /// Something exists at the path, after links are followed (`-e`).
    pub(crate) fn exists(path: &Path) -> bool {
        path.exists()
    }

    pub(crate) fn source_file(path: &Path) -> SourceFile {
        let is_file = path.is_file();
        SourceFile {
            is_file,
            is_readable: fs::File::open(path).is_ok(),
            bytes: fs::symlink_metadata(path).map_or(0, |data| data.len()),
        }
    }

    /// `rm -f -- DIR/NAME DIR/NAME.meta`: both are tried, one that is not there is no failure, a link is removed and never followed, and a name
    /// that is not one plain file name (empty, `.`, `..`, a `/` in it) is refused before anything is touched.
    ///
    /// # Errors
    /// `Refused` for such a name, and when one of the two could not be removed (a folder, no right to write in the library).
    pub(crate) fn remove_image(dir: &Path, name: &str) -> Result<(), SystemError> {
        let refused =
            || SystemError::new(SystemName::Iso, "remove", name, SystemErrorKind::Refused);
        if name.is_empty() || name == "." || name == ".." || name.contains(['/', '\0']) {
            return Err(refused());
        }
        let mut failed = false;
        for file in [name.to_string(), format!("{name}.meta")] {
            match fs::remove_file(dir.join(file)) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(_) => failed = true,
            }
        }
        if failed { Err(refused()) } else { Ok(()) }
    }

    /// The bytes free on the filesystem that holds `dir`, or of the nearest folder above it that is there (the script makes the folder first).
    pub(crate) fn free_bytes(&self, dir: &Path) -> Option<u64> {
        let program = self.df.as_ref()?;
        let existing: PathBuf = dir
            .ancestors()
            .find(|candidate| candidate.is_dir())
            .map(Path::to_path_buf)?;
        let target = existing.to_string_lossy();
        let text = self.run(program, &["-PB1", target.as_ref()], DF_TIME_LIMIT)?;
        // `awk 'NR == 2 { print $4 }'`
        let free = text.lines().nth(1)?.split_whitespace().nth(3)?;
        free.parse().ok()
    }

    /// `Content-Length` of the last answer of `curl -sIL --max-time 8 --proto =http,https -- URL`; 0 when there is none.
    pub(crate) fn remote_size(&self, url: &str) -> u64 {
        let Some(program) = self.curl.as_ref() else {
            return 0;
        };
        let args = [
            "-sIL",
            "--max-time",
            "8",
            "--proto",
            "=http,https",
            "--",
            url,
        ];
        let Some(text) = self.run(program, &args, CURL_TIME_LIMIT) else {
            return 0;
        };
        content_length(&text)
    }

    fn run(&self, program: &Program, args: &[&str], limit: Duration) -> Option<String> {
        let environment: Vec<(&str, &OsStr)> = self
            .environment
            .iter()
            .map(|(name, value)| (*name, value.as_os_str()))
            .collect();
        let call = Call {
            program,
            args,
            search_path: &self.search_path,
            env: &environment,
            streams: Streams::Unkept {
                stdin: Stdin::Closed,
                stderr: Stderr::Dropped,
            },
            time_limit: Some(limit),
            output_limit: OUTPUT_LIMIT,
            run_as: None,
        };
        let finished = process::run(&call, SystemName::Iso, "probe", "iso").ok()?;
        Some(String::from_utf8_lossy(&finished.stdout).into_owned())
    }
}

/// `tr -d '\r' | awk 'tolower($1) == "content-length:" { n = $2 } END { print n + 0 }'`: the second word of the last such line, as awk reads a
/// number (its leading digits; nothing is 0).
fn content_length(headers: &str) -> u64 {
    let mut length = 0;
    for line in headers.replace('\r', "").lines() {
        let mut words = line.split_whitespace();
        if words
            .next()
            .is_some_and(|word| word.eq_ignore_ascii_case("content-length:"))
        {
            let digits: String = words
                .next()
                .unwrap_or_default()
                .chars()
                .take_while(char::is_ascii_digit)
                .collect();
            length = digits.parse().unwrap_or(0);
        }
    }
    length
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_content_length_of_a_redirect_chain_counts() {
        let headers = "HTTP/1.1 302 Found\r\nContent-Length: 0\r\nLocation: x\r\n\r\nHTTP/2 200\r\ncontent-length: 4700000000\r\n\r\n";
        assert_eq!(content_length(headers), 4_700_000_000);
        assert_eq!(content_length("HTTP/1.1 200 OK\r\n"), 0);
        assert_eq!(content_length("Content-Length: 12abc\n"), 12);
        assert_eq!(content_length("Content-Length:\n"), 0);
        assert_eq!(content_length("X-Content-Length: 5\n"), 0);
    }

    #[test]
    fn an_image_and_its_record_go_a_link_goes_alone_and_a_bad_name_touches_nothing() {
        let work = std::env::temp_dir().join(format!("hs-iso-probe-{}", std::process::id()));
        let library = work.join("lib");
        fs::create_dir_all(&library).expect("library");
        let outside = work.join("outside.bin");
        fs::write(&outside, "x").expect("outside");
        fs::write(library.join("a.iso"), "x").expect("image");
        fs::write(library.join("a.iso.meta"), "x").expect("meta");
        std::os::unix::fs::symlink(&outside, library.join("link.iso")).expect("link");
        fs::create_dir(library.join("folder.iso")).expect("folder");
        assert!(IsoProbe::remove_image(&library, "a.iso").is_ok());
        assert!(!library.join("a.iso").exists() && !library.join("a.iso.meta").exists());
        assert!(IsoProbe::remove_image(&library, "a.iso").is_ok());
        assert!(IsoProbe::remove_image(&library, "link.iso").is_ok());
        assert!(!library.join("link.iso").exists() && outside.exists());
        assert!(IsoProbe::remove_image(&library, "folder.iso").is_err());
        assert!(library.join("folder.iso").exists());
        for bad in ["", ".", "..", "../outside.bin", "sub/a.iso"] {
            assert!(IsoProbe::remove_image(&library, bad).is_err(), "{bad}");
        }
        assert!(outside.exists());
        fs::remove_dir_all(&work).expect("clean");
    }

    #[test]
    fn a_missing_path_is_no_file_and_a_folder_is_no_file() {
        let nothing = IsoProbe::source_file(Path::new("/nonexistent/x.iso"));
        assert_eq!(nothing, SourceFile::default());
        let folder = IsoProbe::source_file(Path::new("/"));
        assert!(!folder.is_file);
    }
}
