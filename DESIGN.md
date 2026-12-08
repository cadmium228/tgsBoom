# tgsBoom desktop design

> The Russian conversion bench for the Tauri desktop application. The original Windows layout is pictured in `docs/gui.png`; `ui/index.html`, `ui/style.css` and `ui/app.js` implement the port.

Updated: 2026-12-08

## Direction

Keep the proportions of an editing bench, not a dashboard. Source and destination share one set of field keylines on the left. The current operation, an 8 px transport rule and a selectable, timecoded journal occupy the right. The start action, cancel and open-output controls share a separate baseline. The application mark is the existing tgsBoom icon, not a new logo. The version comes from the desktop application.

There is one light primary action. All surfaces are opaque and fixed dark; the application does not switch with the desktop theme. Operating-system forced colors take precedence for accessibility. No gradients, shadows, decorative status lights, synthetic metrics, success animation or moving idle indicators.

## Tokens

CSS custom properties on `:root` in `ui/style.css` are the source of the webview values. At the default font size, 1 rem is 16 CSS px. Browser zoom and system font sizing are not disabled.

| Role | Value |
| --- | --- |
| Canvas and log | `#000000` |
| Group surface | `#161617` |
| Fields and secondary buttons | `#1d1d1f` |
| Separators, trough and hover | `#2c2c2e` |
| Primary text, action fill, progress, focus | `#f5f5f7` |
| Secondary text and timecodes | `#a1a1a6` |
| Disabled button text | `#6e6e73` |
| Field boundary | `#86868b` |
| Primary hover / press | `#ffffff` / `#d9d9de` |

Selection uses light fill with black text. Focus is a 2 px contrasting outline, or an inset edge on a pointer-focused field. Errors use explicit wording and an invalid field gets a dashed boundary. The port does not use the Tk application's blue focus, green success or red error colors.

The original variable Geologica file and its OFL license ship under `ui/assets/`. Use Segoe UI, then a system sans fallback while loading. Title: 32 px/500. Section: 19 px/500. Controls and status: 15 px/400, with 500 on the primary action. Field labels and details: 14 px; captions and journal: 13 px. Shortcut legends: 12 px. Narrow text entries use 16 px. Timecodes and progress values request tabular numerals. Native dialogs outside the webview remain system-rendered.

## Layout and controls

- Space scale: 4, 8, 12, 16, 20, 24, 32 px. At desktop widths the outside inset is 32 px horizontally and 24 px at the top. The workspace is capped at 80 rem on large displays.
- At 47 rem and wider, the source and monitor channels use an 11:7 grid with a 24 px gutter. The source groups have 20 px padding, 104 px label keylines, 12 px field gaps and a separator between source and result. The folder entry and picker stay together.
- Between 47 and 55 rem the channels keep their two-column order with a 16 px gutter, 24 px outer insets and 16 px group padding. Below 47 rem the actions follow the form, then the operation and journal. Below 32 rem field labels sit above their controls and the start button takes a full row. The page can scroll vertically; the log has independent scrolling. No fixed bar covers the focused field.
- Font-relative container queries also stack the workspace when enlarged text leaves it at most 40 rem of usable width. At extremely narrow text measures, the path and picker stack, as do log timecodes and messages.
- At desktop heights up to 43 rem, use 16 px vertical page insets, 12 px between major groups and 8 px after form headings to keep the transport in view.
- Desktop entries and transport buttons are at least 40 px high; narrow or coarse-pointer controls use at least 44 px. The port uses a compact 4 px radius, not pill buttons or rounded cards.
- Use a masked password field, native checkboxes, a native select for format IDs, a native progress element and a labelled modal dialog for confirmation. Secondary controls remain visible when unavailable. Form controls, actions, then the journal follow the work order without positive tab indices.
- **F5** starts or retries; **Escape** dismisses a confirmation first, otherwise requests cancellation during a run. **Ctrl+O** opens the reported result directory or the entered root. Editing the root makes it the new target. In the focused journal, **Ctrl+A** selects its entries for copying with **Ctrl+C**.

## Feedback and privacy

- Load settings and register for native events before accepting work. Failure leaves conversion disabled, names the problem and offers a connection retry. Opening the HTML in a browser without Tauri never simulates success.
- Acknowledgement of `start_job` means *started*, not finished. Fields lock immediately; duplicate submissions are ignored. Cancellation remains pending until the terminal event. A close request during work requires a separate confirmation. Failure, partial completion and cancellation retain editable inputs for another run.
- The rule has no percentage until a denominator is known. Completed sticker events and measured frames have explicitly different units; an active sticker index is not a count of completed outputs. Only the final report provides converted, skipped, failed and cancelled outcomes. There is no elapsed-time estimate, interpolation or idle motion, including in reduced-motion mode.
- Real log entries carry local `HH:MM:SS` timestamps. Frame ticks update the readout rather than flooding the log. Keep up to 1,000 entries for the run, wrapping long messages and preserving a reader’s scroll position when they are away from the end.
- An existing credential is represented by its source and a masked placeholder, never by a secret fetched into the page. A new typed token may replace the stored credential. An environment token takes precedence; the field and save option are unavailable in that state. Removing a saved token from Windows requires a separate, confirmed action. Unchecking the save option does not invoke removal.
- Do not store tokens in frontend persistence or URLs. Native messages, filenames and errors are rendered as text, with typed and Telegram-shaped credentials redacted. The dependency note distinguishes the installer’s FFmpeg from PNG frame export, which does not use it. Do not carry the former Python/Playwright installation instructions into this GUI.
