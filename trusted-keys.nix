# The root-owned copy of the keys that sign the releases of the core (ADR 0047): `hs update` and `hs sys release` check a tag against this
# copy, never against the checkout that the check protects. Renewed by every rebuild; imported by configuration.nix and install.nix.
{ ... }:
{
  # `text`, not `source`: the copy holds the content, also when the file in the checkout is a link
  environment.etc."hs/trusted-keys/server.allowed_signers".text = builtins.readFile ./config/trusted-keys/server.allowed_signers;
}
