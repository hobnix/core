# Web interface frontend (Svelte + Vite, web/): the built files, which scripts/web-serve.py hands out.
#
# After changing web/package.json refresh the lockfile and the hash:
#   cd web && npm install --package-lock-only
#   nix-shell -p prefetch-npm-deps --run "prefetch-npm-deps package-lock.json"   # prints the new npmDepsHash
{ buildNpmPackage }:

buildNpmPackage {
  pname = "hs-web";
  version = "0.1.0";

  src = ../web;
  npmDepsHash = "sha256-/fgjb879L8w31pux1o2BfejfERry9yyVsZndTLGZLBY=";

  installPhase = ''
    runHook preInstall
    cp -r dist $out
    runHook postInstall
  '';
}
