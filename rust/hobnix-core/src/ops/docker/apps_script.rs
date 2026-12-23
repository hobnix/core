//! The shell that `docker apps` runs inside the container `docker`, exactly as scripts/docker.sh passes it to `sh -c`: `docker ps -a` with the
//! labels, the folders of the apps, and per compose file the hash of every service (kept in `/run/hs-apps` while the files do not change).
//! It is shell on purpose: it runs in the container, and the rows are made from what it prints (see `apps.rs`).

pub(super) const SCRIPT: &str = r#"
    docker ps -a --format "{{.Label \"com.docker.compose.project\"}}\t{{.State}}\t{{.Ports}}\t{{.Image}}\t{{.Label \"com.docker.compose.config-hash\"}}\t{{.Label \"com.docker.compose.service\"}}\t{{.Names}}\t{{.Label \"com.docker.compose.oneoff\"}}"
    echo "__HS_MARKER_WEBUI__"
    ls -a /opt/apps/*/.hs-webui 2>/dev/null || true
    echo "__HS_MARKER_DIR__"
    ls -d /opt/apps/*/ 2>/dev/null || true
    echo "__HS_MARKER_COMPOSE__"
    ls -d /opt/apps/*/docker-compose.yml 2>/dev/null || true
    echo "__HS_MARKER_STACKS__"
    ls -d /shares/apps/stacks/*/docker-compose.yml 2>/dev/null || true
    echo "__HS_MARKER_RECIPES__"
    ls -d /shares/apps/recipes/*/ 2>/dev/null || true
    echo "__HS_MARKER_RECIPECOMPOSE__"
    ls -d /shares/apps/recipes/*/docker-compose.yml 2>/dev/null || true
    echo "__HS_MARKER_FILES__"
    mkdir -p /run/hs-apps 2>/dev/null
    for d in /shares/apps/stacks/* /shares/apps/recipes/*; do
      [ -f "$d/docker-compose.yml" ] || continue
      a=${d##*/}; k=${d%/*}; k=${k##*/}
      case "$a" in *[!a-z0-9_-]*) continue ;; esac
      if [ "$k" = recipes ] && [ -f "/shares/apps/stacks/$a/docker-compose.yml" ]; then printf "%s\tinvalid\n" "$a"; continue; fi
      key=$(stat -c "%.9Y %s" "$d/docker-compose.yml" "$d/.env" 2>/dev/null | tr "\n" " ")
      c=/run/hs-apps/$k-$a
      if [ -f "$c" ] && [ "$(head -n 1 "$c")" = "$key" ]; then tail -n +2 "$c"; continue; fi
      keep=1
      # invalid only when compose itself blames the file; a timeout, a busy daemon or a missing plugin is unknown (files `-`, not kept)
      err=$(cd "$d" && timeout 20 docker compose -p "$a" config -q 2>&1 >/dev/null); rc=$?
      if [ "$rc" = 0 ]; then
        # the project the files name themselves (name:, COMPOSE_PROJECT_NAME) must be the folder name, else the containers live under another project
        pn=$(cd "$d" && timeout 20 docker compose config --format json 2>/dev/null | sed -n "s/^  \"name\": *\"\\([^\"]*\\)\".*/\\1/p" | head -n 1)
        if [ -n "$pn" ] && [ "$pn" != "$a" ]; then r=$(printf "%s\tunknown\n" "$a")
        else
          h=$(cd "$d" && timeout 20 docker compose -p "$a" config --hash "*" 2>/dev/null) || h=""
          r=$(printf "%s\n" "$h" | sed -n "s/^\\([^ ][^ ]*\\) \\([^ ][^ ]*\\)\$/$a\\t\\1\\t\\2/p")
          if [ -z "$r" ]; then r=$(printf "%s\tunknown\n" "$a"); keep=0; fi
        fi
      elif [ "$rc" != 124 ] && printf "%s" "$err" | grep -qiE "yaml|validating|undefined|invalid|unsupported|unknown field|must be a|mapping|required variable|additional propert|no such service|conflict"; then
        r=$(printf "%s\tinvalid\n" "$a")
      else
        r=$(printf "%s\tunknown\n" "$a"); keep=0
      fi
      if [ "$keep" = 1 ]; then { printf "%s\n" "$key"; printf "%s\n" "$r"; } > "$c" 2>/dev/null || true; fi
      printf "%s\n" "$r"
    done
"#;
