# FontRipper

Windows desktop app that creates custom fonts by modifying approved base fonts. A reference image can guide the overall style. Deterministic code only: no LLMs, ML models, or external AI APIs.

## Hard rules

1. Output outlines come only from an approved base font. Never trace, vectorize, or extract outlines from a reference image.
2. Reference images produce aggregate style measurements only. Do not fit individual glyphs to the reference, and do not store reference glyph shapes after measurement.
3. Accept a font upload as a base only if one of these is true:
   - Its SHA-256 matches a font in the bundled open-font catalog.
   - Its name table (IDs 13 and 14) declares the OFL or Apache 2.0, and the user confirms the license.
   - The user attests that they own the font or have written permission to modify it.

   Otherwise reject it and explain why. Do not add a bypass.
4. Preserve copyright and license notices from the base font. For OFL fonts, keep the output under the OFL, include OFL.txt, and block export names that contain a Reserved Font Name.
5. Never describe the output as "copyright safe" or "non-infringing" in the UI.

## Code comments

- Code shows what it does. Comments tell why, which means intent and constraints.
- Do not write a comment when code, names, or types already make the purpose clear.
- Use inline comments only for context that is not obvious: library bug workarounds (cite the issue), concurrency invariants, how a threshold or constant was derived, and rejected alternatives.

## Workflow

- Do not commit, push, or change version numbers unless asked.
- Build in phases. Stop after each phase, run the tests, and report the results.

## Decisions

- Fontspector, the Rust successor to FontBakery, checks exports (`backend/` still uses FontBakery). Failures already present in the unmodified base are warnings; new failures block export.
- Reference images stay in browser and server memory. Only measurements are saved.
- Measurement accuracy: within 5% at 200 px cap height, except slant (±0.5°) and serif presence (exact match).
- Export names also may not use the base font's family name or its declared trademarks.
- No Docker, Python, or server. The app is Rust (Tauri) with the existing React interface, installed by an .exe from GitHub Releases.
- The window is `frontend/src-tauri`: thin commands around `core/`. Run it with `npm run tauri dev` in `frontend/`.
- Projects and added fonts are files in `%APPDATA%\com.fontripper.desktop`. Changing the identifier would lose them. The license gate runs again whenever an added font is loaded.
- Pushing a `v*` tag runs `.github/workflows/release.yml`, which tests, builds, and publishes the installer. The tag must match the version in `frontend/src-tauri/Cargo.toml`.
- `frontend/scripts/licenses.mjs` writes the third-party license list on each build. If it cannot find a license text, the build fails.
- `backend/` is the Python version. Keep it as the reference until the Rust version in `core/` matches it, and ask before removing it. `core/` embeds the bundled fonts, catalog, and license texts from it.
- Outlines are merged with `linesweeper`.

## Two-computer rules
- Run `git pull` before you start work.
- Work on a branch, not on `main`.
- Commit and push the branch at the end of each session. Do not change the version number.
- Merge to `main` and change the version number only when I ask for a release.
