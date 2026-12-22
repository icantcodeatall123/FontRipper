# FontRipper

FontRipper is a Windows app that makes custom fonts by modifying open-licensed base fonts. You can add a picture of text to guide the style. The app measures the picture, suggests base fonts with similar proportions, and can move the sliders to match.

![The FontRipper window, with a measured reference image, a live preview, and shape sliders](docs/screenshot.png)

The letters in your font always come from the base font. FontRipper never traces or copies letters from a picture, and it saves only the picture's measurements. Everything runs on your PC, without AI services.

## Install

1. Download `FontRipper_…_x64-setup.exe` from the [latest release](../../releases/latest).
2. Run it. It installs for your Windows account only, so it doesn't need administrator rights.

The installer isn't code-signed, so Windows may show "Windows protected your PC". To continue, select **More info**, then **Run anyway**.

FontRipper needs 64-bit Windows 10 or 11. It uses Microsoft Edge WebView2, which most PCs already have. If yours doesn't, the installer downloads it.

To update, run the installer of a newer release. Save your work first, because FontRipper has to close.

## Make a font

1. Choose a base font. To start from a picture, add it, type the text it shows, and select **Measure image**. Then pick one of the closest base fonts and select **Fit sliders to image**.
2. Adjust the sliders. **Compare with base** shows what changed.
3. Select **Export font** and enter a new family name. The ZIP contains TTF and WOFF2 fonts, the license, a FONTLOG, and the recipe of your changes.

An export can be blocked if the font has new technical problems, or if its name contains a reserved name, a trademark, or the base font's name.

### Use your own base font

You can upload a font if one of these is true:

- It is one of the fonts that come with FontRipper.
- It declares the SIL Open Font License or Apache License 2.0, and you confirm that license.
- You state that you own it or have written permission to modify it.

Exported fonts keep the base font's copyright and license notices. Fonts based on OFL fonts stay under the OFL.

## Where your work is stored

Projects and uploaded fonts are in `%APPDATA%\com.fontripper.desktop`. Uninstalling keeps them, unless you select the option to delete the app data.

## Build from source

You need:

- [Rust](https://rustup.rs) (stable) with the Visual Studio C++ Build Tools
- [Node.js](https://nodejs.org) 24
- An internet connection, because the build downloads packages, language data, and the installer tools

In `frontend/`:

| Command | Result |
|---|---|
| `npm ci` | Installs the interface packages |
| `npm run tauri dev` | Runs the app and reloads it when you change the code |
| `npm run tauri build` | Builds the installer in `target/release/bundle/nsis/` |
| `npm test` | Tests the interface |

To test the Rust code, run `npm run build` in `frontend/` once, then `cargo test --workspace` in the main folder.

| Folder | Contents |
|---|---|
| `core/` | Measuring, matching, fitting, editing, license checks, and export (Rust) |
| `frontend/` | The interface (React) |
| `frontend/src-tauri/` | The Windows app around both (Tauri) |
| `backend/` | The earlier Python version, kept as a reference. It also holds the bundled fonts and their licenses. |

## Publish a release

1. Set the new version in `frontend/src-tauri/Cargo.toml`, run `cargo check` to update `Cargo.lock`, and commit both.
2. Push a tag with the same version, such as `v0.1.0`.

GitHub then runs the tests, builds the installer, and attaches it to a new release. It stops if the tag and the app version differ. To build an installer without publishing it, run the Release workflow by hand on the Actions page.

## Licenses

The bundled fonts keep their own licenses, which the app shows with the current base font. The installer adds `Third-party licenses.txt` to the app's folder. It lists the licenses of the bundled fonts and software.
