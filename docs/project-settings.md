# Project settings and scenes

The editor starts in the Project Manager. Enter a folder or use **Browse** to
choose one with the system folder dialog, then choose **Create Project** or
**Open Project**.
Double-click a recent project to reopen it. Each project has its own `res/`
folder and `project.fproj`; the asset browser shows that project's `res/`.
The folder for a new project must be empty. You can also launch directly with
`engine --project <folder>`. The parent of a new project folder must exist.
To create a new folder, browse to its parent and append the new folder name.
On Linux, the system dialog requires Zenity, KDialog, or YAD.
Use **File > Close Project** to return to the Project Manager, or **File > Quit**
to exit. Both ask before discarding unsaved changes.

The editor remembers panel sizes per project in `.fractal/editor-layout.fdat`.
Use the button beside **Console** to collapse it to the status line; expand it
from the status line. The line also displays information, warning, and error
counts for retained console output.
For scene Egui widgets, enable **Custom size** in the inspector and enter width
and height in points; zero leaves that dimension automatic.

Open **File > Game Settings** to edit the startup scene, window size and mode,
anti-aliasing, chunk sizes and render distance, fixed update rate, optional 3D
physics interpolation, and 2D and 3D gravity. **Apply and Save** writes
`project.fproj` in the project folder.
The desktop engine reads this file at startup; without it, the game's `Game`
defaults apply. Invalid settings or file errors are reported rather than
silently replaced.

Rendering, chunk, and physics changes apply immediately. The startup scene and
window settings apply on the next launch. **Game default** uses
`Game::DEFAULT_SCENE_PATH`; **Scene file** accepts a filesystem path relative to
the working directory or an absolute path. TAA supports one active viewport.
The browser currently uses the game's defaults instead of a local project file.

**3D physics interpolation** is enabled by default, including for existing
projects. It smooths 3D transforms between fixed updates for rendering and
introduces up to one fixed-update interval of visual delay. Disable it to render
the current simulation poses directly; it does not change physics simulation.

In the asset browser, right-click an `.fscn` file and choose **Set as Main
Scene** to save it as the startup scene. Apply or revert any unsaved Game
Settings first.

Use **File > Save** or **File > Load** to enter a scene path. Paths are relative
to the project folder unless absolute. Stop the simulation first. Saving over
an existing file requires confirmation; writes
use a temporary file before replacing the destination. A failed load leaves the
current scene intact, and failures are shown in the editor console. Saving to
another directory preserves relative prefab references.

## Export

Save your scene and settings, set a main scene inside `res/`, and use
**Export** next to File. Select Linux or Windows (x86-64). The export is placed
in the project's `export/linux` or `export/windows` folder. Replacing an
existing folder requires confirmation and replaces all its contents.

The export contains the runtime, scripts, settings, and a compressed,
obfuscated resource bundle. This is a deterrent to casual browsing, not
encryption: anyone with the game can recover its assets. Engine scene, prefab,
mesh, texture, and material asset loading reads from the bundle; scripts that
directly access `res/` with filesystem APIs cannot read bundled files that way.
Scripts can use `core::resource_pack::read_project_file` or
`core::resource_pack::read_project_text` with a `res/...` path in both the
editor and exported games.
Symbolic links and special files in `res/` cannot be exported.

Export builds from the engine source using Cargo and the `rustc` toolchain.
Install the selected Rust target and its native linker; cross-exporting Windows
from Linux uses `x86_64-w64-mingw32-gcc` unless a Cargo linker is configured. Cross-exporting
Linux from Windows also requires a Linux cross-linker and sysroot. Linux exports
require compatible system graphics drivers and Linux runtime libraries. If the
engine source cannot be found, set `FRACTAL_ENGINE_DIR` to its folder. If MinGW
runtime DLLs cannot be located automatically, set `FRACTAL_WINDOWS_RUNTIME_DIR`
to the directory containing `libgcc_s_seh-1.dll` and `libwinpthread-1.dll`.
