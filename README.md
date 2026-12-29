## Licensing

Fractal Engine uses a multi-license structure designed to keep the engine and editor free and open-source while ensuring developers retain 100% ownership and commercial rights over the games they build.

| Component | License | What This Means |
| :--- | :--- | :--- |
| **Editor** | **GPLv3** (`LICENSE`) | Any modified or redistributed versions of the Fractal Editor must remain open-source under GPLv3. The editor is not included in exported games. |
| **Engine Runtime & In-Game UI** | **MPL-2.0** (`LICENSE-RUNTIME`) | Any modifications to Fractal's runtime files must remain open-source under MPL-2.0. You may freely bundle and compile the runtime into commercial, closed-source games. |
| **Script Library & Build Glue** (`script-library/`, `src/build.rs`) | **MIT** (`script-library/LICENSE`) | Permissively licensed so your game scripts (`res/*.rs`) and compiled script libraries (`fractal-user-scripts`) carry zero copyleft restrictions. |

### Your Games Are 100% Yours

Games created and exported with Fractal Engine (including your scripts, scenes, assets, and in-game UI) belong entirely to you. You can distribute or sell your exported games commercially or closed-source without restriction, provided any changes you make to Fractal's own engine or editor source files remain open-source under their respective licenses above.
