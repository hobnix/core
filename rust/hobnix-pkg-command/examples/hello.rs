//! Example command extension: `hs ext hello greet [name]` and `hs ext hello count <n>`.
//!
//! Try it without the core, with the reference runner:
//! ```sh
//! cargo build --example hello
//! python3 ../../scripts/lib/ext_proto.py call --command greet --arg Ada -- target/debug/examples/hello
//! ```
use hobnix_pkg::{Ctx, Error, Event, LogLevel};
use hobnix_pkg_command::{Failure, Request, Success, run};
use serde_json::json;
use std::process::ExitCode;

fn handle(req: &Request, ctx: &dyn Ctx) -> Result<Success, Failure> {
    match req.words().as_slice() {
        ["greet"] => {
            let name = req.argv.first().map_or("world", String::as_str);
            // a write fails when the core is gone; `?` ends the command then
            ctx.log(LogLevel::Info, "greeting").map_err(Error::from)?;
            ctx.emit(&Event::new("pkg.hello.greeted", name))
                .map_err(Error::from)?;
            let greeting = format!("hello {name}");
            Ok(Success::data(json!({ "greeting": greeting })).with_text(greeting))
        }
        ["count"] => {
            let n: u32 = req
                .argv
                .first()
                .and_then(|argument| argument.parse().ok())
                .filter(|n| (1..=10).contains(n))
                .ok_or_else(|| Failure::bad_request("count needs a number from 1 to 10"))?;
            for i in 1..=n {
                let fraction = f64::from(i) / f64::from(n);
                ctx.progress(Some(fraction), &format!("step {i} of {n}"))
                    .map_err(Error::from)?;
            }
            Ok(Success::data(json!({ "counted": n })))
        }
        _ => Err(Failure::not_found("no such command")),
    }
}

fn main() -> ExitCode {
    run(handle)
}
