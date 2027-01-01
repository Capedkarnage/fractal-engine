## Licensing

Fractal Engine Runtime and Fractal Editor use a multi-license structure designed to keep the engine and editor free and open-source while ensuring developers retain 100% ownership and commercial rights over the games they build.

| Component | License | What This Means |
| :--- | :--- | :--- |
| **Editor** | **GPLv3** (`LICENSE`) | Any modified or redistributed versions of the Fractal Editor must remain open-source under GPLv3. The editor is not included in exported games. |
| **Engine Runtime & In-Game UI** | **MPL-2.0** (`LICENSE-RUNTIME`) | Any modifications to Fractal's runtime files must remain open-source under MPL-2.0. You may freely bundle and compile the runtime into commercial, closed-source games. |
| **Script Library & Build Glue** | **MIT** (`script-library/LICENSE`) | Permissively licensed so your game scripts (`res/*.rs`) and compiled script libraries (`fractal-user-scripts`) carry zero copyleft restrictions. |

### Building the Editor and Runtime

The default engine build contains only the runtime. Build or run the GPL-licensed editor explicitly with `--features editor`, for example:

```sh
cargo run --release --features editor
```

### Standalone editor releases

The standalone packager creates one executable containing the editor sources, Rust toolchain, Zig compiler and vendored Cargo dependencies. On first launch it extracts them to the user's cache and builds the editor offline; this takes several minutes and several gigabytes. On Linux, first-run progress appears in the terminal, or in a GTK 3 window when launched without a terminal (if GTK 3 is installed), otherwise in a `zenity` or `yad` window if either is on `PATH` (e.g. on NixOS). If that build fails, the window shows the location of the build log. Subsequent launches reuse that build. Game exports use the bundled compiler and dependencies.

Opening a script from the asset browser uses an installed VS Code or VSCodium. Install its recommended Rust Analyzer extension for completion and auto-imports.

To prepare a release, install a Rust toolchain with `rust-src` and both `x86_64-unknown-linux-gnu` and `x86_64-pc-windows-gnu` targets. Obtain Zig 0.15.2 for the release's host OS, and vendor the locked dependencies:

```sh
cargo vendor --locked --versioned-dirs <vendor-directory>
rustc --edition 2024 -O tools/standalone.rs -o fractal-packager
./fractal-packager --package <engine-source> <rust-toolchain> <zig-directory> <vendor-directory> <windows-runtime-directory> <output-executable>
```

The Rust toolchain and Zig must run on the release host. The Windows runtime directory must contain `libgcc_s_seh-1.dll` and `libwinpthread-1.dll` from the matching Windows GNU Rust toolchain. Build and run the Windows packager as an `.exe` to produce the Windows release. The output must not already exist. Name release executables `fractal-editor-linux-x86_64` and `fractal-editor-windows-x86_64.exe`. Use `--standalone-self-check` on a packaged executable to build and load the bundled test scripts without opening the editor. Native Windows first-run builds have not yet been verified.

### Your Games Are 100% Yours

Games created and exported with Fractal Engine (including your scripts, scenes, assets, and in-game UI) belong entirely to you. You can distribute or sell your exported games commercially or closed-source without restriction, provided any changes you make to Fractal's own engine or editor source files remain open-source under their respective licenses above.
