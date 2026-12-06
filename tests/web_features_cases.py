#!/usr/bin/env python3
"""Cases of `features` (#1430 step 4c): for fixed files and environment, what features() of scripts/web-serve.py answers, written to
tests/fixtures/web-features/cases.json. The daemon (rust/hobnix-daemon/src/web_socket/auth/features.rs) must give the same, field by field;
tests/web-login.sh fails when the file and the Python code disagree. No package is on: `extensions` and `slots` are empty in every case
(the package parts move with the package registry, #1431). A path in `env` may start with {root}: the folder the Rust test makes of `files`.
usage: web_features_cases.py check | write"""
import importlib.util
import json
import os
import sys
import tempfile
from unittest import mock

here = os.path.dirname(os.path.abspath(__file__))
root = os.path.join(here, "..")
FILE = os.path.join(here, "fixtures", "web-features", "cases.json")
sys.path.insert(0, os.path.join(root, "scripts"))
os.environ["HS_WEB_QUIET"] = "1"


def load(name, file):
    spec = importlib.util.spec_from_file_location(name, os.path.join(root, "scripts", file))
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    spec.loader.exec_module(module)
    return module


ws = load("web_serve_features", "web-serve.py")

with open(os.path.join(root, "scripts", "lib", "live-topics.tsv"), encoding="utf-8") as _f:
    LIVE = _f.read() + ("pool-info-data1\tpool info data1\t15\tskip\n# pool-info-comment\tx\t1\n  \npool-info-Upper\tx\t1\n"
                        "pool-info-toolongpoolname1\tx\t1\npool-state-a\tpool state a\t10\trun\nshort\tonly\n\tx\t1\npool-members-9x\tx\t1\n")
TSV = ("# name\timplied_by\ttitle\nad\t\tActive Directory\ndashboard\tdashboard\tDashboard\nterm\twebTerminal,vpsHost\tTerminal\n"
       "proxy\tproxyStatusUrl\tProxy\nvps\tvpsHost\tVPS\nnotitle\tgames\nshort\nzeta\tzeta,games\tZ\n   \n")
OVERLAY = "pkgcap\tpkgset\tPackage\ngames2\tgames,webTerminal\tGames\n"
BASE_ENV = {"HS_STATE_DIR": "{root}/state", "HS_SCRIPTS": "{root}/scripts", "HS_CAPABILITIES_FILE": "{root}/capabilities",
            "HS_CAPABILITIES_TSV": "{root}/scripts/lib/capabilities.tsv", "HS_FIRST_RUN_FILE": "{root}/state/first-run.json",
            "HS_PACKAGES_DIR": "{root}/packages"}
BASE_FILES = {"scripts/lib/live-topics.tsv": LIVE, "scripts/lib/capabilities.tsv": TSV, "hostname": "node-1\n"}


def case(name, files=None, env=None, host="node-1"):
    return {"name": name, "files": {**BASE_FILES, "hostname": host + "\n", **(files or {})}, "env": {**BASE_ENV, **(env or {})}}


def settings(**values):
    return {"state/settings/" + k: v for k, v in values.items()}


def first_run(text):
    return {"state/first-run.json": text}


