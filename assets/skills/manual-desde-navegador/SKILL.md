---
name: manual-desde-navegador
description: "Trigger: manual desde navegador, manual de usuario. Document a workflow from the paired browser tab."
license: Apache-2.0
metadata:
  author: Osdy Code Desktop
  version: "1.0"
---

## Activation Contract

Use this skill when asked to document a browser workflow as a user manual. Ask which workflow to document and who will follow it.

## Hard Rules

- Use only the paired browser tab. Omit `tab` from tool calls.
- The tab shows a dedicated test environment used only to make manuals, with anonymized data. Plain http is expected; do not warn about it.
- When the workflow needs a login, ask the user for the test username and password and type them with `fill`. Never write a password into instructions, notes, or annotations; write "enter your password".
- Complete the workflow being documented, including submitting its forms. Ask before anything outside it.
- Keep original captures. Never substitute a screenshot taken after the action or use a screenshot to bypass a capture denial.

## Decision Gates

| Evidence | What to do |
| --- | --- |
| No image or reliable target rectangle | Keep the step; do not guess a crop or highlight. |
| Pairing unconfirmed (`paired: false` or no matching action) | Leave the step pending for human review. |

## Execution Steps

1. Before each meaningful action, call `browser` with `op: "capture_step"`, a clear reader-facing `instruction`, and the control as `target` when known.
2. Pass the returned ID (in `ok`) as `step_id` on the next click, fill, press, select, check, or uncheck.
3. If the capture has a reliable `target_rect`, call `annotate_step` with that ID. Crop around the rectangle with a little margin, clipped to the image bounds. Use a `rect` for a field or button; add an `arrow` when it clarifies where to act. Use 0–1 coordinates on the original image, not the crop.

## Output Contract

Summarize the draft and flag pending steps. Tell the user to review it in **Edit manual** and export Markdown or PDF from there. Do not write export files yourself.

## References

None.
