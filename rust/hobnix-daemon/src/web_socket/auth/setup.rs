//! The first setup (web-serve.py `_setup`, ADR 0022): the console code and a new password for the local admin, home network only. The
//! throttle comes before the password check, as in Python. The code is checked, the password set and the code used up under one
//! `flock` on `first-run.json.lock` (Q6 of the #1430 spec).

use super::handlers::{answer, too_many};
use super::password;
use super::service::Signin;
use crate::web_socket::page::{now_seconds, read_text};
use hobnix_core::api::socket::SigninAnswer;
use hobnix_core::auth::Role;
use hobnix_core::auth::first_run::{Outcome, done_record, password_problem, redeem};
use hobnix_core::log::Level;
use serde_json::{Value, json};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::net::IpAddr;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

/// web-serve.py `private_client`: the home network, Tailscale or this machine; false for anything unparsable.
pub fn private_client(ip: &str) -> bool {
    let ip = ip.trim();
    let ip = ip
        .get(..7)
        .filter(|head| head.eq_ignore_ascii_case("::ffff:"))
        .and_then(|_| ip.get(7..))
        .unwrap_or(ip);
    let ip = ip.split('%').next().unwrap_or(ip);
    match ip.parse::<IpAddr>() {
        Ok(IpAddr::V4(v4)) => {
            let [first, second, ..] = v4.octets();
            first == 10
                || first == 127
                || (first == 172 && (16..32).contains(&second))
                || (first == 192 && second == 168)
                || (first == 100 && (64..128).contains(&second))
        }
        Ok(IpAddr::V6(v6)) => {
            let [first, ..] = v6.segments();
            v6.is_loopback() || first & 0xfe00 == 0xfc00 || first & 0xffc0 == 0xfe80
        }
        Err(_) => false,
    }
}

/// What the locked redeem gave.
enum Redeemed {
    Outcome(Outcome),
    Failed,
    Set,
}

impl Signin {
    pub(super) fn setup(
        &self,
        code: &str,
        new_password: &str,
        ip: &str,
        ua: &str,
        presented: &str,
    ) -> SigninAnswer {
        let unknown = || answer(404, json!({"error": "unknown"}));
        let Some(path) = self.page.first_run.clone() else {
            return unknown();
        };
        if !private_client(ip) {
            self.journal.write(
                Level::Info,
                "web_setup_refused",
                &[("why", "not a home network address"), ("from", ip)],
            );
            return answer(
                403,
                json!({"error": "The setup answers only on the home network."}),
            );
        }
        let keys = [format!("setup-ip:{ip}"), "setup".to_owned()];
        let keys = [keys[0].as_str(), keys[1].as_str()];
        let wait = self.state().throttle.wait(now_seconds(), &keys);
        if wait > 0 {
            return too_many(wait);
        }
        if let Some(problem) = password_problem(new_password) {
            return answer(400, json!({"error": problem}));
        }
        let user = self.settings.local_user.clone();
        let redeemed = self.redeem_locked(&path, code, &user, new_password);
        self.redeemed(&redeemed, &keys, &user, (ip, ua, presented))
    }

    /// The answer to what the redeem gave (the end of `_setup`).
    fn redeemed(
        &self,
        redeemed: &Redeemed,
        keys: &[&str; 2],
        user: &str,
        (ip, ua, presented): (&str, &str, &str),
    ) -> SigninAnswer {
        match redeemed {
            Redeemed::Set => {
                self.state().throttle.ok(keys);
                self.journal.write(
                    Level::Info,
                    "web_setup_done",
                    &[("user", user), ("from", ip)],
                );
                self.signed_in(user, "local", Role::Admin, ip, ua, presented)
            }
            Redeemed::Failed => {
                self.journal.write(
                    Level::Warn,
                    "web_setup_failed",
                    &[("why", "the password could not be set")],
                );
                answer(
                    500,
                    json!({"error": "The password could not be set. See the server log."}),
                )
            }
            Redeemed::Outcome(Outcome::Wrong { burned, .. }) => {
                self.state().throttle.failed(now_seconds(), keys);
                self.fail_wait(0.0);
                self.journal.write(
                    Level::Info,
                    "web_setup_refused",
                    &[("why", "wrong code"), ("from", ip)],
                );
                if *burned {
                    return answer(
                        403,
                        json!({"error": "That code is used up. On the server console run `hs setup-code issue` for a new one."}),
                    );
                }
                answer(401, json!({"error": "That code is not right."}))
            }
            Redeemed::Outcome(Outcome::Burned) => {
                self.state().throttle.failed(now_seconds(), keys);
                self.fail_wait(0.0);
                answer(
                    403,
                    json!({"error": "That code is used up. On the server console run `hs setup-code issue` for a new one."}),
                )
            }
            Redeemed::Outcome(Outcome::Expired) => answer(
                403,
                json!({"error": "That code has expired. On the server console run `hs setup-code issue` for a new one."}),
            ),
            Redeemed::Outcome(Outcome::Done) => {
                answer(409, json!({"error": "The setup is already done. Sign in."}))
            }
            Redeemed::Outcome(Outcome::None | Outcome::Good) => {
                answer(404, json!({"error": "unknown"}))
            }
        }
    }

    /// `FirstRun.redeem` under the file lock: a wrong code is counted, the right one sets the password and closes the setup.
    fn redeem_locked(&self, path: &Path, code: &str, user: &str, new_password: &str) -> Redeemed {
        let lock_path = path.with_extension("json.lock");
        let Ok(lock) = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .mode(0o600)
            .open(&lock_path)
        else {
            return Redeemed::Failed;
        };
        if lock.lock().is_err() {
            return Redeemed::Failed;
        }
        let record: Option<Value> =
            read_text(path).and_then(|text| serde_json::from_str(&text).ok());
        let now = now_seconds();
        match redeem(record.as_ref(), now, code) {
            Outcome::Good => {
                if !password::set_local_password(&self.config, &self.settings, user, new_password)
                    || !write_record(path, &done_record(user, now))
                {
                    return Redeemed::Failed;
                }
                Redeemed::Set
            }
            Outcome::Wrong { record, burned } => {
                // a count that cannot be written still refuses this code
                let _written = write_record(path, &Value::Object(record.clone()));
                Redeemed::Outcome(Outcome::Wrong { record, burned })
            }
            other @ (Outcome::None | Outcome::Done | Outcome::Burned | Outcome::Expired) => {
                Redeemed::Outcome(other)
            }
        }
    }
}

/// Writes `value` to a temporary file beside `path` (mode 0600) and renames it over `path`.
fn write_record(path: &Path, value: &Value) -> bool {
    let tmp = path.with_extension("json.tmp");
    let written = serde_json::to_vec(value).ok().is_some_and(|text| {
        OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&tmp)
            .and_then(|mut file| file.write_all(&text).and_then(|()| file.sync_all()))
            .and_then(|()| fs::rename(&tmp, path))
            .is_ok()
    });
    if !written {
        fs::remove_file(&tmp).unwrap_or_default();
    }
    written
}