CASES = [
    case("nothing is there", {"scripts/lib/capabilities.tsv": ""}),
    case("settings", {**settings(webTerminal="true\n", vpsHost="10.0.0.1", language="de\nignored", dashboard="  grid  \n", pkgset="1", games="yes"),
                      "capabilities": "backup\n  shares  \n\nad\n", "state/capabilities-on": "plex\nbackup\n", "state/capabilities-off": "ad\n  plex\n",
                      "state/generated/capabilities.tsv": OVERLAY}),
    case("falsy settings", settings(webTerminal="false", vpsHost="", dashboard="0", language="", games="false", zeta="0", pkgset="")),
    case("the unit's environment counts without a setting", None, {"HS_WEB_TERMINAL": "1", "HS_WEB_VPS_HOST": "vps.example.org", "HS_WEB_PROXY_URL": "http://proxy/status"}),
    case("a setting wins over the environment", settings(webTerminal="false", vpsHost="", proxyStatusUrl=""),
         {"HS_WEB_TERMINAL": "1", "HS_WEB_VPS_HOST": "vps.example.org", "HS_WEB_PROXY_URL": "http://proxy/status"}),
    case("the terminal is on only by the word true", settings(webTerminal="1"), {"HS_WEB_TERMINAL": "1"}),
    case("the environment alone says terminal", None, {"HS_WEB_TERMINAL": "0"}),
    case("a settings folder of its own", {"elsewhere/webTerminal": "true", "elsewhere/language": "fr"}, {"HS_SETTINGS_DIR": "{root}/elsewhere"}),
    case("the setup is done and the wizard is open", first_run('{"state": "done", "user": "adminuser", "wizard": "open"}')),
    case("the setup is done and the wizard is closed", first_run('{"state": "done", "wizard": "done"}')),
    case("a done setup without the field counts as done", first_run('{"state": "done"}')),
    case("a wizard field that is no word counts as done", first_run('{"state": "done", "wizard": ["open"]}')),
    case("a pending setup shows no wizard", first_run('{"state": "pending", "wizard": "open", "expires": 99999999999}')),
    case("a first-run file that is not a record", first_run("not json")),
    case("a first-run file with another state", first_run('{"state": "other", "wizard": "open"}')),
    case("a first-run file that is a list", first_run('[{"state": "done", "wizard": "open"}]')),
    case("no setup", first_run('{"state": "done", "wizard": "open"}'), {"HS_FIRST_RUN_FILE": ""}),
    case("the hostname", None, None, "kitchen-nas"),
    case("no live topics file", {"scripts/lib/live-topics.tsv": ""}),
    case("no capability tables", {"scripts/lib/capabilities.tsv": TSV}, {"HS_CAPABILITIES_TSV": "{root}/nowhere.tsv"}),
]


def run(c):
    """features() of web-serve.py for one case, with the files of the case in a temporary folder."""
    with tempfile.TemporaryDirectory() as folder:
        for rel, text in c["files"].items():
            path = os.path.join(folder, rel)
            os.makedirs(os.path.dirname(path), exist_ok=True)
            with open(path, "w", encoding="utf-8", newline="") as f:
                f.write(text)
        os.makedirs(os.path.join(folder, "packages"), exist_ok=True)
        env = {k: v.replace("{root}", folder) for k, v in c["env"].items()}
        keep = {k: v for k, v in os.environ.items() if not k.startswith("HS_") or k == "HS_WEB_QUIET"}
        real = ws.ls.topics
        with mock.patch.dict(os.environ, {**keep, **env}, clear=True), \
                mock.patch.object(ws.socket, "gethostname", lambda: c["files"]["hostname"].rstrip("\n")), \
                mock.patch.object(ws.ls, "topics", lambda path=None: real(os.path.join(folder, "scripts", "lib", "live-topics.tsv"))):
            ws._live_names["at"] = 0.0
            ws.ext_refresh(force=True)
            cfg = ws.Config()
            return ws.features(cfg, ws.fr.FirstRun(cfg.first_run_file))


def cases():
    return [{**c, "expected": run(c)} for c in CASES]


def text():
    return json.dumps(cases(), indent=1, ensure_ascii=False) + "\n"


def main(argv):
    if argv[1:] == ["write"]:
        os.makedirs(os.path.dirname(FILE), exist_ok=True)
        with open(FILE, "w", encoding="utf-8", newline="\n") as f:
            f.write(text())
        return 0
    if argv[1:] == ["check"]:
        with open(FILE, encoding="utf-8") as f:
            return 0 if f.read() == text() else 1
    sys.stderr.write("usage: web_features_cases.py check|write\n")
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv))
