# web/

- A page is built from the components in `web/src/ui` (and `shell/`). If one is missing, add it to `ui` first, then use it.
- No raw `<input>`, `<select>`, `<textarea>` or hex colour outside `web/src/ui`, and no `svelte-ignore` comment: `tests/web-ratchet.sh`
  fails on any, with no baseline and no list. A component may have its own scoped `<style>` block for its own layout, spacing and
  sizes (colours, fonts and spacing steps come from the tokens); a style shared by two components goes into base.css or a `ui` component.
- Every button is `ui/Button.svelte` (tests/web-buttons.sh).
- An action row (`{#snippet actions()}`, class `actions`/`acts`/`*-actions`) shows at most three visible `Button`s at the same time (the branches of one `{#if}`/`{:else}` are alternatives), the rest go in a `Menu`:
  `tests/web-actions.sh` (counter `scripts/dev/web-actions.py`) holds the files still over three in `tests/web-actions.tsv`; the number only
  goes down (`python3 scripts/dev/web-actions.py --update` after you lower one).
- Colours, spacing and fonts come from the tokens in `src/tokens.css`, never a hex value in a page.
- `python3 scripts/dev/web-inventory.py` counts shared components vs raw markup per folder (`--tsv`, `--classes [N]`, `--files` per file).
- A form field that names something that exists on the server (a share, disk, pool, instance, user) is the matching field from `web/src/ui`
  (`ShareField`, `DiskField`, `PoolField`, `InstanceField`, `UserField`), never a `TextInput`: it lists what exists, is searchable, reads the
  live state (no own polling) and says loading, error and empty. The submitted value stays the name. A name that is not on the server yet
  (the New share form, a deleted share in a restore) uses the field with `free`. `ShareField groups={['local','remote']}` gives
  `{ scope, peer, share }`. Parsers and filters are `ui/serverfields.js` (tests/web-serverfields.sh).
