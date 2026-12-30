# PocketFrame

A Figma-style design editor for phone-sized screens whose **export is built to be handed to an AI** (ChatGPT, Claude, ...) that writes the Roblox GUI. The app never calls an AI itself: it writes a zip, you upload it.

Product name: **BloxSketch**. The crates, the `pocketframe` binary, the `.pframe` extension and the `pocketframe-project` format id in `project.json` still carry the working name; renaming the last two changes what is written into files, so decide it deliberately rather than with a search-and-replace.

This repository is the **base**: the Rust core, the renderer (step 1 of BloxSketch), the editor session with its gesture state machine (step 2), a command-line front end, the app shell (step 3a): Slint screens, landscape design mode with floating toolbars, layers and inspector, and the main menu with the project store (step 3b): continue last project, recent projects, new project. Sign-in is the next layer (see *Not built yet*).

## What is in here

| Part | State |
|---|---|
| `crates/core`: scene graph (frames, rectangles, ellipses, text, buttons, images), constraints, auto layout, undo/redo (with transactions), `.pframe` project files, export bundle | built, 90 tests |
| `crates/render`: camera, display list, hit-testing, selection and resize handles, CPU reference rasterizer (shapes, gradients, text, images), PNG encode/decode, font-backed `TextMeasurer` | built, 121 tests |
| `crates/cli`: `pocketframe sample / inspect / render / export` | built, 13 tests (7 unit, 6 that run the real binary) |
| GPU backend for the renderer (wgpu or vello) | **not built yet**, it consumes the same display list |
| `crates/session`: pointer events to tap / drag / pinch / pan / marquee / resize, camera, selection, undo, saved view state | built, 36 tests |
| `crates/store`: project folder (`projects/<id>.pframe` + `index.json`), recent list, last opened project, saved camera and selection per project, atomic writes, recovery of a damaged index | built, 19 tests |
| `crates/app`: Slint UI shell (`bloxsketch` binary + Android `cdylib`), main menu, design mode in landscape, layers / inspector panels, pinch / wheel / touch input, autosave | built and tested on the desktop, 33 tests + 1 that needs a JDK; a debug APK has run on a phone (owner's report), **the release build has not been run yet** (see `crates/app/ANDROID.md`) |
| Sign-in (Google / Apple / e-mail), session state | **not built yet** |
| iOS | **not built yet** |

## Build, test, run

The whole workspace passes `cargo test --workspace --locked` (312 tests, 1 more needs a JDK) and `cargo clippy --workspace --all-targets --locked -- -D warnings` with rustc 1.97.0 (clippy also with `msrv = "1.91.1"`, which flags any std API newer than that toolchain). The workspace declares `rust-version = "1.91"` and nothing has been compiled with a 1.91 compiler, so that is checked indirectly: no clippy `incompatible_msrv` finding, and every one of the 599 registry packages in `Cargo.lock` declares a `rust-version` of 1.90 or lower or none (155 declare none, so for those the claim is untested). `.cargo/config.toml` makes Cargo pick dependency versions that fit the declared `rust-version` when it updates the lock.

```
cargo build --workspace --release
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings

cargo run -p pocketframe-app --bin bloxsketch        # the desktop app (needs a display)
cargo test -p pocketframe-app --test orientation_jvm -- --ignored   # JNI check against a real JVM (needs a JDK)

cargo run -p pocketframe-cli -- sample demo.pframe
cargo run -p pocketframe-cli -- inspect demo.pframe
cargo run -p pocketframe-cli -- render demo.pframe home.png --screen Home
cargo run -p pocketframe-cli -- render demo.pframe canvas.png --scale 1
cargo run -p pocketframe-cli -- export demo.pframe demo-export.zip --pretty
cargo run -p pocketframe-cli -- export demo.pframe home.zip --screen Home --no-previews

# five sample pictures (both screens, canvas, editor view with selection + marquee, 4x zoom)
cargo run -p pocketframe-render --example render_sample -- out/
```

Dependencies (resolved in `Cargo.lock`, 604 entries): serde 1.0.230, serde_json 1.0.157, thiserror 2.0.21, zip 2.6.1 (deflate only), imagesize 0.13.0, flate2 1.1.11 (zlib for PNG only, `rust_backend`, no default features), and for the app **Slint pinned to `=1.16.1`** (1.17 and later need Rust 1.92 or newer; 1.19.1 needs 1.95), `jni` 0.22.5 and, on Android only, `android-activity` 0.6.2 through Slint. Raise the Slint pin and `rust-version` together when the toolchain moves.

## How it works

**Authoring model.** Every node stores an ordinary design rectangle (`x, y, w, h` in pixels, relative to its parent) plus Figma-style *constraints* (left / right / center / left+right / scale, same vertically) and a sizing mode (`fixed`, `hug`, `fill`). Frames can have *auto layout* (direction, spacing, padding, alignment).

**Editing.** `Editor` wraps a `Document`. Every edit is a command with an exact inverse; after an edit the affected screens are laid out again and those layout changes join the same undo step. `resize_node` lets children follow their constraints, `set(.., PropChange::Rect)` is the raw variant. `begin_transaction` / `commit_transaction` / `rollback_transaction` make everything in between one undo step (a drag, a multi-node delete); undo and redo wait while one is open and history is not trimmed until it commits. Install the renderer's font book to make `Hug` text follow real glyph widths: `editor.set_text_measurer(Some(Box::new(FontBook::bundled())))`.

**Export.** The exporter turns the design rectangles into the values Roblox uses, so the AI never has to guess:

| Design | Roblox values in `design.json` |
|---|---|
| constraint left / right / center | `AnchorPoint` 0 / 1 / 0.5 with `UDim2` scale 0 / 1 / 0.5 and a pixel offset |
| constraint left+right | scale 1 size with a negative offset |
| constraint scale | scale values (`x / parent width`) |
| auto layout | `layout` block for a `UIListLayout` + `UIPadding`; children get `layoutOrder` and no `position` |
| fill / hug | `flex: "fill"` on the main axis, scale 1 on the cross axis / `automaticSize` |
| ellipse | `UICorner` with scale 0.5 |
| fill + opacity | `BackgroundColor3` + `BackgroundTransparency` (alpha and opacity folded together) |

Offsets are rounded to whole pixels because Roblox `UDim` offsets are integers.

**Bundle** (`export` output):

```
PROMPT.md      instructions + mapping rules + a worked example for the AI
design.json    the screens, already in Roblox terms
previews/      one PNG per exported screen, drawn by pocketframe-render (2 px per design px; --scale, --no-previews)
assets/        images used by the exported screens
```

Upload `PROMPT.md` and `design.json` (and the previews) to the AI and ask it to follow `PROMPT.md`. A bundle has a preview for every exported screen or none: if one screen cannot be drawn (for example too many pixels at the chosen `--scale`), the export drops all previews and says so on stderr, because `PROMPT.md` promises one per screen. Images need a Roblox asset id: upload them to Roblox, record the id with `Editor::set_roblox_asset_id`, and the export carries `rbxassetid://<id>`. Without an id the export warns and the prompt tells the AI to leave a placeholder.

**Project file** `.pframe` is a zip: `project.json` + `assets/`. Saving is deterministic; loading validates everything (ids, parent/child links, cycles, depth, sizes, image headers) before use.

## Renderer (`crates/render`)

```
Document --scene::build_display_list--> DisplayList (world space) --raster::draw_display_list--> Pixmap --> PNG
                                                  \--> a GPU backend later (same list, same formulas)
```

The **display list** is the contract between the model and any backend: a flat list of `Fill`, `Stroke`, `Image`, `Text` (positioned glyph instances), `PushClip` and `PopClip` items. Colours are straight sRGB `f32` with the node's opacity already folded into the alpha of its own paint (same rule as the exporter). Gradients are a start point, an end point and stops. The selection overlay is a second display list in screen space, so handles and outlines stay the same size at every zoom.

| Module | What it does |
|---|---|
| `camera` | `Camera { x, y, zoom }` (top-left world point + device pixels per design unit), zoom clamped to 0.02..64, zoom about a point, two-finger `pinch`, `fit_rect`, `visible_world_rect`, `clamp_center_to` |
| `scene` | model to display list; culls what is outside a world rectangle |
| `hit` | `hit_test`, `hit_test_touch` (finger slop), `resolve_scope` (select inside a frame), `nodes_in_rect` (marquee) |
| `selection`, `overlay` | ordered `Selection` (serde), 8 resize handles, `resize_rect` (no flip, minimum size, aspect lock), overlay display list |
| `raster` | CPU reference rasterizer: premultiplied `f32` pixmap, exact coverage for axis-aligned rectangles, signed-distance coverage for rounded rectangles and ellipses, clip stack, glyph rasterizer |
| `font`, `text` | TrueType parser (`glyf`, `cmap` formats 4 and 12), `FontBook` (family/weight/italic lookup, line breaking, layout, `TextMeasurer`) |
| `image`, `png` | PNG decode (every colour type and depth, `tRNS`, Adam7, CRC-checked) and encode; mip-mapped textures with trilinear sampling; `Stretch` / `Fit` / `Crop` |
| `render` | `render_viewport` (what the editor shows), `viewport_scene` + `draw_scene` (the design without the overlay, for hosts that draw the overlay themselves), `render_screen`, `render_canvas` (all screens), `frame_previews` (for `write_bundle`) |
| `sdf` | the signed-distance formulas a shader would reimplement |

Draw order for each node: fill, image, text, stroke, then the children (inside the clip when `clips_content` is set). Hidden subtrees are skipped; locked nodes still draw but are click-through for hit-testing unless asked.

Hit-testing rules: children before their parent and later siblings first; a clipping frame only reveals children inside its outline; screens are hit by their area, other frames only where they paint; a touch prefers an exact hit on a real node over the nearest node within the finger radius.

Text uses **Poppins** (SIL OFL 1.1, in `crates/render/assets/fonts`, feature `bundled-fonts`) as a stand-in for Gotham, which cannot be bundled. A document that asks for `Gotham` is drawn in Poppins without a warning; any other family the book does not have is drawn in Poppins with a one-time warning. Line height is the font's natural height (hhea ascent + descent + gap) times `TextData.line_height`, with extra leading split above and below the line.

Limits: no kerning, no shaping (complex scripts and ligatures do not work), no fallback font (a missing character draws the face's `.notdef`), JPEG images are drawn as a placeholder with a warning, a pixmap may hold at most 16 million pixels (a screen at `--scale 16` can exceed it, which is reported as an error), blending happens in sRGB space.

## Editor session (`crates/session`)

`EditorSession` owns the `Editor`, the `Camera` and the `Selection`. A host feeds `InputEvent`s (pointer down / move / up / cancel, wheel; positions in device pixels of the canvas view, times in ms) and gets an `Update { redraw, camera_changed, selection_changed, document_changed, edit_text, error }` back. `render(&FontBook)` draws the frame: screens, selection overlay, marquee.

| Gesture (select tool) | Result |
|---|---|
| tap on a shape | selects the child of the screen under the finger (a group is picked as a whole); tap on a screen's empty area selects the screen; tap on empty canvas clears |
| double tap | selects the deepest node; on text or a button it also sets `edit_text` so the host can open the text editor |
| drag a node | selects it if needed and moves it (whole design pixels); drag a selected group moves its children once |
| drag a handle | resizes the selection box (corner, edge; `set_lock_aspect(true)` keeps the ratio on corners; never flips, minimum 1 px); several nodes scale about the box |
| drag empty canvas or a screen's background | marquee; inside a screen it picks that screen's children, outside it picks screens; `set_multi_select(true)` adds to the selection |
| drag an already selected screen | moves the screen |
| second finger down | the edit in progress is rolled back, then pinch-zoom and pan about the midpoint; the finger left after a pinch keeps panning and selects nothing |
| `Tool::Hand` | one finger pans |

Moves and resizes replay the whole gesture from its starting point on every event inside one transaction, so a drag is one undo step and a cancel (`PointerCancel`, second finger, tool change, rotation) restores the document exactly. Children of an auto-layout frame are not draggable (the next layout pass would undo it; reordering is not built). Locked nodes are click-through and have no handles. The camera cannot leave the design: the view centre stays inside the bounds of the screens.

Toolbar actions: `undo`, `redo`, `delete_selection`, `duplicate_selection`, `fit_all`, `fit_selection`, `zoom_in`, `zoom_out`, `select` / `clear_selection` (the layers panel), `set_viewport` (rotation keeps the view centre fixed). `view_state()` / `restore_view()` carry the camera and selection for "Continue last project"; ids that no longer exist are dropped and a broken camera is repaired.

Thresholds live in `GestureConfig` (tap slop 8 pt, double tap 300 ms and 24 pt, hit slop 10 pt): untuned starting values.

## App shell (`crates/app`)

```
Slint UI (ui/*.slint)  <-->  shell.rs  <-->  AppController  <-->  EditorSession  --> Pixmap --> Image on the canvas
  UiState global            callbacks/timer    pure Rust            (crates/session)
```

- **Screens.** `Home` (the main menu, below) and `Design`: a full-bleed canvas with floating pieces on top: tool rail on the left (select, hand, multi-select, lock aspect), history and layer actions top right (undo, redo, duplicate, delete, layers panel), back button and project name top left, zoom pill bottom centre, and a right panel with **Layers** (tap to select, indented by depth) and a read-only **Inspector** (X, Y, W, H, opacity). Colours come from the logo (orange sampled near `#F0A040`, black). Buttons are 48 px squares. Text is Poppins (embedded, same files as the renderer).
- **Design mode rotates the screen.** `AppController` asks an `OrientationControl` for landscape when a project opens and for portrait when it closes. Desktop uses `NoOrientation`; Android uses `ActivityOrientation` (JNI, `Activity.setRequestedOrientation`). The canvas follows the new size and the view is fitted again until you first touch it.
- **Canvas input.** One finger or the mouse: `TouchArea` pointer events to `EditorSession` (id 0). Wheel: pans; Ctrl/Cmd + wheel zooms about the cursor. Two fingers: Slint turns them into a `ScaleRotateGestureHandler` pinch (centre + cumulative scale) which `PinchBridge` replays as two virtual pointers, so the session's tested pinch code does the zoom and pan. Slint releases the first finger when the second lands, and presses the leftover finger again when the pinch ends; the controller ignores that leftover press until it lifts, so it cannot drag a shape.
- **A Slint quirk the bridge corrects.** For touch, i-slint-core 1.16.1 (same code in 1.17.0 and 1.19.1) feeds the handler absolute increments but the handler multiplies `scale * (1 + delta)`, so its `scale` drifts: a measured 1.54x pinch read 1.69x. `PinchScale::TouchIncrements` (the default on Android and iOS) inverts that; `PinchScale::Relative` (desktop default) takes the handler's scale as is, which is right for a macOS trackpad pinch. A touch screen on a desktop machine would need `set_pinch_scale(TouchIncrements)`.
- **Redraws.** Input only marks the window dirty; one `Timer` (8 ms) asks the controller for a new picture and for the selection boxes. The selection outlines, handles and marquee are Slint rectangles over the picture (`src/chrome.rs`), so selecting something does not rasterize the design again. The picture is rasterized only when the design, the camera or the canvas size changes, at half resolution (`DRAG_RENDER_SCALE`, untuned) while a finger is down on a drag or pinch. The renderer is the CPU one, so speed on a phone is unknown.
- **Android.** `src/android.rs` is the `android_main` entry, `[package.metadata.android]` in `crates/app/Cargo.toml` configures cargo-apk. See `crates/app/ANDROID.md` for the commands and for what is and is not verified. The Android backend of Slint draws with Skia, the tests use the software renderer.

## Main menu and project store (`crates/store`, `crates/app`)

- **Menu.** Pure black with the logo. With a project that was open before: a big **Continue last project** button (name and "Opened 5 min ago"), **New project** and **Demo project** below it; with none: **New project** is the big button. Under that, the **Recent projects** list (most recently opened first, "Edited 2 h ago"); tap a row to open it, the trash can asks "Delete "name"? This cannot be undone." with Delete / Cancel before anything is removed. A wide window (landscape, desktop) puts the buttons left and the list right.
- **Continue and recents restore the view.** The camera and the selection are saved with the project and put back when it opens. Until you touch the canvas the saved camera is applied again after every resize, so the turn to landscape does not move what you were looking at. A project without a saved view is fitted.
- **Files.** `<data folder>/projects/<id>.pframe` (the core's own format) and `<data folder>/index.json` (list, last opened, view per project). Every write goes to a temporary file that is renamed over the old one. Ids are `[a-z0-9]` only and are re-checked when read, so a hand-edited index cannot point outside `projects/`. A damaged or newer-version index is kept as `index.json.damaged-<time>` and rebuilt from the project files (the menu shows a notice); list entries whose file is gone are dropped. The list shows at most 500 projects.
- **Where the folder is.** Windows `%APPDATA%\BloxSketch`, macOS `~/Library/Application Support/BloxSketch`, Linux `$XDG_DATA_HOME` or `~/.local/share` + `bloxsketch` (`default_data_dir`, pure and tested). Android: `AndroidApp::internal_data_path()` in `src/android.rs` (not compiled here). If the folder cannot be opened the app still works, shows a notice and keeps nothing.
- **Saving.** An edit is written 2 s after the first unsaved change (one write per burst), a camera or selection change only rewrites the small index. Leaving a project (Back) and closing the window save at once. If saving fails the notice says so; Back then keeps the project open once, a second Back leaves without saving. The "Demo project" is an ordinary stored project: it is created once and reopened with your edits.

## Decisions worth knowing

- Node opacity applies to the node's own paint (fill, stroke, text, image), not to its children, because Roblox has no group transparency outside `CanvasGroup`.
- One uniform corner radius per node (Roblox `UICorner` has one radius). No rotation, shadows or per-side strokes yet.
- Gradients must start at 0 and end at 1 (Roblox `ColorSequence` rule); angle follows `UIGradient.Rotation` (0 = left to right, 90 = top to bottom).
- Ids are never reused, so redo can always put a node back.
- `Fill` outside an auto-layout parent and `Hug` on nodes that cannot hug are treated as `Fixed`; a `Fill` child on the hugging main axis of its parent is treated as `Fixed`.
- Hug height of wrapped text is measured at the node's stored width; the editor repeats layout until stable. Without a `TextMeasurer` hugging text keeps its stored size; `FontBook` is the measurer to install (it rounds sizes up to whole pixels so a box never clips its own text).
- Limits: 50,000 nodes, depth 48, 500 assets of at most 25 MiB, text up to 10,000 bytes. `design.json` above about 200 KB is flagged (export fewer screens).
- Selection outline width (1.5 pt), handle size (12 pt) and handle touch radius (22 pt) are untuned starting values; they are constants in `overlay.rs`.

## Not built yet

1. GPU backend (wgpu, or vello) that draws the display list on a phone; the CPU rasterizer is its reference for correctness tests.
2. Editing tools on top of the session: creating shapes and text, editing the inspector numbers, text editing (a double tap on text shows a notice), snapping and guides, reordering inside auto layout, pan inertia, long press, glyph and display-list caching for 60 fps on big documents.
3. Accounts: Google / Apple / e-mail sign-in through platform bridges, token and session state. Also not in the menu yet: renaming a project, importing or exporting a `.pframe` from outside the app folder, cloud sync.
4. iOS, and the Android hardware Back button.
5. JPEG decoding in the renderer (needs a decoder crate), kerning and shaping, fallback fonts.
6. Roblox extras: `ScrollingFrame`, `UIAspectRatioConstraint`, per-corner radii, shadows, rotation.

## Unverified

- The Roblox API names and enums used in `PROMPT_TEMPLATE.md` (`UIFlexItem`, `UIFlexAlignment`, `Font.fromEnum`, ...) come from memory of the Roblox documentation. Nothing has been run in Roblox Studio, and no AI has been run on a real bundle yet.
- No pixel of the renderer has been compared with Roblox. Open questions: how the gradient extent maps to `UIGradient` for non-axis angles (the renderer uses the CSS rule: the line length is the projection of the box on the gradient direction); whether Roblox clips children to a rounded frame or only to its rectangle (the renderer clips to the rounded outline); how Roblox `LineHeight` distributes leading; the join style of outward strokes on rounded rectangles (the renderer rounds them); Gotham's real glyph widths (Poppins is narrower or wider per letter, so wrapped text can break at other places).
- The session's tests drive synthetic events only. No real touch screen was used, so the thresholds (slop, double tap, handle touch radius) are guesses. The new transaction methods in `crates/core/src/editor.rs` are tested from `crates/session/tests/transaction.rs`.
- A debug APK of an earlier state ran on the owner's phone and was slow to respond to taps. **The release build and the current drawing code have not run on any device**, nothing has been built for iOS, nothing draws on a GPU, the Android backend uses Skia while the tests use Slint's software renderer, and whether `setRequestedOrientation` works when called from the native thread is untested (the JNI call itself is tested against a real JVM with a fake activity).
- The desktop binary was started once under a virtual X display and drew the home screen; its buttons were not clicked there (the same clicks are tested through Slint's software window).
- The UI tests use synthetic touches, so Slint's pinch handling is exercised but not a real touch screen. The 30 ms window that recognises the leftover finger after a pinch (`PINCH_TAIL_MS`), the 8 ms redraw delay and the winit wheel scale (60 px per notch, read from the winit backend source) are not tuned.
- The project store and the menu were tested with synthetic input on the desktop software renderer and a temporary folder: new, edit, autosave, close, reopen, continue, delete with confirmation, a vanished file, a failed save, a damaged index. Not tested: a real Android data folder (`internal_data_path` was read from the android-activity 0.6.2 source, `src/android.rs` is not compiled here), a phone's app being killed (there is no suspend hook: an edit made in the last 2 s before the system kills the app is lost), two app instances on one folder, or a saved camera reopened on a screen with another pixel density (the camera is stored in device pixels per design pixel, so the same view looks different; it is clamped, not rescaled).
- The menu's row heights, button sizes and the 2 s autosave delay are choices, not measurements.
- The layers panel does not scroll to the selected row, and with the panel open it covers part of the fitted design.

No license is set for the project. Choose one before publishing the repository (the bundled fonts keep their own license, `crates/render/assets/fonts/OFL.txt`).
