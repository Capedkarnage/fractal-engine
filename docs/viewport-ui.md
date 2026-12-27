# Viewports and scene UI

Add a **Viewport** with an active camera beneath it. In its **Display target**
property, choose an object with an **Egui Widget (Viewport)**. The widget can
be on the viewport object or another scene object and displays that viewport's
rendered image. A viewport with no valid target is not displayed. Only one
viewport may target a given widget.
If a viewport finds multiple active cameras, the first is used and the others
are disabled.
Moving 3D rigid bodies are interpolated for rendering between physics steps;
their simulation transforms remain unchanged.
Its width and height are in egui points; zero fills the available space.
Arrange viewport widgets in egui layouts to show multiple views. TAA supports
only one active viewport.

Egui widgets beneath a viewport are laid out and clipped inside that viewport.
Widgets outside a viewport are screen-space UI. In the editor, their normal
layout and drawing are confined to the game preview and do not change the
editor layout.

In the editor toolbar, **Gizmos** is on by default and shows camera projection
and positional light markers in the editor viewport. **Colliders** separately
shows 2D and 3D collider outlines. Gizmos do not appear in game viewports.

When editing a scene, select an object and use **Move**, **Rotate**, or
**Scale** above the viewport. Drag an axis or rotation ring; **World** and
**Local** select the axis space. Enable **Snap** and adjust the move, rotation
(degrees), and scale increments in **Snap settings**. Snapping applies to the
change made by a drag. World rotation or scaling that would require a shear
cannot be represented by a transform; the editor automatically switches to
Local in those cases, and restores World when it is representable again.
Choosing Local explicitly keeps it selected.

Editor options, including render modes, gizmo tool and snapping settings,
camera speed, asset filter, console state, and panel sizes, are saved per
project in `.fractal`. The editor opens the configured main scene on startup;
if it cannot load, it builds the project scripts and retries.

Use **Ctrl+Z** or **Edit > Undo** to undo scene edits. A drag is one undo step.
The history holds 64 steps by default; change this in **File > Editor Settings**.
History is cleared when changing scenes. Asset-file operations and project
settings are not part of scene undo.

**Ctrl+S** and File > Save save the current scene, prompting for a path when
needed. They do not apply pending Game Settings. **F2** renames the selected
object; **Delete** removes it and its children. The scene-tree context menu
also offers Delete. The scene-tree title shows `*` when the scene has unsaved
changes. Closing or navigating away prompts only when there are unsaved
changes; pending Game Settings changes are also checked when closing a project.

In the asset browser, click to select an asset or folder, Ctrl-click to toggle
selection, and Shift-click to select a range. Double-click a folder to open it.
Right-click selected assets and choose **Delete** to move them to the system
trash, or **Delete Permanently** to remove them. With the asset browser focused,
Delete and Shift+Delete perform those actions respectively. Both actions ask
for confirmation.

While the editor is stopped, scroll over the viewport to adjust the editor
camera's movement speed. The current speed appears at the viewport's upper
right. Hold the right mouse button to look around and use WASD, Q, and E to
move; Shift temporarily increases movement speed.

To place a scene widget independently of its automatic layout, enable
**Position manually** in its Egui Widget inspector. Choose an anchor and set
the X/Y offsets in egui points; positive X moves right and positive Y moves
down. The anchor aligns the corresponding edge or center of the widget with
its viewport, or with the screen for widgets outside a viewport. Manual
positioning does not consume space in the parent layout.

Scene menu buttons are clipped to their viewport or screen-space area.
Editor-oriented widgets such as the scene tree and inspector can still create
tooltips or property popups outside those bounds.

The default `Game::egui_ui` draws the scene UI. Games overriding it should call
`scene.egui_ui(ui)` where they want scene UI drawn. Existing saved scenes with a
viewport and an Egui Widget (Viewport) on the same object are migrated to that
widget automatically.
