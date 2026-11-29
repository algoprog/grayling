# winget

Three manifest templates (`*.yaml.in`: version, installer, English locale). `tools/release/fill-templates.mjs` fills the version, the date and
the SHA-256 of the two setup programs; the publish workflow sends the result to
[microsoft/winget-pkgs](https://github.com/microsoft/winget-pkgs) with `wingetcreate` when the secret `WINGET_TOKEN` (a personal access
token with `public_repo`) exists. The first version has to be submitted by hand (`wingetcreate new`), after which the workflow only
updates. The installer is the per-user NSIS setup (`/S` is its silent switch).
