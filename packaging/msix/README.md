# Microsoft Store package (MSIX)

`AppxManifest.xml` is the manifest with placeholders, `Assets/` the tiles (made by `tools/icons/make-icons.mjs` from `brand/icon.svg`), and
`build-msix.ps1` makes an unsigned `.msixbundle` of the x64 and arm64 builds with `makeappx`. The Store signs it on submission.

The Store's identity is not in the repository: set `GRAYLING_STORE_NAME`, `GRAYLING_STORE_PUBLISHER` and `GRAYLING_STORE_PUBLISHER_NAME`
(Partner Center, Product identity) as variables of the repository; the release workflow passes them in.

What differs in this package: the app finds out that it is packaged and leaves its own updater and its autostart plugin off (the Store updates;
the startup task of the manifest starts it at sign-in, and the settings' switch turns that task on and off through
`Windows.ApplicationModel.StartupTask`). Everything else is the same program.
