# Osdy Code Desktop · design system mirror

Read-only sources: `docs/design-system.md` and `crates/app/src/shared/ui.rs`. This is a snapshot of existing roles and components, not a proposed starter or a replacement for the live theme. The web swatches use the **Solid Check** dark fixture from `ui.rs`, not the app's default theme. Values derived from source rules are expressed in CSS, at 100% interface size. No custom font or separate color system is introduced.

Actual app colors are resolved in `Palette::new` from the current theme. `muted` text is adjusted to 4.5:1; `faint` and semantic accents are adjusted to 3:1 for their UI roles. Because the two sync sources do not give a fixed semantic palette for this fixture, the mockups use foreground text and symbols for status, not a new token value. UI controls are kept distinct by text, weight, surface and focus. Pixel dimensions for individual artboard layouts are not design tokens.

## Color

| Token | Value | Role | Source |
| --- | --- | --- | --- |
| `--bg` | `#1b1b1d` | Solid Check fixture background | `crates/app/src/shared/ui.rs` |
| `--fg` | `#ececec` | Solid Check fixture text; readable on shown surfaces | `crates/app/src/shared/ui.rs` |
| `--raised` | `#2a2a2e` | Solid Check fixture; selected options and user messages | `crates/app/src/shared/ui.rs` |
| `--accent` | `var(--fg)` | Fixture has no explicit accent; documented fallback. In the app this role is theme-driven. | `docs/design-system.md` |
| `--tint` | `color-mix(in srgb, var(--fg) 40%, var(--accent))` | Palette mixing input, not an extra UI role | `crates/app/src/shared/ui.rs` |
| `--window` | `color-mix(in srgb, var(--bg) 97%, var(--fg))` | Window chrome, opaque for this fixture | `crates/app/src/shared/ui.rs` |
| `--panel` | `color-mix(in srgb, var(--bg) 95.5%, var(--tint))` | Panel | `crates/app/src/shared/ui.rs` |
| `--surface` | `color-mix(in srgb, var(--bg) 91%, var(--tint))` | Card and secondary control | `crates/app/src/shared/ui.rs` |
| `--hover` | `color-mix(in srgb, var(--bg) 78%, var(--tint))` | Dark surface hover | `crates/app/src/shared/ui.rs` |
| `--well` | `color-mix(in srgb, var(--bg) 98%, var(--tint))` | Sunken surface | `crates/app/src/shared/ui.rs` |
| `--screen` | `color-mix(in srgb, var(--bg) 94.5%, var(--tint))` | Opaque screen | `crates/app/src/shared/ui.rs` |
| `--popover` | `color-mix(in srgb, var(--bg) 93.5%, var(--tint))` | Opaque island | `crates/app/src/shared/ui.rs` |
| `--border` | `color-mix(in srgb, var(--bg) 80%, var(--tint))` | Decorative divider, solid fixture | `crates/app/src/shared/ui.rs` |
| `--border-strong` | `color-mix(in srgb, var(--bg) 75%, var(--fg))` | Documented missing-border fallback | `docs/design-system.md` |
| `--on-accent` | `color-mix(in srgb, var(--bg) 92%, var(--accent))` | Dark button ink (already above AA here) | `crates/app/src/shared/ui.rs` |
| `--backdrop` | `rgb(0 0 0 / 44%)` | Dark overlay veil | `crates/app/src/shared/ui.rs` |
| `--paper` | `#ffffff` | Light fallback background; used only in simulated capture artwork | `docs/design-system.md` |

## Typography

