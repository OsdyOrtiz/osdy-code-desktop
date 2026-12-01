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

- Use only the paired browser tab. Omit `tab` from tool calls. If its external browser is not open, ask the user to click **Generate manual** in the paired tab before continuing. When using `open`, omit `profile`: the external manual browser uses its dedicated profile.
- The external browser shows a dedicated test environment used only to make manuals, with anonymized data. Plain http is expected; do not warn about it.
- When the workflow needs a login, ask the user for the test username and password and type them with `fill`. Never write a password into instructions, notes, or annotations; write "enter your password".
- Complete the workflow being documented, including submitting its forms. Ask before anything outside it.
- Keep original captures. Never substitute a screenshot taken after the action or use a screenshot to bypass a capture denial.

## Decision Gates

| Evidence | What to do |
| --- | --- |
| Fixable `mark_skipped` (e.g. `outside_viewport`) | Bring the control fully into view or fix the target, then capture again before acting. Use the new ID; flag the earlier pending step for cleanup. |
| No image or reliable target rectangle after correction | Keep the step; do not guess a crop or highlight. |
| Pairing unconfirmed (`paired: false` or no matching action) | Leave the step pending; only the user can manually verify an existing capture in **Edit manual**. |

## Execution Steps

Before documenting a process, call `begin_process` once with a title and description based on the user's workflow and audience. Pass its returned `process_id` on every `capture_step` or `record_step` for that process. Call `begin_process` again only for a genuinely new process, never per step or on a blind retry.

1. Before each meaningful click, fill, type, select, check, or uncheck, call `browser` with `op: "capture_step"`, a clear reader-facing `instruction`, and the actual control as `target`. Target each input, not the whole form.
2. When the screen is busy or the target is small or ambiguous, use `annotate_step` only if there is a reliable `target_rect`. Include it as a `rect`, an `arrow` pointing to it from free space, and `suggested_crop` as the crop. Use 0–1 coordinates on the original image. The call replaces marks and crop, so always include the target rectangle. On simple screens keep the automatic rectangle and skip the crop and arrow.
3. Pass the latest capture ID (in `ok`) as `step_id` on the next click, fill, press, select, check, or uncheck. Prefer fill when it can replace type so the text entry can be paired.
4. Use red tones for callouts. The app renders `rect` and `arrow` marks in corporate red (`#D7282F`) in Markdown and PDF; do not pass a color to `annotate_step`.

## Output Contract

Summarize the draft and flag pending steps. Tell the user to review it in **Edit manual** and export Markdown or PDF from there. Do not write export files yourself.

## References

None.
