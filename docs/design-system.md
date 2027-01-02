# Design system

How the app looks and which pieces it is built from. Everything lives in `crates/app/src/shared/`: `ui.rs` (tokens, components and motion), `themes.rs` (catalog and active theme), `banner.rs` and `surge.rs` (brand and pixel art effects) and `assets.rs` (icons). Views use these pieces instead of loose colors and sizes, so every screen looks like the others.

## Principles

These principles come from the current code. They are not aspirations.

| Principle | How it applies |
| --- | --- |
| **Translucent glass** | The window requests `WindowBackgroundAppearance::Blurred` and a transparent title bar (`crates/app/src/app/mod.rs`). Surfaces (`panel`, `surface`, `well`…) are the theme background, tinted and with alpha, so the blurred desktop shows through. What floats on top (menus, screens, palette) is opaque: `popover_bg` and `screen_bg` have alpha 1 at any transparency. |
| **No lines in the chrome** | The title bar has no border (`title_bar_border = clear` in `ui::apply_theme`). Panels and the sidebar have a transparent `border_1()`; only the focused panel of a split shows a `petal().opacity(0.45)` border (`features/workspace/view.rs`). Dividers between panels are a 6 px gap (`DIVIDER`) with a 2×40 px handle that appears in `petal()` only on hover (`floating::divider_handle`): the splits, the docked browser column's left edge (`floating::dock_divider`) and the straight edges of a floating card. The sidebars’ inner edges use `ui::resize_handle` with the same hover treatment; dragging only resizes (both edges clamp), while each panel's own controls compact or hide it — compacting stops at the 48 px icon rail and hiding removes the panel, both independent and persisted. Inside, zones are separated by space and by the change of surface (`panel` → `surface` → `well`). |
| **Thin lines only in screens** | Inside an overlay screen there is a `ui::border()` line between header, body and footer (`screen_header` uses `border_b_1`, footers use `border_t_1`), and Settings rows use `border().opacity(0.5)`. No more are added. |
| **Petal as accent** | The brand pink (the theme's `accent`) is reserved for what is live and primary: the dot that pulses while the agent works, the paw and phase label above the composer, the focused panel, primary buttons and the welcome glow. It is not used as a background fill. |
| **Dense but calm** | `text_xs` is the most used size and `muted` the most used color (more than `fg`). Semantic color goes on icons, chips and card borders, not on large blocks. Animations last 220–420 ms and overshoot by no more than ~3 %. |

### Manual editor storyboard

The manual storyboard uses `surface` panels for processes. Read-only capture summaries use `well` cards, `raised` for the selected card and mono for the step number. A fixed two-line slot lets longer instructions wrap without changing the card height. While dragging, a compact floating copy shows the thumbnail, number and instruction on the opaque island surface with its existing shadow. The source dims in place until there is a new insertion point; then its old slot collapses and nearby cards immediately reflow around a card-sized `raised` placeholder with an `accent` outline. Left and right card halves insert before and after; free space in the card area, including an empty process, appends. Leaving the storyboard or cancelling restores its original layout; releasing on the preview commits the shown position. The shared entrance animations do not reflow siblings, so this interaction adds no animation. **Add card** and capture actions are secondary buttons; the card’s **+** adds a capture below. **Download image** and **Duplicate card** use compact icons with tooltips on cards and labeled buttons on the step screen. Download is disabled without a capture. Save is primary. The embedded footer separates by surface, while the storyboard overlay uses a thin footer rule.

Edit opens a separate window-wide overlay with `screen_header`, a Back action and Previous/Next controls, disabled at the ends. The scrollable body groups tool icons and hints, undo and redo, and step fields in separate surface boxes beside the original canvas and result preview. The active tool uses the selected outline button style with accent text. Destructive step deletion uses a danger outline (a trash icon on the card) before the shared confirmation and a danger button inside it. Steps without images show a **No capture** placeholder in both views.

## Color

### Where colors come from

```text
themes/*.json (Pi theme format)
  → themes::parse_pi_theme   → Theme (opaque colors 0xRRGGBB)
  → ui::Palette::new(theme, glass)   → roles with alpha (Transparency, Opacity) and AA-safe text colors
  → ACTIVE (global RwLock in themes.rs)
  → ui::fg(), ui::surface()…  (read via themes::palette(|p| …), no cx)
  → ui::apply_theme(cx)       → gpui-component colors (buttons, inputs, lists, menus)
```

- **Catalog** (`themes::load_catalog`): first the Gentle Shell themes embedded with `include_str!` from `crates/app/themes/` (`Gentleman-Cute`, `Gentleman-Sexy`, `Gentle`, `Studio`, `Studio Light`, `Clay`, `Clay Light`); themes installed in `<gentle-pi>/themes/` replace them by name. Then the user's themes in `<agent dir>/themes/` (`Source::Pi`) and the app's own in `dirs::data_dir()/osdy-code-desktop/themes/` (`Source::App`), then the example app themes in `crates/app/themes/examples/`, and finally the popular schemes in `SCHEMES`. Names are unique; the first one wins.
- **Initial theme** (`themes::pick_default`): the one saved in `dirs::data_dir()/osdy-code-desktop/settings.json` (key `theme`), otherwise `DEFAULT_THEME` (`"Mapache Voyager"`, an embedded app theme whose animated scene starts in Mapache Neon Tokyo and ends in a space city, `themes/examples/mapache-voyager.json`; also the theme before `init` runs). Pi's `settings.json` `theme` styles Gentle Shell's terminal and is not consulted.
- **Live changes**: `themes::select(index, cx)`, `themes::set_glass(glass, persist, cx)` and `themes::set_interface_size(percent, cx)` reinstall the palette or the size, call `ui::apply_theme` and refresh all windows. Because tokens are read on every render, no view stores colors.
- **Hot reload** (`themes::watch_user_themes`): every 2 s a background task compares the file names, sizes and modification times of Pi's and the app's theme folders (files only: the app's `previews/` and `examples/` folders don't count); on a change it re-reads them and `replace_user_themes` swaps them in, keeping the active theme by name (re-applying it if its file changed).
- **Backdrops** (`Theme::background`, `shared/backdrop/`): only app themes may have a `background` key (`scene`, `sceneCode`, `image`, `sky`, `speed`, `cell`, `dim`, `veil`; see `backdrop/model.rs` and `crates/app/themes/GUIDE.md`), because Pi's theme schema has `additionalProperties: false` and would reject the file. `backdrop::layer` draws it first in the workspace root, so every pane draws over it and the glass shows it at the window's transparency: the sky as stacked two-stop gradients, the image as a covering `img`, then the scene. A scene runs on its own thread in QuickJS (`backdrop/scene.rs`) with the kit in `backdrop/kit.js`; each frame leaves numeric drawing commands, plus the x, y pairs its paths point into, which the painter turns into quads, glyphs (`paint_glyph`, shaped once per character) and paths (`PathBuilder`, filled with a color or a linear gradient, or stroked), all inside one `paint_layer` so thousands of overlapping shapes skip GPUI's bounds tree. The kit's transforms (`save`, `translate`, `rotate`, `scale`) are applied in JavaScript, so the painter only ever sees window coordinates: a turned rect or ellipse arrives as a path, and a curve is flattened as finely as the scale it's drawn at. Glows are stacked faint discs (GPUI has no radial gradient, and no blend modes). The `veil` calms the middle of the window toward the theme's background. Pacing: the scene thread keeps its script under 8% of one core (`CPU_SHARE`: 24 fps when a frame costs ≤ 3 ms, down to 8 fps), and the window redraws at the scene's own interval (`ui::request_frame_in`); only while the window is focused and motion isn't reduced, otherwise one still frame per size. The person's **Scene motion** (`backdrop::Motion`, `backdropMotion` in the app's settings file) caps it: Smooth, Calm (12 fps), Still. Scenes are not design tokens: they are the theme's own art, like pixel art, so their colors are free.
- **Pixel art in scenes** (`kit.js`: `pixels(rows, palette)` and `g.pixels(art, x, y, size, alpha, flip)`): sprites written as rows of characters, each row's runs of one color precomputed as one rect, drawn snapped to whole pixels so 8-bit scenes stay crisp and cheap (a few hundred rects per frame).
- **Image camera** (`background.camera`, `model::Camera`, `model::image_rect`): a slow Ken Burns move over the theme's image (zoom toward a focus point, sideways drift), always covering the window. When a theme has an image and a scene (or a camera, which then runs an empty scene for its clock), the image is no longer an `img` element: each scene frame carries where the image sits (`Frame::image`), the canvas paints it there with `paint_image` (a GIF's frame chosen by the wall clock), and the scene gets the same placement as `g.image` / `g.fromImage(u, v)`, so what it draws on the picture stays on it as the camera moves. An image alone, without scene or camera, stays a covering `img`.
- **Picture effects** (`background.effects`, `model::Effect`, `backdrop/effects.rs`): Wallpaper Engine's Water Flow, Foliage Sway and Shine on the picture's own pixels, in polygon regions an agent reads off the coordinate grid (no painted masks). GPUI has no custom shaders, so they run on the CPU in the scene thread: each region is prepared once per display scale (its soft-edged mask and per-pixel phase, at most `PATCH_BUDGET` pixels and never finer than the window shows the picture), and each frame renders it into a patch (`Frame::patches`) that `paint_patches` uploads as a `RenderImage`, drawn over the picture where the camera puts it; the previous frame's patches are dropped from the atlas (`drop_image`). `flow` slides two copies half a cycle apart and crossfades them (a flow map, seamless); `sway` displaces each spot on its own phase; `light` takes the region's most light-like pixels (bright, brighter than around them, warm unless `"key": "bright"`) as its lights, blurs them into a halo screened over the picture once at prepare time, and only flickers that lit copy's alpha per frame. Their cost counts in the scene's pacing like a heavy scene: Rivendell's six regions take about 3 ms per frame at half scale in release.
- **Power** (`platform::power`, `backdrop::motion_now`): the app reads the power state every 20 s (macOS: Low Power Mode via `NSProcessInfo` and battery via IOKit's `IOPSGetTimeRemainingEstimate`; Windows: `GetSystemPowerStatus`, battery saver included; Linux: the `low-power` ACPI platform profile, and a discharging battery in `/sys/class/power_supply`). On battery Smooth slows to Calm, and saving power holds every scene still, whatever the person chose; Configuration › Appearance › Theme says so in Scene motion's one-line note, which otherwise describes the chosen option (`Motion::summary`), with the rules in an Info tooltip. Effects also share `TOTAL_BUDGET` pixels per frame, so many regions cost about what four do. Measured in release with the default window: a camera alone about 3% of a core at Calm, six effects about 4%, a busy scene 4–6%; a still theme 0%.
- **Scene previews** (`backdrop/preview.rs`): so the agent that writes a theme can see it, the themes watcher (`themes::watch_user_themes`) draws every app theme with a scene or a picture, active or not, after it changes (or, at launch, when its files are newer than its preview): four moments in a 1280 × 800 window, as SVG rasterized by resvg, into `themes/previews/<stem>.png`, and what a frame costs into `<stem>.txt`; for a picture, `<stem>.grid.png` (a labeled 0.1 grid with its effect regions outlined) and `<stem>.effects.png` (each effect at four moments a quarter cycle apart). The SVG mirrors `paint_frame` command by command (an ellipse is the same rounded box, a glow the same stacked falloff), and the sky, image, effect patches and veil are drawn as the window draws them.

JSON fields used by `parse_pi_theme` (the rest of Pi's format is ignored, except for the terminal's ANSI table):

| `Theme` | JSON | If missing |
| --- | --- | --- |
| `bg` | `export.pageBg`, otherwise `vars.bg` | `0xffffff` light / `0x0e0e11` dark |
| `fg`, `muted`, `faint` | `colors.text`, `colors.muted`, `colors.dim` | mixes of `fg` and `bg` |
| `accent`, `accent_active` | `colors.accent`, `colors.borderAccent` | `fg`; mix of `accent` and `fg` |
| `raised` | `colors.userMessageBg` | `mix(bg, accent, 0.14)` |
| `border` | `colors.border` | `mix(bg, fg, 0.25)` |
| `heading` | `colors.toolTitle`, otherwise `colors.mdHeading` | `warning` |
| `info` | `vars.blue`, otherwise `colors.syntaxFunction` | ANSI blue |
| `success`, `danger`, `warning` | `colors.success`, `colors.error`, `colors.warning` | fixed values |
| `selection` | `colors.selectedBg` | `mix(bg, accent, 0.25)` |

`light` is decided by the luminance of `bg` (> 0.5), or that of `text` if there is no background.

### Tokens

All are argument-less functions in `crate::shared::ui` that return `Hsla`.

| Token | Comes from | Used for |
| --- | --- | --- |
| `fg()` | `fg` | Main text, titles, values. |
| `muted()` | `muted` | Secondary text, subtitles, header icons, card bodies, loading states. |
| `faint()` | `faint` | Metadata, hints, icons inside fields, "N more" counters, a database that isn't online (its icon and name; its state beside it in `muted`; `warning()` wins on a copy with real data). `section_label` uses the accent. |
| `accent()` | `accent` | Interactive things: links, focus, selection, the current session, running jobs. |
| `petal()` | `accent` (the same color) | The brand: live dot, pixel paw, focused panel, glows, effects. |
| `petal_active()` | `accent_active` | Stronger variant of `petal`. |
| `champagne()` | `heading` | Tool card titles, Settings section icons, highlighted code. |
| `info()` | `info` | Models, tool chips, "running" state. |
| `success()` / `danger()` / `warning()` | same names | States; also on card borders with `.opacity(0.35)`. |
| `panel()` | background tinted 7.5 % or more, until the ground stands off it (light: 60 % white) | The panes in the middle, and any panel without a side. |
| `leading()` | background leaned 16 % toward `accent` (light: 10 %) | The panel at the window's leading side: the sidebar, Database's explorer. |
| `trailing()` | background leaned 13 % toward the theme's second color (light: 11 %) | The panel at the trailing side: the files. |
| `top_bar()` | background leaned 20 % toward `accent` (light: 24 %) | The title bar, over the ground. |
| `header()` | background leaned 13 % toward `accent`, alpha 0.75 | A panel's head or tab strip, over the panel (round its top corners: GPUI clips to rectangles). |
| `selected()` | background leaned up to 36 % toward `accent` (light: 24 %) | The row or tab chosen in a list. |
| `status_bar()` | background leaned 24 % toward `accent` (light: 20 %) | The bar at a panel's foot. Database's takes its connection's color when it has one. |
| `surface()` | background tinted 13 % (light: 9 %) | Cards (`card`), keys (`kbd`), secondary buttons. |
| `surface_hover()` | background leaned 24 % toward `accent` (light: 17 %) | Hover on rows and collapsible headers; active row in menus. |
| `raised()` | `raised` | User messages, the current workspace, active option of `segmented`. |
| `well()` | background 25 % darker (light: leaned 5 % toward `fg`) | Sunken: code, outputs, text fields, `segmented` frame. |
| `border()` | background tinted 20 %, alpha 0.69 (dark) / 0.8 (light) | Card borders and thin lines in screens. |
| `border_strong()` | `border`, opaque | Keys, frame of screens and islands, vertical separators. |
| `input()` | `border`, nudged to 3:1 | Text fields (`ui::field`, the Kit's `Input` border). |
| `screen_bg()` | background tinted 5.5 %, opaque | Full screens and palette. |
| `popover_bg()` | background tinted 6.5 %, opaque | Islands, menus, floating cards. |
| `backdrop()` | black, alpha 0.44 (dark) / 0.25 (light) | Veil behind screens (`scrim`) and shadow color of `island`. |

"Tinted" is `mix(bg, mix(fg, accent, 0.6), amount)`: the background leaned toward the text with a touch of the accent; "leaned toward" a color is `mix(bg, color, amount)`. The amounts are those at 100 % [Panel color](#panel-color). `Palette` also has fields without a public function (`window_bg`, `scene_ground`, `section`, `accent_deep`, `on_accent`, `danger_hover`, `danger_active`, `selection`, `scrollbar_hover`) that only `apply_theme` uses.

### Panel color

Each zone of a window has its own color, so panels are told apart without lines: the top bar and the leading side take the accent, the trailing side the theme's second color (`ui::second_color`: its `info` or, in the many themes whose `info` is the accent, the terminal's cyan), the middle stays neutral, and the ground between them is dark (light themes: leaned toward the accent). In every built-in theme the ground stands off each pane by at least 1.2:1 (`ui::tests::the_ground_stands_off_every_pane`): where the theme's background is too near black for that, the panes lean further. Over a scene or a picture the ground is a layer of its own (`scene_ground`, drawn by `backdrop::layer`), as solid as `window_bg`, and there what is behind also counts.

**Panel color** (`Glass::color`, key `panelColor`, up to `Glass::MAX_COLOR` = 1.5; until a person moves its slider it isn't written and is the theme's, `Glass::color_on`: 0.4 over a scene or a picture, which more would hide, and 1 elsewhere) is how far each zone goes from the one neutral tint all had (0 %: panels tinted 4.5 %, cards 9 %, no top bar, head or scene ground; `ui/plain.tsv` holds those bytes for every theme) to its own color (100 %), or past it.

A theme file with `"clearTopBar": true` (`Theme::clear_top_bar`, in all the bundled themes with a scene) leaves the top bar without its color, and the scene there without the panels' ground (`backdrop::layer`), so it shows bare behind it.

While the zones have a color, the panels stand off the top bar by the gap between panels (`ROW_GAP`, 6 px; `workspace::render::bar_gap`); at 0 % they start right below it.

Choose the token by where the panel is drawn, not by what it holds; a panel that can be at either side asks for the one it is at.

### Transparency, Blur and Opacity

Configuration › Appearance › Theme has these three sliders, 0–100 % each, beside Panel color, saved as `transparency`, `blur` and `opacity` (0–1) in the app's `settings.json` (`themes::Glass`, `read_glass`/`write_glass`; a missing key takes its default, so an older file keeps its transparency). Dragging applies live; the file is written on release.

- **Transparency** (default `DEFAULT_TRANSPARENCY = 0.6`, or `0.15` on Linux, where the compositor usually doesn't blur behind the window and a sharp desktop would show through): how much the desktop or the theme's backdrop shows through. `Palette::new(theme, glass)` fades each glass role from a solid alpha toward a floor (`fade(solid, floor)`): `window_bg` 0.9 → 0.3, `panel` 0.93 → 0.16, `surface` 0.94 → 0.4, `surface_hover` 0.96 → 0.55 (0.65 on dark themes), `selected` as `raised` 0.96 → 0.7, `status_bar` as `surface`, `well` 0.92 → 0.45. At 100 % Panel color a zone keeps more of its own: `window_bg` and `scene_ground` 0.95 → 0.45, `leading`, `trailing` and `top_bar` 0.97 → 0.6, so a scene shows mostly through the middle. The chrome (the window's ground: title bar, the gaps between panes) follows it fully. Above 80 %, the extreme stretch trades contrast for clearer glass: it ramps the window and text-area alphas down to 20 % of what they'd otherwise be, before Opacity. `popover_bg` and `screen_bg` do not change.
- **Opacity** (default 0.2): how solid the **text areas** are — `panel` (panes, sidebars, the conversation, terminals), and on it `surface` (composer, cards), `surface_hover`, `raised` (selected rows, user messages) and `well` (code, diffs, the editor). Each starts from the transparency's fade, held at its **AA floor** (below) up to 80 % Transparency and relaxed beyond. Opacity takes the resulting `low` alpha toward opaque: `alpha = low + (1 − low) × opacity`.
- **Blur** (default 0): softens the theme's own backdrop, not the desktop (the window keeps GPUI's `Blurred` background as it was; no private APIs). A picture is blurred for real (`backdrop::blurred_picture`): GPUI has no blur shader, so the decoded frames are shrunk and blurred once on a background thread (`gentle_core::glass::PictureBlur`: sigma up to 2 % of the picture's longer side, at least half size so a GIF's blurred copy adds at most a quarter of its frames' memory; in 5 % steps, `blur_percent`), drawn instead of the sharp picture once ready, and dropped from the atlas (`drop_image`) when the strength or the theme changes. Picture effects work on the same blurred picture. An animated scene is redrawn every frame, so it is faded toward the theme's background instead (`scene_fade`, up to 50 %): no per-frame CPU blur. Themes without a picture or scene have nothing to blur; the slider is disabled with a note.

### Contrast (WCAG AA)

Through 80 % Transparency (`ui::SAFE_TRANSPARENCY`), glass text areas target **WCAG AA** over their modeled backings. The floor doesn't rely on blur: a uniform white backdrop stays white when blurred. The math is `gentle_core::contrast` (relative luminance, contrast ratio, compositing on sRGB channels, `min_alpha`, `readable`).

| Role | Target | Why |
| --- | --- | --- |
| `fg`, `muted`, `accent` (links) | 4.5:1 (`AA_TEXT`) | Body text. |
| `faint` (hints, timestamps, placeholders), `info`, `success`, `warning`, `danger` (status icons, dots, counts) | 3:1 (`AA_UI`) | De-emphasized text and status marks that sit next to a label or icon. |
| `input` (input borders, `c.input`), focus (`ring` = `accent`) | 3:1 | The boundary of a control. |
| `on_accent` on `accent` | 4.5:1 | Labels of accent buttons. |
| `border`, `border_strong`, `selection`, dividers, scrollbars | — | Decorative: separation comes from space and surface changes. |

Two corrections in `Palette::new`, in this order:

1. **Ink**: each color above is nudged toward white or black, whichever gets there with less, by the least amount, until it meets its target on every backing text sits on (`popover`, `screen`, and `panel`, `leading`, `trailing`, `surface`, `surface_hover`, `raised`, `well` at `INK_COVERAGE = 0.92` over black and white; `top_bar`, `header`, `status_bar` and `selected`, which are small and can be solid, as they are). `selected` gives way before the ink does: it takes the most accent, from 36 % down to 28 % (light: 24 to 18), on which the text already reads. Colors that already read are untouched, so most themes keep their own `fg`; dim `muted`/`faint` picks are what usually move. 0.92 is a balance: lower keeps more glass but recolors more (at 0.85 Solarized's blue and Gruvbox's orange turned pale), 1 only fixes colors that fail on the theme's own background but leaves panes nearly opaque.
2. **Floor**: `min_alpha` finds the least alpha that keeps all of those colors at their targets. With a sky and no picture, it checks the theme's sky stops plus its background color, so scenes can show through clearer panes. Pictures and backdrops without a sky fall back to black and white, as does the desktop under `window_bg`. Cards and wells account for the `panel` beneath them.

The gaps follow Transparency without a contrast floor; the title bar has one from 40 % Panel color on (`Glass::SCENE_COLOR`). `ui::tests::every_builtin_theme_meets_aa_over_its_backings_in_the_safe_range` checks every built-in theme, on each zone, at the defaults, at 0 %, and at the 80 % safe limit, with Panel color at 0, 100 and 150 %.

**OLED themes** (`Theme::oled`, today only *OLED Black*) ignore transparency and opacity: `window_bg`, `panel`, `well` and `screen` are opaque `#000000` so an OLED panel turns those pixels off, and cards, menus and user messages are opaque layers just above black. Don't add tints or glows that would light large areas in that theme. In every theme on true black (`bg` `#000000`: *OLED Tokyo Night* and *Neural Horizon* too) the panes, wells and ground are black, and Panel color shows only in the top bar, heads, chosen rows and status bar; the scene, if any, keeps the gaps.

**Solid themes** (`Theme::solid`, set with `"solid": true` in the theme file — today *Studio*, *Studio Light*, *Clay* and *Clay Light*) ignore Transparency and Opacity the same way, but in the theme's own colors: every glass role (`window_bg`, `panel`, `well`, `screen`, cards, user messages, borders) renders opaque, so the whole palette is the same whatever the sliders say. The floating layers (`popover_bg`, `screen_bg`) are unchanged; text colors still get the AA nudge, against the opaque backings.

### gpui-component

`ui::apply_theme(cx)` switches `ThemeMode` to light or dark according to `Palette::light` and rewrites the gpui-component colors, so the stock components already match:

| gpui-component | Token |
| --- | --- |
| `primary`, `button_primary`, `ring`, `link`, `progress_bar`, `slider_bar` | `accent` (hover: `accent_active`; text: `on_accent`) |
| `button`, `secondary`, `muted` | `surface` (hover `surface_hover`, active `raised`) |
| `danger`, `button_danger` | `danger` |
| `list_hover` / `list_active` / `tab_active` | `surface_hover` / `selected` / `selected` |
| `popover` | `popover_bg` |
| `input`, `window_border`, `scrollbar_thumb` | `border_strong` |
| `title_bar`, `title_bar_border`, `tab_bar`, `tab`, `list`, `scrollbar` | transparent |
| `radius` / `radius_lg` | 8 px / 12 px at 100 %, times the interface size |
| `font_size` / `mono_font_size` | 16 px / 13 px at 100 %, times the interface size (see [Interface size](#interface-size)) |

### SQL colors

The SQL of the Database screen (the scripts, and the preview of what a form or an import will run) has colors of its own, chosen in Configuration › Appearance › SQL colors. Chats, the file viewer and diffs keep the kit's highlighter and its `highlight_theme`.

- **The parts** (`gentle_core::sql::highlight::Part`): keywords (with the types), texts (`N'…'` whole), numbers, comments, functions, names and operators. A name is anything that isn't the language's: bare, dotted, `[between brackets]`, `@variable`, `#temp`, and also `NULL`. Operators are the symbols, commas and parentheses, and `AND OR NOT IN IS LIKE BETWEEN EXISTS HAVING AS`. A function is one only before its parenthesis, so `LEFT JOIN` is a keyword and the `Log` of `INSERT INTO Log (a)` a name.
- **The highlighter** (`shared/sql_colors.rs`): `sql_colors::follow` gives it to an editor; use it in every new SQL editor of that screen. It reads with the lexer of `sql::tokens`, shared with the batches and the completion, and a change reads again only the pieces it touches. It looks the colors up each time it draws, so a choice reaches the open editors at once.
- **The sets** (`gentle_core::sql::colors`): each has a table for dark themes and another for light ones. *Like the theme* uses the kit's two tables, the colors these editors always had; since the lexer knows more words than the kit's grammar (`ON`, `DECLARE`, `GETDATE`, `[dbo]`, decimals…), more of them have their part's color. *Management Studio* has its hues, moved just enough to reach 4.5:1 on every built-in theme's editor, and *High contrast* reaches 7:1 (`every_ready_set_reads_on_every_themes_editors`).
- **Custom**: a color chosen by hand starts from the set that was on and is kept only for the kind of theme in use, dark or light. Choosing another set keeps it in its card until a new one is started. A color under 4.5:1 on the editor's ground (`popover_bg()`) is told with its ratio, and never refused.

### SQL functions panel

`features/database/functions/panel.rs`: an `island` over the editor, in window coordinates, 880 × 540 px at most. It goes under the cursor's line, or over it where there is more room, and never covers it (`panel::place`, tested). Three columns, told apart by space: the groups with their counts (`selected()` marks the chosen one, and the only line is the one before the database's own), the list (name in `ui::mono()`, what it does in `muted`; the pointed row has an `accent` border over `surface_hover()`) and the card on `surface()`, whose code uses the [SQL colors](#sql-colors). Under 840 px the groups become a button with a menu. Pointing at a row shows its card after 90 ms, so crossing others on the way doesn't change it. The keyboard stays in the search: ↑ ↓ choose, Tab and Shift+Tab change the group, Page Up and Page Down scroll the card, Enter writes, Esc closes.

While the parameters of a function just written are filled (`functions/filling.rs`), each has a 1 px `accent` frame at 0.55, and the current one a ground of it at 0.18 (the editor's range decorations). A 344 px island under the line says what it is and, when it takes a word from a list, offers them. It hides while the editor's own suggestions are open.

### Light and dark

Views do not branch by mode: they use tokens. The differences live in `Palette::new` (alpha of `window_bg`, untinted `well` in light, alpha of `border`, white `on_accent` in light, softer `backdrop`) and in `apply_theme` (gpui-component's `overlay`). If something really needs it, read it with `themes::palette(|p| p.light)`.

## Typography

- **UI font**: gpui-component's (`cx.theme().font_family`); with none chosen the app leaves it alone, and a font chosen in Configuration replaces it (see [Fonts](#fonts)). `ui::island` sets it explicitly so a menu opened from a monospaced bar does not inherit that font.
- **Monospaced**: `ui::mono()` returns the code font: the family chosen in Configuration, else `"Menlo"` on macOS, `"Consolas"` on Windows and `"DejaVu Sans Mono"` elsewhere. It is a function, not a constant: call it where the text is built, never keep its result in a `static` or `const`. It is used for paths, settings values, code, counters, clocks and tokens. `well_box` and `kbd` already apply it.
- **Scale**: the rem is gpui-component's `font_size` (16 px at 100 %), so `text_xs` = 12 px, `text_sm` = 14 px and `text_base` = 16 px. Every other size is written in rems too: `.text_size(rems(13. / 16.))` is 13 px at 100 %. The px values below are at 100 %.

| Size | Weight | Where |
| --- | --- | --- |
| 10 px | `SEMIBOLD`, uppercase | `section_label` |
| 10.5 px | normal | `chip`, `kbd` |
| 11–12 px | normal | Hints, status chip rows, tool subjects in `ui::mono()` |
| 13 px | `SEMIBOLD` | Card title (in `champagne`); card body in 13 normal |
| 14 px | normal / `SEMIBOLD` | Message and composer text; titles of error cards and dialogs |
| `text_xs` | normal | Screen subtitles, rows, metadata (the most used) |
| `text_sm` | normal / `MEDIUM` | Row titles, empty and loading states; title of a chip's card |
| `text_base` | `SEMIBOLD` | Screen title in `screen_header` |
| `text_lg` / `text_xl` | `SEMIBOLD` | Agent name, onboarding hero |
| 17 px | `SEMIBOLD`, `petal` | Effort control title |
| 34 px / line height 42 | `BOLD` | Welcome heading |
| 72 px and up | `EXTRA_BOLD`, `petal` | The word at the end of the welcome |

`SEMIBOLD` is the weight for titles; `MEDIUM` for small titles inside floating cards; `BOLD` and `EXTRA_BOLD` only in the welcome.

### Fonts

Three fonts can be chosen in Configuration › Appearance › Fonts (`features/settings/fonts.rs`): the interface font, the code font and the terminal font. With none chosen every surface uses exactly the font it always had.

- **Interface**: replaces gpui-component's `font_family`.
- **Code**: `ui::mono()`, and the kit's `mono_font_family` (inputs, editor, diffs).
- **Terminal**: `ui::terminal_mono()`, used by terminal panes. Unset, it follows the code font's family, never its size. A Nerd Font the user installed and picks here makes terminal icons render; the app does not download fonts.
- **Sizes**: Code and Terminal each have their own size in px at 100 % zoom (`gentle_core::fonts::MIN_SIZE`–`MAX_SIZE`), next to the picker as a number field; `ui::code_rems` and `ui::terminal_px` apply them on top of the zoom. Every text in `ui::mono()` takes its size from `ui::code_rems(N)` (N is its px at 100 % and the default code size, so nothing moves until a size is chosen); canvas text sized in px times the canvas zoom multiplies by `ui::code_scale()`. Kit inputs follow `theme.mono_font_size`, which is the code size too. The interface has no size of its own (`FontSlot::has_size`): Interface size (the zoom) sets its text and the rem together, so its row leaves the size column empty and the Reading Desk caption shows the zoom.
- **Changing them**: `themes::apply_fonts(Fonts, cx)` applies and persists every slot in one refresh and one write (`FontSlot::{Interface, Code, Terminal}`; `None` is the default family). The screen calls it once per chosen family or committed size, never while previewing. Don't write the keys or the kit theme by hand.
- **Apply at once, undo from a toast**: there is no Apply or Save. Hovering a family in the picker, or moving to it with ↑/↓, previews it in the Reading Desk only (`preview_fonts` lays the family under the cursor over the applied fonts); a click or Enter applies it with `apply_fonts`. A size field previews a valid number while it is typed and applies it on Enter or when the field loses focus; an empty, mid-typing (`12.`, `1`) or out-of-range value puts the applied size back (out-of-range also outlines the field meanwhile). Esc in a size field cancels the edit: the applied size comes back and the field loses focus, without closing Configuration. Every applied change shows one `Notification::info` toast, "Code font changed to IosevkaTerm. Click to undo." (or "… reset to default", "Terminal font now follows the code font", "… size changed to 15 px"); a click puts back only that slot's previous family or size, so newer changes to other slots stay. A newer change replaces the toast. The size fields follow the applied sizes (after an undo too) unless the user is typing in one.
- **The picker**: a popover with a search field and the installed families (`all_font_names()`, read when it opens), a Default entry first while not searching, ↑/↓/Enter/Esc. Code and Terminal list monospace families first: the list shows sorted by name at once, and the monospace families lift to the top when a background scan of the font metadata arrives (CoreText's monospace trait on macOS, fontdb's `monospaced` flag elsewhere; `platform::font_metadata`, read once per session without loading faces). The list logic is `gentle_core::fonts::picker_rows`. Hover and ↑/↓ move one shared highlight, which is also what the desk previews; Enter or a row click applies the family, and Esc closes the picker without applying.
- **Reading Desk** (`features/settings/reading_desk.rs`): a collapsible panel between the Fonts label and the font rows, open by default, so a picker opening below the rows never covers it. Its header is a chevron and `ui::section_label`, with a note that turns `accent` ("Previewing · click or Enter to apply") while it shows something the app does not use yet. It shows three tiles in the theme library card frame (`rounded_xl`, `border_2`, a `rounded_lg` preview well with a 70 % border, a caption row): Interface on `ui::raised` with a title, a muted line and an accent pill; Code and Terminal on the theme's terminal background, with the theme's ANSI colors for keywords, strings, comments, the prompt and diff counts, and the first eight ANSI swatches under the terminal. The three tiles share one width and fixed bands (a 44 px glyph band and a 92 px sample band, times the interface zoom), so they stay aligned whatever family or size each previews: the glyphs (`Aa Éé Ññ`, `O0 Il1 {}`, `❯ ~/`) draw at a fixed 26 px to show the shape, the sample draws the real size and clips extra lines instead of growing, and the terminal's swatches sit in the glyph band. The caption names the previewed family and size. The terminal sample uses the previewed code family when no terminal family is chosen. It does no work beyond drawing those fixed strings.

### Interface size

Configuration › Appearance › Theme has an **Interface size** row (80–150 %, default 100 %, 10 % steps; `−`, `+`, Reset), and ⌘= (also ⌘+), ⌘- and ⌘0 (Ctrl elsewhere, and the app menu's Zoom In, Zoom Out, Actual Size) do the same in any window. Key bindings run before a terminal's key handler, so they never reach the shell. The size is a whole percent (`Themes::interface_size`; the steps and limits are `gentle_core::interface_size`), saved as the factor `interfaceScale` in the app's `settings.json` next to `transparency`; a hand-set `1.25` stays 125 % (useful under WSLg, where the desktop is scaled but GPUI sees scale 1) and the next step lands on the 10 % grid.

`ui::apply_theme` sets gpui-component's `font_size` to 16 px × size (and `mono_font_size`, `radius`, `radius_lg` in proportion); gpui-component's root makes that every window's rem size on each frame. So everything in rems follows: Tailwind-style spacing (`p_2`, `gap_3`, `rounded_lg`), `text_*`, the stock components, and the app's own sizes, which are written as `rems(px_at_100 / 16.)` (dividing by 16 is exact, so 100 % is pixel-identical). One convention, no scaling helper:

- **Text, and lengths that hold or sit next to text** (row and bar heights, label and table columns, screen, popover and panel widths, icon boxes, key caps, island radius and padding, the title bar, the sidebar) are `rems(N / 16.)`.
- **Math against real pixels** (bounds, viewport, a measured pane width for a breakpoint like `NARROW`) converts with `rems(N / 16.).to_pixels(window.rem_size())`.
- **Stay px**: hairlines and 1–2 px gaps, shadows, entrance offsets in animations, painted art and effects (banner, surge, backdrops, the welcome finale's stage and particles, the water reminder's drops and glass, the music equalizer, the commit graph's lanes), user-dragged geometry (floating cards, splits, minimum pane sizes, the devices dock, the browser dock's width) and the window's own size. On macOS the traffic lights keep their place in a taller title bar.
- **Measured things follow the rem**: the terminal measures its cell again at the new font size (13 px at 100 %) and resizes the PTY; the conversation list and the Markdown preview re-measure their rows (a GPUI `list` only does that by itself when its width changes).

## Spacing and radii

Values are at 100 % interface size; they are rems, so they grow with it (see [Interface size](#interface-size)).

| Radius | Size | Used in |
| --- | --- | --- |
| `rounded_md` | 6 px | `chip`, `kbd`, `segmented` options |
| `rounded_lg` | 8 px | `well_box`, `field`, `segmented` frame, list rows, icon boxes |
| `rounded_xl` | 12 px | `card`, panels, sidebar |
| `rounded_2xl` | 16 px | `screen` panel, palette |
| `rounded(px(18.))` | 18 px | `island` |
| `ISLAND_ROW` | 12 px | Rows inside an `island` with `p(px(6.))`: their corners follow the island's |
| `rounded_full` / `rounded(px(999.))` | pill | Status dots, send/stop buttons, welcome primary button |

Recurring sizes:

| Where | Size |
| --- | --- |
| Window body | `px_1p5`, `pb_1p5`, `gap_1p5` between sidebar and panels; 6 px divider |
| `screen` | 32 px margin around the panel; fixed width or, without width, `size_full` with `max_w` 1280 |
| `screen_header` | `px_5`, `py_3`, `gap_3` |
| Screen body | `p_4`, or `px_4 pt_4` with sections in `gap_3` |
| Screen footer | `px_4`, `py_3`, `gap_2` |
| Card header | `px_3`, `py_2`, `gap_2`; body `px_3 pb_2` |
| Settings section | `card().p_4()` (`features/settings/layout.rs`) |
| Fields | `field` is 34 px tall; 30 px in compact bars |
| Chip card | 360 px wide, `p_3`, list with `max_h` 380 |

Current screen widths: Providers 640, Onboarding 720, Sessions and Usage 760, Settings 960 (720 tall, with a category rail on `surface` that turns into a picker below 820 px); Profiles, Memory and Agents use `screen(None)` (Profiles caps it at 1100 × 760).

## Surfaces and components

Surface order, back to front: window (`window_bg`) → `panel` → `card` (`surface`) → `well_box`/`field` (`well`, sunken). `raised` marks what is selected. `island` and `screen` float, opaque.

| Piece | What it is | When |
| --- | --- | --- |
| `card()` | `rounded_xl` column, `surface`, `border` border | Tool cards, Settings sections, usage cards. |
| `well_box()` | `rounded_lg` column, `well`, `ui::mono()`, `text_xs` | Code, command outputs, diffs, stderr. |
| `chip(text, color)` | 10.5 px pill: `color` text, `color.opacity(0.12)` background, `color.opacity(0.22)` border | Model, state, counts, "current", "N unsaved". |
| `wash(color)` + `ink_on(color, surface)` | A solid surface with 15 % of a tone, and text on it nudged to 4.5:1 | What is marked with a color and has text on it: a database connection's environment (chip, status bar). The word always goes with the color. |
| `kbd(text)` | 20 px key in `ui::mono()` | Shortcut hints that are not an action on their own: `↑↓`, `←→`. |
| `key_button(id, text)` | `kbd` with a pointer; hover lifts the text to `fg` and the border to `petal().opacity(0.6)` | A hint that stands for one action in a footer legend or dialog (`↵` run/submit, `esc` cancel); add `.on_click` doing what the key does. Screen headers don't show `esc`: they have the close X, and Esc still closes. |
| `section_label(text)` | 10 px `SEMIBOLD` in `faint`, uppercase | Heading of a group. |
| `field()` | 34 px row, `well`, `border_strong` border | Frame for `Input::new(..).appearance(false)`, with an optional icon on the left. |
| `segmented(id, labels, selected, on_select)` | Text options inside a `well` | Two- or three-option toggles ("This project / All projects"). |
| `icon_segmented(id, options, selected, compact, on_select)` | The same with an icon before each label; `compact` leaves only the icons, with their labels as tooltips | A choice of views or kinds that has to fit a narrow pane (Grid / Chart). |
| `island(cx)` | Opaque floating card, radius 18, `border_strong().opacity(0.8)` border, shadow with `backdrop()` | Composer menus, chip cards, task island, onboarding groups. |
| `screen(width)` + `screen_header()` | Veil + centered panel; header row | Every overlay screen (see Patterns). |

```rust
// Card section with a title and sunken content.
ui::card().p_4().gap_2()
    .child(ui::section_label("Task"))
    .child(ui::well_box().px_3().py_2().text_color(ui::fg()).child(task));

// Search field.
ui::field()
    .child(Icon::new(IconName::Search).small().text_color(ui::faint()))
    .child(Input::new(&self.filter).appearance(false).small());

// Floating menu with rows that follow the island's corners.
ui::island(cx).p(px(6.)).child(
    div().px_3().py_1p5().rounded(px(ui::ISLAND_ROW))
        .hover(|s| s.bg(ui::surface_hover()))
        .child(label),
);
```

A gpui-component menu that should look like the island is opened with `Popover::appearance(false)` and its content wrapped in `ui::island(cx)` (see `chip_popover` below).

Presentation utilities in the same module: `split_path` (prefix `~/a/b/` and leaf, to show the prefix dimmed), `tail` (last N lines and how many were hidden) and `format_duration`.

## Motion

| Function | Duration | Curve | Effect | Typical use |
| --- | --- | --- | --- | --- |
| `appear(id, el)` | 220 ms | `ease_out_quint` | Opacity 0→1 and relative `top` from 6 px to 0 | First appearance: rows, Settings content, usage cards. |
| Workspace sidebar slide | 220 ms | Ease-out quint | Clips a full-width sidebar while animating its allocated width and adjacent gap; reverses from the current fraction. | Files sidebar visibility, immediate with reduced motion. Resizing an open sidebar follows the pointer directly. |
| `appear_after(id, delay, rise, el)` | `delay` + 420 ms | ease-out-quint computed by hand (the wait stays linear) | Opacity and relative `top` from `rise` px | Staggered entrances (welcome, onboarding steps). |
| `pop_in(id, el)` | 340 ms | `spring` | Opacity and relative `top` from 12 px | Screens, dialogs, palette. |
| `popover_in(id, el)` | 300 ms | `spring` | Opacity only, without changing the measured size | Content inside an `island` or a popover. |
| `scrim(id)` | 220 ms | `ease_out_quint` | `backdrop()` veil fading in | Behind a panel (`screen` already adds it). |
| `veil(id)` | 220 ms | `ease_out_quint` | `popover_bg()` at 88 % fading in, no travel | The drop target: the agent tab while files are dragged over it. |
| `pulse(el)` | 1400 ms, repeating at ~30 fps | `pulsating_between(0.35, 1.0)` | Breathes the opacity | Live indicators: running agent and tab dots. |
| `spinner(size, color)` | 800 ms a turn, ~30 fps | linear | The `Loader` icon turning | Loads that stay on screen: expanded vertical tabs, running jobs and generative UI. |
| `shimmer(text, base, highlight)` | 2000 ms sweep, ~30 fps | smoothstep band | A highlight crossing the text | "Working…", "Thinking…", "Starting gentle-shell…". |
| `orbit(color, radius)` | 2400 ms a lap, ~30 fps | linear | A short bright streak running clockwise round a rounded box, its tail fading; a radius past half the box runs a circle | Round the composer's action button while the agent works (`petal`, 3 px outside it; Bar's framed Stop by its corners, none for Prompt); round compact vertical tabs while their agents work (`accent`). |
| `spring(t)` | — | — | Spring with ~3 % overshoot | Inside the animator for anything that opens. |

Guidelines:

- **Composer placeholder.** An empty composer shows its per-tab localized hint in `faint()`. The trailing dots advance at 400 ms intervals only while the hint is visible in the active window; their width stays fixed during the cycle. With reduced motion, the original ellipsis stays still.
- **One animation per id.** GPUI plays an animation once per `ElementId`. To repeat it, change the id with a counter (`ElementId::NamedInteger("effort-knob".into(), moves)` in `features/session/view/effort.rs`, `NamedInteger("effort-surge".into(), run)` in `surge.rs`); to keep it from replaying when something reopens, the id must stay stable.
- **Live indicators are slow on purpose.** `pulse`, `spinner`, `shimmer` and `orbit` read one app clock and ask their view for the next frame 33 ms after its last draw instead of at the display's rate, so a frame drawn for another reason (a streamed answer) moves them along instead of adding one. Use them, not `Spinner`/`ShimmerText` or a repeating `with_animation`, for anything that stays on screen while work runs. Clocks that count seconds take `ui::each_second()` (one redraw a second). They hold still with reduced motion.
- **An agent's indicators move on its live layer.** A frame re-renders the view it is drawn in and every ancestor, and a cached view that re-renders rebuilds the cached views inside it, so a dot pulsing inside the conversation would rebuild the whole agent pane thirty times a second. `SessionView` places each of its indicators with `live_slots.slot(key, build)` (`shared/overlay.rs`): a still, invisible copy holds its place in the layout (built under `ui::still`, it asks for no frames) and records its bounds and clip; the agent's `LiveLayer`, which whoever draws the agent draws right after it (the workspace pane, the canvas's agent panel), draws the moving indicator there. Its frames redraw the layer and the window root, while the agent's view is reused from cache. The indicator's `build` sets its own text style (the layer doesn't inherit the row's); islands floating over the conversation put in `live_slots.cover()` so nothing shows through them. The composer's typing paws and notes fly there too: their slot sits by the composer, they paint from the caret in window coordinates and ask for the layer's next frame only while one is in the air; the Sparks, Ripple and Pop typing effects paint on the same canvas (Pop shapes the typed letter there, since the text area can't scale one glyph). Shake and Glow change the composer itself and Combo draws in the pane's top-right corner, in the arcade pixel font (`gentle_core::pixel_font`, painted by `kisses::pixel_text`: `×N` in petal, its cheer from `typing_effects::combo_cheer` in warning, both with a `backdrop` drop shadow), so the agent's view asks for frames only for a moment after each keystroke (the combo, until its streak breaks). The tab navigator's activity indicators are drawn by the workspace.
- **Activity lights.** An agent, a tab and a workspace show one light, the most urgent of their activity (`gentle_core::background::Light`): `warning` when an agent needs you (still), `accent` while its turn works (a canvas or browser tab's, while the agent floating in it works), `purple` while subagents run in background (the helpers' tone) and `champagne` while background jobs run (the commands' tone); `ui::light_color` supplies the colors, and `ui::light_dot` uses `pulse` for moving dots. Compact vertical tabs and split panes use an accent orbit for a running turn, or a steady warning outline when they need you. Expanded vertical rows use an inline spinner or a warning dot. With reduced motion a running turn gets a steady accent outline in compact tiles and a still loader in expanded rows. Background-only activity keeps its dots. Rows with room for it (the expanded sidebar's workspace and tab rows, the switcher's badge) add `ui::background_marks`: `Bot` and `SquareTerminal` in those tones with their counts, so a turn that works doesn't hide what runs behind it. Tooltips say it in words ("2 subagents and 1 job in background"), and the sidebar's activity row adds the subagent and job counts while any run.
- **Unread agent turns.** A still `success` check on the tab marks a turn that finished while its agent wasn't in view, not whether the task succeeded. Viewing that agent clears it; selecting a sibling split does not. Horizontal tabs and expanded sidebar tab rows show one check for the tab, while compact split tiles show it on the agent's tile. Intervention and running turns take priority over the check, which can replace a background-only dot.
- **Stagger with `appear_after`**: same base and a constant gap per step (`self.entrance + STEP_GAP * (index + 1)` with `STEP_GAP = 110 ms` in `features/onboarding/sequence.rs`).
- **Do not replay on scroll**: the conversation only applies `appear` to a row during `APPEAR_WINDOW` (300 ms) after it was first seen (`features/session/view/transcript_list.rs`).
- **`spring` goes in the animator, not as easing**: GPUI's easing must stay within 0..=1 and the spring goes past 1 (`pop_in` applies it inside the closure).
- **Move without pushing**: `appear`, `pop_in` and `appear_after` move with `.relative().top(..)`, which does not move flex siblings. Don't animate margins or sizes for an entrance. Since `.relative()` replaces the position, don't pass them an `.absolute()` element; wrap it instead.
- **Paint-only effects**: large effects draw in a `canvas` with `window.paint_quad`; they take no input and do not change layout. The surge shake is applied as an offset of the window root with `request_animation_frame`, without wrapping it in an animation, because that would change the key of every inner element (`features/workspace/render.rs`). A `Task` with a timer of the same duration clears the state when it ends (`Workspace::play_surge`, `WelcomeView::enter`).

In [Osdy Office](../crates/app/src/features/office/scene.rs), scale pixel art by whole physical pixels. With reduced motion, show characters at their destinations without animating the walk. Keep task counts and status visible independently of movement.

## Brand

`crates/app/src/shared/banner.rs` shows the Osdy Code brand on the welcome screen and, through its `intro` openings, in the empty session, new terminal panes and over the Database screen's connections. Its colors are its own and never follow the theme ([Brand inks](#brand-inks)). The raccoon badge sits left of the wordmark ("Osdy" in blue, "Code" in violet) and its amber underscore cursor. The amber-tuft raccoon comes from [`assets/mascot/osdy-code-mapache-ambar.svg`](../assets/mascot/osdy-code-mapache-ambar.svg), cropped into a circle and split into one-color layers in `crates/app/assets/brand/badge/` (disc, fur, ears, tuft, cheeks, muzzle, nose, eyes, plus the blink and wink masks). `BADGE_LAYERS` stacks them bottom to top with `svg().text_color(...)`, each in the artwork's own color. `head.svg` there is the night under the loose raccoon, the one without a disc: the head and every layer, 6 units wider, so that on any ground it has a contour; rebuild it if a layer's outline changes. The wordmark stacks one-color glyph layers from `crates/app/assets/brand/glyphs/`. The `sql-*` and `management-*` glyphs there are outlines of [Red Hat Display](https://github.com/RedHatOfficial/RedHatFont) Italic (Copyright 2021 The Red Hat Project Authors, SIL Open Font License 1.1). The query typed in `intro/query.rs` is drawn from outlines of [DejaVu Sans Mono](https://dejavu-fonts.github.io/License.html) (Bitstream Vera's license), because GPUI can't tilt or flatten text. `AppAssets` embeds every layer.

| API | What it does |
| --- | --- |
| `banner(config, scale, reveal)` | The two layers together are 175 px wide per scale unit. Drive `reveal` from 0 to 1 linearly over `banner::WRITE` (1300 ms). The wordmark types itself in from per-glyph layers, revealing one whole glyph per visible key (`KEYSTROKES`): "Osdy ", a short pause (the underscore blinks on a one-second cycle, though the pause ends before it goes dark), then "Code", with its last key at 1. Each key, including the space, sends one pixel paw or note (the welcome finale's sprites, `kisses::paint_particle`) up from the center of the cursor underscore. The landing requires the wordmark and starts the first time it is drawn complete: the underscore holds for 1.5 s before it starts breathing (a soft 1.4 s fade that never switches off). If the badge is also shown, it hops, winks and its comet flashes; six more paws and notes burst from the mouth at its lifted position when each particle is born. The badge bobs gently every five seconds, with a 150 ms blink halfway through its ten-second eye cycle and a 700 ms left-eye wink at the end. A cyan comet laps the disc every 2.5 seconds, disappearing behind it. With reduced motion, the complete banner is static. |
| `intro::Intro` (`Orbit`, `Terminal`) | The opening of a pane. An empty agent session opens with `Orbit`, which assembles the raccoon inside its orbit. A new terminal pane opens with `Terminal`, where it hops over the letters of a terminal window: it plays once, centered over the live grid, fades out after 4.2 s and is gone at 4.7 s, or at once when the terminal gets a key, a click or a scroll. It is skipped with reduced motion and in a pane too small for it. Both settle with the badge left of the wordmark, orbiting comets, a recurring wink and a pulsing cursor. `size(config, width)` gives the box to reserve for a pane `width` px wide, and `render(config, width, elapsed)` draws it `elapsed` seconds in; it may paint outside the box, so the session's live slot spans the pane and the space above it. The session asks for a frame per display refresh for the first four seconds and about 30 fps afterwards; redrawing the empty session never starts it over. With reduced motion, the session's final composition is static and asks for no frames. |
| `intro::Intro` (`Query`, `Cylinder`, `Join`) | The openings over the Database screen's saved connections (`features/database/intro.rs`), with and without any saved. They take turns, one each time the list comes on screen, going on where the last run of the app left off; drawing it again, resizing it or editing a connection keeps the one shown. All end as "Osdy SQL" over "Management" with the raccoon on their left and the cursor after them: `name::Lockup` in `intro/name.rs` has the layout, and `name::letter` and `name::head` draw its pieces wherever a scene takes them. Each scene has a file with its duration, size and paint. It scrolls with the list, spans the panel's width with 56 px above and 40 px below (32 and 24 under 736 px), which it may paint over, and takes no click or key: the list works from the first frame. The connection form takes its place while it is open. Frames, reduced motion and `BannerConfig` are as in the session's; with both parts hidden nothing is mounted and no turn is taken. |
| `BannerConfig { show_rose, show_text_logo }` | Toggles the badge and wordmark independently; both are on by default. |
| `read_config(config_home)` | Reads `<config>/banner.json` (`showRose`, `showTextLogo`; `color` is the terminal's and is ignored); anything missing or invalid falls back to the default. |
| `badge(side, still)` | The full-color badge alone, over a screen: its comet takes the dark-ground ink before the disc and the screen's outside it. Onboarding shows it at 56 px, or 88 px with a `success()` glow when all checks pass. Pass reduced motion as `still` to show the same art without bobbing, masks, or comet. |

### Brand inks

The raccoon is the same in every theme: `BADGE_LAYERS` on the brand's night, `#15162a` (`banner::NIGHT`). The letters, and what flies around them, have two inks with the same hues (`banner/ink.rs`):

| What | On a dark ground | On a light ground |
| --- | --- | --- |
| "Osdy" | `#7aa2f7` | `#1e58d4` |
| "Code", "SQL", the orbit's rail | `#bb9af7` | `#7336e2` |
| "Management", the JOIN's relation, dust, stars | `#b4c3f8` | `#4a5f9e` |
| Cursor | `#e0af68` | `#83591b` |
| Comets, cables, sparks | `#7dcfff` | `#08659b` |
| Flash | `#ffffff` | `#15162a` |
| Opacity of the relation and its crow's feet | 0.55, 0.75 | 0.80, 0.90 |

`Ink::on(ground)` picks one by the WCAG luminance of the color under the piece, never by the theme's name or kind: from 0.22 on, the light-ground one. The openings take the panel's color as if opaque. Whatever sits on the brand's own night keeps the dark-ground ink in any theme: the welcome, the terminal's window, the query's line, the tables and the cylinder. What leaves that night changes ink as it goes (`crossing` in `intro/query.rs` and `intro/join.rs`). Glows are always the dark-ground ink's. Don't use `ui::*` colors in the brand.

Pixel effects paint flat squares with `paint_quad`, slightly smaller than their cell so the grid shows (`dot * 0.6` in the surge, `dot * 0.9` in sprites). The paw, eighth note, beamed notes, and stamp heart are defined as text in `shared/kisses.rs` (`#` body, `o` outline). Both particle flights alternate purple paws (`#bb9af7`) and cyan notes (`#7dcfff`). The surge's shaded raccoon grid still comes from its original `badge-still.png` (not embedded for the banner); regenerate it with `python3 crates/app/src/shared/brand/generate_raccoon_dots.py`.

- **Welcome finale** (`features/welcome/finale.rs`, `FINALE = 7600 ms`): the wordmark reveals again, and 14 pixelated paws and notes fly from the badge’s mouth. “Osdy Code: Corazón de Junior, Conocimiento de Senior” writes in across two lines, followed by a warm pink pixel heart that springs in. The farewell holds for about two seconds, then the screen dissolves from `DISSOLVE = 0.897` (the last ~0.78 s) with smoothstep. The theme’s animated backdrop runs behind the whole welcome screen under a deep purple `night::plum()` (`#1e1538`) veil: 30% everywhere plus a 55% band behind the text column that fades out toward the sides.
- **Water reminder** (`features/hydration/drops.rs`, `DURATION = 6000 ms`): pixel drops (`DROP` sprite, `paint_sprite`) rain over the window, each splashing with a flat ripple where it lands, while a floating card fills a pixel glass drop by drop and says it's time for some water; everything fades from `FADE`. `hydration::show` plays it and `hydration::overlay(run)` paints it over the window root. Its water is `info()` and a lighter glint of the same hue. With reduced motion only the card shows.
- **Active break** (`features/active_break/stretch.rs`): a compact, non-interactive card below the center of the title bar, separate from the centered water card. A pixel figure gets up and stretches inside the card. With reduced motion the standing pose stays still until the card expires. Find both reminders under Configuration → Notifications.
- **Effort surge** (`shared/surge.rs`): each thinking level adds a beat to the one below (`surge::Level::of`). `minimal` runs the pixel comet along a quarter of the window edge; `low` closes the lap and flares the edge; `medium` gathers the core while the window trembles gently; `high` trembles harder and hatches the core (flash, shockwave, sparks); `xhigh` adds the pixel raccoon bursting out (4.4 s total); `max` holds the settled raccoon long enough to wink for about 0.62 s, then it reopens its eye and fades (4.93 s total). `off` plays nothing. `SessionEvent::Effort(level)` triggers it once the backend accepts the level and `Workspace::play_surge` plays it; `surge::overlay(run, level)` paints and `surge::shake_at(elapsed, level)` gives the offset. Its colors (`spark`, `wine`) are derived from the hue of `petal()`.

## Icons

Icons are `IconName` from `gpui_kit::assets` (the Lucide catalog) and are drawn with `Icon::new(IconName::X)`, almost always `.small()` or `.xsmall()`. The binary only includes gpui-kit's default bundle plus the names listed in `ExtraIcons` (`crates/app/src/shared/assets.rs`); `AppAssets` looks in `ExtraIcons` first and then in `gpui_kit::assets::Assets`, and it is the source registered with `.with_assets(assets::AppAssets)` in `app/mod.rs`.

To use a Lucide icon that does not show up:

1. Add its name to the `gpui_kit::assets::icon_assets!(ExtraIcons, [...])` list, with a comment if it belongs to a specific feature.
2. Use it with `Icon::new(IconName::Name)`. No SVG is copied: the macro takes the one shipped with `gpui-kit-assets`.

A custom SVG, outside Lucide, would need one more branch in `AppAssets::load`; none exists today.

Icon color: `muted` in screen headers and neutral cards, `faint` inside fields and in empty states, the tone color in states and extension cards, `champagne` in Settings sections.

## Patterns

### Tab presentation

Once a workspace is selected, tabs have exactly one effective placement: horizontal or vertical. Neither both nor neither is valid, including during layout transitions. Keep the existing title-bar workspace switcher in both orientations.

| Requested tabs | Title-bar workspace switcher | Horizontal tab strip | Vertical navigator |
| --- | --- | --- | --- |
| Horizontal | Yes | Current workspace's tabs | No |
| Vertical (expanded) | Yes | No | Workspaces grouped with their tabs |
| Vertical (compact) | Yes | No | Workspace groups and usable compact tab entries |

There is no Hidden setting for tabs. A legacy hidden preference restores its saved orientation and navigator style. Compacting vertical navigation keeps access to its tabs; switching orientations replaces one presentation atomically with the other. Derive the title bar, navigator, settings and command state from the same placement. The right Files / Changes / Branches sidebar is independent. Compact or expand the vertical navigator from its own header or rail, not the title bar.

In the expanded vertical navigator, clicking an inactive workspace’s name switches to it and opens its tab group. Clicking the active workspace’s name toggles its group. The chevron toggles the group without switching workspaces. The navigator remembers each group’s open or closed state; search still reveals matching groups temporarily, and the compact rail ignores that state.

Workspaces can also be gathered into named **workspace groups** (the navigator's **New group**, a `Group` icon button with a tooltip beside **New workspace**). A group header reads as a container, not a workspace: a bare `Layers` icon (or the group's chosen badge icon) in the group's badge color instead of a workspace's badge tile, a `SEMIBOLD` name in `fg` and its member count in mono `faint`; its members hang from a guide in the group's color at 45 %, like tabs under their workspace. A group header folds its member workspaces' rows; this fold is separate from a workspace's own tab fold and is only rendering: collapsing never stops agents or closes tabs. The header's **Group actions** menu offers **Rename** (inline, like a workspace), **Badge…** (the workspace badge picker) and **Delete group**, which ungroups its members and closes nothing. A workspace moves in or out through its menu's **Move to group…** (a group or **Ungrouped**) or by dragging its row; its folder never moves. While a workspace row drags, every workspace row splits into drop targets (`gentle_core::workspaces::workspace_drop`): its top and bottom 30 % show a 2 px `petal` insertion line and reorder, taking the target's section (its group, or the ungrouped list); its center tints the row `petal` at 18 % and groups: two ungrouped workspaces gather into a new group that starts its inline rename, and a row dropped on a grouped one joins that group. A group header takes it into that group. Group headers drag too: dropped on another group's header, a group takes that group's place in the navigator, and the target shows a 2 px `petal` insertion line on the side it lands (above when it comes from below, below when from above); its members move with it. While a grouped workspace drags, a `well` zone with the `Ungroup` icon, **Drop here to remove from group**, appears under the list and takes it out. Tabs still drop on a workspace row to move there. Collapsing hides every member row and its tabs, including the selected workspace, without changing the selection. Search reveals matching members temporarily, and the compact rail stays a flat list so every workspace remains reachable. Ungrouped workspaces render as before.

A workspace group header reuses the workspace row's activity dot. It stays visible when the group is folded and reflects all members, even when search hides some of them. The most urgent activity wins: needs you, running, background subagents, then background jobs. Idle groups show no dot.

While the title bar's **Projects | Database** switch shows Database, neither presentation is drawn: the workspaces are hidden whole, and come back as they were. The switch keeps its place, after the window controls, in both presentations and becomes two icons under 900 px.

### Workspace chooser

When startup has no workspace to show, the body asks **Select a workspace**. The primary **Open folder…** button opens the native directory picker. Saved workspaces with existing folders appear as selectable name-and-path rows. No tab navigator or Files sidebar appears until a workspace is selected; first-run Welcome still takes precedence.

### Files sidebar

Files, Changes and Branches follow the focused agent’s worktree automatically. Branches → Worktrees marks the current worktree inside the sidebar and uses compact file, upstream, and agent counts. In both tab layouts, an agent’s tab title adds its branch (or short detached HEAD) only in a linked worktree. There is no separate worktree indicator in the title bar. When the sidebar root stays the same, so do its scroll position and expanded folders.

Configuration → Appearance → Panels & tabs sets the Files sidebar style: **Expanded**, **Icon rail**, or **Hidden**. The icon rail is a fixed 48 px column with buttons for Files, Changes, Branches and History (Changes keeps its count). The rail cannot be resized and keeps the saved expanded width. The in-panel expand and compact buttons switch between the rail and full dock, save the style, and update Configuration. Clicking a rail section opens that section and saves **Expanded**. Choose **Hidden** in Configuration, or show and hide the Files sidebar with ⌘B (Ctrl+B), the Toggle Sidebar menu item, or the command palette without changing its last visible style. In the dock width budget the rail takes the place of the expanded dock, with 48 px as its minimum.

**History** sits beside Changes and Branches; the full History pane is still available. Docked rows use the workspace navigation typography (`ui::SIDEBAR_TEXT_SIZE` and `ui::SIDEBAR_METADATA_SIZE`) and keep the subject in view. The graph takes at most a quarter of the dock width. When lanes overflow, the arrows above the list pan all lanes together without moving subjects or metadata. The full pane still scrolls the entire list horizontally when needed.

### Dock width and priority

The Files, Browser card, and Devices docks share the window width with the tabs navigator and reserve 500 px for chat when space allows. Files yields width before expanded tabs do. When the docks cannot all fit at their minimum widths, the most recently requested ones get first claim on space. A suspended dock keeps its state and returns when there is room; a dock you closed stays closed. Resizing the window does not change saved widths. Browser tabs and manually floating cards are not part of this budget. If the newest dock request cannot fit, it appears alone over the right edge of the chat row; the rest of the row stays clickable. A newer manual float takes precedence over that fallback. An older manual float can be temporarily concealed behind an automatic overlay, but it returns as a floating card, not a dock.

### Overlay screen

The **New worktree** and **Remove worktree** screens use the Review-style header and fixed action footer. The form offers branch and base pickers, a destination field, and an optional first prompt. The removal screen keeps the tab and changed-file lists in the scrolling body; the footer disables **Remove** while Git reports uncommitted changes.

Open Sessions from the last button in the right sidebar, after Branches, from the command palette, or with ⌘⇧O (Ctrl+Shift+O). Open Memory from the brain icon immediately before the notification bell in the title bar. Its tooltip shows the current agent’s Engram status and what opens (the project or a specific `#id`), or **Open Memory** without a status target. The active agent supplies the folder and target even when a sibling pane has focus. Without an agent, Memory uses the focused pane’s folder or the workspace root. A memory outside the 60 most recent is fetched separately and scrolled into view; **Load older memories** loads 60 more at a time. **Sync** (xsmall ghost button in Memory's header) runs `engram sync` in that folder and reports the CLI's last line in a dismissible strip under the toolbar. When git ignores `.engram/`, the strip adds a warning line (`TriangleAlert`, `warning`) with a **Stop ignoring** xsmall ghost button.

The title bar has direct buttons for **Usage & stats** and **Workspace subagents**. The workspace screen shares the session Agents view’s header counts, Agents / Activity / Jobs tabs, table, detail pane, and filter. The workspace table includes the workspace name at every width and the owning tab and split pane in agent metadata; the detail header also names the workspace. The screen shows loading, unavailable, and empty sessions separately. Both Agents screens respond to the modal's width at 100% interface size: above 1000 px the short model has its own column; from 900 to 1000 px it moves under the agent name. Below 900 px the list takes the full width and selecting a row opens a right-hand island drawer. Below 600 px each row uses two lines with a status symbol, name, model and counts, and the drawer fills the body. Close or Escape dismisses the drawer before the screen; model tooltips retain the full identifier, and the detail's metric cards wrap beneath a full-width model card. Activity orders cached helper threads newest first by recorded task time, without reordering items within a thread; Jobs sorts by recorded start time. Views without a timestamp follow timed ones in tab and pane order. Opening the workspace screen starts no backend. **Open transcript** focuses the owning tab and pane, then opens the selected helper’s transcript in that session. **⌘⇧A** and `/gentle:agents` still open the per-session view.

Settings, Providers, Usage, Sessions, Profiles, Memory and Agents follow the same shape (`features/usage/view.rs`, `features/sessions/render.rs`). Onboarding uses `ui::screen` without `screen_header`: its hero acts as the header and the close X floats at the top right. The palette (`features/palette/view.rs`) repeats the frame by hand (`screen_bg`, `rounded_2xl`, `border_strong`, `shadow_2xl`) with a fixed height of 560 px so it does not jump while filtering.

```rust
let (backdrop, panel) = ui::screen(Some(760.));
backdrop.occlude().child(ui::pop_in(
    "usage-screen",
    panel.w_full().max_w(px(760.))
        .child(
            ui::screen_header()
                .child(Icon::new(IconName::Gauge).small().text_color(ui::muted()))
                .child(div().flex_shrink_0().text_base().font_weight(FontWeight::SEMIBOLD)
                    .text_color(ui::fg()).child("Usage"))
                .child(div().flex_1().min_w_0().truncate().text_xs()
                    .text_color(ui::muted()).child(subtitle))
                .child(ui::key_button("usage-esc", "esc")
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(UsageEvent::Close))))
                .child(Button::new("usage-close").ghost().xsmall().icon(Icon::new(IconName::X))
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(UsageEvent::Close)))),
        )
        .child(div().id("usage-body").flex_1().min_h_0().overflow_y_scroll().p_4().child(body))
        .child(footer),
))
```

- Header, in this order: `small` icon in `muted`, `text_base SEMIBOLD` title, subtitle that takes the remaining space and truncates, optional actions (spinner, count chip, `segmented`, `ghost().xsmall()` buttons with tooltip) and the close X (`ghost().xsmall()` with `IconName::X`). No `esc` badge in the header: Esc closes every screen anyway.
- The body is the only part that scrolls (`flex_1().min_h_0().overflow_y_scroll()` with an id).
- The view does not handle Esc: it emits its `Close` event and the `Workspace` removes it (`on_close_overlay`). The veil uses `.occlude()` so clicks do not pass through to what is behind; only the palette closes on a click on the veil.
- Screens open below the title bar (`Workspace::render` places them under its 36 px), so its buttons stay usable: a screen button opens its screen in place of the current one, and the open screen's button shows selected and closes it. Only the welcome and onboarding cover the whole window.

### Full screen: welcome

`features/welcome/` takes up the whole window (below the 36 px title bar on Windows and Linux; on macOS it leaves a drag area below the traffic lights).

- `screen_bg()` background with a gradient from the top: `petal().opacity(0.10)` while installing, `success().opacity(0.10)` when everything required is ready and `petal().opacity(0.18)` during the entrance.
- Banner at scale 2.6, revealing the wordmark over `banner::WRITE` (1300 ms). The banner keeps its dark-ground ink in every theme, as the screen is always night. Readiness changes the background glow, not the badge or wordmark colors. The heading (34 px `BOLD`) and footer enter with `appear_after` at `AFTER_INTRO` (1100 ms). If the screen is shown again, `intro_done` skips the reveal; the badge and cursor idle animations continue unless reduced motion is on.
- The shipped Mapache Voyager and Mapache Neon Tokyo backdrops hold the raccoon with the rose in its paw. Continue (or Skip for now) starts the entrance and resumes the scene if backdrop motion is enabled. Other themes, including imported copies, behave as usual.
- Content centered with `max_w(px(680.))`; 88 px footer with `px_10`; ↵ runs the primary button.
- **Also good to have** lists the browser for manuals as a compact extra. It names the browser the app would use or suggests installing Google Chrome, Microsoft Edge, Brave or Chromium. It has no install button and never holds up Continue.

### Drop target

While files are dragged over an agent tab — from Finder or from the sidebar's file tree — the whole tab is the target: no card, no border, no separate composer zone.

- One `ui::veil("drop-veil")` over the conversation and the composer (`popover_bg()` at 88 %; it keeps the pane's colour, unlike the scrim's `backdrop()`), with `ui::pop_in` for the copy: `IconName::Inbox` at 44 px in `petal`, then "Drop files here" (`text_size` 20, `SEMIBOLD`, `fg`) and "Files and images · a folder writes its path" (13, `muted`), centred with 8 px less bottom padding so the words sit above the middle of the tab.
- Entrance: the veil fades in over 220 ms, `ease_out_quint`, without travel; the icon and words pop in over 340 ms with the app's ~3 % overshoot. With reduced motion both are simply there.
- The layer takes no mouse (no hitbox, no `occlude()`): a drop anywhere on the tab still reaches its `on_drop`. The `pop_in` is wrapped in an absolute box, never passed an `.absolute()` element (see the motion rules).
- The live layer is covered: the composer's orbit and the conversation's indicators don't show through it (`.child(self.live_slots.cover())`).
- GPUI has no drag-leave hook: `SessionView::drop_over` follows every `on_drag_move` of a file drag (its bounds against the pointer), and the veil is only drawn while `cx.has_active_drag()` as well, so a drop, a release elsewhere, `FileDropEvent::Ended` and a drag that leaves the tab all take it down.
- `files::FileDrag` is the payload a tree row carries (its path, name and whether it is a folder); the tab takes it with the same `attach_paths` route, so a folder writes its path into the prompt at the caret (as the prompt names attached files: relative inside the tab's folder, else absolute) and a duplicate keeps one card.

### Closing panes

In a split tab, each pane has a close pill at its top-right corner, styled like the grip: `ui::surface` with a `border` edge (`petal` at 45 % on the focused pane), an xsmall `X` in `faint`, and the "Close pane" tooltip. It shows when the grip shows: on the focused pane and on hover. The vertical sidebar's split rows get the same × as tab rows (18 px, visible on the selected row and on hover). Both call `close_pane` for that pane alone, so its safeguards hold: unsaved edits and busy agents ask first, a browser closes as its tab, and closing the last pane closes the tab. The file viewer keeps the × in its own header and gets no pill. Rows for restored tabs that are not open yet have no live pane and no ×; the tab's × closes the whole tab.

### Dropping onto panes

A pane of the shown tab takes three drags, all with the same zone overlay the pane grip uses (`drop_overlay` in `workspace/view.rs`: a half-pane box in `petal` at 12 % with a 60 % border, popping in):

| Drag | Payload | Drop |
| --- | --- | --- |
| The pane grip | `PaneDrag` | Moves the pane to that edge; the middle swaps the two. |
| A tab from the sidebar or the tab bar | `TabDrag` | Opens a copy of the tab's focused pane at that edge (the middle splits right); the tab stays. An agent is mirrored, not copied: the pane shows the same agent, one process, stopped only when its last pane closes. A browser never tiles: the whole pane is the zone and its page opens in a new tab. |
| A file from the file tree | `files::FileDrag` | Opens the file at that edge (the middle splits right). Folders are refused. An agent pane keeps its own drop target (above): the file attaches to the prompt. |

- A tab never shows the same agent twice: a drop that would (the tab's own agent, or a conversation the tab already shows) gets no overlay and does nothing. Two panes of one agent draw from one `SessionView`, whose list, scroll and composer state belong to a single place on screen; only the shown tab is drawn, so its mirror in another tab is safe.
- Agents are recognized by their session file's canonical path (`sessions::discovery::same_file`), so a restore, a reopen or a tab drop never starts a second process on a file an agent pane already holds (agents floating in a canvas or browser are not reused).
- When the target has no room for the split (`fits_split`), the new pane opens in its own tab.

### Held messages

A plain message sent while the agent works is held on the desktop instead of steering the running turn (`features/session/view/held_queue.rs`, rules in gentle-core `held_queue`). The held messages sit in order above the composer, labelled **Held on desktop · not sent** (or **Queue paused · not sent**), so they never read as transcript messages the agent has received. Each row shows its text and attachment count with **Edit** and **Remove**; **Edit** opens **Edit queued message** with **Save edit** and **Cancel** (**Close** once the message has left). When the turn ends, only the first held message is sent, as a normal prompt; the rest stay editable until the next turn ends. Stop, an aborted turn, a restart or a new conversation pause the queue without dropping it, and **Resume queue** sends the first one when the agent is idle. `!` commands, `/` commands and the phone's prompts keep their immediate behavior, and Pi's own queued count stays in the activity line.

### Session status chips

`features/session/view/activity.rs` draws the activity line above the composer. On the left, while the agent works: the clock in `ui::mono()` and `muted` (counting each second), a 1×10 px separator in `border_strong`, a still action sprite in its action color beside the translated phase label (`petal`, or `muted` while stopping), and the current tool, truncated, in `muted`. On the right, the status chips and permission mode chip form the composer's status row. Context usage appears separately as a ring in the composer, with compact-now and auto-compaction in its card. The transcript shows the latest running tool's sprite immediately in a row beneath the transcript, without duplicating its card's status or timer. It morphs between a `muted` paw and the action's theme color: `petal` for thinking, `info` for read, `warning` for edit, `success` for command, purple for search, teal for web and `danger` for subagents (all in `shared/paw_morph.rs`). The action keeps its color while held; reduced motion and the composer status line show the same sprite still (11 px in the composer). The composer's action button has an `orbit` (`action_ring`); the model picker keeps its provider dot, a running step its still icon and an answer being written its petal line, with no dot after the text. The Prompt-style status strip and idle agent tabs use the pixel paw without motion.

Every new chip uses `chip_popover(ChipPopoverOptions::new(id, icon, color, label).title(..).count(..), body)`: a `ghost().xsmall()` `Button` with `text_color(color)` that opens a `Popover` anchored `BottomRight`, 360 px wide, with `appearance(false)`, content in `ui::island(cx)` + `ui::popover_in`. The card shows icon and title (`text_sm MEDIUM`), the count in `ui::mono()` and a scrollable list; `body` builds the rows only on open. Chip color: `accent` if something is running, `muted` at rest, `faint` for passive information (token usage). In panels narrower than `TINY`, extension states collapse into a single chip.

The review’s `±` button shows the changed-files count and opens the review screen. It looks like an xsmall ghost button (`h_5`, `px_1`, `rounded_md`, `faint`, hover `muted` on `surface_hover`, pointer cursor, and a tooltip saying what opens). Engram statuses with a Memory target are shown in the title bar button’s tooltip rather than in the composer; non-actionable Engram statuses still fold into the extension-status chip.

Inside the composer's box the session profile chip (`view/profile_picker.rs`) comes first (`📎 · profile · model · effort · NN% · … · send`): a `ghost().xsmall()` button with the `Route` icon and the profile bound to the session in `info`, or "default" in `faint` when none is. It opens a list of "default" (clears the binding), every saved profile (the bound one in `accent` with a check) and Manage profiles…, with ↑/↓, Enter and Esc; the palette's Change session profile… opens the same list. Right after the effort picker, the plan-limits chip (`view/plan_limits.rs`) shows the current model provider's plan usage from Osdy Usage (Gentle Shell's report only fills in a provider Osdy Usage has no windows for): the most-used window's percent as the label, toned muted / warning ≥ 80 / danger ≥ 95 by gentle-core's `limit_tone` — the same thresholds the legacy limit chips and the Usage meters share. It is a plain `ghost().xsmall()` button, not a chip popover: clicking it reads Osdy Usage again and opens Usage & stats. While the session has a model and the chip has nothing to show, it seeds the subscription slice itself, outside the render pass and at most every 30 s. It hides when nothing reports plan usage; on a legacy snapshot it hides whenever the legacy limit chips would feed it — one number only. The chip keeps its width; in a tight bar the model picker before it is the one that shrinks.

The composer's bottom bar inside the box reads `📎 · model · effort · NN% · … · send` (`NN%` is the plan-limits chip, when it has data): the model and effort pickers sit first, right after the attach button, because they are per-message decisions made just before sending; their menus open upward from the bar (`Anchor::BottomLeft`). Below the box, a quiet row carries the folder path, the branch ±n and the session's cost on the left; the group shrinks and truncates before anything else — the folder's path truncates from the start (`text_ellipsis_start()`, so the leaf name stays readable) and the branch keeps its ellipsis.

With **Show the Git branch and worktree in the agent chat** on, the conversation's top-left corner carries the branch in a `teal` pill with a `GitBranch` icon and, only in a linked worktree, its folder name in a `purple` pill with a `FolderGit` icon. Both use the `ui::chip` recipe (tone at 0.12 behind, a 0.22 hairline, `rounded_md`). The names truncate and each tooltip shows the full name. On a detached HEAD, the worktree pill can appear on its own.

### Terminal pane chips

A terminal pane (`features/terminal/mod.rs`) states what happens to it in a chip at its bottom-right corner, 10 px in from the edges, over the grid: `Process exited` (`faint`) once the shell ends, and `Press ⌃C again to close` (`Ctrl+C` off macOS; `muted`, on a `panel` backing so it reads over the text) after a first Ctrl+C at an idle prompt. That hint lives exactly as long as the double press's window (`gentle_core::double_interrupt::WINDOW`, 700 ms): one `with_animation` over the window (`NamedInteger("close-hint", n)`, a new id per hint) fades it in over its first 15 % and out over its last 35 %, and the view drops it when the window ends, so it shows exactly while a second press would close the pane.

The same hint (`ui::close_hint`) shows in an agent pane after a first Ctrl+C on the idle agent, 12 px above the bottom of the conversation (just over the composer) and 16 px in from its right edge, clear of the scroll rail; with a generative UI surface expanded it sits in the same corner of the surface.

### Canvas style panel

A canvas tab's style panel (`features/canvas/chrome.rs`, top-right over the page, `popover_bg` with 14 px corners) offers only what changes the shapes it would touch: the current tool's and the selection's (`gentle_core::canvas::Kind::controls`). The Stroke / Fill tabs and the Fill row appear for rectangles, ellipses and the pen (closed ink loops fill); the Pen row for pen ink, never the highlighter; the 16 swatches and Size for everything but images (a note's color is its paper, a text's size its font); Opacity always. Restyling a mixed selection gives each shape only what shows on it, so a line never keeps a hidden fill.

The panel floats: a slim handle row on top drags it anywhere over the page (the drag follows the pointer across the window and never starts a canvas gesture), and its minimize button collapses it to a small chip in the current stroke color that restores it on click and drags like the panel (a press that moves under 4 px is a click). Until moved it sits top-right, beside the agent card when that shows; once moved it keeps its place for that canvas view, in memory only, and is clamped back inside the page when the page shrinks (`gentle_core::canvas::panel`).

### Conversation cards

Tool cards (`render_card` in `features/session/view.rs`) and extension message cards (`features/session/view/cards.rs`) share a shape:

- A finished tool step or helper card starts folded to one quiet line, with no card around it: the header row (`px_3 py_2 gap_2`) alone, restyled faint — the tool's own icon toned by kind (`step_tone`: commands `champagne`, reading and searching `info`, edits `teal`, helpers `purple`, the web `accent`, anything else `muted`; `danger` `CircleX` when the step failed, still while it runs), 13 px title in `muted`, optional chip, subject in `ui::mono()` 12 px `faint`, `+n`/`−n`, duration in `ui::mono()` 11 px `faint` and a `faint` chevron; `surface_hover` hover. The subject is what the step was about: the command for command-like tools (`bash`, `bash_background`, `monitor`, `codemode`), the path for file tools; a chip that only repeats the title ("bash" next to "Bash") is dropped, one that adds information stays. Clicking it unfolds the whole card in place (a failed step starts open and can be folded again); the whole-step fold is its own slot (`STEP`, `features/session/view.rs`) and `gentle_core::transcript::step_open_by_default` decides the default from kind and status, with tests. While unfolded the card shows today's shape below; `Shell` items (what you ran with `!`) keep their card open as always, and thinking keeps its own fold.
- The agent's Markdown (`markdown_view`) reads in `ui::prose_style()`: 1 rem between blocks, and code spans (table cells included) in `teal` (darker on a light theme) on a solid backing mixed from the popover color, so paths, commands and names are the landmarks a glance finds and a busy theme backdrop can't swallow them; list markers in `info` (`ui::prose_list_style()`). An answer that follows a thought starts 8 px further down than the column's gap.
- A code span that names a file or folder that exists (`view/paths.rs`, after Tern's) shows as a path instead of in `teal`: on the same backing (`ui::code_backing()`) and mono at 7/8 size, the folder (`build/`, `~/Desktop/`) in `muted` and the name (`ui.js`) in `fg`; past 24 rem the folder truncates and the name stays. It acts as a link: pointer cursor, a thin underline on hover (each part in its own color), and a click opens it (a file in the file viewer, at a `:line` suffix; a folder in the system's file manager); a drag across it still selects, and copying takes the span's text. Right-click, in the interface font like the other menus: Open file, Open in default app, Reveal in Finder (`files::REVEAL`, named per platform), Copy path; a folder's menu is Open folder, Reveal, Copy path. Which spans are paths is `gentle_core::markdown::paths` (a `/` or `\`, a leading `~` or `.`, or a file extension; no whitespace or URL scheme), and it only counts when the place exists, relative to the tab's folder and `~` to home: `origin/dev`, a hash, a domain or a missing `INSTALL.txt` stay `teal`. The disk is asked when the Markdown is parsed, cached per span for 5 s (`PathLookup`), never while drawing.
- A fenced block in an answer (`ui::prose_style()`'s `code_block`) is rounded on a hairline with lines at 1.7, room to read plain `text` blocks; along its top, in the interface font, its language and Copy (`code_block_header`, which copies the code and says so in a toast), after Tern's.
- The composer shows context usage as a ring: green below 70%, warning from 70%, and danger from 90%. Hover shows a usage overview; clicking opens the details and compaction controls.
- Above the composer the conversation fades out over the last 32 px (`panel` from clear to solid) instead of cutting on a hard edge, after Tern; it covers the column's bottom padding, so the last line, scrolled to the end, stays clear. Only on an opaque pane (solid themes): GPUI can't mask text, so the fade lays the pane's color over it, and on glass that color doubles into a dark band.
- Consecutive step rows sit close together: the row's 24 px top padding stays before and after a run of steps, not between its rows (`follows_step`, also mirrored in the transcript estimate's weights). A finished assistant message that carries nothing to show — only tool calls, or whitespace text — renders no row at all (`gentle_core::transcript::assistant_visible`, with tests): no empty row, no gap, and nothing for a run of steps to trip over.
- Two or more consecutive finished tool steps (done, no pictures, not the generative-UI tool; messages that show nothing don't break the run, anything else visible does) fold into one summary line at the run's first step: the quiet line's `px_3 py_2`, `rounded_lg` and `surface_hover`, then per kind of step its icon toned like the steps' (`step_tone`) and a 13 px `muted` count in words ("Read 2 files", "Ran 1 command"), joined by a `faint` `·`, the run's total time in `ui::mono()` 11 px `faint` and a `faint` chevron. A click shows the steps' own quiet lines under it (chevron up; the fold is `group_key`, `features/session/view.rs`); the other rows of a folded run render nothing and weigh nothing in the estimate. A running or failed step is never hidden. Runs, kinds and labels are `gentle_core::transcript::steps`, with tests.
- `ui::card().w_full().overflow_hidden()`; if the tone is danger or warning, `border_color(color.opacity(0.35))`.
- The card's sections (header, code well, output, status footer) separate with space and the change of surface (`surface` → `well`); there are no rules inside a card or inside a user bubble.
- Header `px_3 py_2 gap_2`: `small` icon (tone or `muted`), 13 px `SEMIBOLD` title in `champagne`, truncated, optional chip (`info` for tools, the tone for extensions), subject in `ui::mono()` 12 px `muted`, `+n` in `success` and `−n` in `danger`, `faint` chevron if it collapses. A collapsible header has a `surface_hover` hover.
- Body `px_3 pb_2`: 13 px text in `muted`; outputs in `ui::mono()` 12 px (`CustomBody::Tail`); Markdown with `TextView` in `fg`. Long content is cut and offers "N more lines" / "Show less".
- The tone (`Tone::{Success, Danger, Warning, Info, Muted}`) is decided by a pure function from the type and the `details` (`custom_look`), with tests.

### Generative UI diagram card

A `gentle_ui` diagram (`features/genui/view.rs`) is a conversation card in the style of React Flow, built from our tokens: the same header (`Workflow` icon in `info`, `champagne` title, `v<n>` chip, node and edge counts in `ui::mono()`) with `ghost().xsmall()` icon tools on the right (add node, group the selection, direction `ArrowRight`/`ArrowDown`, undo, redo, expand); a `well` canvas; and a `border_t_1` footer like the tool cards' status footer: the hint line in `faint` ("View only" when locked), or the pending edits (`N changes` chip in `accent`, "Add a note…", `ghost` Discard, `primary` Send to agent), "Sent to the agent" in `success`, a refused edit in `danger`, or a rejected send (the extension's reason in `danger` with `CircleAlert`, the full text in a tooltip, and the primary button turned into Retry with `RefreshCw`). In the conversation it is `CARD_HEIGHT` (460 px at 100 %) tall, a fixed size so the surface is a cached view that only redraws when it changes; expanded, it fills the conversation's place over the composer.

- Canvas: a dotted grid (one `border_strong` dot per 20-unit crossing, thinned to every other line under 10 px, moving and scaling with the view). The diagrams' shared look lives in `features/genui/look.rs` (after Eraser): every element has a tone, its `color` (`ui::tint`) or its kind's default. Group boxes are tinted containers: `look::group_fill` (tone at 0.05) with a 1.5 px `look::group_border` (tone at 0.42; `accent` when the group is selected), `GROUP_RADIUS` 16 px corners; the tone is the group's `color`, else `muted`. The title is a `look::group_tag` (caps 9.5 px `SEMIBOLD` in the tone on the tone at 0.16, a 0.4 hairline, 18 px tall, 5 px corners) 10 units in from the box's top-left corner, inside the `GROUP_HEADER` the layout reserves; `accent` when selected. Edges are painted with `PathBuilder` along the layout's routes (`EdgePath`, a chain of cubics) at `EDGE_WIDTH` 1.5 px: sync `look::line()` (`muted` at 0.85) solid, async `warning` dashed, data `info` 1.5× thicker and dashed, dependency `faint` dotted; an edge's `color` recolors it and keeps the dashes; hovered `accent` at 0.75 and 1 px wider, selected `accent`. Each ends in an open chevron (`look::chevron`, 8 px long, 4.5 px half-width) stroked at the edge's width, the line running into its tip; strokes and arrowheads stop growing past 150 %. Labels are the edge's phrase centered on the route in a `look::label_pill` (`well` with a `border()` hairline, 6 px corners, 10.5 px `fg` at 0.82; `accent` when highlighted), at most two lines, so the line doesn't run through the text, and the style (async, data flow, dependency; nothing for sync) under it in the pill in 9 px `ui::mono()` `faint`. Everything painted or laid out in the canvas is diagram geometry: px × zoom × interface size, not rems.
- Nodes are elements (text, hover, clicks), 208 × 88 diagram units (`layout::DIAGRAM`; state machines keep their 168 × 60, `layout::STATES`). Each wears its tone: the node's `color`, else its kind's (service `info`, function `purple`, database `success`, storage `teal`, queue `warning`, cache `danger`, client `accent`, external `muted`, note `champagne`). The card is a `look::card`: `surface` washed with the tone at 0.10, a 1 px hairline in the tone at 0.55, `CARD_RADIUS` 12 px corners and the soft `look::shadow`; 12 px side and 8 px top/bottom padding. It reads top to bottom: a `look::badge` (`BADGE` 26 px solid tone square, 30 % corners, the node's `icon` or its kind's in `look::on_tone`) beside the label (13/16 px `SEMIBOLD` `fg`, one line), the description (11/13 px `muted`, at most two lines) and `KIND · tech` at the bottom (9.5/12 px `ui::mono()` `faint`); the sizes add up to the card's 88 units. Below 35 % zoom (`DETAIL_ZOOM`) only the badge and label remain, as edge labels go too. External systems and notes sit flat (no shadow); a note's description is italic. A status dot ends the title row; on hover the fill is `surface_hover` washed with the tone at 0.10, `shadow_lg` while dragged. Status: dashed when planned, a `danger` hairline at 0.7 for risk, the whole node at 0.55 when deprecated. Selected: `accent` border and a ring 4 px outside (`accent` at 0.35, 16 px corners) that fades in with `ui::popover_in`. Two 10 px handles (`surface` dot with an `accent` ring) sit on the target side and the source side (left/right left to right, top/bottom top to bottom) and show on hover and on the selection. The SVG export (`export::diagram_svg`) draws the same look in the export palette (`Palette::tints`, one per `Tint`): tinted cards with their badge (no icon glyph), tinted groups with a caps tag, edges in their tone ending in open chevron markers, labels in pills.
- Floating panels: the controls bottom-left (zoom in, zoom out, fit, lock: `ghost().xsmall()` icons stacked in a `popover_bg` box with a `border()` hairline and `shadow_sm`), the minimap bottom-right (168 × 108 px, same box; nodes as small boxes in their tone at 0.7, the view as an `accent` outline over `accent` at 0.08), and the selection's details top-right in a `ui::island`: for a node, Kind / Status / Group as `ghost` dropdown buttons (`PopupMenu`, the current one checked, "New group…" last), Tech and Description `field`s, the id in `ui::mono()`; for an edge, its style dropdown and label; for a group, its member count and description; for several nodes, their labels; with Rename / Group / Ask about this / Delete (Ungroup for a group). Rename edits in place with a `field` over the node, the label or the group title. The shift-drag selection box is `accent` at 0.08 with a dashed `accent` border.
- Motion: an agent's update eases in over 300 ms (ease-out cubic): kept nodes slide from where they were, new ones fade in growing from 92 %, removed ones fade out where they were, edges morph with them. Fit and the zoom buttons ease the view over 260 ms; wheel, pinch and drags follow the pointer at once. Async and data edges march (their dashes move at 24 units/s) at ~30 fps with Smooth motion and ~12 fps with Calm (`backdrop::motion_now`), only while one is on screen and the window is active; Still motion, reduced motion and an idle diagram ask for no frames at all (`motion::frame_delay`, tested). Frames come from `ui::request_frame_in`, so a card scrolled out of the conversation stops asking.
- The rows around it reuse the card header shape: drawing (spinner), failed (`danger` border, the error in `ui::mono()`), superseded or closed (`faint`, at 0.7), shown expanded (with "Back here"), and the user's sent edits ("You edited …", the summary as bullets and the note).

### Generative UI panels

Tables, forms, checklists, kanban boards and charts (`features/genui/panel.rs` and one file per kind) use the diagram card's frame: the same header (the kind's icon in `info`: `Table`, `ClipboardList`, `ListChecks`, `SquareKanban`, `ChartColumn`; `champagne` title, `v<n>` chip, counts in `ui::mono()`; `ghost().xsmall()` add / undo / expand tools) and footer (hint in `faint`, or `N changes` in `accent`, "Add a note…", the rejected send's reason in `danger`, Discard, `primary` Send to agent or Retry with `RefreshCw`; a form's footer is its Submit). Their height follows the content up to 480 px at 100 % (more scrolls inside, or opens expanded).

- Table: a `field` filter, a `well` header row (sort arrow in `accent`), 32 px rows with hairline `border()` separators, selected rows washed with `accent` at 0.10; typed columns have fixed widths (number and date in `ui::mono()`, status as a `chip` toned by its words, links in `accent`).
- Form: label 12.5 px `MEDIUM` (`*` in `danger` when required), help in `muted`, controls in `field` frames; choices are pills (`accent` at 0.14 when on), radios use `Circle`/`CircleCheck`; problems in `danger` under each field. Submitted answers show read-only as label/value rows.
- Checklist: 32 px rows (grip and actions on hover), `CircleCheck` in `success` when done with the label struck through in `faint`; sub-items indented 26 px with a `n/m` count on their parent.
- Kanban: columns are `well` boxes (236 px), cards `surface` with a `border()` (`accent` when selected or held, `shadow_lg` while dragged), tags as `chip`s toned with `ui::provider_color`, the assignee as initials on `champagne`; a column over its limit gets a `warning` count and outline. Details and the card editor open in a `ui::island`.
- Chart: painted with `PathBuilder`/`paint_quad`, series in the theme's tones (`info`, `accent`, `success`, `warning`, `champagne`, `petal`, `danger`, `muted`), `border()` grid lines, `faint` `ui::mono()` ticks; the hovered value in a `ui::island` tooltip, the selected one in an island with Ask about this.
- Run plan (checklist with `run`): the header's `ListChecks` tool turns it on (`accent` while on); a 36 px bar over the rows with a `done/total` `chip` (`accent` while running), the running or next step in `muted`, and `ghost` Run next (`SkipForward`) + `primary` Run (`Play`), or `ghost` Stop (`Square`) while a step runs; disabled while sending. Row status icons: `Circle` `faint` pending, `LoaderCircle` `accent` running (static, never spun), `CircleCheck` `success` done, `CircleX` `danger` failed, `Ban` `faint` skipped (label struck through like done); Skip is a hover action (`Ban`).
- Kanban subagents: a `starts` column shows `Bot` in `accent` beside its label; a card with an agent gets a 20 px row (`Bot`, the agent name in `muted`, then status · step · cost toned by status: `accent` working, `success` completed, `danger` failed/cancelled, `info` "dispatched", `faint` "not started"); its details add Stop subagent (`Square`) while it works.
- Live panels: the header shows a small pill "Live · updated 5 s ago" (`Activity`, `success` at 0.12; `faint` while paused or not allowed, `danger` with the error as its tooltip) and a `ghost` Pause/Play. A command source asks over the body's top in a `ui::card` with a `warning` outline: `Terminal` + "Allow this UI to run a command?", the command in `ui::mono()`, its interval and folder in `muted`, then `ghost` Deny and Always for this session and `primary` Allow once; a denial leaves a one-line `Ban` strip with Ask again. Live checklists and the Todos island's checklist are read-only (no grip, check, add or remove; Ask stays). The label refreshes on the live tick (every 5 s, only while drawn in the active window), never an animation.
- Review (`features/genui/review.rs`, `GitCompare` icon; header counts files, `+`/`−` and "k of n hunks decided"; `CheckCheck` / `X` Accept all / Reject all tools): the body is the file panes' diff viewer (`gpui_kit` `Diff`, unified, line hover, syntax colors, its own file headers with a `ui::mono()` `faint` "k/n" and `ghost().xsmall()` Accept all / Reject all), beside a 196 px `well` file list from two files on (status letter as a `chip`: A `success`, M `warning`, D `danger`, R `info`; name in `fg`, folder in `faint`; `+n` `success` / `−n` `danger` in `ui::mono()`; `CircleCheck` in `success` once every hunk is decided; the current file on `surface_hover`). Under each hunk a decision bar (`surface`, `border()` hairlines; `accent` at 0.07 and the hunk's lines tinted the same when it is current): the state (`chip` Accepted `success`, Rejected `danger`, Applied `info`, or "Undecided" in `faint`), the agent's note in `muted`, `ghost().xsmall()` Accept / Reject / Comment (selected and toned when on; gone once applied), and the comment (`MessageSquareText` in `accent`) or its `field` with an `accent` border while typing. The footer's count is the progress and its primary is Send decisions. No motion of its own.
- Motion: only `ui::spring`/ease-out-quint glides and tweens, gated by reduced motion, backdrop motion Still and the window being active (`genui/motion.rs`, shared with the diagram).
- Shared tools (every kind, `genui/share.rs`): `ghost().xsmall()` Pin (`Pin`, `PinOff` in `accent` while pinned) and Export (`Share2`, a `PopupMenu` with Copy to clipboard ▸ / Save to file… ▸ submenus, Ask agent to add to docs with `BookOpen`, Save as template with `LayoutTemplate`), before Expand. Results are toasts (success, or warning on failure).
- Code refs (`genui/refs.rs`): an inline link, `FileCode` + `file.rs:42` in `ui::mono()` 11 px `accent`, `rounded_md` with a `surface_hover` hover, at most 200 px (truncated); `FileX` in `faint` when the file isn't there or is outside the workspace; right-click for the editors. On a diagram node it is an 18 px icon button in the card's top-right corner, on an erd table one at the end of its header (both scaled with the canvas, hidden below 50 %).
- Pinned side panel (`genui/pinned.rs`): docked right of the conversation like the Agents panel (`border_l_1` hairline, 40 % wide, 300–560 px), a row of tabs (title truncated at 180 px; active on `raised` in `fg`, others `muted`; × in `faint`) over the live surface; the conversation's card becomes a row like the expanded one ("pinned to the side panel", Back here with `PinOff`).
- Templates manager (`genui/templates.rs`): a `ui::island` (440 px) over the top of the conversation: `LayoutTemplate` title row with a close ×, rows with the kind's icon, name in `fg` and `kind · title` in `faint`, Rename/Delete `ghost` icons and a `primary().xsmall()` Insert; an inline `field` while renaming; the empty state in `muted`.

### Generative UI canvas kinds

Sequence diagrams, data models (erd), state machines and timelines (`features/genui/canvas.rs` plus one file per kind) are panels whose body is the diagram's canvas, 384 px at 100 % (the card is the diagram's 460): the panel header (`ArrowLeftRight`, `Database`, `CircleDot`, `ChartGantt` in `info`; + adds a participant, table, state or task and opens its rename field) and footer, a `well` canvas with the dotted grid, the zoom in / out / fit controls bottom-left and the minimap bottom-right in the diagram's `popover_bg` boxes, the selection's details top-right in a `ui::island` (choice pills: `accent` at 0.14 with an `accent` hairline when on, `surface` with `border()` otherwise; `ghost().xsmall()` actions: Rename, Ask about this, Delete…) and a `field` over the canvas for renames. Shapes are painted (`canvas::Shape`: boxes with a 1 or 1.5 px border, lines, curves with or without a chevron head, polygons, the dashed `accent` rubber line while connecting); text, cards and handles are elements scaled with the zoom.

- Shared look (`genui/look.rs`, as the diagram): every element has a tone (its `color`, else its default) worn as a `look::card` (surface washed with the tone at 0.14, a tone hairline at 0.55, 12 px corners, soft shadow; on hover `look::hover_fill`, `surface_hover` washed the same way); containers are `group_fill`/`group_border` boxes (1.5 px, 16 px corners) with a `group_tag`; arrows are `look::line()` at 1.5 px ending in open chevrons stroked at the line's width; edge labels sit on `look::label_pill`s. Selected: `accent` border (or ring) and `accent` line/label; minimap boxes take each element's tone; the details island's title carries a 20 px badge in the selection's tone and icon (relations, transitions, messages and dependencies in `info`).
- Sequence: participant cards in the participant's tone (actor Pink, service Blue, db Green, queue Yellow, external Gray, `color` overrides) with a 26 px badge (its `icon`, else the kind's), the label `SEMIBOLD` and the kind `faint` `ui::mono()`; dashed lifelines in the tone at 0.4, activation bars the tone at 0.18 on `well` with a tone hairline at 0.6; messages in `fg` at 0.75 (sync solid, async dotted, return dashed `muted`, self a loop), all with chevrons; labels on label pills; fragments as `muted` containers with an opaque tag (`well` washed with the tone; `ui::mono()` `accent` kind, `muted` condition) the lifelines break around, `else` dividers dashed in the container's hairline with their condition on `well`.
- Erd: table cards in the table's tone (`color`, else `Tint::cycle` by table order), the header washed with the tone at 0.14 over a tone hairline, with a 22 px badge (the table's `icon`, else `Database`), the name `SEMIBOLD` and the column count `faint` `ui::mono()`; 26 px column rows (`KeyRound` in `warning` for keys, `Link` in `info` for foreign keys, the type `faint` `ui::mono()` with `?` when nullable), ● handles at both sides on hover, relations as `look::line()` curves ending in crow's feet stroked like the line (three prongs for many, a bar for one, then a bar when required or a `well` ring when optional, that is when the other end's column is nullable), the cardinality in a `ui::mono()` label pill.
- State: state cards in the state's tone (`color`, else neutral `muted`; the current one in `accent` with a 2 px `accent` border, a dot and "current"), a 26 px badge only when the state names an `icon` (else label + description), the initial state a filled `fg` dot in a soft halo, final states a 1.5 px ring with a dot, choices a diamond with the tone's hairline around the card fill, composite states as tinted containers with a `group_tag` (composite `color`, else `muted`), transitions as chevron arrows with labels on label pills; ● handle on the right on hover.
- Timeline: a task-name column (rows with hairline `border()` separators, group rows on `surface` at 0.6 with a dot in the group's tone (`Tint::cycle` by group order), milestones with `Flag` in the task's tone), bars in the task's tone (`color`, else its group's, else Blue): fill at 0.22, hairline at 0.7, progress at 0.45 with the percent in `ui::mono()`, 6 px corners; the critical path keeps the tone and gets a 1.5 px `accent` hairline (a task starting before its dependency ends a `danger` one); milestones as solid diamonds in the tone (in an `accent` outline on the critical path), weekend columns on `surface` at 0.3, dependency arrows as `look::line()` with chevrons (`accent` on the critical path, `danger` when late), a `surface` axis strip pinned to the top with `faint` `ui::mono()` ticks (days, Mondays or months by zoom) and today as an `accent` line with a Today `chip`. Bar ends resize (`ResizeLeftRight`), ● on the right links.
- Motion: only the fit and zoom buttons ease the view (`motion::ViewTween`), never with reduced motion; drags follow the pointer.

### Generative UI HTML card

A `gentle_ui` html page (`features/genui/html.rs`) uses the diagram card's shell (`surface`, `rounded_xl`, `border()`): in the conversation a compact card (`CARD_HEIGHT` 104 px at 100 %) with the `CodeXml` icon in `info`, the `champagne` title, the `v<n>` chip, what the page may reach (`ShieldCheck` in `success` "isolated · no network", or `Globe` in `warning` with the origins) and a `primary().xsmall()` Open; below, one `faint` line (or the last send's result in `success`/`danger`). The whole card opens it on click and takes `surface_hover`. Expanded: the same title row with a `ghost` collapse button, the page in a `well` box with `rounded_lg` corners (its height is what the page reports, else the spec's, else the room there is), and a footer like the diagram's (hint in `faint`, a spinner while a message goes, "Sent to the agent" in `success`, errors in `danger` with `ghost` Discard and `primary` Retry when a message didn't reach the agent). A link the page asks to open replaces the page with a centered question (`ExternalLink` in `accent`, the URL in `ui::mono()` on `raised`, `ghost` Cancel, `primary` "Open in the browser card"): the native view can't sit under GPUI content. The page gets the app's look as MCP Apps theme variables (`apps::style_variables`: backgrounds from `well`/`raised`/`panel`, text from `fg`/`muted`/`faint`, borders, `accent` as `--color-ring-primary`, the status tones, the interface font and `ui::mono()`, sizes from the rem) plus a base style (text color, font, `color-scheme`) under its own.

### Buttons and footers

| Rule | Example |
| --- | --- |
| Secondary `ghost()` buttons on the left, a spacer (`div().flex_1()` or `ml_auto()`), the primary `primary()` last on the right. | Footer of Sessions, Usage, welcome, Profiles. |
| Sizes: `small()` in footers, `xsmall()` in headers and bars, `large()` only in the welcome. | |
| Icon-only buttons have a `tooltip`. Explanatory tooltips use `ui::tooltip` (the island outline and a small soft shadow) so they stand off the glass behind them. | Refresh in headers. |
| Work in progress: `.loading(busy)` and the label says so ("Installing…"); `.disabled(..)` when the action is not possible. | `welcome-primary`, `usage-refresh`, `welcome-recheck`. |
| Destructive: `danger()` in confirmations (Discard, Delete), `danger().outline()` to stop agents. | `features/profiles/view/confirm.rs`, `features/session/agents.rs`. |
| Inline confirm: `outline()`; cancel: `ghost()` with "Cancel". | Rename profile, custom model. |
| Pill (`rounded(px(999.))`) only for the composer's send/stop and the welcome primary button. | `features/session/view/composer.rs` |
| In a narrow panel the footer fits at 100 %: short labels, icon-only secondaries with a tooltip. Labelled buttons still get `.min_w_0().flex_shrink(1.)` so their labels end in an ellipsis instead of spilling past the edge, and a status line is the `flex_1().min_w_0()` spacer itself, so it truncates first. | Commit box in Changes (`features/files/changes.rs`). |

Typical screen footer: `h_flex().px_4().py_3().gap_2().border_t_1().border_color(ui::border())`, with hints (`kbd`/`key_button` + `text_xs muted` text) or a status line on the left.

### Empty, loading and error

| State | Shape |
| --- | --- |
| Loading | `h_flex().gap_2().text_sm().text_color(ui::muted())` + `Spinner::new().small()` (in `muted` or `accent`) + "Reading sessions…". Inline, `Spinner::new().xsmall()`. Brief loads only; a spinner that can stay up through a whole turn is `ui::spinner`. |
| Reloading with data | The list stays and the refresh button shows `.loading(..)`. |
| Empty | `v_flex().items_center().py_8().gap_2()`, icon in `faint` (`Inbox`, `Layers`) and a `text_sm muted` sentence that says what to do ("No profiles left. Create one with New."). |
| Error | `text_sm` text in `danger` with a `ghost` "Retry" button; or a `card` with `border_color(ui::danger().opacity(0.35))`, `CircleAlert` icon, `section_label` and the message; technical output, if any, goes in a `well_box`. |
| Action result | `text_xs` line with an `xsmall` icon: `muted` + `Info`, `success` + `CircleCheck`, `danger` + `CircleAlert` (Profiles footer). |

## Do and don't

| Do | Don't |
| --- | --- |
| Use `ui::*` for every color and the `ui.rs` pieces for cards, fields and chips. | Write `rgb(..)`/`hsla(..)` in a view, except pixel art with its own colors. |
| Separate zones with space and a change of surface. | Add borders or lines inside panels, cards or the chrome. |
| Reserve `petal` for what is live and primary. | Use `petal` or `accent` as the background of large blocks. |
| Secondary text in `muted`, metadata in `faint`, values in `ui::mono()`. | Bump everything to `fg` or `text_sm`. |
| Open screens with `screen` + `pop_in` and menus with `island` + `popover_in`. | Use the stock popover frame or a custom veil. |
| Stable animation ids; a counter in the id only to repeat it. | Ids that change on every render (the animation restarts endlessly). |
| Large effects in a `canvas`, without input and with a `Task` that clears them. | Wrap the window root in an animation. |
| Test in a light theme (e.g. Catppuccin Latte) and with transparency at maximum. | Assume dark mode or an opaque background. |
| Make a key hint that stands for one action a `key_button` with the key's handler. | Leave an `esc`/`↵` cap that looks pressable but ignores the mouse. |

## Checklist for a new screen

1. The view lives in its feature (`features/<name>/`); anything generic used by more than one feature goes to `shared/ui.rs`, not to the view.
2. `ui::screen(Some(width))` (640–820) or `None`, wrapped in `ui::pop_in("<name>-screen", ..)` and with `.occlude()` on the veil.
3. Header with `screen_header`: `muted` icon, `text_base SEMIBOLD` title, truncated subtitle, `ghost().xsmall()` actions with tooltip, and the close X; the view emits `Close` and the `Workspace` handles it.
4. Scrollable body with an id; groups in `card()` with `section_label`; fields with `field()` + `Input::appearance(false)`; toggles with `segmented`.
5. Loading, empty and error states with the shapes above; nothing stays blank while reading.
6. Footer with secondary `ghost` buttons on the left and a single `primary` on the right; `.loading` and `.disabled` reflect work in progress.
7. New icons added to `ExtraIcons`.
8. Animations only with `appear`/`appear_after`/`pop_in`/`popover_in`/`pulse`, with stable ids.
9. Reviewed in a light theme, in a dark theme and with different transparencies.
10. Sizes in rems (`rems(px / 16.)`), and checked at 80 % and 150 % interface size: nothing clips or overlaps.
