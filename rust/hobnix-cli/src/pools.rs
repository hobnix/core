//! `hobnix pools rows|snap-root`: what scripts/lib/pools.sh prints for `pools_rows` and what `snap_root` of scripts/lib/bulkpath.sh gives. No row uses it;
//! tests/pools-rust.sh compares both with the shell functions. Read only.

use crate::output;
use hobnix_core::pools;
use hobnix_core::system::{Config, Host};
use hobnix_core::{EXIT_OK, Error, Result};

const USAGE: &str = "usage: hobnix pools rows|snap-root";

pub(crate) fn run(args: &[String], config: &Config) -> Result<u8> {
    let host = Host::from_config(config);
    match args {
        [word] if word == "rows" => {
            let mut lines = String::new();
            for pool in pools::pools(&host)? {
                for part in [
                    pool.name.as_str(),
                    "\t",
                    pool.role.as_str(),
                    "\t",
                    pool.kind.as_str(),
                    "\n",
                ] {
                    lines.push_str(part);
                }
            }
            output::answer(&lines)?;
        }
        [word] if word == "snap-root" => {
            output::answer(&format!("{}\n", pools::snap_root(&host)?))?;
        }
        _ => return Err(Error::refused(USAGE)),
    }
    Ok(EXIT_OK)
}