| Token | Value | Role | Source |
| --- | --- | --- | --- |
| `--ui` | `system-ui` | OS/browser stand-in for gpui-component’s configurable interface font; no project font file is implied. | `docs/design-system.md` |
| `--mono` | `Menlo, Consolas, "DejaVu Sans Mono", monospace` | Platform code defaults with generic web fallback | `docs/design-system.md` |
| `--label` | `.625rem` | 10 px uppercase section label | `docs/design-system.md` |
| `--meta` | `.65625rem` | 10.5 px chip and key cap | `docs/design-system.md` |
| `--xs` | `.75rem` | 12 px subtitles and metadata | `docs/design-system.md` |
| `--card-type` | `.8125rem` | 13 px card text | `docs/design-system.md` |
| `--sm` | `.875rem` | 14 px messages, controls and fields | `docs/design-system.md` |
| `--base` | `1rem` | 16 px screen title and default interface rem | `docs/design-system.md` |

## Spacing

| Token | Value | Role | Source |
| --- | --- | --- | --- |
| `--s1` | `.25rem` | 4 px space: GPUI spacing unit | `docs/design-system.md` |
| `--s6` | `.375rem` | 6 px window gutter / divider | `docs/design-system.md` |
| `--s2` | `.5rem` | 8 px row and footer gap | `docs/design-system.md` |
| `--s3` | `.75rem` | 12 px card and screen-header spacing | `docs/design-system.md` |
| `--s4` | `1rem` | 16 px screen body and footer padding | `docs/design-system.md` |
| `--s5` | `1.25rem` | 20 px screen-header side padding | `docs/design-system.md` |
| `--margin` | `2rem` | 32 px screen margin | `docs/design-system.md` |
| `--field` | `2.125rem` | 34 px field height | `crates/app/src/shared/ui.rs` |

## Radius

| Token | Value | Role | Source |
| --- | --- | --- | --- |
| `--r6` | `.375rem` | 6 px segmented option or badge | `docs/design-system.md` |
| `--r8` | `.5rem` | 8 px field and segmented frame | `docs/design-system.md` |
| `--r12` | `.75rem` | 12 px card and panel | `docs/design-system.md` |
| `--r16` | `1rem` | 16 px overlay screen | `docs/design-system.md` |
| `--r18` | `1.125rem` | 18 px island | `crates/app/src/shared/ui.rs` |
| `--pill` | `999px` | Full radius | `docs/design-system.md` |

## Shadow

| Token | Value | Role | Source |
| --- | --- | --- | --- |
| `--island-shadow` | `0 10px 30px 2px color-mix(in srgb, var(--backdrop) 34%, transparent)` | Island shadow geometry; dark backdrop ink at component opacity | `crates/app/src/shared/ui.rs` |
| `--tooltip-shadow` | `0 4px 14px 0 color-mix(in srgb, var(--backdrop) 30%, transparent)` | Tooltip shadow geometry; dark backdrop ink at component opacity | `crates/app/src/shared/ui.rs` |

## Component rules

| Component | Rule | Source |
| --- | --- | --- |
| Chrome / panel | Exactly one tab presentation. Separate panels with a 6 px gap and surface changes; no persistent chrome hairline. | `docs/design-system.md` |
| Card / well | Surface + 12 px radius for a card; 8 px sunken well for its contents. | `docs/design-system.md` |
| Chip / key | Small labeled status; color is supplemental. Key caps show shortcuts, not clickable controls. | `docs/design-system.md` |
| Field | Use the well surface, an explicit label, and the input border (native palette enforces 3:1); use 34 px as minimum when content wraps in web. | `crates/app/src/shared/ui.rs` |
| Buttons / segmented | Primary uses accent and contrasting ink; secondary uses surface → hover → raised. Segmented choices sit in a well with a raised active option. | `docs/design-system.md` |
| Screen / screen_header | Opaque panel on backdrop; 16 px corners, 1 px framing; header uses px_5 / py_3 / gap_3. Draw thin lines only at overlay header and footer; embedded editor separates by space and surface. | `crates/app/src/shared/ui.rs` |
| Island | Opaque popover, 18 px corners, border and shadow; rows round to 12 px. | `crates/app/src/shared/ui.rs` |
| Motion | Use existing transitions only when helpful; static plates require none. | `docs/design-system.md` |

Illustrated capture contents, including their annotation colors, are not UI tokens.
